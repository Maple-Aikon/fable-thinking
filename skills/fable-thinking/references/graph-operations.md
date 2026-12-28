# Graph of Operations — mechanical fan-out, adversarial judging, disciplined merge

Answering once is cheap but biased: the first plausible line of attack is the
one your priors produced, and the longer it is the more convincing it feels.
The Graph-of-Operations idea (Besta et al., *Graph of Thoughts*, 2023) is to
model reasoning as a **graph of operations executed by a model** — generate,
score, prune, merge — instead of one long chain of thought. The insight that
matters: the *operations* carry the quality. A model asked for "three options"
returns three options; a model asked to *score* options against a rubric and
*kill* the weak ones behaves differently.

This reference is the protocol's version of that: when to fan out, what each
operation must do, and how to read the result honestly. The skill ships the
source of a standalone binary (`bin/goot`, built with `tools/goot/build.sh`)
that performs the mechanical part — it keeps the branch bodies out of your
transcript, judges them adversarially, and refuses to merge anything that did
not survive.

## When to load this reference

Load BEFORE committing to an answer on anything open-ended, contested, or
expensive to get wrong: architecture and design choices, root-cause diagnosis
where several mechanisms fit, strategy, "what is the state of X" research, and
any question where the first answer that arrives is suspiciously fluent.

Load it when you can afford one of these:

- you can generate genuinely different approaches (a generic request usually
  produces variations of one approach);
- a cheap observation could kill most of the options;
- the decision is hard to reverse, so the cost of being wrong is high;
- work is already split across parallel workers, and their outputs need
  judging rather than concatenation.

Skip it for: lookups with a known answer, mechanical edits, anything the
Proportionality Gate classifies as Direct, and questions where one cheap
tool call settles the matter — a fan-out cannot beat a two-second grep, and
running one anyway is a calibration failure, not diligence.

**Two shapes, one decision.** This reference describes the mechanical graph the
`goot` binary runs. The protocol also has a lighter shape — a beam of candidate
solutions pruned by score — and a rule for choosing between them. Which one the
request wants: `references/routing.md`. The beam, the nine operations, the three
task types and the deterministic scorer: `references/tree-of-thoughts.md`,
`references/got-primitives.md`, `references/task-code-gen.md`,
`references/task-research.md`, `references/task-debug.md`.

## Know Your Own Defaults (fan-out failure modes)

- **Convergent fan-out** — every branch arrives at the same answer wearing
  different hats. Five branches that agree are one branch with a trust problem.
- **Strawman symmetry** — branches written so the favorite wins; the diversity
  is decorative.
- **Fluent-branch bias** — the longest, most confident, most quotable branch
  wins the ranking, which is a bias toward verbosity, not toward correctness.
- **Scoring without killing** — branches are rated, nothing is eliminated, and
  the merge is a vote between equals. If nothing dies, the fan-out did no work.
- **Answer laundering** — merging strips caveats, hedges and weak links,
  producing a cleaner-sounding claim that no branch actually supports.
- **Fan-out as procrastination** — twelve branches, no decision, no deadline.
- **Context pollution** — all branch bodies pasted into the transcript; the
  reader (and the next turn) drowns in the draft and lose the conclusion.
- **Judge collusion** — the same model that wrote a branch grades it, and
  models prefer their own style. Score branches in isolation, against a rubric,
  not against each other's vibes.
- **Unverified merge** — the merged answer asserts more than any branch did.
  A merge may select and connect; it may not invent.

### Which command, and what happens without a key

Twelve commands. The question you actually face is rarely "what does this
command do" — it is "**which one do I run, and what do I do when there is no
model**". This table answers both. The exit codes and messages below were
measured on the shipped binary, not inferred from the source.

**Without `api_key` in `goot-config.json`:**

| Command | Needs a model | Without a key | Exit | What to do instead |
|---|---|---|---|---|
| `solve` | yes — every branch is written by the model | refuses: "needs a model"; with `--no-llm`, "there is nothing to fan out" | 2 | write the branches yourself, then `goot score --candidate a.md --candidate b.md` — the scores are **heuristic**, and the tool says so |
| `graph` | yes — every node is written *and* judged by the model | refuses: "needs a model … there is no offline version of this search" | 2 | nothing offline exists; `references/routing.md` has the by-hand topology |
| `score` | yes, unless `--judge` | scores heuristically, `degraded: true`, "no usable judge was consulted" | 3 | `goot score --judge <file>` — an outside judge's scores need no key, and the run is **not** degraded |
| `merge` | yes — the synthesis is written by the model | returns the **highest-scoring candidate, unmerged**, `degraded: true` | 3 | same as `score`: `--judge <file>` for the scores. The merge itself still needs a model |
| `replay` | yes — the red team *is* the model | refuses: "a replay runs the red team only, but the red team is the model" | 2 | `goot rank --scores … --killed …` replays the pruning half offline |
| `rank` | no | works | 0 | — |
| `floor` | no | works | 0 | — |
| `rubric` | no | works | 0 | — |
| `selftest` | no | works | 0 | — |
| `score-thoughts` | no | works (stdin batch) | 0 | — |
| `validate` | no | works | 0 pass / 1 fail / 2 unusable spec | — |
| `shape` | no | works on a run artifact | 0 (2 on a file that carries no shape) | — |

**The rules that fall out of it.**

1. **Offline is not the same as judged.** `rank`, `floor`, `rubric`,
   `score-thoughts`, `validate`, `shape` and `selftest` are deterministic and
   need no key — they never claim a judgement. `score` and `merge` without a
   key fall back to the **heuristic scorer**, and the tool marks the run
   `degraded: true` and exits 3 so a script cannot mistake it for a real
   verdict. Never present a heuristic row as a judgement; the table labels
   every row `HEURISTIC` or `LLM_JUDGE` for exactly this reason.
2. **`--allow-degraded` turns exit 3 into exit 0** and nothing else. The run
   is still `degraded: true` in the JSON. It is a way to accept the result in
   a pipeline, not a way to make the result better.
3. **`--judge` is a score, not a merge.** `goot score --judge <file>` and
   `goot merge --judge <file>` both take the scores from the file — no key
   needed, and the rows are labelled `LLM_JUDGE`. But `merge` still needs a
   model to *write* the merged answer. With a judge file and no model, it
   says so: "the judge file supplied the scores; it cannot supply the
   merge", and it returns the best candidate **unmerged** (exit 3). A merge
   that never merged is not a merge; the tool will not pretend otherwise.
4. **`--judge` on a command that does not score is an error, not a no-op.**
   `goot rank --judge x.json` exits 2 with "—judge is not available for
   'rank'". A flag that changes nothing must say so, or it reads as "the
   judge was used".
5. **A judge file must score every branch.** A missing score, a score for an
   unknown branch, a missing dimension or an unknown dimension is an error
   (exit 2) — never a silent zero and never a silent drop. The file may name
   branches (`branch_id`) or not; without a name the scores bind **by
   position**, in the order the candidates were given.
6. **`solve --no-llm` is not "solve offline".** It exits 2 and points at
   `--candidate`. There is no offline fan-out: without a model there are no
   branches to fan out to.

**Exit codes, in one place.**

| Code | Meaning |
|---|---|
| 0 | the run did what it was asked, and its output is what it claims |
| 1 | the command ran and the answer **failed** its check (`validate`: the text breaks the spec; `merge`: nothing survived pruning) |
| 2 | the command could not run: a missing flag, an unreadable file, an unusable spec, a contradictory flag pair, or a missing model |
| 3 | the command ran but **degraded**: a stage fell back to the heuristic, or no model was available. `--allow-degraded` makes it 0 |

## The graph of operations (the pipeline, in order)

Each operation has one job. Skipping one is a decision — name it, do not skip
it silently.

1. **GENERATE (fan-out).** Produce a quota of *materially different* branches
   (three to five; more only when the option space is genuinely wide). Every
   branch states: the move, the mechanism, the evidence and its claim type,
   the cost and risk, and its own weakest link. Branch from **angles**, not from
   phrasings: first principles, mechanism, contrarian, empirical, minimal,
   systemic, red team, operator. Fill the quota before judging any of them —
   judgment during generation is what produces convergence.
2. **SCORE (judge).** Judge each branch **in isolation** against a fixed
   rubric, never against the other branches. Six dimensions, weighted:
   goal fidelity (0.30), mechanism (0.25), evidence (0.20), risk (0.10),
   cost (0.10), novelty (0.05). The rubric is the anti-bias device: it converts
   "which one do I like" into six observable questions. The judge also returns
   the branch's weakest link and the strongest objection against it.
3. **ATTACK (red team).** Take the shortlist and try to kill it. A kill
   requires a concrete, checkable reason: a wrong mechanism, a missing object,
   a violated constraint, a fact that does not hold. Style complaints are not
   kills. If nothing can be killed, that is a finding — say so, do not fake a
   contest.

   **The shortlist is wider than the merge.** `goot` puts `K + 2` branches in
   front of the red team, not the `K` branches the merge will keep. With a
   shortlist of exactly `K`, the red team only sees the branches that were
   going to be merged anyway, so a kill just promotes a branch nobody
   examined. With `K + 2`, every branch that can reach the merge has been
   through the red team, and a kill promotes an examined branch instead of
   an unexamined one.

   **The judge's objection reaches the red team.** The scoring judge already
   writes an objection for each branch. That objection travels into the red
   team's prompt as a **hypothesis, not a verdict** — the red team still has
   to name its own concrete reason before a branch dies. The objection is a
   lead, not a kill trigger: a weaker red team can use it, and a stronger
   one can disagree with it.

   The reason is not decoration; it is the kill. `goot` asks the red team
   for `kills: [{"id": ..., "reason": ...}]` and **a branch named without a
   reason survives** — the tool says so in the trace rather than quietly
   dropping it, so a run cannot look like a red team that failed when what
   happened was a red team that gave nothing behind its verdict. A branch
   killed with a reason keeps that reason in the report (`kills` in the
   JSON), because the rejects are the evidence that the space was searched.
4. **PRUNE.** Keep the top K survivors (K = 2 is the default; 3 when the
   branches disagree on mechanism). Record what was killed and why: the
   rejects are the evidence that the space was searched.

   A kill **promotes** the next surviving branch: the merge keeps its size
   and takes the branch nobody killed. If the red team killed every branch,
   the run produced no answer and says so — a branch killed with a reason
   does not come back because the merge needed something.
5. **MERGE (fan-in).** Synthesize the survivors into one answer: outcome
   first, then the reasoning that survived, then the weakest link and what is
   still open. Resolve conflicts explicitly — say which branch wins and why.
   A merge may connect and select; it may not invent, and it may not delete
   the caveats that made a branch weak. The merge carries two things in: the
   **weakest link of every surviving branch** and the **red team's objection
   and weakest link**. Both must appear in the final answer — addressed, or
   dismissed with a reason. `goot` passes both into the merge prompt, so a
   caveat cannot be laundered away by the synthesis step.
6. **CHECK (the Floor).** The merged answer must still use the request's
   details. Merging is where unused constraints get lost, so run the leftovers
   check on the **final** text, not on the drafts.

## Running the pipeline with goot

`goot` is a dependency-free Rust binary that performs steps 1-6 mechanically.
The zip ships its **source**, not a prebuilt binary — build it once on your
own machine:

```bash
<skill_dir>/tools/goot/build.sh   # installs into <skill_dir>/bin/goot
```

**Locating it.** After building, the binary sits next to this skill:

```
<skill_dir>/bin/goot          # the binary (built by tools/goot/build.sh)
<skill_dir>/tools/goot/       # its source, README and build script
```

Resolve `<skill_dir>` as the directory containing `SKILL.md` (Claude Code
plugin: `$CLAUDE_PLUGIN_ROOT`; zeroclaw:
`~/.zeroclaw/shared/skills/<bundle>/fable-thinking`; anywhere else: the path
the skill was installed to). Build it on your own machine with
`<skill_dir>/tools/goot/build.sh` (needs a Rust toolchain, nothing else) —
the binary matches your platform — or run the protocol by hand below.

**Model access.** The binary talks to any OpenAI-compatible endpoint. The API
key, the base URL and the model live in **one file, next to the binary**:

```
<skill_dir>/bin/goot-config.json
```

The file is created on the first run — mode `0600`, because it holds a key —
and then edited by hand. There are no key flags and no environment variables:
`--api-key`, `--api-key-file`, `--api-key-env`, `--base-url` and `--model`
were removed, and passing one now exits 2 with a pointer to the config file.

| Setting | Where | Default |
|---|---|---|
| API key | `api_key` in `goot-config.json` | — |
| Base URL | `base_url` in `goot-config.json` | `https://api.minimax.io/v1` |
| Model | `model` in `goot-config.json` | `MiniMax-M3.1-Flash` |

Sampling temperature is per stage: `--temperature <f>` for the generation
calls (default `0.85`), `--judge-temperature <f>` for the judge, attack and
merge calls (default `0.2`).

The key never appears in output, logs or error messages. `curl` must be on
`PATH` — it does the HTTPS call, which is why the binary needs no TLS stack
and no third-party crates. `goot score --judge <file>` takes the scores from
an outside judge and needs no key at all.

**The commands.**

```bash
# Full pipeline: generate → score → attack → prune → merge → check
goot solve --goal "<the end-state you want>" --ask "<the request as asked>" \
           --branches 5 --keep 2 --out /tmp/goot-run

# Judge and rank candidates you (or your sub-agents) already produced
goot score --candidate a.md --candidate b.md --goal "<the end-state>"
goot merge --candidate a.md --candidate b.md --goal "<the end-state>" --keep 2

# Prune a scores file with no model call at all
goot rank --scores scores.json --keep 2 [--killed b3,b4]

# The Floor's leftovers check, deterministic, no model needed
goot floor --ask "<the request>" --answer draft.md --strict

# The rubric and the branch personas as JSON (another harness can apply them itself)
goot rubric

# Verify the install without touching the network
goot selftest
```

**What comes back.** `solve` prints the merged answer on stdout and the trace
on stderr; `--json` prints one JSON envelope (answer, branches, scores,
attack report, floor report, trace, token usage); `--out DIR` writes
`answer.md`, `scores.json`, `pipeline.json`, `trace.md` and `branches/bN.md`.

**Reading the result honestly.**

- The score table labels every row `LLM_JUDGE` or `HEURISTIC`. A `HEURISTIC`
  row is a structural estimate, not a judgement — never present it as one.
- `degraded: true` means some stage fell back: the judge output was unusable,
  the model call failed, or the tool ran with `--no-llm`. A degraded run is
  weaker evidence, and the delivery should say so.
- The attack report's `killed_ids` is the interesting part — but read it
  together with `kills`. A branch the red team **named without a reason**
  stays alive, so `killed_ids` being empty has two very different causes:
  the red team found nothing to kill (the branches were probably variations
  of one idea), or it named branches and gave no reason (the attack was
  not reasoned through — say that, do not report it as agreement).
  `kills` lists every branch it named, with the reason it gave or an empty
  one.
- The red team sees `K + 2` branches, not `K`. That is deliberate: it is
  what makes a kill change the answer. A run whose red team saw exactly the
  `K` merged branches could kill one and merge an unexamined one instead.
- The floor report's `missing` list names request details the final answer
  ignored. Each one is either a trap or a constraint you dropped.

## Re-running the red team on a frozen run (`goot replay`)

A second `solve` regenerates the branches **and** the scores, so two runs of
it differ in more than the thing you were comparing: the branches are new,
the scores are new, the judge's objection is new. When the question is
"does this configuration of the red team kill more, or kill better", that
noise is most of the signal. `goot replay` removes it: it reads a frozen run
and runs **only the red team** on it.

```bash
# the red team only, on a frozen run
goot replay --fixture run.json --shortlist 2

# the red team plus the merge of whatever survives
goot replay --fixture run.json --shortlist 4 --merge

# the same red team without the judge's objection in its prompt
goot replay --fixture run.json --shortlist 4 --no-objection
```

**What it reads.** The fixture (or a `pipeline.json`) carries the branches,
their scores, the judge's objection and the weakest link. `replay` reads all
of it and regenerates none of it. What it makes is the attack: which branches
the red team kills, **with the reason it gave**, what survives, and the
objection it raises.

**What it makes that `solve` does not.** `--merge` also merges the surviving
branches, exactly as the pipeline merges them, and reports the merged answer
plus the Floor leftovers of that merged text. A replay therefore measures the
whole tail of the pipeline — attack, prune, merge, check — against one frozen
head.

**The three dials are the pipeline's own.** `--shortlist` is how many
branches the red team sees, `--keep` is how many survive pruning,
`--no-objection` drops the judge's objection from the prompt. A replay
compares *configurations of the red team*, not new runs.

**A narrow shortlist changes the material, not the outcome.** Because
`prune()` walks the whole score list, a shortlist narrower than `keep + 2`
cannot end the replay without an answer; it changes which branch fills the
gap. At a shortlist of exactly `keep`, the red team sees only the branches
that were going to be merged anyway, so a kill promotes a branch nobody
examined — the reason the pipeline keeps `keep + 2` in front of the red team
is to make a kill promote an examined branch instead. Measured on a
four-branch run with `keep 2`: at width 2, 80 of 160 merged branches (57.5%
of runs) had never been through the red team; at width 4, none had. So a
narrower shortlist trades protection for material nobody checked, and the
two are not the same kind of thing.

**Exit `3` names which of three things happened** — the message on stderr is
the whole diagnosis:

| message | what it is |
|---|---|
| *the red team's reply could not be read* | a transport failure: the run is broken |
| *the merge could not be read* | a transport failure, later in the run |
| *the red team killed every branch, so there was nothing to merge* | **the red team's verdict**: it replied, and rejected everything |

The third is not an error and not a degraded result — it is the attack
working, and it belongs in the report as a finding ("this conclusion did not
survive"), not in a failure count. `--allow-degraded` turns any of the three
into exit `0`; the honest use of it is the third.

**A replay never re-scores.** The scores it reads are the original run's. If
you want the merged answer judged, judge it yourself and hand the judgement
over as a judge file — `goot merge --judge <file>` scores what it merges with
**your** judge, rather than with the judge it always used, which would give
the merged answer a fresh score from a judge that has already seen the
branches it is judging.

**Reading a replay against another replay.** Compare the *kills* first, then
the *survivors*: a red team that kills more is not automatically better if it
also leaves nothing to merge. The two move together, and a run that kills
every branch has produced a verdict, not a better answer.

**Cost.** `solve` with 5 branches and 2 kept makes about 12 model calls
(5 generate, 5 judge — run in parallel —, 1 attack, 1 merge). The branch
bodies stay inside the binary, so only the answer, the table and the trace
cost your context.

## The Graph-of-Thought search (`goot graph`)

`solve` is a **star**: N independent branches, no edges between them, one
level, one merge at the end. That is the right shape for most work and the
wrong shape when the answer needs several *steps* of search — when the first
route is wrong, when two routes have to be reconciled, or when a branch only
becomes good after its weakest link is repaired.

`goot graph` searches a **DAG** instead:

- every **node** is a partial solution with a value (the rubric score),
- every **edge** is an operation: `GENERATE` (a materially different route),
  `ENHANCE` (the same route with its known weakness repaired) or `AGGREGATE`
  (two routes merged into one node),
- a node may have **more than one parent**. That is what a tree cannot do,
  and it is where the interesting candidates come from: two routes that meet
  and must be reconciled rather than averaged.

The traversal is **breadth-first with a beam**. Each level is scored by the
judge, the red team kills what it can, the survivors become the frontier, and
the frontier is expanded. The search stops at the depth limit or when the
call budget runs out — never later, and never silently.

```bash
# Two levels, four roots, a beam of two, two children each
goot graph --goal "<the end-state>" --ask "<the request as asked>" \
           --depth 2 --roots 4 --beam 2 --expand 2 --keep 2 \
           --out /tmp/goot-graph

# The same search through the solve entry point
goot solve --strategy graph --goal "<the end-state>"
```

| Flag | Default | What it does |
|---|---|---|
| `--depth <n>` | 2 | Levels to search. `--depth 1` is the plain fan-out. |
| `--roots <n>` | 4 | Root nodes generated at level 0. |
| `--beam <n>` | 2 | Nodes that survive per level and get expanded. |
| `--expand <n>` | 2 | Children per surviving node (one `GENERATE`, one `ENHANCE`). |
| `--aggregate` | on | Create `AGGREGATE` nodes — a node with two parents. |
| `--no-aggregate` | — | Never merge two parents into one node. |
| `--max-calls <n>` | 32 | Hard cap on model calls. The search stops at the cap and says so. |

**What comes back.** `--out DIR` writes `answer.md`, `graph.json` (nodes,
edges, levels, scores, kills), `graph.dot` (Graphviz source — `dot -Tsvg
graph.dot` draws the search), `graph.md` (a readable outline, level by
level), `run.json` and `trace.md`. `--json` prints the same envelope on
stdout.

**Cost.** A two-level search with the defaults makes roughly 25 model calls:
4 root generations, 4 judgements, 1 attack, 4 children, 1 aggregate, 5
judgements, 1 attack, 1 merge — plus retries when a child lands too close to
a sibling. `--max-calls` is the ceiling, not the expectation. A `depth 3`
search costs roughly twice as much as a `depth 2` one.

**When to use which.** Use `solve` when the branches are *answers* and one of
them is likely right — it is cheaper and easier to read. Use `graph` when the
work has stages, when the first attempt is usually wrong, or when the answer
needs two routes reconciled. Do not use it to look thorough: the artifacts
show the search, and a deeper search of a shallow question is still a shallow
question.

**Reading the shape of a run.** Every `graph` run reports the shape the
search actually took, not the shape it was asked for:

```
topology: DAG · levels: 2 · width: 4 → 5
intent: depth 2 · merge allowed
nodes: 9 (killed 0) · edges: 6 — GENERATE 2 · ENHANCE 2 · AGGREGATE 2
final: n5
verdict: a real DAG — 1 merge node(s) reconciled routes, which a tree cannot do
cost: 22 model calls · 192 prompt + 279 completion = 471 tokens
```

The verdict reads the run against the **intent** — what the run was asked to
do — because a star is not always a failure:

| the run | the verdict | what to do |
|---|---|---|
| `DAG` | *a real DAG — N merge node(s) reconciled routes* | nothing; the search did what it was asked |
| `STAR`, `--depth 1` | *a plain fan-out by request — you asked for depth 1, so a star is what you bought* | nothing; that is the design of `--depth 1` |
| `STAR`, `--no-aggregate` | *a tree, not a DAG — you turned merging off, so no merge edge could appear* | nothing; merging was off on purpose |
| `STAR`, depth ≥ 2 and merging on | *collapsed to a STAR — the merge never fired* | widen `--beam`, add `--roots`, go deeper — or accept that this question only ever needed `solve` |
| `STAR`, intent not recorded | *no merge edge was produced — and this artifact does not record what the run was asked for, so it cannot be called a collapse on its own* | find the run's own report; do not label it a collapse on a guess |

Only the fourth row is a warning: the DAG's price bought a fan-out. With
`--json` the same report arrives as a `shape` object inside the result
document — always, for a `graph` run.

**Asking about a run that already happened.** The shape travels with the
artifacts, so the question can be asked again later:

```bash
goot shape --from out/run.json      # the run's own report, intent included
goot shape --from out/               # the directory's run.json
goot shape --from out/graph.json     # rebuilt from the graph alone
goot shape --from out/shape.json --json
```

An artifact that carries the shape answers with it verbatim: the verdict read
back is the verdict that was made. An artifact that does not carry one is
rebuilt from what it does carry — and because the rebuild has no intent, its
verdict refuses to call the result a collapse. That is the difference between
reading a record and guessing at one.

**Without a model.** A fan-out needs a model to generate the branches. The
scoring and selection half does not: `goot solve --no-llm --candidate a.md
--candidate b.md` scores the branches you already have with the deterministic
heuristic, prunes them to `--keep`, and returns the best survivor unmerged.
The trace says each of those things out loud, the run is `degraded` by
construction (exit `3` unless `--allow-degraded`), and the scores are labelled
`HEURISTIC` — they are structural estimates, not judgements.

**Honest limits.** The red team's kill applies to a node *and everything
below it* — a child of a killed parent inherits the flaw. An `AGGREGATE` node
merges two parents; it does not average two contradictions, and the prompt
tells the model to resolve the disagreement explicitly. A failed model call
anywhere in the search marks the run `degraded` (exit code 3): a graph with a
missing merge edge is weaker evidence than one with it, and the tool says so
instead of shipping it as a clean success.

## Running the pipeline without the binary

The binary is a convenience, not a dependency. In any harness:

1. **Generate.** Spawn N workers, each given a *different* angle from the
   persona list (printed by `goot rubric`) and the same goal and request.
   Tell each worker the shape: move, mechanism, evidence and claim type, cost
   and risk, weakest link. Keep the branches in their own files, not in your
   context — a fan-out that floods the transcript is a worse fan-out.
2. **Score.** Apply the rubric dimension by dimension, per branch, in
   isolation. If you have the binary, `goot score --candidate ...` does it.
3. **Attack.** Take the shortlist and write the strongest objection to each.
   Kill only on a concrete reason; record the kill.
4. **Prune.** Keep the top K. Note the rejects and their causes.
5. **Merge.** Synthesize; resolve conflicts explicitly; keep the caveats.
6. **Check.** Run the leftovers check on the final text.

If no model key is available anywhere, the minimum bar survives: `goot floor`
is fully deterministic, and the rubric in `references/graph-operations.md`
plus `references/thinking-modes.md` still apply to a fan-out you run with the
model you already have.

## Running the graph without an API key

`goot` reads its model settings from one file next to the binary —
`goot-config.json` — which the first run creates. Fill in `api_key` (and
change `base_url` / `model` if you need another endpoint) and the
model-backed commands work. Leave the key empty — or let a model call fail —
and those commands **fall back to the offline path on their own**: heuristic
scores, exit code 3, never a silent success. There are no key flags and no
environment variables; the file is the only place the settings come from.
The offline commands (`floor`, `rank`, `rubric`, `selftest`, `shape`) need no
key and never wait for one: on a fresh machine they create the file and run
in the same breath, because a leftovers check that exits 0 without checking
anything looks exactly like a pass.

`goot rank` is the mechanical half with **no model call at all**. When the
judge lives outside the binary — in your own harness, scoring branches with
the model you already have — the *selection* still has to be mechanical, or
it quietly becomes a matter of taste. `rank` reads a scores file, normalizes
it against the rubric, drops the branches the red team killed, prunes to the
top K, and reports every drop with its reason.

### Judging from outside the tool

The tool needs a model of its own for `solve` (it writes the branches) and for
`score` (it calls the judge). When it has none, the judging can still happen —
outside it. You, the agent, can call a model: as a sub-agent, as a child
task, as a plain model call. Which mechanism you have is your business; the
tool only needs the *result*. What it asks for is a contract, not a
particular tool:

| | |
|---|---|
| **in** | the goal, the request as asked, one branch, the rubric — six questions with their weights (`goot rubric`) |
| **out** | JSON: `{"dims": {"goal_fidelity": 0-5, "mechanism": 0-5, "evidence": 0-5, "risk": 0-5, "cost": 0-5, "novelty": 0-5}, "weakest_link": "…", "killer": "…"}` |
| **shape** | one call per branch; fan out in parallel when your system allows it |

`weakest_link` names the single weakest dimension of that branch and why.
`killer` is empty unless the branch must be killed outright.

Then hand the result over:

```bash
goot score --candidate a.md --candidate b.md --judge judges.json   # score, no model
goot rank  --scores scores.json --keep 2 --recompute              # prune, no model
goot floor --ask "<the request>" --answer draft.md --strict       # leftovers, no model
```

`--judge` reads a file in the shape `goot score --json` emits:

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

`branch_id` is optional: with it, scores are bound by id (`c1`, `c2`, … in the
order the candidates were given); without it, by position. Four rules, and
the tool holds you to all four:

- **Report the dimensions, not the total.** The tool does the arithmetic —
  rubric weights, then the 0-100 scale. A `total` in the file is ignored.
- **Never claim a judgement you do not have.** `source: "LLM_JUDGE"` is a
  claim the tool records but cannot verify, and it never invents one: a file
  without `source` comes back as heuristic rows and a degraded run (exit 3).
- **Every branch must be scored.** A missing score, or a score for an unknown
  branch, is an error (exit 2) — never a silent drop.
- **Spell the six dimensions exactly** — `goal_fidelity`, `mechanism`,
  `evidence`, `risk`, `cost`, `novelty`. An unknown key (`goal` instead of
  `goal_fidelity`) or a missing dimension is an error (exit 2), not a silent
  zero on the heaviest dimension; and a file that mixes the 0-5 and the 0-100
  scale is an error too, because rescaling it would destroy the 0-5 values.

One more trap the tool cannot solve for you: when the outside judge ties two
branches, the order in the file decides who survives. Break the tie on
purpose — a killed branch (`--killed`), or a dimension the judge cared about
— not by accident.

The scores file is JSON. Either shape works — an object with a `scores`
array, or a bare array:

```json
{"scores": [
  {"branch_id": "b1", "total": 88, "source": "LLM_JUDGE",
   "dims": {"goal_fidelity": 4, "mechanism": 4, "evidence": 4, "risk": 3, "cost": 4, "novelty": 3},
   "weakest_link": "no rollback plan", "killer": ""}
]}
```

- `branch_id` (or `id`) is required. `total` is optional — it is derived
  from the dimensions when missing, and `--recompute` forces the derivation.
- `dims` may be nested or sit flat at the top level; both are read. All six
  dimensions must be there, and no others.
- `source` is optional. **A score with no `source` is never presented as a
  judgement** — it is treated as heuristic and the tool says so.
- A dimension above 5 means the file used a 0..100 scale; the values are
  rescaled to 0..5, and the tool says so. Mixing the two scales in one file
  is an error, not a rescale.

**The full no-key workflow.**

1. **Fan out.** Spawn one worker per persona (`goot rubric` prints the list),
   each writing its branch to its own file.
2. **Score.** Judge each branch in isolation with your own model and write
   the result to `scores.json` in the shape above.
3. **Kill.** Record the branches a red team could not defend:
   `goot rank --scores scores.json --killed b3,b4`.
4. **Prune.** `goot rank --scores scores.json --keep 2` → the kept set, plus
   the reason every other branch died.
5. **Merge.** Synthesize the kept branches yourself, keeping their caveats.
6. **Check.** `goot floor --ask "<the request>" --answer answer.md --strict`.

**Exit codes.** `0` success · `1` runtime failure · `2` usage error ·
`3` degraded — the run finished, but no judge was consulted (or the judge
output was unusable), so those scores are not judgements. `--allow-degraded`
turns `3` back into `0` when you accept the weaker result on purpose.

## Choosing N and K

| Situation | Branches | Keep | Why |
|---|---|---|---|
| One mechanism fits, one cheap check would settle it | 2-3 | 1 | A fan-out cannot beat a two-second probe |
| Diagnosis with several plausible mechanisms | 4-5 | 2 | Distinct mechanisms are the point |
| Architecture / strategy, hard to reverse | 5 | 2-3 | Buy diversity, pay for the merge |
| Review or audit of an existing artifact | 3 (critic, tester, operator) | 1-2 | Roles beat angles here |
| Creative / constrained writing | 5 | 2 | `references/thinking-modes.md` generators |

Cost rule: branches ≈ 5, keep ≈ 2. If you cannot name what a sixth branch
would do differently, stop at five.

## What good graph-of-operations output looks like (evaluable)

- **Real diversity** — at least three branches with *different mechanisms*,
  verifiable by reading them side by side.
- **A kill that happened** — at least one branch died to a stated reason, or
  an explicit statement that none could be killed.
- **Rubric-typed scores** — every score dimension observed, not vibes.
- **A merge that resolves conflicts** — disagreements named, winner named,
  reason given.
- **Carried caveats** — the weakest link of the shortlist survives into the
  final answer, and the red team's objection is answered or explicitly
  dismissed.
- **Leftovers closed** — every request detail either used or explicitly
  dismissed.
- **A trace** — what was generated, scored, killed, kept, merged, and what it
  cost.

## Slop catalog (matches are failed gates)

- "I considered several approaches" — none named, none killed.
- Three branches that differ only in wording.
- A scoring table with no weakest link anywhere.
- A merge that is more confident than any branch that fed it.
- The final answer with every caveat removed because the branches disagreed.
- Twelve branches, no decision, no deadline.
- A fan-out that produced no observation the original single answer would not
  have produced.

## Details models habitually miss

- The branch that reaches the goal end-state versus the one that stops at a
  milestone — the rubric's heaviest dimension exists for exactly this.
- The branch that is right for the wrong reason (mechanism missing, verdict
  correct) — a merge that drops it loses the truth for the wrong reason.
- Reversibility: among equally good branches, the reversible one wins.
- What the fan-out *cannot* see: the option nobody generates because it is
  embarrassing, unorthodox, or "not how we do things". Counter it by giving one
  branch the contrarian or the removal persona explicitly.
- Cost asymmetry: one branch may be right and unaffordable.
- Whether the request's details survived the merge — merge is where unused
  constraints disappear.

## Verify (the loop)

1. Every branch names a distinct mechanism, not a distinct phrasing.
2. Every branch carries a weakest link.
3. Every score row says where its number came from (`LLM_JUDGE` /
   `HEURISTIC`).
4. At least one branch was killed, or the report says none could be.
5. The kept set is the score ranking minus the kills — no hand-picking.
6. The merged answer names any conflict it resolved.
7. The final text passed the leftovers check.
8. The delivery states the weakest link of the merge, and any degradation.

## Evaluate before delivering (act-backed, per the Self-Review Gate)

| Dimension | Passes when | Proven by |
|-----------|-------------|-----------|
| Diversity | three or more branches with different mechanisms | branch files side by side |
| Quota | generation finished before any judgment | the branch sheet order |
| Judging | scores from the rubric, per branch, in isolation | score table with source labels |
| Killing | a stated kill, or an explicit "none could be killed" | attack report |
| Merge | conflicts resolved explicitly, caveats retained | merged text |
| Floor | request details used or dismissed | floor report |
| Calibration | weakest link and any degradation stated in the delivery | the delivery itself |

## Branch sheet template

```text
Goal (end-state, option-free): ...
Request (as asked): ...

Branch b1 — <angle>: move | mechanism | evidence (OBSERVED/DERIVED/PRIOR/ASSUMED) | cost & risk | weakest link
Branch b2 — <angle>: ...
Branch b3 — <angle>: ...
Branch b4 — <angle>: ...
Branch b5 — <angle>: ...

Scores (rubric, isolated):
  b1 goal 4 mech 3 evid 2 risk 2 cost 4 nov 5 = 68  weakest: ...
  b2 ...
Attack: killed b3 — <concrete reason>
Kept: b1, b5
Merge conflicts: b1 and b5 disagree on X — b5 wins because ...
Final weakest link: ...
Floor: 4/5 request details used; unused: "5 minutes" — used in step 3
```

## Do / Don't

| Don't | Instead |
|-------|---------|
| Generate one branch and call it a comparison | Fill the angle quota before judging |
| Judge branches against each other | Judge each against the rubric, in isolation |
| Let nothing die | Require a stated kill, or state that none was possible |
| Paste every branch into the transcript | Keep branches in files; return the answer, table, trace |
| Merge into something more confident than its parts | Merge selects and connects; it never invents |
| Drop caveats during the merge | Carry the weakest link into the final answer |
| Report a HEURISTIC score as a judgement | Label it, or do not report it |
| Fan out on a question one grep settles | Probe first; the cheapest kill wins |
| Re-run the fan-out because the first one felt thin | Fix the angle set or the rubric, not the sample size |
