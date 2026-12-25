#!/usr/bin/env python3
"""Recompute the paired-replay numbers from the raw rows.

The report quotes McNemar exact p-values with a Holm correction, and two
sign tests on the per-pair differences. None of that is in the summary
file the harness writes, so this script recomputes all of it from the
JSONL rows and prints it in the same shape the report uses.

Usage:
    python3 evals/pairing/analyze.py evals/pairing/results/pairing-2026-12-25.jsonl

The McNemar p-value is the two-sided exact form the harness uses:
2 * P(X <= min(b, c)) with X ~ Bin(b + c, 0.5). That is the same
function, so the two agree by construction rather than by luck.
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
    """Holm step-down correction, in the order the p-values were tested."""
    order = sorted(range(len(pvalues)), key=lambda i: pvalues[i])
    adjusted = [0.0] * len(pvalues)
    running = 0.0
    m = len(pvalues)
    for rank, idx in enumerate(order):
        value = (m - rank) * pvalues[idx]
        running = max(running, value)
        adjusted[idx] = min(1.0, running)
    return adjusted


def wilson(successes: int, total: int, z: float = 1.959963984540054) -> tuple[float, float]:
    if total == 0:
        return 0.0, 0.0
    p = successes / total
    denom = 1.0 + z * z / total
    centre = (p + z * z / (2 * total)) / denom
    spread = z * ((p * (1 - p) / total + z * z / (4 * total * total)) ** 0.5) / denom
    return 100.0 * (centre - spread), 100.0 * (centre + spread)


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


def main(argv: list[str]) -> int:
    if len(argv) < 2:
        print(__doc__)
        return 2
    rows = load(argv[1])
    usable = [r for r in rows if "error" not in r]
    by_arm: dict[str, dict[tuple, dict]] = defaultdict(dict)
    for row in usable:
        by_arm[row["arm"]][pair_key(row)] = row

    arms = sorted(by_arm)
    print(f"rows: {len(rows)}  usable: {len(usable)}  failed: {len(rows) - len(usable)}")
    failures: dict[str, int] = defaultdict(int)
    for row in rows:
        if "error" in row:
            failures[row.get("arm", "?")] += 1
    if failures:
        print("failures per arm: " + ", ".join(f"{a}={n}" for a, n in sorted(failures.items())))
    print()

    print("arm            n   kill%   Wilson 95%      kills/run  kept/run  kept=[]  degraded")
    for arm in arms:
        arm_rows = list(by_arm[arm].values())
        n = len(arm_rows)
        with_kill = sum(1 for r in arm_rows if r.get("has_kill"))
        lo, hi = wilson(with_kill, n)
        kills = sum(r.get("n_killed", 0) for r in arm_rows)
        survivors = sum(len(r.get("kept", [])) for r in arm_rows)
        empty = sum(1 for r in arm_rows if r.get("kept_empty"))
        degraded = sum(1 for r in arm_rows if r.get("degraded"))
        print(
            f"{arm:<13} {n:>3}  {100.0 * with_kill / n:5.1f}  {lo:5.1f}-{hi:5.1f}   "
            f"{kills / n:9.2f}  {survivors / n:9.2f}  {empty:>7}  {degraded:>8}"
        )
    print()

    # --- McNemar on "this run had at least one kill", paired by (fixture, repeat)
    comparisons = [
        ("w2-noobj", "w4-noobj", "width, no objection"),
        ("w2-obj", "w4-obj", "width, with objection"),
        ("w2-noobj", "w2-obj", "objection, narrow shortlist"),
        ("w4-noobj", "w4-obj", "objection, wide shortlist"),
    ]
    results = []
    for a, b, label in comparisons:
        shared = sorted(set(by_arm[a]) & set(by_arm[b]))
        only_a = sum(
            1
            for k in shared
            if by_arm[a][k].get("has_kill") and not by_arm[b][k].get("has_kill")
        )
        only_b = sum(
            1
            for k in shared
            if by_arm[b][k].get("has_kill") and not by_arm[a][k].get("has_kill")
        )
        results.append((label, a, b, len(shared), only_a, only_b, mcnemar_exact(only_a, only_b)))
    adjusted = holm([r[6] for r in results])

    print("McNemar exact on 'run had >=1 kill', paired by (fixture, repeat)")
    print("comparison                      pairs  onlyA  onlyB   p raw     p Holm")
    for (label, _a, _b, pairs, only_a, only_b, p), holm_p in zip(results, adjusted):
        print(f"{label:<30} {pairs:>5}  {only_a:>5}  {only_b:>5}   {p:.6f}  {holm_p:.4f}")
    print()

    # --- sign tests on the paired differences
    def sign_test(a: str, b: str, metric) -> tuple[int, int, int, float]:
        shared = sorted(set(by_arm[a]) & set(by_arm[b]))
        diffs = [metric(by_arm[a][k]) - metric(by_arm[b][k]) for k in shared]
        pos = sum(1 for d in diffs if d > 0)
        neg = sum(1 for d in diffs if d < 0)
        tie = sum(1 for d in diffs if d == 0)
        return pos, neg, tie, mcnemar_exact(pos, neg)

    print("sign test on the paired differences (A = wider / with objection)")
    print("metric                         A>B   B>A  tie      p")
    for metric_name, metric in (
        ("number of kills", lambda r: r.get("n_killed", 0)),
        ("branches left to merge", lambda r: len(r.get("kept", []))),
    ):
        for a, b, label in (
            ("w4-noobj", "w2-noobj", "no objection"),
            ("w4-obj", "w2-obj", "with objection"),
        ):
            pos, neg, tie, p = sign_test(a, b, metric)
            print(f"{metric_name:<22} ({label:<14}) {pos:>3}  {neg:>3}  {tie:>3}  {p:.6f}")
    print()

    # --- pooled objection (NOT paired: shown for reference only)
    print("pooled objection (unpaired, reference only -- do not conclude from this)")
    for group, arms_in_group in (
        ("with objection", ["w2-obj", "w4-obj"]),
        ("without", ["w2-noobj", "w4-noobj"]),
    ):
        group_rows = [r for a in arms_in_group for r in by_arm[a].values()]
        with_kill = sum(1 for r in group_rows if r.get("has_kill"))
        print(f"  {group:<16} {with_kill}/{len(group_rows)}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv))
