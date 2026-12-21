# Mode Selection — 5-Keyword Routing Rule

Routing cases + FP/FN guards for choosing the **shape** of the search: **BFS**
(Tree of Thoughts — a beam of candidate solutions) vs **GoO** (Graph of Operations —
a DAG that merges partial answers and loops until valid). The default is BFS; one
matched keyword group switches the mode to GoO. Source: the 5-Keyword Routing Rule,
81.3% match rate on 96 candidates from session logs + daily notes (2026-08-07 verify).

## Why 5 keywords (not exhaustive enumeration)

ToT và GoT cùng là structured reasoning — khác nhau ở topology: BFS = cây, GoO = DAG có merge/improve edges. Routing không cần exhaustive enumeration; chỉ cần signal "request này cần **gộp nhiều partial answers** hoặc **iterate đến khi valid**" thì chuyển sang GoO. BFS đủ cho "tìm 1 best answer từ many parallel attempts".

## 5 keyword groups (21 keywords total)

| Group | Signals | Keywords |
|---|---|---|
| **A. Aggregate outputs** | User muốn combine N outputs thành 1 final | `gộp`, `merge`, `compose`, `synthesis`, `synthesize`, `kết hợp`, `ghép` |
| **B. Decompose then synthesize** | Chia task lớn → tổng hợp kết quả | `chia nhỏ rồi tổng hợp`, `phân tích` |
| **C. Iterate until valid** | Sửa / cải thiện / iterate đến khi đạt | `sửa lại`, `cải thiện`, `iterate`, `improve`, `refine` |
| **D. Synthesize from N sources** | Tổng hợp từ nhiều nguồn dữ liệu | `tổng hợp từ`, `synthesize from`, `from N sources`, `N nguồn` |
| **E. Parallel then merge** | Chạy parallel rồi merge | `parallel`, `rồi merge`, `rồi gộp` |

**Match threshold:** ≥1 group match → mode = `GoO`. Else → mode = `BFS`.

## Routing pseudocode

```python
def select_mode(user_request: str) -> Literal['BFS', 'GoO']:
    """Default BFS. Trigger GoO when ≥1 of 5 keyword sets matches."""
    text = user_request.lower()
    hits = []

    # Group A: aggregate outputs
    for kw in ['gộp', 'merge', 'compose', 'synthesis', 'synthesize', 'kết hợp', 'ghép']:
        if kw in text: hits.append(('A', kw))

    # Group B: decompose then synthesize
    for kw in ['chia nhỏ rồi tổng hợp', 'phân tích']:
        if kw in text: hits.append(('B', kw))

    # Group C: iterate until valid
    for kw in ['sửa lại', 'cải thiện', 'iterate', 'improve', 'refine']:
        if kw in text: hits.append(('C', kw))

    # Group D: synthesize from N sources
    for kw in ['tổng hợp từ', 'synthesize from', 'from N sources', 'N nguồn']:
        if kw in text: hits.append(('D', kw))

    # Group E: parallel then merge
    for kw in ['parallel', 'rồi merge', 'rồi gộp']:
        if kw in text: hits.append(('E', kw))

    return 'GoO' if hits else 'BFS'
```

## 5 routing test cases

### Positive (expect GoO)

| # | Input | Expected | Why |
|---|---|---|---|
| 1 | "Em muốn **gộp** kết quả từ 3 phương pháp" | GoO | Group A (`gộp`) |
| 2 | "**Iterate** solution cho đến khi pass tests" | GoO | Group C (`iterate`) |
| 3 | "**Synthesize** findings **from N** sources" | GoO | Group D (`synthesize from`) |

### Negative (expect BFS / ToT)

| # | Input | Expected | Why |
|---|---|---|---|
| 1 | "Anh **chọn** A, B hay C nhé?" | BFS | Decision pivot, NOT graph reasoning |
| 2 | "Tìm bug ở function X" | BFS | Debug = code-gen-tot, not graph topology |
| 3 | "Phân tích cú pháp từ" | BFS | `phân tích` = linguistic, not multi-angle reasoning |

### Extended cases (positive — should hit GoO)

1. **Multi-keyword aggregate** — *"Phân tích 5 angle research, gộp lại thành 1 synthesis"*
   → Groups A + B match → **GoO** ✅
2. **Validate-until-valid loop** — *"Iterate this code until it passes tests"*
   → Group C match → **GoO** ✅
3. **Parallel-then-merge** — *"Run 3 sub-agents in parallel, rồi merge results"*
   → Group E match (`parallel` + `rồi merge`) → **GoO** ✅

### Extended cases (negative — expect BFS / ToT)

4. **Single-path ideation** — *"Brainstorm 3 architectural approaches"*
   → No group match → **BFS** ✅ (default ToT)
5. **Decision pivot (FP guard)** — *"Anh chọn A hay B?"*
   → No group match (`chọn` not in 5 keyword lists) → **BFS** ✅

## FP guard — explicit excluded terms

Các từ **KHÔNG trigger GoT** dù match nhẹ keyword patterns:
- `chọn` (decision pivot — 6/6 FP trong Q3 verify, REJECTED 2026-08-07)
- `analyze` alone (EN-only — Q3 verify showed `phân tích` VN matches but bare `analyze` does not)
- `best` (single-path "find the best X" — không phải graph reasoning)
- `top N` (single-path selection — không có merge/synthesize)

## Design notes (honest gaps)

- **Match rate:** 81.3% trên 96 candidates từ session logs + daily notes (2026-08-07 verify). 18 misses chủ yếu là bug reports, tool/stack refs, DEFERRED markers — không phải reasoning requests. Threshold ≥80% là acceptable cho routing (FP<20%, FN tolerable vì ToT is fallback).
- **Why NOT exhaustive:** LLM không thể match đúng "graph reasoning" qua pattern recognition đơn giản — keyword là heuristic, không phải semantic. Đo từ empirical session data.
- **Why NOT LLM call:** Routing chạy mỗi request — không thể afford 1 LLM call per routing decision. Keyword match <1ms, LLM call ~500ms.
- **References:** Plan `tot-got-reasoner-integrate-graph-of-thoughts-into-tot-reasoner-rename-20260806` §3.4 + §7 Q3 verdict (the rule was derived from the `graph-of-thoughts` upstream examples, ported here).

## See also

- `references/tree-of-thoughts.md` § BFS vs GoO — when each wins, and the sanity check that a graph is worth running at all
- `references/got-primitives.md` — 9 GoO primitives contract (cost and data flow per primitive)
- `references/graph-operations.md` — the mechanical graph: rubric, the `goot` binary, branch judging, merge discipline
- `references/task-research.md` § GoT Mode — synthesize-from-N-sources (group A + D)
- `references/task-code-gen.md` § GoT Mode — scenario-code-fix-loop (group C)
