#!/usr/bin/env python3
"""Analysis of the red team's decision consistency.

What this measures
------------------
For one branch, the design shows it to the red team several times, in
different company. If the red team's verdict about that branch changes
from one showing to another, the verdict is not a property of the branch
alone.

The measurement is EXPLORATORY. There is no label saying which branch
should have been killed, so this is not accuracy and not calibration. A
red team that always kills is perfectly consistent, and a verdict that
changes can also be legitimate if the branches genuinely interact. What
comes out is how much of the verdict belongs to the branch and how much
belongs to the company it keeps.

The three rates
---------------
The same comparison is applied to three different sources of change:

  rerun       the same cell asked again: same set, same order, new sample.
              This is the model's own noise.
  order       the same branches, shown in the other order. This separates
              "who is next to it" from "in which order it was read".
  companion   a different set of branches, same width. This is the
              effect the clean measurement is about.

If the companion rate is not above the rerun rate, the red team's verdict
does not depend on WHICH branches it was shown, only on how many — and
the width difference of §3.2e was never about the red team's judgement.

Usage
-----
    python3 evals/pairing/analyze_decision_quality.py <raw.jsonl>
"""

import collections
import json
import math
import random
import sys


def wilson(successes, total, z=1.96):
    """Wilson score interval for a proportion."""
    if total == 0:
        return (0.0, 0.0)
    p = successes / total
    d = 1 + z * z / total
    centre = (p + z * z / (2 * total)) / d
    half = z * math.sqrt(p * (1 - p) / total + z * z / (4 * total * total)) / d
    return (max(0.0, centre - half), min(1.0, centre + half))


def load(path):
    rows = []
    with open(path, "r", encoding="utf-8") as handle:
        for line in handle:
            line = line.strip()
            if line:
                rows.append(json.loads(line))
    return rows


def classify(a, b):
    """Which kind of change separates two showings of the same branch.

    rerun     same set, same order: the model's own sampling noise.
    order     same set, other order: the branch was read in another slot.
    companion a different set, the branch in the SAME slot: a different
              company, with the position held fixed.
    """
    if a["order"] == b["order"]:
        return "rerun"
    if set(a["companion"]) == set(b["companion"]):
        return "order"
    if a["slot"] == b["slot"]:
        return "companion"
    return "mixed"


def main():
    path = sys.argv[1]
    rows = [r for r in load(path) if not r.get("error")]
    if not rows:
        raise SystemExit("no usable cells in {}".format(path))

    fixtures = sorted({r.get("fixture") for r in rows})
    backends = collections.Counter(r.get("backend") for r in rows)

    # Each showing of a branch, tagged with the company it had: the set of
    # branches it was shown with, the order they were shown in, the POSITION
    # the branch itself was read at, and the repeat it belonged to. A
    # verdict is 0 for killed, 1 for kept.
    #
    # The position matters: a companion that comes with the branch in a
    # different slot changes two things at once, so a comparison that
    # ignores the slot cannot tell "who is next to it" from "where it was
    # read".
    showings = collections.defaultdict(list)
    for row in rows:
        killed = set(row.get("killed_ids") or [])
        shown = list(row.get("shown") or [])
        for slot, branch in enumerate(shown):
            companion = tuple(b for b in shown if b != branch)
            showings[(row.get("fixture"), branch)].append({
                "companion": companion,
                "order": tuple(shown),
                "slot": slot,
                "repeat": row.get("repeat"),
                "verdict": 0 if branch in killed else 1,
            })

    pairs = collections.defaultdict(list)
    for key, entries in showings.items():
        for i in range(len(entries)):
            for j in range(i + 1, len(entries)):
                pairs[classify(entries[i], entries[j])].append(
                    (entries[i]["verdict"], entries[j]["verdict"])
                )

    def rate(diff, total):
        return (diff / total) if total else float("nan")

    def bootstrap_ci(data, rounds=2000, seed=7):
        """A bootstrap interval over CELLS, not over pairs.

        Two verdicts from one call are not two independent observations,
        and the pairs reuse the same showings over and over, so an
        interval computed over the pair count would be far too narrow.
        The unit resampled is the cell — one call, one set of verdicts.
        """
        if not data:
            return (0.0, 0.0)
        cells = collections.defaultdict(list)
        for key, entries in showings.items():
            for i in range(len(entries)):
                for j in range(i + 1, len(entries)):
                    kind = classify(entries[i], entries[j])
                    if kind == data["kind"]:
                        cells[key].append((entries[i]["verdict"], entries[j]["verdict"]))
        keys = list(cells)
        if not keys:
            return (0.0, 0.0)
        state = random.Random(seed)
        values = []
        for _ in range(rounds):
            picked = [cells[keys[state.randrange(len(keys))]] for _ in keys]
            flat = [pair for group in picked for pair in group]
            diff = sum(1 for a, b in flat if a != b)
            values.append(diff / len(flat) if flat else 0.0)
        values.sort()
        lo = values[int(0.025 * rounds)]
        hi = values[min(rounds - 1, int(0.975 * rounds))]
        return (lo, hi)

    print("cells used: {}  fixtures: {}".format(len(rows), len(fixtures)))
    print("backends answering: {}".format(dict(backends)))
    print()
    print("the red team's verdict, and how much of it moves")
    print()
    print("comparison                       pairs  disagree  rate    95% CI (cell boot)")
    stats = {}
    for kind, label in (
        ("rerun", "same cell, asked again"),
        ("order", "same branches, other order"),
        ("companion", "different companion, same slot"),
        ("mixed", "different companion, other slot"),
    ):
        data = pairs.get(kind, [])
        diff = sum(1 for a, b in data if a != b)
        lo, hi = bootstrap_ci({"kind": kind})
        stats[kind] = (len(data), diff, rate(diff, len(data)), lo, hi)
        print("{:<32} {:>5}  {:>8}  {:>6.3f}  {:.3f}-{:.3f}".format(
            label, len(data), diff, rate(diff, len(data)), lo, hi))
    print()
    # The excess over the model's own noise is the number that answers the
    # question, so it is stated directly.
    if stats["rerun"][0] and stats["companion"][0]:
        print("excess over the model's own noise")
        print("  order     : {:.3f} - {:.3f} = {:+.3f}".format(
            stats["order"][2], stats["rerun"][2], stats["order"][2] - stats["rerun"][2]))
        print("  companion : {:.3f} - {:.3f} = {:+.3f}".format(
            stats["companion"][2], stats["rerun"][2], stats["companion"][2] - stats["rerun"][2]))
        print()

    # Per fixture, so one odd fixture cannot carry the whole result.
    print("per fixture (the unit of independence)")
    print("fixture                        pairs   rerun rate   order rate   companion rate")
    for fixture in fixtures:
        per = collections.defaultdict(list)
        for (fx, branch), entries in showings.items():
            if fx != fixture:
                continue
            for i in range(len(entries)):
                for j in range(i + 1, len(entries)):
                    per[classify(entries[i], entries[j])].append(
                        (entries[i]["verdict"], entries[j]["verdict"])
                    )
        cells = []
        for kind in ("rerun", "order", "companion"):
            data = per.get(kind, [])
            diff = sum(1 for a, b in data if a != b)
            cells.append(rate(diff, len(data)))
        print("{:<30} {:>5}   {:>10.3f}   {:>10.3f}   {:>13.3f}".format(
            fixture, len(per.get("rerun", [])), cells[0], cells[1], cells[2]))
    print()

    # Per branch: which branches the red team is sure about, and which it
    # is not. A branch killed in every showing is a branch the red team is
    # confident about — that is not a flaw.
    print("per branch: the verdict and its spread")
    print("fixture              branch   showings  killed  kept  distinct verdicts")
    for (fixture, branch), entries in sorted(showings.items()):
        values = [e["verdict"] for e in entries]
        killed = sum(1 for v in values if v == 0)
        kept = len(values) - killed
        print("{:<20} {:<8} {:>8}  {:>6}  {:>4}  {:>6}".format(
            fixture, branch, len(values), killed, kept, len(set(values))))

    print()
    print("what this does and does not show")
    print("  The rates above are the same measurement applied to three")
    print("  sources of change. If the companion rate is not above the")
    print("  rerun rate, the red team's verdict does not depend on WHICH")
    print("  branches it was shown, only on how many — and the width")
    print("  difference of §3.2e was never about the red team's judgement.")
    print("  There is no label for the right answer here: consistency is")
    print("  not accuracy, and a red team that always kills is perfectly")
    print("  consistent. Read this as a stability measurement, not a score.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
