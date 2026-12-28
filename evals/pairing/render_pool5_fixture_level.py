#!/usr/bin/env python3
"""Add the fixture-level inference layer to the pool-five conclusion.

Motivation (advisor review, 28/12, BEFORE the batch finished):

    Each arm has 24 cells, but only 8 fixtures are independent. The
    three repeats of a fixture are repeats of the SAME case, so pooling
    them into n = 24 is pseudo-replication: it inflates n and makes the
    confidence interval look tighter than the evidence allows.

    So the inference unit is the FIXTURE. Within a fixture the repeats
    are averaged first (they estimate the noise inside one case), and
    the paired difference of the two arms is taken per fixture. That
    gives n = 8 pairs, and the sign test on 8 pairs can only reach
    p = 0.0078 at best (8/8 in one direction) — which is exactly what
    "a large effect, consistent across fixtures" means.

    The cell-level result (n = 24) is kept and reported next to it, but
    the fixture-level result is the one a conclusion is read from.

Nothing here changes the pre-registered hypotheses (H1/H2/H3), the set
of 9 comparisons, or the Holm correction: it adds the missing unit of
analysis. The reading rules of §3.2f.12.0 already said "a decision is
made from direction + CI + consistency across fixtures, not from p
alone" — this script makes that unit explicit instead of leaving it as
a prose intention.
"""
from __future__ import annotations

import json
import os
import sys
import hashlib
from collections import defaultdict

sys.path.insert(0, "/home/maple/repos/fable-thinking/evals/pairing")
from analyze_pool5 import cell_utility, dedupe, holm, load, mean_ci, sign_test_p  # noqa: E402

PAIRS = [
    ("w2_vs_w4_obj", "w2-obj", "w4-obj"),
    ("w3_vs_w4_obj", "w3-obj", "w4-obj"),
    ("w2_vs_w3_obj", "w2-obj", "w3-obj"),
    ("w2_vs_w4_noobj", "w2-noobj", "w4-noobj"),
    ("w3_vs_w4_noobj", "w3-noobj", "w4-noobj"),
    ("w2_vs_w3_noobj", "w2-noobj", "w3-noobj"),
    ("obj_vs_noobj_w2", "w2-noobj", "w2-obj"),
    ("obj_vs_noobj_w3", "w3-noobj", "w3-obj"),
    ("obj_vs_noobj_w4", "w4-noobj", "w4-obj"),
]
ALPHA = 0.05


def fmt(value, digits=2):
    if value is None:
        return "—"
    return ("{:." + str(digits) + "f}").format(value)


def p_text(value):
    if value is None:
        return "—"
    if value < 0.0001:
        return "< 0,0001"
    return ("{:.4f}").format(value).replace(".", ",")


def fixture_level_diffs(rows, arm_a, arm_b):
    """One paired difference per FIXTURE.

    Repeats of one fixture are averaged inside the fixture first: they
    are repeats of the same case, so they estimate the within-case
    noise, not more independent cases. A fixture enters the test only
    when both arms carry a measurement in it.
    """
    per_fixture = defaultdict(lambda: defaultdict(list))
    for row in rows:
        utility = cell_utility(row)
        if utility is None:
            continue
        fixture = row.get("fixture")
        per_fixture[fixture][row.get("arm")].append(utility)

    diffs = []
    detail = {}
    for fixture, arms in sorted(per_fixture.items(), key=lambda kv: str(kv[0])):
        if arm_a not in arms or arm_b not in arms:
            continue
        mean_a = sum(arms[arm_a]) / float(len(arms[arm_a]))
        mean_b = sum(arms[arm_b]) / float(len(arms[arm_b]))
        diff = mean_a - mean_b
        diffs.append(diff)
        detail[fixture] = {
            "a": mean_a, "b": mean_b, "diff": diff,
            "n_a": len(arms[arm_a]), "n_b": len(arms[arm_b]),
        }
    return diffs, detail


def main(raw_path):
    rows, dupes = dedupe(load(raw_path))
    n_fixtures_total = len({r.get("fixture") for r in rows})
    n_measured = sum(1 for r in rows if cell_utility(r) is not None)
    raw_sha = hashlib.sha256(open(raw_path, "rb").read()).hexdigest()

    print("<!-- pool5-fixture-level: raw={} sha256={} cells={} fixtures={} dupes={} -->".format(
        os.path.basename(raw_path), raw_sha, n_measured, n_fixtures_total, dupes))
    print()
    print("#### Tầng suy luận theo fixture (n = {}) — đơn vị độc lập thật sự\n".format(
        n_fixtures_total))
    print("Mỗi arm có 24 cell, nhưng chỉ có **{} fixture độc lập**; ba repeat của một fixture là "
          "ba lần lặp **cùng một case**, nên gộp chúng thành n = 24 là **giả-lặp "
          "(pseudo-replication)** — nó làm n trông lớn hơn và CI trông hẹp hơn bằng chứng cho phép. "
          "Ở tầng này, repeat được **trung bình trong fixture** trước, rồi lấy hiệu ∆ theo "
          "fixture. Test dấu trên 8 cặp chỉ có thể xuống tới p = 0,0078 khi **8/8 cùng hưỡng** "
          "⇒ chỉ hiệu ứng **lớn và nhất quán theo từng fixture** mới sống sót.\n".format(
              n_fixtures_total))
    print("Kết quả tầng cell (n = 24) vẫn được giữ và in ở §3.2f.12.1, nhưng **kết luận được đọc "
          "từ tầng này**; hai tầng phải cùng hướng thì mới gọi là tác động.\n")

    # Holm across the 9 comparisons, computed on the fixture level.
    raw_ps = []
    per_pair = {}
    for name, a, b in PAIRS:
        diffs, detail = fixture_level_diffs(rows, a, b)
        p_raw, _ = sign_test_p(diffs)
        raw_ps.append(p_raw)
        per_pair[name] = (a, b, diffs, detail, p_raw)
    holm_ps = holm(raw_ps)

    print("| So sánh | Δ trung bình theo fixture | CI 95% | n fixture | fixture nghiêng A / B | "
          "p thô | sign p (Holm, n=8) |")
    print("|---|---|---|---|---|---|---|")
    for (name, (a, b, diffs, detail, p_raw)), p_holm in zip(per_pair.items(), holm_ps):
        if not diffs:
            print("| `{}` | — | — | 0 | — | — | — |".format(name))
            continue
        mean, lo, hi = mean_ci(diffs)
        pos = sum(1 for d in diffs if d > 0)
        neg = sum(1 for d in diffs if d < 0)
        print("| `{}` ({} − {}) | **{}** | [{:.2f}, {:.2f}] | {} | {} / {} | {} | {} |".format(
            name, a, b, fmt(mean), lo, hi, len(diffs), pos, neg,
            p_text(p_raw), p_text(p_holm)))
    print()

    print("**Ngưỡng Holm ở tầng n = 8:** ngưỡng đầu tiên 0,05/9 ≈ 0,0056; và ngay cả khi không "
          "hiệu chỉnh, p nhỏ nhất mà sign test trên 8 cặp có thể cho là 0,0078 ⇒ một cặp chỉ đạt "
          "mức ý nghĩa khi **8/8 fixture cùng hướng** (hoặc 7/8 với Holm). Đó chính là hình thức "
          "định nghĩa của “hiệu ứng lớn, nhất quán theo từng fixture”.\n")

    # Per-fixture detail for the four primary comparisons, so a reader can
    # see the consistency instead of trusting a p value.
    print("**Chi tiết từng fixture cho 4 so sánh chính** (Δ = A − B; âm = arm A thấp hơn):\n")
    for name in ("w2_vs_w4_obj", "w3_vs_w4_obj", "w2_vs_w4_noobj", "w3_vs_w4_noobj"):
        a, b, diffs, detail, p_raw = per_pair[name]
        if not detail:
            continue
        print("- `{}` ({} − {}):".format(name, a, b))
        for fixture, d in sorted(detail.items(), key=lambda kv: str(kv[0])):
            print("  - `{}`: A = {:.2f} (n={}), B = {:.2f} (n={}), Δ = **{:+.2f}**".format(
                fixture, d["a"], d["n_a"], d["b"], d["n_b"], d["diff"]))
        print()

    print("**Giới hạn (m6) — thứ tự arm cố định trong từng lượt, backend judge xoay vòng ⇒ không "
          "tách được alias arm↔backend.**\n")
    print("Harness chạy arm theo thứ tự **xoay vòng theo repeat** (`order = arms[repeat % n:] + "
          "arms[:repeat % n]`), nên mỗi arm đứng ở vị trí khác nhau giữa 3 repeat ⇒ nếu backend "
          "judge xoay vòng theo vị trí (round-robin) thì mỗi arm vẫn gặp nhiều backend khác nhau. "
          "**Nhưng** backend **không được ghi theo từng cell** (harness chỉ lưu `judge_model` = "
          "alias, không lưu header `x-litellm-model-id`) ⇒ không thể **kiểm chứng** rằng alias "
          "arm↔backend không tồn tại. Với n = 8 fixture, hiệu ứng phải lớn và nhất quán mới đủ "
          "bù cho điều đó; một phát hiện nhỏ **không** đủ gọi là tác động thật của width.\n")


if __name__ == "__main__":
    main(sys.argv[1])
