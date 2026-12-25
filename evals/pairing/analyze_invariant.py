#!/usr/bin/env python3
"""Does every branch that reached the merge pass the red team?

The production code says the shortlist must be `keep + 2` wide, because a
kill among the top `keep` should promote a branch the red team HAS
examined. `prune()` walks the whole score list, so a narrower shortlist
does not prevent an answer - it promotes an UNEXAMINED branch instead.

This measures that, per arm, from the raw batch:

    analyze_invariant.py RAW.jsonl --fixture-dir DIR [--fixture NAME=ID ...]

The fixture dir holds one directory per fixture; each has a solve.json
whose `scores` array gives the branch order the red team sees.
"""
import argparse
import glob
import math
import random
import json
import os
import statistics as st
from collections import Counter, defaultdict


def load_raw(path):
    rows = []
    with open(path, encoding="utf-8") as handle:
        for line in handle:
            line = line.strip()
            if line:
                rows.append(json.loads(line))
    return rows


def fixture_order(fixture_dir, index):
    """The branch order the red team sees: the score order, best first."""
    matches = sorted(glob.glob(os.path.join(fixture_dir, "*", "solve.json")))
    if not matches:
        raise SystemExit("no solve.json under " + fixture_dir)
    path = matches[int(index)]
    with open(path, encoding="utf-8") as handle:
        data = json.load(handle)
    order = [s["branch_id"] for s in data.get("scores", [])]
    return os.path.basename(os.path.dirname(path)), order


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("raw", help="the raw batch JSONL")
    parser.add_argument("--fixture-dir", required=True,
                        help="directory with one subdirectory per fixture, each holding solve.json")
    args = parser.parse_args()

    rows = load_raw(args.raw)
    orders = {}
    for r in rows:
        key = str(r.get("fixture"))
        if key not in orders:
            orders[key] = fixture_order(args.fixture_dir, key)

    per_arm = defaultdict(lambda: {"runs": 0, "unseen_branches": 0, "seen_branches": 0,
                                   "runs_with_unseen": 0, "emptied": 0})
    for r in rows:
        arm = r["arm"]
        bucket = per_arm[arm]
        bucket["runs"] += 1
        if r.get("kept_empty"):
            bucket["emptied"] += 1
        _, order = orders[str(r.get("fixture"))]
        shortlist = set(order[: r.get("width") or len(order)])
        kept = r.get("kept") or []
        unseen = [b for b in kept if b not in shortlist]
        bucket["unseen_branches"] += len(unseen)
        bucket["seen_branches"] += len(kept) - len(unseen)
        if unseen:
            bucket["runs_with_unseen"] += 1

    print("raw rows: {}".format(len(rows)))
    print("fixtures: {}".format(len(orders)))
    print()
    print("=== the invariant: every merged branch should have been seen by the red team ===")
    print("{:<11s} {:>6s} {:>14s} {:>16s} {:>14s} {:>10s}".format(
        "arm", "runs", "unexamined", "runs w/ >=1", "all-killed", "kept/run"))
    for arm in sorted(per_arm):
        b = per_arm[arm]
        total = b["unseen_branches"] + b["seen_branches"]
        share = b["unseen_branches"] / total if total else 0.0
        print("{:<11s} {:>6d} {:>7d} ({:4.1%}) {:>7d} ({:4.1%}) {:>13d} {:>10.2f}".format(
            arm, b["runs"], b["unseen_branches"], share,
            b["runs_with_unseen"], b["runs_with_unseen"] / b["runs"],
            b["emptied"], total / b["runs"]))

    print()
    print("A non-zero 'unexamined' column means the arm merged in material the red")
    print("team never saw - the exact anti-pattern the production comment warns")
    print("about. The production configuration (shortlist = keep + 2, objection on)")
    print("is the arm with the widest shortlist.")

    print()
    print("=== paired, at the production width: objection on vs off ===")
    print("    The two arms differ only in whether the judge's objection travels")
    print("    with each branch, so this is the clean contrast: same width, same")
    print("    branches, same scores.")
    cells = defaultdict(dict)
    for r in rows:
        cells[(str(r.get("fixture")), r.get("repeat"))][r["arm"]] = r

    def sign_flip(values):
        """Two-sided exact sign-flip p on paired differences (ties dropped)."""
        vals = [v for v in values if v != 0]
        n = len(vals)
        if n == 0:
            return 1.0
        k = sum(1 for v in vals if v < 0)
        tail = sum(math.comb(n, i) for i in range(min(k, n - k) + 1))
        return min(1.0, 2.0 * tail / (2 ** n))

    def bootstrap(clusters):
        rng = random.Random(11)
        samples = []
        for _ in range(4000):
            picked = [rng.choice(clusters) for _ in clusters]
            samples.append(sum(picked) / len(picked))
        samples.sort()
        return samples[int(0.025 * len(samples))], samples[int(0.975 * len(samples)) - 1]

    metrics = (
        ("all-killed (1/0)", lambda r: 1.0 if r.get("kept_empty") else 0.0),
        ("kills per candidate", lambda r: r["n_killed"] / r["width"]),
        ("branches kept", lambda r: float(len(r.get("kept") or []))),
    )
    def holm(pvalues):
        """Holm-Bonferroni across the family, keeping the order."""
        items = sorted(pvalues.items(), key=lambda kv: kv[1])
        m = len(items)
        out = {}
        running = 0.0
        for i, (key, p) in enumerate(items):
            adjusted = min(1.0, max(running, (m - i) * p))
            out[key] = adjusted
            running = adjusted
        return out

    results = {}
    for arm_a, arm_b in (("w4-obj", "w4-noobj"), ("w2-obj", "w2-noobj")):
        pairs = []
        for cell in cells.values():
            if arm_a in cell and arm_b in cell:
                pairs.append(cell)
        if not pairs:
            continue
        print("--- {} vs {} ---".format(arm_a, arm_b))
        for name, fn in metrics:
            diffs = []
            by_fixture = defaultdict(list)
            for cell in pairs:
                d = fn(cell[arm_a]) - fn(cell[arm_b])
                diffs.append(d)
                by_fixture[str(cell[arm_a].get("fixture"))].append(d)
            clusters = [sum(v) / len(v) for v in by_fixture.values()]
            lo, hi = bootstrap(clusters)
            p = sign_flip(clusters)
            results[(arm_a, arm_b, name)] = p
            print("  {:22s} mean diff={:+.3f}  cluster-bootstrap CI95 [{:+.3f}, {:+.3f}]  "
                  "exact sign-flip p={:.4f} ({} clusters)".format(
                      name, st.mean(diffs), lo, hi, p, len(clusters)))
        print()

    # These endpoints were not in the batch's original design: they came out
    # of the post-hoc look at the shortlist invariant. So the family for
    # correction is all of them, not just the three of one arm.
    print("=== multiplicity: Holm across all {} endpoints of this post-hoc family ===".format(len(results)))
    adjusted = holm(results)
    for key in sorted(results, key=lambda k: results[k]):
        print("  {:9s} vs {:9s} | {:22s} p={:.6f} -> Holm={:.6f}".format(
            key[0], key[1], key[2], results[key], adjusted[key]))
    print()
    print("Read the adjusted column, not the raw one. These endpoints were")
    print("chosen after seeing the data, so they are exploratory either way;")
    print("the correction only shows how much of that is luck.")


if __name__ == "__main__":
    main()
