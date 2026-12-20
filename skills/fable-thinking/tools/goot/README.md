# `goot` — Graph-of-Operations Tool

A standalone binary that runs the mechanical part of the fable-thinking
protocol: **fan out into branches, judge them adversarially, kill the weak
ones, merge the survivors, and check the request's leftovers.**

The point of running it as a binary rather than as prose in the agent's head:

- the branch bodies never enter the caller's transcript — only the merged
  answer, the score table and a trace come back;
- the judging is adversarial by construction (each branch is scored in
  isolation by a rubric, then a red team attacks the shortlist);
- near-duplicate branches are detected mechanically and regenerated, so the
  fan-out cannot silently collapse into one idea wearing five hats.

## Usage

```
goot solve --goal "<end-state>" [--ask "<the request>"] [--branches 5] [--keep 2]
goot score --candidate answer1.md --candidate answer2.md --goal "<end-state>"
goot merge --candidate answer1.md --candidate answer2.md --goal "<end-state>"
goot rank  --scores scores.json [--keep 2] [--killed b3,b4]   # no model call
goot floor --ask "<the request>" --answer answer.md [--strict]
goot rubric          # the scoring rubric + branch personas, as JSON
goot selftest        # verifies the install without touching the network
```

Run `goot --help` for the full option list.

## Exit codes

| Code | Meaning |
|---|---|
| `0` | success |
| `1` | runtime failure |
| `2` | usage error |
| `3` | degraded — finished, but no judge was consulted (or the judge output was unusable), so the scores are not judgements |

`--allow-degraded` turns `3` back into `0` when you accept the weaker result
on purpose.

## Model configuration

The API key, the base URL and the model live in **one file, next to the
binary**:

```
<directory of goot>/goot-config.json
```

The first run creates it:

```json
{
  "api_key": "",
  "base_url": "https://api.minimax.io/v1",
  "model": "MiniMax-M3.1-Flash"
}
```

Set `api_key` and the model-backed commands work. There are **no key flags
and no environment variables** — `--api-key`, `--api-key-file`,
`--api-key-env`, `--base-url` and `--model` were removed and now point you at
this file.

The file lives next to the executable rather than in the working directory, so
it follows the binary wherever it is installed (repo, skill bundle, `PATH`).
`base_url` and `model` already carry defaults; change them only to use another
OpenAI-compatible endpoint.

The binary talks to any **OpenAI-compatible** chat-completions endpoint.

`curl` must be on `PATH` — the binary shells out to it for the HTTPS call, so
the crate itself needs no TLS stack and no third-party crates.

The key is never written to a log line or an error message, and never appears
in the command line of `curl`: it goes into a private (0600) config file that
the tool deletes again after the request.

## Offline mode

The model-backed commands (`solve`, `score`, `merge`) read the config file
next to the binary. If `api_key` is empty — or if a model call fails — the
tool **falls back to the offline path**: `score` and `merge` use the
deterministic heuristic scorer, `solve` reports that it needs a model.

Scores produced that way are labelled `HEURISTIC`, never `LLM_JUDGE`, and the
run exits `3` (degraded) unless `--allow-degraded` is passed. `--no-llm`
forces the offline path even when a key is configured.

## Judging from outside

`goot score --judge <file>` takes the scores from a file instead of calling a
model — the path for an agent that judges its own branches with its own
model. No key, no model call:

```json
{
  "judge": "external:agent",
  "scores": [
    {"branch_id": "c1",
     "dims": {"goal_fidelity": 4, "mechanism": 3, "evidence": 3,
              "risk": 2, "cost": 4, "novelty": 3},
     "source": "LLM_JUDGE",
     "weakest_link": "no rollback plan"}
  ]
}
```

The tool binds the scores to the candidates (`branch_id`, or position when
the id is missing), does the arithmetic from the rubric weights, and reports
the result in the same table `score` prints. It never invents provenance: a
file without `source` comes back as heuristic and degraded, a missing score is
an error. See `../references/graph-operations.md` for the full contract.

`goot rank` never calls a model at all: it reads a scores file, normalizes it
against the rubric, drops the branches the red team killed, prunes to the top
K, and reports every drop with its reason. That is the path for a harness
whose judge lives outside this binary — score the branches with the model you
already have, then let the tool do the selection.

## Rebuilding for another platform

The shipped `bin/goot` is a **static** x86-64 Linux (musl) binary: it runs on
any x86-64 Linux regardless of the glibc version.

```bash
cd tools/goot
./build.sh                 # static musl when available, glibc otherwise
MODE=gnu ./build.sh        # glibc
```

For macOS or another architecture, build from source with cargo
(`cargo build --release`) and drop the result in `bin/`. The crate has zero
dependencies, so this needs no network access.

## Source layout

| File | Role |
|---|---|
| `src/json.rs` | minimal JSON parser/serializer (no dependencies) |
| `src/llm.rs` | LLM transport (`curl` + OpenAI-compatible request/response) |
| `src/prompts.rs` | branch / judge / red-team / merge prompts |
| `src/rubric.rs` | scoring dimensions, weights, branch personas, heuristic scorer |
| `src/engine.rs` | the GoO pipeline: generate → score → attack → prune → merge |
| `src/config.rs` | the config file next to the binary: api key, base URL, model |
| `src/judge.rs` | judge files: scores produced outside this binary |
| `src/rank.rs` | offline ranking: parse a scores file, normalize, prune to top-K |
| `src/floor.rs` | deterministic leftovers check (the Floor's third check) |
| `src/cli.rs` | command-line surface |

## Tests

```bash
cargo test        # 71 tests: parser, rubric, prompts, engine, rank, judge, config, CLI
cargo run -- selftest   # end-to-end run against a built-in fake model
```
