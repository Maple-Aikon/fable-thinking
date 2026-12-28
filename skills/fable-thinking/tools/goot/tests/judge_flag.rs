//! What `--judge` does, and what it refuses to do.
//!
//! A judge file is a score produced outside this binary. It replaces the
//! SCORING stage of the commands that score branches — and nothing else.
//! Two failure modes are checked here, because both read as "the judge was
//! used" while the opposite is true:
//!
//! 1. a flag that is swallowed and changes nothing (the old bug: `merge`
//!    parsed `--judge` and ignored it, so the scores were the heuristic's
//!    while the user believed they were the judge's);
//! 2. a judge file used where it does not apply, which would be silently
//!    ignored and read as "the judge was consulted".

use std::fs;
use std::path::{Path, PathBuf};

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("goot-judgeflag-{}-{}", std::process::id(), name));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("temp dir");
    dir
}

/// The dimensions of a branch the outside judge disliked.
const WEAK_DIMS: &str =
    r#"{"goal_fidelity":1,"mechanism":1,"evidence":1,"risk":1,"cost":1,"novelty":1}"#;
/// The dimensions of a branch the outside judge liked.
const GOOD_DIMS: &str =
    r#"{"goal_fidelity":5,"mechanism":5,"evidence":5,"risk":4,"cost":4,"novelty":5}"#;

/// Two candidates and a judge file that scores the SECOND one higher.
///
/// The first candidate has more words and more markers, so the heuristic
/// scorer would rank it first. A run that uses the judge file must rank
/// the other one first — that is the whole point of the flag, and it is
/// what a swallowed flag would get wrong.
fn judge_file_ranks_the_second_candidate_first(name: &str) -> (PathBuf, PathBuf, PathBuf) {
    let dir = temp_dir(name);
    let first = dir.join("first.md");
    let second = dir.join("second.md");
    fs::write(
        &first,
        "Because the pool was resized, the cache went cold therefore the service fails unless \
         rollback is verified. The cheapest reversible fix is to restore the previous pool size, \
         which was measured and observed in the log output.",
    )
    .unwrap();
    fs::write(&second, "Turn it off and on again.").unwrap();
    let judge = dir.join("judges.json");
    fs::write(
        &judge,
        format!(
            r#"{{"judge":"external:agent","scores":[
                {{"branch_id":"c1","dims":{},"source":"LLM_JUDGE","weakest_link":"the story is plausible"}},
                {{"branch_id":"c2","dims":{},"source":"LLM_JUDGE","weakest_link":"no rollback plan"}}]}}"#,
            WEAK_DIMS, GOOD_DIMS
        ),
    )
    .unwrap();
    (first, second, judge)
}

/// Run the binary in a throwaway directory whose config has no key.
///
/// The config sits next to the binary: `goot` reads `goot-config.json`
/// from the directory of the binary itself.
fn run_bin_isolated_with_config(name: &str, args: &[&str]) -> (i32, String, String) {
    let dir = temp_dir(name);
    let bin = dir.join("goot");
    fs::copy(env!("CARGO_BIN_EXE_goot"), &bin).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = fs::metadata(&bin).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&bin, perms).unwrap();
    }
    fs::write(
        dir.join("goot-config.json"),
        "{\n  \"api_key\": \"\",\n  \"base_url\": \"http://127.0.0.1:1/v1\",\n  \"model\": \"m\"\n}\n",
    )
    .unwrap();

    let mut last_err = None;
    for attempt in 0..20 {
        match std::process::Command::new(&bin)
            .args(args)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
        {
            Ok(child) => {
                let out = child.wait_with_output().expect("wait");
                return (
                    out.status.code().unwrap_or(-1),
                    String::from_utf8_lossy(&out.stdout).to_string(),
                    String::from_utf8_lossy(&out.stderr).to_string(),
                );
            }
            Err(err) => {
                last_err = Some(err);
                std::thread::sleep(std::time::Duration::from_millis(25 * (attempt + 1)));
            }
        }
    }
    panic!("spawn goot: {:?}", last_err);
}

/// Run the binary in a throwaway directory that has NO config file yet.
///
/// This is the first run: the tool creates the file and then says what
/// it is about to do. The notice it prints must not contradict what
/// the command then does.
fn run_bin_isolated_without_config(name: &str, args: &[&str]) -> (i32, String, String) {
    let dir = temp_dir(name);
    let bin = dir.join("goot");
    fs::copy(env!("CARGO_BIN_EXE_goot"), &bin).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = fs::metadata(&bin).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&bin, perms).unwrap();
    }

    let mut last_err = None;
    for attempt in 0..20 {
        match std::process::Command::new(&bin)
            .args(args)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
        {
            Ok(child) => {
                let out = child.wait_with_output().expect("wait");
                return (
                    out.status.code().unwrap_or(-1),
                    String::from_utf8_lossy(&out.stdout).to_string(),
                    String::from_utf8_lossy(&out.stderr).to_string(),
                );
            }
            Err(err) => {
                last_err = Some(err);
                std::thread::sleep(std::time::Duration::from_millis(25 * (attempt + 1)));
            }
        }
    }
    panic!("spawn goot: {:?}", last_err);
}

fn merge_args<'a>(first: &'a Path, second: &'a Path, judge: &'a Path) -> Vec<&'a str> {
    vec![
        "merge",
        "--candidate",
        first.to_str().unwrap(),
        "--candidate",
        second.to_str().unwrap(),
        "--goal",
        "a working cache",
        "--judge",
        judge.to_str().unwrap(),
        "--keep",
        "1",
    ]
}

#[test]
fn merge_uses_the_scores_from_the_judge_file() {
    let (first, second, judge) = judge_file_ranks_the_second_candidate_first("merge-judge");

    let mut args = merge_args(&first, &second, &judge);
    args.push("--json");
    let (code, stdout, stderr) = run_bin_isolated_with_config("merge-judge-out", &args);

    // There is no model here, so the answer is not merged: the run is
    // degraded and says so. The scores, though, are the judge's.
    assert_eq!(
        code, 3,
        "a merge without a model must not pass as a clean success: {}",
        stderr
    );
    assert!(
        stdout.contains("\"source\":\"LLM_JUDGE\""),
        "the scores must come from the judge file: {}",
        stdout
    );
    assert!(
        stdout.contains("\"kept\":[\"c2\"]"),
        "the judge ranked c2 first, so c2 is the one that survives: {}",
        stdout
    );
}

#[test]
fn merge_says_that_the_answer_was_not_merged() {
    let (first, second, judge) = judge_file_ranks_the_second_candidate_first("merge-unmerged");

    let args = merge_args(&first, &second, &judge);
    let (_, _, stderr) = run_bin_isolated_with_config("merge-unmerged-out", &args);

    assert!(
        stderr.contains("unmerged"),
        "the tool must say the answer was not merged: {}",
        stderr
    );
    assert!(
        stderr.contains("cannot supply the merge") || stderr.contains("not merged by a model"),
        "the judge file supplies scores, not the synthesis: {}",
        stderr
    );
}

#[test]
fn merge_with_a_judge_file_keeps_the_candidate_the_judge_preferred() {
    let (first, second, judge) = judge_file_ranks_the_second_candidate_first("merge-prune");

    let mut args = merge_args(&first, &second, &judge);
    args.push("--json");
    args.push("--allow-degraded");
    let (code, stdout, stderr) = run_bin_isolated_with_config("merge-prune-out", &args);

    assert_eq!(code, 0, "stderr was: {}", stderr);
    // The answer is the best candidate, unmerged — but the best candidate
    // is the one the judge preferred, not the one the heuristic prefers.
    assert!(
        stdout.contains("\"kept\":[\"c2\"]"),
        "the judge's first choice must be the one that survives: {}",
        stdout
    );
    assert!(
        stdout.contains("\"answer\":\"Turn it off and on again.\""),
        "the answer must be the candidate the judge preferred: {}",
        stdout
    );
}

#[test]
fn a_judge_file_that_misses_a_branch_is_an_error_for_merge_too() {
    let (first, second, judge) = judge_file_ranks_the_second_candidate_first("merge-missing");
    // A file with a score for one branch only: the other has none.
    fs::write(
        &judge,
        format!(
            r#"[{{"branch_id":"c1","dims":{},"source":"LLM_JUDGE"}}]"#,
            WEAK_DIMS
        ),
    )
    .unwrap();

    let args = merge_args(&first, &second, &judge);
    let (code, _, stderr) = run_bin_isolated_with_config("merge-missing-out", &args);
    assert_eq!(
        code, 2,
        "a missing score must be an error, not a silent drop: {}",
        stderr
    );
    assert!(
        stderr.contains("no score for branch"),
        "the error must name the branch: {}",
        stderr
    );
}

#[test]
fn judge_is_not_available_for_a_command_that_does_not_score() {
    let dir = temp_dir("judge-rank");
    let judge = dir.join("judges.json");
    fs::write(&judge, "[]").unwrap();
    let scores = dir.join("scores.json");
    fs::write(&scores, "[]").unwrap();

    let (code, _, stderr) = run_bin_isolated_with_config(
        "judge-rank-out",
        &[
            "rank",
            "--scores",
            scores.to_str().unwrap(),
            "--judge",
            judge.to_str().unwrap(),
        ],
    );
    assert_eq!(
        code, 2,
        "a flag that changes nothing must not pass silently"
    );
    assert!(
        stderr.contains("--judge is not available"),
        "the error must name the flag: {}",
        stderr
    );
    assert!(
        stderr.contains("score") && stderr.contains("merge"),
        "the error must say where the flag does work: {}",
        stderr
    );
}

#[test]
fn judge_is_not_available_for_the_offline_commands_either() {
    for command in ["floor", "rubric", "selftest", "validate", "shape"] {
        let dir = temp_dir(&format!("judge-{}", command));
        let judge = dir.join("judges.json");
        fs::write(&judge, "[]").unwrap();
        let (code, _, stderr) = run_bin_isolated_with_config(
            &format!("judge-{}-out", command),
            &[command, "--judge", judge.to_str().unwrap()],
        );
        assert_eq!(code, 2, "'{}' must reject --judge", command);
        assert!(
            stderr.contains("--judge is not available"),
            "'{}' must say why: {}",
            command,
            stderr
        );
    }
}

#[test]
fn judge_and_no_llm_contradict_each_other_for_merge_as_well() {
    let (first, second, judge) = judge_file_ranks_the_second_candidate_first("merge-nollm");

    let mut args = merge_args(&first, &second, &judge);
    args.push("--no-llm");
    let (code, _, stderr) = run_bin_isolated_with_config("merge-nollm-out", &args);
    assert_eq!(code, 2);
    assert!(
        stderr.contains("contradict"),
        "the error must explain the contradiction: {}",
        stderr
    );
}

#[test]
fn the_first_run_notice_does_not_claim_the_heuristic_is_the_scorer() {
    // The first run creates the config file and prints what it is about
    // to do. With a judge file the scores are NOT the heuristic's, so a
    // notice that says "the heuristic scorer" would be a lie about the
    // run that is starting right now.
    let (first, second, judge) = judge_file_ranks_the_second_candidate_first("merge-first-run");
    let mut args = merge_args(&first, &second, &judge);
    args.push("--json");
    let (_, _, stderr) = run_bin_isolated_without_config("merge-first-run-out", &args);

    assert!(
        !stderr.contains("heuristic scorer"),
        "the first-run notice must not claim the heuristic scored the branches: {}",
        stderr
    );
    assert!(
        stderr.contains("judge file"),
        "the notice must say where the scores come from: {}",
        stderr
    );
}

#[test]
fn the_first_run_notice_for_score_with_a_judge_file_does_not_claim_the_heuristic() {
    let dir = temp_dir("score-first-run");
    let judge = dir.join("judges.json");
    fs::write(
        &judge,
        format!(
            r#"{{"judge":"external:agent","scores":[
                {{"branch_id":"c1","dims":{},"source":"LLM_JUDGE"}},
                {{"branch_id":"c2","dims":{},"source":"LLM_JUDGE"}}]}}"#,
            GOOD_DIMS, WEAK_DIMS
        ),
    )
    .unwrap();
    let c1 = dir.join("c1.md");
    let c2 = dir.join("c2.md");
    fs::write(
        &c1,
        "Because the pool was resized, the cache went cold therefore the service fails.",
    )
    .unwrap();
    fs::write(&c2, "Turn it off and on again.").unwrap();

    let (code, _, stderr) = run_bin_isolated_without_config(
        "score-first-run-out",
        &[
            "score",
            "--candidate",
            c1.to_str().unwrap(),
            "--candidate",
            c2.to_str().unwrap(),
            "--judge",
            judge.to_str().unwrap(),
        ],
    );
    assert_eq!(code, 0, "the score itself must succeed: {}", stderr);
    assert!(
        !stderr.contains("heuristic scorer"),
        "the first-run notice must not claim the heuristic scored the branches: {}",
        stderr
    );
    assert!(
        stderr.contains("judge file"),
        "the notice must say where the scores come from: {}",
        stderr
    );
}
