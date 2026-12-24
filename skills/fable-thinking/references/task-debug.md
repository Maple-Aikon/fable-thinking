# debug-tot — Task Reference

## State Schema

```
{
  symptom: string,                     // Error message, stack trace, or behavior description
  system: string,                      // Which system: pmc, opencli, picoclaw, systemd, network
  context: {
    recent_changes: string[],          // Recent git commits, config changes, updates
    environment: string,               // "production", "development", "chroot"
    reproduction: string|null          // Steps to reproduce (if known)
  },
  hypotheses: [{
    id: string,
    hypothesis: string,                // Specific, falsifiable claim
    evidence_for: string[],            // Log lines, test results supporting it
    evidence_against: string[],        // Evidence disproving it
    diagnostic_command: string,        // Shell command to test this hypothesis
    score: float,                      // 0.0–1.0
    status: "pending"|"investigating"|"confirmed"|"ruled_out"
  }],
  root_cause: string|null,
  fix: string|null
}
```

## Generate Strategies

Produce N_GENERATE hypotheses. Each hypothesis must be:
- **Specific**: Names a concrete component, file, or condition
- **Falsifiable**: Has a clear test that would disprove it
- **Actionable**: The diagnostic_command can be executed with available tools

### Hypothesis Generation Techniques

1. **Error message parsing**: Extract key terms from error → map to known components
   - "Connection refused" → network/firewall/service-down
   - "Permission denied" → file perms/sudo/user context
   - "ImportError" → path/dependency/version
   - "timeout" → network latency/rate-limit/stuck process

2. **Change bisection**: If recent changes exist, generate per-change hypotheses
   - "Git diff in file X broke the import chain"
   - "Config update changed the API endpoint URL"
   - "New dependency version has breaking changes"

3. **Layer traversal**: Walk the stack top-down and bottom-up
   - Top-down: user → app → library → system call → kernel
   - Bottom-up: hardware → OS → runtime → framework → app code

4. **Pattern matching**: Map symptom to known failure patterns
   - "Was working, now broken" → recent change hypothesis
   - "Intermittent" → race condition / timeout / resource exhaustion
   - "Always at same input" → data-dependent bug
   - "After N requests" → memory leak / connection pool exhaustion

## Evaluate Rubric

| Criterion | Method | Weight |
|-----------|--------|--------|
| Diagnostic cost | How many seconds/tokens to test this hypothesis? | 0.30 |
| Likelihood | Error message match + recent changes + known patterns | 0.35 |
| Evidence fit | Does existing evidence support or contradict? | 0.25 |
| Impact | If confirmed, how close does this get us to root cause? | 0.10 |

**Scoring heuristic:**
- Diagnostic cost: grep log (1.0) > exec simple cmd (0.7) > exec build (0.3) > full restart (0.1)
- Likelihood: exact error match (1.0) > partial match (0.6) > generic (0.3) > wild guess (0.1)
- Evidence fit: all evidence supports (1.0) > mostly supports (0.7) > mixed (0.4) > contradicted (0.0)

**Prune at < 0.15. Investigate highest-scoring first.**

## Investigation Protocol

For each hypothesis (in score order):

```
1. Log the hypothesis: record what we're testing and why
2. Run diagnostic_command via exec
3. Interpret output:
   - Matches expectation → evidence_for += [output], score += 0.2
   - Contradicts → evidence_against += [output], score -= 0.3
   - Inconclusive → try alternate diagnostic, reduce score by 0.1
4. If score < 0.2 after investigation → mark "ruled_out"
5. If score > 0.85 → mark "confirmed", set as root_cause candidate
```

### Common Diagnostic Commands (by system)

**picoclaw/pmc:**
```bash
pmc status                    # Service status
journalctl -u pmc -n 50       # Recent logs
grep -r "ERROR" logs/pmc_logs/ # Error grep
cat logs/pmc_logs/latest.log  # Full log
```

**opencli:**
```bash
grep "timeout\|error\|fail" logs/opencli/ -r
git diff HEAD~3 -- adapters/  # Recent adapter changes
opencli <command> 2>&1 | head -50  # Reproduce
```

**general system:**
```bash
df -h                         # Disk space
free -h                       # Memory
ps aux | grep <process>       # Process check
env | grep <KEY>              # Environment variable
ss -tlnp                      # Port usage
```

## Solved Check

Root cause is confirmed when:
1. A hypothesis has score ≥ 0.85 with concrete evidence
2. The fix is identified and can be stated in one sentence
3. (Optional) Fix is applied and symptom no longer reproduces

## Example Session

```
Symptom: "opencli adapter x.com returns 'Timeout waiting for selector .tweet-text'"
System: opencli
Context: {recent_changes: ["updated adapter 3 days ago"], env: "development"}

Step 1 — Generate hypotheses:
  A: "X.com changed their HTML structure → selector .tweet-text no longer exists"
     Diagnostic: opencli browser find --css ".tweet-text" --session debug → check if .tweet-text exists
  B: "Network latency to X.com increased → default timeout too short"
     Diagnostic: curl -w "@curl-format.txt" -o /dev/null -s https://x.com
  C: "Rate limiting → X.com returning 429 or captcha page"
     Diagnostic: opencli browser network --session debug → check response status codes
  D: "OpenCLI adapter bug → selector parsing error in updated code"
     Diagnostic: git diff HEAD~3 adapters/x.com.js | grep selector
  E: "Proxy/VPN issue → requests routed through blocked IP"
     Diagnostic: curl -x $HTTPS_PROXY https://api.ipify.org

Step 1 — Evaluate:
  A: cost=grep (0.7) + exact match 'selector' (1.0) + recent change (0.7) = 0.85
  B: cost=curl (0.6) + partial match 'timeout' (0.6) + generic (0.5) = 0.58
  C: cost=browser (0.4) + partial match (0.5) + generic (0.4) = 0.44
  D: cost=git (0.8) + exact match 'selector' (0.9) + recent change (0.8) = 0.84
  E: cost=curl (0.6) + low match (0.2) + generic (0.2) = 0.31

Step 1 — Select: A (0.85), D (0.84), B (0.58)
Step 2 — Investigate A: exec opencli browser find --css ".tweet-text" --session debug → ".tweet-text NOT FOUND"
         evidence_for A: "selector missing from current DOM"
         score A → 0.95, mark CONFIRMED
Step 3 — ✅ Root cause: X.com renamed .tweet-text to .post-content
         Fix: Update selector in adapter
```

## GoT Mode — multi-hypothesis-parallel-investigate-then-aggregate

Khi nhiều hypotheses parallel xong cần **gộp evidence lại** (Group A), hoặc khi cần **sửa theo vòng validate** (Group C), BFS không cover — cần DAG có merge/loop.

### GoO subgraph (DAG)

*(upstream Python protocol — `bin/goot` không tự chạy vòng validate → fix → revalidate, nên
`ValidateAndImprove` / `GroundTruth` ở đây là phần agent-side, không phải
binary)*

```
Generate(N=5 hypotheses) → Selector(per-system-tag) → branches
                                                                ↓
                          For each branch: Investigate(tools) → Score(evidence_strength)
                                                                            ↓
                                              Aggregate(top_k=2) → ValidateAndImprove(max=2)
                                                                              ↓
                                                                GroundTruth → KeepBestN(1) → DONE
```

### Pseudocode (GoT mode)

> **Upstream Python — minh họa protocol, KHÔNG phải thứ `bin/goot` chạy.** Binary
> đi kèm **không tự chạy vòng validate → fix → revalidate**: `ValidateAndImprove` và `GroundTruth` phải
> do agent-side (Python) thực hiện. Xem `references/got-primitives.md` § The 9 Primitives.

```python
def got_debug(symptom: str, context: dict) -> Thought:
    plan = GraphOfOperations()
    hyps = Generate(n=5, prompt=f"hypotheses for: {symptom}")
    plan.add(hyps)
    # Split by system layer (network/app/code/deps)
    layers = Selector(predicate=lambda h: h.state["system_layer"])
    layers.add_predecessor(hyps)
    plan.add(layers)
    # Investigate each layer in parallel
    branches = []
    for layer in ["network", "app", "code", "deps"]:
        inv = Investigate(tools=layer_tools[layer])
        inv.add_predecessor(layers)
        plan.add(inv)
        sc = Score(metric=evidence_strength)
        sc.add_predecessor(inv)
        plan.add(sc)
        branches.append(sc)
    # Aggregate evidence across layers
    agg = Aggregate(n=top_k, predecessors=branches)
    plan.add(agg)
    # Improve-then-validate loop (max 2 iters)
    plan.add(ValidateAndImprove(max_iter=2, rule=is_root_cause))
    plan.add(GroundTruth(checker=apply_fix_succeeds))
    plan.add(KeepBestN(n=1))
    return controller.run(plan, initial_state={"symptom": symptom, **context})
```

### When to use GoT (not BFS) cho debug

| Trigger phrase | Mode |
|---|---|
| "5 hypothesis cho bug X, parallel investigate rồi gộp evidence" | GoT (Selector+Aggregate) |
| "Sửa config đến khi service healthy" | GoT (ValidateAndImprove loop) |
| "Refactor code + verify tests pass" | GoT (Improve + GroundTruth) |
| "5 hypothesis, investigate tuần tự" | BFS (sequential, depth=5) |
| "Bisect 1 hypothesis" | BFS (single-path) |

### Cost note

GoT mode cho debug tốn hơn BFS (parallel investigations) — chỉ dùng khi:
- ≥4 hypotheses plausibly equal (parallel speedup > overhead)
- Cross-layer evidence aggregation cần thiết
- Loop validate cần thiết (không phải one-shot fix)

See `references/got-primitives.md` §Selector + §Aggregate + §ValidateAndImprove for full contract.

## See also

- `references/tree-of-thoughts.md` — the BFS loop this task type plugs into
- `references/routing.md` — why a "fix until healthy" request routes to GoO, not BFS
- `references/got-primitives.md` — the 9 primitives, and what each one costs
- `references/debugging-root-cause.md` — the domain playbook for root-cause work
- `references/graph-operations.md` — the mechanical fan-out, when the search is worth a binary
