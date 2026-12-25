#!/usr/bin/env python3
"""Extended analysis of the merged-answer eval, computed from the raw JSONL.

The summary that `run_merge_quality.py` writes treats every run as
independent. It is not: the repeats of one fixture share the same task and the
same frozen branches, so the fixture is the unit of independence. This script
recomputes the numbers with that in mind and reports the two things the first
summary could not:

  * answer availability per arm with a Wilson interval, and the paired risk
    difference with an exact McNemar test;
  * a cluster bootstrap over fixtures, because the fixtures are the clusters.

It also reports the minimum detectable effect (MDE) for the paired rubric
difference, so "no significant difference" is not mistaken for "equivalent".

Usage:
  analyze_extended.py <raw.jsonl> [<raw2.jsonl> ...]
"""

import collections
import json
import math
import random
import statistics
import sys

ARMS = ["w2-noobj", "w2-obj", "w4-noobj", "w4-obj"]


# --------------------------------------------------------------------------
def wilson(k, n, z=1.959963985):
    """Wilson score interval for a proportion, in percent."""
    if n == 0:
        return (0.0, 0.0)
    p = k / n
    denom = 1.0 + z * z / n
    centre = (p + z * z / (2 * n)) / denom
    half = z * math.sqrt(p * (1 - p) / n + z * z / (4 * n * n)) / denom
    return (100 * (centre - half), 100 * (centre + half))


def mcnemar_exact(b, c):
    """Two-sided exact McNemar on the discordant pairs."""
    n = b + c
    if n == 0:
        return 1.0
    smaller = min(b, c)
    tail = sum(math.comb(n, k) for k in range(smaller + 1))
    return min(1.0, 2.0 * tail / (2 ** n))


def sign_test(diffs):
    pos = sum(1 for d in diffs if d > 0)
    neg = sum(1 for d in diffs if d < 0)
    ties = len(diffs) - pos - neg
    n = pos + neg
    if n == 0:
        return {"n": 0, "pos": 0, "neg": 0, "ties": ties, "p": 1.0}
    smaller = min(pos, neg)
    tail = sum(math.comb(n, k) for k in range(smaller + 1))
    return {
        "n": n, "pos": pos, "neg": neg, "ties": ties,
        "p": round(min(1.0, 2.0 * tail / (2 ** n)), 6),
    }


def holm(pvalues):
    items = sorted(pvalues.items(), key=lambda kv: kv[1])
    m = len(items)
    out = {}
    running = 0.0
    for index, (key, value) in enumerate(items):
        running = max(running, min(1.0, (m - index) * value))
        out[key] = round(running, 6)
    return out


def load(paths):
    rows = []
    for path in paths:
        with open(path, encoding="utf-8") as handle:
            for line in handle:
                line = line.strip()
                if line:
                    rows.append(json.loads(line))
    return rows


def index_rows(rows):
    """(fixture, repeat) -> {arm: row}. Only rows without a harness error."""
    table = collections.defaultdict(dict)
    for row in rows:
        if "error" in row:
            continue
        key = (row.get("fixture", 0), row.get("repeat", 0))
        table[key][row["arm"]] = row
    return table


def has_answer(row):
    """An answer exists unless the red team killed every branch.

    A missing answer is an outcome of the arm, not missing data: it stays in
    the denominator.
    """
    if row.get("no_answer") or row.get("merge_empty"):
        return 0
    if row.get("merged_answer"):
        return 1
    return 0


# --------------------------------------------------------------------------
def arm_table(table):
    out = {}
    for arm in ARMS:
        rows = [table[key][arm] for key in sorted(table) if arm in table[key]]
        if not rows:
            continue
        answered = [has_answer(r) for r in rows]
        k = sum(answered)
        n = len(rows)
        lo, hi = wilson(k, n)
        cond = [r["rubric_total"] for r in rows
                if r.get("rubric_total") is not None and has_answer(r)]
        allsc = [(r["rubric_total"] if r.get("rubric_total") is not None else 0.0)
                 for r in rows]
        fixtures = sorted({key[0] for key in table if arm in table[key]})
        per_fixture = {}
        for fix in fixtures:
            frows = [table[key][arm] for key in table
                     if key[0] == fix and arm in table[key]]
            fk = sum(has_answer(r) for r in frows)
            per_fixture[fix] = fk / len(frows) if frows else None
        out[arm] = {
            "n": n,
            "fixtures": len(fixtures),
            "answer_available": k,
            "answer_rate_pct": round(100 * k / n, 1),
            "wilson95_pct": [round(lo, 1), round(hi, 1)],
            "no_answer": n - k,
            "rubric_cond_n": len(cond),
            "rubric_cond_median": round(statistics.median(cond), 2) if cond else None,
            "rubric_cond_mean": round(statistics.mean(cond), 2) if cond else None,
            "rubric_all_mean": round(statistics.mean(allsc), 2) if allsc else None,
            "rubric_all_median": round(statistics.median(allsc), 2) if allsc else None,
            "answer_rate_per_fixture": {str(k2): round(v, 3) for k2, v in per_fixture.items()},
            "merge_degraded": sum(1 for r in rows if r.get("merge_degraded")),
            "kept_empty": sum(1 for r in rows if r.get("kept_empty")),
            "harness_errors": 0,
        }
    return out


def paired_answer(table, arm_a, arm_b):
    keys = sorted(k for k in table if arm_a in table[k] and arm_b in table[k])
    if not keys:
        return None
    diffs = []
    b = c = 0
    for key in keys:
        a = has_answer(table[key][arm_a])
        bb = has_answer(table[key][arm_b])
        diffs.append(a - bb)
        if a == 1 and bb == 0:
            b += 1
        elif a == 0 and bb == 1:
            c += 1
    n = len(diffs)
    mean = sum(diffs) / n
    var = sum((d - mean) ** 2 for d in diffs) / (n - 1) if n > 1 else 0.0
    se = math.sqrt(var / n)
    return {
        "n": n,
        "a_only": b,
        "b_only": c,
        "discordant": b + c,
        "p_exact_mcnemar": round(mcnemar_exact(b, c), 6),
        "risk_diff_pct": round(100 * mean, 2),
        "risk_diff_ci95_pct": [round(100 * (mean - 1.96 * se), 2),
                               round(100 * (mean + 1.96 * se), 2)],
    }


def paired_rubric(table, arm_a, arm_b, seed=20261225, boots=4000):
    """Paired rubric difference: sign test + cluster bootstrap over fixtures.

    The bootstrap resamples FIXTURES, not runs, because the repeats of one
    fixture are not independent of each other.
    """
    keys = sorted(k for k in table if arm_a in table[k] and arm_b in table[k])
    pairs = []
    for key in keys:
        a = table[key][arm_a]
        b = table[key][arm_b]
        if a.get("rubric_total") is None or b.get("rubric_total") is None:
            continue
        if not has_answer(a) or not has_answer(b):
            continue
        pairs.append((key, a["rubric_total"], b["rubric_total"]))
    if not pairs:
        return None
    diffs = [x - y for _, x, y in pairs]
    result = {
        "n_pairs_conditional": len(pairs),
        "mean_diff": round(statistics.mean(diffs), 3),
        "median_diff": round(statistics.median(diffs), 3),
        "sign_test": sign_test(diffs),
        "mde_95pct_halfwidth": None,
        "cluster_bootstrap_ci": None,
    }
    if len(diffs) > 1:
        sd = statistics.stdev(diffs)
        result["mde_95pct_halfwidth"] = round(1.96 * sd / math.sqrt(len(diffs)), 2)
    by_fixture = collections.defaultdict(list)
    for key, x, y in pairs:
        by_fixture[key[0]].append(x - y)
    fixtures = sorted(by_fixture)
    if len(fixtures) >= 2:
        rng = random.Random(seed)
        means = []
        for _ in range(boots):
            picks = [fixtures[rng.randrange(len(fixtures))] for _ in fixtures]
            vals = [d for f in picks for d in by_fixture[f]]
            if vals:
                means.append(statistics.mean(vals))
        means.sort()
        lo = means[int(0.025 * (len(means) - 1))]
        hi = means[int(0.975 * (len(means) - 1))]
        result["cluster_bootstrap_ci"] = [round(lo, 3), round(hi, 3)]
        result["cluster_bootstrap_fixtures"] = len(fixtures)
    return result


# --------------------------------------------------------------------------
def main(argv):
    if len(argv) < 2:
        print(__doc__)
        return 2
    paths = argv[1:]
    rows = load(paths)
    table = index_rows(rows)

    print("raw rows: {}   usable (no harness error): {}".format(
        len(rows), sum(len(v) for v in table.values())))
    print("fixtures: {}   (fixture, repeat) cells: {}\n".format(
        len({k[0] for k in table}), len(table)))

    print("=== answer availability per arm (no-answer counts as an outcome) ===")
    arms = arm_table(table)
    for arm in ARMS:
        if arm not in arms:
            continue
        a = arms[arm]
        print("{:10s} n={:3d} fixtures={:2d}  answer {}/{} = {:5.1f}%  Wilson95 [{:.1f}, {:.1f}]"
              .format(arm, a["n"], a["fixtures"], a["answer_available"], a["n"],
                      a["answer_rate_pct"], a["wilson95_pct"][0], a["wilson95_pct"][1]))
        print("{:10s} rubric conditional n={:3d} median={} mean={} | all-runs mean={} median={}"
              .format("", a["rubric_cond_n"], a["rubric_cond_median"],
                      a["rubric_cond_mean"], a["rubric_all_mean"], a["rubric_all_median"]))
        print("{:10s} per-fixture answer rate: {}".format("", a["answer_rate_per_fixture"]))

    print("\n=== paired answer availability (exact McNemar) ===")
    comparisons = [("w4-obj", "w2-obj"), ("w4-obj", "w2-noobj"), ("w4-obj", "w4-noobj"),
                   ("w2-obj", "w2-noobj"), ("w4-noobj", "w2-noobj")]
    answer_tests = {}
    for a, b in comparisons:
        res = paired_answer(table, a, b)
        if not res:
            continue
        answer_tests["{} vs {}".format(a, b)] = res
        print("{:22s} n={:3d} discordant={:2d} ({} only={}, {} only={}) RD={:+.1f}pp CI95 [{:+.1f}, {:+.1f}] p={}"
              .format(a + " vs " + b, res["n"], res["discordant"], a, res["a_only"],
                      b, res["b_only"], res["risk_diff_pct"],
                      res["risk_diff_ci95_pct"][0], res["risk_diff_ci95_pct"][1],
                      res["p_exact_mcnemar"]))
    print("Holm-adjusted:", holm({k: v["p_exact_mcnemar"] for k, v in answer_tests.items()}))

    print("\n=== paired rubric (conditional on both arms having an answer) ===")
    for a, b in comparisons:
        res = paired_rubric(table, a, b)
        if not res:
            continue
        st = res["sign_test"]
        cb = res["cluster_bootstrap_ci"]
        print("{:22s} n={:3d} mean diff={:+.2f} median={:+.2f} sign p={} | cluster-bootstrap CI {} | MDE±{}"
              .format(a + " vs " + b, res["n_pairs_conditional"], res["mean_diff"],
                      res["median_diff"], st["p"], cb, res["mde_95pct_halfwidth"]))

    print("\n=== per-fixture rubric (conditional) ===")
    for arm in ARMS:
        vals = []
        for fix in sorted({k[0] for k in table}):
            rows_f = [table[key][arm] for key in table
                      if key[0] == fix and arm in table[key]
                      and has_answer(table[key][arm])
                      and table[key][arm].get("rubric_total") is not None]
            if rows_f:
                vals.append((fix, round(statistics.mean(r["rubric_total"] for r in rows_f), 1)))
        print("{:10s} {}".format(arm, vals))

    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
