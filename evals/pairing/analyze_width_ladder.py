#!/usr/bin/env python3
"""Analyse the width-ladder batch.

The ladder asks one question: does the red team get better or worse when
it sees more branches?  Two things could move the answer and neither is
the effect we are after:

  * the ORDER the branches are shown in (the first branch is shown
    first, and the red team reads the list from the top), and
  * the SET of branches it is shown (a wider set contains different
    text, and the text carries the quality).

The ladder is built so both are controlled:

  * eight layouts per fixture, each a different permutation of the
    four branches, balanced so every branch sits in every position
    twice, and
  * within a layout the widths are PREFIXES of the same layout, so
    width 2 sees the first two branches of the very same order that
    width 4 sees first.

With those two controls, the difference between widths is the width
itself and nothing else.  The analysis therefore reports:

  1. the kill rate per width, and the dose-response shape across
     width 2 -> 3 -> 4,
  2. the layout effect, which must be flat if the balance worked,
  3. the width effect per fixture, with an exact sign test and a
     bootstrap confidence interval, and
  4. whether the red team discriminates: the branches it kills should
     be the weaker ones if it is judging quality.

Usage:
  analyze_width_ladder.py RAW.jsonl [--out ANALYSIS.txt]
"""

import argparse
import collections
import json
import math
import os
import random
import sys

WIDTHS = (2, 3, 4)


def sign_test(diffs):
    """Exact two-sided sign test on a list of differences.

    The null hypothesis is that the sign of each difference is a coin
    flip.  With a small number of fixtures the normal approximation is
    wrong, so the exact binomial tail is used.
    """
    positive = sum(1 for d in diffs if d > 0)
    negative = sum(1 for d in diffs if d < 0)
    zero = len(diffs) - positive - negative
    n = positive + negative
    if n == 0:
        return positive, negative, zero, 1.0
    k = min(positive, negative)
    tail = 0.0
    for i in range(k + 1):
        tail += math.comb(n, i)
    p = min(1.0, 2.0 * tail / (2.0 ** n))
    return positive, negative, zero, p


def bootstrap_ci(values, rounds=10000, seed=20261226):
    """Percentile bootstrap of the mean of a list of numbers."""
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
    low = means[int(0.025 * rounds)]
    high = means[min(rounds - 1, int(0.975 * rounds))]
    return low, high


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


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("raw", help="the JSONL file the ladder wrote")
    ap.add_argument("--out", help="where to write the analysis")
    args = ap.parse_args()

    rows = load(args.raw)
    good = [r for r in rows if not r.get("error")]
    failed = [r for r in rows if r.get("error")]

    out = []
    def say(line=""):
        out.append(line)

    say("width ladder analysis")
    say("source: {}".format(args.raw))
    say("rows: {} (usable {} , failed {})".format(len(rows), len(good), len(failed)))
    say()

    if failed:
        say("failed cells by reason:")
        for reason, count in collections.Counter(
                str(r.get("error"))[:70] for r in failed).most_common():
            say("  {:4d}  {}".format(count, reason))
        say()

    # ---- per width ------------------------------------------------------
    by_width = collections.defaultdict(list)
    for row in good:
        by_width[row["width"]].append(row)

    say("kill rate per width (share of shown branches the red team killed)")
    say("{:<6} {:>7} {:>9} {:>9} {:>11} {:>10} {:>9}".format(
        "width", "cells", "kills", "shown", "kill/cand", "all-killed", "empty"))
    for width in WIDTHS:
        cells = by_width.get(width, [])
        if not cells:
            continue
        kills = sum(r.get("n_killed", 0) for r in cells)
        shown = sum(len(r.get("shown") or []) for r in cells)
        all_killed = sum(1 for r in cells if r.get("n_killed", 0) == len(r.get("shown") or []))
        empty = sum(1 for r in cells if r.get("kept_empty"))
        say("{:<6} {:>7} {:>9} {:>9} {:>11.3f} {:>10} {:>9}".format(
            width, len(cells), kills, shown,
            kills / shown if shown else 0.0,
            "{:.1%}".format(all_killed / len(cells)),
            "{:.1%}".format(empty / len(cells))))
    say()

    # ---- dose response --------------------------------------------------
    say("dose response: kill rate per candidate, by width, per fixture")
    fixtures = sorted({r["fixture"] for r in good})
    header = "{:<22}".format("fixture") + "".join(
        "{:>8}".format("w{}".format(w)) for w in WIDTHS) + "{:>12}".format("w4-w2")
    say(header)
    shifts = []
    for fixture in fixtures:
        line = "{:<22}".format(fixture)
        rates = {}
        for width in WIDTHS:
            cells = [r for r in good if r["fixture"] == fixture and r["width"] == width]
            kills = sum(r.get("n_killed", 0) for r in cells)
            shown = sum(len(r.get("shown") or []) for r in cells)
            rates[width] = kills / shown if shown else 0.0
            line += "{:>8.3f}".format(rates[width])
        shift = rates.get(4, 0.0) - rates.get(2, 0.0)
        shifts.append(shift)
        line += "{:>+12.3f}".format(shift)
        say(line)
    if shifts:
        positive, negative, zero, p = sign_test(shifts)
        low, high = bootstrap_ci(shifts)
        say()
        say("w4 - w2, per fixture: mean {:+.3f}, 95% CI [{:+.3f}, {:+.3f}]".format(
            sum(shifts) / len(shifts), low, high))
        say("  sign test: {} up / {} down / {} equal, exact p = {:.4f}".format(
            positive, negative, zero, p))
    say()

    # ---- layout effect --------------------------------------------------
    say("layout effect: is the order of the branches still moving the answer?")
    say("the balance should make this flat")
    for width in WIDTHS:
        cells = [r for r in good if r["width"] == width]
        if not cells:
            continue
        by_layout = collections.defaultdict(list)
        for row in cells:
            by_layout[row["layout"]].append(row.get("n_killed", 0) / max(1, len(row.get("shown") or [])))
        rates = [sum(v) / len(v) for v in by_layout.values() if v]
        if len(rates) < 2:
            continue
        mean = sum(rates) / len(rates)
        sd = (sum((r - mean) ** 2 for r in rates) / (len(rates) - 1)) ** 0.5 if len(rates) > 1 else 0.0
        say("  width {}: layout kill rate mean {:.3f}, sd {:.3f}, range {:.3f}".format(
            width, mean, sd, max(rates) - min(rates)))
    say()

    # ---- discrimination -------------------------------------------------
    say("does the red team kill the WEAKER branches?")
    say("(within a width-4 cell: the branches in the top half of the order")
    say(" against the branches in the bottom half)")
    top_rates = []
    bottom_rates = []
    for fixture in fixtures:
        for cell in [r for r in good if r["fixture"] == fixture and r["width"] == 4]:
            order = cell.get("shown") or []
            killed = set(cell.get("killed_ids") or [])
            if len(order) < 4:
                continue
            half = len(order) // 2
            top = order[:half]
            bottom = order[half:]
            top_rate = sum(1 for i in top if i in killed) / len(top)
            bottom_rate = sum(1 for i in bottom if i in killed) / len(bottom)
            top_rates.append(top_rate)
            bottom_rates.append(bottom_rate)
    if top_rates:
        diffs = [b - a for a, b in zip(top_rates, bottom_rates)]
        positive, negative, zero, p = sign_test(diffs)
        low, high = bootstrap_ci(diffs)
        say("  cells: {}".format(len(diffs)))
        say("  mean kill rate, top half {:.3f} vs bottom half {:.3f}".format(
            sum(top_rates) / len(top_rates), sum(bottom_rates) / len(bottom_rates)))
        say("  difference (bottom - top): mean {:+.3f}, 95% CI [{:+.3f}, {:+.3f}]".format(
            sum(diffs) / len(diffs), low, high))
        say("  sign test: {} up / {} down / {} equal, exact p = {:.4f}".format(
            positive, negative, zero, p))
    say()

    # ---- the model that actually answered --------------------------------
    backends = collections.Counter(r.get("backend") for r in good)
    if backends:
        say("model that answered each cell:")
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
