#!/usr/bin/env python3
"""Analyse the merge-quality ladder.

The width ladder on its own measures the red team: how many branches it
kills, and whether it kills the weak ones.  That is the mechanism, not
the outcome.  The question that actually matters for production is
what the WIDTH does to the ANSWER.

So this analysis works on the merged answer of each cell:

  * the rubric score of the merged answer, where a higher score is a
    better answer, judged by a model from a different family than the
    one that did the merge,
  * whether the caveats of the surviving branches survived the merge
    (a merge that drops the objections it was given has thrown away the
    red team's work), and
  * the floor check, which is the deterministic part: does the answer
    still answer the question that was asked.

The width comparison is paired: the same fixture, the same layout, the
same repeat, the two widths compared cell by cell.  A cell that had no
answer at all (the red team killed everything, so there was nothing to
merge) counts as zero in the utility analysis, because that is what a
user would get.  It is reported separately from the rubric comparison,
where a cell without an answer cannot be scored.

Usage:
  analyze_width_ladder_merge.py RAW.jsonl [--out ANALYSIS.txt]
"""

import argparse
import collections
import json
import math
import random
import sys

WIDTHS = (2, 3, 4)


def sign_test(diffs):
    positive = sum(1 for d in diffs if d > 0)
    negative = sum(1 for d in diffs if d < 0)
    zero = len(diffs) - positive - negative
    n = positive + negative
    if n == 0:
        return positive, negative, zero, 1.0
    k = min(positive, negative)
    tail = sum(math.comb(n, i) for i in range(k + 1))
    return positive, negative, zero, min(1.0, 2.0 * tail / (2.0 ** n))


def bootstrap_ci(values, rounds=10000, seed=20261226):
    if not values:
        return None, None
    rng = random.Random(seed)
    n = len(values)
    means = []
    for _ in range(rounds):
        total = 0.0
        for _ in range(n):
            total += values[rng.randrange(n)]
        means.append(total / n)
    means.sort()
    return means[int(0.025 * rounds)], means[min(rounds - 1, int(0.975 * rounds))]


def mcnemar(pairs):
    """Exact McNemar on paired counts (b, c)."""
    n = b + c
    if n == 0:
        return b, c, 1.0
    k = min(b, c)
    tail = sum(math.comb(n, i) for i in range(k + 1))
    return b, c, min(1.0, 2.0 * tail / (2.0 ** n))


def load(path):
    rows = []
    for line in open(path, encoding="utf-8"):
        line = line.strip()
        if not line:
            continue
        try:
            rows.append(json.loads(line))
        except ValueError:
            continue
    return rows


def key_of(row):
    return (row.get("fixture"), row.get("layout"), row.get("repeat"))


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("raw", help="the JSONL file the merge ladder wrote")
    ap.add_argument("--out", help="where to write the analysis")
    args = ap.parse_args()

    rows = load(args.raw)
    out = []

    def say(line=""):
        out.append(line)

    say("merge-quality width ladder analysis")
    say("source: {}".format(args.raw))
    say("rows: {}".format(len(rows)))
    say()

    failed = [r for r in rows if r.get("error")]
    good = [r for r in rows if not r.get("error")]
    if failed:
        say("failed cells by reason:")
        for reason, count in collections.Counter(
                str(r.get("error"))[:70] for r in failed).most_common():
            say("  {:4d}  {}".format(count, reason))
        say()

    # ---- availability ----------------------------------------------------
    say("availability per width (a cell with no answer is a real outcome)")
    say("{:<6} {:>7} {:>13} {:>13} {:>12} {:>10}".format(
        "width", "cells", "no answer", "merge failed", "scored", "merge-empty"))
    for width in WIDTHS:
        cells = [r for r in good if r["width"] == width]
        if not cells:
            continue
        no_answer = sum(1 for r in cells if r.get("no_answer"))
        merge_failed = sum(1 for r in cells if r.get("merge_degraded"))
        scored = sum(1 for r in cells if r.get("rubric_total") is not None)
        merge_empty = sum(1 for r in cells if r.get("merge_empty"))
        say("{:<6} {:>7} {:>13} {:>13} {:>12} {:>10}".format(
            width, len(cells), no_answer, merge_failed, scored, merge_empty))
    say()

    # ---- rubric score ----------------------------------------------------
    say("rubric score of the merged answer (higher is better)")
    say("{:<6} {:>7} {:>10} {:>10} {:>10} {:>10}".format(
        "width", "scored", "mean", "sd", "median", "min-max"))
    for width in WIDTHS:
        cells = [r for r in good if r["width"] == width and r.get("rubric_total") is not None]
        if not cells:
            continue
        values = sorted(r["rubric_total"] for r in cells)
        mean = sum(values) / len(values)
        sd = (sum((v - mean) ** 2 for v in values) / (len(values) - 1)) ** 0.5 if len(values) > 1 else 0.0
        median = values[len(values) // 2]
        say("{:<6} {:>7} {:>10.1f} {:>10.1f} {:>10.1f} {:>10}".format(
            width, len(cells), mean, sd, median,
            "{:.0f}-{:.0f}".format(values[0], values[-1])))
    say()

    # ---- per fixture -----------------------------------------------------
    fixtures = sorted({r["fixture"] for r in good})
    say("mean rubric score per fixture, and the shift w4 - w2")
    say("{:<22}".format("fixture") + "".join(
        "{:>8}".format("w{}".format(w)) for w in WIDTHS) + "{:>12}{:>10}".format("w4-w2", "n"))
    shifts = []
    for fixture in fixtures:
        line = "{:<22}".format(fixture)
        rates = {}
        for width in WIDTHS:
            cells = [r for r in good
                     if r["fixture"] == fixture and r["width"] == width
                     and r.get("rubric_total") is not None]
            rates[width] = (sum(r["rubric_total"] for r in cells) / len(cells)) if cells else None
            line += "{:>8}".format("{:.1f}".format(rates[width]) if rates[width] is not None else "-")
        pair = [r for r in good if r["fixture"] == fixture and r["width"] == 4
                and r.get("rubric_total") is not None]
        pair2 = [r for r in good if r["fixture"] == fixture and r["width"] == 2
                 and r.get("rubric_total") is not None]
        shift = None
        if pair and pair2:
            shift = (sum(r["rubric_total"] for r in pair) / len(pair)
                     - sum(r["rubric_total"] for r in pair2) / len(pair2))
            shifts.append(shift)
        line += "{:>12}".format("{:+.1f}".format(shift) if shift is not None else "-")
        line += "{:>10}".format(min(len(pair), len(pair2)))
        say(line)
    if shifts:
        positive, negative, zero, p = sign_test(shifts)
        low, high = bootstrap_ci(shifts)
        say()
        say("w4 - w2 rubric shift per fixture: mean {:+.1f}, 95% CI [{:+.1f}, {:+.1f}]".format(
            sum(shifts) / len(shifts), low, high))
        say("  sign test: {} up / {} down / {} equal, exact p = {:.4f}".format(
            positive, negative, zero, p))
    say()

    # ---- paired comparison, cell by cell ---------------------------------
    say("paired comparison on the same fixture + layout + repeat")
    for wide, narrow in ((4, 2), (3, 2), (4, 3)):
        index = {}
        for row in good:
            if row["width"] == wide and row.get("rubric_total") is not None:
                index.setdefault(key_of(row), {})["wide"] = row
            if row["width"] == narrow and row.get("rubric_total") is not None:
                index.setdefault(key_of(row), {})["narrow"] = row
        diffs = []
        wins = losses = ties = 0
        for entry in index.values():
            if "wide" not in entry or "narrow" not in entry:
                continue
            d = entry["wide"]["rubric_total"] - entry["narrow"]["rubric_total"]
            diffs.append(d)
            if d > 0:
                wins += 1
            elif d < 0:
                losses += 1
            else:
                ties += 1
        if not diffs:
            continue
        low, high = bootstrap_ci(diffs)
        say("  w{} vs w{}: n={}, mean {:+.1f}, 95% CI [{:+.1f}, {:+.1f}], "
            "wins {} / losses {} / ties {}".format(
                wide, narrow, len(diffs), sum(diffs) / len(diffs), low, high,
                wins, losses, ties))
        positive, negative, zero, p = sign_test(diffs)
        say("    sign test: exact p = {:.4f}".format(p))
    say()

    # ---- utility: a cell with no answer counts as zero -------------------
    say("utility analysis: a cell with no answer scores zero")
    say("(this is what the user gets: no answer is worth nothing)")
    for width in WIDTHS:
        cells = [r for r in good if r["width"] == width]
        if not cells:
            continue
        total = 0.0
        for row in cells:
            if row.get("rubric_total") is not None:
                total += row["rubric_total"]
        say("  width {}: mean utility {:+.1f} over {} cells".format(
            width, total / len(cells), len(cells)))
    say()

    # ---- caveat retention ------------------------------------------------
    say("caveat retention: did the merge keep the objections it was given?")
    say("{:<6} {:>9} {:>15} {:>15}".format("width", "cells", "caveats given", "kept in answer"))
    for width in WIDTHS:
        cells = [r for r in good if r["width"] == width and r.get("merge_caveats")]
        if not cells:
            continue
        given = sum(len(r["merge_caveats"]) for r in cells)
        kept = sum(r.get("caveats_kept", 0) for r in cells)
        say("{:<6} {:>9} {:>15} {:>15}".format(
            width, len(cells), given,
            "{:.1%}".format(kept / given) if given else "-"))
    say()

    # ---- the floor --------------------------------------------------------
    say("floor check (deterministic): did the answer still answer the question?")
    for width in WIDTHS:
        cells = [r for r in good if r["width"] == width and r.get("merge_floor")]
        if not cells:
            continue
        missing = sum(len(r["merge_floor"].get("missing") or []) for r in cells)
        say("  width {}: {} cells, {} missing ask terms in total".format(
            width, len(cells), missing))
    say()

    backends = collections.Counter(r.get("backend") for r in good)
    if backends:
        say("model that did the merge:")
        for name, count in backends.most_common():
            say("  {:4d}  {}".format(count, name))
        say()

    text = "\n".join(out) + "\n"
    if args.out:
        with open(args.out, "w", encoding="utf-8") as handle:
            handle.write(text)
        print(text)
    else:
        sys.stdout.write(text)


if __name__ == "__main__":
    main()
