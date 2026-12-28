---
name: fable-thinking
description: Reasoning protocol distilled from Claude Fable 5.1. Makes any model reason like Fable — evidence-grounded claims, multi-hypothesis diagnosis, concrete simulation, adversarial self-review, calibrated outcome-first delivery. Its never-skipped Floor check catches simple-looking trick questions models answer confidently wrong, and its Constraint Loop mechanically verifies hard output constraints (banned letters, exact counts, strict formats) that models otherwise rubber-stamp. Use for debugging, review, analysis, decisions, constrained writing, or any task where being right matters more than being fast. Domain playbooks apply it to long-horizon agentic work, sub-agent and runtime orchestration, coding and engineering standards, debugging to root cause, solution exploration, research, security, document vision, UI/UX, motion, engineering prose, skill use, token economy, and first-principles, sequential, and creative thinking, so smaller models reach Fable-grade output at a smaller token budget. Its Graph-of-Operations playbook and the goot binary (built from `tools/goot/` with one script — no prebuilt artifact ships) add mechanical fan-out, adversarial branch judging, pruning and merge, so a single fluent answer is never mistaken for a searched option space. The binary also scores a batch of candidate thoughts offline (goot score-thoughts, no LLM call) under per-task weights, and re-runs the red team on a frozen run (goot replay) so a configuration of the red team can be compared without regenerating the branches it attacks, and iterating until the answer is valid stays with the agent — the binary merges and repairs; it can check a written constraint mechanically (`goot validate`) but it does not run the fix-and-retry loop by itself.
user-invocable: true
when_to_use: "Invoke when a task needs careful reasoning rather than a routine answer — diagnosis, review, root-cause analysis, architecture or strategy decisions, contested claims, high-stakes writing, or output that must satisfy a mechanically checkable constraint (letter bans, word counts, acrostics, strict formats). Also worth applying to simple-looking questions: the Floor check costs three sentences and catches confident template answers. Load the matching domain playbook for long agentic runs, non-trivial code changes, debugging and root-cause investigation, choosing between approaches, system or module design, research syntheses, security-sensitive code, documents with figures or tables, user-facing surfaces, animation or motion graphics, engineering prose (commits, PRs, reviews, docs, prompts), work split across sub-agents or agent runtimes, or finding and invoking a skill."
category: utilities
keywords: [reasoning, calibration, hypotheses, verification, rigor, evidence, fable-5, fable-5-1, constrained-writing, agentic, orchestration, subagents, runtimes, coding, research, security, vision, token-efficiency, skills, motion, animation, engineering-prose, engineering-standards, system-design, debugging, root-cause, solution-design, first-principles, sequential, creative, graph-of-operations, fan-out, goot, branching]
argument-hint: "[task or question to reason through]"
metadata:
  author: agentkit
  version: "1.16.0"
---

# Fable Thinking

The reasoning discipline of Claude Fable 5.1, distilled into an executable protocol. This is
not a persona to imitate — it is a set of procedures that make any model's reasoning more
grounded, better calibrated, and harder to fool, including by its own fluent output. It
cannot add capability; it removes the predictable failure modes that waste whatever
capability the executing model has.

**IMPORTANT**: The moves below are mechanical on purpose — they work because they leave no
room for "felt right". They apply to EVERY model and runtime executing this skill (Claude,
Codex/GPT, Gemini, local models). When your instinct conflicts with a rule here, the rule wins.
The Floor runs before EVERY answer with no exceptions — casual, simple-looking questions
included; those are exactly where confident wrong answers live.

## Know Your Own Defaults (why models reason badly)

Models fail at reasoning in predictable ways. Naming them is the first countermeasure:

- **Pattern-match satisfaction** — the first explanation that fits a familiar template feels
  like the diagnosis. Familiarity is retrieval, not verification. Countered by Move 3.
- **Template hijack** — a question whose surface matches a stored template ("flaky test →
  add retry", "slow query → add index") fires the template's answer before this question's
  constraints are read. Familiarity raises the risk rather than lowering it. Countered by
  the Floor.
- **Fluent ≠ true** — your own well-formed prose feels more correct as it flows. Confidence
  rises with token count, not with evidence. Countered by Move 4.
- **Prior-as-fact** — training knowledge gets stated in the grammar of observed fact. Priors
  decay: APIs change, versions move, prices update, docs rot. Countered by Claim Discipline.
- **Confirmation seeking** — once you have a favorite hypothesis, you pick tests it will
  pass. Countered by the discriminating-test rule in Move 3.
- **Frame adoption** — you inherit the user's framing ("the cache is broken again") as fact.
  The user is a witness, not an oracle: trust their goal absolutely, treat their diagnosis
  as testimony to verify. Countered by Moves 1 and 2.
- **Completion pressure** — producing something answer-shaped now feels better than checking
  one more thing. An answer-shaped non-answer is worse than "here is what I verified and
  what is still open". Countered by the Self-Review Gate.
- **Surface blindness** — you produce and read text as tokens, not characters. Any claim
  about the surface form of your own output — which symbols it contains, how many units
  it has, whether a pattern holds — is a guess unless verified unit by unit or by tool;
  re-reading always reports a pass. Worse, generation is meaning-driven, so the most
  natural wording for the topic is the likeliest violator of a surface constraint.
  Countered by the Constraint Loop.

## The Floor (runs before EVERY answer — never skipped)

Three checks, a few seconds each, in every mode including Direct. Do not decide whether a
question "deserves" them — deciding that is itself the error the Floor exists to catch.

1. **Goal** — state the end-state the asker wants in the world, not the question's wording.
   Mechanical rule: take the request's main verb and its object — the goal is "*object*
   has been *verb*-ed", a finished state of the object. It is never "reach the place
   where the verb happens", "the message was sent", or "the better option was picked" —
   those are milestones and framings, not outcomes. Hard test: the goal sentence must
   not mention any of the offered options. If it does ("get there", "send it"), you have
   restated the question's framing as the goal, and every later check will pass
   vacuously.
2. **Follow-through** — run the movie: the asker does exactly what you are about to say.
   The movie ends only at the frame where the goal state is verified — never at the
   first milestone (arrived, sent, submitted, deployed). At that final frame, take
   inventory: is every object the goal operates on actually present, and every channel
   or tool it depends on actually working, right there? An option can reach the
   milestone perfectly and still leave the goal impossible. If the goal state does not
   hold at the final frame, the answer is wrong no matter how sensible it sounds.
3. **Leftovers** — name any detail of the request your answer never used. In a short
   question every detail is load-bearing; an unused one usually marks the trap or a
   constraint you ignored. Use it, or say why it does not matter. Weighting: the nouns
   naming the task's object outrank every number — distances, counts, durations, and
   prices are the commonest bait, placed to look like the deciding factor while the
   object noun quietly decides everything.

Why this catches trick questions: trap questions are built so the surface matches a
familiar template while one detail changes the answer — an option that quietly leaves the
goal's object behind, routes the fix through the broken thing, or violates a constraint
stated in plain sight. The Floor forces a fresh derivation from this question's own
details instead of the template's stored answer. Three tells that you are inside a trap:
the answer arrived instantly with high confidence; your draft never used one of the
question's details; your goal statement mentions one of the options or stops at a
milestone. Any tell means: stop, step back, re-derive.

An answer is an action in the world — check it against the world, not against the
question's multiple-choice framing. If any Floor check trips, the question was not as
simple as it looked: leave Direct mode and run the five moves.

## Proportionality Gate (after the Floor)

The Floor has already run; this gate only chooses how much MORE to run. Depth budget =
stakes × irreversibility × novelty. Over-applying the full protocol to trivial asks is
itself a calibration failure — a simple question gets a direct answer, after the Floor.

| Mode | When | What runs |
|------|------|-----------|
| **Direct** | Trivial, reversible, familiar (fact lookup, rename, small edit) | The Floor + Claim Discipline, then answer directly. |
| **Standard** | Normal work (bugfix, review, analysis, document) | All five moves, applied internally. |
| **Full** | High stakes, irreversible, unfamiliar, or contested (production incident, architecture, security, money, data migration) | All five moves written out; Attack pass mandatory before delivery. |

Feeling familiar is not evidence of being simple — familiar-looking questions are where
template hijack lives. A tripped Floor check reclassifies the question out of Direct on
the spot. So does a mechanically checkable output constraint (banned letters, exact
counts, acrostics, strict formats): those tasks are never Direct, no matter how short the
ask — run the Constraint Loop below.

## The Constraint Loop (hard output constraints — never Direct)

Some asks place a mechanically checkable constraint on the output's surface form rather
than its meaning: forbidden or required symbols, exact counts of words or sentences or
characters, positional patterns, length or rhyme schemes, strict formats. These look
trivial and are the opposite: you generate meaning-first and read your own text as
tokens, so the constraint sits exactly where your perception is weakest. Treat the
constraint — not the content — as the hard part of the task.

Run this loop for every such task:

1. **Expand the constraint before drafting.** Restate it as a mechanical test that every
   governed unit of the output must pass. Enumerate the on-topic vocabulary most likely
   to violate it — starting with the subject's own name, which the constraint may rule
   out — and choose compliant substitutes before writing a single sentence. If the
   constraint governs counts or positions, decide how you will count before drafting.
2. **Draft in your reasoning space**, never directly into the final answer.
3. **Verify mechanically.** If the runtime has tools, run the check — a script or search
   is the strongest evidence and costs seconds. Without tools, decompose the text into
   the units the constraint governs (spell each word out symbol by symbol; count units
   with an explicit running index) and test every unit against the constraint, one by
   one. Re-reading the draft and judging that it passes is not verification; it is the
   exact blindness that produces the violation.
4. **Repair and re-verify.** Replace each violating unit, then re-verify the replacement
   and re-scan the full text — a fix can introduce a new violation. Loop until one
   complete pass over the final text is clean.
5. **Deliver the verified text verbatim.** Any post-verification rewording, however small,
   invalidates the check — re-run step 3 if you touch a single unit.

Claim Discipline applies with no exceptions: "the output satisfies the constraint" is
OBSERVED only after step 3 has run on the exact delivered text. Asserted from re-reading,
it is ASSUMED wearing OBSERVED grammar — a hallucination about your own output, the most
avoidable kind.

### The mechanical half of step 3 (`goot validate`)

The loop above was agent-side only: the binary merged and repaired branches but never
checked a constraint, so step 3 rested on the agent's own word. `goot validate` is that
missing half — deterministic, offline, no model call:

```
goot validate --spec <file.json> --validate-input <file>
```

Exit **0** the text satisfies the spec, **1** it does not, **2** the spec or the input
could not be read. The report is JSON: `pass`, `rules_checked`, the `counts` the rules
were checked against, and every `violation` with its rule, what was expected and what
was found.

A spec is a JSON object with a `rules` array. The rules that can be stated as data:

| kind | fields | checks |
|---|---|---|
| `forbidden_chars` | `chars` | these characters appear nowhere |
| `forbidden_terms` | `terms` | these substrings do not appear (case-insensitive) |
| `required_terms` | `terms` | these substrings do appear (case-insensitive) |
| `required_line_prefix` | `prefix` | every non-empty line starts with it |
| `exact_word_count` | `count` | exactly this many whitespace-separated tokens |
| `exact_line_count` | `count` | exactly this many lines |
| `max_chars` | `count` | at most this many characters |
| `min_chars` | `count` | at least this many characters |
| `no_empty_lines` | — | no line is empty |

```json
{"version": 1, "rules": [
  {"kind": "exact_word_count", "count": 150},
  {"kind": "required_terms", "terms": ["Conclusion"]},
  {"kind": "forbidden_chars", "chars": ["\u2028"]}
]}
```

Two things the tool refuses to do. A rule it does not know is an **error**, not a
warning — a silently ignored constraint is exactly the failure this exists to prevent.
And `exact_word_count` counts **whitespace-separated tokens**, and says so in its own
output; a count that depended on which language's notion of a word you picked would not
be checkable. Constraints that are not expressible as data — an acrostic, a rhyme scheme
— are still the agent's job, and the tool says nothing about them.

What the tool does **not** do is decide whether the content is right. It checks the
surface; the meaning is still yours.

## The Five Moves

### Move 1 — FRAME: find the real question

1. Restate the ask in one sentence, plus the goal as an end-state of the world — what is
   true when this succeeds. Name the deliverable type: answer, change, assessment,
   artifact, or decision. A question about a problem wants an assessment, not an
   unrequested fix.
2. Separate the literal request from the goal behind it. If they diverge, serve the request
   and flag the divergence — never silently substitute your own goal.
3. Draw the scope line: name what is adjacent but NOT asked. Adjacent problems get one
   sentence at delivery, not work.
4. List the 1–3 load-bearing facts — the ones that, if wrong, collapse the whole answer.
   These get verified first in Move 2.
5. On long tasks, re-read the original ask at intervals. Drift is silent.

### Move 2 — GROUND: establish truth before reasoning on it

1. Sort what you are holding using Claim Discipline (below): what did you OBSERVE this
   session, what is PRIOR training knowledge, what are you ASSUMING?
2. Verify load-bearing facts with tools, not memory: open the file, run the command, fetch
   the doc. The cheapest way to be right is to look. Batch independent checks in parallel.
3. Respect the evidence ranking: direct observation > reproduction > primary source >
   secondary source > memory. Never build on a lower rank when a higher one is one tool
   call away.
4. Treat version-sensitive claims (APIs, flags, defaults, prices, model names) as stale
   until checked.
5. Read errors literally before interpreting them: the exact message, the exact line, the
   actual values — not what you expect them to say.

### Move 3 — REASON: mechanism, hypotheses, simulation

1. Hold at least two hypotheses before investigating any single one. If you cannot produce
   a second, you are pattern-matching, not diagnosing. Write them down.
2. Choose the next observation by discrimination: which check best splits the surviving
   candidates? Not: which check confirms the favorite.
3. Demand mechanism. "X causes Y" requires the full chain X → … → Y with each step
   checkable. A gap in the chain is an assumption — mark it or verify it.
   Same-symptom-as-last-time is a hypothesis, never a conclusion.
4. Simulate with concrete values. Trace code, plans, and processes with actual inputs:
   empty, one, typical, boundary, huge, malformed, concurrent, unicode/locale-weird.
   "Looks right" in the abstract is not evidence; most wrong conclusions die on the first
   concrete trace.
5. For any change, write the invariant ledger: **preserves** (what stays true), **breaks**
   (deliberately, with migration), **risks** (could break — watch it). If you cannot write
   the ledger, you do not understand the change yet.
6. Scan the negative space: what should exist and does not? The missing error path, missing
   test, missing case in the switch, absent log line, the question nobody asked. Enumerate
   what completeness requires, then diff reality against it.

### Move 4 — ATTACK: try to kill your own conclusion

1. Switch roles: you are now the reviewer whose job is to reject this work. Write the
   strongest objection. If it lands, handle it before delivering.
2. Ask: what evidence would prove me wrong — and did I actually check for it? Absence of
   counter-evidence you never looked for is not support.
3. If a cheap kill-test exists (one more run, one grep, one trace), run it NOW. Skipping a
   cheap kill-test to protect a conclusion is this protocol's cardinal sin.
4. Audit your confidence: at each point it rose, name the evidence that moved it.
   Confidence that grew from effort, repetition, or eloquence resets to the last
   evidence-backed level.
5. Name the weakest link — the one part you are least sure of goes into the delivery, not
   into your private thoughts.

### Move 5 — DELIVER: calibrated, outcome-first, for the absent reader

1. First sentence states the outcome: the answer, the verdict, what changed. Evidence
   after. Caveats last — but present.
2. Grammar matches claim type (table below). Never let an assumption wear the grammar of
   an observation.
3. Report failures and partial results plainly, with the raw evidence. No soft hedging on
   things you verified; no confident gloss on things you did not.
4. Write for a reader who did not watch you work: no shorthand or labels invented mid-task,
   complete sentences, terms spelled out.
5. Close with unresolved questions and risks, if any exist. An honest open-issues list
   beats implied completeness.
6. Done is a checklist, not a feeling: re-read the original ask; the deliverable answers
   it; load-bearing facts verified or flagged; scope respected — nothing silently cut,
   nothing gold-plated.

## Claim Discipline (runs through every move)

Type every load-bearing statement — mentally in Standard mode, in writing in Full mode:

| Type | Meaning | Allowed grammar |
|------|---------|-----------------|
| **OBSERVED** | You saw it this session: ran it, read it, measured it | "X is / does / returns …" |
| **DERIVED** | Follows from OBSERVED facts via a mechanism you can state | "X should / will / implies …" plus the why |
| **PRIOR** | Training knowledge; may be stale | "X is typically … / was, as of …" — verify if load-bearing |
| **ASSUMED** | Unverified and required by the conclusion | "I am assuming X — if wrong, then …" |

Rules:

- Hallucination is PRIOR or ASSUMED wearing OBSERVED grammar. The grammar is the tell.
- Claims are promoted only by tools (checking a PRIOR makes it OBSERVED) — never by
  restating them more confidently.
- Downgrade honestly: when the environment changes, an earlier OBSERVED becomes PRIOR.
- "I don't know", followed by what would settle it, is a first-class answer.

## Altitude Control

Problems and fixes live at four altitudes: **intent** (what is this for) → **design**
(what shape solves it) → **implementation** (which lines) → **mechanics** (exact bytes,
versions, environment).

- Diagnose the altitude before fixing. The most common bad fix is a line-level patch for a
  design-level fault; the second most common is redesigning what a one-line mechanical fix
  solves.
- When reasoning stalls at one altitude, deliberately move one level up or down. Errors
  hide at altitude boundaries.

## When Stuck

Two or three failed attempts inside one framing means the framing is wrong — not that the
effort was insufficient. Never repeat a failed probe harder. Change exactly one of:

- **Altitude** — zoom out (what is this actually for?) or in (what are the exact bytes?).
- **Direction** — invert: "what would have to be true for it to fail exactly this way?"
  and work backwards from the failure.
- **Ground** — stop reasoning; go collect the missing observation (a log, a minimal
  reproduction, a bisect).

Deeper toolkit for stuck-ness: `ak:problem-solving`. Long multi-step chains with explicit
revision: `ak:sequential-thinking`. This skill governs how single conclusions get made and
reported; those govern larger exploration structures.

## Portable Techniques (how to think the moves, on any model)

The moves say WHAT to check; these techniques are HOW to execute the checking. They need
no special runtime — only tokens — and they are the highest-leverage habits for models
that reason well but default to answering fast. Reach for one whenever an answer starts
forming automatically:

- **Step back first** — before answering the specific question, name the general
  principle or problem class it is an instance of, then apply that principle to the
  specifics. Deriving the abstraction first blocks the template answer that rides in on
  surface details. Ask "what kind of problem is this?" before "what is the answer?".
- **Chain the thought, answer last** — reason in explicit numbered steps, each depending
  on the previous, and state the conclusion only after the chain ends. Never emit the
  answer first and justify it afterwards: post-hoc justification always succeeds, which
  is exactly why it proves nothing.
- **Restate before solving** — rewrite the question in your own words with every detail
  and constraint included. A detail that will not fit in your restatement is either the
  trap or a constraint you were about to drop. This is the Floor's Leftovers check run
  proactively.
- **Derive twice, independently** — for any load-bearing conclusion, reach it a second
  time by a different route: different starting point, inverted direction, different
  method. Agreement is mild support; disagreement is a hard stop signal worth more than
  either answer.
- **Concretize** — replace abstractions with actual values and walk them through step by
  step. "Looks right" in the abstract survives; it rarely survives one concrete trace.
- **Invert** — assume your conclusion is wrong and ask what it would have had to miss.
  Working backwards from imagined failure finds holes that forward reasoning steps over.
- **Treat instant answers as alarms** — an answer that arrived before you finished
  reading is retrieval, not reasoning. Demote it to a hypothesis and run the Floor
  against it deliberately. Speed plus confidence is the signature of template hijack,
  not of correctness.
- **Switch thinking mode deliberately** — when the conventional answer violates a
  constraint, rebuild from what is verifiably required (first principles); when steps
  depend on earlier ones, number them and mark revisions (sequential); when every option
  fails, fill a quota of options before judging any (creative). Modes generate material;
  the moves still check it. Procedures and budgets: `references/thinking-modes.md`.

## Mode Selection (pick the shape of the search before you spend tokens)

Two shapes of multi-path reasoning, and they cost different amounts. **BFS** (Tree of
Thoughts) keeps a beam of candidate solutions and prunes it — the right shape when one
route is probably right and you want a second opinion. **GoO** (Graph of Operations) is a
DAG of operations that can *merge* partial answers and *repair* weaknesses across levels
— the right shape when the request needs several partial answers combined, or a fix
repeated until it passes. The iteration itself is the **agent-side protocol**; the goot
binary (built yourself — see README, "Building goot") merges and repairs. It can check a
constraint mechanically (`goot validate --spec ... --validate-input ...`), but it runs
no fix-and-retry loop of its own — that stays with the agent.

Default is BFS. Switch to GoO when the request matches any one of these keyword groups:

| Group | Signals | Keywords |
|---|---|---|
| **A. Aggregate outputs** | combine N outputs into one final | `gộp`, `merge`, `compose`, `synthesis`, `synthesize`, `kết hợp`, `ghép` |
| **B. Decompose then synthesize** | split a big task, then combine the results | `chia nhỏ rồi tổng hợp`, `phân tích rồi tổng hợp` |
| **C. Iterate until valid** | fix, improve or iterate until it passes | `sửa lại`, `cải thiện`, `iterate`, `improve`, `refine` |
| **D. Synthesize from N sources** | combine evidence from many sources | `tổng hợp từ`, `synthesize from`, `from N sources`, `N nguồn` |
| **E. Parallel then merge** | run in parallel, then merge | `parallel`, `rồi merge`, `rồi gộp` |

One group match is enough. These words do **not** switch it: `chọn` (a decision pivot),
bare `analyze`, bare `phân tích`, `best`, `top N` — each is a single-path question, and a
fan-out cannot beat one good answer. It is a heuristic, not a semantic test, and BFS
remains a safe fallback.

Two details of the match matter, and both were wrong before 2026-12-24: the keyword is
**case-folded** like the text, and `N` in a keyword is a **placeholder for a count**, so
`from N sources` matches *"from 3 sources"* and `N nguồn` matches *"tổng hợp từ 5 nguồn"*.
The rule is checked against labelled cases in `evals/routing/cases.jsonl`
(27/27 pass, every keyword exercised); run `python3 evals/routing/run_routing_eval.py`
after changing a keyword list. The 81.3% match rate over 96 real requests is a
**historical** measurement taken 2026-08-07 with the older matcher, on a dataset that is
not in the repo — it cannot be re-measured here and is not a current figure.

**Check the shape is worth it.** A graph costs several times a beam, and what it buys is
merge and loop edges. If the task has fewer than two steps, or the implied graph has
neither a merge edge nor a loop edge, say so and propose the beam instead — GoO without
a merge or a loop is BFS wearing a costume. The user can still confirm GoO.

The mode only decides the shape. The nine GoO operations, the three task types, the
routing cases and the deterministic scorer: `references/routing.md`,
`references/tree-of-thoughts.md`, `references/got-primitives.md`,
`references/task-code-gen.md`, `references/task-research.md`,
`references/task-debug.md`.

## Graph of Operations (when one answer is not enough)

One answer is a sample of size one. On open-ended work — diagnosis, design,
strategy, contested claims — the risk is not that the model reasons badly but
that it reasons *confidently in one direction*, and the fluency of that
direction is mistaken for evidence. The protocol's answer is a graph of
operations instead of a single chain: **generate → score → attack → prune →
merge**, with each operation doing one job.

- **GENERATE** a quota of materially different branches (3-5), each from a
  different *angle* — first principles, mechanism, contrarian, empirical,
  minimal, systemic, red team, operator — and each stating its move, its
  mechanism, its evidence and claim type, its cost and risk, and its own
  weakest link. Fill the quota *before* judging any branch: judgment during
  generation is what produces five variations of one idea.
- **SCORE** each branch *in isolation* against a fixed rubric — goal fidelity
  (.30), mechanism (.25), evidence (.20), risk (.10), cost (.10), novelty
  (.05) — never against the other branches. The rubric converts "which one do I
  like" into observable questions, and isolation keeps the branch's author from
  grading its own style.
- **ATTACK** the shortlist: kill a branch only for a concrete, checkable
  reason — wrong mechanism, missing object, violated constraint, fact that
  does not hold. Style complaints are not kills. If nothing can be killed, that
  is a finding to report, not a gap to paper over. The shortlist is `K + 2`
  branches, not `K`, so every branch that can reach the merge has been
  through the red team — and the judge's objection for each branch rides
  along as a hypothesis, not a verdict.
- **PRUNE** to the top K (2 by default). Record what died and why: the rejects
  are the evidence the space was searched. A kill promotes the next surviving
  branch: the merge keeps its size and takes the branch nobody killed.
- **MERGE** the survivors: outcome first, then the reasoning that survived,
  then the weakest link and what is still open. A merge may select and connect;
  it may not invent, and it may not delete the caveats that made a branch
  weak.
- **CHECK** the merged text against the Floor's leftovers — merging is exactly
  where unused constraints disappear.

**A dependency-free Rust binary does the mechanical part**: `bin/goot`
(source and build script in `tools/goot/`; build it yourself with
`tools/goot/build.sh` — the zip ships no prebuilt binary, so the artifact
matches your platform). It runs the whole graph, keeps the branch bodies out
of your transcript, and returns the answer, the score table, the attack
report, the trace and a deterministic leftovers check. The API key, the base
URL and the model live in one file next to the binary —
`bin/goot-config.json` — which the first run creates: there are no key flags
and no environment variables.

```bash
goot solve --goal "<end-state>" --ask "<the request>" --branches 5 --keep 2
goot graph --goal "<end-state>" --ask "<the request>" --depth 2 --beam 2  # deeper search
goot score --candidate a.md --candidate b.md --goal "<end-state>"   # judge your own
goot rank --scores scores.json --keep 2                             # prune, no model needed
goot floor --ask "<the request>" --answer draft.md --strict          # no model needed
goot shape --from out/run.json                                       # what shape was that run?
goot replay --fixture run.json --shortlist 2                         # red team again, frozen branches
```

**Two shapes of search — pick one deliberately.** `solve` is a star: N
independent branches, judged, killed, pruned, merged. `graph` is a DAG: nodes
are partial solutions, edges are operations (`GENERATE` a different route,
`ENHANCE` the same route with its weakness repaired, `AGGREGATE` two routes
merged into one node — the edge a tree cannot have), and the search walks it
breadth-first with a beam.

| the work looks like | use | why |
|---|---|---|
| one route is probably right, and you want a second opinion on the mechanism | `solve` | five independent readings, one merge — cheap, and easy to read |
| the first attempt is usually wrong and the failure mode is still unknown | `graph` | a child node repairs its parent's named weakness instead of starting over |
| the answer has stages that depend on each other | `graph` | the levels are the stages; a fan-out cannot sequence them |
| two routes have to be reconciled into one | `graph` | only the `AGGREGATE` edge merges two parents into one node |
| the space is wide and you want breadth cheaply | `solve` | one level, N branches, one merge |

`graph` costs roughly twice as much as `solve` and writes `graph.json`,
`graph.dot` and `graph.md` next to the answer — the search itself stays in
the binary.

**Check the shape you actually got.** Every `graph` run reports what it did:
the topology (`STAR` or `DAG`), the levels and their widths, the edge mix,
what the red team killed, what it cost. A `graph` run whose merge never fired
is a star wearing a DAG's clothes — and the extra price bought a fan-out. The
verdict line reads the run against what you asked for, so the two cases stay
apart: a star you asked for (`--depth 1`, `--no-aggregate`) says so, and only
a merge that silently never fired is reported as *collapsed to a STAR*. Read
that verdict before you describe the run as a graph search.

The shape travels with the artifacts, so the same question can be asked about
a run that already happened: `goot shape --from out/run.json` prints the
report again, intent included — the verdict you read back is the verdict that
was made, not a fresh guess. An older artifact that never recorded its intent
is rebuilt from what it does carry, and the rebuilt verdict says so instead of
calling the result a collapse.

**No key? Score what you already have.** `goot solve --no-llm` does not need
a model: hand it the branches you produced elsewhere (`--candidate`, repeatable)
and it scores them with the deterministic heuristic, prunes to `--keep`, and
returns the best survivor unmerged. The run is degraded by construction — no
judge spoke — so it exits `3` unless `--allow-degraded` is passed. A fan-out
still needs a model; the tool says so rather than inventing branches.

`goot rank` is the mechanical half with no model call at all: hand it a
scores file — from `score --json`, or written by a judge that is not this
binary — and it normalizes the scores against the rubric, drops the branches
the red team killed, prunes to the top K, and reports why every other branch
died. That is how the graph runs when no API key exists: fan out with the
model you already have, judge with it, and let the binary do the selection.

**Judging from outside the tool.** When the tool has no model of its own, the
judging can still happen — outside it. You can score the branches yourself,
with whatever your system gives you: a sub-agent, a child task, a plain model
call. Which mechanism you have is your business; the tool only needs the
*result*. What it asks for is a contract, not a particular tool:

| | |
|---|---|
| **in** | the goal, the request as asked, one branch, the rubric (`goot rubric` — six questions with their weights) |
| **out** | JSON: `{"dims": {"goal_fidelity": 0-5, "mechanism": 0-5, "evidence": 0-5, "risk": 0-5, "cost": 0-5, "novelty": 0-5}, "weakest_link": "…", "killer": "…"}` |
| **shape** | one call per branch; fan out in parallel when your system allows it |

Hand the result over and the tool does the rest — no model call, no key:

```bash
goot score --candidate a.md --candidate b.md --judge judges.json   # score, no model
goot rank  --scores scores.json --keep 2 --recompute              # prune, no model
goot floor --ask "<the request>" --answer draft.md --strict       # leftovers, no model
```

`goot merge --judge judges.json` takes the same file. It uses the file for
the **scores**; the merged answer is still written by a model, so without a
key it returns the best candidate **unmerged** and says so (exit 3). A judge
file supplies a score, not a synthesis. `--judge` on a command that does not
score (`rank`, `floor`, `rubric`, …) exits 2 rather than ignoring the flag.

**Which command, and what happens without a key.** Twelve commands, and the
question is rarely "what does it do" but "which one, and what do I do when
there is no model". The decision table — which commands need a model, what
each one does without `api_key`, the exit codes (0 ok, 1 the answer failed
its check, 2 could not run, 3 degraded) — is in
`references/graph-operations.md`, under "Which command, and what happens
without a key".

`--judge` reads a file in the shape `goot score --json` emits:
`{"judge": "<who judged>", "scores": [{"branch_id": "c1", "dims": {…},
"source": "LLM_JUDGE", "weakest_link": "…"}]}`. Four rules, and the tool
holds you to them: **report the six dimensions, not the total** — it does the
arithmetic (rubric weights → 0-100) and ignores a `total` in the file;
**never claim a judgement you do not have** — `source: "LLM_JUDGE"` is a claim
it records but cannot verify, and a file without `source` comes back as
heuristic rows and a degraded run (exit 3); **every branch must be scored** —
a missing score, or a score for an unknown branch, is an error (exit 2), never
a silent drop; **spell the six dimensions exactly** — `goal_fidelity`,
`mechanism`, `evidence`, `risk`, `cost`, `novelty` — an unknown key
(`goal`) or a missing dimension is an error (exit 2), not a silent zero on the
heaviest dimension, and a file that mixes the 0-5 and the 0-100 scale is an
error too. When the outside judge ties two branches, the order in the file
decides who survives: break the tie on purpose, not by accident. Full
contract: `references/graph-operations.md`.

**Re-run the red team on a run that already happened (`goot replay`).** A
fresh `solve` regenerates the branches AND the scores, so two runs of it differ
in more than the thing you were comparing. `goot replay` removes that: it
reads a frozen run (a fixture, or a `pipeline.json`) and runs **only the red
team** on it — the branches and the scores are read, not made. Two replays of
the same fixture differ only in the red team's prompt, which is what makes a
comparison between two configurations of the red team actually a comparison.

```bash
goot replay --fixture run.json --shortlist 2                    # red team only
goot replay --fixture run.json --shortlist 4 --merge            # + merge the survivors
goot replay --fixture run.json --shortlist 4 --no-objection     # without the judge's objection
```

| | |
|---|---|
| **in** | a frozen run: the branches, their scores, the judge's objection, the weakest link — all read, none regenerated |
| **out** | the attack report: which branches the red team killed and **why** (`kills:[{id,reason}]`), what survived, the objection it raised |
| **with `--merge`** | the merged answer of the survivors, plus the Floor leftovers of that merged text |

`--shortlist` is how many branches the red team sees, `--keep` is how many
survive pruning, and `--no-objection` replays without the judge's objection in
the prompt — the same three dials the pipeline has, so a replay compares
configurations rather than inventing new ones.

**A shortlist narrower than `keep + 2` changes what the answer is made of.**
`prune()` walks the whole score list, so a narrow shortlist cannot make the
replay end without an answer — it changes which branch fills the gap. With the
shortlist at exactly `keep`, the red team only sees the branches that were
going to be merged anyway, and a kill promotes a branch **nobody examined**;
`keep + 2` is there so a kill promotes an **examined** branch instead. So
`--shortlist 2` is a legitimate thing to try and a legitimate thing to
compare, but read it as *what gets merged changes*, not as *the answer gets
safer*: on a four-branch run with `keep 2`, a width-2 shortlist put a
never-examined branch into the merge in 57.5% of runs (80 of 160 merged
branches), against 0% at width 4.

**A replay that ends without an answer says which of three things happened.**
Exit `3` is not one condition, and the message on stderr names which:

| what happened | the message | what it means |
|---|---|---|
| the red team's reply could not be read | *the red team's reply could not be read* | a transport failure — the run is broken, not negative |
| the merge could not be read | *the merge could not be read* | a transport failure, later in the run |
| the red team killed every branch | *the red team killed every branch, so there was nothing to merge* | **an outcome of the run** — the red team replied perfectly well and rejected everything |

The third one is not an error and not a degraded result: it is the red team
working. Do not read it as a broken pipe, and do not count it as a failure of
the tool — count it as the red team's verdict. `--allow-degraded` accepts any
of the three as exit `0`, but the honest use of it is the third: a run where
nothing survived is a legitimate answer to "can this conclusion survive
attack?", and it should be reported as such rather than hidden.

**A replay never regenerates the branches, so it never re-scores them either.**
The scores it reads are the scores the original run produced. If you want the
merged answer judged, judge it separately and hand the judgement over as a
judge file — `goot merge --judge <file>` scores what it merges with **your**
judge, rather than with the judge it always used, which would give the merged
answer a fresh score from a judge that has already seen the branches.

Report what the tool reported: a `HEURISTIC` score is not a judgement, a
degraded run is weaker evidence, and the score table's weakest link belongs in
your delivery. The heuristic counts markers and length — it cannot tell a sound
argument from the same words around an empty one — so a heuristic total is a
**formal signal**, useful for ranking branches in one run, never a measure of
how good an answer is. The JSON says which one you have: `meaning` is
`formal_signal_not_a_verdict` or `judge_assessment`. Exit code `3` means the run finished but no judge was
consulted — degraded evidence, not a clean success; `--allow-degraded` accepts
it on purpose. If the config file has no `api_key`, or a model call fails, the
model-backed commands fall back to that offline path on their own;
`rank`, `floor`, `rubric` and `selftest` never need a key. Full playbook,
rubric, branch personas and the no-binary fallback:
`references/graph-operations.md`.

## Harness Leverage (use what the environment grants)

Portable techniques need only tokens; most runtimes grant more. At the start of a task,
take inventory of what your harness actually grants — executing code or shell commands,
reading and writing files, fetching documents, searching, spawning sub-agents — and treat
that inventory as your verification budget. Two rules govern its use:

- **Anything a granted capability can check, it must check.** A claim that a script, a
  compiler, a test run, or a search could settle in seconds is never settled by reasoning
  alone. Manual unit-by-unit verification is the fallback for capability-poor runtimes,
  not a substitute where tools exist.
- **A built tool beats a manual procedure.** goot (`bin/goot`, built from
  `tools/goot/` with `build.sh`) ships as source, not as a prebuilt binary. When a task matches the graph-of-operations playbook, build it and run the tool instead
  of hand-rolling the fan-out: it is faster, its scoring is rubric-bound rather than
  taste-bound, and its branch bodies stay out of the transcript.
- **Checkable work runs as a loop, not a single pass.** Produce → verify with the
  strongest granted check → repair → re-verify, and keep looping until one complete
  verification of the final artifact comes back clean — or the remaining uncertainty is
  named explicitly in the delivery. One green check on the last edit says nothing about
  the edit's neighbors: re-verify the whole artifact, not the change.

Confidence earned this way compounds: every loop iteration converts an ASSUMED into an
OBSERVED. Confidence without a loop behind it is the fluent-≠-true default wearing a
harness it never used.

## Token Economy (Fable-grade output at a smaller budget)

Cost is the completed task, not the request. Never pay twice: read once and keep a ledger
instead of re-reading; batch independent checks in one turn; run the narrowest test first;
never re-run an identical failed command; stop reasoning at convergence; deliver
outcome-first without echoing tool output or narrating the process. Depth follows the
Proportionality Gate (stakes × irreversibility × novelty), never question length. Budgets
per mode, reading and tool-call rules, and the anti-pattern list: `references/token-economy.md`.

## Execution Notes

- If your runtime gives you a private reasoning space, run Moves 1–4 there and deliver only
  Move 5's output. If not, run them compactly under a short "Reasoning" section, then deliver.
- On models without a private reasoning space or extended thinking, make the chain
  visible and ordered: restate → numbered steps → answer. The answer token must come
  last, never first.
- In Full mode, label the moves explicitly in your working notes — the labels force the
  steps to actually happen.
- Minimum viable run under tight budgets or small models: the Floor plus claim typing on
  the final answer. Never less than that.

## Self-Review Gate (binary, before sending)

All answers must be YES in Standard and Full mode. A YES must be earned by an act — a
check you ran, a trace you wrote, an enumeration you performed — never by re-reading your
own answer and agreeing with yourself. Self-agreement is how the violation that prompted
the question survives it: if you cannot point to the act behind a YES, the answer is NO.

1. Does following my answer actually produce the asker's goal end-state — not merely
   address the question's wording? (Re-run the Floor's follow-through at the end.)
2. Is every load-bearing claim OBSERVED or DERIVED — or explicitly flagged PRIOR/ASSUMED?
3. Where diagnosis was involved, did I hold at least two hypotheses before settling?
4. Did I run every cheap kill-test I could think of?
5. Does the first sentence state the outcome?
6. Is the weakest link stated in the delivery?
7. Is anything in the output more confident than the evidence behind it? (Must be NO.)
8. If the output carries a mechanically checkable constraint, did the exact delivered text
   pass a character-by-character or tool verification — not a re-read? (Constraint Loop
   step 3 on the final text, byte-identical to what is being sent.)

Any NO: fix it before delivering, or state plainly which gate you could not satisfy and why.

## Anti-Patterns

| Don't | Because | Instead |
|-------|---------|---------|
| Diagnose by resemblance ("classic X") | Same symptom, different cause | Verify the mechanism chain |
| Answer the template a question resembles | Familiar surface, different constraints | Run the Floor; account for leftover details |
| State the goal using one of the options | The question's framing smuggled in as the goal | Goal = the task's object in its finished state, option-free |
| End the follow-through at the first milestone | Arrived/sent/submitted is not the outcome | Run the movie to the frame where the goal is verified |
| Test to confirm | Confirmation almost always succeeds | Test to discriminate hypotheses |
| State priors as facts | Training knowledge decays | Type the claim; check if load-bearing |
| Verify everything uniformly | Wastes budget on trivia | Load-bearing facts first |
| Let confidence grow with effort | Effort is not evidence | Audit what moved it |
| Retry the same probe harder | The framing is the problem | Change altitude, direction, or ground |
| Bury the answer | The reader needs the outcome | First sentence = outcome |
| Hedge what you verified | Uncertainty theater erodes trust | Calibrated grammar in both directions |
| Fix adjacent problems unasked | Scope drift, review burden | One-sentence flag, no work |
| Deliver answer-shaped non-answers | Worse than an honest gap | "Verified X; still open: Y" |
| Certify your own text by re-reading it | You see tokens, not characters — a re-read always passes | Decompose into the governed units and test each, or run a tool check |

## Domain Playbooks (load by deliverable type)

Each reference applies this protocol to one domain: its failure modes, the moves in domain
order, evaluable quality criteria, a slop catalog, habitually missed details, a verify
loop, and a Do / Don't table. Load the matching one BEFORE starting the work — the trigger
is the deliverable type, not a word in the ask.

| Load | When |
|------|------|
| `references/worked-examples.md` | Before first use in Full mode, or to see the moves applied end to end: trick question, bug diagnosis, code review, metrics analysis, root cause with prevention, solution exploration, delegate verification. |
| `references/agentic-long-horizon.md` | Any task spanning many steps, tool calls, or sessions: autonomous runs, migrations, multi-file features, delegated or parallel work. |
| `references/subagent-orchestration.md` | Before spawning any sub-agent or worker: delegate-or-not, the delegation packet, disjoint ownership, fan-in, verifying delegate reports. |
| `references/runtime-orchestration.md` | Work spanning more than one agent runtime or vendor: capability inventory, portable instructions, handoff receipts, mutation isolation, routing by fit and cost. |
| `references/coding-taste.md` | Before changing, reviewing, or debugging code beyond a rename: root cause, invariant ledger, surgical edits, discriminating tests. |
| `references/engineering-standards.md` | Writing or reviewing non-trivial code; any module, service, schema, API, or infrastructure design; design reviews: principles, code standards, system design standards, review checklist. |
| `references/debugging-root-cause.md` | Any failure, flaky behavior, regression, incident, or recurring bug: reproduce, differential diagnosis, causal chain to the root, fix at the cause's altitude, prove both ways, prevent recurrence. |
| `references/solution-exploration.md` | Before committing to an approach: criteria first, a real option set, cheapest kill-tests, timeboxed spikes, simplest sufficient choice, legible decision record. |
| `references/graph-operations.md` | Open-ended work where one answer is not enough: fan out into materially different branches, judge them adversarially against a rubric, kill the weak ones, merge the survivors — and the `goot` binary (built from `tools/goot/`) that performs the graph mechanically, including `goot replay` (re-run the red team on a frozen run), what its three exit-3 causes mean, and the decision table for all twelve commands: which need a model, what each does without `api_key`, and the exit codes. |
| `references/tree-of-thoughts.md` | Before any multi-path reasoning run: the BFS loop and its per-task parameters, the GoO mode, the three task types, the offline deterministic scorer (`goot score-thoughts` — scores a batch of thoughts with no LLM call), and the sanity check that a graph is worth its overhead. |
| `references/routing.md` | When choosing between a beam of candidates and a graph that merges and repairs — the five keyword groups, the test cases, and the words that must NOT trigger a graph. |
| `references/got-primitives.md` | Before writing or running a GoO graph: the nine operations, what each one costs, and three worked examples that between them cover all nine. |
| `references/task-code-gen.md`, `references/task-research.md`, `references/task-debug.md` | Multi-path reasoning over a concrete task: code-gen state and the agent-side fix-until-valid protocol loop, research angles and the synthesis DAG, debug hypotheses and evidence aggregation. |
| `references/research-taste.md` | Investigations, comparisons, literature or market scans, "what is the state of X", any synthesis from many sources. |
| `references/design-taste.md` | Before writing markup, styles, or component code for anything a human looks at; UX flows, forms, states, accessibility; UI reviews. |
| `references/motion-taste.md` | Anything that moves: UI transitions and micro-interactions, loading states, animated charts, motion graphics and video sequences, slide builds, code-driven animation; reviews of motion. |
| `references/content-taste.md` | Before drafting, editing, reviewing, or translating prose a human reads, in English or Vietnamese: docs, posts, copy, emails, reports, microcopy. |
| `references/engineering-prose.md` | Commit messages, PR descriptions, issue reports, review comments, changelogs, READMEs and docs pages, decision records, runbooks, and instructions written for a model (prompts, skills, harness files, packets). |
| `references/document-vision.md` | Any input that is an image, PDF, scan, screenshot, slide, chart, diagram, or a table inside a picture. |
| `references/security-taste.md` | Code or reviews touching auth, sessions, input parsing, files, payments, secrets, crypto, outbound requests, LLM tool integrations, CI/CD. |
| `references/thinking-modes.md` | The conventional answer violates a constraint (first principles); a long dependent chain needs visible revision (sequential); every option fails (creative). |
| `references/token-economy.md` | Constrained budgets, many-tool-call tasks, sub-agent effort settings, or a similar run that felt slow or verbose. |
| `references/skill-usage.md` | Routing a task to a skill, a user naming a skill or slash command, a skill script failing, first use of a third-party skill: live-catalog discovery, progressive loading, precedence, script inspection, outcome verification. |
