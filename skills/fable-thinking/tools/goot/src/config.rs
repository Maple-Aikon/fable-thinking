//! The config file that lives next to the binary.
//!
//! One file, three fields: the API key, the OpenAI-compatible base URL and
//! the model id. No environment variables, no key flags — the first run
//! creates the file next to the executable, and every later run reads it.
//!
//! The file is deliberately dumb: a JSON object with three keys. Missing keys
//! fall back to the defaults, so a hand-trimmed file still works.

use std::io::Write;
use std::path::{Path, PathBuf};

use crate::json::Json;
use crate::llm::CurlLlm;

pub const CONFIG_FILE_NAME: &str = "goot-config.json";

pub const DEFAULT_BASE_URL: &str = "https://api.minimax.io/v1";
pub const DEFAULT_MODEL: &str = "MiniMax-M3.1-Flash";

#[derive(Debug, Clone)]
pub struct Config {
    pub api_key: String,
    pub base_url: String,
    pub model: String,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            api_key: String::new(),
            base_url: DEFAULT_BASE_URL.to_string(),
            model: DEFAULT_MODEL.to_string(),
        }
    }
}

impl Config {
    /// True when the file carries a usable API key.
    pub fn is_configured(&self) -> bool {
        !self.api_key.trim().is_empty()
    }

    /// The transport, or `None` when the file has no key yet.
    pub fn llm(&self, timeout_secs: u64) -> Option<CurlLlm> {
        if !self.is_configured() {
            return None;
        }
        Some(CurlLlm::new(
            &self.base_url,
            self.api_key.trim(),
            &self.model,
            timeout_secs,
        ))
    }
}

/// Where the config file lives: in the same directory as the running binary.
///
/// Deliberately not the current working directory — the tool is copied around
/// (repo, bundle, PATH) and the config must follow the binary, not the shell.
pub fn default_path() -> Result<PathBuf, String> {
    let exe =
        std::env::current_exe().map_err(|e| format!("cannot locate the goot binary: {}", e))?;
    let dir = exe
        .parent()
        .ok_or_else(|| "cannot locate the goot binary's directory".to_string())?;
    Ok(dir.join(CONFIG_FILE_NAME))
}

/// Read the config file. `Ok(None)` means "not there yet" — that is the
/// first-run case, not an error.
pub fn load(path: &Path) -> Result<Option<Config>, String> {
    if !path.exists() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("cannot read {}: {}", path.display(), e))?;
    if text.trim().is_empty() {
        return Ok(Some(Config::default()));
    }
    let root =
        Json::parse(&text).map_err(|e| format!("{} is not valid JSON: {}", path.display(), e))?;
    if !matches!(root, Json::Obj(_)) {
        return Err(format!(
            "{} must contain a JSON object with \"api_key\", \"base_url\" and \"model\"",
            path.display()
        ));
    }
    Ok(Some(Config {
        api_key: root
            .get("api_key")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string(),
        base_url: root
            .get("base_url")
            .and_then(|v| v.as_str())
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .unwrap_or(DEFAULT_BASE_URL)
            .to_string(),
        model: root
            .get("model")
            .and_then(|v| v.as_str())
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .unwrap_or(DEFAULT_MODEL)
            .to_string(),
    }))
}

/// Create the config file with the defaults, next to the binary.
pub fn init(path: &Path) -> Result<Config, String> {
    let config = Config::default();
    let body = format!(
        "{{\n  \"api_key\": \"\",\n  \"base_url\": \"{}\",\n  \"model\": \"{}\"\n}}\n",
        config.base_url, config.model
    );
    // The file holds an API key: create it 0600, never world-readable.
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(path)
        .map_err(|e| format!("cannot write {}: {}", path.display(), e))?;
    file.write_all(body.as_bytes())
        .map_err(|e| format!("cannot write {}: {}", path.display(), e))?;
    Ok(config)
}

/// The message shown on the first run, when the file has just been created.
/// The notice for a command that cannot run without a model: it stops after
/// the first run and the caller runs the command again.
pub fn init_notice(path: &Path) -> String {
    format!(
        "goot: initialized {}\n\
         goot: set \"api_key\" in that file to enable the model-backed commands (solve, score, merge).\n\
         goot: \"base_url\" and \"model\" already have defaults — change them only if you need another endpoint.\n\
         goot: run your command again; rank, floor, rubric and selftest need no key at all.",
        path.display()
    )
}

/// The notice for a command that carries on without a key. It must not
/// contradict what the command is about to do: saying "score needs an
/// api_key" and then scoring offline in the same breath is a lie.
pub fn init_notice_offline(path: &Path, command: &str) -> String {
    format!(
        "goot: initialized {}\n\
         goot: \"api_key\" is empty, so {command} runs offline — the heuristic scorer, not a model judge.\n\
         goot: set \"api_key\" in that file (\"base_url\" and \"model\" already have defaults) to let a model judge it.",
        path.display()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("goot-config-test-{}-{}", std::process::id(), name));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(CONFIG_FILE_NAME)
    }

    #[test]
    fn a_missing_file_is_the_first_run_not_an_error() {
        let path = temp_path("missing");
        assert!(load(&path).unwrap().is_none());
    }

    #[test]
    fn init_writes_a_file_the_user_can_edit() {
        let path = temp_path("init");
        init(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("\"api_key\""));
        assert!(text.contains(DEFAULT_BASE_URL));
        assert!(text.contains(DEFAULT_MODEL));

        let config = load(&path).unwrap().expect("the file exists now");
        assert!(!config.is_configured());
        assert_eq!(config.base_url, DEFAULT_BASE_URL);
        assert_eq!(config.model, DEFAULT_MODEL);
    }

    #[test]
    fn a_filled_in_file_is_configured() {
        let path = temp_path("filled");
        std::fs::write(
            &path,
            "{\"api_key\": \" sk-test \", \"base_url\": \"http://127.0.0.1:1/v1\", \"model\": \"m\"}",
        )
        .unwrap();
        let config = load(&path).unwrap().unwrap();
        assert!(config.is_configured());
        assert_eq!(config.api_key, "sk-test");
        assert_eq!(config.base_url, "http://127.0.0.1:1/v1");
        assert_eq!(config.model, "m");
    }

    #[test]
    fn missing_fields_fall_back_to_the_defaults() {
        let path = temp_path("partial");
        std::fs::write(&path, "{\"api_key\": \"k\"}").unwrap();
        let config = load(&path).unwrap().unwrap();
        assert_eq!(config.base_url, DEFAULT_BASE_URL);
        assert_eq!(config.model, DEFAULT_MODEL);
    }

    #[test]
    fn a_broken_file_is_an_error_not_a_silent_default() {
        let path = temp_path("broken");
        std::fs::write(&path, "{not json").unwrap();
        assert!(load(&path).is_err());
    }
}
