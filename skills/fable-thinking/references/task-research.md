# research-tot — Task Reference

## State Schema

```
{
  query: string,                    // Main research question
  sub_questions: string[],          // Broken-down questions
  angles_explored: [{               // Each explored angle
    angle: string,
    sources: [{url, title, excerpt, confidence: 0-1, traap_score: 0-5}],
    key_insight: string
  }],
  gaps: string[],                   // Unanswered questions
  synthesis: string|null            // Final answer when complete
}
```

## Generate Strategies

Produce N_GENERATE research angles. Each angle is a distinct lens on the problem:

**Angle types:**
- **Comparative**: "How does X compare to Y in terms of Z?"
- **Historical**: "How has X evolved over the last N years?"
- **Technical**: "What is the internal architecture of X?"
- **Community**: "What do practitioners say about X on GitHub/HN/Reddit?"
- **Counter**: "What are the strongest arguments against X?"
- **Practical**: "How would I implement X in my specific environment?"

**Generation rules:**
- Each angle must be mutually exclusive enough to justify a separate search
- Prefer angles that fill known `gaps`
- Avoid angles already explored

## Evaluate Rubric

| Criterion | Method | Weight |
|-----------|--------|--------|
| Gap-filling potential | Does this address an unanswered gap? | 0.30 |
| Source availability | Quick web_search count=3 preview to gauge result quality | 0.30 |
| Uniqueness | Different from already-explored angles (cosine or keyword) | 0.25 |
| Actionability | Can findings be turned into concrete recommendations? | 0.15 |

**Score = weighted sum. Thoughts < 0.25 are pruned.**

### Quick Source Quality Gauge

When previewing a search angle with `web_search`:
- ≥2 results from .edu/.gov/arxiv → score 0.9+
- ≥1 official docs or reputable tech blog → 0.7
- Only forums/Reddit/Medium → 0.4
- No relevant results → 0.1

## Research Execution

For each selected angle:
```
1. web_search(query=angle, count=5, range=appropriate_time_range)
2. ctx_fetch_and_index top 2-3 most promising URLs
3. Extract: key facts, quotes, contradictions
4. Assign TRAAP score per source
5. Store in state.findings
```

For synthesis across all angles:
```
1. Cross-validation: fact X appears in ≥2 independent sources → high confidence
2. Contradiction flagging: source A says X, source B says Y — note both
3. For complex synthesis with ≥4 angles of conflicting info, use a sub-agent or a
   child task as the synthesizer (any mechanism your runtime grants — the point is
   that the merge happens outside the gathering loop)
4. Generate final answer with confidence levels + citations
```

## Solved Check

ALL must pass:
1. `gaps` is empty (all sub-questions have answers)
2. At least 2 high-confidence sources per major claim
3. Synthesis includes: key findings, confidence levels, citations, counter-arguments
4. (Optional) User confirms satisfaction

## Cross-Reference
- If a specific angle requires a deep dive into a single topic (beyond what a quick search can provide), switch to the linear deep-dive mode in `references/research-taste.md`. This ToT task is for multi-angle exploration and comparison; a linear deep dive is for one question all the way down.
- For simple research with a single clear question, prefer the linear deep dive directly — BFS overkill is wasteful.

## Example Session

```
Query: "Should I use LiteLLM proxy or build a custom proxy for my LLM setup?"

Step 1 — Generate angles:
  A: "LiteLLM performance benchmarks vs custom nginx/envoy proxy"
  B: "LiteLLM feature comparison: routing, load balancing, fallbacks"
  C: "Community feedback: LiteLLM pain points from GitHub issues"
  D: "Custom proxy architecture: what I'd need to build (PicoClaw context)"

Step 1 — Evaluate:
  A: gap=yes (0.3) + preview=2 official+1 blog (0.27) + unique=yes (0.25) + actionable=yes (0.15) = 0.97
  B: gap=yes (0.3) + preview=1 official doc (0.2) + unique=yes (0.25) + actionable=yes (0.15) = 0.90
  C: gap=yes (0.3) + preview=5 GitHub issues (0.15) + unique=yes (0.25) + actionable=partial (0.1) = 0.80
  D: gap=yes (0.3) + preview=0 (0.05) + unique=yes (0.2) + actionable=medium (0.08) = 0.63

Step 1 — Select: A, B, C (beam=3)
... (execute searches)
Step 4 — Synthesis complete
```

## GoT Mode — synthesize-from-N-sources

Khi user yêu cầu **tổng hợp từ N nguồn / gộp findings / synthesis / compose** (Group A + D keywords), BFS không gộp được partial answers — cần Aggregate.

### GoO subgraph (DAG)

```
sub_questions = [q1, q2, q3]
For each qi:
    Generate(angle_i) → Score(source_quality) → Selector(unique_only)
                                              ↓
                                        Aggregate(N=top_k) → Score(cross_validate)
                                                              ↓
                                                    KeepBestN(1, summary) → DONE
```

### Pseudocode (GoT mode)

```python
def got_synthesize(query: str, sub_questions: list[str]) -> Thought:
    plan = GraphOfOperations()
    branches = []
    for i, q in enumerate(sub_questions):
        gen = Generate(n=3, prompt=f"research angle for {q}")
        score = Score(metric=traap_total)
        sel = Selector(predicate=lambda s: s.unique_within_batch)
        sel.add_predecessor(score)
        gen.add_predecessor(plan.root)
        plan.add(gen, score, sel)
        branches.append(sel)
    agg = Aggregate(n=top_k, predecessors=branches)
    plan.add(agg)
    plan.add(Score(metric=cross_validation))
    plan.add(KeepBestN(n=1))
    return controller.run(plan, initial_state={"query": query})
```

### When to use GoT (not BFS) cho research

| Trigger phrase | Mode |
|---|---|
| "Phân tích 5 angle research, gộp lại" | GoT (decompose+synth) |
| "Synthesize from N sources" | GoT (parallel+merge) |
| "Tổng hợp từ 3 articles → 1 brief" | GoT (Aggregate) |
| "Investigate single topic deeply" | BFS (one angle, depth=3) |
| "Compare 2 alternatives" | BFS (beam=2) |

See `references/got-primitives.md` §Aggregate + §Selector for full contract.

## See also

- `references/tree-of-thoughts.md` — the BFS loop this task type plugs into
- `references/routing.md` — why a "synthesize from N sources" request routes to GoO, not BFS
- `references/got-primitives.md` — the 9 primitives, and what each one costs
- `references/research-taste.md` — the domain playbook for research work
- `references/graph-operations.md` — the mechanical fan-out, when the search is worth a binary
