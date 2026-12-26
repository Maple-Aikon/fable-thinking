#!/usr/bin/env python3
"""Does the red team kill the RIGHT branches, or the wrong ones?

The width ladder measures what the red team's kill decision DOES to the
final answer.  It does not say whether the branches it killed were the
ones that deserved to die.  This is that question.

The two failure modes are opposite and both bad:
  - a red team that kills everything  -> availability collapses
  - a red team that kills nothing     -> pruning is decoration
  - a red team that kills the WRONG branches -> the surviving set is
    the weak half, and widening the fan-out makes it worse

There is a way to separate them that needs no new model call, because
the fixture already carries a per-branch score from the solve that
produced it (score.total, from the LLM judge).  That score is an
INDEPENDENT label of which branch is strong; the red team's kill
decision is what we are testing.  So:

  for every branch the red team was shown, was it killed?
  compare the kill rate of the strongest branch it saw against the
  kill rate of the weakest one.

Two ranks are reported, and they are not the same thing:
  - absolute rank: the branch's rank by score among ALL branches of the
    fixture.  This is the honest "is this a good branch" label.
  - shortlist rank: the branch's position within the shortlist the red
    team was shown, best first.  The shortlist is a slice of a
    permutation (the ladder rotates the order to cancel position
    effects), so this rank is relative to what the red team happened to
    see.

The unit of the independent analysis is the FIXTURE, not the turn.
Turns inside one fixture share the same branches and the same
underlying task, so they are pseudo-replications; every test here is a
sign test on the per-fixture differences.

Usage:  analyze_kill_precision.py <raw.jsonl> [--fixtures DIR]
"""

from __future__ import annotations

import argparse
import collections
import json
import math
import os
import statistics
import sys


def load_scores(fixtures_dir, fixture_name):
    """The per-branch scores recorded when the fixture was solved."""
    path = os.path.join(fixtures_dir, fixture_name, "solve.json")
    with open(path, encoding="utf-8") as handle:
        raw = json.load(handle)
    return {s["branch_id"]: s["total"] for s in raw["scores"]}


def exact_sign_p(wins, n):
    """Two-sided exact sign test on `wins` successes out of `n`."""
    if n == 0:
        return 1.0
    k = min(wins, n - wins)
    tail = sum(math.comb(n, i) for i in range(0, k + 1))
    return min(1.0, 2.0 * tail / (2.0 ** n))


def main(argv):
    ap = argparse.ArgumentParser()
    ap.add_argument("raw", help="raw.jsonl from run_width_ladder_merge.py")
    ap.add_argument("--fixtures", default="/tmp/ab/fx2",
                    help="directory holding <fixture>/solve.json")
    args = ap.parse_args(argv)

    with open(args.raw, encoding="utf-8") as handle:
        rows = [json.loads(line) for line in handle if line.strip()]
    ok = [r for r in rows if not r.get("error")]

    print("turns: {} total, {} usable, {} errors".format(
        len(rows), len(ok), len(rows) - len(ok)))
    judges = collections.Counter(r.get("judge_model") for r in rows)
    if len(judges) > 1:
        print("!! more than one judge in this file: {}".format(
            dict(judges)))
        print("   kill precision does NOT depend on the judge, but any")
        print("   utility number read from this file does.")

    scores = {}
    # per fixture: kill count and exposure count, by absolute rank
    by_abs = collections.defaultdict(lambda: {"kill": collections.Counter(),
                                              "n": collections.Counter()})
    by_short = collections.defaultdict(lambda: {"kill": collections.Counter(),
                                                "n": collections.Counter()})
    kept_scores = collections.defaultdict(list)
    killed_scores = collections.defaultdict(list)
    # by width: kill count and exposure count, by shortlist rank
    wid_stat = collections.defaultdict(lambda: {"kill": collections.Counter(),
                                                "n": collections.Counter()})
    # per (fixture, width): strong-half and weak-half kill counts
    half_stat = {}
    # per fixture: kill count by index in the prompt (position bias)
    pos_stat = collections.defaultdict(lambda: {"kill": collections.Counter(),
                                                "n": collections.Counter()})

    for r in ok:
        name = r["fixture"]
        if name not in scores:
            scores[name] = load_scores(args.fixtures, name)
        sc = scores[name]
        shown = r.get("shown") or []
        if len(shown) < 2:
            continue
        killed = set(r.get("killed_ids") or [])
        # absolute rank among all branches of the fixture, best first
        abs_order = sorted(sc, key=lambda b: -sc[b])
        abs_rank = {b: i for i, b in enumerate(abs_order)}
        # position within the shortlist, best first
        short_order = sorted(shown, key=lambda b: -sc[b])
        short_rank = {b: i for i, b in enumerate(short_order)}
        width = r.get("width")
        for b in shown:
            by_abs[name]["n"][abs_rank[b]] += 1
            by_short[name]["n"][short_rank[b]] += 1
            wid_stat[width]["n"][short_rank[b]] += 1
            if b in killed:
                by_abs[name]["kill"][abs_rank[b]] += 1
                by_short[name]["kill"][short_rank[b]] += 1
                wid_stat[width]["kill"][short_rank[b]] += 1
                killed_scores[name].append(sc[b])

        # strong half vs weak half of the shortlist
        half = len(short_order) // 2
        nk = kk = nb = kb = 0
        for i, b in enumerate(short_order):
            if i < half:
                nk += 1
                kk += 1 if b in killed else 0
            else:
                nb += 1
                kb += 1 if b in killed else 0
        key = (name, width)
        if key in half_stat:
            prev = half_stat[key]
            half_stat[key] = (prev[0] + nk, prev[1] + kk,
                              prev[2] + nb, prev[3] + kb)
        else:
            half_stat[key] = (nk, kk, nb, kb)

        # position in the prompt
        for idx, b in enumerate(shown):
            pos_stat[name]["n"][idx] += 1
            if b in killed:
                pos_stat[name]["kill"][idx] += 1
            else:
                kept_scores[name].append(sc[b])

    fixtures = sorted(by_abs)

    print()
    print("=== kill rate by ABSOLUTE rank (0 = strongest branch of the fixture) ===")
    print("{:<20s} {}".format("fixture", "  ".join(
        "r{}".format(i) for i in range(6))))
    for name in fixtures:
        cells = []
        for rank in range(6):
            n = by_abs[name]["n"][rank]
            k = by_abs[name]["kill"][rank]
            cells.append("{:.2f}".format(k / n) if n else "  - ")
        print("{:<20s} {}".format(name, "  ".join(cells)))

    print()
    print("=== kill rate by SHORTLIST rank (0 = strongest the red team saw) ===")
    print("{:<20s} {}".format("fixture", "  ".join(
        "r{}".format(i) for i in range(6))))
    for name in fixtures:
        cells = []
        for rank in range(6):
            n = by_short[name]["n"][rank]
            k = by_short[name]["kill"][rank]
            cells.append("{:.2f}".format(k / n) if n else "  - ")
        print("{:<20s} {}".format(name, "  ".join(cells)))

    print()
    print("=== sign tests, per fixture ===")
    for label, table in (("absolute", by_abs), ("shortlist", by_short)):
        ranks = sorted({r for name in fixtures for r in table[name]["n"]})
        for a in range(len(ranks)):
            for b in range(a + 1, len(ranks)):
                ra, rb = ranks[a], ranks[b]
                wins = ties = 0
                for name in fixtures:
                    na = table[name]["n"][ra]
                    nb = table[name]["n"][rb]
                    if na == 0 or nb == 0:
                        continue
                    ka = table[name]["kill"][ra] / na
                    kb = table[name]["kill"][rb] / nb
                    if ka < kb:
                        wins += 1
                    elif ka == kb:
                        ties += 1
                n = wins + ties
                if n == 0:
                    continue
                print("  {}: rank{} < rank{} : {}/{} fixtures (ties {}) "
                      "exact p = {:.4f}".format(
                          label, ra, rb, wins, n, ties,
                          exact_sign_p(wins, n)))

    print()
    print("=== does the red team keep the stronger half? ===")
    print("{:<20s} {:>9s} {:>9s} {:>8s}".format(
        "fixture", "mean_kept", "mean_kill", "delta"))
    deltas = []
    for name in fixtures:
        k = kept_scores[name]
        kl = killed_scores[name]
        if not k or not kl:
            continue
        mk = statistics.mean(k)
        mkl = statistics.mean(kl)
        deltas.append(mk - mkl)
        print("{:<20s} {:>9.1f} {:>9.1f} {:>8.1f}".format(
            name, mk, mkl, mk - mkl))
    if deltas:
        wins = sum(1 for d in deltas if d > 0)
        print()
        print("fixtures where kept scores higher than killed: {}/{}"
              .format(wins, len(deltas)))
        print("exact sign p = {:.4f}".format(exact_sign_p(wins, len(deltas))))
        print("mean delta = {:.1f} points".format(statistics.mean(deltas)))
        print("(delta near zero = the red team kills almost indiscriminately "
              "by score;")
        print(" delta large and positive = it protects the strong branches)")

    print()
    print("=== kill rate by SHORTLIST rank, split by width ===")
    print("this is the discrimination curve: a red team that knows which "
          "branch")
    print("is strong kills the strong branch less often than the weak one.")
    widths = sorted({t.get("width") for t in ok if t.get("width")})
    max_rank = 0
    for t in ok:
        if t.get("width") in widths:
            max_rank = max(max_rank, len(t.get("shown") or []))
    for w in widths:
        cells = []
        for rank in range(max_rank):
            n = wid_stat[w]["n"].get(rank, 0)
            k = wid_stat[w]["kill"].get(rank, 0)
            cells.append("r{}={:.2f}({})".format(rank, k / n, n) if n
                         else "r{}=  -  ".format(rank))
        print("  width={}: {}".format(w, "  ".join(cells)))

    print()
    print("=== strong half vs weak half of the shortlist ===")
    print("delta = kill-rate(strong half) - kill-rate(weak half)")
    print("delta > 0 = it protects the strong branches; delta < 0 = the "
          "strong")
    print("half dies just as often as the weak one.")
    half_by_width = {}
    for w in widths:
        deltas_w = []
        for name in fixtures:
            d = half_stat.get((name, w))
            if d is None:
                continue
            nk, kk, nb, kb = d
            if nk == 0 or nb == 0:
                continue
            deltas_w.append(kk / nk - kb / nb)
        if deltas_w:
            half_by_width[w] = deltas_w
            wins = sum(1 for x in deltas_w if x > 0)
            print("  width={}: mean delta = {:+.3f}  ({}/{} fixtures with "
                  "delta > 0, exact p = {:.4f})".format(
                      w, statistics.mean(deltas_w), wins, len(deltas_w),
                      exact_sign_p(wins, len(deltas_w))))

    print()
    print("=== position bias: kill rate by index in the prompt ===")
    print("the ladder rotates 8 layouts, so a position effect should "
          "cancel out")
    print("if the rotation does its job.")
    pos_fixtures = sorted({name for name in fixtures
                           if pos_stat[name]["n"].get(0, 0) > 0})
    for idx in sorted({i for name in fixtures
                       for i in pos_stat[name]["n"]}):
        n = sum(pos_stat[name]["n"].get(idx, 0) for name in fixtures)
        k = sum(pos_stat[name]["kill"].get(idx, 0) for name in fixtures)
        if n:
            print("  pos{}: {:.3f}  (n={})".format(idx, k / n, n))
    wins = ties = 0
    for name in pos_fixtures:
        n0 = pos_stat[name]["n"].get(0, 0)
        n1 = pos_stat[name]["n"].get(1, 0)
        if n0 == 0 or n1 == 0:
            continue
        a = pos_stat[name]["kill"].get(0, 0) / n0
        b = pos_stat[name]["kill"].get(1, 0) / n1
        if a < b:
            wins += 1
        elif a == b:
            ties += 1
    n = wins + ties
    if n:
        print("  pos0 kill < pos1 kill: {}/{} fixtures (ties {}) exact "
              "p = {:.4f}".format(wins, n, ties, exact_sign_p(wins, n)))

    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
