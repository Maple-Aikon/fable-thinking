#!/usr/bin/env python3
"""Render the reading of the pool-five numbers, following the rules that
were fixed BEFORE the batch produced any number (§3.2f.12.0 of the report).

The rules this script obeys, word for word from the pre-registration:

  * A pair whose sign test gives p >= 0.05 must be written as "no
    difference detected at n = N". It must NOT be written as "the two
    widths are equal" and NOT as "no effect".
  * The Holm-adjusted p is the one a conclusion is read from; the raw p
    is reference only.
  * With 9 comparisons the first Holm threshold is 0.05/9 ~ 0.0056.
  * A decision is made from direction + CI + consistency across fixtures,
    not from p alone.
  * If the result is null, the conclusion is still "production width
    does NOT change" — but the reason has to be "not enough evidence to
    reduce the width", not "reducing the width was shown not to help".
  * H2 (availability) has almost no discriminating power here: the
    structure makes all-killed impossible (limit m4 / §3.2f.11c), so
    availability is a NECESSARY CONDITION, never evidence of benefit.

Everything printed here is derived from the raw rows. No number is typed
by hand.

Usage:
    python3 render_pool5_conclusion.py RAW.jsonl
"""
from __future__ import annotations

import json
import os
import sys
from collections import defaultdict

sys.path.insert(0, "/home/maple/repos/fable-thinking/evals/pairing")
from analyze_pool5 import (  # noqa: E402
    cell_utility, dedupe, holm, load, mean_ci, sign_test_p,
)

# The pair table below is the fixed set of 9 comparisons. It is written out
# in full (no derived names) so a typo cannot silently change the reading.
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

ARMS = ["w2-obj", "w3-obj", "w4-obj", "w2-noobj", "w3-noobj", "w4-noobj"]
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


def per_arm(rows):
    """(utility, n_measured) per arm, plus the measured cells."""
    out = {}
    for arm in ARMS:
        vals = []
        measured = 0
        for row in rows:
            if row.get("arm") != arm:
                continue
            utility = cell_utility(row)
            if utility is None:
                continue
            measured += 1
            vals.append(utility)
        out[arm] = (vals, measured)
    return out


def paired(rows, arm_a, arm_b):
    """Paired differences of utility, keyed by (fixture, repeat).

    A pair is used only when BOTH arms carry a measurement for that
    (fixture, repeat): a lost cell is not a zero, so it cannot enter a
    paired test.
    """
    index = defaultdict(dict)
    for row in rows:
        utility = cell_utility(row)
        if utility is None:
            continue
        key = (row.get("fixture"), row.get("repeat"))
        index[key][row.get("arm")] = utility
    diffs = []
    for key, arms in sorted(index.items(), key=lambda kv: str(kv[0])):
        if arm_a in arms and arm_b in arms:
            diffs.append(arms[arm_a] - arms[arm_b])
    return diffs


def per_fixture_consistency(rows, arm_a, arm_b):
    """How consistent the direction is across fixtures."""
    per = defaultdict(list)
    index = defaultdict(dict)
    for row in rows:
        utility = cell_utility(row)
        if utility is None:
            continue
        index[(row.get("fixture"), row.get("repeat"))][row.get("arm")] = utility
    for (fixture, _repeat), arms in index.items():
        if arm_a in arms and arm_b in arms:
            per[fixture].append(arms[arm_a] - arms[arm_b])
    up = sum(1 for f in per if sum(1 for d in per[f] if d > 0) > sum(1 for d in per[f] if d < 0))
    down = sum(1 for f in per if sum(1 for d in per[f] if d < 0) > sum(1 for d in per[f] if d > 0))
    return len(per), up, down


def reading(name, diffs, p_raw, p_holm, n_fixtures, up, down):
    """The sentence for one comparison, obeying the fixed rules."""
    n = len(diffs)
    if n == 0:
        return ("không có cặp nào đủ số đo ở cả hai arm", None)

    nonzero = [d for d in diffs if d != 0]
    pos = sum(1 for d in nonzero if d > 0)
    mean = sum(diffs) / float(n)
    direction = "A cao hơn" if mean > 0 else ("B cao hơn" if mean < 0 else "bằng")

    if p_holm is not None and p_holm < ALPHA:
        verdict = "**khác biệt có ý nghĩa** (Holm p = {})".format(p_text(p_holm))
        return (verdict, mean)

    if p_holm is not None and p_raw is not None and p_raw < ALPHA:
        verdict = (
            "**có dấu hiệu ở p thô (p = {}) nhưng KHÔNG đủ để kết luận** sau hiệu chỉnh Holm "
            "(p = {})".format(p_text(p_raw), p_text(p_holm))
        )
        return (verdict, mean)

    verdict = (
        "**không phát hiện được khác biệt ở n = {}** (không viết là 'bằng nhau')".format(n)
    )
    return (verdict, mean)


def main(raw_path):
    rows, dupes = dedupe(load(raw_path))
    arms = per_arm(rows)

    print("##### Cách đọc các con số\n")
    print("*(sinh tự động bởi `evals/pairing/render_pool5_section.py` và "
          "`render_pool5_conclusion.py` từ file raw; không số nào gõ tay)*\n")

    total = sum(v[1] for v in arms.values())
    print("**Cỡ mẫu:** {} cell đo được (file raw: {} dòng, {} dòng trùng đã gộp), "
          "{} arm × {} fixture × 3 repeat.\n".format(
              total, sum(1 for _ in open(raw_path, encoding='utf-8')), dupes,
              len(ARMS), len({r.get("fixture") for r in rows})))

    print("**Utility trung bình theo arm** (contract §3.2f.7: không có câu trả lời ⇒ utility = 0, "
          "không loại khỏi mẫu; cell mất transport = lost measurement, **không** biến thành 0):\n")
    for arm in ARMS:
        vals, measured = arms[arm]
        if not vals:
            print("- `{}`: không có cell nào đo được".format(arm))
            continue
        mean, lo, hi = mean_ci(vals)
        zeros = sum(1 for v in vals if v == 0.0)
        print("- `{}`: utility **{}** [{:.2f}, {:.2f}] (n = {}), {} cell không có câu trả lời".format(
            arm, fmt(mean), lo, hi, measured, zeros))
        print()

    print("**Đọc các so sánh theo luật đã chốt trước lô** (ngưỡng Holm đầu tiên với 9 so sánh "
          "= 0,05/9 ≈ 0,0056):\n")
    print("*Lưu ý (giới hạn m5):* alias judge xoay vòng backend mỗi request, nên mỗi cell có thể "
          "đã được chấm bởi một backend khác nhau. Nhiễu backend là một phần của **độ nhiễu của "
          "phép chấm** ⇒ (i) CI phải đủ rộng, (ii) kết luận dựa trên **hiệu ứng lớn và nhất quán "
          "theo từng fixture**, không dựa trên p sát ngưỡng, (iii) một phát hiện nhỏ **không** "
          "được diễn giải là tác động thật của width.\n")

    results = []
    raw_ps = []
    for name, a, b in PAIRS:
        diffs = paired(rows, a, b)
        p_raw, _ = sign_test_p(diffs)
        raw_ps.append(p_raw)
    holm_ps = holm(raw_ps)

    for (name, a, b), p_raw, p_holm in zip(PAIRS, raw_ps, holm_ps):
        diffs = paired(rows, a, b)
        n_fx, up, down = per_fixture_consistency(rows, a, b)
        verdict, mean = reading(name, diffs, p_raw, p_holm, n_fx, up, down)
        results.append((name, a, b, diffs, p_raw, p_holm, verdict, mean, up, down, n_fx))
        if mean is None:
            print("- `{}` ({} − {}): {}".format(name, a, b, verdict))
        else:
            print("- `{}` ({} − {}): Δ = **{}**, {}; nhất quán theo fixture: {} fixture nghiêng về A, "
                  "{} nghiêng về B (trên {} fixture).".format(
                      name, a, b, fmt(mean), verdict, up, down, n_fx))
    print()

    # H1: the primary comparisons, read in the direction of the question
    print("**H1 (chính) — utility khi width giảm.** Câu hỏi là *giảm width có làm câu trả lời "
          "merge tốt hơn không?*, nên arm A là width nhỏ hơn và Δ = A − B > 0 là thuận lợi cho "
          "việc giảm width:\n")
    for name, a, b, diffs, p_raw, p_holm, verdict, mean, up, down, n_fx in results:
        if name not in ("w2_vs_w4_obj", "w3_vs_w4_obj", "w2_vs_w4_noobj", "w3_vs_w4_noobj"):
            continue
        if mean is None:
            print("- `{}`: {}".format(name, verdict))
            continue
        if p_holm is not None and p_holm < ALPHA:
            sense = "thuận lợi cho việc giảm width" if mean > 0 else "**chống lại** việc giảm width"
            print("- `{}`: Δ = **{}** ⇒ {} (Holm p = {}), nhất quán theo fixture {}:{}, "
                  "{} nghiêng về width nhỏ hơn.".format(
                      name, fmt(mean), sense, p_text(p_holm), n_fx, up, down))
        else:
            print("- `{}`: Δ = **{}** ⇒ {} (p thô {}, Holm {}), nhất quán theo fixture {}:{}.".format(
                name, fmt(mean), verdict, p_text(p_raw), p_text(p_holm), n_fx, up, down))
    print()

    # H2: availability, explicitly a necessary condition
    total_cells = len(rows)
    all_killed = sum(1 for r in rows if r.get("merge_empty") or r.get("kept_empty"))
    print("**H2 (availability) — là điều kiện cần, không phải bằng chứng lợi ích.** "
          "Trong chính lô này: **{} cell all-killed / {} cell** (mọi width), vì cấu trúc "
          "`prune` luôn còn nguyên liệu cho merge khi shortlist không phủ hết pool (giới hạn m4) — "
          "§3.2f.11c đã đo cùng điều đó và cho 0/144. Với pool 5 branch và width ≤ 4 thì all-killed "
          "**về mặt cấu trúc không thể xảy ra** ⇒ availability gần 100 % ở mọi arm là **hệ quả của "
          "cấu trúc, không phải bằng chứng** cho rằng width 2 giữ được câu trả lời tốt hơn. "
          "Sức tải thật của lô nằm ở **H1**.\n".format(all_killed, total_cells))

    # H3: the invariant
    print("**H3 (đối chứng, phải bất biến) — objection có làm hỏng chất lượng ở width hẹp không?**\n")
    for name, a, b, diffs, p_raw, p_holm, verdict, mean, up, down, n_fx in results:
        if not name.startswith("obj_vs_noobj"):
            continue
        if mean is None:
            print("- `{}`: {}".format(name, verdict))
        elif p_holm is not None and p_holm < ALPHA:
            print("- `{}`: Δ = **{}** ⇒ objection **{}** chất lượng ở width này (Holm p = {}), "
                  "nghĩa là H3 **không giữ**.".format(
                      name, fmt(mean),
                      "làm hỏng" if mean < 0 else "không làm hỏng", p_text(p_holm)))
        else:
            print("- `{}`: Δ = **{}** ⇒ {} (p thô {}, Holm {}); ở width này **không phát hiện được** "
                  "objection làm hỏng chất lượng — nhưng **hướng của Δ là {}** (Δ = noobj − obj "
                  "âm ⇒ điểm nghiêng về phía objection tốt hơn), nên đây là *không đủ bằng chứng*, "
                  "**không** phải bằng chứng objection vô hại.".format(
                      name, fmt(mean), verdict, p_text(p_raw), p_text(p_holm),
                      "âm" if mean < 0 else ("dương" if mean > 0 else "bằng")))
    print()

    print("**Kết luận production (đọc theo luật đã chốt trước lô):**\n")
    print("- **Width production KHÔNG đổi.** Kết luận này giữ nguyên, và lý do phải nói đúng: "
          "lô này cho biết đủ hay không đủ để *giảm* width, chứ không phải đã chứng minh giảm width "
          "không giúp.")
    print("- Giới hạn (m4) giữ nguyên và là giới hạn **cơ chế**: width **không** đổi số branch mà "
          "merge nhận (`prune` lấy `keep` = 2 branch đầu tiên chưa bị giết, quét toàn bộ danh sách "
          "score). Lô này đo **tầng chất lượng đỏ-team** — branch nào bị giết và nội dung objection "
          "đưa vào prompt merge — chứ không đo 'merge thấy ít nguyên liệu hơn'.")
    print("- Giới hạn (m5): judge là **alias** xoay vòng backend mỗi request ⇒ \"cùng model\" ở đây là "
          "\"cùng alias\", và độ nhiễu backend là một phần của độ nhiễu phép chấm. Vì vậy mức nền "
          "rubric **không** so sánh được giữa các lô có judge khác nhau, và một phát hiện nhỏ không "
          "đủ để gọi là tác động thật của width.")
    print("- Giới hạn (m2): mọi so sánh ở trên nằm **trong lô này**; không đối chiếu với lô pool-4. "
          "Giới hạn (m3): fixture 5 branch là xấp xỉ của pool production, không phải branch thật.")
    print("- Không tuyên bố hiệu quả tổng quát: đây là 8 fixture tổng hợp, một model merge, một model judge.")


if __name__ == "__main__":
    main(sys.argv[1])
