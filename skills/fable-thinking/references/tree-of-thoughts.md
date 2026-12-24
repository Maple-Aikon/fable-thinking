# Tree of Thoughts — BFS over thought states, and the Graph of Operations

Tree-of-Thoughts reasoning via BFS over thought states. The agent IS the generator — no
external LLM calls for generation unless you explicitly opt into an escalation step.

This reference is the **shape** layer of the protocol: how a search is laid out (a beam
of candidates, or a DAG of operations), what each operation costs, and when the graph is
worth the overhead. The discipline that checks the result is in SKILL.md; the mechanical
implementation — rubric-bound branch judging, pruning, merge — is in
`references/graph-operations.md` and the `goot` binary (built from
`tools/goot/` — the zip ships source, not a prebuilt binary).

## Algorithm: BFS over States

```
INITIALIZE: state_0 = problem description, candidates = [state_0]

FOR step in 1..MAX_DEPTH:
    1. GENERATE: for each candidate, think of N_GENERATE next-step thoughts
    2. EXPAND: flatten all new thoughts into a pool
    3. EVALUATE: score each thought using tools + heuristics
    4. SELECT: keep top N_SELECT by score
    5. CHECK: if any candidate solves the problem → DONE
    6. candidates = selected pool
```

### Parameters (per task)

| Param | code-gen | research | debug | Meaning |
|-------|----------|----------|-------|---------|
| N_GENERATE | 2-3 | 3-4 | 3-5 | Branches per candidate per step |
| N_SELECT | 2 | 2-3 | 2-3 | Beam width (kept candidates) |
| MAX_DEPTH | 3 | 3-4 | 4 | Max iteration steps |

**Scorer weights (per task)** — the deterministic scorer `goot score-thoughts`
weighs the five BFS metrics differently per task type; these are the exact
weight tables it uses:

| Task type | Weights |
|---|---|
| code-gen | `risk_inverted` .25 · `simplicity` .25 · `diagnostic_cost` .20 · `likelihood` .20 · `uniqueness` .10 |
| research | `diagnostic_cost` .30 · `likelihood` .30 · `uniqueness` .25 · `simplicity` .15 |
| debug | `diagnostic_cost` .30 · `likelihood` .35 · `evidence_fit` .25 · `simplicity` .10 |

### Phase Details

**Generate** — The agent reasons about possible next steps. No tool calls needed; use your own reasoning. Optionally escalate to a stronger reasoner if the problem demands reasoning beyond your capacity. Each thought must be an actionable next step, not a vague idea.

**Evaluate** — Score each thought (0.0–1.0) using:
- **Tool output**: CRG scores, lint results, shell exit codes, search result relevance
- **Heuristic match**: Does the thought address the problem? Is it feasible?
- **Cost-aware**: Prefer cheap evaluations (shell, CRG) over LLM evaluations

**Select** — Keep top N_SELECT thoughts by score. Break ties by diversity (prefer different approaches).

**Context during evaluation** — the Evaluate phase gathers evidence, and evidence is what
burns a context window. Index what you will query and search inside it instead of
reading whole sources into the transcript; your runtime's context tools (`ctx_index`,
`ctx_search`, and equivalents) are built for exactly this. For research-tot, progressive
disclosure decides which sources to index and which to search — that is what keeps the
budget: `references/token-economy.md`.

**Deterministic scoring** — `goot score-thoughts` scores a batch of thoughts without
any LLM call:

```bash
goot score-thoughts --task-type debug < batch.json
```

Per task type it weights the metrics differently (debug: `diagnostic_cost`
.30, `likelihood` .35, `evidence_fit` .25, `simplicity` .10; code-gen: `risk_inverted`
.25, `simplicity` .25, `diagnostic_cost` .20, `likelihood` .20, `uniqueness` .10;
research: `diagnostic_cost` .30, `likelihood` .30, `uniqueness` .25, `simplicity` .15).
It reads a JSON batch on stdin and returns weighted scores, a keep/drop decision per
thought, and the selected ids — a scorer you can run before you spend a token.

## Algorithm: Graph of Operations (GoO mode)

Mở rộng BFS section trên. Khi bài toán cần **gộp / chia nhỏ rồi tổng hợp / sửa đến khi hợp lệ**, ToT BFS bị giới hạn vì cây suy nghĩ không có cạnh hợp nhất. GoT thay cây bằng **đồ thị có hướng** (Directed Acyclic Graph — DAG) của các thao tác — gọi là **Graph of Operations (GoO)**. Lưu ý: "sửa đến khi hợp lệ" là **request của user** (mode-selection signal); vòng iterate đó chạy ở **tầng protocol (agent-side)** — binary đi kèm merge partial answers và repair weaknesses across levels, **không tự chạy vòng validate → fix → revalidate** (nó có `goot validate` để kiểm tra một ràng buộc đã viết ra).

### GoO definition

```
GoO = (V, E)  where:
  V = operations {op_1, op_2, ..., op_n}
  E = dependencies {op_i -> op_j iff op_j needs op_i output}
```

Mỗi operation là 1 node. Cạnh `op_i -> op_j` nghĩa là `op_j` cần thoughts từ `op_i`. BFS section chính là 1 GoO đặc biệt: Generate → Score → KeepBestN (chained, tree topology, không merge, không loop).

### Controller + Graph Reasoning State

Controller duyệt GoO theo **topological order** (DFS/BFS qua DAG). Tại mỗi node:

1. Thu thập thoughts từ predecessors (`get_previous_thoughts()`).
2. Chạy operation (gọi LLM qua tool reasoning mạnh, hoặc tool call cho Evaluate).
3. Lưu output thoughts vào state.
4. Mark node `executed`.
5. Kích hoạt successors nếu predecessors đã done hết.

**Graph Reasoning State (GRS)** — full DAG snapshot:

```
{
  problem: "...",
  thoughts: {op_id: [Thought, ...]},
  operations_done: {op_id},
  operations_pending: [op_id],
}
```

### 9 Primitives

Bảng dưới là contract của **upstream GoO** (`graph-of-thoughts`). Binary đi kèm
(`bin/goot`) implement **5**: `Generate`, `Score`, `Aggregate`, `KeepBestN`, `Improve`.
Bốn primitive còn lại — `KeepValid`, `Selector`, `ValidateAndImprove`, `GroundTruth` —
**binary không tự chạy vòng validate → fix → revalidate** nên phải do Python / agent-side thực hiện (binary chỉ có `goot validate` để kiểm tra một ràng buộc đã viết ra).

| Primitive | Contract | ToT tương đương |
|---|---|---|
| **Generate(k, n)** | Tạo `k` thoughts, mỗi thought có `n` candidates | Generate N_GENERATE |
| **Score(threshold, kwargs)** | Đánh giá 0-1, lưu vào `thought.state["score"]` | Evaluate |
| **Aggregate(n)** | Gộp `n` top thoughts thành 1 (concat + LLM merge) | **MỚI** |
| **KeepBestN(n, kwargs)** | Giữ top N theo score | Select |
| **KeepValid(validator)** | Filter giữ thoughts pass rule (no error, schema ok) | **MỚI** |
| **Selector(predicate)** | Filter thoughts match predicate → split branches | **MỚI** |
| **ValidateAndImprove(rule, max_iters=3)** | Loop: validate → fail → fix → revalidate (≤ 3 iter) — **upstream protocol, binary không implement** | **MỚI** |
| **Improve()** | Always improve (no validation gate) | **MỚI** |
| **GroundTruth(evaluator)** | Compare output vs known answer — **upstream protocol, binary không implement** | Solved Check |

Cite: `graph_of_thoughts/operations/__init__.py` dòng 3-13 — 9 classes exported (trừ `Operation` base). Full contract, cost per primitive, and three worked examples: `references/got-primitives.md`.

### Control flow

```
INITIALIZE: GoO = user-defined graph, GRS = empty state
controller = Controller(GoO, GRS)

WHILE controller.has_pending():
    op = controller.next_ready()           # topo-sort: predecessors done
    predecessors_thoughts = GRS.collect(op.predecessors)
    op.execute(lm, prompter, parser, predecessors_thoughts)   # hoặc tool call
    GRS.record(op.id, op.output_thoughts)

CHECK: any op tagged terminal (Aggregate + KeepBestN + GroundTruth) reached?
       → return top-scored terminal thought
```

### BFS vs GoO — when each wins

| Aspect | BFS (ToT) | GoO |
|---|---|---|
| Topology | Tree (fan-out → prune) | DAG (fan-out + merge + loop) |
| Best for | Open-ended ideation, brainstorm | Multi-step synthesis, code-fix loops |
| Cost | O(N_GENERATE^depth × N_SELECT) | O(sum of ops) — depends on graph |
| Primitives | Generate + Evaluate + Select (3) | 9 (covers merge / validate / improve / ground-truth) |
| Citation | § BFS above | arXiv 2308.09687 (Besta et al., AAAI'24) |

**Rule of thumb:** if user wants **1 best answer** from many parallel attempts → BFS. If user wants **N partial solutions combined into 1 final** or **fix-until-valid** → GoO. (Cả hai vế là **mode-selection signal** — đọc request của user, không phải mô tả việc binary làm: binary merge partial answers và repair weaknesses across levels, **không tự chạy vòng iterate-until-valid** (nó có `goot validate` để kiểm tra một ràng buộc đã viết ra); vòng iterate-until-valid chạy ở tầng protocol.)

**Sanity check (chống "dùng dao mổ bò giết gà"):** Before starting GoO, verify the task actually needs Graph-of-Operations topology. If **either** condition holds, **warn the user before running** and suggest BFS instead:

1. **Task has < 2 steps** (i.e., single thought = single answer, no DAG needed). GoO setup cost (Controller + GoO graph + GRS + topo-sort) ≈ 5-10× BFS overhead for 1-step tasks.
2. **No merge edge AND no loop edge** in the implied graph. GoO's value comes from `Aggregate` (merge) + `Improve` (loop) primitives. Without either, GoO reduces to BFS in disguise.

**Override:** user can confirm "still use GoO" or "switch to BFS" — respect explicit choice after warning.

**Routing:** Mode selection (BFS vs GoO) at runtime follows the 5-keyword rule — see `references/routing.md`.

### Running the graph mechanically

When the graph is worth running, do not hand-roll the fan-out: build `bin/goot`
from `tools/goot/` (one script, needs only a Rust toolchain), which performs
generate → score → attack → prune → merge with a rubric-bound judge, keeps
the branch bodies out of your transcript, and reports the shape of the run. `solve` is a
star (N independent branches, judged, killed, pruned, merged); `graph` is a DAG (nodes are
partial solutions, edges are `GENERATE` / `ENHANCE` / `AGGREGATE`) walked breadth-first with
a beam. Full playbook, rubric, branch personas and the no-binary fallback:
`references/graph-operations.md`.

The scoring rubric the binary enforces is not the same as the BFS rubric above, and they
are not interchangeable: the binary scores six dimensions — `goal_fidelity` (.30),
`mechanism` (.25), `evidence` (.20), `risk` (.10), `cost` (.10), `novelty` (.05) — on a
0-5 scale, while `goot score-thoughts` scores the five BFS metrics above on a 0-1
scale for a single task type. Use the binary when the question is "which of several
branches is better"; use `goot score-thoughts --task-type <type> < batch.json` when the
question is "which of several candidate next-steps is worth pursuing under this task's
own weights".

## Task: code-gen-tot

**When**: Writing new code, refactoring, implementing a feature, fixing a bug in source.

**State representation**:
```
{
  problem: "what to build/fix",
  context: {files, crg_graph, constraints},
  code_so_far: "current implementation or empty",
  tests_passing: bool
}
```

**Generate phase** — Produce N_GENERATE different architectural approaches. Examples:
- "Use async/await with a worker pool"
- "Refactor the existing class to use strategy pattern"
- "Write a pure function with memoization"

Each thought = a specific code approach with a 1-line justification.

**Evaluate phase** — Score with:
1. **CRG** `get_minimal_context` → risk score (lower = better, invert to 0-1)
2. **CRG** `get_impact_radius` → check blast radius (smaller = better)
3. **Lint/dry-run** if code exists: `exec` with linter
4. **Complexity heuristic**: fewer new dependencies = higher score
5. Optional: escalate for an architectural review (expensive, only for top candidates)

**Solved check**: Code compiles/passes lint AND addresses all requirements.

**Integration tools**: `mcp_code-review-graph_*`, `exec` (lint/build), `read_file`, `edit_file`

## Task: research-tot

**When**: Investigating a topic from multiple angles, comparing options, gathering evidence.

**State representation**:
```
{
  query: "main research question",
  angles_explored: ["angle1", "angle2"],
  findings: {angle: [{source, excerpt, confidence}]},
  gaps: ["unanswered questions"]
}
```

**Generate phase** — Produce N_GENERATE research angles/sub-questions. Examples:
- "Compare performance benchmarks across versions"
- "Find community consensus from GitHub issues"
- "Look for official documentation on the error"

**Evaluate phase** — Score with:
1. **Source quality** (TRAAP-lite): official docs > .edu/.gov > reputable blogs > forums
2. **Information gain potential**: does this angle fill a known gap?
3. **Search preview**: quick `web_search` count=3 to gauge result quality
4. **Uniqueness**: different from already-explored angles

**Solved check**: All sub-questions have high-confidence answers AND citations exist.

**Integration tools**: `web_search`, `mcp_context-mode_ctx_fetch_and_index` (for synthesis)

## Task: debug-tot

**When**: System failures, service errors, build breaks, unexpected behavior.

**State representation**:
```
{
  symptom: "error message / behavior",
  hypotheses: [
    {hypothesis: "...", evidence_for: [...], evidence_against: [...], score: 0.7}
  ],
  diagnostics_run: ["log check", "config check"],
  root_cause: null
}
```

**Generate phase** — Produce N_GENERATE hypotheses. Each hypothesis must be:
- Specific and falsifiable
- Tied to a concrete check (e.g., "If X is the cause, then grep for Y should show Z")

Examples:
- "The OpenAI API key expired → check env var and test with a simple call"
- "A recent git change broke the selector → git diff HEAD~3 and check selector paths"
- "Rate limiting on the API → check response headers for 429"

**Evaluate phase** — Score with:
1. **Diagnostic cost**: cheap checks (grep, env check) score higher than expensive ones (full rebuild)
2. **Likelihood**: based on error message match, recent changes, known failure patterns
3. **Evidence from previous steps**: if a prior check already disproved this, score = 0
4. **Prune rule**: if score < 0.15, discard immediately

**Solved check**: Root cause identified with concrete evidence (log line, repro steps).

**Integration tools**: `exec` (grep, journalctl, pmc status), `mcp_code-review-graph_detect_changes_tool`, `read_file` (configs, logs)

## Optional Escalation

For problems where your own reasoning hits limits, you may escalate a single thought to a stronger reasoner (an available external LLM tool, if one is configured):

```
1. Write the thought as a prompt to a temp file
2. Run the escalation tool with that file
3. Incorporate the response as the generated thought's content
```

**Rules**:
- Max 1 escalation call per ToT session (expensive)
- Only for generate phase, never for evaluate
- Only when all locally-generated thoughts score < 0.5

## Cost Management

- **Tool-first evaluation**: Always run cheap tool checks (grep, lint, CRG) before any LLM evaluation
- **Early prune**: Thoughts scoring < 0.15 are discarded immediately
- **Beam width cap**: N_SELECT never exceeds 3 regardless of task
- **Depth cap**: MAX_DEPTH hard stops at 4
- **Session budget**: After 12 total evaluate calls, switch to greedy (N_SELECT=1)
- **Cache**: If the same evaluation would be repeated, reuse the previous score
- **Output**: Always include total token/API cost estimate in the final summary

## Execution Pattern

```
1. DETECT task type from user request
2. LOAD corresponding task reference (references/task-*.md) if needed
3. INITIALIZE state, set N_GENERATE, N_SELECT, MAX_DEPTH
4. RUN BFS loop:
   a. GENERATE thoughts (your reasoning + optional escalation)
   b. EVALUATE thoughts (tools + heuristics)
   c. SELECT top candidates
   d. CHECK solved → if yes, present solution
5. REPORT: final answer + tree visualization + cost summary
```

## Output Format

Always present results with:
1. **The solution** (code, answer, root cause)
2. **Tree trace** — which path was taken and why:
   ```
   Step 1: [thought A (0.8)] [thought B (0.6)] → selected A
   Step 2: [thought A1 (0.9)] [thought A2 (0.3)] → selected A1
   Step 3: ✅ Solved
   ```
3. **Cost**: estimated tokens + API calls used
4. **Alternatives considered**: brief mention of pruned branches worth noting

## See also

- `references/routing.md` — 5-Keyword Routing Rule: BFS vs GoO, test cases, FP guards
- `references/got-primitives.md` — 9 GoO primitives contract, cost and data flow, 3 worked examples
- `references/task-code-gen.md` — code-gen state schema, evaluate rubric, the GoT fix loop
- `references/task-research.md` — research angles, source-quality gauge, the GoT synthesis DAG
- `references/task-debug.md` — hypothesis generation, diagnostic-cost scoring, the GoT debug DAG
- `references/graph-operations.md` — the mechanical graph and the `goot` binary
- `goot score-thoughts --task-type <type> < batch.json` — deterministic scorer, no LLM call
