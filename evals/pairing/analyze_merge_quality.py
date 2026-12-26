#!/usr/bin/env python3
"""Recompute the merge-quality numbers from the raw rows.

The report quotes sign tests on the paired differences of the rubric
score, and the two deterministic checks (Floor coverage, caveat
retention). None of that is in the summary file the harness writes, so
this script recomputes all of it from the JSONL rows.

Usage:
    python3 evals/pairing/analyze_merge_quality.py \
        evals/pairing/results/merge-quality-2026-12-25.jsonl

The p-value is the same two-sided exact form the other script uses:
2 * P(X <= min(b, c)) with X ~ Bin(b + c, 0.5).

A note on what a run with no answer means. When the red team killed
every branch there is nothing to merge, so there is no rubric score.
Those runs are kept in the count (they are part of the arm) but they
are not treated as a score of zero: a missing answer is a different
thing from a bad answer, and scoring it as zero would silently
punish one arm for a kill pattern it was measured on elsewhere.
"""

from __future__ import annotations

import json
import sys
from collections import defaultdict
from math import comb


def mcnemar_exact(b: int, c: int) -> float:
    """Two-sided exact McNemar: 2 * P(X <= min(b, c)), X ~ Bin(b+c, 0.5)."""
    n = b + c
    if n == 0:
        return 1.0
    smaller = min(b, c)
    tail = sum(comb(n, k) for k in range(smaller + 1))
    return min(1.0, 2.0 * tail / (2.0**n))


def holm(pvalues: list[float]) -> list[float]:
    order = sorted(range(len(pvalues)), key=lambda i: pvalues[i])
    adjusted = [0.0] * len(pvalues)
    running = 0.0
    m = len(pvalues)
    for rank, idx in enumerate(order):
        running = max(running, (m - rank) * pvalues[idx])
        adjusted[idx] = min(1.0, running)
    return adjusted


def load(path: str) -> list[dict]:
    rows = []
    with open(path, encoding="utf-8") as handle:
        for line in handle:
            line = line.strip()
            if line:
                rows.append(json.loads(line))
    return rows


def pair_key(row: dict) -> tuple:
    return (row.get("fixture", 0), row.get("repeat", 0))


def median(values: list[float]) -> float:
    if not values:
        return 0.0
    ordered = sorted(values)
    mid = len(ordered) // 2
    if len(ordered) % 2:
        return ordered[mid]
    return (ordered[mid - 1] + ordered[mid]) / 2.0


def main(argv: list[str]) -> int:
    if len(argv) < 2:
        print(__doc__)
        return 2
    rows = load(argv[1])

    failed = [r for r in rows if r.get("error")]
    # A run whose red team killed every branch has no answer. It counts
    # towards the empty rate of its arm, but it is NOT a rubric score of
    # zero: a missing answer and a bad answer are different things.
    no_answer = [
        r
        for r in rows
        if not r.get("error")
        and (r.get("no_answer") or r.get("merge_empty") or not r.get("merged_answer"))
    ]
    scored = [
        r
        for r in rows
        if not r.get("error")
        and r.get("rubric_total") is not None
        and r not in no_answer
    ]

    print(f"rows: {len(rows)}  scored: {len(scored)}  no answer: {len(no_answer)}  failed: {len(failed)}")
    if failed:
        counts: dict[str, int] = defaultdict(int)
        for row in failed:
            counts[row.get("error", "?")] += 1
        for reason, n in sorted(counts.items()):
            print(f"  failure x{n}: {reason}")
    print()

    by_arm: dict[str, dict[tuple, dict]] = defaultdict(dict)
    for row in scored:
        by_arm[row["arm"]][pair_key(row)] = row
    arms = sorted(by_arm)

    print("arm            n   rubric median   mean   Floor clean   caveat ret.   branches merged   no answer")
    for arm in arms:
        arm_rows = list(by_arm[arm].values())
        n = len(arm_rows)
        totals = [r["rubric_total"] for r in arm_rows]
        floor_clean = sum(1 for r in arm_rows if (r.get("merge_floor") or {}).get("clean"))
        ret = [r.get("caveat_retention") or 0.0 for r in arm_rows]
        merged = [len(r.get("merged_ids") or []) for r in arm_rows]
        empty_arm = sum(
            1
            for row in rows
            if row.get("arm") == arm
            and (
                row.get("no_answer")
                or row.get("merge_empty")
                or not row.get("merged_answer")
            )
        )
        print(
            f"{arm:<13} {n:>3}  {median(totals):>10.1f}  {sum(totals)/n:6.1f}   "
            f"{floor_clean:>4}/{n:<4}  {sum(ret)/n:6.2f}    {sum(merged)/n:8.2f}   {empty_arm:>6}"
        )
    print()

    def sign_test(a: str, b: str, metric) -> tuple[int, int, int, float]:
        shared = sorted(set(by_arm[a]) & set(by_arm[b]))
        diffs = [metric(by_arm[a][k]) - metric(by_arm[b][k]) for k in shared]
        pos = sum(1 for d in diffs if d > 0)
        neg = sum(1 for d in diffs if d < 0)
        tie = sum(1 for d in diffs if d == 0)
        return pos, neg, tie, mcnemar_exact(pos, neg)

    # The confound, measured. `unseen_share` is the share of the merged
    # branches that the red team never looked at: it survived because the
    # ordering put it outside the shortlist, not because the red team
    # cleared it. A width-2 shortlist has two unseen branches waiting by
    # construction; a width-4 shortlist has none.
    print("the confound, measured directly: what the red team did and did not see")
    print("arm             n   shortlist   unseen kept   unseen share   kill rate/cand   ranks killed")
    for arm in arms:
        arm_rows = list(by_arm[arm].values())
        if not arm_rows:
            continue
        n = len(arm_rows)
        widths = [len(r.get("shortlist") or []) for r in arm_rows]
        unseen = [r.get("n_unseen_kept") or 0 for r in arm_rows]
        shares = [r.get("unseen_share") for r in arm_rows]
        shares = [x for x in shares if x is not None]
        rates = [r.get("kill_rate_per_candidate") for r in arm_rows]
        rates = [x for x in rates if x is not None]
        rank_hist: dict[int, int] = defaultdict(int)
        for r in arm_rows:
            for rank in r.get("kill_ranks") or []:
                rank_hist[rank] += 1
        hist = " ".join(
            f"r{k}:{rank_hist[k]}" for k in sorted(rank_hist)
        ) or "-"
        print(
            f"{arm:<14} {n:>3}  {median(widths):>8.1f}  {sum(unseen)/n:>11.2f}  "
            f"{(sum(shares)/len(shares) if shares else 0):>12.3f}  "
            f"{(sum(rates)/len(rates) if rates else 0):>13.3f}   {hist}"
        )
    print()

    comparisons = [
        ("w4-noobj", "w2-noobj", "width, no objection"),
        ("w4-obj", "w2-obj", "width, with objection"),
        ("w2-obj", "w2-noobj", "objection, narrow shortlist"),
        ("w4-obj", "w4-noobj", "objection, wide shortlist"),
        ("w2-tail-obj", "w2-obj", "offset, same width, objection"),
        ("w2-tail-noobj", "w2-noobj", "offset, same width, no objection"),
        ("w4-obj", "w2-tail-obj", "width at the tail offset"),
        ("w4-noobj", "w2-tail-noobj", "width at the tail offset"),
    ]
    results = []
    for a, b, label in comparisons:
        pos, neg, tie, p = sign_test(a, b, lambda r: r["rubric_total"])
        results.append((label, len(set(by_arm[a]) & set(by_arm[b])), pos, neg, tie, p))
    adjusted = holm([r[5] for r in results])

    print("sign test on the paired difference of the rubric score (A = first column)")
    print("comparison                      pairs   A>B   B>A  tie      p raw     p Holm")
    for (label, pairs, pos, neg, tie, p), holm_p in zip(results, adjusted):
        print(f"{label:<30} {pairs:>5}  {pos:>5} {neg:>5}  {tie:>3}  {p:.6f}  {holm_p:.4f}")
    print()

    print("sign test on the paired difference of the caveat retention (A = first column)")
    print("comparison                      pairs   A>B   B>A  tie      p raw     p Holm")
    results2 = []
    for a, b, label in comparisons:
        pos, neg, tie, p = sign_test(a, b, lambda r: r.get("caveat_retention", 0.0))
        results2.append((label, len(set(by_arm[a]) & set(by_arm[b])), pos, neg, tie, p))
    adjusted2 = holm([r[5] for r in results2])
    for (label, pairs, pos, neg, tie, p), holm_p in zip(results2, adjusted2):
        print(f"{label:<30} {pairs:>5}  {pos:>5} {neg:>5}  {tie:>3}  {p:.6f}  {holm_p:.4f}")
    print()

    print("sign test on the paired difference of the number of merged branches (A = first column)")
    print("comparison                      pairs   A>B   B>A  tie      p raw     p Holm")
    results3 = []
    for a, b, label in comparisons:
        pos, neg, tie, p = sign_test(a, b, lambda r: len(r.get("merged_ids") or []))
        results3.append((label, len(set(by_arm[a]) & set(by_arm[b])), pos, neg, tie, p))
    adjusted3 = holm([r[5] for r in results3])
    for (label, pairs, pos, neg, tie, p), holm_p in zip(results3, adjusted3):
        print(f"{label:<30} {pairs:>5}  {pos:>5} {neg:>5}  {tie:>3}  {p:.6f}  {holm_p:.4f}")
    print()

    # The clean measurement, stated as a question rather than a table.
    #
    # w2-obj and w2-tail-obj are the SAME red team at the SAME width, shown
    # a DIFFERENT SET of the same branches. If their answers come out the
    # same, the red team's judgement does not depend on which branches it
    # saw, and the width differences in the old table are about the count,
    # not about the judging.
    #
    # The comparison is conditioned on the runs where BOTH arms produced an
    # answer: a run with no answer is a missing observation, not a score of
    # zero, and pooling it in would punish one arm for a kill pattern.
    print("the clean measurement: same width, different set of branches")
    print("pair                          pairs   mean A   mean B   diff    sign p     verdict")
    for a, b, label in [
        ("w2-obj", "w2-tail-obj", "w2 top-2 vs w2 rank-3-4 (objection)"),
        ("w2-noobj", "w2-tail-noobj", "w2 top-2 vs w2 rank-3-4 (no objection)"),
        ("w2-tail-obj", "w4-obj", "w2 rank-3-4 vs w4 all (objection)"),
        ("w2-tail-noobj", "w4-noobj", "w2 rank-3-4 vs w4 all (no objection)"),
    ]:
        shared = sorted(set(by_arm[a]) & set(by_arm[b]))
        if not shared:
            print(f"{label:<40} {0:>5}   (no paired runs)")
            continue
        ta = [by_arm[a][k]["rubric_total"] for k in shared]
        tb = [by_arm[b][k]["rubric_total"] for k in shared]
        diffs = [x - y for x, y in zip(ta, tb)]
        pos = sum(1 for d in diffs if d > 0)
        neg = sum(1 for d in diffs if d < 0)
        p = mcnemar_exact(pos, neg)
        verdict = (
            "no difference" if p > 0.05
            else ("A better" if pos > neg else "B better")
        )
        print(
            f"{label:<40} {len(shared):>5}  {sum(ta)/len(ta):>7.1f}  "
            f"{sum(tb)/len(tb):>7.1f}  {sum(diffs)/len(diffs):>6.1f}  "
            f"{p:>7.4f}   {verdict}"
        )
    print()

    # Does the share of never-seen branches predict the score? If the
    # branches the red team never looked at were dragging the answer down,
    # then within one arm the runs with a higher unseen share should score
    # lower. This is the check that says whether the width difference is
    # really about the unseen material.
    print("does the unseen share predict the score, within an arm?")
    print("arm             n   unseen share mean   rubric mean at unseen=0   rubric mean at unseen>0")
    for arm in arms:
        arm_rows = list(by_arm[arm].values())
        if not arm_rows:
            continue
        zero = [r["rubric_total"] for r in arm_rows if (r.get("unseen_share") or 0) == 0]
        more = [r["rubric_total"] for r in arm_rows if (r.get("unseen_share") or 0) > 0]
        shares = [r.get("unseen_share") or 0 for r in arm_rows]
        if not zero or not more:
            print(f"{arm:<14} {len(arm_rows):>3}  {sum(shares)/len(shares):>18.3f}   "
                  f"(one side is empty: n0={len(zero)}, n+={len(more)})")
            continue
        print(f"{arm:<14} {len(arm_rows):>3}  {sum(shares)/len(shares):>18.3f}  "
              f"{sum(zero)/len(zero):>22.1f}  {sum(more)/len(more):>21.1f}")
    print()

    # per-fixture spread, to show whether the direction is stable
    print("rubric median per fixture and arm")
    fixtures = sorted({r.get("fixture", 0) for r in scored})
    header = "fixture  " + "  ".join(f"{a:>12}" for a in arms)
    print(header)
    for fx in fixtures:
        cells = []
        for arm in arms:
            vals = [r["rubric_total"] for r in by_arm[arm].values() if r.get("fixture", 0) == fx]
            cells.append(f"{median(vals):>12.1f}" if vals else f"{'-':>12}")
        print(f"{fx:<8} " + "  ".join(cells))
    print()

    # timing, because a slow arm loses samples non-randomly
    print("elapsed seconds per arm (median / max)")
    for arm in arms:
        vals = [r.get("merge_elapsed_s", 0.0) for r in by_arm[arm].values()]
        print(f"  {arm:<13} {median(vals):6.1f} / {max(vals):6.1f}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv))
