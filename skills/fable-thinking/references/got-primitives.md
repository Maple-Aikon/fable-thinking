# 9 GoT Primitives — Contract

The operation vocabulary of the Graph-of-Operations mode: nine primitives covering
fan-out, scoring, merge, validation, improvement and ground-truth — the four things a
plain beam of candidate solutions cannot do. Extracted from
`sources/graph-of-thoughts/graph_of_thoughts/operations/operations.py`.

Source: `sources/graph-of-thoughts/graph_of_thoughts/operations/__init__.py` (lines 1-14) + `operations.py` (lines 154-900). Paper: arXiv 2308.09687 (Besta et al., AAAI'24).

Each primitive extends `Operation` (lines 38-152 of operations.py). All primitives share:
- `predecessors: List[Operation]` — DAG edges in
- `successors: List[Operation]` — DAG edges out
- `executed: bool` — controller checks `can_be_executed()` = all predecessors done
- `execute(lm, prompter, parser, **kwargs)` — main entry, asserts predecessors done

## The 9 Primitives

> **Bundled binary vs upstream.** Bảng dưới là contract của **upstream GoO**
> (`graph-of-thoughts`). Binary đi kèm (`bin/goot`) implement **5 / 9**:
> `Generate`, `Score`, `Aggregate`, `KeepBestN` (prune) và `Improve`
> (`ENHANCE` — một child giữ route của parent và **repair weakness** đã biết).
> Bốn primitive còn lại — **`KeepValid`**, **`Selector`**, **`ValidateAndImprove`**,
> **`GroundTruth`** — **binary không tự lặp validate → fix → revalidate**, nên phải do Python /
> agent-side thực hiện: không có validate → fail → improve → revalidate cycle
> nào chạy bên trong `bin/goot`. (Binary **có** retry: `src/llm.rs` retry lỗi
> transport/http-5xx, `src/engine.rs` retry để đa dạng hóa — nhưng đó không phải
> validate loop.)

| # | Primitive | Signature | Inputs | Outputs | When to use |
|---|---|---|---|---|---|
| 1 | **Generate** | `Generate(num_branches_prompt=1, num_branches_response=1)` | Predecessor thoughts (or initial state) | N new thoughts | Start of reasoning, fan-out |
| 2 | **Score** | `Score(num_samples=1, combined_scoring=False, scoring_function=None)` | Predecessor thoughts | Thoughts with `.score` field | Heuristic scoring, ranking |
| 3 | **Aggregate** | `Aggregate(num_responses=1)` | N predecessor thoughts | 1 merged thought | Combine partial answers (group A keyword) |
| 4 | **KeepBestN** | `KeepBestN(n, higher_is_better=True)` | Scored thoughts | Top-N thoughts | Pruning to top candidates |
| 5 | **KeepValid** | `KeepValid()` | Thoughts (after ValidateAndImprove) | Only thoughts where validate_function=True | Filter invalid thoughts |
| 6 | **Selector** | `Selector(selector_fn)` | Predecessor thoughts | Thoughts selected by fn | Custom filtering (e.g. by state key) |
| 7 | **ValidateAndImprove** | `ValidateAndImprove(num_samples=1, improve=True, num_tries=3, validate_function=None)` | Predecessor thoughts | Thoughts where validate_fn returns True; failed ones get LLM-improved up to `num_tries` | Self-correcting loops (group C keyword) |
| 8 | **Improve** | `Improve()` | Predecessor thoughts | Thoughts improved by LM (no validation) | Improve without constraint |
| 9 | **GroundTruth** | `GroundTruth(ground_truth_evaluator)` | Final thoughts | Bool — solved or not | Terminal check, halt controller |

## Cost & data flow

- **Generate** = expensive (LM call, num_branches_response × num_branches_prompt responses)
- **Score** = expensive if no `scoring_function` (LM-based scoring); cheap if deterministic (e.g. `num_errors`)
- **Aggregate** = expensive (LM call to merge N → 1)
- **KeepBestN / KeepValid / Selector** = zero-cost (pure filter, no LM)
- **ValidateAndImprove** = expensive (LM loop, up to `num_tries` calls per failed thought)
- **Improve** = expensive (LM call per thought)
- **GroundTruth** = zero-cost (Python eval)

Rule of thumb: minimize Generate/Aggregate/ValidateAndImprove count; use Score + KeepBestN as cheap pruning.

## Example 1 — sorting_032 (code-gen GoO)

From `sources/graph-of-thoughts/examples/sorting/sorting_032.py` (lines 563-595). Sort a list of 32 numbers. Builds partitions, sorts each, then aggregates.

```python
def got() -> operations.GraphOfOperations:
    operations_graph = operations.GraphOfOperations()

    # Generate 1 plan = split input into 2 sub-lists
    plans = operations.Generate(1, 1)
    operations_graph.append_operation(plans)

    # For each sub-list: select by "part" key, generate sort attempts, score, keep best
    for i in range(1, 3):
        list_id = f"List {i}"
        sub_list = operations.Selector(
            lambda thoughts, list_id=list_id: [
                t for t in thoughts if t.state["part"] == list_id
            ]
        )
        sub_list.add_predecessor(plans)
        operations_graph.add_operation(sub_list)

        sort_sub_list = operations.Generate(1, 5)         # 5 sort attempts
        sort_sub_list.add_predecessor(sub_list)
        operations_graph.add_operation(sort_sub_list)

        score_sub_list = operations.Score(1, False, utils.num_errors)
        score_sub_list.add_predecessor(sort_sub_list)
        operations_graph.add_operation(score_sub_list)

        keep_best_sub_list = operations.KeepBestN(1, False)
        keep_best_sub_list.add_predecessor(score_sub_list)
        operations_graph.add_operation(keep_best_sub_list)

    # Aggregate the 2 sorted sub-lists
    final_aggregate = operations.Aggregate(10)
    operations_graph.append_operation(final_aggregate)
    operations_graph.append_operation(operations.Score(1, False, utils.num_errors))
    operations_graph.append_operation(operations.KeepBestN(1, False))

    operations_graph.append_operation(operations.Generate(1, 10))   # improve further
    operations_graph.append_operation(operations.Score(1, False, utils.num_errors))
    keep_final_best = operations.KeepBestN(1, False)
    operations_graph.append_operation(keep_final_best)
    operations_graph.append_operation(operations.GroundTruth(utils.test_sorting))

    return operations_graph
```

**Primitives used:** Generate (×4), Selector (×2), Score (×4), KeepBestN (×4), Aggregate (×1), GroundTruth (×1) = **6/9** primitives. Missing: ValidateAndImprove, Improve, KeepValid.

## Example 2 — keyword_counting (debug-style GoO)

From `sources/graph-of-thoughts/examples/keyword_counting/keyword_counting.py` (lines 1167-1200). Aggregate country mentions in text passages.

```python
for i in range(0, len(sub_paragraphs), 2):
    aggregate = operations.Aggregate(3)                        # merge 2 sub-paragraphs
    aggregate.add_predecessor(sub_paragraphs[i])
    aggregate.add_predecessor(sub_paragraphs[i + 1])
    operations_graph.add_operation(aggregate)

    val_im_aggregate = operations.ValidateAndImprove(         # SELF-CORRECT LOOP
        1, True, 3, valid_aggregation
    )
    val_im_aggregate.add_predecessor(aggregate)
    operations_graph.add_operation(val_im_aggregate)

    score_aggregate = operations.Score(
        1, False, partial(num_errors, all_potential_countries)
    )
    score_aggregate.add_predecessor(val_im_aggregate)
    operations_graph.add_operation(score_aggregate)

    keep_best_aggregate = operations.KeepBestN(1, False)
    keep_best_aggregate.add_predecessor(score_aggregate)
    operations_graph.add_operation(keep_best_aggregate)
    new_sub_paragraphs.append(keep_best_aggregate)

operations_graph.append_operation(operations.GroundTruth(test_keyword_counting))
```

**Primitives used:** Aggregate, ValidateAndImprove (×3), Score, KeepBestN, GroundTruth = **5/9** primitives. Note `valid_aggregation` (lines 58-79 of same file) checks if `aggr1[country] + aggr2[country] == current[country]` for all countries — pure Python, no LM.

## Example 3 — scenario-code-fix-loop (self-written, covers ValidateAndImprove + KeepValid + Improve combo)

Snippet for fixing buggy code via loop. Demonstrates 3 primitives not covered by Examples 1-2.

```python
def got_fix_code_loop(buggy_code: str, validator_fn: Callable[[Dict], bool]) -> GraphOfOperations:
    """Fix-until-valid loop using ValidateAndImprove + KeepValid + Improve."""
    g = operations.GraphOfOperations()

    # Step 1: Generate N candidate fixes
    gen = operations.Generate(num_branches_prompt=1, num_branches_response=5)
    g.append_operation(gen)

    # Step 2: Validate each, improve failed ones (LM loop, up to 3 tries)
    val_imp = operations.ValidateAndImprove(
        num_samples=1, improve=True, num_tries=3, validate_function=validator_fn
    )
    val_imp.add_predecessor(gen)
    g.append_operation(val_imp)

    # Step 3: Keep only valid (filter out still-broken after 3 tries)
    keep_valid = operations.KeepValid()
    keep_valid.add_predecessor(val_imp)
    g.append_operation(keep_valid)

    # Step 4: Score by metric (e.g. test pass count, or aesthetic)
    score = operations.Score(num_samples=1, combined_scoring=False, scoring_function=test_pass_rate)
    score.add_predecessor(keep_valid)
    g.append_operation(score)

    # Step 5: Keep best 1 + Improve it further (LM refine)
    keep_best = operations.KeepBestN(n=1, higher_is_better=True)
    keep_best.add_predecessor(score)
    g.append_operation(keep_best)

    improve_final = operations.Improve()
    improve_final.add_predecessor(keep_best)
    g.append_operation(improve_final)

    # Step 6: Terminal check
    g.append_operation(operations.GroundTruth(validator_fn))

    return g
```

**Primitives used:** Generate, ValidateAndImprove, KeepValid, Score, KeepBestN, Improve, GroundTruth = **7/9**. Combined with Examples 1+2, this snippet covers **9/9 primitives** across 3 examples (full coverage).

## Coverage matrix — 3 task types × 9 primitives

| Primitive | code-gen (sort) | research (keyword_counting) | debug (fix-code-loop) |
|---|---|---|---|
| Generate | ✓ (×4) | ✓ | ✓ |
| Score | ✓ (×4) | ✓ | ✓ |
| Aggregate | ✓ | ✓ | — |
| KeepBestN | ✓ (×4) | ✓ | ✓ |
| KeepValid | — | — | ✓ |
| Selector | ✓ (×2) | — | — |
| ValidateAndImprove | — | ✓ (×3) | ✓ |
| Improve | — | — | ✓ |
| GroundTruth | ✓ | ✓ | ✓ |
| **Coverage** | 6/9 | 5/9 | 7/9 |

**Combined: 9/9 across 3 examples.** Trade-off: 3 examples × ~120 LoC code vs 1 monolithic example. Trade-off accepted per Q4 verdict (2026-08-07): 3 task types × 9 primitives needs ≥3 examples for full coverage.

## See also

- `references/tree-of-thoughts.md` § Algorithm: Graph of Operations (GoO mode) — when to trigger GoO, and the sanity check that a graph is worth running
- `references/routing.md` — the 5-Keyword Routing Rule that selects the mode (BFS vs GoO)
- `references/graph-operations.md` — the mechanical graph and the `goot` binary that runs it
- `references/task-code-gen.md`, `references/task-research.md`, `references/task-debug.md` — the three task types this contract serves
- `goot score-thoughts --task-type <type> < batch.json` — deterministic scorer, no LLM call
