//! The parity gate: every golden vector must produce the oracle's **exact
//! stdout bytes**.
//!
//! The golden file holds the Python oracle's own stdout for each case, so
//! the comparison is a **byte** comparison -- not a field-by-field one.
//! A field-by-field comparison would pass a port that prints a compact
//! one-liner, or raw UTF-8, or `1` where the oracle says `1.0`, or a
//! missing trailing newline. Those are exactly the defects this port is
//! most likely to have, so the test compares the bytes.
//!
//! The golden file is the **CI contract**: it needs no Python. The deeper
//! randomised check lives in `tests/parity/check_parity.py`, which does
//! need the oracle and is therefore a local tool.

use std::fs;
use std::path::PathBuf;

use goot::json::Json;
use goot::thought_score::{parse_batch, render_document, score_batch};

fn golden_path() -> PathBuf {
    // tests/thought_score.rs -> tests/golden/thought_score_vectors.json
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden/thought_score_vectors.json")
}

/// Score one batch and render it exactly as the oracle prints it.
fn render_batch(input: &str) -> Result<String, String> {
    let batch = parse_batch(input).map_err(|err| err.to_string())?;
    let result = score_batch(
        batch.task_type,
        &batch.thoughts,
        &batch.threshold,
        &batch.max_keep,
    );
    Ok(render_document(&result).to_python_pretty())
}

#[test]
fn every_golden_vector_produces_the_oracles_exact_bytes() {
    let path = golden_path();
    let raw = fs::read_to_string(&path)
        .unwrap_or_else(|err| panic!("cannot read {}: {}", path.display(), err));
    let cases = Json::parse(&raw)
        .unwrap_or_else(|err| panic!("cannot parse {}: {}", path.display(), err));
    let cases = match cases {
        Json::Arr(items) => items,
        other => panic!("the golden file must hold an array, got {:?}", other),
    };
    assert!(
        !cases.is_empty(),
        "the golden file holds no cases -- did the generator run?"
    );

    let mut failures: Vec<String> = Vec::new();
    for case in &cases {
        let name = case
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("<unnamed>")
            .to_string();
        let input = case
            .get("input")
            .and_then(|v| v.as_str())
            .unwrap_or_else(|| panic!("case {} has no input", name))
            .to_string();
        let expected = case
            .get("expected_stdout")
            .and_then(|v| v.as_str())
            .unwrap_or_else(|| panic!("case {} has no expected_stdout", name))
            .to_string();

        match render_batch(&input) {
            Ok(got) => {
                if got != expected {
                    failures.push(format!(
                        "case {}:
  expected ({} bytes): {:?}
  got      ({} bytes): {:?}",
                        name,
                        expected.len(),
                        expected,
                        got.len(),
                        got
                    ));
                }
            }
            Err(err) => {
                failures.push(format!("case {}: the port rejected it: {}", name, err));
            }
        }
    }

    assert!(
        failures.is_empty(),
        "{} of {} golden vectors diverged from the oracle:

{}",
        failures.len(),
        cases.len(),
        failures.join("

")
    );
}

/// The golden file must stay in step with the oracle's own output.
///
/// This test is the same check as above, but it also asserts that the
/// fixture is not empty and that every case has a name -- a truncated
/// fixture would otherwise pass silently.
#[test]
fn the_golden_file_is_complete() {
    let path = golden_path();
    let raw = fs::read_to_string(&path).expect("the golden file must exist");
    let cases = match Json::parse(&raw).expect("the golden file must parse") {
        Json::Arr(items) => items,
        other => panic!("the golden file must hold an array, got {:?}", other),
    };
    assert!(cases.len() >= 80, "expected the full vector set, got {}", cases.len());
    for case in &cases {
        assert!(
            case.get("name").and_then(|v| v.as_str()).is_some(),
            "every case needs a name"
        );
        assert!(
            case.get("expected_stdout").and_then(|v| v.as_str()).is_some(),
            "every case needs an expected_stdout"
        );
    }
}
