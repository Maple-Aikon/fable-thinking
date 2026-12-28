#!/usr/bin/env python3
"""Analyse the pool-5 merge-quality batch.

Contract (§3.2f.7 of the report): a cell with no answer has utility 0.
It is NOT dropped from the sample. A cell whose judge degraded is a
transport failure of the judge, not a judgement: it is reported
separately and excluded from the rubric statistics (the rubric of a
heuristic score is not a judgement).

Everything here is computed from the raw JSONL. No hand-written
numbers.

Usage:
    python3 analyze_pool5.py raw.jsonl [--pairs "name=a|b,..."]
"""

import argparse
import json
import math
import os
from collections import defaultdict


def sign_test_p(diffs):
    """Exact two-sided sign test on the non-zero diffs."""
    nonzero = [d for d in diffs if d != 0]
    n = len(nonzero)
    if n == 0:
        return 1.0, n
    pos = sum(1 for d in nonzero if d > 0)
    k = min(pos, n - pos)
    # two-sided exact binomial p at p=0.5
    tail = sum(math.comb(n, i) for i in range(0, k + 1)) / (2.0 ** n)
    return min(1.0, 2.0 * tail), n


def holm(pvalues):
    """Holm-Bonferroni adjusted p-values.

    The section compares many arm pairs, so an unadjusted p of 0.03 on
    one of fifteen comparisons is what you expect by chance alone.
    The adjusted value is what says whether the finding survives the
    number of comparisons it was chosen from.
    """
    order = sorted(range(len(pvalues)), key=lambda i: pvalues[i])
    adjusted = [0.0] * len(pvalues)
    running = 0.0
    m = len(pvalues)
    for rank, idx in enumerate(order):
        value = min(1.0, (m - rank) * pvalues[idx])
        running = max(running, value)
        adjusted[idx] = running
    return adjusted


def load(path):
    rows = []
    with open(path, "r", encoding="utf-8") as handle:
        for line in handle:
            line = line.strip()
            if not line:
                continue
            try:
                rows.append(json.loads(line))
            except Exception:
                continue
    return rows


def dedupe(rows):
    """One row per (fixture, repeat, arm); the last USABLE row wins.

    A re-measured cell is appended to the same raw file, so one cell can
    appear twice: once lost to the transport, once measured. Taking the
    first row would keep the lost one; taking the last blindly would
    keep a lost row even when a good one follows it. So among the rows
    of one cell the last row that carries a measurement wins; if none
    carries one, the last row is kept and the cell counts as lost.

    Returns (rows, duplicate_count).
    """
    groups = {}
    order = []
    for row in rows:
        key = (row.get("fixture"), row.get("repeat"), row.get("arm"))
        if key not in groups:
            groups[key] = []
            order.append(key)
        groups[key].append(row)
    out = []
    duplicates = 0
    for key in order:
        group = groups[key]
        if len(group) > 1:
            duplicates += len(group) - 1
        usable = [r for r in group if cell_utility(r) is not None]
        out.append(usable[-1] if usable else group[-1])
    return out, duplicates


def cell_utility(row):
    """Utility of one cell, by the report contract.

    0 when there is no answer (the red team killed everything, or the
    merge produced nothing). Otherwise the rubric total (0..100).

    A cell whose transport failed (error, provider_failure, a degraded
    judge) is NOT a measurement of the arm: it returns None and is
    counted separately. It is never silently turned into a zero.
    """
    if row.get("error"):
        return None
    if row.get("provider_failure"):
        return None
    if row.get("judge_degraded"):
        return None
    # The judge was consulted and could not deliver a judgement (its own
    # run degraded). That is a lost measurement, not an answer of zero.
    if row.get("rubric_total") is None and row.get("judge_exit") not in (0, None):
        return None
    if row.get("no_answer") or row.get("merge_empty") or row.get("kept_empty"):
        return 0.0
    total = row.get("rubric_total")
    if total is None:
        return None
    return float(total)


def wilson_ci(k, n, z=1.96):
    """Wilson score interval for a proportion."""
    if n == 0:
        return (None, None)
    p = k / n
    d = 1 + z * z / n
    centre = (p + z * z / (2 * n)) / d
    half = z * ((p * (1 - p) / n + z * z / (4 * n * n)) ** 0.5) / d
    return (max(0.0, centre - half), min(1.0, centre + half))


def mean_ci(values):
    """Mean with a normal-approximation 95% interval."""
    n = len(values)
    if n == 0:
        return (None, None, None)
    m = sum(values) / n
    if n == 1:
        return (m, None, None)
    var = sum((v - m) ** 2 for v in values) / (n - 1)
    sd = var ** 0.5
    half = 1.96 * sd / (n ** 0.5)
    return (m, m - half, m + half)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("raw")
    parser.add_argument("--pairs", default=None,
                        help="name=armA|armB, comma separated")
    parser.add_argument("--out", default=None)
    args = parser.parse_args()

    raw_rows = load(args.raw)
    rows, duplicates = dedupe(raw_rows)
    total_rows = len(rows)

    transport_errors = [r for r in rows if r.get("error")]
    # Provenance: the rows of one batch must come from the same models.
    # A proxy that rotates the backend behind one alias can make two
    # arms look different when only the backend moved, so a change
    # here invalidates the comparison and has to be said out loud.
    models = defaultdict(set)
    for r in rows:
        models["merge_model"].add(r.get("merge_model"))
        models["judge_model"].add(r.get("judge_model"))
        models["merge_base_url"].add(r.get("merge_base_url"))
        models["judge_base_url"].add(r.get("judge_base_url"))
    provenance_ok = all(
        len(v) <= 1 or None in v for v in models.values())
    judge_degraded = [r for r in rows if r.get("judge_degraded")]
    provider_failures = [r for r in rows if r.get("provider_failure")]
    judge_lost = [r for r in rows
                  if not r.get("error") and not r.get("provider_failure")
                  and r.get("rubric_total") is None
                  and r.get("judge_exit") not in (0, None)]

    by_arm = defaultdict(list)
    for row in rows:
        by_arm[row["arm"]].append(row)

    print("== cells: {} total (raw rows {}, duplicate rows {}) | transport-error {} | provider-failure {} | judge-degraded {} | judge-lost {}".format(
        total_rows, len(raw_rows), duplicates, len(transport_errors),
        len(provider_failures), len(judge_degraded), len(judge_lost)))
    for row in (transport_errors + provider_failures)[:8]:
        print("   lost:", row.get("arm"), row.get("fixture"),
              row.get("repeat"), str(row.get("error") or row.get("provider_failure"))[:90])

    print("== provenance: merge={} judge={}".format(
        sorted(str(m) for m in models["merge_model"]),
        sorted(str(m) for m in models["judge_model"])))
    if not provenance_ok:
        print("   !! WARNING: the rows of this batch do NOT all come from "
              "the same model/backend - the comparison is not clean")

    print("\n== per arm (usable = a real measurement; lost = transport failure)")
    print("{:<12} {:>4} {:>7} {:>7} {:>7} {:>16} {:>9} {:>16} {:>8} {:>5}".format(
        "arm", "n", "usable", "lost", "no_ans", "avail% [95% CI]",
        "util_mean", "util|answered", "cav_ret", "n_kill"))
    arm_stats = {}
    for arm in sorted(by_arm):
        rws = by_arm[arm]
        utils = [cell_utility(r) for r in rws]
        usable = [u for u in utils if u is not None]
        lost = len(rws) - len(usable)
        no_ans = sum(1 for u in usable if u == 0.0)
        # utility over the cells that have a judgement (availability
        # removed): the quality of the answer when there IS one.
        with_ans = [u for u in usable if u > 0]
        cav = [r.get("caveat_retention") for r in rws
               if r.get("caveat_retention") is not None
               and cell_utility(r) is not None]
        killed = [r.get("n_killed") for r in rws
                  if r.get("n_killed") is not None and cell_utility(r) is not None]
        kept = [len(r.get("kept") or []) for r in rws
                if cell_utility(r) is not None]
        unseen = [r.get("n_unseen_kept", 0) for r in rws
                  if r.get("n_unseen_kept") is not None
                  and cell_utility(r) is not None]
        lo, hi = wilson_ci(len(with_ans), len(usable)) if usable else (None, None)
        avail = 100.0 * (len(with_ans) / len(usable)) if usable else 0.0
        um, ulo, uhi = mean_ci(usable)
        wm, _, _ = mean_ci(with_ans)
        arm_stats[arm] = {
            "n": len(rws),
            "usable": len(usable),
            "lost_to_transport": lost,
            "no_answer": no_ans,
            "availability_pct": avail,
            "availability_ci95": [None if lo is None else 100 * lo,
                                  None if hi is None else 100 * hi],
            "utility_mean": um,
            "utility_ci95": [ulo, uhi],
            "utility_mean_when_answered": wm,
            "caveat_retention_mean": (sum(cav) / len(cav)) if cav else None,
            "n_killed_mean": (sum(killed) / len(killed)) if killed else None,
            "kept_mean": (sum(kept) / len(kept)) if kept else None,
            "unseen_kept_mean": (sum(unseen) / len(unseen)) if unseen else None,
        }
        st = arm_stats[arm]
        print("{:<12} {:>4} {:>7} {:>7} {:>7} {:>16} {:>9} {:>16} {:>8} {:>5}".format(
            arm, st["n"], st["usable"], st["lost_to_transport"], st["no_answer"],
            "{:.1f} [{:.1f}, {:.1f}]".format(avail, st["availability_ci95"][0], st["availability_ci95"][1]),
            "{:.2f}".format(um or 0.0),
            "{:.2f}".format(wm or 0.0),
            "{:.4f}".format(st["caveat_retention_mean"] or 0.0),
            "{:.2f}".format(st["n_killed_mean"] or 0.0)))

    # Paired comparisons. A pair is (fixture, repeat): the same problem
    # and the same slot, so the comparison is within the pair.
    def key(row):
        return (row.get("fixture"), row.get("repeat"))

    def index(arm):
        out = {}
        for row in by_arm.get(arm, []):
            u = cell_utility(row)
            if u is None:
                continue
            out[key(row)] = (u, row)
        return out

    pairs = []
    if args.pairs:
        for chunk in args.pairs.split(","):
            chunk = chunk.strip()
            if not chunk:
                continue
            name, _, ab = chunk.partition("=")
            a, _, b = ab.partition("|")
            pairs.append((name.strip(), a.strip(), b.strip()))
    else:
        for a in sorted(by_arm):
            for b in sorted(by_arm):
                if a < b:
                    pairs.append(("{}_vs_{}".format(a, b), a, b))

    print("\n== paired comparisons (utility; no answer = 0)")
    print("{:<26} {:>5} {:>5} {:>10} {:>10} {:>9} {:>9} {:>10} {:>12}".format(
        "comparison", "n", "tie", "mean_diff", "pos/neg", "sign_p", "p_holm",
        "p_both", "ci95_diff"))
    results = {}
    for name, arm_a, arm_b in pairs:
        ia, ib = index(arm_a), index(arm_b)
        common = sorted(set(ia) & set(ib))
        # A pair is (fixture, repeat): the same problem, the same repeat.
        # Each arm appears once per (fixture, repeat) in this design, so
        # the pairing key is (fixture, repeat) alone.
        diffs_all, diffs_both, n_both = [], [], 0
        for k in common:
            ua, rowa = ia[k]
            ub, rowb = ib[k]
            diffs_all.append(ua - ub)
            if ua > 0 and ub > 0:
                diffs_both.append(ua - ub)
                n_both += 1
        if not diffs_all:
            continue
        p, n_nz = sign_test_p(diffs_all)
        p_both, _ = sign_test_p(diffs_both) if diffs_both else (1.0, 0)
        dm, dlo, dhi = mean_ci(diffs_all)
        results[name] = {
            "arm_a": arm_a, "arm_b": arm_b,
            "n_pairs": len(diffs_all),
            "n_both_answered": n_both,
            "mean_diff": dm,
            "mean_diff_ci95": [dlo, dhi],
            "mean_diff_both_answered": (sum(diffs_both) / len(diffs_both)) if diffs_both else None,
            "sign_p": p,
            "sign_p_both_answered": p_both,
            "n_pos": sum(1 for d in diffs_all if d > 0),
            "n_neg": sum(1 for d in diffs_all if d < 0),
            "n_zero": sum(1 for d in diffs_all if d == 0),
        }
        r = results[name]

    # Holm over the comparisons that were actually run: with fifteen
    # arm pairs, an unadjusted p of 0.03 is what chance alone gives.
    names = list(results)
    adjusted = holm([results[n]["sign_p"] for n in names])
    for name, adj in zip(names, adjusted):
        results[name]["sign_p_holm"] = adj

    for name in names:
        r = results[name]
        print("{:<26} {:>5} {:>5} {:>10.2f} {:>10} {:>9.6f} {:>9.6f} {:>10.6f} {:>12}".format(
            name, r["n_pairs"], r["n_zero"], r["mean_diff"] or 0.0,
            "{}/{}".format(r["n_pos"], r["n_neg"]), r["sign_p"],
            r["sign_p_holm"], r["sign_p_both_answered"],
            "[{:.2f}, {:.2f}]".format(r["mean_diff_ci95"][0], r["mean_diff_ci95"][1])))

    # Per-fixture utility table for the width ladder.
    print("\n== utility by fixture x arm")
    fixtures = sorted({row.get("fixture") for row in rows})
    arms = sorted(by_arm)
    print("fixture  " + "  ".join("{:<10}".format(a) for a in arms))
    for fx in fixtures:
        cells = []
        for arm in arms:
            us = [cell_utility(r) for r in by_arm[arm] if r.get("fixture") == fx]
            us = [u for u in us if u is not None]
            cells.append("{:.1f}".format(sum(us) / len(us)) if us else "-")
        print("{:<8}  ".format(fx) + "  ".join("{:<10}".format(c) for c in cells))

    if args.out:
        payload = {
            "raw": os.path.abspath(args.raw),
            "cells_total": total_rows,
            "transport_errors": len(transport_errors),
            "judge_degraded": len(judge_degraded),
            "arms": arm_stats,
            "comparisons": results,
        }
        with open(args.out, "w", encoding="utf-8") as handle:
            json.dump(payload, handle, ensure_ascii=False, indent=2, sort_keys=True)
        print("\nwrote {}".format(args.out))


if __name__ == "__main__":
    main()
