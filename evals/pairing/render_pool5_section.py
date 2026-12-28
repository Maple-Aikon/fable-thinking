#!/usr/bin/env python3
"""Render the pool-five section of the audit report from the raw JSONL.

Every number in the report section comes from here. The section is not
typed by hand: it is generated from the raw rows, so it cannot drift
away from the batch it describes.

Usage:
    python3 evals/pairing/render_pool5_section.py RAW.jsonl [--out SECTION.md]

The contract is the one the report states: a cell with no answer has
utility 0 and stays in the sample; a cell lost to the transport is
counted separately and never becomes a zero.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import math
import os
import sys
from collections import defaultdict

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from analyze_pool5 import (  # noqa: E402
    cell_utility, dedupe, holm, load, mean_ci, sign_test_p, wilson_ci,
)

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


def fmt(value, digits=2, dash="—"):
    if value is None:
        return dash
    return ("{:." + str(digits) + "f}").format(value)


def pct(value, digits=1, dash="—"):
    if value is None:
        return dash
    return ("{:." + str(digits) + "f} %").format(value)


def p_text(value):
    if value is None:
        return "—"
    if value < 0.0001:
        return "< 0,0001"
    return ("{:.4f}").format(value).replace(".", ",")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("raw")
    parser.add_argument("--out")
    parser.add_argument("--report", default=None,
                        help="report markdown to splice the section into "
                             "(between the 3.2f.12 markers)")
    args = parser.parse_args()

    raw_rows = load(args.raw)
    rows, duplicates = dedupe(raw_rows)
    raw_sha = hashlib.sha256(open(args.raw, "rb").read()).hexdigest()
    total = len(rows)
    transport = [r for r in rows if r.get("error")]
    provider = [r for r in rows if r.get("provider_failure")]
    judge_lost = [r for r in rows
                   if not r.get("error") and not r.get("provider_failure")
                   and r.get("rubric_total") is None
                   and r.get("judge_exit") not in (0, None)]
    judge_degraded = [r for r in rows if r.get("judge_degraded")]

    by_arm = defaultdict(list)
    for row in rows:
        by_arm[row["arm"]].append(row)

    # key: (fixture, repeat) -> arm -> utility
    keyed = defaultdict(dict)
    for row in rows:
        util = cell_utility(row)
        if util is not None:
            keyed[(row["fixture"], row["repeat"])][row["arm"]] = util

    out = []
    w = out.append

    w("<!-- pool5-batch: raw={} sha256={} cells={} dupes={} -->".format(
        os.path.basename(args.raw), raw_sha, total, duplicates))
    w("")
    w("| arm | cell đo | usable | mất transport | không có câu trả lời | "
      "coverage (đo được / tổng) | availability [95 % CI] | "
      "utility (TB) | utility (chỉ câu có đáp án) | "
      "caveat retention | n_killed TB | kept TB |")
    w("|---|---|---|---|---|---|---|---|---|---|---|---|")
    stats = {}
    for arm in ARMS:
        rws = by_arm.get(arm, [])
        utils = [cell_utility(r) for r in rws]
        usable = [u for u in utils if u is not None]
        lost = len(rws) - len(usable)
        no_ans = sum(1 for u in usable if u == 0.0)
        with_ans = [u for u in usable if u > 0]
        cav = [r["caveat_retention"] for r in rws
               if r.get("caveat_retention") is not None
               and cell_utility(r) is not None]
        killed = [r["n_killed"] for r in rws
                  if r.get("n_killed") is not None
                  and cell_utility(r) is not None]
        kept = [len(r.get("kept") or []) for r in rws
                if cell_utility(r) is not None]
        lo, hi = wilson_ci(len(with_ans), len(usable)) if usable else (None, None)
        avail = 100.0 * len(with_ans) / len(usable) if usable else 0.0
        um, ulo, uhi = mean_ci(usable)
        wm, _, _ = mean_ci(with_ans)
        stats[arm] = {
            "n": len(rws), "usable": len(usable), "lost": lost,
            "no_answer": no_ans, "availability": avail,
            "coverage": (100.0 * len(usable) / len(rws)) if rws else 0.0,
            "avail_ci": (None if lo is None else 100 * lo,
                         None if hi is None else 100 * hi),
            "utility": um, "utility_ci": (ulo, uhi),
            "utility_answered": wm,
            "cav": (sum(cav) / len(cav)) if cav else None,
            "n_killed": (sum(killed) / len(killed)) if killed else None,
            "kept": (sum(kept) / len(kept)) if kept else None,
        }
        s = stats[arm]
        w("| `{}` | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |".format(
            arm, s["n"], s["usable"], s["lost"], s["no_answer"],
            pct(s["coverage"]),
            "{} [{}, {}]".format(
                pct(avail),
                fmt(s["avail_ci"][0], 1), fmt(s["avail_ci"][1], 1)),
            "{} [{}, {}]".format(
                fmt(um), fmt(ulo), fmt(uhi)),
            fmt(wm),
            fmt(s["cav"], 4),
            fmt(s["n_killed"]), fmt(s["kept"]),
        ))

    w("")
    w("| so sánh (arm A − arm B) | cặp | bằng | Δ utility TB | A cao hơn / B cao hơn | "
      "sign p | **sign p (Holm)** | Δ trên cặp có đáp án ở cả hai | p |")
    w("|---|---|---|---|---|---|---|---|---|")
    pair_rows = []
    for name, arm_a, arm_b in PAIRS:
        diffs = []
        diffs_both = []
        for key, arms in keyed.items():
            if arm_a in arms and arm_b in arms:
                diffs.append(arms[arm_a] - arms[arm_b])
                if arms[arm_a] > 0 and arms[arm_b] > 0:
                    diffs_both.append(arms[arm_a] - arms[arm_b])
        if not diffs:
            continue
        p, _ = sign_test_p(diffs)
        p_both, _ = sign_test_p(diffs_both) if diffs_both else (1.0, 0)
        dm, dlo, dhi = mean_ci(diffs)
        dmb = (sum(diffs_both) / len(diffs_both)) if diffs_both else None
        pair_rows.append({
            "name": name, "a": arm_a, "b": arm_b, "n": len(diffs),
            "zero": sum(1 for d in diffs if d == 0),
            "mean": dm, "ci": (dlo, dhi),
            "pos": sum(1 for d in diffs if d > 0),
            "neg": sum(1 for d in diffs if d < 0),
            "p": p, "n_both": len(diffs_both),
            "mean_both": dmb, "p_both": p_both,
        })
        r = pair_rows[-1]
        pair_rows[-1]["row"] = ""

    # Holm over the nine pre-registered comparisons: an unadjusted
    # p of 0.03 on one of nine is what chance alone gives.
    adjusted = holm([r["p"] for r in pair_rows])
    for r, adj in zip(pair_rows, adjusted):
        r["p_holm"] = adj
    for r in pair_rows:
        w("| `{}` (`{}` − `{}`) | {} | {} | {} [{}, {}] | {} / {} | {} | **{}** | {} | {} |".format(
            r["name"], r["a"], r["b"], r["n"], r["zero"],
            fmt(r["mean"]), fmt(r["ci"][0]), fmt(r["ci"][1]),
            r["pos"], r["neg"], p_text(r["p"]), p_text(r["p_holm"]),
            "{} (n={})".format(fmt(r["mean_both"]), r["n_both"]) if r["n_both"] else "—",
            p_text(r["p_both"]) if r["n_both"] else "—",
        ))

    w("")
    w("**Tổng kết lô:** {} cell (file raw: {} dòng, {} dòng trùng đã gộp), "
      "{} lỗi transport, {} merge/provider failure, "
      "{} mất judge, {} judge degraded ⇒ **{} cell đo được**.".format(
          total, len(raw_rows), duplicates,
          len(transport), len(provider), len(judge_lost),
          len(judge_degraded),
          sum(1 for r in rows if cell_utility(r) is not None)))

    text = "\n".join(out) + "\n"
    if args.out:
        with open(args.out, "w", encoding="utf-8") as handle:
            handle.write(text)
    if args.report:
        splice_into_report(args.report, text)
    print(text)


BEGIN_MARK = "<!-- 3.2f.12 RESULTS BEGIN -->"
END_MARK = "<!-- 3.2f.12 RESULTS END -->"


def splice_into_report(path, text):
    """Replace the RESULTS block of the report, or insert it if absent.

    Replacing, never appending: a section appended twice is a report
    that says two different things about the same batch. The block
    between the results markers holds the tables only - the
    pre-registration above it is written by hand, on purpose, and must
    survive the regeneration untouched.
    """
    with open(path, "r", encoding="utf-8") as handle:
        report = handle.read()
    block = "{}\n{}\n{}\n".format(BEGIN_MARK, text.rstrip("\n"), END_MARK)
    if BEGIN_MARK in report and END_MARK in report:
        head, _, rest = report.partition(BEGIN_MARK)
        _, _, tail = rest.partition(END_MARK)
        # The block ends with its own newline; the tail starts with the
        # newlines that followed the old marker. Drop the extra ones so
        # that running the renderer twice gives the same file twice.
        report = head + block + tail.lstrip("\n")
    elif BEGIN_MARK in report:
        head, _, tail = report.partition(BEGIN_MARK)
        report = head + block + tail
    else:
        report = report.rstrip("\n") + "\n\n" + block
    with open(path, "w", encoding="utf-8") as handle:
        handle.write(report)
    print("[spliced into {}]".format(path))


if __name__ == "__main__":
    main()
