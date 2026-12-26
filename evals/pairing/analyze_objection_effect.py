#!/usr/bin/env python3
"""How much of the red team's decision comes from the judge's objection?

§3.2f.10 graded the red team against `scores[].total`, the label the
scoring judge wrote when the fixture was made. The fixture also carries
that judge's `killer` -- its objection to each branch -- and `goot
replay` puts the objection in the red team's prompt. The red team was
therefore being graded against a label it could read in its own prompt.

This script takes the two arms of the width ladder:

  obj    -- the objection is in the red team's prompt (production)
  noobj  -- `--no-objection`: the red team reads the branch on its own

and asks three questions.

  (1) Does the objection change the DECISION? Paired, cell by cell:
      the same fixture, layout, width and repeat, once with and once
      without the objection. How many branches does the red team kill?

  (2) Does the objection change the GRADE? The kill-precision
      measurement from §3.2f.10, run on each arm: does the red team
      still spare the strongest branch it sees?

  (3) Is the width effect the same in both arms? If opening the
      fan-out makes the red team kill more, does it do so with and
      without the objection? A width effect that only exists in one arm
      is a property of that arm.

Usage
-----
    python3 evals/pairing/analyze_objection_effect.py \
        --obj    /tmp/ab/wl-obj-fais/raw.jsonl \
        --noobj  /tmp/ab/wl-noobj-fais/raw.jsonl \
        --fixtures /tmp/ab/fx2

The fixtures directory is needed for the independent label: the score
of each branch, which only the fixture knows.
"""

import argparse
import collections
import json
import os
import statistics
import sys


def exact_sign_p(wins, n):
    """Two-sided exact sign test on n non-tied pairs."""
    if n == 0:
        return 1.0
    from math import comb
    k = min(wins, n - wins)
    tail = sum(comb(n, i) for i in range(0, k + 1)) / (2.0 ** n)
    return min(1.0, 2.0 * tail)


def load(path):
    rows = []
    with open(path, "r", encoding="utf-8") as handle:
        for line in handle:
            line = line.strip()
            if not line:
                continue
            try:
                rows.append(json.loads(line))
            except ValueError:
                continue
    return rows


def load_labels(fixtures_dir):
    """branch id -> score, per fixture."""
    labels = {}
    if not fixtures_dir or not os.path.isdir(fixtures_dir):
        return labels
    for name in sorted(os.listdir(fixtures_dir)):
        path = os.path.join(fixtures_dir, name, "solve.json")
        if not os.path.exists(path):
            continue
        try:
            fx = json.load(open(path, "r", encoding="utf-8"))
        except (OSError, ValueError):
            continue
        labels[name] = {s["branch_id"]: s["total"]
                        for s in (fx.get("scores") or [])}
    return labels


def cell_key(row):
    return (row.get("fixture"), row.get("layout"), row.get("width"),
            row.get("repeat"))


def usable(row):
    return (not row.get("error")) and row.get("shown") and \
        row.get("killed_ids") is not None


def arm_stats(rows, labels):
    """Per arm: kill rate by shortlist rank, by width, and the
    rank0-vs-rank2 sign test over fixtures."""
    by_fixture_rank = collections.defaultdict(
        lambda: collections.defaultdict(lambda: {"n": 0, "kill": 0}))
    by_width_rank = collections.defaultdict(
        lambda: collections.defaultdict(lambda: {"n": 0, "kill": 0}))
    widths = collections.Counter()

    for row in rows:
        if not usable(row):
            continue
        fx = row.get("fixture")
        sc = labels.get(fx)
        if not sc:
            continue
        shown = list(row["shown"])
        killed = set(row["killed_ids"])
        width = row.get("width")
        # rank inside the shortlist, strongest first by the fixture label
        order = sorted(shown, key=lambda b: -sc.get(b, 0))
        for rank, branch in enumerate(order):
            by_fixture_rank[fx][rank]["n"] += 1
            by_width_rank[width][rank]["n"] += 1
            if branch in killed:
                by_fixture_rank[fx][rank]["kill"] += 1
                by_width_rank[width][rank]["kill"] += 1
        widths[width] += 1

    # sign test: does rank0 get killed less often than rank2?
    wins = ties = 0
    for fx, ranks in by_fixture_rank.items():
        if 0 not in ranks or 2 not in ranks:
            continue
        r0, r2 = ranks[0], ranks[2]
        if r0["n"] == 0 or r2["n"] == 0:
            continue
        a = r0["kill"] / r0["n"]
        b = r2["kill"] / r2["n"]
        if a < b:
            wins += 1
        elif a == b:
            ties += 1
    n_pairs = wins + ties
    return {
        "rows": len(rows),
        "usable": sum(1 for r in rows if usable(r)),
        "widths": dict(widths),
        "by_width_rank": {w: {rank: dict(v) for rank, v in ranks.items()}
                          for w, ranks in by_width_rank.items()},
        "rank0_lt_rank2_wins": wins,
        "rank0_lt_rank2_ties": ties,
        "rank0_lt_rank2_p": exact_sign_p(wins, n_pairs),
    }


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--obj", required=True,
                    help="raw jsonl of the arm WITH the objection")
    ap.add_argument("--noobj", required=True,
                    help="raw jsonl of the arm WITHOUT the objection")
    ap.add_argument("--fixtures", default="",
                    help="directory of fixture folders (for the label)")
    args = ap.parse_args()

    labels = load_labels(args.fixtures)
    if not labels:
        print("no fixtures found; the label is needed", file=sys.stderr)
        return 2

    obj_rows = load(args.obj)
    noobj_rows = load(args.noobj)

    print("=== arms ===")
    for name, rows in (("obj", obj_rows), ("noobj", noobj_rows)):
        print("  {:6s} rows={} usable={}".format(
            name, len(rows), sum(1 for r in rows if usable(r))))

    # (1) paired decision difference
    obj_cells = {cell_key(r): r for r in obj_rows if usable(r)}
    noobj_cells = {cell_key(r): r for r in noobj_rows if usable(r)}
    shared = sorted(set(obj_cells) & set(noobj_cells))
    print()
    print("=== (1) does the objection change the decision? ===")
    print("  paired cells: {}".format(len(shared)))
    if shared:
        diffs = []
        kept_diff = 0
        for key in shared:
            a, b = obj_cells[key], noobj_cells[key]
            diffs.append(b["n_killed"] - a["n_killed"])
            if list(a.get("kept") or []) != list(b.get("kept") or []):
                kept_diff += 1
        bigger = sum(1 for d in diffs if d > 0)
        smaller = sum(1 for d in diffs if d < 0)
        same = sum(1 for d in diffs if d == 0)
        print("  mean Δ n_killed (noobj − obj) = {:+.3f}".format(
            statistics.mean(diffs)))
        print("  noobj kills more: {}  less: {}  same: {}".format(
            bigger, smaller, same))
        print("  survivor set differs: {}/{} cells".format(
            kept_diff, len(shared)))
        for width in sorted({k[2] for k in shared}):
            sub = [k for k in shared if k[2] == width]
            d = [noobj_cells[k]["n_killed"] - obj_cells[k]["n_killed"]
                 for k in sub]
            print("    width={}: n={} mean Δ={:+.3f} | obj mean n_killed="
                  "{:.2f} noobj={:.2f}".format(
                      width, len(d), statistics.mean(d),
                      statistics.mean([obj_cells[k]["n_killed"] for k in sub]),
                      statistics.mean([noobj_cells[k]["n_killed"] for k in sub])))

    # (2) does the grade change?
    print()
    print("=== (2) does the objection change the grade? ===")
    print("  (kill-precision: rank0 = strongest branch the red team saw)")
    for name, rows in (("obj", obj_rows), ("noobj", noobj_rows)):
        st = arm_stats(rows, labels)
        print("  {:6s} rank0 killed less than rank2: {}/{} fixtures "
              "(ties {}) exact p = {:.4f}".format(
                  name, st["rank0_lt_rank2_wins"],
                  st["rank0_lt_rank2_wins"] + st["rank0_lt_rank2_ties"],
                  st["rank0_lt_rank2_ties"], st["rank0_lt_rank2_p"]))
        for width in sorted(st["by_width_rank"]):
            cells = []
            for rank in sorted(st["by_width_rank"][width]):
                v = st["by_width_rank"][width][rank]
                if v["n"]:
                    cells.append("r{}={:.2f}({})".format(
                        rank, v["kill"] / v["n"], v["n"]))
                else:
                    cells.append("r{}=  -  ".format(rank))
            print("         width={}: {}".format(width, "  ".join(cells)))

    # (3) is the width effect the same in both arms?
    print()
    print("=== (3) is the width effect the same in both arms? ===")
    for name, rows in (("obj", obj_rows), ("noobj", noobj_rows)):
        st = arm_stats(rows, labels)
        print("  {:6s} all-killed rate by width:".format(name))
        for width in sorted(st["widths"]):
            cells = [r for r in rows
                     if usable(r) and r.get("width") == width]
            if not cells:
                continue
            killed = sum(1 for r in cells if r["n_killed"] >= width)
            print("         width={}: {:.3f}  (n={})".format(
                width, killed / len(cells), len(cells)))
    return 0


if __name__ == "__main__":
    sys.exit(main())
