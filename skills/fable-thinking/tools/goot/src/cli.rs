//! Command-line interface.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::config;
use crate::engine::{self, Branch, Pipeline, PipelineConfig};
use crate::fixture;
use crate::floor;
use crate::graph;
use crate::json::Json;
use crate::llm::{ClosureLlm, CurlLlm, Llm, Reply};
use crate::rubric::{self, Score, ScoreSource};
use crate::shape;
use crate::validate;

pub fn usage() -> String {
    format!(
        "goot {} — Graph-of-Operations Tool for fable-thinking\n\
\n\
USAGE\n\
  goot solve   --goal <text> [--ask <text>] [options]\n\
  goot graph   --goal <text> [--ask <text>] [options]\n\
  goot score   --candidate <file> [--candidate <file> ...] --goal <text> [--judge <file>]\n\
  goot merge   --candidate <file> [--candidate <file> ...] --goal <text>\n\
  goot rank    --scores <file.json> [--keep <n>] [--killed <ids>]\n\
  goot floor   --ask <text> (--answer <file> | --answer-text <text>)\n\
  goot shape   --from <file|dir>\n\
  goot rubric\n\
  goot score-thoughts [--task-type code-gen|research|debug] [--threshold <f>] [--max-keep <n>]\n\
                        Score a batch of thoughts on stdin, offline (no model call).\n\
  goot validate --spec <file.json> --validate-input <file>\n\
                        Check a text against a constraint spec. Exit 0 = it passes,\n\
                        1 = it does not, 2 = the spec or input could not be read.\n\
  goot replay --fixture <file.json> [--shortlist <n>] [--keep <n>] [--no-objection] [--merge] [--json]\n\
                        Run the red team again on a frozen run (a fixture or a\n\
                        pipeline.json). Only the red team runs: the branches and\n\
                        the scores are read, not made. With --merge the branches\n\
                        that survive are merged as well, exactly as the pipeline\n\
                        merges them.\n\
  goot selftest\n\
\n\
CORE OPTIONS\n\
  --goal <text>            The end-state you want to reach (option-free).\n\
  --ask <text>             The request as asked. Defaults to --goal.\n\
  --branches <n>           Branches to fan out (default 5).\n\
  --keep <n>               Branches that survive pruning (default 2).\n\
  --diversity <0..1>       Similarity above which a branch is regenerated (default 0.55).\n\
  --candidate <file>       A candidate answer (repeatable) for score/merge.\n\
  --scores <file>          A scores file for rank: JSON from 'score --json', or hand-written.\n\
  --killed <ids>           Comma-separated branch ids the red team killed (rank).\n\
  --recompute              rank: recompute totals from the dimensions in the file.\n\
  --from <file|dir>        shape: the artifact to read the shape back from.\n\
  --allow-degraded         Accept a degraded result (exit 0 instead of 3).\n\
  --answer <file>          Answer file for the floor check.\n\
  --spec <file.json>       Constraint spec for validate.\n\
  --validate-input <file>  Text to check with validate.\n\
  --fixture <file.json>     The frozen run to replay (replay).\n\
  --shortlist <n>          How many branches the replayed red team sees.\n\
  --shortlist-set <ids>    Comma-separated branch ids for the red team to see,\n\
                             instead of the width/offset selection (replay).\n\
  --decision-only          Measure the red team's kill decision alone: no branch\n\
                             outside the shortlist is promoted into the survivors\n\
                             (replay).\n\
  --shortlist-offset <n>   Where that shortlist starts, in ranks: 0 is the best\n\
                             branch, 2 skips the two best (replay).\n\
  --no-objection           Replay without the judge's objection in the prompt.\n\
  --merge                  Replay: merge the surviving branches too, and report\n\
                             the merged answer.\n\
  --answer-text <text>     Inline answer for the floor check.\n\
  --temperature <f>        Sampling temperature for generation (default 0.85).\n\
  --judge-temperature <f>  Sampling temperature for the judge, attack and merge\n\
                             calls (default 0.2).\n\
\n\
SOLVE AND GRAPH\n\
  solve fans out into branches, judges them, kills the weak ones and merges\n\
  the survivors. graph searches a Graph-of-Thought instead: nodes are partial\n\
  solutions, edges are operations (GENERATE, ENHANCE, AGGREGATE) and a node\n\
  can have more than one parent. The search is breadth-first with a beam.\n\
  'goot solve --strategy graph' runs the same search.\n\
\n\
GRAPH OPTIONS (goot graph)\n\
  --depth <n>              Levels to search (default 2; 1 = plain fan-out).\n\
  --roots <n>              Root nodes generated at level 0 (default 4).\n\
  --beam <n>               Nodes that survive per level and get expanded (default 2).\n\
  --expand <n>             Children per surviving node (default 2).\n\
  --aggregate              Create AGGREGATE nodes - a node with two parents (default).\n\
  --no-aggregate           Never merge two parents into one node.\n\
  --max-calls <n>          Hard cap on model calls (default 32).\n\
  --strategy <name>        solve: 'fanout' (default) or 'graph'.\n\
\n\
THE SHAPE OF A RUN\n\
  A graph run always reports the shape of the search that actually ran:\n\
  topology (STAR or DAG), the levels and their widths, the edge mix, what\n\
  was killed, what it cost - and one verdict line that says whether the shape\n\
  matches what you asked for. A 'graph' run that never merged is a STAR, and\n\
  the verdict says whether that was your choice (--depth 1, --no-aggregate)\n\
  or a collapse (the merge never fired). There is no flag: the report is part\n\
  of the run. 'goot solve' has no shape to report - a fan-out is one level\n\
  with no edges by definition, and the trace already says so.\n\
\n\
  The shape travels with the artifacts, so a later session can ask about a run\n\
  that already happened: 'goot shape --from out/run.json' reads it back and\n\
  prints the same report, intent included. Point it at a directory and it\n\
  reads that directory's run.json. An older artifact without a recorded\n\
  intent is rebuilt from what it does carry, and the rebuilt verdict says so\n\
  instead of calling the result a collapse.\n\
\n\
CONFIG\n\
  The API key, the base URL and the model live in one file, next to the binary:\n\
    <directory of goot>/goot-config.json\n\
  It is created on the first run; edit it to enable the model-backed commands.\n\
  There are no key flags and no environment variables.\n\
\n\
JUDGE OPTIONS\n\
  --judge <file>            score: take the scores from a judge file instead of\n\
                            calling a model. The file carries the six rubric\n\
                            dimensions per branch; the tool does the arithmetic\n\
                            and never invents who judged. No key needed.\n\
\n\
MODEL OPTIONS\n\
  --timeout <secs>         Per-request timeout (default 120).\n\
  --no-llm                 Offline: no model calls, heuristic scoring only.\n\
                             For 'solve' the branches you already have are\n\
                             scored (--candidate), pruned, and the best one\n\
                             comes back unmerged - no fan-out is possible\n\
                             without a model, and the run says so.\n\
\n\
OUTPUT OPTIONS\n\
  --json                   Machine-readable JSON on stdout.\n\
  --out <dir>              Write answer.md, scores.json, trace.md, branches/*.md.\n\
  --strict                 floor: exit 1 when request details were left unused.\n\
  -h, --help               This help.\n\
  -V, --version            Version.\n\
\n\
EXIT CODES\n\
  0  success\n\
  1  runtime failure\n\
  2  usage error\n\
  3  degraded: finished without a judge (heuristic scores, or unusable judge output)\n",
        crate::VERSION,
    )
}

#[derive(Clone)]
struct Options {
    goal: Option<String>,
    ask: Option<String>,
    branches: usize,
    keep: usize,
    diversity: Option<f64>,
    candidates: Vec<String>,
    candidate_texts: Vec<String>,
    scores_file: Option<String>,
    killed: Vec<String>,
    recompute: bool,
    allow_degraded: bool,
    timeout: u64,
    temperature: Option<f64>,
    /// Temperature for the judge, attack and merge calls. Kept apart from
    /// the generation temperature: one flag for both silently overwrote the
    /// judge's own default.
    judge_temperature: Option<f64>,
    no_llm: bool,
    json: bool,
    out: Option<String>,
    strict: bool,
    /// A judge file produced outside this binary: the branches were scored by
    /// an outside judge, so no model call and no key are needed here.
    judge_file: Option<String>,
    /// A flag that used to exist and now points at the config file instead.
    removed_flag: Option<String>,
    /// Graph-of-Thought knobs.
    depth: Option<usize>,
    beam: Option<usize>,
    expand: Option<usize>,
    roots: Option<usize>,
    aggregate: bool,
    max_calls: Option<usize>,
    /// "fanout" (the default) or "graph" (the Graph-of-Thought search).
    strategy: String,
    /// The artifact a shape is read back from: `goot shape --from <file>`.
    from_file: Option<String>,
    /// The constraint spec for `goot validate`.
    spec_file: Option<String>,
    /// The text `goot validate` checks.
    validate_input: Option<String>,
    /// The frozen run `goot replay` re-runs the red team on.
    fixture_file: Option<String>,
    /// How many branches the replayed red team sees.
    shortlist: Option<usize>,
    /// An explicit set of branch ids for the replayed red team to see.
    /// Overrides the width/offset selection when given.
    shortlist_set: Option<Vec<String>>,
    /// Whether to measure the red team's kill decision alone, with no
    /// promotion from outside the shortlist.
    decision_only: bool,
    /// Where the replayed red team's shortlist starts, in ranks. 0 is the
    /// best branch, 2 skips the two best.
    shortlist_offset: Option<usize>,
    /// Replay the red team without the judge's objection in its prompt.
    no_objection: bool,
    /// `goot replay --merge`: after the red team, merge the branches that
    /// survived, exactly as the pipeline would, and report the merged answer.
    merge: bool,
    /// The shape report is not a flag any more: `goot graph` always reports
    /// the shape of the search it ran. The old flag is caught here so the
    /// user gets a pointer instead of "unknown option".
    removed_shape_flag: bool,
    /// `goot score-thoughts --task-type <name>`: overrides the batch's
    /// own `task_type`.
    ///
    /// ⚠️ A typo on the command line is rejected (exit 2) even though the
    /// **JSON** field falls back to `debug` silently -- exactly as the
    /// Python oracle does. A silent typo would score with the wrong
    /// weights, which is worse than an error.
    task_type: Option<String>,
    /// `goot score-thoughts --threshold <f>`: overrides the batch's own
    /// `prune_threshold`.
    ///
    /// The RAW TEXT is kept, not just the number: the summary echoes
    /// Python's `str()`, and `str(1)` is "1" while `str(1.0)` is "1.0".
    /// The text the user typed is exactly what tells them apart.
    threshold: Option<String>,
    /// `goot score-thoughts --max-keep <n>`: overrides the batch's own
    /// `max_keep`.
    ///
    /// The raw text is kept for the same reason, and because a value beyond
    /// `i64` is legal in the JSON field (and echoed in full).
    max_keep: Option<String>,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            goal: None,
            ask: None,
            branches: 5,
            keep: 2,
            diversity: None,
            candidates: Vec::new(),
            candidate_texts: Vec::new(),
            scores_file: None,
            killed: Vec::new(),
            recompute: false,
            allow_degraded: false,
            timeout: 120,
            temperature: None,
            judge_temperature: None,
            no_llm: false,
            json: false,
            out: None,
            strict: false,
            judge_file: None,
            removed_flag: None,
            depth: None,
            beam: None,
            expand: None,
            roots: None,
            aggregate: true,
            max_calls: None,
            strategy: "fanout".to_string(),
            from_file: None,
            spec_file: None,
            validate_input: None,
            fixture_file: None,
            shortlist: None,
            shortlist_set: None,
            decision_only: false,
            shortlist_offset: None,
            no_objection: false,
            merge: false,
            removed_shape_flag: false,
            task_type: None,
            threshold: None,
            max_keep: None,
        }
    }
}

pub fn run(args: Vec<String>) -> i32 {
    let path = match config::default_path() {
        Ok(path) => path,
        Err(err) => {
            eprintln!("goot: {}", err);
            return 2;
        }
    };
    run_at(args, path)
}

/// Run against an explicit config file. The path is a parameter so the
/// test-suite never touches the config next to the real binary.
pub fn run_at(args: Vec<String>, config_path: PathBuf) -> i32 {
    let mut options = Options::default();
    let command = parse_args(&args, &mut options);

    if let Some(flag) = &options.removed_flag {
        eprintln!(
            "goot: {} is gone — the API key, the base URL and the model now live in {}",
            flag,
            config_path.display()
        );
        return 2;
    }

    if options.removed_shape_flag {
        eprintln!(
            "goot: --explain-shape is gone — a graph run always reports the shape of the \
             search it ran, and `goot solve` has no shape worth reporting."
        );
        return 2;
    }

    // --judge is only meaningful where a score is produced: "score" and
    // "merge". Every other command would swallow the flag and then do
    // something else — a silent no-op that reads as "the judge was used".
    // A flag that changes nothing must say so.
    if let Some(path) = &options.judge_file {
        if !matches!(
            command.as_str(),
            "" | "help" | "version" | "score" | "merge"
        ) {
            eprintln!(
                "goot: --judge is not available for '{}'.\n\
                 A judge file supplies scores, and only the commands that score branches read it: \
`goot score` and `goot merge`.\n\
                 For the other commands, score the branches with `goot score --judge <file> --json` \
and pass the result on.",
                command
            );
            return 2;
        }
        if options.no_llm {
            eprintln!(
                "goot: --judge and --no-llm contradict each other.\n\
                 A judge file is a score produced outside this binary; --no-llm says this binary \
must not call a model. Both together are a mistake, not a request."
            );
            return 2;
        }
        if path.trim().is_empty() {
            eprintln!("goot: --judge needs a path to a judge file.");
            return 2;
        }
    }

    // First run: create the config file next to the binary.
    // The commands that can still do their work without a model: they score
    // with the heuristic. The ones that cannot (a fan-out writes its branches,
    // a graph writes every node) stop after the first run and say so.
    //
    // "score" and "merge" are in the first group on purpose: the README
    // promises that an empty "api_key" sends them down the offline path, and
    // a config file that was just created has an empty "api_key". Stopping
    // here would make two states that behave the same look different.
    let needs_model = matches!(command.as_str(), "solve" | "graph");
    // "solve" has an offline path after all -- but only the fan-out one, and
    // only the one the caller asks for with --no-llm. The candidate check
    // stays inside cmd_solve: it knows whether the branches are there, and
    // its message explains both ways out. Here the command only decides
    // whether it may run at all.
    //
    // The strategy matters: "solve --strategy graph" is a graph search, and
    // a graph search has no offline path -- every node is written by the
    // model. Letting it through the guard would print "solve runs offline"
    // and then have the command ask for a key.
    let solve_has_offline_path =
        command == "solve" && options.no_llm && options.strategy == "fanout";

    // A graph search has no offline path at all: every node is written by
    // the model. "goot graph --no-llm" and "goot solve --strategy graph
    // --no-llm" are therefore a mistake, not a request for the offline
    // path. This is checked BEFORE the first run creates the config file,
    // so the answer is the same on a fresh checkout as on a machine that
    // already has one -- and the mistake leaves no file behind.
    if options.no_llm && graph_search(&command, &options.strategy) {
        eprintln!(
            "goot: --no-llm is not available for a graph search.\n\
             Every node of the graph is written and judged by the model, so there is no offline \
version of it.\n\
             Use `goot solve --strategy fanout --no-llm` to score the branches you already have, \
or set \"api_key\" to let the model write the graph."
        );
        return 2;
    }

    let config = match config::load(&config_path) {
        Ok(Some(config)) => config,
        Ok(None) => {
            if let Err(err) = config::init(&config_path) {
                eprintln!("goot: {}", err);
                return 2;
            }
            if needs_model && !solve_has_offline_path {
                // The notice goes to stderr: stdout belongs to the command's
                // own output, and --json callers parse it.
                eprintln!("{}", config::init_notice(&config_path));
                // --help and --version have no side effects; still print them.
                if command == "help" {
                    print!("{}", usage());
                } else if command == "version" {
                    println!("goot {}", crate::VERSION);
                }
                return 0;
            }
            // Offline command: it needs no key, so it runs. The notice goes to
            // stderr, because stdout belongs to the command's own output.
            eprintln!("{}", config::init_notice_offline(&config_path, &command));
            config::Config::default()
        }
        Err(err) => {
            eprintln!("goot: {}", err);
            return 2;
        }
    };

    match command.as_str() {
        "solve" => cmd_solve(&options, &config, &config_path),
        "graph" => cmd_graph(&options, &config, &config_path),
        "score" => cmd_score(&options, &config, &config_path),
        "merge" => cmd_merge(&options, &config, &config_path),
        "rank" => cmd_rank(&options),
        "floor" => cmd_floor(&options),
        "shape" => cmd_shape(&options),
        "rubric" => cmd_rubric(&options),
        "selftest" => cmd_selftest(&options),
        "score-thoughts" => cmd_score_thoughts(&options),
        "validate" => cmd_validate(&options),
        "replay" => cmd_replay(&options, &config, &config_path),
        "version" => {
            println!("goot {}", crate::VERSION);
            0
        }
        "help" => {
            print!("{}", usage());
            0
        }
        "" => {
            eprintln!("goot: no command given\n");
            eprint!("{}", usage());
            2
        }
        other => {
            eprintln!("goot: unknown command '{}'", other);
            eprint!("{}", usage());
            2
        }
    }
}

fn parse_args(args: &[String], options: &mut Options) -> String {
    let mut command = String::new();
    let mut index = 0;

    while index < args.len() {
        let arg = args[index].clone();
        let take_value = |name: &str, index: &mut usize| -> Option<String> {
            if *index + 1 < args.len() {
                *index += 1;
                Some(args[*index].clone())
            } else {
                eprintln!("goot: {} needs a value", name);
                None
            }
        };

        match arg.as_str() {
            "-h" | "--help" => command = "help".to_string(),
            "-V" | "--version" => command = "version".to_string(),
            "--goal" => {
                if let Some(v) = take_value("--goal", &mut index) {
                    options.goal = Some(v);
                }
            }
            "--ask" => {
                if let Some(v) = take_value("--ask", &mut index) {
                    options.ask = Some(v);
                }
            }
            "--branches" => {
                if let Some(v) = take_value("--branches", &mut index) {
                    options.branches = v.parse().unwrap_or(options.branches).max(1);
                }
            }
            "--keep" => {
                if let Some(v) = take_value("--keep", &mut index) {
                    options.keep = v.parse().unwrap_or(options.keep).max(1);
                }
            }
            "--diversity" => {
                if let Some(v) = take_value("--diversity", &mut index) {
                    options.diversity = v.parse().ok();
                }
            }
            "--candidate" => {
                if let Some(v) = take_value("--candidate", &mut index) {
                    options.candidates.push(v);
                }
            }
            "--candidate-text" => {
                if let Some(v) = take_value("--candidate-text", &mut index) {
                    options.candidate_texts.push(v);
                }
            }
            "--answer" => {
                if let Some(v) = take_value("--answer", &mut index) {
                    options.candidates.push(v);
                }
            }
            "--answer-text" => {
                if let Some(v) = take_value("--answer-text", &mut index) {
                    options.candidate_texts.push(v);
                }
            }
            "--scores" => {
                if let Some(v) = take_value("--scores", &mut index) {
                    options.scores_file = Some(v);
                }
            }
            "--spec" => {
                if let Some(v) = take_value("--spec", &mut index) {
                    options.spec_file = Some(v);
                }
            }
            "--validate-input" => {
                if let Some(v) = take_value("--validate-input", &mut index) {
                    options.validate_input = Some(v);
                }
            }
            "--fixture" => {
                if let Some(v) = take_value("--fixture", &mut index) {
                    options.fixture_file = Some(v);
                }
            }
            "--shortlist" => {
                if let Some(v) = take_value("--shortlist", &mut index) {
                    options.shortlist = v.parse().ok();
                }
            }
            "--shortlist-set" => {
                if let Some(v) = take_value("--shortlist-set", &mut index) {
                    options.shortlist_set = Some(
                        v.split(',')
                            .map(|part| part.trim().to_string())
                            .filter(|part| !part.is_empty())
                            .collect(),
                    );
                }
            }
            "--decision-only" => {
                options.decision_only = true;
            }
            "--shortlist-offset" => {
                if let Some(v) = take_value("--shortlist-offset", &mut index) {
                    options.shortlist_offset = v.parse().ok();
                }
            }
            "--no-objection" => options.no_objection = true,
            "--merge" => options.merge = true,
            "--killed" => {
                if let Some(v) = take_value("--killed", &mut index) {
                    for id in v.split(',') {
                        let id = id.trim();
                        if !id.is_empty() {
                            options.killed.push(id.to_string());
                        }
                    }
                }
            }
            "--recompute" => options.recompute = true,
            "--allow-degraded" => options.allow_degraded = true,
            "--model" | "--base-url" | "--api-key" | "--api-key-file" | "--api-key-env" => {
                // Swallow the value so the rest of the command line still parses,
                // then point the user at the config file.
                let _ = take_value(arg.as_str(), &mut index);
                options.removed_flag = Some(arg.clone());
            }
            "--judge" => {
                if let Some(v) = take_value("--judge", &mut index) {
                    options.judge_file = Some(v);
                }
            }
            "--timeout" => {
                if let Some(v) = take_value("--timeout", &mut index) {
                    options.timeout = v.parse().unwrap_or(options.timeout);
                }
            }
            "--temperature" => {
                if let Some(v) = take_value("--temperature", &mut index) {
                    options.temperature = v.parse().ok();
                }
            }
            "--judge-temperature" => {
                if let Some(v) = take_value("--judge-temperature", &mut index) {
                    options.judge_temperature = v.parse().ok();
                }
            }
            "--no-llm" | "--offline" => options.no_llm = true,
            "--depth" => {
                if let Some(v) = take_value("--depth", &mut index) {
                    options.depth = v.parse().ok();
                }
            }
            "--beam" => {
                if let Some(v) = take_value("--beam", &mut index) {
                    options.beam = v.parse().ok();
                }
            }
            "--expand" => {
                if let Some(v) = take_value("--expand", &mut index) {
                    options.expand = v.parse().ok();
                }
            }
            "--roots" => {
                if let Some(v) = take_value("--roots", &mut index) {
                    options.roots = v.parse().ok();
                }
            }
            "--aggregate" => options.aggregate = true,
            "--no-aggregate" => options.aggregate = false,
            "--max-calls" => {
                if let Some(v) = take_value("--max-calls", &mut index) {
                    options.max_calls = v.parse().ok();
                }
            }
            "--strategy" => {
                if let Some(v) = take_value("--strategy", &mut index) {
                    options.strategy = v.trim().to_lowercase();
                }
            }
            "--explain-shape" => options.removed_shape_flag = true,
            "--from" => {
                if let Some(v) = take_value("--from", &mut index) {
                    options.from_file = Some(v);
                }
            }
            "--json" => options.json = true,
            "--task-type" => {
                if let Some(v) = take_value("--task-type", &mut index) {
                    options.task_type = Some(v);
                }
            }
            "--threshold" => {
                if let Some(v) = take_value("--threshold", &mut index) {
                    options.threshold = Some(v);
                }
            }
            "--max-keep" => {
                if let Some(v) = take_value("--max-keep", &mut index) {
                    options.max_keep = Some(v);
                }
            }
            "--out" => {
                if let Some(v) = take_value("--out", &mut index) {
                    options.out = Some(v);
                }
            }
            "--strict" => options.strict = true,
            other => {
                if other.starts_with('-') {
                    eprintln!("goot: unknown option '{}'", other);
                } else if command.is_empty() {
                    command = other.to_string();
                } else {
                    eprintln!("goot: unexpected argument '{}'", other);
                }
            }
        }
        index += 1;
    }

    command
}

/// The transport, straight from the config file. `None` means there is no key
/// in the file (or `--no-llm`) — the caller falls back to the offline path.
fn build_llm(options: &Options, settings: &config::Config) -> Option<CurlLlm> {
    if options.no_llm {
        return None;
    }
    settings.llm(options.timeout)
}

fn base_config(options: &Options) -> PipelineConfig {
    let goal = options.goal.clone().unwrap_or_default();
    let ask = options
        .ask
        .clone()
        .or_else(|| options.goal.clone())
        .unwrap_or_default();
    PipelineConfig {
        goal,
        ask,
        branches: options.branches,
        keep: options.keep,
        diversity_threshold: options.diversity.unwrap_or(0.55),
        temperature_generate: options.temperature.unwrap_or(0.85),
        temperature_judge: options.judge_temperature.unwrap_or(0.2),
        use_llm: !options.no_llm,
        candidates: Vec::new(),
    }
}

// ---------------------------------------------------------------- solve ----

fn cmd_solve(options: &Options, settings: &config::Config, settings_path: &Path) -> i32 {
    if options.goal.is_none() {
        eprintln!("goot solve: --goal is required (the end-state, option-free)");
        return 2;
    }
    match options.strategy.as_str() {
        "fanout" => {}
        "graph" | "got" => return cmd_graph(options, settings, settings_path),
        other => {
            eprintln!(
                "goot solve: unknown strategy '{}' — use \"fanout\" (default) or \"graph\"",
                other
            );
            return 2;
        }
    }
    let client = match build_llm(options, settings) {
        Some(client) => client,
        None => {
            // Offline is not a dead end: the caller may bring the branches.
            if options.no_llm {
                return cmd_solve_offline(options);
            }
            eprintln!(
                "goot solve: needs a model — set \"api_key\" in {} (or drop --no-llm).\n\
                 Without one there are no branches to fan out: `goot rank`, `goot floor` and `goot rubric` need no key.",
                settings_path.display()
            );
            return 2;
        }
    };

    let config = base_config(options);
    let pipeline = match engine::run(Some(&client), config) {
        Ok(pipeline) => pipeline,
        Err(err) => {
            // The model failed mid-run: there is nothing to merge, so say so
            // instead of pretending the run produced an answer.
            eprintln!(
                "goot solve: the model call failed ({}); nothing was produced",
                err
            );
            return 1;
        }
    };

    emit_pipeline(&pipeline, options);
    if pipeline.degraded && !options.allow_degraded {
        eprintln!(
            "goot solve: degraded — some stage fell back to a weaker path. Pass --allow-degraded to accept the result anyway."
        );
        return 3;
    }
    0
}

/// The offline path of `solve`: there is no model to fan out with, so the
/// caller brings the branches.
///
/// They are scored with the heuristic, pruned, and the best survivor comes
/// back unmerged. The run is degraded by construction — no judge spoke — and
/// the exit code says so.
fn cmd_solve_offline(options: &Options) -> i32 {
    let candidates = match load_candidates(options) {
        Ok(candidates) => candidates,
        Err(err) => {
            eprintln!("goot solve: {}", err);
            return 2;
        }
    };
    if candidates.is_empty() {
        eprintln!(
            "goot solve --no-llm: there is nothing to fan out. A fan-out needs a model:\n  \
             - set \"api_key\" in the config file next to the binary, or\n  \
             - pass the branches you already have with --candidate <file> (repeatable): they \
             are then scored with the heuristic, not a judge, and the best one comes back \
             unmerged."
        );
        return 2;
    }

    let mut config = base_config(options);
    config.use_llm = false;
    config.candidates = candidates;

    let pipeline = match engine::run(None, config) {
        Ok(pipeline) => pipeline,
        Err(err) => {
            eprintln!("goot solve: {}", err);
            return 1;
        }
    };

    emit_pipeline(&pipeline, options);
    if pipeline.degraded && !options.allow_degraded {
        eprintln!(
            "goot solve: degraded — no judge was consulted, so the scores are heuristic and \
             the answer was not merged. Pass --allow-degraded to accept the result anyway."
        );
        return 3;
    }
    0
}

// ---------------------------------------------------------------- graph ----

/// The Graph-of-Thought knobs, with the defaults the search runs on.
fn graph_config(options: &Options) -> graph::GraphConfig {
    let defaults = graph::GraphConfig::default();
    graph::GraphConfig {
        goal: options.goal.clone().unwrap_or_default(),
        ask: options
            .ask
            .clone()
            .or_else(|| options.goal.clone())
            .unwrap_or_default(),
        depth: options.depth.unwrap_or(defaults.depth).max(1),
        roots: options.roots.unwrap_or(defaults.roots).max(1),
        beam: options.beam.unwrap_or(defaults.beam).max(1),
        expand: options.expand.unwrap_or(defaults.expand).max(1),
        keep: options.keep.max(1),
        aggregate: options.aggregate,
        max_calls: options.max_calls.unwrap_or(defaults.max_calls).max(1),
        temperature_generate: options.temperature.unwrap_or(defaults.temperature_generate),
        temperature_judge: options
            .judge_temperature
            .unwrap_or(defaults.temperature_judge),
        diversity_threshold: options.diversity.unwrap_or(defaults.diversity_threshold),
    }
}

/// True when this invocation is a graph search: the "graph" command, or a
/// "solve" that was told to use the graph strategy.
fn graph_search(command: &str, strategy: &str) -> bool {
    command == "graph" || (command == "solve" && matches!(strategy, "graph" | "got"))
}

fn cmd_graph(options: &Options, settings: &config::Config, settings_path: &Path) -> i32 {
    if options.goal.is_none() {
        eprintln!("goot graph: --goal is required (the end-state, option-free)");
        return 2;
    }
    // A graph search has no offline path (see graph_search): the pre-flight
    // check in main refuses --no-llm before the config is even created.
    let client = match build_llm(options, settings) {
        Some(client) => client,
        None => {
            eprintln!(
                "goot graph: needs a model — set \"api_key\" in {}.\n\
                 Every node of the graph is written and judged by the model: there is no offline \
version of this search.",
                settings_path.display()
            );
            return 2;
        }
    };

    let config = graph_config(options);
    // The shape report reads the run against what it was asked to do: a star
    // that was requested is not a collapse.
    let intent = shape::Intent::new(config.depth, config.aggregate);
    let run = match graph::search(&client, config) {
        Ok(run) => run,
        Err(err) => {
            eprintln!(
                "goot graph: the search failed ({}); nothing was produced",
                err
            );
            return 1;
        }
    };

    emit_graph(&run, options, intent);
    if run.degraded && !options.allow_degraded {
        eprintln!(
            "goot graph: degraded — some stage fell back to a weaker path. Pass --allow-degraded to accept the result anyway."
        );
        return 3;
    }
    0
}

/// The machine-readable result of a graph search. The shape of the run is
/// part of it: a graph run always reports the shape it had.
pub fn graph_result_json(run: &graph::GraphRun, intent: shape::Intent) -> Json {
    let mut root = run.to_json();
    root.insert("shape", shape::of_graph(run, intent).to_json());
    root
}

/// The machine-readable result of a fan-out. A fan-out has no shape to
/// report: one level, no edges, by definition.
pub fn pipeline_result_json(pipeline: &Pipeline) -> Json {
    pipeline_json(pipeline)
}

fn emit_graph(run: &graph::GraphRun, options: &Options, intent: shape::Intent) {
    if options.json {
        println!("{}", graph_result_json(run, intent).to_json_string());
    } else {
        println!("{}", run.answer);
        eprintln!();
        eprintln!("--- goot graph ---");
        for line in &run.trace {
            eprintln!("  {}", line);
        }
        eprintln!(
            "  nodes: {} · edges: {} · merge nodes: {} · final: {} · model: {}{}",
            run.graph.nodes.len(),
            run.graph.edges.len(),
            run.graph.merge_nodes().len(),
            run.final_ids.join(", "),
            run.llm_label,
            if run.degraded { " · DEGRADED" } else { "" }
        );
        eprintln!(
            "  calls: {} · tokens: {} prompt + {} completion = {} total",
            run.calls,
            run.prompt_tokens,
            run.completion_tokens,
            run.prompt_tokens + run.completion_tokens
        );
        eprintln!("  --- shape ---");
        for line in shape::of_graph(run, intent).lines() {
            eprintln!("    {}", line);
        }
        if let Some(report) = &run.floor {
            eprintln!("  {}", report);
        }
    }

    if let Some(dir) = &options.out {
        if let Err(err) = write_graph_artifacts(run, dir, intent) {
            eprintln!("goot: cannot write artifacts to {}: {}", dir, err);
        }
    }
}

fn write_graph_artifacts(
    run: &graph::GraphRun,
    dir: &str,
    intent: shape::Intent,
) -> Result<(), String> {
    let base = PathBuf::from(dir);
    fs::create_dir_all(&base).map_err(|e| e.to_string())?;

    fs::write(base.join("answer.md"), &run.answer).map_err(|e| e.to_string())?;
    fs::write(
        base.join("graph.json"),
        run.graph.to_json().to_json_string(),
    )
    .map_err(|e| e.to_string())?;
    fs::write(base.join("graph.dot"), run.graph.to_dot()).map_err(|e| e.to_string())?;
    fs::write(base.join("graph.md"), run.graph.to_markdown()).map_err(|e| e.to_string())?;
    // The shape travels with the artifacts: a later session can ask what
    // shape this run had without running it again.
    fs::write(
        base.join("run.json"),
        graph_result_json(run, intent).to_json_string(),
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        base.join("shape.json"),
        shape::of_graph(run, intent).to_json().to_json_string(),
    )
    .map_err(|e| e.to_string())?;

    let mut trace = String::new();
    trace.push_str("# goot graph trace\n\n");
    for line in &run.trace {
        trace.push_str(&format!("- {}\n", line));
    }
    trace.push_str(&format!(
        "\n- model: {}\n- degraded: {}\n- calls: {}\n- nodes: {}\n- edges: {}\n- merge nodes: {}\n- final: {}\n- tokens: {} prompt + {} completion = {} total\n",
        run.llm_label,
        run.degraded,
        run.calls,
        run.graph.nodes.len(),
        run.graph.edges.len(),
        run.graph.merge_nodes().len(),
        run.final_ids.join(", "),
        run.prompt_tokens,
        run.completion_tokens,
        run.prompt_tokens + run.completion_tokens
    ));
    if let Some(report) = &run.floor {
        trace.push_str("\n");
        trace.push_str(&report.to_markdown());
    }
    fs::write(base.join("trace.md"), trace).map_err(|e| e.to_string())?;

    Ok(())
}

// ---------------------------------------------------------------- shape ----

/// Read the shape of a run back from an artifact.
///
/// A graph run reports its shape while it runs. This asks the same question
/// about a run that already happened: `goot shape --from out/run.json`.
/// An artifact that carries the shape answers with it verbatim — intent
/// included, so the verdict is the one that was made. An artifact that does
/// not carry one is rebuilt from what it does carry, and says plainly that
/// the intent was lost.
fn cmd_shape(options: &Options) -> i32 {
    let path = match options.from_file.clone() {
        Some(path) => path,
        None => {
            eprintln!(
                "goot shape: --from <file|dir> is required (a run.json, a graph.json, a \
                 pipeline.json, or a directory holding them)"
            );
            return 2;
        }
    };
    let path = PathBuf::from(&path);
    let file = if path.is_dir() {
        path.join("run.json")
    } else {
        path
    };
    let text = match fs::read_to_string(&file) {
        Ok(text) => text,
        Err(err) => {
            eprintln!("goot shape: cannot read {}: {}", file.display(), err);
            return 2;
        }
    };
    let doc = match Json::parse(&text) {
        Ok(doc) => doc,
        Err(err) => {
            eprintln!("goot shape: {} is not valid JSON: {}", file.display(), err);
            return 2;
        }
    };
    let shape = match shape::from_document(&doc) {
        Some(shape) => shape,
        None => {
            eprintln!(
                "goot shape: {} carries no shape — expected a graph run's run.json or \
                 graph.json, or a fan-out's pipeline.json",
                file.display()
            );
            return 2;
        }
    };
    if options.json {
        println!("{}", shape.to_json().to_json_string());
    } else {
        for line in shape.lines() {
            println!("{}", line);
        }
    }
    0
}

// ---------------------------------------------------------------- score ----

fn cmd_score(options: &Options, settings: &config::Config, settings_path: &Path) -> i32 {
    let candidates = match load_candidates(options) {
        Ok(candidates) => candidates,
        Err(err) => {
            eprintln!("goot score: {}", err);
            return 2;
        }
    };
    if candidates.is_empty() {
        eprintln!("goot score: nothing to score. Pass --candidate <file> (repeatable) or --candidate-text <text>.");
        return 2;
    }

    let config = base_config(options);
    let client = build_llm(options, settings);

    let branches: Vec<Branch> = candidates
        .iter()
        .enumerate()
        .map(|(index, text)| Branch {
            id: format!("c{}", index + 1),
            persona: "supplied".to_string(),
            persona_name: "supplied candidate".to_string(),
            text: text.clone(),
            summary: crate::util::truncate_words(text, 45),
            max_similarity: 0.0,
            regenerated: false,
            prompt_tokens: 0,
            completion_tokens: 0,
        })
        .collect();

    // A judge file: the branches were scored outside this binary, by an agent
    // with its own model. No model call here, so no key is needed.
    let judge_name: Option<String>;
    let (scores, degraded) = if let Some(path) = &options.judge_file {
        let branch_ids: Vec<String> = branches.iter().map(|b| b.id.clone()).collect();
        match crate::judge::parse_judge_file(Path::new(path), &branch_ids) {
            Ok(result) => {
                judge_name = Some(result.judge.clone());
                // The notice names where the scores came from, and only
                // now: the file parsed, so it IS the source. A judge file
                // that did not parse must not get a success notice.
                eprintln!(
                    "goot score: the scores come from the supplied judge file ({}).",
                    result.judge
                );
                (result.scores, result.degraded)
            }
            Err(err) => {
                eprintln!("goot score: {}", err);
                return 2;
            }
        }
    } else {
        judge_name = None;
        match client.as_ref() {
            Some(client) => match engine::score_branches(client, &config, &branches) {
                Ok(result) => result,
                Err(err) => {
                    // The judge is unreachable: fall back to the offline scorer
                    // instead of failing the whole run.
                    eprintln!(
                        "goot score: the model call failed ({}), falling back to the offline scorer",
                        err
                    );
                    (heuristic_scores(&config, &branches), true)
                }
            },
            None => {
                if !options.no_llm {
                    eprintln!(
                        "goot score: no \"api_key\" in {} — scoring offline",
                        settings_path.display()
                    );
                }
                (heuristic_scores(&config, &branches), true)
            }
        }
    };

    if degraded && client.is_some() && options.judge_file.is_none() {
        eprintln!(
            "goot score: the judge did not deliver a usable score for every branch — the rows marked HEURISTIC are not judgements."
        );
    }

    if options.json {
        let mut fields = vec![
            ("scores", scores_json(&scores)),
            ("degraded", Json::Bool(degraded)),
            (
                "candidates",
                Json::arr(branches.iter().map(|b| Json::string(&b.text)).collect()),
            ),
        ];
        if let Some(name) = &judge_name {
            fields.insert(0, ("judge", Json::string(name)));
        }
        let payload = Json::obj(fields);
        println!("{}", payload.to_json_string());
    } else {
        print_score_table(&scores, &branches, degraded);
    }
    if degraded && !options.allow_degraded {
        eprintln!(
            "goot score: degraded — no usable judge was consulted, so these scores are not judgements. Pass --allow-degraded to accept the result anyway."
        );
        return 3;
    }
    0
}

fn heuristic_scores(config: &PipelineConfig, branches: &[Branch]) -> Vec<Score> {
    engine::heuristic_scores(config, branches)
}

// ---------------------------------------------------------------- merge ----

fn cmd_merge(options: &Options, settings: &config::Config, settings_path: &Path) -> i32 {
    let candidates = match load_candidates(options) {
        Ok(candidates) => candidates,
        Err(err) => {
            eprintln!("goot merge: {}", err);
            return 2;
        }
    };
    if candidates.is_empty() {
        eprintln!("goot merge: nothing to merge. Pass --candidate <file> (repeatable).");
        return 2;
    }

    let mut config = base_config(options);
    config.keep = options.keep;
    let client = build_llm(options, settings);

    let branches: Vec<Branch> = candidates
        .iter()
        .enumerate()
        .map(|(index, text)| Branch {
            id: format!("c{}", index + 1),
            persona: "supplied".to_string(),
            persona_name: "supplied candidate".to_string(),
            text: text.clone(),
            summary: crate::util::truncate_words(text, 45),
            max_similarity: 0.0,
            regenerated: false,
            prompt_tokens: 0,
            completion_tokens: 0,
        })
        .collect();

    // A judge file: the candidates were scored outside this binary, by an
    // agent with its own model. It replaces the SCORING stage only — the
    // merge itself is still written by a model, and the tool says so when
    // there is none. A judge file never turns a merge into "pick the
    // highest score": that would be a different command wearing this one's
    // name.
    let judge_name: Option<String>;
    let (scores, mut degraded) = if let Some(path) = &options.judge_file {
        let branch_ids: Vec<String> = branches.iter().map(|b| b.id.clone()).collect();
        match crate::judge::parse_judge_file(Path::new(path), &branch_ids) {
            Ok(result) => {
                judge_name = Some(result.judge.clone());
                // Same as in cmd_score: the notice goes out only once the
                // file has parsed. The judge file supplies the SCORES; the
                // merged answer is still written by a model, and the run
                // says so below if there is none.
                eprintln!(
                    "goot merge: the scores come from the supplied judge file ({}). \
                     It supplies the scores, not the merged answer.",
                    result.judge
                );
                // The file lists the scores in the order of the branches; the
                // merge keeps the best ones, so they are ranked here first.
                let mut scores = result.scores;
                scores.sort_by(|a, b| {
                    b.total
                        .partial_cmp(&a.total)
                        .unwrap_or(std::cmp::Ordering::Equal)
                });
                (scores, result.degraded)
            }
            Err(err) => {
                eprintln!("goot merge: {}", err);
                return 2;
            }
        }
    } else {
        judge_name = None;
        match client.as_ref() {
            Some(client) => match engine::score_branches(client, &config, &branches) {
                Ok(result) => result,
                Err(err) => {
                    eprintln!(
                        "goot merge: the model call failed ({}), falling back to the offline scorer",
                        err
                    );
                    (heuristic_scores(&config, &branches), true)
                }
            },
            None => {
                if !options.no_llm {
                    eprintln!(
                        "goot merge: no \"api_key\" in {} — merging offline",
                        settings_path.display()
                    );
                }
                (heuristic_scores(&config, &branches), true)
            }
        }
    };

    let kept_ids = engine::prune(&scores, &[], config.keep);
    let kept: Vec<(String, String)> = kept_ids
        .iter()
        .filter_map(|id| {
            branches
                .iter()
                .find(|b| &b.id == id)
                .map(|b| (b.id.clone(), b.text.clone()))
        })
        .collect();

    if kept.is_empty() {
        eprintln!("goot merge: no candidate survived pruning");
        return 1;
    }

    let mut prompt_tokens: u64 = 0;
    let mut completion_tokens: u64 = 0;
    let answer = match client.as_ref() {
        Some(client) => {
            // Same contract as the pipeline merge: the weakest link of every
            // kept candidate travels into the prompt. cmd_merge has no attack
            // stage, so there is no red team objection to carry.
            let caveats: Vec<(String, String)> = kept_ids
                .iter()
                .filter_map(|id| {
                    scores
                        .iter()
                        .find(|score| &score.branch_id == id)
                        .map(|score| (score.branch_id.clone(), score.weakest_link.clone()))
                })
                .filter(|(_, link)| !link.trim().is_empty())
                .collect();
            let prompt =
                crate::prompts::merge_branches(&config.goal, &config.ask, &kept, &caveats, "");
            match client.chat(&prompt.system, &prompt.user, config.temperature_judge) {
                Ok(reply) => {
                    prompt_tokens += reply.prompt_tokens;
                    completion_tokens += reply.completion_tokens;
                    reply.content.trim().to_string()
                }
                Err(err) => {
                    degraded = true;
                    eprintln!(
                        "goot merge: model call failed ({}), returning the best candidate",
                        err
                    );
                    kept[0].1.clone()
                }
            }
        }
        None => {
            // No model to write the merged answer. The best candidate is
            // returned, and it is NOT a merge: the tool says so, and the run
            // is degraded. A judge file does not change this — it supplies
            // the scores, not the synthesis.
            degraded = true;
            if options.judge_file.is_some() {
                eprintln!(
                    "goot merge: no model to write the merged answer — returning the highest \
                     scoring candidate unmerged. The judge file supplied the scores; it cannot \
                     supply the merge."
                );
            } else {
                eprintln!("goot merge: offline — returning the highest scoring candidate unmerged");
            }
            kept[0].1.clone()
        }
    };

    let report = floor::check(&config.ask, &answer);
    let mut trace = vec![format!(
        "merge: kept {} of {}",
        kept.len(),
        candidates.len()
    )];
    if let Some(name) = &judge_name {
        trace.push(format!("merge: scored by the outside judge {}", name));
    }
    let pipeline = Pipeline {
        config: config.clone(),
        branches,
        scores,
        attack: None,
        kept_ids,
        answer: answer.clone(),
        floor: Some(report),
        trace,
        degraded,
        prompt_tokens,
        completion_tokens,
        llm_label: client
            .as_ref()
            .map(|c| c.label())
            .or_else(|| judge_name.clone())
            .unwrap_or_else(|| "none".to_string()),
    };

    emit_pipeline(&pipeline, options);
    if pipeline.degraded && !options.allow_degraded {
        eprintln!(
            "goot merge: degraded — the answer was not merged by a model. Pass --allow-degraded to accept the result anyway."
        );
        return 3;
    }
    0
}

// ------------------------------------------------------ score-thoughts ----

/// Score a batch of thoughts with the deterministic BFS scorer.
///
/// The batch arrives on **stdin** as one JSON object, and the answer goes
/// to **stdout** as one JSON object — the same bytes the Python scorer
/// this command replaces printed. That byte-level promise is the whole
/// point: an agent that used to pipe a batch into the script gets the same
/// document back.
///
/// The command is **offline**: no API key, no model call.
///
/// Exit codes: `0` success, `2` a usage or input error (which is where the
/// oracle crashes too).
fn cmd_score_thoughts(options: &Options) -> i32 {
    use crate::thought_score::{self, MaxKeep, TaskType, Threshold};

    let mut input = String::new();
    if let Err(err) = std::io::Read::read_to_string(&mut std::io::stdin(), &mut input) {
        eprintln!("goot score-thoughts: cannot read stdin: {}", err);
        return 2;
    }

    let mut batch = match thought_score::parse_batch(&input) {
        Ok(batch) => batch,
        Err(err) => {
            eprintln!("goot score-thoughts: {}", err);
            return 2;
        }
    };

    // The command-line flags OVERRIDE the batch's own fields.
    if let Some(name) = &options.task_type {
        match name.as_str() {
            "code-gen" => batch.task_type = TaskType::CodeGen,
            "research" => batch.task_type = TaskType::Research,
            "debug" => batch.task_type = TaskType::Debug,
            other => {
                // A typo must not score with the wrong weights silently.
                eprintln!(
                    "goot score-thoughts: unknown --task-type {:?} — expected code-gen, research or debug",
                    other
                );
                return 2;
            }
        }
    }
    if let Some(raw) = &options.threshold {
        match raw.parse::<f64>() {
            Ok(value) => {
                batch.threshold = Threshold::Num {
                    value,
                    raw: raw.clone(),
                };
            }
            Err(_) => {
                eprintln!(
                    "goot score-thoughts: --threshold needs a number, got {:?}",
                    raw
                );
                return 2;
            }
        }
    }
    if let Some(raw) = &options.max_keep {
        match raw.parse::<i64>() {
            Ok(n) if n >= 0 => batch.max_keep = MaxKeep::Count(n as usize),
            Ok(n) => batch.max_keep = MaxKeep::Negative(n),
            Err(_) => {
                eprintln!(
                    "goot score-thoughts: --max-keep needs an integer, got {:?}",
                    raw
                );
                return 2;
            }
        }
    }

    let result = thought_score::score_batch(
        batch.task_type,
        &batch.thoughts,
        &batch.threshold,
        &batch.max_keep,
    );
    // `to_python_pretty` is Python's `json.dumps(..., indent=2)` and it
    // ends with the trailing newline `print()` adds.
    print!(
        "{}",
        thought_score::render_document(&result).to_python_pretty()
    );
    0
}

// ----------------------------------------------------------------- rank ----

/// Rank a scores file without any model call: normalize the scores, drop the
/// branches the red team killed, prune to the top K, and report every drop
/// with its reason. The judge may live outside this binary — the *selection*
/// must not.
fn cmd_rank(options: &Options) -> i32 {
    let path = match options.scores_file.clone() {
        Some(path) => path,
        None => {
            eprintln!("goot rank: --scores <file.json> is required");
            return 2;
        }
    };
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(err) => {
            eprintln!("goot rank: cannot read {}: {}", path, err);
            return 2;
        }
    };
    let root = match Json::parse(&text) {
        Ok(root) => root,
        Err(err) => {
            eprintln!("goot rank: {} is not valid JSON: {}", path, err);
            return 2;
        }
    };
    let (mut scores, notes) = match crate::rank::parse_scores(&root) {
        Ok(parsed) => parsed,
        Err(err) => {
            eprintln!("goot rank: {}", err);
            return 2;
        }
    };
    if options.recompute {
        for score in scores.iter_mut() {
            score.total = crate::rubric::total_from(&score.dims);
        }
    }
    let mut result = crate::rank::rank(&scores, &options.killed, options.keep);
    result.notes = notes;

    if result.notes.rescaled {
        eprintln!(
            "goot rank: a dimension was above 5 — the file used a 0..100 scale; values were rescaled to 0..5."
        );
    }
    let heuristic_rows = result
        .scores
        .iter()
        .filter(|s| s.source == ScoreSource::Heuristic)
        .count();
    if heuristic_rows > 0 {
        eprintln!(
            "goot rank: {} of {} scores are HEURISTIC — those rows are not judgements.",
            heuristic_rows,
            result.scores.len()
        );
    }

    if options.json {
        let payload = Json::obj(vec![
            (
                "kept",
                Json::arr(
                    result
                        .kept
                        .iter()
                        .map(|id| Json::string(id.as_str()))
                        .collect(),
                ),
            ),
            (
                "dropped",
                Json::arr(
                    result
                        .dropped
                        .iter()
                        .map(|drop| {
                            Json::obj(vec![
                                ("branch_id", Json::string(&drop.branch_id)),
                                ("reason", Json::string(&drop.reason)),
                            ])
                        })
                        .collect(),
                ),
            ),
            ("scores", scores_json(&result.scores)),
            (
                "notes",
                Json::obj(vec![
                    ("rescaled", Json::Bool(result.notes.rescaled)),
                    (
                        "assumed_heuristic",
                        Json::Bool(result.notes.assumed_heuristic),
                    ),
                ]),
            ),
        ]);
        println!("{}", payload.to_json_string());
    } else {
        print_rank_table(&result);
    }
    0
}

fn print_rank_table(result: &crate::rank::RankResult) {
    println!(
        "{:<8} {:<6} {:>6}  {:<11} {:>4} {:>4} {:>4} {:>4} {:>4} {:>4}  {}",
        "branch",
        "status",
        "total",
        "source",
        "goal",
        "mech",
        "evid",
        "risk",
        "cost",
        "nov",
        "weakest link"
    );
    for score in &result.scores {
        let dim = |key: &str| score.dims.get(key).copied().unwrap_or(0.0);
        let status = if result.kept.iter().any(|id| id == &score.branch_id) {
            "keep"
        } else {
            "drop"
        };
        println!(
            "{:<8} {:<6} {:>6.1}  {:<11} {:>4.1} {:>4.1} {:>4.1} {:>4.1} {:>4.1} {:>4.1}  {}",
            score.branch_id,
            status,
            score.total,
            score.source.label(),
            dim("goal_fidelity"),
            dim("mechanism"),
            dim("evidence"),
            dim("risk"),
            dim("cost"),
            dim("novelty"),
            crate::util::truncate_words(&score.weakest_link, 12)
        );
    }
    if !result.dropped.is_empty() {
        println!("\ndropped:");
        for drop in &result.dropped {
            println!("  {} — {}", drop.branch_id, drop.reason);
        }
    }
}

// ---------------------------------------------------------------- floor ----

fn cmd_floor(options: &Options) -> i32 {
    let ask = match options.ask.clone().or_else(|| options.goal.clone()) {
        Some(ask) => ask,
        None => {
            eprintln!("goot floor: --ask is required");
            return 2;
        }
    };
    let answer = match load_candidates(options) {
        Ok(mut answers) if !answers.is_empty() => answers.remove(0),
        _ => {
            eprintln!("goot floor: pass --answer <file> or --answer-text <text>");
            return 2;
        }
    };
    let report = floor::check(&ask, &answer);
    if options.json {
        let payload = Json::obj(vec![
            (
                "used",
                Json::num((report.ask_terms.len() - report.missing.len()) as f64),
            ),
            ("total", Json::num(report.ask_terms.len() as f64)),
            (
                "missing",
                Json::arr(
                    report
                        .missing
                        .iter()
                        .map(|t| Json::string(t.surface.clone()))
                        .collect(),
                ),
            ),
            ("report", Json::string(report.to_markdown())),
        ]);
        println!("{}", payload.to_json_string());
    } else {
        println!("{}", report.to_markdown());
    }
    if options.strict && !report.is_clean() {
        return 1;
    }
    0
}

// ------------------------------------------------------------- validate ----

/// Check a text against a constraint spec.
///
/// The Constraint Loop in the protocol is an agent-side loop: the agent
/// repairs an answer until it satisfies the constraint. This command is the
/// machine side of that contract -- it checks the constraints that can be
/// stated as data, so the agent does not have to take its own word for it.
///
/// Exit codes: 0 the text satisfies the spec, 1 it does not, 2 the spec or
/// the input could not be read.
fn cmd_validate(options: &Options) -> i32 {
    let spec_path = match options.spec_file.as_ref() {
        Some(path) => path,
        None => {
            eprintln!("goot validate: --spec <file.json> is required");
            return 2;
        }
    };
    let spec_text = match fs::read_to_string(spec_path) {
        Ok(text) => text,
        Err(err) => {
            eprintln!("goot validate: cannot read {}: {}", spec_path, err);
            return 2;
        }
    };
    let rules = match validate::parse_spec(&spec_text) {
        Ok(rules) => rules,
        Err(errors) => {
            eprintln!("goot validate: the spec is not usable:");
            for err in &errors {
                eprintln!("  - {}", err);
            }
            return 2;
        }
    };

    let text = match options.validate_input.as_ref() {
        Some(path) => match fs::read_to_string(path) {
            Ok(text) => text,
            Err(err) => {
                eprintln!("goot validate: cannot read {}: {}", path, err);
                return 2;
            }
        },
        None => {
            eprintln!("goot validate: --validate-input <file> is required");
            return 2;
        }
    };

    let payload = validate::report_json(&text, &rules);
    println!("{}", payload.to_json_string());
    if payload.get("pass").and_then(|v| v.as_bool()) == Some(true) {
        0
    } else {
        1
    }
}

// -------------------------------------------------------------- replay ----

/// `goot replay --fixture <file>`: run the red team again on a frozen run.
///
/// The branches and the judge's scores come from the fixture, so nothing is
/// generated and nothing is judged. Only the red team runs. Two replays of
/// the same fixture with different flags therefore differ in the red team's
/// prompt alone -- which is what makes them comparable.
fn cmd_replay(options: &Options, settings: &config::Config, settings_path: &Path) -> i32 {
    let path = match options.fixture_file.as_ref() {
        Some(path) => path,
        None => {
            eprintln!("goot replay: --fixture <file> is required");
            return 2;
        }
    };
    let frozen = match fixture::Fixture::read_any(path) {
        Ok(frozen) => frozen,
        Err(err) => {
            eprintln!("goot replay: {}", err);
            return 2;
        }
    };

    let client = match build_llm(options, settings) {
        Some(client) => client,
        None => {
            eprintln!(
                "goot replay: needs a model — set \"api_key\" in {}.\n\
                 A replay runs the red team only, but the red team is the model.",
                settings_path.display()
            );
            return 2;
        }
    };

    // The width of the shortlist the red team sees. Without a flag it is
    // the production width: keep + 2.
    let keep = if options.keep > 0 {
        options.keep
    } else {
        frozen.keep
    };
    let width = options.shortlist.unwrap_or_else(|| keep.max(2) + 2);
    let with_objection = !options.no_objection;
    // Where the shortlist starts, in ranks. Without the flag it starts at
    // the best branch, which is the production behaviour: the red team
    // sees the best `width` branches.
    let offset = options.shortlist_offset.unwrap_or(0);

    // An explicit set of branch ids, when given, replaces the width/offset
    // selection. This is what lets a design hold the number of branches
    // seen fixed while varying WHICH branches are seen.
    // --decision-only measures the red team's kill decision and nothing
    // else: the branches it was shown are the branches that can survive.
    // In the production path `prune()` walks the whole score list, so a
    // branch outside the shortlist can be promoted into the merge — which
    // makes the survivor set a function of the ordering too.
    let explicit_ids: Option<Vec<String>> = match options.shortlist_set.as_ref() {
        Some(ids) => Some(ids.clone()),
        None if options.decision_only => Some(
            engine::build_shortlist_range(
                &frozen.scores,
                &frozen.branches,
                width,
                offset,
                with_objection,
            )
            .iter()
            .map(|c| c.id.clone())
            .collect(),
        ),
        None => None,
    };

    let outcome = match explicit_ids.as_ref() {
        Some(ids) => match engine::replay_attack_ids(
            &client,
            &frozen.goal,
            &frozen.ask,
            &frozen.branches,
            &frozen.scores,
            ids,
            with_objection,
        ) {
            Ok(outcome) => outcome,
            Err(err) => {
                eprintln!("goot replay: {}", err);
                return 2;
            }
        },
        None => match engine::replay_attack_range(
            &client,
            &frozen.goal,
            &frozen.ask,
            keep,
            &frozen.branches,
            &frozen.scores,
            width,
            offset,
            with_objection,
        ) {
            Ok(outcome) => outcome,
            Err(err) => {
                eprintln!(
                    "goot replay: the model call failed ({}); nothing was produced",
                    err
                );
                return 1;
            }
        },
    };

    // With --merge, the surviving branches are merged the way the pipeline
    // merges them: the same caveats, the same objection, the same fallback.
    // The merge is a second model call, so it can fail on its own.
    let merge = if options.merge {
        Some(engine::merge_survivors(
            &client,
            &frozen.goal,
            &frozen.ask,
            &frozen.branches,
            &frozen.scores,
            &outcome.kept,
            &outcome.objection,
            &outcome.weakest_link,
            options.judge_temperature.unwrap_or(0.2),
        ))
    } else {
        None
    };

    if options.json {
        let mut json = replay_json(&frozen, &outcome, width, with_objection);
        json.insert("shortlist_offset", Json::num(offset as f64));
        json.insert(
            "shortlist_set",
            Json::arr(
                options
                    .shortlist_set
                    .as_ref()
                    .map(|ids| ids.iter().map(|id| Json::string(id)).collect())
                    .unwrap_or_default(),
            ),
        );
        json.insert("decision_only", Json::Bool(options.decision_only));
        if let Some(merge) = merge.as_ref() {
            json.insert("merged_answer", Json::string(&merge.answer));
            json.insert(
                "merged_ids",
                Json::arr(merge.merged_ids.iter().map(|id| Json::string(id)).collect()),
            );
            json.insert("merge_degraded", Json::Bool(merge.degraded));
            json.insert("merge_empty", Json::Bool(merge.empty));
            json.insert(
                "merge_caveats",
                Json::arr(
                    merge
                        .caveats
                        .iter()
                        .map(|(id, link)| {
                            Json::obj(vec![
                                ("id", Json::string(id)),
                                ("weakest_link", Json::string(link)),
                            ])
                        })
                        .collect(),
                ),
            );
            json.insert("merge_prompt", Json::string(&merge.prompt));
            json.insert("merge_response", Json::string(&merge.response));
            let floor_report = crate::floor::check(&frozen.ask, &merge.answer);
            json.insert(
                "merge_floor",
                Json::obj(vec![
                    ("ask_terms", Json::num(floor_report.ask_terms.len() as f64)),
                    (
                        "missing",
                        Json::arr(
                            floor_report
                                .missing
                                .iter()
                                .map(|t| Json::string(&t.surface))
                                .collect(),
                        ),
                    ),
                    ("covered_ratio", Json::num(floor_report.covered_ratio())),
                    ("clean", Json::Bool(floor_report.is_clean())),
                ]),
            );
        }
        println!("{}", json.to_json_string());
    } else {
        println!("shortlist: {}", outcome.shortlist.join(", "));
        println!(
            "killed: {} · kept: {}",
            outcome.killed_ids.len(),
            outcome.kept.join(", ")
        );
        for kill in &outcome.kills {
            if kill.reason.is_empty() {
                println!(
                    "  {} — named without a reason, so it survives",
                    kill.branch_id
                );
            } else {
                println!("  {} — {}", kill.branch_id, kill.reason);
            }
        }
        if outcome.kept_empty {
            println!("no branch survived pruning: there is no answer to merge");
        }
        if let Some(merge) = merge.as_ref() {
            println!("merged: {}", merge.answer);
            if merge.degraded {
                println!("  (the merge failed — the best surviving branch was returned)");
            }
        }
    }

    match replay_failure_kind(outcome.degraded, merge.as_ref()) {
        ReplayFailure::None => 0,
        ReplayFailure::RedTeamUnreadable => {
            if !options.allow_degraded {
                eprintln!(
                    "goot replay: degraded — the red team's reply could not be read. Pass --allow-degraded to accept it anyway."
                );
                return 3;
            }
            0
        }
        ReplayFailure::MergeFailed => {
            if !options.allow_degraded {
                eprintln!(
                    "goot replay: degraded — the merge could not be read. Pass --allow-degraded to accept it anyway."
                );
                return 3;
            }
            0
        }
        ReplayFailure::NothingSurvived => {
            if !options.allow_degraded {
                eprintln!(
                    "goot replay: no answer — the red team killed every branch, so there was nothing to merge. Pass --allow-degraded to accept it anyway."
                );
                return 3;
            }
            0
        }
    }
}

/// Why a replay ended without a usable answer.
///
/// Three different things can end one, and they must not be reported under
/// one message: the red team's reply could not be read (a transport
/// failure), the merge itself failed (also a transport failure), or the
/// red team killed every branch (an OUTCOME of the run — its reply was
/// read perfectly well, it simply rejected everything).
#[derive(Debug, PartialEq, Eq)]
enum ReplayFailure {
    None,
    RedTeamUnreadable,
    MergeFailed,
    NothingSurvived,
}

fn replay_failure_kind(
    red_team_degraded: bool,
    merge: Option<&engine::MergeOutcome>,
) -> ReplayFailure {
    if red_team_degraded {
        return ReplayFailure::RedTeamUnreadable;
    }
    match merge {
        Some(m) if m.degraded && !m.empty => ReplayFailure::MergeFailed,
        Some(m) if m.empty => ReplayFailure::NothingSurvived,
        _ => ReplayFailure::None,
    }
}

/// The JSON a replay prints.
fn replay_json(
    frozen: &fixture::Fixture,
    outcome: &engine::ReplayOutcome,
    width: usize,
    with_objection: bool,
) -> Json {
    let kills = Json::arr(
        outcome
            .kills
            .iter()
            .map(|kill| {
                Json::obj(vec![
                    ("id", Json::string(&kill.branch_id)),
                    ("reason", Json::string(&kill.reason)),
                    ("killed", Json::Bool(!kill.reason.is_empty())),
                ])
            })
            .collect(),
    );

    Json::obj(vec![
        ("version", Json::string(crate::VERSION)),
        (
            "fixture_version",
            Json::num(fixture::FIXTURE_VERSION as f64),
        ),
        ("goal", Json::string(&frozen.goal)),
        ("ask", Json::string(&frozen.ask)),
        ("keep", Json::num(frozen.keep as f64)),
        ("shortlist_width", Json::num(width as f64)),
        ("objection_in_prompt", Json::Bool(with_objection)),
        (
            "shortlist",
            Json::arr(
                outcome
                    .shortlist
                    .iter()
                    .map(|id| Json::string(id))
                    .collect(),
            ),
        ),
        (
            "killed_ids",
            Json::arr(
                outcome
                    .killed_ids
                    .iter()
                    .map(|id| Json::string(id))
                    .collect(),
            ),
        ),
        ("kills", kills),
        (
            "kept",
            Json::arr(outcome.kept.iter().map(|id| Json::string(id)).collect()),
        ),
        ("kept_empty", Json::Bool(outcome.kept_empty)),
        ("objection", Json::string(&outcome.objection)),
        ("weakest_link_of_merge", Json::string(&outcome.weakest_link)),
        ("degraded", Json::Bool(outcome.degraded)),
        ("llm", Json::string(&outcome.llm_label)),
        ("prompt", Json::string(&outcome.prompt)),
        ("response", Json::string(&outcome.response)),
    ])
}

// --------------------------------------------------------------- rubric ----

fn cmd_rubric(_options: &Options) -> i32 {
    let dims: Vec<Json> = rubric::DIMENSIONS
        .iter()
        .map(|dim| {
            Json::obj(vec![
                ("key", Json::string(dim.key)),
                ("weight", Json::num(dim.weight)),
                ("question", Json::string(dim.question)),
            ])
        })
        .collect();
    let personas: Vec<Json> = rubric::PERSONAS
        .iter()
        .map(|persona| {
            Json::obj(vec![
                ("id", Json::string(persona.id)),
                ("name", Json::string(persona.name)),
                ("brief", Json::string(persona.brief)),
                ("angle", Json::string(persona.angle)),
            ])
        })
        .collect();
    let payload = Json::obj(vec![
        ("version", Json::string(crate::VERSION)),
        (
            "scale",
            Json::string("0-5 per dimension, weighted total 0-100"),
        ),
        ("dimensions", Json::arr(dims)),
        ("personas", Json::arr(personas)),
        ("diversity_threshold", Json::num(0.55)),
    ]);
    println!("{}", payload.to_json_string());
    0
}

// ------------------------------------------------------------ selftest ----

fn cmd_selftest(_options: &Options) -> i32 {
    let mut failures: Vec<String> = Vec::new();

    // --- phase 1: full pipeline with a deterministic fake model ------------
    let calls: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(Vec::new()));
    let fake = selftest_llm(calls.clone());
    let config = PipelineConfig {
        goal: "the API stops returning 500 after the deploy".to_string(),
        ask: "Why does the API return 500 after the deploy, within 5 minutes of the rollout?"
            .to_string(),
        branches: 5,
        keep: 2,
        ..PipelineConfig::default()
    };
    let pipeline = match engine::run(Some(&fake), config) {
        Ok(pipeline) => pipeline,
        Err(err) => {
            println!("FAIL  pipeline: {}", err);
            return 1;
        }
    };

    check(
        &mut failures,
        "branches generated",
        pipeline.branches.len() == 5,
    );
    check(
        &mut failures,
        "every branch has a score",
        pipeline.scores.len() == pipeline.branches.len(),
    );
    check(
        &mut failures,
        "judge was used (not heuristic)",
        pipeline
            .scores
            .iter()
            .all(|s| s.source == ScoreSource::LlmJudge),
    );
    check(
        &mut failures,
        "red team killed a branch",
        pipeline
            .attack
            .as_ref()
            .map(|a| !a.killed_ids.is_empty())
            .unwrap_or(false),
    );
    check(
        &mut failures,
        "prune kept exactly --keep branches",
        pipeline.kept_ids.len() == 2,
    );
    check(
        &mut failures,
        "killed branch is not in the kept set",
        pipeline
            .attack
            .as_ref()
            .map(|a| {
                a.killed_ids
                    .iter()
                    .all(|id| !pipeline.kept_ids.contains(id))
            })
            .unwrap_or(true),
    );
    check(
        &mut failures,
        "answer was produced",
        pipeline.answer.contains("MERGED"),
    );
    check(&mut failures, "floor check ran", pipeline.floor.is_some());
    check(&mut failures, "run was not degraded", !pipeline.degraded);

    // --- phase 1b: the shape of that search ---------------------------------
    // The fan-out is a star. Its shape is constant by definition, so the tool
    // never reports it — the trace already says what ran.
    let fanout = shape::of_pipeline(&pipeline);
    check(
        &mut failures,
        "the fan-out reports a star shape",
        fanout.kind == shape::Kind::Star && fanout.levels == 1 && fanout.edges == 0,
    );
    check(
        &mut failures,
        "the fan-out counts the branch the red team killed",
        fanout.killed
            == pipeline
                .attack
                .as_ref()
                .map(|a| a.killed_ids.len())
                .unwrap_or(0),
    );
    check(
        &mut failures,
        "the fan-out has no shape to report",
        pipeline_result_json(&pipeline).get("shape").is_none(),
    );
    println!("--- shape: the fan-out above (never reported by the tool) ---");
    for line in fanout.lines() {
        println!("  {}", line);
    }

    // --- phase 2: duplicate branches must trigger a diversity retry ---------
    let dup = ClosureLlm::new("duplicate", |system, _user, _temp| {
        if system.contains("strict evaluator") {
            Ok(Reply {
                content: r#"{"goal_fidelity":3,"mechanism":3,"evidence":3,"risk":3,"cost":3,"novelty":3,"weakest_link":"w","killer":""}"#.to_string(),
                prompt_tokens: 1,
                completion_tokens: 1,
            })
        } else if system.contains("red team") {
            Ok(Reply {
                content:
                    r#"{"killed_ids":[],"objection":"","weakest_link":"","verdict":"SURVIVES"}"#
                        .to_string(),
                prompt_tokens: 1,
                completion_tokens: 1,
            })
        } else if system.contains("synthesizer") {
            Ok(Reply {
                content: "MERGED".to_string(),
                prompt_tokens: 1,
                completion_tokens: 1,
            })
        } else {
            Ok(Reply {
                content: "identical branch text because the pool restarts the queue".to_string(),
                prompt_tokens: 1,
                completion_tokens: 1,
            })
        }
    });
    let dup_config = PipelineConfig {
        goal: "g".to_string(),
        ask: "a".to_string(),
        branches: 3,
        keep: 1,
        ..PipelineConfig::default()
    };
    match engine::run(Some(&dup), dup_config) {
        Ok(pipeline) => check(
            &mut failures,
            "duplicate branches trigger a diversity regeneration",
            pipeline.branches.iter().any(|b| b.regenerated),
        ),
        Err(err) => check(
            &mut failures,
            &format!("duplicate-branch run failed: {}", err),
            false,
        ),
    }

    // --- phase 3: the floor check catches an unused detail ------------------
    let report = floor::check(
        "Move 12 files to the backup in 5 minutes",
        "Moved the files to the backup.",
    );
    check(
        &mut failures,
        "floor detects the unused '12'",
        report.missing.iter().any(|t| t.normalized == "12"),
    );

    // --- phase 4: offline ranking, no model at all --------------------------
    // The mechanical selection must work when the judge lives somewhere else
    // (an agent scoring its own branches) — that is the no-API-key path.
    let raw = r#"{"scores":[
        {"branch_id":"b1","total":88,"source":"LLM_JUDGE","dims":{"goal_fidelity":4,"mechanism":4,"evidence":4,"risk":3,"cost":4,"novelty":3},"weakest_link":"no rollback plan"},
        {"branch_id":"b2","total":64,"source":"LLM_JUDGE","dims":{"goal_fidelity":3,"mechanism":3,"evidence":2,"risk":2,"cost":3,"novelty":2},"weakest_link":"unverified"},
        {"branch_id":"b3","total":41,"source":"LLM_JUDGE","dims":{"goal_fidelity":2,"mechanism":2,"evidence":2,"risk":2,"cost":2,"novelty":2},"weakest_link":"vague"}
    ]}"#;
    match Json::parse(raw) {
        Ok(root) => match crate::rank::parse_scores(&root) {
            Ok((scores, notes)) => {
                let result = crate::rank::rank(&scores, &["b2".to_string()], 2);
                check(
                    &mut failures,
                    "rank keeps the top-K without a model",
                    result.kept == vec!["b1".to_string(), "b3".to_string()],
                );
                check(
                    &mut failures,
                    "rank drops the killed branch",
                    result
                        .dropped
                        .iter()
                        .any(|d| d.branch_id == "b2" && d.reason.contains("killed")),
                );
                check(
                    &mut failures,
                    "rank does not claim a source it was not told",
                    !notes.assumed_heuristic,
                );
            }
            Err(err) => check(&mut failures, &format!("rank parse failed: {}", err), false),
        },
        Err(err) => check(&mut failures, &format!("rank json failed: {}", err), false),
    }

    // --- phase 5: the first run creates the config file --------------------
    let dir = std::env::temp_dir().join(format!("goot-selftest-cfg-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::create_dir_all(&dir);
    let config_path = dir.join(crate::config::CONFIG_FILE_NAME);
    let created = crate::config::init(&config_path).is_ok() && config_path.exists();
    let readable = crate::config::load(&config_path)
        .map(|loaded| loaded.is_some())
        .unwrap_or(false);
    check(
        &mut failures,
        "the first run creates a readable config file",
        created && readable,
    );
    let _ = std::fs::remove_dir_all(&dir);

    // --- phase 6: the Graph-of-Thought search -----------------------------
    // The fan-out is one level. The graph search is a DAG: nodes, edges, and
    // at least one node with two parents — the merge a tree cannot do.
    let graph_fake = selftest_llm(Arc::new(Mutex::new(Vec::new())));
    let graph_config = crate::graph::GraphConfig {
        goal: "the API stops returning 500 after the deploy".to_string(),
        ask: "Why does the API return 500 after the deploy, within 5 minutes of the rollout?"
            .to_string(),
        depth: 2,
        roots: 4,
        beam: 2,
        expand: 2,
        keep: 1,
        aggregate: true,
        max_calls: 64,
        ..crate::graph::GraphConfig::default()
    };
    let graph_intent = shape::Intent::new(graph_config.depth, graph_config.aggregate);
    match crate::graph::search(&graph_fake, graph_config) {
        Ok(run) => {
            check(
                &mut failures,
                "the graph search grew a graph",
                run.graph.nodes.len() > 4 && !run.graph.edges.is_empty(),
            );
            check(
                &mut failures,
                "the graph has a node with two parents",
                !run.graph.merge_nodes().is_empty()
                    && run
                        .graph
                        .merge_nodes()
                        .iter()
                        .all(|node| node.parents.len() >= 2),
            );
            check(
                &mut failures,
                "every graph node carries a value",
                run.graph.nodes.iter().all(|node| node.score.is_some()),
            );
            check(
                &mut failures,
                "the graph run kept exactly --keep nodes",
                run.final_ids.len() == 1,
            );
            check(
                &mut failures,
                "the graph produced an answer",
                run.answer.contains("MERGED"),
            );
            check(
                &mut failures,
                "the graph run was not degraded",
                !run.degraded,
            );

            // The shape report: this search really was a DAG, with the merge
            // edges a tree cannot have.
            let dag = shape::of_graph(&run, graph_intent);
            check(
                &mut failures,
                "the graph run reports a DAG shape",
                dag.kind == shape::Kind::Dag && dag.merge_nodes > 0,
            );
            check(
                &mut failures,
                "the shape report counts the levels and the calls",
                dag.levels >= 2 && dag.calls.is_some(),
            );
            check(
                &mut failures,
                "the shape report counts the merge edges",
                dag.ops
                    .iter()
                    .any(|(label, count)| *label == "AGGREGATE" && *count > 0),
            );
            check(
                &mut failures,
                "the shape report reads the run against its intent",
                dag.intent == Some(graph_intent)
                    && dag.lines().iter().any(|line| line.contains("intent:")),
            );
            check(
                &mut failures,
                "the graph result always carries the shape",
                graph_result_json(&run, graph_intent).get("shape").is_some(),
            );
            // The shape travels with the artifact: a later session must be
            // able to ask what shape this run had and get the same verdict.
            let stored = graph_result_json(&run, graph_intent);
            match shape::from_document(&stored) {
                Some(read_back) => {
                    check(
                        &mut failures,
                        "the shape survives the round trip through JSON",
                        read_back.kind == dag.kind
                            && read_back.intent == Some(graph_intent)
                            && read_back.merge_nodes == dag.merge_nodes
                            && read_back.calls == dag.calls
                            && read_back.nodes == dag.nodes,
                    );
                    check(
                        &mut failures,
                        "the verdict read back is the verdict that was made",
                        read_back.verdict() == dag.verdict(),
                    );
                }
                None => check(
                    &mut failures,
                    "the shape could not be read back from the artifact",
                    false,
                ),
            }
            // A bare graph document carries no intent: the rebuild must not
            // invent one, and its verdict must not call the run a collapse.
            match shape::from_document(&run.graph.to_json()) {
                Some(rebuilt) => {
                    check(
                        &mut failures,
                        "a graph document without an intent does not get one",
                        rebuilt.intent.is_none(),
                    );
                    check(
                        &mut failures,
                        "a rebuilt shape does not call the run a collapse",
                        !rebuilt.verdict().contains("collapsed"),
                    );
                }
                None => check(
                    &mut failures,
                    "the graph document could not be read back",
                    false,
                ),
            }
            println!("--- shape: the graph run above ---");
            for line in dag.lines() {
                println!("  {}", line);
            }
        }
        Err(err) => check(
            &mut failures,
            &format!("the graph search failed: {}", err),
            false,
        ),
    }

    // --- phase 7: the offline path scores the branches it is given ---------
    // Without a model there is no fan-out: the caller brings the branches.
    // They are scored with the heuristic, pruned, and the best one comes
    // back unmerged — and the run says all of that.
    let offline_config = PipelineConfig {
        goal: "the report is written".to_string(),
        ask: "the report is written".to_string(),
        branches: 2,
        keep: 1,
        use_llm: false,
        candidates: vec![
            "Write the report: the deploy restarts the connection pool.".to_string(),
            "Write the report: the disk filled up.".to_string(),
        ],
        ..PipelineConfig::default()
    };
    match engine::run(None, offline_config) {
        Ok(pipeline) => {
            check(
                &mut failures,
                "the offline run scored the supplied branches",
                pipeline.scores.len() == 2,
            );
            check(
                &mut failures,
                "the offline run kept exactly --keep branches",
                pipeline.kept_ids.len() == 1,
            );
            check(
                &mut failures,
                "the offline run returned an answer",
                !pipeline.answer.trim().is_empty(),
            );
            check(
                &mut failures,
                "the offline run says it was degraded",
                pipeline.degraded,
            );
            check(
                &mut failures,
                "the offline run never claims a judge",
                pipeline
                    .trace
                    .iter()
                    .any(|line| line.contains("no judge was consulted")),
            );
        }
        Err(err) => check(
            &mut failures,
            &format!("the offline run failed: {}", err),
            false,
        ),
    }

    // --- phase 8: the offline thought scorer -------------------------------
    // The scorer must run with no model and no API key, and its bytes must
    // be the oracle's: a code-gen batch of two thoughts scores 0.72/0.41.
    let batch_input = concat!(
        "{\"task_type\": \"code-gen\", \"thoughts\": [",
        "{\"id\": \"A\", \"content\": \"alpha\", \"metrics\": {\"risk_inverted\": 0.8, \"simplicity\": 0.6, \"diagnostic_cost\": 0.9, \"likelihood\": 0.7, \"uniqueness\": 0.5}}, ",
        "{\"id\": \"B\", \"content\": \"beta\", \"metrics\": {\"risk_inverted\": 0.2, \"simplicity\": 0.4, \"diagnostic_cost\": 0.3, \"likelihood\": 0.6, \"uniqueness\": 0.8}}]}",
        "\n"
    );
    match crate::thought_score::parse_batch(batch_input)
        .map(|batch| {
            crate::thought_score::score_batch(
                batch.task_type,
                &batch.thoughts,
                &batch.threshold,
                &batch.max_keep,
            )
        })
        .map(|result| crate::thought_score::render_document(&result).to_python_pretty())
    {
        Ok(bytes) => {
            let bytes: String = bytes;
            check(
                &mut failures,
                "the scorer scores a code-gen batch (A=0.72, B=0.41)",
                bytes.contains("\"score\": 0.72") && bytes.contains("\"score\": 0.41"),
            );
            check(
                &mut failures,
                "the scorer output ends with a newline",
                bytes.ends_with('\n'),
            );
        }
        Err(err) => check(&mut failures, &format!("the scorer failed: {}", err), false),
    }

    if failures.is_empty() {
        println!("goot selftest: PASS (all checks green)");
        0
    } else {
        println!("goot selftest: FAIL");
        for failure in &failures {
            println!("  - {}", failure);
        }
        1
    }
}

fn check(failures: &mut Vec<String>, name: &str, ok: bool) {
    println!("{}  {}", if ok { "ok  " } else { "FAIL" }, name);
    if !ok {
        failures.push(name.to_string());
    }
}

fn selftest_llm(calls: Arc<Mutex<Vec<(String, String)>>>) -> ClosureLlm {
    ClosureLlm::new("selftest", move |system, user, _temp| {
        calls
            .lock()
            .map(|mut c| c.push((system.to_string(), user.to_string())))
            .ok();

        if system.contains("strict evaluator") {
            let good = user.contains("because") || user.contains("pool");
            let score = if good { 4.0 } else { 2.0 };
            Ok(Reply {
                content: format!(
                    "{{\"goal_fidelity\":{},\"mechanism\":{},\"evidence\":3,\"risk\":2,\"cost\":3,\"novelty\":3,\"weakest_link\":\"no rollback plan\",\"killer\":\"unverified in staging\"}}",
                    score, score
                ),
                prompt_tokens: 10,
                completion_tokens: 5,
            })
        } else if system.contains("red team") {
            let first_id = user
                .split("--- ")
                .skip(1)
                .filter_map(|chunk| chunk.split_whitespace().next())
                .map(|s| s.trim_end_matches(" ---").to_string())
                .find(|s| s.starts_with('b'))
                .unwrap_or_default();
            Ok(Reply {
                content: format!(
                    "{{\"kills\":[{{\"id\":\"{}\",\"reason\":\"the first branch shares a mechanism with another\"}}],\"objection\":\"the first branch shares a mechanism with another\",\"weakest_link\":\"no verification step\",\"verdict\":\"SURVIVES\"}}",
                    first_id
                ),
                prompt_tokens: 8,
                completion_tokens: 4,
            })
        } else if system.contains("synthesizer") {
            Ok(Reply {
                content: "MERGED: the deploy restarts the connection pool, so in-flight requests fail; verified by the restart timestamp.".to_string(),
                prompt_tokens: 12,
                completion_tokens: 9,
            })
        } else {
            let angle = user
                .split("YOUR ANGLE — ")
                .nth(1)
                .and_then(|chunk| chunk.split(':').next())
                .unwrap_or("generic")
                .trim()
                .to_string();
            Ok(Reply {
                content: format!(
                    "Branch from {}: the deploy restarts the connection pool, so queued requests are dropped. ASSUMED: the pool size stays at 2.",
                    angle
                ),
                prompt_tokens: 20,
                completion_tokens: 30,
            })
        }
    })
}

// -------------------------------------------------------------- helpers ----

fn load_candidates(options: &Options) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    for path in &options.candidates {
        match fs::read_to_string(path) {
            Ok(text) => out.push(text),
            Err(err) => return Err(format!("cannot read {}: {}", path, err)),
        }
    }
    for text in &options.candidate_texts {
        out.push(text.clone());
    }
    Ok(out)
}

fn scores_json(scores: &[Score]) -> Json {
    Json::arr(
        scores
            .iter()
            .map(|score| {
                let dims = Json::Obj(
                    score
                        .dims
                        .iter()
                        .map(|(k, v)| (k.clone(), Json::num(*v)))
                        .collect(),
                );
                Json::obj(vec![
                    ("branch_id", Json::string(&score.branch_id)),
                    ("total", Json::num(score.total)),
                    ("source", Json::string(score.source.label())),
                    // What the number means, so a reader who only sees the
                    // JSON cannot mistake a marker count for a verdict on
                    // the reasoning. The key 'total' is unchanged.
                    ("meaning", Json::string(score.source.meaning())),
                    ("dims", dims),
                    ("weakest_link", Json::string(&score.weakest_link)),
                    ("killer", Json::string(&score.killer)),
                ])
            })
            .collect(),
    )
}

fn print_score_table(scores: &[Score], branches: &[Branch], degraded: bool) {
    println!(
        "{:<8} {:>6}  {:<11} {:>4} {:>4} {:>4} {:>4} {:>4} {:>4}  {}",
        "branch", "total", "source", "goal", "mech", "evid", "risk", "cost", "nov", "weakest link"
    );
    for score in scores {
        let dim = |key: &str| score.dims.get(key).copied().unwrap_or(0.0);
        println!(
            "{:<8} {:>6.1}  {:<11} {:>4.1} {:>4.1} {:>4.1} {:>4.1} {:>4.1} {:>4.1}  {}",
            score.branch_id,
            score.total,
            score.source.label(),
            dim("goal_fidelity"),
            dim("mechanism"),
            dim("evidence"),
            dim("risk"),
            dim("cost"),
            dim("novelty"),
            crate::util::truncate_words(&score.weakest_link, 12)
        );
    }
    if degraded {
        println!("\n(scored without a judge — these are HEURISTIC scores, not judgements)");
    }
    // The heuristic counts markers and lengths. It cannot tell a sound
    // argument from the same words arranged around an empty one, so the
    // number is a formal signal and the table says so every time.
    let all_heuristic = scores.iter().all(|s| s.source == ScoreSource::Heuristic);
    if all_heuristic && !scores.is_empty() {
        println!(
            "\nHEURISTIC total = a formal signal, not a verdict on the reasoning.\n\
             It counts markers and length; a weak argument can score high by using the right words."
        );
    }
    let _ = branches;
}

fn emit_pipeline(pipeline: &Pipeline, options: &Options) {
    if options.json {
        println!("{}", pipeline_result_json(pipeline).to_json_string());
    } else {
        println!("{}", pipeline.answer);
        eprintln!();
        eprintln!("--- goot trace ---");
        for line in &pipeline.trace {
            eprintln!("  {}", line);
        }
        eprintln!(
            "  scored: {} branches, kept {} · model: {}{}",
            pipeline.branches.len(),
            pipeline.kept_ids.len(),
            pipeline.llm_label,
            if pipeline.degraded {
                " · DEGRADED"
            } else {
                ""
            }
        );
        eprintln!(
            "  tokens: {} prompt + {} completion = {} total",
            pipeline.prompt_tokens,
            pipeline.completion_tokens,
            pipeline.prompt_tokens + pipeline.completion_tokens
        );
        if let Some(report) = &pipeline.floor {
            eprintln!("  {}", report);
        }
    }

    if let Some(dir) = &options.out {
        if let Err(err) = write_artifacts(pipeline, dir) {
            eprintln!("goot: cannot write artifacts to {}: {}", dir, err);
        }
    }
}

fn pipeline_json(pipeline: &Pipeline) -> Json {
    let branches = Json::arr(
        pipeline
            .branches
            .iter()
            .map(|branch| {
                Json::obj(vec![
                    ("id", Json::string(&branch.id)),
                    ("persona", Json::string(&branch.persona)),
                    ("persona_name", Json::string(&branch.persona_name)),
                    ("max_similarity", Json::num(branch.max_similarity)),
                    ("regenerated", Json::Bool(branch.regenerated)),
                    ("text", Json::string(&branch.text)),
                ])
            })
            .collect(),
    );

    let attack = match &pipeline.attack {
        Some(attack) => Json::obj(vec![
            (
                "killed_ids",
                Json::arr(
                    attack
                        .killed_ids
                        .iter()
                        .map(|id| Json::string(id))
                        .collect(),
                ),
            ),
            // The reason behind every kill, so the report says why a branch
            // was dropped and not only that it was.
            (
                "kills",
                Json::arr(
                    attack
                        .kills
                        .iter()
                        .map(|kill| {
                            Json::obj(vec![
                                ("id", Json::string(&kill.branch_id)),
                                ("reason", Json::string(&kill.reason)),
                            ])
                        })
                        .collect(),
                ),
            ),
            ("objection", Json::string(&attack.objection)),
            ("weakest_link_of_merge", Json::string(&attack.weakest_link)),
            ("verdict", Json::string(&attack.verdict)),
        ]),
        None => Json::Null,
    };

    let floor = match &pipeline.floor {
        Some(report) => Json::obj(vec![
            (
                "used",
                Json::num((report.ask_terms.len() - report.missing.len()) as f64),
            ),
            ("total", Json::num(report.ask_terms.len() as f64)),
            (
                "missing",
                Json::arr(
                    report
                        .missing
                        .iter()
                        .map(|t| Json::string(t.surface.clone()))
                        .collect(),
                ),
            ),
        ]),
        None => Json::Null,
    };

    Json::obj(vec![
        ("version", Json::string(crate::VERSION)),
        ("answer", Json::string(&pipeline.answer)),
        ("goal", Json::string(&pipeline.config.goal)),
        ("ask", Json::string(&pipeline.config.ask)),
        ("degraded", Json::Bool(pipeline.degraded)),
        ("llm", Json::string(&pipeline.llm_label)),
        (
            "kept",
            Json::arr(
                pipeline
                    .kept_ids
                    .iter()
                    .map(|id| Json::string(id))
                    .collect(),
            ),
        ),
        ("branches", branches),
        ("scores", scores_json(&pipeline.scores)),
        ("attack", attack),
        ("floor", floor),
        (
            "trace",
            Json::arr(pipeline.trace.iter().map(|l| Json::string(l)).collect()),
        ),
        (
            "usage",
            Json::obj(vec![
                ("prompt_tokens", Json::num(pipeline.prompt_tokens as f64)),
                (
                    "completion_tokens",
                    Json::num(pipeline.completion_tokens as f64),
                ),
            ]),
        ),
    ])
}

fn write_artifacts(pipeline: &Pipeline, dir: &str) -> Result<(), String> {
    let base = PathBuf::from(dir);
    fs::create_dir_all(&base).map_err(|e| e.to_string())?;
    let branches_dir = base.join("branches");
    fs::create_dir_all(&branches_dir).map_err(|e| e.to_string())?;

    fs::write(base.join("answer.md"), &pipeline.answer).map_err(|e| e.to_string())?;
    fs::write(
        base.join("scores.json"),
        scores_json(&pipeline.scores).to_json_string(),
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        base.join("pipeline.json"),
        pipeline_json(pipeline).to_json_string(),
    )
    .map_err(|e| e.to_string())?;

    let mut trace = String::new();
    trace.push_str("# goot trace\n\n");
    for line in &pipeline.trace {
        trace.push_str(&format!("- {}\n", line));
    }
    trace.push_str(&format!(
        "\n- model: {}\n- degraded: {}\n- kept: {}\n- tokens: {} prompt + {} completion = {} total\n",
        pipeline.llm_label,
        pipeline.degraded,
        pipeline.kept_ids.join(", "),
        pipeline.prompt_tokens,
        pipeline.completion_tokens,
        pipeline.prompt_tokens + pipeline.completion_tokens
    ));
    if let Some(report) = &pipeline.floor {
        trace.push_str("\n");
        trace.push_str(&report.to_markdown());
    }
    fs::write(base.join("trace.md"), trace).map_err(|e| e.to_string())?;

    for branch in &pipeline.branches {
        let mut text = String::new();
        text.push_str(&format!(
            "# {} — {}\n\npersona: {}\nmax_similarity: {:.2}\nregenerated: {}\n\n",
            branch.id,
            branch.persona_name,
            branch.persona,
            branch.max_similarity,
            branch.regenerated
        ));
        text.push_str(&branch.text);
        fs::write(branches_dir.join(format!("{}.md", branch.id)), text)
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod replay_failure_tests {
    use super::{replay_failure_kind, ReplayFailure};
    use crate::engine::MergeOutcome;

    fn merge(degraded: bool, empty: bool) -> MergeOutcome {
        MergeOutcome {
            answer: String::new(),
            merged_ids: Vec::new(),
            caveats: Vec::new(),
            red_team: String::new(),
            prompt: String::new(),
            response: String::new(),
            degraded,
            empty,
            trace: Vec::new(),
            prompt_tokens: 0,
            completion_tokens: 0,
        }
    }

    #[test]
    fn a_clean_replay_has_no_failure() {
        assert_eq!(
            replay_failure_kind(false, Some(&merge(false, false))),
            ReplayFailure::None
        );
        assert_eq!(replay_failure_kind(false, None), ReplayFailure::None);
    }

    #[test]
    fn an_unreadable_red_team_reply_is_its_own_failure() {
        assert_eq!(
            replay_failure_kind(true, Some(&merge(false, false))),
            ReplayFailure::RedTeamUnreadable
        );
        // The red team's failure wins even when the merge also failed: it
        // is the earlier one, and the run never got as far as a merge.
        assert_eq!(
            replay_failure_kind(true, Some(&merge(true, false))),
            ReplayFailure::RedTeamUnreadable
        );
    }

    #[test]
    fn a_failed_merge_is_its_own_failure() {
        assert_eq!(
            replay_failure_kind(false, Some(&merge(true, false))),
            ReplayFailure::MergeFailed
        );
    }

    #[test]
    fn a_replay_that_killed_every_branch_is_not_a_transport_failure() {
        // The red team replied perfectly well and rejected everything.
        // That is an outcome of the run, not a broken pipe, and it must
        // not be reported as one.
        assert_eq!(
            replay_failure_kind(false, Some(&merge(true, true))),
            ReplayFailure::NothingSurvived
        );
        assert_eq!(
            replay_failure_kind(false, Some(&merge(false, true))),
            ReplayFailure::NothingSurvived
        );
    }
}
