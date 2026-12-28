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
goot graph --goal "<end-state>" [--ask "<the request>"] [--depth 2] [--beam 2]
goot score --candidate answer1.md --candidate answer2.md --goal "<end-state>"
goot merge --candidate answer1.md --candidate answer2.md --goal "<end-state>"
goot rank  --scores scores.json [--keep 2] [--killed b3,b4]   # no model call
goot floor --ask "<the request>" --answer answer.md [--strict]
goot rubric          # the scoring rubric + branch personas, as JSON
goot selftest        # verifies the install without touching the network
```

`goot score --judge <file>` and `goot merge --judge <file>` take the scores
from an outside judge and need no model for the scoring stage. `merge` still
needs a model to write the merged answer; without one it returns the best
candidate unmerged and exits 3.

### Exit codes

| Code | Meaning |
|---|---|
| 0 | the run did what it was asked, and the output is what it claims |
| 1 | it ran, and the answer failed its check |
| 2 | it could not run: a missing flag, an unreadable file, a contradictory flag pair, or a missing model |
| 3 | it ran but degraded: a stage fell back to the heuristic, or no model was available (`--allow-degraded` makes it 0) |

Which of the twelve commands needs a model, and what each one does without
`api_key`: `../../references/graph-operations.md`, under "Which command, and
what happens without a key".

Run `goot --help` for the full option list.

## Two shapes of search

| | `goot solve` | `goot graph` |
|---|---|---|
| Shape | a star: N independent branches | a DAG: nodes, edges, levels |
| Edges | none | `GENERATE`, `ENHANCE`, `AGGREGATE` |
| A node with two parents | impossible | the `AGGREGATE` edge |
| Depth | 1 | `--depth` (default 2) |
| Cost | ~12 model calls | ~25 model calls at depth 2 |
| Artifacts | `answer.md`, `scores.json`, `pipeline.json`, `trace.md` | the same plus `graph.json`, `graph.dot`, `graph.md` |

`graph` is the search you want when the work has stages, when the first route
is usually wrong, or when two routes have to be reconciled. Its nodes are
partial solutions; the red team's kill applies to a node *and everything
below it*, because a child of a killed parent inherits the flaw.

A kill needs a reason. The red team is asked for `kills: [{"id": ...,
"reason": ...}]`, and a branch it names **without** a reason survives: the
tool reports it in the trace as named-but-unreasoned rather than dropping it
quietly, so a run cannot look like a red team that failed to kill when what
happened was a red team that gave nothing behind its verdict. The reason
travels with the kill in the report (`kills` in the JSON).

Every `graph` run reports the shape the run actually took: the topology
(`STAR` or `DAG`), the levels and their widths, the edge mix, what was
killed, what it cost. There is no flag — the report is part of the run. The
verdict reads the shape against the **intent**: a star you asked for
(`--depth 1`, `--no-aggregate`) is named as such, and only a merge that
silently never fired is reported as a collapse.

```bash
goot graph --goal "<the end-state>" --ask "<the request>" \
           --depth 2 --roots 4 --beam 2 --expand 2 --keep 2 --out /tmp/graph
```

`--out DIR` writes `graph.json` (nodes, edges, levels, scores, kills),
`graph.dot` (Graphviz source), `graph.md` (a readable outline) and
`run.json`. `--max-calls` caps the model calls; the search stops at the cap
and reports it. A failed model call anywhere marks the run degraded
(exit 3) — a graph with a missing merge edge is weaker evidence than one
with it.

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
deterministic heuristic scorer.

This holds on the very first run too, when there is no config file yet and
one is created with an empty `api_key`: `score` and `merge` still run, and
say on stderr that they are scoring offline. Only `solve` (a fan-out
writes the branches) and `graph` (every node is written by the model) stop
after that first run, because there is nothing for them to do offline.
`solve --no-llm` keeps its offline path: with `--candidate` branches it
scores them and returns the best one, and without any it explains both
ways out. That path is the fan-out only — `solve --strategy graph` has no
offline version, so `--no-llm` there says so instead of pretending.

The first-run notice goes to **stderr**, always. `stdout` carries the
command's own output, and a `--json` caller parses it.

`solve` offline scores the branches the caller already has: pass them with
`--candidate` (repeatable) and the tool scores them with the heuristic,
prunes them to `--keep`, and returns the best survivor unmerged. A fan-out
still needs a model — with `--no-llm` and no candidates the command explains
both ways forward instead of inventing a branch. The trace names each step
("no fan-out: there is no model", "no judge was consulted", "the red team
needs a model").

Scores produced that way are labelled `HEURISTIC`, never `LLM_JUDGE`, and the
run exits `3` (degraded) unless `--allow-degraded` is passed. `--no-llm`
forces the offline path even when a key is configured.

### What a heuristic number means

The heuristic scores a branch by counting markers and measuring length. It
does not read the reasoning, so the number it produces is a **formal signal**
— a shape the text has — and not a verdict on whether the reasoning is sound.
The distinction is easy to lose, because the number looks like a score and
can be earned: a paragraph of the right words around no argument at all
scores higher than a careful short answer that does not use the vocabulary.

Every score therefore carries what its number means, in the JSON (`meaning`)
and in the table:

| source | `meaning` | what it is |
|---|---|---|
| `HEURISTIC` | `formal_signal_not_a_verdict` | markers counted, length measured — a shape, not a judgement |
| `LLM_JUDGE` | `judge_assessment` | a judge read the branch and scored it |

Use a heuristic score to **rank** branches against each other in one run, and
to notice that a branch is missing a dimension. Never quote it as a measure
of how good an answer is.

## The shape of a run, read back

Every `graph` run reports the shape of the search it took, and that report
travels with the artifacts: `run.json` carries it as a `shape` object, and
`shape.json` holds the same object on its own. Ask about a run that already
happened:

```bash
goot shape --from out/run.json      # the run's own report, intent included
goot shape --from out/               # the directory's run.json
goot shape --from out/graph.json     # rebuilt from the graph alone
goot shape --from out/shape.json --json
```

An artifact that carries the shape answers with it verbatim — the verdict read
back is the verdict that was made. One that does not carry it (an older
`graph.json`, a `pipeline.json` from a fan-out) is rebuilt from what it does
carry, and a rebuild without an intent refuses to call the result a collapse.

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

## Building for your platform

The skill ships **no prebuilt binary** — build `goot` on your own machine so
the artifact matches your platform exactly. One script, a Rust toolchain, no
network access (the crate has zero dependencies):

```bash
./build.sh                 # static musl when available, glibc otherwise
MODE=gnu ./build.sh        # glibc
MODE=static ./build.sh     # static musl
```

The script installs the result into `../bin/goot`, where the skill looks for
it. The musl target follows the host, so an x86-64 box builds x86-64 and an
aarch64 box builds aarch64.

## Source layout

| File | Role |
|---|---|
| `src/json.rs` | minimal JSON parser/serializer (no dependencies) |
| `src/llm.rs` | LLM transport (`curl` + OpenAI-compatible request/response) |
| `src/prompts.rs` | branch / judge / red-team / merge prompts |
| `src/rubric.rs` | scoring dimensions, weights, branch personas, heuristic scorer |
| `src/engine.rs` | the GoO pipeline: generate → score → attack → prune → merge |
| `src/graph.rs` | the Graph-of-Thought search: nodes, edges, BFS with a beam, aggregates |
| `src/config.rs` | the config file next to the binary: api key, base URL, model |
| `src/judge.rs` | judge files: scores produced outside this binary |
| `src/rank.rs` | offline ranking: parse a scores file, normalize, prune to top-K |
| `src/floor.rs` | deterministic leftovers check (the Floor's third check) |
| `src/shape.rs` | the shape of a search: topology, levels, edge mix, the intent-aware verdict |
| `src/cli.rs` | command-line surface |

## Tests

```bash
cargo test        # 174 tests: parser, rubric, prompts, engine, graph, shape, rank, judge, config, CLI
cargo run -- selftest   # end-to-end run against a built-in fake model
```
