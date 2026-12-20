//! LLM transport.
//!
//! The tool talks to any OpenAI-compatible chat-completions endpoint. The
//! transport shells out to `curl` on purpose: the crate then has zero
//! dependencies, builds offline with a bare `rustc`, and TLS/proxy handling
//! stays with a tool every POSIX box already ships.

use std::fmt;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::json::Json;

/// Raised when the caller asked for an LLM but none is configured.
pub const NO_LLM: &str = "no LLM configured";

/// Raised when a run asks for more model calls than its budget allows.
pub const BUDGET_EXHAUSTED: &str = "call budget exhausted";

/// A hard cap on the number of model calls one run may make.
///
/// The Graph-of-Thought search expands level by level, and every level costs
/// a generation call per child plus a judging call per child. Without a cap
/// a deep search turns into an unbounded bill; with one, the search stops at
/// a known price instead of an unknown one.
pub struct CallBudget {
    used: AtomicUsize,
    max: usize,
}

impl CallBudget {
    pub fn new(max: usize) -> Self {
        CallBudget {
            used: AtomicUsize::new(0),
            max,
        }
    }

    /// A budget that never runs out — used by the single-level fan-out.
    pub fn unlimited() -> Self {
        CallBudget::new(usize::MAX)
    }

    /// Take one call from the budget. `false` means: stop asking the model.
    pub fn take(&self) -> bool {
        self.used.fetch_add(1, Ordering::SeqCst) < self.max
    }

    pub fn used(&self) -> usize {
        self.used.load(Ordering::SeqCst)
    }

    pub fn remaining(&self) -> usize {
        self.max.saturating_sub(self.used())
    }

    pub fn is_spent(&self) -> bool {
        self.remaining() == 0
    }
}

impl fmt::Debug for CallBudget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "CallBudget {{ used: {}, max: {} }}", self.used(), self.max)
    }
}

#[derive(Debug, Clone)]
pub struct Reply {
    pub content: String,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
}

pub trait Llm: Send + Sync {
    fn chat(&self, system: &str, user: &str, temperature: f64) -> Result<Reply, String>;
    /// Short label used in traces ("curl:minimax", "fake", ...).
    fn label(&self) -> String {
        "llm".to_string()
    }
}

#[derive(Debug, Clone)]
pub struct CurlLlm {
    pub base_url: String,
    pub api_key: String,
    pub model: String,
    pub timeout_secs: u64,
    pub max_tokens: Option<u64>,
}

impl CurlLlm {
    pub fn new(base_url: &str, api_key: &str, model: &str, timeout_secs: u64) -> Self {
        CurlLlm {
            base_url: base_url.trim_end_matches('/').to_string(),
            api_key: api_key.to_string(),
            model: model.to_string(),
            timeout_secs,
            max_tokens: None,
        }
    }

    fn endpoint(&self) -> String {
        if self.base_url.ends_with("/chat/completions") {
            self.base_url.clone()
        } else {
            format!("{}/chat/completions", self.base_url)
        }
    }

    fn request_body(&self, system: &str, user: &str, temperature: f64) -> Json {
        let mut fields = vec![
            ("model", Json::string(&self.model)),
            (
                "messages",
                Json::arr(vec![
                    Json::obj(vec![
                        ("role", Json::string("system")),
                        ("content", Json::string(system)),
                    ]),
                    Json::obj(vec![
                        ("role", Json::string("user")),
                        ("content", Json::string(user)),
                    ]),
                ]),
            ),
            ("temperature", Json::num(temperature)),
        ];
        if let Some(max) = self.max_tokens {
            fields.push(("max_tokens", Json::num(max as f64)));
        }
        Json::obj(fields)
    }
}

impl Llm for CurlLlm {
    fn label(&self) -> String {
        format!("curl:{}", self.model)
    }

    fn chat(&self, system: &str, user: &str, temperature: f64) -> Result<Reply, String> {
        let body = self.request_body(system, user, temperature).to_json_string();
        let endpoint = self.endpoint();

        let mut last_error = String::new();
        for attempt in 0..2 {
            match self.curl_once(&endpoint, &body) {
                Ok(reply) => return Ok(reply),
                Err(err) => {
                    let retryable = err.starts_with("transport:") || err.starts_with("http 5");
                    last_error = err;
                    if !retryable || attempt == 1 {
                        break;
                    }
                }
            }
        }
        Err(last_error)
    }
}

impl CurlLlm {
    fn curl_once(&self, endpoint: &str, body: &str) -> Result<Reply, String> {
        let tmp = TempDir::new()?;
        let config_path = tmp.path().join("curl.conf");
        let config = format!(
            "header = \"Content-Type: application/json\"\nheader = \"Authorization: Bearer {}\"\n",
            escape_config_value(&self.api_key)
        );
        write_private_file(&config_path, &config)?;

        let mut child = Command::new("curl")
            .arg("--config")
            .arg(&config_path)
            .arg("--max-time")
            .arg(self.timeout_secs.to_string())
            .arg("--silent")
            .arg("--show-error")
            .arg("--write-out")
            .arg("\n%{http_code}")
            .arg("--data-binary")
            .arg("@-")
            .arg(endpoint)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("transport: cannot run curl: {}", e))?;

        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(body.as_bytes());
        }
        let output = child
            .wait_with_output()
            .map_err(|e| format!("transport: curl failed: {}", e))?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(format!(
                "transport: curl exit {}: {}",
                output.status.code().unwrap_or(-1),
                stderr.trim()
            ));
        }

        let raw = String::from_utf8_lossy(&output.stdout).to_string();
        let (payload, status) = split_status(&raw);
        let status_code: u32 = status.trim().parse().unwrap_or(0);
        if status_code >= 400 {
            let snippet = redact(&payload, &self.api_key);
            return Err(format!(
                "http {}: {}",
                status_code,
                snippet.chars().take(400).collect::<String>()
            ));
        }

        let parsed = Json::parse(payload.trim())
            .map_err(|e| format!("http {}: invalid JSON response: {}", status_code, e))?;
        let content = extract_content(&parsed).ok_or_else(|| {
            format!(
                "http {}: no choices[0].message.content in response: {}",
                status_code,
                redact(&payload, &self.api_key).chars().take(200).collect::<String>()
            )
        })?;

        let usage = parsed.get("usage");
        Ok(Reply {
            content,
            prompt_tokens: usage
                .and_then(|u| u.path("prompt_tokens"))
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0) as u64,
            completion_tokens: usage
                .and_then(|u| u.path("completion_tokens"))
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0) as u64,
        })
    }
}

/// Some providers return the content as an array of parts instead of a string.
fn extract_content(parsed: &Json) -> Option<String> {
    let content = parsed.path("choices.0.message.content")?;
    match content {
        Json::Str(s) => Some(s.clone()),
        Json::Arr(parts) => {
            let joined: Vec<String> = parts
                .iter()
                .filter_map(|p| {
                    p.get("text")
                        .and_then(|t| t.as_str())
                        .map(|s| s.to_string())
                        .or_else(|| p.as_str().map(|s| s.to_string()))
                })
                .collect();
            if joined.is_empty() {
                None
            } else {
                Some(joined.join(""))
            }
        }
        _ => None,
    }
}

fn split_status(raw: &str) -> (&str, &str) {
    match raw.rfind('\n') {
        Some(idx) => (&raw[..idx], &raw[idx + 1..]),
        None => (raw, ""),
    }
}

fn escape_config_value(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

/// Never let the key reach a log line or an error message.
pub fn redact(text: &str, key: &str) -> String {
    if key.is_empty() {
        return text.to_string();
    }
    text.replace(key, "***REDACTED***")
}

fn write_private_file(path: &Path, contents: &str) -> Result<(), String> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(path)
        .map_err(|e| format!("transport: cannot write {}: {}", path.display(), e))?;
    file.write_all(contents.as_bytes())
        .map_err(|e| format!("transport: cannot write {}: {}", path.display(), e))?;
    Ok(())
}

/// Temporary directory that removes itself. `GOOT_TMPDIR` wins, so sandboxes
/// without a writable /tmp can still run the tool.
pub struct TempDir {
    path: PathBuf,
}

impl TempDir {
    pub fn new() -> Result<TempDir, String> {
        let base = std::env::var("GOOT_TMPDIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| std::env::temp_dir());
        let unique = format!(
            "goot-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        );
        let path = base.join(unique);
        std::fs::create_dir_all(&path).map_err(|e| {
            format!(
                "transport: cannot create temp dir {}: {}",
                path.display(),
                e
            )
        })?;
        Ok(TempDir { path })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// A deterministic stand-in used by the test-suite and by `goot selftest`.
pub struct ClosureLlm {
    inner: Box<dyn Fn(&str, &str, f64) -> Result<Reply, String> + Send + Sync>,
    label: String,
}

impl ClosureLlm {
    pub fn new<F>(label: &str, handler: F) -> Self
    where
        F: Fn(&str, &str, f64) -> Result<Reply, String> + Send + Sync + 'static,
    {
        ClosureLlm {
            inner: Box::new(handler),
            label: label.to_string(),
        }
    }
}

impl Llm for ClosureLlm {
    fn chat(&self, system: &str, user: &str, temperature: f64) -> Result<Reply, String> {
        (self.inner)(system, user, temperature)
    }

    fn label(&self) -> String {
        self.label.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_status_from_body() {
        let (body, status) = split_status("{\"a\":1}\n200");
        assert_eq!(body, "{\"a\":1}");
        assert_eq!(status.trim(), "200");
    }

    #[test]
    fn extracts_string_content() {
        let parsed = Json::parse(r#"{"choices":[{"message":{"content":"hello"}}]}"#).unwrap();
        assert_eq!(extract_content(&parsed).as_deref(), Some("hello"));
    }

    #[test]
    fn extracts_array_content() {
        let parsed =
            Json::parse(r#"{"choices":[{"message":{"content":[{"text":"a"},{"text":"b"}]}}]}"#).unwrap();
        assert_eq!(extract_content(&parsed).as_deref(), Some("ab"));
    }

    #[test]
    fn redacts_the_key() {
        let out = redact("failed with sk-secret-value", "sk-secret-value");
        assert!(!out.contains("sk-secret-value"));
        assert!(out.contains("REDACTED"));
    }
}
