//! End-to-end check of `goot replay` over a real HTTP socket.
//!
//! The unit tests use a fake LLM, which never touches `CurlLlm` — the
//! binary that actually talks to a server. This file closes that gap: a
//! loopback `TcpListener` speaks the OpenAI chat-completions shape, the
//! binary really posts to it, and the request body is captured so a test
//! can check what the red team was actually shown.
//!
//! No network leaves the machine: the listener is on 127.0.0.1 and it is
//! shut down when the test ends.

use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::mpsc;
use std::thread;

/// What the fake server saw.
struct Seen {
    body: String,
}

/// A loopback server that answers one chat-completion request with
/// `reply` and hands the request body back over a channel.
fn fake_server(reply: String) -> (String, mpsc::Receiver<Seen>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind a loopback port");
    let port = listener.local_addr().expect("local address").port();
    let (tx, rx) = mpsc::channel();

    thread::spawn(move || {
        for _ in 0..8 {
            let (mut stream, _) = match listener.accept() {
                Ok(pair) => pair,
                Err(_) => return,
            };
            let (body, _head_text) = read_request_body(&mut stream);
            let payload = format!(
                "{{\"id\":\"cmpl-test\",\"object\":\"chat.completion\",\"choices\":[{{\"index\":0,\
                 \"message\":{{\"role\":\"assistant\",\"content\":{}}},\"finish_reason\":\"stop\"}}],\
                 \"usage\":{{\"prompt_tokens\":11,\"completion_tokens\":7}}}}",
                json_string(&reply)
            );
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
                 Connection: close\r\n\r\n{}",
                payload.len(),
                payload
            );
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.flush();
            let _ = tx.send(Seen { body });
        }
    });

    (format!("http://127.0.0.1:{}/v1", port), rx)
}

/// Read the body of one HTTP request: the headers, then exactly as many
/// bytes as `Content-Length` says.
///
/// curl sends `Expect: 100-continue` for a body over a kilobyte and waits
/// for the server's nod before it sends the body. The nod is sent here,
/// or the request would arrive truncated.
fn read_request_body(stream: &mut TcpStream) -> (String, String) {
    let mut raw = Vec::new();
    let mut buf = [0u8; 1024];
    let mut content_length: Option<usize> = None;
    let mut expect_continue = false;

    // Read until the end of the headers.
    loop {
        let n = match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(_) => break,
        };
        raw.extend_from_slice(&buf[..n]);
        if let Some(pos) = find_head_end(&raw) {
            for line in raw[..pos].split(|b| *b == b'\r') {
                let text = String::from_utf8_lossy(line);
                let lower = text.trim().to_ascii_lowercase();
                if let Some(rest) = lower.strip_prefix("content-length:") {
                    content_length = rest.trim().parse().ok();
                }
                if lower.trim() == "expect: 100-continue" {
                    expect_continue = true;
                }
            }
            break;
        }
    }

    if expect_continue {
        let _ = stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n");
        let _ = stream.flush();
    }

    let head_text =
        String::from_utf8_lossy(&raw[..find_head_end(&raw).unwrap_or(raw.len())]).to_string();
    let header_end = find_head_end(&raw).unwrap_or(raw.len());
    let mut body = raw[header_end..].to_vec();
    let want = content_length.unwrap_or(0);
    while body.len() < want {
        let n = match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(_) => break,
        };
        body.extend_from_slice(&buf[..n]);
    }
    (String::from_utf8_lossy(&body).to_string(), head_text)
}

/// The offset of the blank line that ends the HTTP headers.
fn find_head_end(raw: &[u8]) -> Option<usize> {
    raw.windows(4)
        .position(|w| w == b"\r\n\r\n")
        .map(|pos| pos + 4)
}

/// A JSON string literal, quotes and all.
fn json_string(text: &str) -> String {
    let mut out = String::from("\"");
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("goot-replay-{}-{}", std::process::id(), name));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("temp dir");
    dir
}

/// A fixture with three branches and three scores, written as JSON.
fn fixture_json() -> String {
    r#"{
  "version": 1,
  "goal": "the service keeps serving",
  "ask": "Why does the API return 500 after deploy?",
  "keep": 2,
  "branches": [
    {"id": "b1", "text": "the deploy swapped the pool size", "persona": "a", "persona_name": "A"},
    {"id": "b2", "text": "the cache went cold", "persona": "b", "persona_name": "B"},
    {"id": "b3", "text": "the port was taken", "persona": "c", "persona_name": "C"}
  ],
  "scores": [
    {"branch_id": "b1", "total": 8.0, "dims": {}, "weakest_link": "no evidence", "killer": "the swap is not in the diff"},
    {"branch_id": "b2", "total": 7.0, "dims": {}, "weakest_link": "cold cache is plausible", "killer": "a cold cache is not a 500"},
    {"branch_id": "b3", "total": 6.0, "dims": {}, "weakest_link": "nothing about the port", "killer": ""}
  ]
}"#
    .to_string()
}

/// Spawn the copied binary and collect its output.
///
/// A file that was just written can still be "text file busy" for a moment:
/// the kernel retires the write reference a little after the copy's file
/// descriptor is closed, so an exec that follows immediately can be
/// refused. That race has nothing to do with what is tested here, so the
/// spawn is retried briefly instead of failing the whole suite.
fn spawn_and_wait(bin: &PathBuf, args: &[String]) -> std::process::Output {
    let mut last_err = None;
    for attempt in 0..20 {
        match std::process::Command::new(bin).args(args).output() {
            Ok(output) => return output,
            Err(err) => {
                last_err = Some(err);
                std::thread::sleep(std::time::Duration::from_millis(25 * (attempt + 1)));
            }
        }
    }
    panic!("spawn goot: {:?}", last_err);
}

/// Run the binary against a config that points at `base_url`.
///
/// The binary is copied into the temp directory first: the tool looks for
/// its config next to its own path, so a copy in a clean directory has
/// exactly the config this test wrote and nothing else.
fn run_replay(dir: &PathBuf, base_url: &str, extra: &[&str]) -> (i32, String, String) {
    let bin = dir.join("goot");
    fs::copy(env!("CARGO_BIN_EXE_goot"), &bin).expect("copy the binary");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = fs::metadata(&bin).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&bin, perms).unwrap();
    }

    fs::write(
        dir.join("goot-config.json"),
        format!(
            "{{\"api_key\": \"test-key\", \"base_url\": \"{}\", \"model\": \"test-model\"}}",
            base_url
        ),
    )
    .expect("write config");

    let fixture_path = dir.join("fixture.json");
    fs::write(&fixture_path, fixture_json()).expect("write fixture");

    let mut args: Vec<String> = vec![
        "replay".to_string(),
        "--fixture".to_string(),
        fixture_path.to_string_lossy().to_string(),
        "--json".to_string(),
    ];
    for item in extra {
        args.push(item.to_string());
    }

    let output = spawn_and_wait(&bin, &args);
    (
        output.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&output.stdout).to_string(),
        String::from_utf8_lossy(&output.stderr).to_string(),
    )
}

#[test]
fn the_replayed_red_team_posts_to_the_server_and_reports_its_kills() {
    let dir = temp_dir("kills");
    let reply = r#"{"kills":[{"id":"b1","reason":"the swap is not in the diff"}],"objection":"the cache story is thin","weakest_link_of_merge":"the merge asserts a cause","verdict":"SURVIVES"}"#;
    let (base_url, seen) = fake_server(reply.to_string());

    let (code, stdout, stderr) = run_replay(&dir, &base_url, &[]);

    assert_eq!(code, 0, "replay should succeed; stderr was: {}", stderr);
    assert!(
        stdout.contains("\"id\":\"b1\""),
        "the kill should be in the JSON; stdout was: {}",
        stdout
    );
    assert!(
        stdout.contains("the swap is not in the diff"),
        "the reason should travel with the kill; stdout was: {}",
        stdout
    );
    assert!(
        stdout.contains("\"killed\":true"),
        "a kill with a reason is a kill; stdout was: {}",
        stdout
    );

    // The request really went over the socket, and it carried the shortlist.
    let request = seen
        .recv_timeout(std::time::Duration::from_secs(10))
        .expect("the server should have seen a request");
    assert!(
        request.body.contains("the deploy swapped the pool size"),
        "the request body should carry the branch texts; it was: {}",
        request.body
    );
    assert!(
        request.body.contains("test-model"),
        "the request body should name the model; it was: {}",
        request.body
    );
}

#[test]
fn the_objection_is_in_the_request_only_when_it_is_asked_for() {
    let dir = temp_dir("objection");
    let reply = r#"{"kills":[],"objection":"","weakest_link_of_merge":"","verdict":"SURVIVES"}"#;
    let (base_url, seen) = fake_server(reply.to_string());

    let (code, stdout, _stderr) = run_replay(&dir, &base_url, &[]);
    assert_eq!(code, 0);
    assert!(stdout.contains("\"objection_in_prompt\":true"));

    let request = seen
        .recv_timeout(std::time::Duration::from_secs(10))
        .expect("a request");
    assert!(
        request.body.contains("THE SCORING JUDGE'S OBJECTION TO b1"),
        "the judge's objection should be in the prompt; it was: {}",
        request.body
    );
    assert!(
        request.body.contains("the swap is not in the diff"),
        "the objection text should be in the prompt; it was: {}",
        request.body
    );
}

#[test]
fn without_the_objection_the_prompt_has_none() {
    let dir = temp_dir("no-objection");
    let reply = r#"{"kills":[],"objection":"","weakest_link_of_merge":"","verdict":"SURVIVES"}"#;
    let (base_url, seen) = fake_server(reply.to_string());

    let (code, stdout, _stderr) = run_replay(&dir, &base_url, &["--no-objection"]);
    assert_eq!(code, 0);
    assert!(stdout.contains("\"objection_in_prompt\":false"));

    let request = seen
        .recv_timeout(std::time::Duration::from_secs(10))
        .expect("a request");
    assert!(
        !request.body.contains("THE SCORING JUDGE'S OBJECTION"),
        "no objection should reach the prompt; it was: {}",
        request.body
    );
}

#[test]
fn a_wider_shortlist_shows_more_branches_in_the_same_request() {
    let dir = temp_dir("width");
    let reply = r#"{"kills":[],"objection":"","weakest_link_of_merge":"","verdict":"SURVIVES"}"#;
    let (base_url, seen) = fake_server(reply.to_string());

    let (code, stdout, _stderr) = run_replay(&dir, &base_url, &["--shortlist", "3"]);
    assert_eq!(code, 0);
    assert!(stdout.contains("\"shortlist_width\":3"));

    let request = seen
        .recv_timeout(std::time::Duration::from_secs(10))
        .expect("a request");
    assert!(
        request.body.contains("the port was taken"),
        "the third branch should be on the shortlist; it was: {}",
        request.body
    );
}
