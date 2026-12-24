# code-gen-tot — Task Reference

## State Schema

```
{
  problem: string,           // What to build/fix
  language: string,          // python | javascript | shell | go
  repo_root: string,         // Absolute path
  constraints: string[],     // e.g. ["no new deps", "must be async", "under 100 lines"]
  current_code: string|null, // Existing implementation to modify (null = greenfield)
  tests: string[],           // Test commands to validate
  attempts: string[]         // What's been tried already
}
```

## Generate Strategies

For each candidate state, produce N_GENERATE thoughts. Each thought describes a concrete code approach:

**Good thoughts** (actionable):
- "Use a decorator to wrap the function with retry logic"
- "Extract the parsing logic into a separate module, use dataclass for config"
- "Replace the recursive function with an iterative stack-based approach"

**Bad thoughts** (too vague):
- "Make it better"
- "Refactor the code"
- "Use a library"

### Generation Techniques

1. **Pattern-based**: Apply known design patterns (strategy, observer, factory, decorator)
2. **Constraint-satisfaction**: Each thought relaxes one constraint differently
3. **Tool-informed**: Generate thoughts based on what CRG reveals (e.g., "This function has 15 callers → extract interface first")
4. **Escalation**: When stuck, ask: "Given this codebase and problem, what are 3 architecturally different approaches to solve this?"

## Evaluate Rubric

| Criterion | Tool | Weight | How to score |
|-----------|------|--------|--------------|
| Risk | CRG get_minimal_context | 0.25 | risk 0-0.3→1.0, 0.3-0.6→0.6, >0.6→0.2 |
| Blast radius | CRG get_impact_radius | 0.20 | Fewer affected files = higher |
| Correctness | exec lint/test (dry-run) | 0.30 | Pass→1.0, minor→0.5, fail→0.0 |
| Simplicity | Heuristic | 0.15 | Lines changed, new deps, complexity |
| Feasibility | Agent reasoning | 0.10 | Can it be implemented with available tools? |

**Score = weighted sum. Thoughts < 0.3 are pruned.**

### Tool Sequence for Evaluation

```bash
# Quickest checks first:
1. CRG get_minimal_context(task="implement X approach")
2. If code exists: exec lint/dry-run
3. CRG get_impact_radius (only for top candidates, expensive)
4. Optional: escalate for an architectural review (expensive, only for top candidates)
```

## Solved Check

ALL must pass:
1. Code compiles / passes linter
2. All `tests` commands return exit 0
3. Manual review confirms all `constraints` are met

## Example Session

```
Problem: "Add retry logic to the opencli adapter HTTP calls"
State: {language: python, repo: sources/opencli, constraints: ["exponential backoff", "max 3 retries"]}

Step 1 — Generate:
  A: "Wrap requests with tenacity.retry decorator"
  B: "Custom while-loop with time.sleep exponential backoff"
  C: "Use httpx built-in retry transport"

Step 1 — Evaluate:
  A: CRG risk=0.2 (1.0) + no new deps tenacity? check → already in requirements (1.0) + feasibility=high (0.8) = 0.94
  B: CRG risk=0.3 (0.8) + no new deps (1.0) + more code to maintain (0.6) = 0.80
  C: CRG risk=0.5 (0.4) + new dep httpx (0.3) + feasibility=medium (0.5) = 0.40

Step 1 — Select: A (0.94), B (0.80)
Step 2 — Generate from A: ...
```

## GoT Mode — scenario-code-fix-loop

Khi user yêu cầu **iterate / sửa lại / cải thiện / refine** cho đến khi pass (Group C keywords), BFS không đủ — cần DAG loop ở tầng protocol (xem note dưới bảng trigger).

### GoO subgraph (DAG)

> **Upstream Python (protocol), không phải `bin/goot`.** `ValidateAndImprove` / `GroundTruth` là primitive của upstream `graph-of-thoughts` — binary đi kèm **không tự chạy vòng validate → fail → fix → revalidate**, nên vòng đó chạy ở **agent-side**. (Binary có `goot validate` để kiểm tra một ràng buộc đã viết ra, nhưng không tự sửa rồi thử lại.) Xem `references/got-primitives.md` § The 9 Primitives.

```
Generate(N=3) → Score(num_errors) → KeepBestN(1) → ValidateAndImprove(max=3) → GroundTruth
                                                                       ↓ (if valid)
                                                                  Aggregate(final)
                                                                       ↓
                                                                   KeepBestN(1) → DONE
```

### Pseudocode (GoT mode)

```python
def got_code_fix_loop(problem: dict) -> Thought:
    plan = GraphOfOperations()
    plan.add(Generate(n=3))           # Try 3 fix approaches
    plan.add(Score(metric=tests_pass))
    plan.add(KeepBestN(n=1))
    loop = ValidateAndImprove(max_iter=3, rule=lambda s: all_tests_pass(s))
    plan.add(loop)
    plan.add(GroundTruth(checker=run_tests))
    plan.add(KeepBestN(n=1))
    return controller.run(plan, initial_state=problem)
```

### When to use GoT (not BFS) cho code-gen

| Trigger phrase | Mode |
|---|---|
| "sửa code đến khi pass tests" | GoT (protocol loop) |
| "iterate this fix until valid" | GoT (protocol loop) |
| "improve implementation đến khi đạt Y" | GoT (protocol loop + Score) |
| "refactor với N variants, pick best" | BFS (one-shot) |
| "Brainstorm 3 approaches" | BFS (tree) |

Cột **Mode** nói **shape** của search, không phải ai chạy vòng lặp: vòng
validate → fail → fix → revalidate là **agent-side protocol**. Binary đi kèm
**không tự lặp validate → fix → revalidate** (có `goot validate` để kiểm tra một ràng buộc đã viết) — nó merge partial answers và repair weaknesses
across levels. Xem `references/got-primitives.md` § The 9 Primitives.

See `references/got-primitives.md` §ValidateAndImprove + §KeepValid for full contract.

## See also

- `references/tree-of-thoughts.md` — the BFS loop this task type plugs into
- `references/routing.md` — why an "iterate until it passes" request routes to GoO, not BFS
- `references/got-primitives.md` — the 9 primitives, and what each one costs
- `references/coding-taste.md` — the domain playbook for code work
- `references/debugging-root-cause.md` — when the failure is a bug rather than a build
- `references/graph-operations.md` — the mechanical fan-out, when the search is worth a binary
