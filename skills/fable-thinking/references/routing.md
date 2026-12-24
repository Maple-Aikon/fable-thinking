# Mode Selection — 5-Keyword Routing Rule

Routing cases + FP/FN guards for choosing the **shape** of the search: **BFS**
(Tree of Thoughts — a beam of candidate solutions) vs **GoO** (Graph of Operations —
a DAG that merges partial answers and repairs weaknesses across levels). The default
is BFS; one matched keyword group switches the mode to GoO. Source: the 5-Keyword
Routing Rule — the rule passes its own 11 test cases (measured, see below); the
81.3% match rate over 96 candidates is the historical measurement it is, taken
2026-08-07 from session logs + daily notes (that dataset is not in the repo, so it
cannot be re-measured here).

## Why 5 keywords (not exhaustive enumeration)

ToT và GoT cùng là structured reasoning — khác nhau ở topology: BFS = cây, GoO = DAG có merge/improve edges. Routing không cần exhaustive enumeration; chỉ cần signal "request này cần **gộp nhiều partial answers** hoặc **iterate đến khi valid**" thì chuyển sang GoO. BFS đủ cho "tìm 1 best answer từ many parallel attempts".

## 5 keyword groups (21 keywords total)

| Group | Signals | Keywords |
|---|---|---|
| **A. Aggregate outputs** | User muốn combine N outputs thành 1 final | `gộp`, `merge`, `compose`, `synthesis`, `synthesize`, `kết hợp`, `ghép` |
| **B. Decompose then synthesize** | Chia task lớn → tổng hợp kết quả | `chia nhỏ rồi tổng hợp`, `phân tích rồi tổng hợp` |
| **C. Iterate until valid** | Sửa / cải thiện / iterate đến khi đạt | `sửa lại`, `cải thiện`, `iterate`, `improve`, `refine` |
| **D. Synthesize from N sources** | Tổng hợp từ nhiều nguồn dữ liệu | `tổng hợp từ`, `synthesize from`, `from N sources`, `N nguồn` |
| **E. Parallel then merge** | Chạy parallel rồi merge | `parallel`, `rồi merge`, `rồi gộp` |

**Match threshold:** ≥1 group match → mode = `GoO`. Else → mode = `BFS`.

## Routing pseudocode

```python
def keyword_matches(kw: str, text: str) -> bool:
    """Does the keyword occur in the lowercased text?

    Two rules, both learned the hard way:

    1. The keyword is lowercased like the text. A keyword holding a capital
       could never match a lowercased text.
    2. A keyword may hold the placeholder `N` — "from N sources" means
       "from several sources", so it matches "from 3 sources". The `N` is
       replaced by a number pattern before the keyword is escaped.

    A keyword without the placeholder stays a plain substring test.
    """
    parts = kw.lower().split(' ')
    if 'n' not in parts:
        return kw.lower() in text
    rendered = [r'\d+' if p == 'n' else re.escape(p) for p in parts]
    return re.search(r'\b' + ' '.join(rendered) + r'\b', text) is not None


def select_mode(user_request: str) -> Literal['BFS', 'GoO']:
    """Default BFS. Trigger GoO when ≥1 of 5 keyword sets matches."""
    text = user_request.lower()
    hits = []

    # Group A: aggregate outputs
    for kw in ['gộp', 'merge', 'compose', 'synthesis', 'synthesize', 'kết hợp', 'ghép']:
        if keyword_matches(kw, text): hits.append(('A', kw))

    # Group B: decompose then synthesize
    for kw in ['chia nhỏ rồi tổng hợp', 'phân tích rồi tổng hợp']:
        if keyword_matches(kw, text): hits.append(('B', kw))

    # Group C: iterate until valid
    for kw in ['sửa lại', 'cải thiện', 'iterate', 'improve', 'refine']:
        if keyword_matches(kw, text): hits.append(('C', kw))

    # Group D: synthesize from N sources
    for kw in ['tổng hợp từ', 'synthesize from', 'from N sources', 'N nguồn']:
        if keyword_matches(kw, text): hits.append(('D', kw))

    # Group E: parallel then merge
    for kw in ['parallel', 'rồi merge', 'rồi gộp']:
        if keyword_matches(kw, text): hits.append(('E', kw))

    return 'GoO' if hits else 'BFS'
```

The executable copy of this rule, with the labelled cases it is checked
against, is `evals/routing/run_routing_eval.py`. Run it after changing any
keyword list: it also reports which keywords no case exercises, because a
keyword nobody exercises is a keyword that might be dead.

## 11 routing test cases

### Positive (expect GoO)

| # | Input | Expected | Why |
|---|---|---|---|
| 1 | "Em muốn **gộp** kết quả từ 3 phương pháp" | GoO | Group A (`gộp`) |
| 2 | "**Iterate** solution cho đến khi pass tests" | GoO | Group C (`iterate`) |
| 3 | "**Synthesize** findings **from N** sources" | GoO | Group A (`synthesize`) — xem § Measured result |

### Negative (expect BFS / ToT)

| # | Input | Expected | Why |
|---|---|---|---|
| 1 | "Anh **chọn** A, B hay C nhé?" | BFS | Decision pivot, NOT graph reasoning |
| 2 | "Tìm bug ở function X" | BFS | Debug = code-gen-tot, not graph topology |
| 3 | "Phân tích cú pháp từ" | BFS | bare `phân tích` = linguistic, không phải multi-angle reasoning — Group B giờ cần cả mảnh "rồi tổng hợp" |

### Extended cases (positive — should hit GoO)

1. **Multi-keyword aggregate** — *"Phân tích 5 angle research, gộp lại thành 1 synthesis"*
   → Group A match (`gộp` + `synthesis`) → **GoO** ✅
2. **Request that wants iteration** — *"Iterate this code until it passes tests"*
   → Group C match (`iterate`) → **GoO** ✅
3. **Parallel-then-merge** — *"Run 3 sub-agents in parallel, rồi merge results"*
   → Group E match (`parallel` + `rồi merge`) → **GoO** ✅

### Extended cases (negative — expect BFS / ToT)

4. **Single-path ideation** — *"Brainstorm 3 architectural approaches"*
   → No group match → **BFS** ✅ (default ToT)
5. **Decision pivot (FP guard)** — *"Anh chọn A hay B?"*
   → No group match (`chọn` not in 5 keyword lists) → **BFS** ✅

## Measured result — 11/11 pass

Chạy rule **đúng như pseudocode viết ở trên** (`text = request.lower()`, `if kw in
text`) trên cả 11 test case: **11/11 pass**. Bảng dưới liệt kê **group nào match**
chứ không chỉ đếm — một con số tổng không tiết lộ được keyword nào đã chết.

| # | Input | Expected | Matched group (keyword) | Result |
|---|---|---|---|---|
| P1 | "Em muốn gộp kết quả từ 3 phương pháp" | GoO | A (`gộp`) | ✅ |
| P2 | "Iterate solution cho đến khi pass tests" | GoO | C (`iterate`) | ✅ |
| P3 | "Synthesize findings from N sources" | GoO | A (`synthesize`) + D (`from N sources`) | ✅ |
| D1 | "Tổng hợp findings from 3 sources cho báo cáo" | GoO | D (`from N sources`) | ✅ |
| D2 | "Tổng hợp từ 5 nguồn dữ liệu khác nhau" | GoO | D (`N nguồn`) | ✅ |
| N1 | "Anh chọn A, B hay C nhé?" | BFS | — | ✅ |
| N2 | "Tìm bug ở function X" | BFS | — | ✅ |
| N3 | "Phân tích cú pháp từ" | BFS | — (không còn hit Group B) | ✅ |
| E1 | "Phân tích 5 angle research, gộp lại thành 1 synthesis" | GoO | A (`gộp`, `synthesis`) | ✅ |
| E2 | "Iterate this code until it passes tests" | GoO | C (`iterate`) | ✅ |
| E3 | "Run 3 sub-agents in parallel, rồi merge results" | GoO | A (`merge`) + E (`parallel`, `rồi merge`) | ✅ |
| E4 | "Brainstorm 3 architectural approaches" | BFS | — | ✅ |
| E5 | "Anh chọn A hay B?" | BFS | — | ✅ |

**Trước khi sửa:** rule cũ (Group B có keyword bare `phân tích`) cho **10/11** —
N3 (*"Phân tích cú pháp từ"*) hit Group B `phân tích` và bị route sang GoO, sai.

**Bộ case đầy đủ:** `evals/routing/cases.jsonl` (27 case: 19 dương, 8 âm) — chạy
`python3 evals/routing/run_routing_eval.py`.

**Vì sao `phân tích rồi tổng hợp` chứ không phải `phân tích ... rồi tổng hợp`:**
matcher là substring thuần (`if kw in text`), nên `...` là **chữ thật** — một
keyword có `...` **không bao giờ** match được request nào, và biến Group B thành
dead group. Cái đó cũng cho 11/11 nhưng là **false pass**: keyword không bao giờ
chạy. Keyword mới **có** chạy — *"Phân tích rồi tổng hợp thành 1 kết luận"* →
Group B (`phân tích rồi tổng hợp`) ✅.

**Lưu ý:** `chia nhỏ rồi tổng hợp` và `phân tích rồi tổng hợp` đều là **cụm liền**,
nên request phải viết liền mới match. Group B không fire trên 11 case nào ở trên
— đó là **đúng**: không case nào là một request "chia nhỏ rồi tổng hợp" thuần.

**Đã sửa (2026-12-24):** matcher trước đây lowercase **text** nhưng **không**
lowercase **keyword** — nên 2 keyword của Group D chứa chữ hoa (`from N sources`,
`N nguồn`) **không bao giờ** match được text đã lowercase. Nhưng chỉ lowercase
keyword là **chưa đủ**: `N` trong `from N sources` và `N nguồn` là **placeholder** cho
một số đếm, và một request thật viết `from 3 sources`, không viết `from n sources`.
Nên matcher giờ (1) lowercase keyword và (2) thay placeholder `N` bằng pattern số
(`\d+`) trước khi escape.

Hệ quả trực tiếp: **P3 route qua Group D** (`from N sources`), không phải Group A
(`synthesize`) như trước — "Why" cell cũ sai cả group lẫn keyword, nay đúng.

Bộ case có nhãn: `evals/routing/cases.jsonl` — **27/27 pass**, và mọi keyword trong
5 nhóm đều được ít nhất một case chạm tới (harness báo cáo keyword nào không có case
nào, để một nhóm chết không thể quay lại mà không có test đỏ).

**Đo lại được không?** Con số **81.3 %** vẫn **không tái kiểm chứng được** — dataset
96 candidates nằm ngoài repo. Thay đổi matcher đổi hành vi routing, nên con số đó
giờ chỉ còn là **lịch sử một lần đo** trên matcher cũ, không phải thông số hiện hành.

## FP guard — explicit excluded terms

Các từ **KHÔNG trigger GoT** dù match nhẹ keyword patterns:
- `chọn` (decision pivot — 6/6 FP trong Q3 verify, REJECTED 2026-08-07)
- `analyze` alone (EN-only — Q3 verify showed `phân tích` VN matches but bare `analyze` does not)
- bare `phân tích` (đã sửa 2026-12-23 — "analyse" là nghĩa rộng, fire lên request ngôn ngữ/analytic không phải multi-angle. Group B giờ đòi cả mảnh "rồi tổng hợp")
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
