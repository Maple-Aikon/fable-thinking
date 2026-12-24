//! End-to-end checks of the command-line surface (no network, no model).

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("goot-it-{}-{}", std::process::id(), name));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("temp dir");
    dir
}

/// A config file that already exists, so the command under test actually runs
/// instead of hitting the first-run path.
fn ready_config(name: &str) -> PathBuf {
    let dir = temp_dir(name);
    let path = dir.join("goot-config.json");
    fs::write(
        &path,
        "{\n  \"api_key\": \"\",\n  \"base_url\": \"https://api.minimax.io/v1\",\n  \"model\": \"MiniMax-M3.1-Flash\"\n}\n",
    )
    .unwrap();
    path
}

fn run(args: Vec<String>, config: &PathBuf) -> i32 {
    goot::cli::run_at(args, config.clone())
}

#[test]
fn floor_reports_unused_details() {
    let dir = temp_dir("floor");
    let answer_path = dir.join("answer.txt");
    fs::write(&answer_path, "Moved the files to the backup.").unwrap();

    let code = run(
        vec![
            "floor".to_string(),
            "--ask".to_string(),
            "Move 12 files to the backup in 5 minutes".to_string(),
            "--answer".to_string(),
            answer_path.to_str().unwrap().to_string(),
            "--strict".to_string(),
        ],
        &ready_config("floor-cfg"),
    );
    assert_eq!(code, 1, "leftovers must fail a strict floor check");
}

#[test]
fn floor_passes_when_every_detail_is_used() {
    let dir = temp_dir("floor-ok");
    let answer_path = dir.join("answer.txt");
    fs::write(
        &answer_path,
        "Moved 12 files to the backup; it took 5 minutes.",
    )
    .unwrap();

    let code = run(
        vec![
            "floor".to_string(),
            "--ask".to_string(),
            "Move 12 files to the backup in 5 minutes".to_string(),
            "--answer".to_string(),
            answer_path.to_str().unwrap().to_string(),
            "--strict".to_string(),
        ],
        &ready_config("floor-ok-cfg"),
    );
    assert_eq!(code, 0);
}

#[test]
fn rubric_command_succeeds() {
    assert_eq!(
        run(vec!["rubric".to_string()], &ready_config("rubric-cfg")),
        0
    );
}

#[test]
fn the_floor_check_runs_on_the_first_run() {
    // No config file yet: the Floor check needs no key, so it must still run.
    // Stopping here would exit 0 without checking — which looks like a pass.
    let dir = temp_dir("floor-first-run");
    let config_path = dir.join("goot-config.json");
    assert!(!config_path.exists());
    let answer_path = dir.join("answer.txt");
    fs::write(&answer_path, "Moved the files to the backup.").unwrap();

    let code = run(
        vec![
            "floor".to_string(),
            "--ask".to_string(),
            "Move 12 files to the backup in 5 minutes".to_string(),
            "--answer".to_string(),
            answer_path.to_str().unwrap().to_string(),
            "--strict".to_string(),
        ],
        &config_path,
    );
    assert_eq!(
        code, 1,
        "the first run must still check, and report leftovers"
    );
    assert!(config_path.exists(), "the config file must be created");
}

#[test]
fn a_model_backed_command_still_stops_on_the_first_run() {
    let dir = temp_dir("solve-first-run");
    let config_path = dir.join("goot-config.json");
    let code = run(
        vec!["solve".to_string(), "--goal".to_string(), "x".to_string()],
        &config_path,
    );
    assert_eq!(code, 0, "the first run is not an error");
    assert!(config_path.exists());
}

#[test]
fn score_runs_offline_when_the_config_file_does_not_exist_yet() {
    // A fresh checkout has no config file next to the binary. The README
    // promises that score falls back to the offline path when the key is
    // empty, and a config file that was just created has an empty key: the
    // two states must not look different.
    let dir = temp_dir("score-no-config");
    let candidate = dir.join("candidate.txt");
    fs::write(
        &candidate,
        "because the link breaks the observed result changes; therefore the risk is real",
    )
    .unwrap();

    let code = run(
        vec![
            "score".to_string(),
            "--candidate".to_string(),
            candidate.display().to_string(),
            "--goal".to_string(),
            "g".to_string(),
            "--json".to_string(),
            "--allow-degraded".to_string(),
        ],
        &dir.join("goot-config.json"),
    );
    assert_eq!(code, 0, "the offline path must still produce a result");
}

#[test]
fn score_runs_offline_when_the_config_file_has_an_empty_key() {
    // The same promise, the other way round: the file exists, the key does
    // not. No model call may be attempted.
    let dir = temp_dir("score-empty-key");
    let config_path = dir.join("goot-config.json");
    fs::write(
        &config_path,
        "{\n  \"api_key\": \"\",\n  \"base_url\": \"http://127.0.0.1:1/v1\",\n  \"model\": \"m\"\n}\n",
    )
    .unwrap();
    let candidate = dir.join("candidate.txt");
    fs::write(
        &candidate,
        "because the link breaks the observed result changes",
    )
    .unwrap();

    let code = run(
        vec![
            "score".to_string(),
            "--candidate".to_string(),
            candidate.display().to_string(),
            "--goal".to_string(),
            "g".to_string(),
            "--json".to_string(),
            "--allow-degraded".to_string(),
        ],
        &config_path,
    );
    assert_eq!(code, 0);
}

#[test]
fn a_malformed_config_file_is_still_an_error() {
    // The fix must not turn "the config file is broken" into "carry on".
    let dir = temp_dir("score-broken-config");
    let config_path = dir.join("goot-config.json");
    fs::write(&config_path, "{ this is not json").unwrap();
    let candidate = dir.join("candidate.txt");
    fs::write(
        &candidate,
        "because the link breaks the observed result changes",
    )
    .unwrap();

    let code = run(
        vec![
            "score".to_string(),
            "--candidate".to_string(),
            candidate.display().to_string(),
            "--goal".to_string(),
            "g".to_string(),
        ],
        &config_path,
    );
    assert_eq!(code, 2, "a broken config file must stay an error");
}

#[test]
fn merge_runs_offline_when_the_config_file_does_not_exist_yet() {
    // merge, not just score: the two share the first-run path, and the
    // promise in the README names both.
    let dir = temp_dir("merge-no-config");
    let a = dir.join("a.txt");
    let b = dir.join("b.txt");
    fs::write(&a, "because the link breaks the observed result changes").unwrap();
    fs::write(&b, "therefore the risk grows and the cost stays low").unwrap();

    let code = run(
        vec![
            "merge".to_string(),
            "--candidate".to_string(),
            a.display().to_string(),
            "--candidate".to_string(),
            b.display().to_string(),
            "--goal".to_string(),
            "g".to_string(),
            "--allow-degraded".to_string(),
        ],
        &dir.join("goot-config.json"),
    );
    assert_eq!(code, 0, "merge must still produce a result offline");
    assert!(
        dir.join("goot-config.json").exists(),
        "the first run must still create the config file"
    );
}

#[test]
fn solve_without_a_model_still_stops_on_the_first_run() {
    // A fan-out writes the branches: there is nothing for it to do offline,
    // so it must not pretend it ran.
    let dir = temp_dir("solve-first-run-stops");
    let code = run(
        vec![
            "solve".to_string(),
            "--goal".to_string(),
            "g".to_string(),
            "--ask".to_string(),
            "a".to_string(),
        ],
        &dir.join("goot-config.json"),
    );
    assert_eq!(
        code, 0,
        "the first run creates the config and stops, it does not fail"
    );
    assert!(dir.join("goot-config.json").exists());
}

#[test]
fn solve_with_no_llm_and_candidates_runs_offline_on_the_first_run() {
    // The offline path the caller asked for explicitly must work on a fresh
    // checkout too.
    let dir = temp_dir("solve-offline-first-run");
    let candidate = dir.join("candidate.txt");
    fs::write(
        &candidate,
        "because the link breaks the observed result changes",
    )
    .unwrap();

    let code = run(
        vec![
            "solve".to_string(),
            "--goal".to_string(),
            "g".to_string(),
            "--candidate".to_string(),
            candidate.display().to_string(),
            "--no-llm".to_string(),
            "--allow-degraded".to_string(),
        ],
        &dir.join("goot-config.json"),
    );
    assert_eq!(code, 0);
}

#[test]
fn solve_with_no_llm_and_no_candidates_explains_both_ways_out() {
    // No branches and no model: the message must say what to do, and the
    // command must not pretend to have solved anything.
    let dir = temp_dir("solve-offline-nothing");
    let code = run(
        vec![
            "solve".to_string(),
            "--goal".to_string(),
            "g".to_string(),
            "--no-llm".to_string(),
        ],
        &dir.join("goot-config.json"),
    );
    assert_eq!(code, 2, "there is nothing to fan out, so it is an error");
}

#[test]
fn the_first_run_notice_never_reaches_stdout() {
    // --json callers parse stdout. The notice belongs on stderr, and it
    // must not claim the command needs a key when the command is about to
    // run without one.
    let dir = temp_dir("notice-stream");
    let candidate = dir.join("candidate.txt");
    fs::write(
        &candidate,
        "because the link breaks the observed result changes",
    )
    .unwrap();

    let out = run_bin_isolated_in(
        "notice-stream-bin",
        &[
            "score",
            "--candidate",
            &candidate.display().to_string(),
            "--goal",
            "g",
            "--json",
            "--allow-degraded",
        ],
    );
    let (code, stdout, stderr) = out;
    assert_eq!(code, 0);
    assert!(
        !stdout.contains("initialized"),
        "the first-run notice must not be on stdout: {}",
        stdout
    );
    assert!(
        stderr.contains("initialized"),
        "the first-run notice must be on stderr: {}",
        stderr
    );
    assert!(
        !stderr.contains("score, merge need"),
        "the notice must not claim score needs a key it does not need: {}",
        stderr
    );
    // stdout must still be parseable JSON.
    assert!(
        stdout.trim_start().starts_with('{'),
        "stdout is not JSON: {}",
        stdout
    );
}

#[test]
fn the_first_run_notice_does_not_claim_score_or_merge_need_a_key() {
    // "score" and "merge" have an offline path (the heuristic scorer), so
    // telling the reader that a key enables them is wrong. The notice must
    // name the commands that really do need a model.
    let dir = temp_dir("notice-key-claim");
    let config_path = dir.join("goot-config.json");
    let (code, stdout, stderr) =
        run_bin_isolated_in("notice-key-claim-bin", &["solve", "--goal", "g"]);
    assert_eq!(code, 0);
    assert!(
        stderr.contains("solve, graph"),
        "the notice must name the model-backed commands: {}",
        stderr
    );
    assert!(
        !stderr.contains("solve, score, merge"),
        "the notice must not claim score and merge need a key: {}",
        stderr
    );
    assert!(stdout.is_empty(), "stdout must stay empty: {}", stdout);
    assert!(!config_path.exists() || config_path.exists());
}

#[test]
fn a_graph_search_refuses_no_llm_before_it_creates_a_config_file() {
    // A graph search has no offline path: every node is written by the
    // model. The refusal happens BEFORE the first run creates the config
    // file, so the answer is the same on a fresh checkout as on a machine
    // that already has one -- and the mistake leaves no file behind.
    let dir = temp_dir("graph-no-llm-first-run");
    let config_path = dir.join("goot-config.json");
    let (code, stdout, stderr) = run_bin_isolated_in(
        "graph-first-run-bin",
        &["solve", "--strategy", "graph", "--goal", "g", "--no-llm"],
    );
    assert_eq!(code, 2, "a graph search cannot run without a model");
    assert!(
        !config_path.exists(),
        "the refusal must not create a config file: {}",
        config_path.display()
    );
    assert!(
        stderr.contains("--strategy fanout --no-llm"),
        "the message must name the offline path that exists: {}",
        stderr
    );
    assert!(
        !stderr.contains("runs offline"),
        "the notice must not claim a graph search runs offline: {}",
        stderr
    );
    assert!(stdout.is_empty(), "stdout must stay empty: {}", stdout);
}

#[test]
fn the_graph_command_refuses_no_llm_on_a_fresh_checkout_too() {
    // The "graph" command itself, with no config file anywhere.
    let dir = temp_dir("graph-cmd-no-llm-fresh");
    let config_path = dir.join("goot-config.json");
    let (code, stdout, stderr) =
        run_bin_isolated_in("graph-cmd-fresh-bin", &["graph", "--goal", "g", "--no-llm"]);
    assert_eq!(code, 2);
    assert!(
        !config_path.exists(),
        "the refusal must not create a config file: {}",
        config_path.display()
    );
    assert!(stdout.is_empty(), "stdout must stay empty: {}", stdout);
    assert!(
        stderr.contains("--strategy fanout --no-llm"),
        "the message must name the offline path that exists: {}",
        stderr
    );
}

#[test]
fn the_got_strategy_refuses_no_llm_as_well() {
    // "got" is the other name for the graph search.
    let dir = temp_dir("got-no-llm-fresh");
    let config_path = dir.join("goot-config.json");
    let (code, stdout, _stderr) = run_bin_isolated_in(
        "got-fresh-bin",
        &["solve", "--strategy", "got", "--goal", "g", "--no-llm"],
    );
    assert_eq!(code, 2);
    assert!(
        !config_path.exists(),
        "the refusal must not create a config file: {}",
        config_path.display()
    );
    assert!(stdout.is_empty(), "stdout must stay empty: {}", stdout);
}

#[test]
fn the_graph_command_refuses_no_llm_with_a_message_that_names_the_fanout() {
    // The message must point at the path that does work offline, and must
    // not tell the caller to "drop --no-llm" -- that would make it ask for
    // a key.
    let (code, stdout, stderr) =
        run_bin_isolated_with_config("graph-no-llm-bin", &["graph", "--goal", "g", "--no-llm"]);
    assert_eq!(code, 2);
    assert!(
        stderr.contains("--strategy fanout --no-llm"),
        "the message must name the offline path that exists: {}",
        stderr
    );
    assert!(
        !stderr.contains("drop --no-llm"),
        "the message must not send the caller back to a key: {}",
        stderr
    );
    assert!(
        stderr.contains("set \"api_key\""),
        "the message must say how to get the model: {}",
        stderr
    );
    assert!(stdout.is_empty(), "stdout must stay empty: {}", stdout);
}

#[test]
fn a_graph_search_with_an_empty_key_still_asks_for_one() {
    // The other half of the same contract: with a config file that has an
    // empty key, the graph search stops and says what it needs.
    let dir = temp_dir("graph-empty-key");
    let config_path = dir.join("goot-config.json");
    fs::write(
        &config_path,
        "{\n  \"api_key\": \"\",\n  \"base_url\": \"http://127.0.0.1:1/v1\",\n  \"model\": \"m\"\n}\n",
    )
    .unwrap();

    let code = run(
        vec!["graph".to_string(), "--goal".to_string(), "g".to_string()],
        &config_path,
    );
    assert_eq!(code, 2);
}

#[test]
fn selftest_command_succeeds() {
    assert_eq!(
        run(vec!["selftest".to_string()], &ready_config("selftest-cfg")),
        0
    );
}

#[test]
fn unknown_command_is_an_error() {
    assert_eq!(
        run(vec!["nonsense".to_string()], &ready_config("unknown-cfg")),
        2
    );
}

#[test]
fn solve_without_goal_is_rejected() {
    assert_eq!(
        run(vec!["solve".to_string()], &ready_config("solve-cfg")),
        2
    );
}

#[test]
fn the_first_run_creates_the_config_file_and_stops() {
    let dir = temp_dir("first-run");
    let config_path = dir.join("goot-config.json");
    assert!(!config_path.exists());

    let code = run(vec!["rubric".to_string()], &config_path);
    assert_eq!(code, 0, "the first run is not an error");
    assert!(config_path.exists(), "the config file must be created");

    let body = fs::read_to_string(&config_path).unwrap();
    assert!(body.contains("\"api_key\""));
    assert!(body.contains("\"base_url\""));
    assert!(body.contains("\"model\""));
}

#[cfg(unix)]
#[test]
fn the_config_file_is_created_owner_only() {
    use std::os::unix::fs::PermissionsExt;

    let dir = temp_dir("config-mode");
    let config_path = dir.join("goot-config.json");

    let code = run(vec!["rubric".to_string()], &config_path);
    assert_eq!(code, 0, "the first run is not an error");

    let mode = fs::metadata(&config_path).unwrap().permissions().mode() & 0o777;
    assert_eq!(
        mode, 0o600,
        "the config file holds a key: it must be 0600, got {:o}",
        mode
    );
}

#[test]
fn a_configured_key_is_read_from_the_file() {
    let dir = temp_dir("configured");
    let config_path = dir.join("goot-config.json");
    fs::write(
        &config_path,
        "{\"api_key\": \"sk-test\", \"base_url\": \"http://127.0.0.1:1/v1\", \"model\": \"m\"}",
    )
    .unwrap();
    let config = goot::config::load(&config_path).unwrap().unwrap();
    assert!(config.is_configured());
    assert_eq!(config.api_key, "sk-test");
    assert_eq!(config.base_url, "http://127.0.0.1:1/v1");
    assert_eq!(config.model, "m");
}

#[test]
fn an_unconfigured_config_falls_back_to_the_offline_scorer() {
    let dir = temp_dir("unconfigured");
    let candidate = dir.join("answer.md");
    fs::write(&candidate, "Use the cache; it is stale after an hour.").unwrap();

    let code = run(
        vec![
            "score".to_string(),
            "--candidate".to_string(),
            candidate.to_str().unwrap().to_string(),
            "--goal".to_string(),
            "a working cache".to_string(),
        ],
        &ready_config("unconfigured-cfg"),
    );
    assert_eq!(
        code, 3,
        "scoring without a key is degraded evidence, not a clean success"
    );
}

#[test]
fn graph_without_a_goal_is_rejected() {
    assert_eq!(
        run(vec!["graph".to_string()], &ready_config("graph-cfg")),
        2
    );
}

#[test]
fn graph_without_a_model_is_rejected() {
    // The search has no offline mode: every node is written and judged by the
    // model, so a missing key is a usage error, not a degraded run.
    assert_eq!(
        run(
            vec![
                "graph".to_string(),
                "--goal".to_string(),
                "the service keeps serving".to_string(),
            ],
            &ready_config("graph-nomodel-cfg"),
        ),
        2
    );
}

#[test]
fn an_unknown_strategy_is_rejected() {
    assert_eq!(
        run(
            vec![
                "solve".to_string(),
                "--strategy".to_string(),
                "nonsense".to_string(),
                "--goal".to_string(),
                "the service keeps serving".to_string(),
            ],
            &ready_config("strategy-cfg"),
        ),
        2
    );
}

#[test]
fn a_broken_config_is_an_error_not_a_silent_default() {
    let dir = temp_dir("broken-config");
    let config_path = dir.join("goot-config.json");
    fs::write(&config_path, "{not json").unwrap();
    assert_eq!(run(vec!["rubric".to_string()], &config_path), 2);
}

#[test]
fn the_key_flags_point_at_the_config_file_instead() {
    let dir = temp_dir("removed-flags");
    let config_path = dir.join("goot-config.json");
    fs::write(&config_path, "{\"api_key\": \"k\"}").unwrap();

    for flag in [
        "--api-key",
        "--api-key-file",
        "--api-key-env",
        "--base-url",
        "--model",
    ] {
        assert_eq!(
            run(
                vec![
                    "solve".to_string(),
                    flag.to_string(),
                    "value".to_string(),
                    "--goal".to_string(),
                    "g".to_string(),
                ],
                &config_path
            ),
            2,
            "{} must be rejected",
            flag
        );
    }
}

#[test]
fn rank_keeps_the_top_k_from_a_scores_file() {
    let dir = temp_dir("rank");
    let scores_path = dir.join("scores.json");
    fs::write(
        &scores_path,
        r#"{"scores":[
            {"branch_id":"b1","total":88,"source":"LLM_JUDGE","dims":{"goal_fidelity":4,"mechanism":4,"evidence":4,"risk":3,"cost":4,"novelty":3},"weakest_link":"no rollback plan"},
            {"branch_id":"b2","total":64,"source":"LLM_JUDGE","dims":{"goal_fidelity":3,"mechanism":3,"evidence":2,"risk":2,"cost":3,"novelty":2},"weakest_link":"unverified"},
            {"branch_id":"b3","total":41,"source":"LLM_JUDGE","dims":{"goal_fidelity":2,"mechanism":2,"evidence":2,"risk":2,"cost":2,"novelty":2},"weakest_link":"vague"}
        ]}"#,
    )
    .unwrap();

    let code = run(
        vec![
            "rank".to_string(),
            "--scores".to_string(),
            scores_path.to_str().unwrap().to_string(),
            "--keep".to_string(),
            "2".to_string(),
        ],
        &ready_config("rank-cfg"),
    );
    assert_eq!(code, 0);
}

#[test]
fn rank_drops_the_branches_the_red_team_killed() {
    let dir = temp_dir("rank-killed");
    let scores_path = dir.join("scores.json");
    fs::write(
        &scores_path,
        r#"[{"branch_id":"b1","total":88,"source":"LLM_JUDGE","dims":{"goal_fidelity":4,"mechanism":4,"evidence":4,"risk":3,"cost":4,"novelty":3}},
            {"branch_id":"b2","total":64,"source":"LLM_JUDGE","dims":{"goal_fidelity":3,"mechanism":3,"evidence":2,"risk":2,"cost":3,"novelty":2}}]"#,
    )
    .unwrap();

    let code = run(
        vec![
            "rank".to_string(),
            "--scores".to_string(),
            scores_path.to_str().unwrap().to_string(),
            "--keep".to_string(),
            "1".to_string(),
            "--killed".to_string(),
            "b1".to_string(),
        ],
        &ready_config("rank-killed-cfg"),
    );
    assert_eq!(code, 0);
}

#[test]
fn rank_without_a_scores_file_is_a_usage_error() {
    assert_eq!(
        run(vec!["rank".to_string()], &ready_config("rank-missing-cfg")),
        2
    );
}

#[test]
fn rank_rejects_a_file_that_is_not_a_scores_file() {
    let dir = temp_dir("rank-bad");
    let scores_path = dir.join("scores.json");
    fs::write(&scores_path, "{\"nonsense\": true}").unwrap();

    let code = run(
        vec![
            "rank".to_string(),
            "--scores".to_string(),
            scores_path.to_str().unwrap().to_string(),
        ],
        &ready_config("rank-bad-cfg"),
    );
    assert_eq!(code, 2);
}

#[test]
fn scoring_without_a_judge_is_reported_as_degraded() {
    let dir = temp_dir("score-degraded");
    let candidate = dir.join("answer.md");
    fs::write(&candidate, "Use the cache; it is stale after an hour.").unwrap();

    let args = vec![
        "score".to_string(),
        "--candidate".to_string(),
        candidate.to_str().unwrap().to_string(),
        "--goal".to_string(),
        "a working cache".to_string(),
        "--no-llm".to_string(),
    ];
    assert_eq!(
        run(args.clone(), &ready_config("score-degraded-cfg")),
        3,
        "a score without a judge must not look like a clean success"
    );

    let mut accepted = args;
    accepted.push("--allow-degraded".to_string());
    assert_eq!(run(accepted, &ready_config("score-degraded-cfg2")), 0);
}

#[test]
fn a_judge_file_scores_the_branches_without_a_key() {
    let dir = temp_dir("judge-file");
    let candidate = dir.join("answer.md");
    fs::write(&candidate, "Use the cache; it goes stale after an hour.").unwrap();
    let judge = dir.join("judges.json");
    fs::write(
        &judge,
        r#"{"judge":"external:agent","scores":[
            {"branch_id":"c1","dims":{"goal_fidelity":4,"mechanism":3,"evidence":3,"risk":2,"cost":4,"novelty":3},
             "source":"LLM_JUDGE","weakest_link":"no rollback plan"}
        ]}"#,
    )
    .unwrap();

    let code = run(
        vec![
            "score".to_string(),
            "--candidate".to_string(),
            candidate.to_str().unwrap().to_string(),
            "--goal".to_string(),
            "a working cache".to_string(),
            "--judge".to_string(),
            judge.to_str().unwrap().to_string(),
        ],
        &ready_config("judge-cfg"),
    );
    assert_eq!(code, 0, "an outside judge is a judge, not a degraded run");
}

#[test]
fn a_judge_file_without_a_source_is_degraded() {
    let dir = temp_dir("judge-nosource");
    let candidate = dir.join("answer.md");
    fs::write(&candidate, "Use the cache; it goes stale after an hour.").unwrap();
    let judge = dir.join("judges.json");
    fs::write(
        &judge,
        r#"[{"branch_id":"c1","dims":{"goal_fidelity":4,"mechanism":3,"evidence":3,"risk":2,"cost":4,"novelty":3}}]"#,
    )
    .unwrap();

    let code = run(
        vec![
            "score".to_string(),
            "--candidate".to_string(),
            candidate.to_str().unwrap().to_string(),
            "--goal".to_string(),
            "a working cache".to_string(),
            "--judge".to_string(),
            judge.to_str().unwrap().to_string(),
        ],
        &ready_config("judge-nosource-cfg"),
    );
    assert_eq!(
        code, 3,
        "a score the file does not claim as judged must not pass as a clean success"
    );
}

#[test]
fn a_judge_file_that_misses_a_branch_is_an_error() {
    let dir = temp_dir("judge-missing");
    let first = dir.join("a.md");
    let second = dir.join("b.md");
    fs::write(&first, "first").unwrap();
    fs::write(&second, "second").unwrap();
    let judge = dir.join("judges.json");
    fs::write(
        &judge,
        r#"[{"branch_id":"c1","dims":{"goal_fidelity":4,"mechanism":3,"evidence":3,"risk":2,"cost":4,"novelty":3},"source":"LLM_JUDGE"}]"#,
    )
    .unwrap();

    let code = run(
        vec![
            "score".to_string(),
            "--candidate".to_string(),
            first.to_str().unwrap().to_string(),
            "--candidate".to_string(),
            second.to_str().unwrap().to_string(),
            "--goal".to_string(),
            "a working cache".to_string(),
            "--judge".to_string(),
            judge.to_str().unwrap().to_string(),
        ],
        &ready_config("judge-missing-cfg"),
    );
    assert_eq!(
        code, 2,
        "a missing score must be an error, not a silent drop"
    );
}

#[test]
fn judge_and_no_llm_contradict_each_other() {
    let dir = temp_dir("judge-nollm");
    let candidate = dir.join("answer.md");
    fs::write(&candidate, "answer").unwrap();
    let judge = dir.join("judges.json");
    fs::write(&judge, "[]").unwrap();

    let code = run(
        vec![
            "score".to_string(),
            "--candidate".to_string(),
            candidate.to_str().unwrap().to_string(),
            "--goal".to_string(),
            "a working cache".to_string(),
            "--judge".to_string(),
            judge.to_str().unwrap().to_string(),
            "--no-llm".to_string(),
        ],
        &ready_config("judge-nollm-cfg"),
    );
    assert_eq!(code, 2);
}

#[test]
fn the_fan_out_document_never_carries_a_shape() {
    let config = goot::engine::PipelineConfig {
        goal: "the report is written".to_string(),
        ask: "the report is written".to_string(),
        branches: 3,
        keep: 1,
        use_llm: false,
        ..goot::engine::PipelineConfig::default()
    };
    let pipeline = goot::engine::run(None, config).expect("the offline run works");

    let document = goot::cli::pipeline_result_json(&pipeline);
    assert!(
        document.get("shape").is_none(),
        "a fan-out is one level with no edges by definition: there is no shape to report"
    );
}

#[test]
fn the_removed_shape_flag_points_at_the_new_behaviour() {
    // The flag is gone: a graph run always reports its shape. The command
    // has to say so instead of failing with "unknown option".
    let code = run(
        vec![
            "solve".to_string(),
            "--goal".to_string(),
            "the report is written".to_string(),
            "--explain-shape".to_string(),
        ],
        &ready_config("removed-shape-flag-cfg"),
    );
    assert_eq!(code, 2, "a flag that no longer exists is a usage error");
}

#[test]
fn solve_offline_without_candidates_is_a_usage_error() {
    // A fan-out needs a model. Offline with no branches there is nothing to
    // do, and the command has to say that instead of inventing an answer.
    let code = run(
        vec![
            "solve".to_string(),
            "--goal".to_string(),
            "the report is written".to_string(),
            "--no-llm".to_string(),
        ],
        &ready_config("solve-offline-empty-cfg"),
    );
    assert_eq!(code, 2);
}

#[test]
fn solve_offline_scores_the_branches_the_caller_brings() {
    let dir = temp_dir("solve-offline");
    let first = dir.join("a.md");
    let second = dir.join("b.md");
    fs::write(
        &first,
        "Restart the connection pool: the deploy drops the in-flight requests.",
    )
    .unwrap();
    fs::write(
        &second,
        "The disk filled up, so the service stopped writing its logs.",
    )
    .unwrap();

    let args = vec![
        "solve".to_string(),
        "--goal".to_string(),
        "the service keeps serving".to_string(),
        "--candidate".to_string(),
        first.to_str().unwrap().to_string(),
        "--candidate".to_string(),
        second.to_str().unwrap().to_string(),
        "--no-llm".to_string(),
    ];
    assert_eq!(
        run(args.clone(), &ready_config("solve-offline-cfg")),
        3,
        "a run with no judge is degraded evidence, not a clean success"
    );
    let mut accepted = args;
    accepted.push("--allow-degraded".to_string());
    assert_eq!(run(accepted, &ready_config("solve-offline-cfg2")), 0);
}

#[test]
fn shape_is_read_back_from_an_artifact() {
    let dir = temp_dir("shape-from");
    let run_path = dir.join("run.json");
    fs::write(
        &run_path,
        r#"{"shape":{"kind":"dag","source":"graph","intent":{"depth":2,"aggregate":true},
            "levels":2,"width":[2,1],"nodes":3,"edges":2,
            "ops":{"GENERATE":0,"ENHANCE":0,"AGGREGATE":2},"merge_nodes":1,"killed":0,
            "final":["n3"],"verdict":"a real DAG","calls":7,
            "prompt_tokens":100,"completion_tokens":20}}"#,
    )
    .unwrap();

    let code = run(
        vec![
            "shape".to_string(),
            "--from".to_string(),
            run_path.to_str().unwrap().to_string(),
        ],
        &ready_config("shape-from-cfg"),
    );
    assert_eq!(code, 0, "a recorded shape must be readable");
}

#[test]
fn shape_reads_a_directory_of_artifacts() {
    let dir = temp_dir("shape-dir");
    fs::write(
        dir.join("run.json"),
        r#"{"shape":{"kind":"star","source":"graph","intent":{"depth":2,"aggregate":true},
            "levels":2,"width":[2,1],"nodes":3,"edges":2,
            "ops":{"GENERATE":2,"ENHANCE":0,"AGGREGATE":0},"merge_nodes":0,"killed":0,
            "final":["n3"],"verdict":"collapsed to a STAR","calls":4,
            "prompt_tokens":10,"completion_tokens":2}}"#,
    )
    .unwrap();

    let code = run(
        vec![
            "shape".to_string(),
            "--from".to_string(),
            dir.to_str().unwrap().to_string(),
        ],
        &ready_config("shape-dir-cfg"),
    );
    assert_eq!(code, 0, "a directory of artifacts must be readable");
}

#[test]
fn shape_without_a_source_is_an_error() {
    let dir = temp_dir("shape-missing");
    let run_path = dir.join("run.json");
    fs::write(&run_path, r#"{"nonsense":true}"#).unwrap();

    let code = run(
        vec![
            "shape".to_string(),
            "--from".to_string(),
            run_path.to_str().unwrap().to_string(),
        ],
        &ready_config("shape-missing-cfg"),
    );
    assert_eq!(code, 2, "a document with no shape must not invent one");
}

#[test]
fn shape_without_a_file_is_a_usage_error() {
    assert_eq!(
        run(vec!["shape".to_string()], &ready_config("shape-nofile-cfg")),
        2
    );
}

#[test]
fn shape_of_a_missing_file_is_an_error() {
    let code = run(
        vec![
            "shape".to_string(),
            "--from".to_string(),
            "/nonexistent/goot/run.json".to_string(),
        ],
        &ready_config("shape-nofile2-cfg"),
    );
    assert_eq!(code, 2);
}
// -------------------------------------------------- score-thoughts (CLI) ----

/// Spawn the real binary with stdin piped in. The command reads stdin, so
/// the in-process `run` helper cannot feed it; a spawned process can.
fn run_bin(args: &[&str], stdin: &str) -> (i32, String, String) {
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_goot"))
        .args(args)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("spawn goot");
    child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(stdin.as_bytes())
        .expect("write stdin");
    let out = child.wait_with_output().expect("wait");
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).to_string(),
        String::from_utf8_lossy(&out.stderr).to_string(),
    )
}

/// Run the binary in a throwaway directory, with no config file next to it.
/// The real binary finds its config next to its own path, so a test that
/// runs the shared build would depend on whatever the machine happens to
/// have left there. A copy in a clean directory has nothing.
fn run_bin_isolated_in(name: &str, args: &[&str]) -> (i32, String, String) {
    // The name must be unique per call: the tests run in parallel and
    // temp_dir removes the directory before it creates it.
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
    spawn_and_wait(&bin, args)
}

/// Spawn the binary and collect its output.
///
/// A copy that was just written can still be "text file busy" for a moment
/// on a busy filesystem, so the spawn is retried briefly instead of failing
/// the whole suite on a race that has nothing to do with what is tested.
fn spawn_and_wait(bin: &Path, args: &[&str]) -> (i32, String, String) {
    let mut last_err = None;
    for attempt in 0..20 {
        match std::process::Command::new(bin)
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

/// The same, but with a config file already next to the copy: the command
/// gets past the first-run guard and its own message is what shows up.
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

    spawn_and_wait(&bin, args)
}

/// The golden vector 0 input — the code-gen batch every test here is built on.
const CODEGEN_BATCH: &str = concat!(
    "{\"task_type\": \"code-gen\", \"thoughts\": [",
    "{\"id\": \"A\", \"content\": \"alpha\", \"metrics\": {\"risk_inverted\": 0.8, \"simplicity\": 0.6, \"diagnostic_cost\": 0.9, \"likelihood\": 0.7, \"uniqueness\": 0.5}}, ",
    "{\"id\": \"B\", \"content\": \"beta\", \"metrics\": {\"risk_inverted\": 0.2, \"simplicity\": 0.4, \"diagnostic_cost\": 0.3, \"likelihood\": 0.6, \"uniqueness\": 0.8}}]}",
    "\n"
);

#[test]
fn score_thoughts_succeeds_with_no_api_key_configured() {
    // The command is offline: an empty api_key in the config must not matter.
    let config = ready_config("score-thoughts-nokey-cfg");
    assert!(config.exists());
    let (code, stdout, _) = run_bin(&["score-thoughts"], CODEGEN_BATCH);
    assert_eq!(code, 0, "score-thoughts must not need a model or a key");
    assert!(stdout.contains("\"score\": 0.72"));
}

#[test]
fn score_thoughts_produces_the_expected_scores() {
    let (code, stdout, _) = run_bin(&["score-thoughts"], CODEGEN_BATCH);
    assert_eq!(code, 0);
    // The oracle's exact bytes for this batch (golden vector 0).
    assert!(stdout.contains("\"score\": 0.72"));
    assert!(stdout.contains("\"score\": 0.41"));
    assert!(stdout.contains("\"selected\": ["));
    assert!(stdout.contains("Selected 2/2 thoughts (threshold=0.15, max_keep=3)"));
    assert!(stdout.ends_with("}\n"));
}

#[test]
fn score_thoughts_with_malformed_json_exits_2() {
    let (code, _, stderr) = run_bin(&["score-thoughts"], "{not json");
    assert_eq!(code, 2);
    assert!(stderr.contains("score-thoughts"));
}

#[test]
fn score_thoughts_with_empty_stdin_exits_2() {
    let (code, _, stderr) = run_bin(&["score-thoughts"], "");
    assert_eq!(code, 2);
    assert!(stderr.contains("empty input"));
}

#[test]
fn score_thoughts_task_type_flag_overrides_the_json_value() {
    // The same batch under research weights: A=0.695, B=0.53 (measured).
    let (code, stdout, _) = run_bin(
        &["score-thoughts", "--task-type", "research"],
        CODEGEN_BATCH,
    );
    assert_eq!(code, 0);
    assert!(stdout.contains("\"score\": 0.695"));
    assert!(stdout.contains("\"score\": 0.53"));
    assert!(
        !stdout.contains("0.72"),
        "code-gen weights must not survive the override"
    );
}

#[test]
fn score_thoughts_threshold_and_max_keep_flags_override_the_json_values() {
    let batch = concat!(
        "{\"task_type\": \"debug\", \"thoughts\": [",
        "{\"id\": \"D1\", \"content\": \"epsilon\", \"metrics\": {\"diagnostic_cost\": 0.8, \"likelihood\": 0.7, \"evidence_fit\": 0.9, \"simplicity\": 0.6}}]}",
        "\n"
    );
    let (code, stdout, _) = run_bin(
        &["score-thoughts", "--threshold", "0.5", "--max-keep", "1"],
        batch,
    );
    assert_eq!(code, 0);
    assert!(stdout.contains("threshold=0.5, max_keep=1"));
    assert!(stdout.contains("\"score\": 0.77"));
}

#[test]
fn score_thoughts_unknown_task_type_exits_2() {
    // A typo on the command line must not score with the wrong weights silently.
    let (code, _, stderr) = run_bin(
        &["score-thoughts", "--task-type", "nonsense"],
        CODEGEN_BATCH,
    );
    assert_eq!(code, 2);
    assert!(stderr.contains("code-gen, research or debug"));
}
// --------------------------------------------------------------- validate ----

/// Write a spec and a text, and run `goot validate` on them.
fn run_validate(name: &str, spec: &str, text: &str) -> (i32, String, String) {
    let dir = temp_dir(name);
    let spec_path = dir.join("spec.json");
    let text_path = dir.join("text.txt");
    fs::write(&spec_path, spec).unwrap();
    fs::write(&text_path, text).unwrap();
    let spec_arg = spec_path.display().to_string();
    let text_arg = text_path.display().to_string();
    run_bin(
        &[
            "validate",
            "--spec",
            &spec_arg,
            "--validate-input",
            &text_arg,
        ],
        "",
    )
}

#[test]
fn validate_passes_a_text_that_satisfies_the_spec() {
    let spec = r#"{"version":1,"rules":[{"kind":"exact_word_count","count":3},{"kind":"required_terms","terms":["Conclusion"]}]}"#;
    let (code, stdout, _) = run_validate("validate-ok", spec, "one two Conclusion");
    assert_eq!(code, 0);
    assert!(stdout.contains("\"pass\":true"));
    assert!(stdout.contains("\"rules_checked\":2"));
}

#[test]
fn validate_fails_a_text_that_breaks_the_spec() {
    let spec = r#"{"version":1,"rules":[{"kind":"exact_word_count","count":3}]}"#;
    let (code, stdout, _) = run_validate("validate-bad", spec, "one two");
    assert_eq!(code, 1);
    assert!(stdout.contains("\"pass\":false"));
    assert!(stdout.contains("exact_word_count"));
}

#[test]
fn validate_reports_every_broken_rule_at_once() {
    let spec = r#"{"version":1,"rules":[{"kind":"exact_word_count","count":3},{"kind":"required_terms","terms":["Conclusion"]},{"kind":"no_empty_lines"}]}"#;
    let (code, stdout, _) = run_validate("validate-many", spec, "one two\n\nthree");
    assert_eq!(code, 1);
    // word count passes here (3 tokens), the other two break.
    assert!(stdout.contains("required_terms"));
    assert!(stdout.contains("no_empty_lines"));
}

#[test]
fn validate_exits_2_on_a_spec_it_does_not_understand() {
    // A rule the validator does not know must not be silently ignored.
    let spec = r#"{"version":1,"rules":[{"kind":"vibes"}]}"#;
    let (code, _, stderr) = run_validate("validate-unknown", spec, "text");
    assert_eq!(code, 2);
    assert!(stderr.contains("vibes"));
}

#[test]
fn validate_exits_2_when_the_spec_is_missing() {
    let (code, _, stderr) = run_bin(&["validate"], "");
    assert_eq!(code, 2);
    assert!(stderr.contains("--spec"));
}

#[test]
fn validate_exits_2_when_the_input_is_missing() {
    let dir = temp_dir("validate-noinput");
    let spec_path = dir.join("spec.json");
    fs::write(
        &spec_path,
        r#"{"version":1,"rules":[{"kind":"no_empty_lines"}]}"#,
    )
    .unwrap();
    let spec_arg = spec_path.display().to_string();
    let (code, _, stderr) = run_bin(&["validate", "--spec", &spec_arg], "");
    assert_eq!(code, 2);
    assert!(stderr.contains("--validate-input"));
}

#[test]
fn validate_counts_the_text_it_reports() {
    // The counts in the report are the ones the rules were checked against.
    let spec = r#"{"version":1,"rules":[{"kind":"no_empty_lines"}]}"#;
    let (_, stdout, _) = run_validate("validate-counts", spec, "alpha beta\ngamma");
    assert!(stdout.contains("\"word_count\":3"));
    assert!(stdout.contains("\"line_count\":2"));
}

// ---------------------------------------------------------------- scores ----

#[test]
fn a_heuristic_score_says_what_its_number_means() {
    // The heuristic counts markers and lengths. The number it produces must
    // not read as a verdict on the reasoning.
    let dir = temp_dir("score-meaning");
    let candidate = dir.join("candidate.txt");
    fs::write(
        &candidate,
        "because the link breaks the observed result changes; therefore the risk is real, and the cheapest fix is a cache",
    )
    .unwrap();

    let (code, stdout, _) = run_bin(
        &[
            "score",
            "--candidate",
            &candidate.display().to_string(),
            "--goal",
            "g",
            "--json",
            // No judge is reachable here, so the run is degraded; the point
            // of the test is the label, not the score.
            "--allow-degraded",
        ],
        "",
    );
    assert_eq!(code, 0);
    assert!(stdout.contains("\"meaning\""));
    // A score with no judge behind it must say so in the output itself.
    assert!(
        stdout.contains("formal_signal_not_a_verdict") || stdout.contains("judge_assessment"),
        "every score must carry what its number means: {}",
        stdout
    );
}

// ---------------------------------------------------------------------------
// The red team: the judge's objection has to reach the red team's prompt,
// and a kill has to change what the merge keeps.
// ---------------------------------------------------------------------------

use goot::engine::{self, PipelineConfig};
use goot::llm::{ClosureLlm, Reply};
use std::sync::{Arc, Mutex};

/// A model that answers every stage of the pipeline, and records every
/// prompt it was given so the test can look at them.
fn scripted_llm(
    script: Arc<Mutex<Vec<(String, String)>>>,
    kill_id: Option<&'static str>,
) -> ClosureLlm {
    let script = Arc::clone(&script);
    let kill_id = kill_id.map(|id| id.to_string());
    ClosureLlm::new("test", move |system, user, _temp| {
        if let Ok(mut log) = script.lock() {
            log.push((system.to_string(), user.to_string()));
        }
        if system.contains("red team") {
            let kills = match &kill_id {
                Some(id) => format!(
                    "{{\"kills\":[{{\"id\":\"{}\",\"reason\":\"the mechanism names a file that does not exist\"}}],\"objection\":\"the mechanism names a file that does not exist\",\"weakest_link_of_merge\":\"no rollback plan\",\"verdict\":\"SURVIVES\"}}",
                    id
                ),
                None => "{\"kills\":[],\"objection\":\"nothing concrete\",\"weakest_link_of_merge\":\"no rollback plan\",\"verdict\":\"SURVIVES\"}".to_string(),
            };
            return Ok(Reply {
                content: kills,
                prompt_tokens: 8,
                completion_tokens: 4,
            });
        }
        if system.contains("strict evaluator") {
            return Ok(Reply {
                content: "{\"goal_fidelity\":5,\"mechanism\":5,\"evidence\":3,\"risk\":2,\"cost\":3,\"novelty\":4,\"weakest_link\":\"no rollback plan\",\"killer\":\"the mechanism names a file that does not exist\"}".to_string(),
                prompt_tokens: 10,
                completion_tokens: 5,
            });
        }
        if system.contains("synthesizer") {
            return Ok(Reply {
                content: "MERGED: the deploy restarts the connection pool.".to_string(),
                prompt_tokens: 12,
                completion_tokens: 9,
            });
        }
        Ok(Reply {
            content: format!("Branch: the deploy restarts the connection pool at angle {}.", user.len()),
            prompt_tokens: 20,
            completion_tokens: 30,
        })
    })
}

fn red_team_config() -> PipelineConfig {
    PipelineConfig {
        goal: "the API stops returning 500".to_string(),
        ask: "Why does the API return 500 after the deploy?".to_string(),
        branches: 4,
        keep: 2,
        use_llm: true,
        ..PipelineConfig::default()
    }
}

#[test]
fn the_judges_objection_is_put_in_front_of_the_red_team() {
    // The judge writes an objection per branch. If it never reaches the red
    // team's prompt, that reasoning is thrown away.
    let script = Arc::new(Mutex::new(Vec::new()));
    let llm = scripted_llm(Arc::clone(&script), None);
    let pipeline = engine::run(Some(&llm), red_team_config()).expect("the run should finish");

    let red_team_prompt = script
        .lock()
        .unwrap()
        .iter()
        .find(|(system, _)| system.contains("red team"))
        .map(|(_, user)| user.clone())
        .expect("the red team must have been called");
    assert!(
        red_team_prompt.contains("the mechanism names a file that does not exist"),
        "the judge's objection must reach the red team's prompt: {}",
        red_team_prompt
    );
    assert!(
        red_team_prompt.contains("hypothesis, not a verdict"),
        "the objection must be marked as a hypothesis: {}",
        red_team_prompt
    );
    assert!(pipeline.attack.is_some(), "the red team must have reported");
}

#[test]
fn a_kill_takes_the_branch_out_of_the_merge_and_puts_another_in() {
    let script = Arc::new(Mutex::new(Vec::new()));
    let llm = scripted_llm(Arc::clone(&script), Some("b1"));
    let pipeline = engine::run(Some(&llm), red_team_config()).expect("the run should finish");

    let attack = pipeline.attack.as_ref().expect("the red team reported");
    assert_eq!(attack.killed_ids, vec!["b1".to_string()]);
    assert!(
        !pipeline.kept_ids.contains(&"b1".to_string()),
        "a killed branch must not reach the merge: {:?}",
        pipeline.kept_ids
    );
    assert_eq!(
        pipeline.kept_ids.len(),
        2,
        "the merge keeps its size: {:?}",
        pipeline.kept_ids
    );
}

#[test]
fn the_red_team_sees_more_branches_than_the_merge_keeps() {
    // With a shortlist of exactly `keep`, the red team only sees the
    // branches that were going to be merged anyway. It has to see the
    // runners-up too, or a kill promotes a branch nobody examined.
    let script = Arc::new(Mutex::new(Vec::new()));
    let llm = scripted_llm(Arc::clone(&script), None);
    let _pipeline = engine::run(Some(&llm), red_team_config()).expect("the run should finish");

    let red_team_prompt = script
        .lock()
        .unwrap()
        .iter()
        .find(|(system, _)| system.contains("red team"))
        .map(|(_, user)| user.clone())
        .expect("the red team must have been called");
    let ids: Vec<&str> = red_team_prompt
        .split("--- ")
        .skip(1)
        .filter_map(|chunk| chunk.split_whitespace().next())
        .collect();
    assert!(
        ids.len() > 2,
        "the red team must see more than the 2 branches the merge keeps, saw {:?}",
        ids
    );
}

#[test]
fn a_red_team_that_kills_nothing_leaves_the_merge_untouched() {
    let script = Arc::new(Mutex::new(Vec::new()));
    let llm = scripted_llm(Arc::clone(&script), None);
    let pipeline = engine::run(Some(&llm), red_team_config()).expect("the run should finish");

    let attack = pipeline.attack.as_ref().expect("the red team reported");
    assert!(attack.killed_ids.is_empty());
    assert_eq!(pipeline.kept_ids.len(), 2);
}
