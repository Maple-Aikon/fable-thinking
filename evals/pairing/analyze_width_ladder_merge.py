#!/usr/bin/env python3
"""Analyse the width ladder WITH the merge step.

`analyze_width_ladder.py` reads a ladder where the red team's decision is
all that is measured: how many branches it killed, and which ones.  That
answers "what does the red team think" but not "what does the caller
get", and the two can point in opposite directions: a wider fan-out
gives the red team more to object to, so it kills more, and if it kills
everything there is no answer to score at all.

This analyser adds the consequence.  For every cell it reads two things
that the ladder deliberately keeps apart, because they have different
denominators:

  * availability - did the red team leave anything alive?  A cell where
    every branch was killed has no answer, so it cannot be scored.
  * utility - the rubric score of the merged answer, with a cell that
    has no answer counted as zero.  A missing answer is a failure, not
    an answer that happens to score zero, so it is not left out.

The unit of analysis is the FIXTURE, not the cell.  Cells within one
fixture share the same task and the same branches, so they are
replicates of one observation, not independent ones; the sign test is
therefore run over the per-fixture difference and the kill rate is
reported per width before the per-fixture effect.

Usage:
  analyze_width_ladder_merge.py <raw.jsonl> [--out analysis.txt]
"""

import argparse
import collections
import json
import math
import os
import statistics
import sys


def sign_test(diffs):
    """Exact two-sided sign test over the non-zero differences."""
    pos = sum(1 for d in diffs if d > 0)
    neg = sum(1 for d in diffs if d < 0)
    n = pos + neg
    if n == 0:
        return pos, neg, 1.0
    k = min(pos, neg)
    tail = sum(math.comb(n, i) for i in range(k + 1)) / (2 ** n)
    return pos, neg, min(1.0, 2 * tail)


def bootstrap_ci(values, rounds=10000, seed=20261226):
    """Percentile bootstrap CI of the mean."""
    if not values:
        return None, None
    if len(values) == 1:
        return values[0], values[0]
    import random

    rng = random.Random(seed)
    means = []
    for _ in range(rounds):
        sample = [values[rng.randrange(len(values))] for _ in values]
        means.append(sum(sample) / len(sample))
    means.sort()
    lo = means[int(0.025 * rounds)]
    hi = means[min(rounds - 1, int(0.975 * rounds))]
    return lo, hi


def load(path):
    rows = []
    with open(path, "r", encoding="utf-8") as handle:
        for line in handle:
            line = line.strip()
            if not line:
                continue
            try:
                rows.append(json.loads(line))
            except json.JSONDecodeError:
                continue
    return rows


def is_failure(row):
    """A cell that failed to produce anything at all, for any reason.

    A cell with no answer because the red team killed every branch is
    NOT a failure: that is the arm's outcome and it is what the
    availability column counts.  A cell that failed in transport is a
    failure and is dropped.
    """
    if row.get("error"):
        return True
    if row.get("red_team_degraded"):
        return True
    return False


def utility(row):
    """The rubric score of the answer, with a missing answer worth zero."""
    if row.get("no_answer") or row.get("merge_empty") or not row.get("merged_answer"):
        return 0.0
    total = row.get("rubric_total")
    return float(total) if total is not None else 0.0


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("raw", help="the JSONL file the merge ladder wrote")
    ap.add_argument("--out", help="where to write the analysis")
    args = ap.parse_args()

    rows = load(args.raw)
    out = []

    def say(line=""):
        out.append(line)
        print(line)

    say("source: {}".format(args.raw))
    say()

    good = [r for r in rows if not is_failure(r)]
    failed = [r for r in rows if is_failure(r)]
    say("rows: {}  usable: {}  transport failures: {}".format(
        len(rows), len(good), len(failed)))
    say()

    widths = sorted({r.get("width") for r in good if r.get("width")})
    fixtures = sorted({r.get("fixture") for r in good if r.get("fixture")})

    # ---- availability ----------------------------------------------------
    say("AVAILABILITY (the red team left something alive)")
    say("  width   all-killed          survived")
    for w in widths:
        c = [r for r in good if r.get("width") == w]
        if not c:
            continue
        dead = sum(1 for r in c if r.get("kept_empty"))
        say("  {:5d}   {:3d}/{:3d} = {:.3f}   {:3d}/{:3d} = {:.3f}".format(
            w, dead, len(c), dead / len(c),
            len(c) - dead, len(c), (len(c) - dead) / len(c)))
    say()

    # ---- utility ---------------------------------------------------------
    say("UTILITY (rubric score of the merged answer; no answer counts as 0)")
    say("  width   scored   mean     median")
    for w in widths:
        c = [r for r in good if r.get("width") == w]
        if not c:
            continue
        vals = [utility(r) for r in c]
        say("  {:5d}   {:3d}/{:3d}  {:6.1f}  {:6.1f}".format(
            w, sum(1 for v in vals if v > 0), len(c),
            statistics.mean(vals), statistics.median(vals)))
    say()

    # ---- per fixture -----------------------------------------------------
    def per_fixture(width, fn):
        out_map = {}
        for f in fixtures:
            c = [r for r in good if r.get("fixture") == f and r.get("width") == width]
            if c:
                out_map[f] = fn(c)
        return out_map

    def kill_rate(c):
        return sum(1 for r in c if r.get("kept_empty")) / len(c)

    def mean_utility(c):
        return statistics.mean([utility(r) for r in c])

    kills = {w: per_fixture(w, kill_rate) for w in widths}
    utils = {w: per_fixture(w, mean_utility) for w in widths}

    say("PER FIXTURE  (the unit of analysis: cells inside a fixture are")
    say("              replicates of one observation, not independent ones)")
    header = "  {:24s}".format("fixture")
    for w in widths:
        header += " {:>8s}".format("w{}".format(w))
    say(header)
    for f in fixtures:
        line = "  {:24s}".format(f)
        for w in widths:
            k = kills[w].get(f)
            u = utils[w].get(f)
            line += " {:>8s}".format(
                "{:.2f}/{:.1f}".format(k, u) if k is not None and u is not None else "n/a")
        say(line)
    say()

    # ---- the width effect, width by width --------------------------------
    say("WIDTH EFFECT  (exact sign test over the per-fixture difference)")
    pairs_to_test = [(widths[i], widths[i + 1]) for i in range(len(widths) - 1)]
    if len(widths) > 2:
        pairs_to_test.append((widths[0], widths[-1]))
    for lo, hi in pairs_to_test:
        shared = [f for f in fixtures if f in kills[lo] and f in kills[hi]]
        for label, table in (("kill rate", kills), ("utility", utils)):
            diffs = [table[hi][f] - table[lo][f] for f in shared]
            pos, neg, p = sign_test(diffs)
            mean = statistics.mean(diffs) if diffs else 0.0
            ci_lo, ci_hi = bootstrap_ci(diffs)
            say("  w{} -> w{}  {:10s}  w{} higher: {}/{}  w{} lower: {}/{}  "
                "mean {:+.3f}  CI [{:+.3f}; {:+.3f}]  p = {:.4f}".format(
                    lo, hi, label,
                    hi, pos, len(shared), lo, neg, len(shared),
                    mean, ci_lo if ci_lo is not None else 0.0,
                    ci_hi if ci_hi is not None else 0.0, p))
    say()

    # ---- is the dose-response monotone? ----------------------------------
    say("MONOTONE?")
    say("  the kill rate must not FALL as the width grows, and the utility")
    say("  must not RISE as the width grows: both would mean a wider fan-out")
    say("  bought something back.")
    for label, table, direction in (("kill rate", kills, "rising"),
                                    ("utility", utils, "falling")):
        seq = []
        for w in widths:
            vals = [table[w][f] for f in fixtures if f in table[w]]
            seq.append(statistics.mean(vals) if vals else None)
        pairs_ = [(seq[i], seq[i + 1]) for i in range(len(seq) - 1)
                  if seq[i] is not None and seq[i + 1] is not None]
        if direction == "rising":
            ok = all(a <= b for a, b in pairs_)
        else:
            ok = all(a >= b for a, b in pairs_)
        say("  {:10s}  {}  {}  (expect {})".format(
            label, " ".join("{:.3f}".format(v) if v is not None else "n/a" for v in seq),
            "monotone" if ok else "NOT monotone", direction))
    say()

    # ---- does availability buy quality? ----------------------------------
    say("AVAILABILITY vs UTILITY  (does a missing answer get paid back?)")
    pairs = []
    for f in fixtures:
        for w in widths:
            if f in kills[w] and f in utils[w]:
                pairs.append((1.0 - kills[w][f], utils[w][f]))
    if len(pairs) > 2:
        xs = [p[0] for p in pairs]
        ys = [p[1] for p in pairs]
        mx, my = statistics.mean(xs), statistics.mean(ys)
        sx = math.sqrt(sum((a - mx) ** 2 for a in xs))
        sy = math.sqrt(sum((b - my) ** 2 for b in ys))
        r = (sum((a - mx) * (b - my) for a, b in pairs) / (sx * sy)) if sx and sy else 0.0
        say("  corr(survived, utility) = {:+.3f}  over {} fixture-width cells".format(
            r, len(pairs)))
        say("  survived = 1 - kill rate, i.e. the share of cells that kept an")
        say("  answer.  A positive correlation means the two move together: an")
        say("  answer that is missing is a lost answer, not a trade for a better")
        say("  one.")
    say()

    # ---- what answered ----------------------------------------------------
    say("MODEL CONFIGURED FOR EACH CELL")
    backends = collections.Counter(r.get("merge_model") for r in good)
    for name, count in backends.most_common():
        say("  {:4d}  {}".format(count, name))
    say("  note: this is the alias that was ASKED for, not the backend instance")
    say("  that served the request - an alias can resolve to a different")
    say("  upstream instance from one call to the next.")
    say()

    text = "\n".join(out) + "\n"
    if args.out:
        with open(args.out, "w", encoding="utf-8") as handle:
            handle.write(text)
    else:
        sys.stdout.write(text)


if __name__ == "__main__":
    main()
