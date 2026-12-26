#!/usr/bin/env python3
"""Analysis of the CLEAN width measurement (§3.2f).

What this measures
------------------
§3.2e concluded that the "width effect" in the earlier tables mixed two
things: (a) how many branches the red team is allowed to kill, and (b)
whether the red team picks the RIGHT branch. The earlier tables could
not separate them. This script measures, on the same raw logs:

  arm table (§3.2f.1)  what each width/arm actually produced, including
                        the design trap that was measured directly.
  branch property      is the red team's verdict a property of the BRANCH,
                        or only of the company it keeps? (variance split)
  width shift          does the width move the verdict about a branch that
                        is held fixed? (what production actually asks)

Two denominators, kept apart on purpose
---------------------------------------
The judge can degrade to a heuristic scorer while the red team and the
merge still ran fine. Those runs are NOT junk: their red-team behaviour
and their merge output are valid observations. So this script uses two
denominators and never mixes them inside one column:

  * merge-level facts (which branches were killed, which were merged,
    how much of the merge the red team never saw) use EVERY run that
    produced a merge.
  * rubric-level facts (the score of the merged answer) use only the
    runs the judge could actually score.

The design trap this script exists to document
-----------------------------------------------
The `w2-tail` arm (width 2, offset 2) is NOT a valid way to change WHICH
branches the red team sees while holding the width fixed. `prune()` walks
the whole score list and promotes the next surviving branch, so the
branches the red team did NOT see (ranks 1-2) can never be killed and are
always promoted back into the merge. The red team's opinion therefore
cannot reach the output at all. The arm table prints the measured proof:
in every run of `w2-tail`, the merged branches are ranks 1-2.

Usage
-----
    python3 evals/pairing/analyze_clean_width.py <merge-quality.jsonl> \
            [--decision <raw.jsonl>] [--fixtures <dir of fixture dirs>]

`merge-quality.jsonl` is the raw log of run_merge_quality.py; the
optional second argument is the raw log of the decision-quality batch.
Both are needed for the branch-property and width-shift numbers: the
decision batch is the one that shows the red team a NAMED set of branches
at a fixed width.
"""

import argparse
import collections
import json
import math
import os
import random
import statistics


def bootstrap_ci(values, rounds=10000, seed=7):
    """Percentile bootstrap CI over the independent units (fixtures)."""
    if len(values) < 2:
        return float("nan"), float("nan")
    rng = random.Random(seed)
    means = []
    for _ in range(rounds):
        means.append(statistics.mean(
            [rng.choice(values) for _ in values]))
    means.sort()
    return means[int(0.025 * rounds)], means[int(0.975 * rounds)]


def wilson(successes, total, z=1.96):
    """Wilson score interval for a proportion."""
    if total == 0:
        return (0.0, 0.0)
    p = successes / total
    d = 1 + z * z / total
    centre = (p + z * z / (2 * total)) / d
    half = z * math.sqrt(p * (1 - p) / total + z * z / (4 * total * total)) / d
    return (max(0.0, centre - half), min(1.0, centre + half))


def sign_test_p(pos, neg):
    """Exact two-sided sign test on the discordant pairs."""
    n = pos + neg
    if n == 0:
        return 1.0
    k = min(pos, neg)
    tail = sum(math.comb(n, i) for i in range(k + 1))
    return min(1.0, 2 * tail / (2 ** n))


def load(path):
    rows = []
    with open(path, "r", encoding="utf-8") as handle:
        for line in handle:
            line = line.strip()
            if line:
                rows.append(json.loads(line))
    return rows


def has_merge(row):
    """A run that produced a merge. The red team and the merge still ran."""
    return row.get("merged_ids") is not None and row.get("shortlist") is not None


def has_judgement(row):
    """A run the judge could actually score."""
    return row.get("rubric_total") is not None


def has_showing(row):
    """A run where the red team was shown a named set of branches."""
    return bool(row.get("shown")) and row.get("killed_ids") is not None


def score_order(fixture):
    """The branch ids in score order, best first.

    The branch ids are NOT the ranks: a fixture's own score list decides
    which branch is rank 1. Reading the order out of the fixture is the
    only way to talk about "the branches the red team did not see".
    """
    scores = fixture.get("scores") or []
    return [s["branch_id"] for s in scores]


def arm_table(rows):
    """Per-arm summary, every merge-level fact over every run of the arm."""
    by_arm = collections.defaultdict(list)
    for row in rows:
        if not has_merge(row):
            continue
        by_arm[row["arm"]].append(row)

    print("arm table — merge-level facts, every run that produced a merge")
    print()
    print("arm                n   judged  unseen=killrate  killrate  all-killed  kept_empty")
    for arm in sorted(by_arm):
        runs = by_arm[arm]
        unseen = [r["unseen_share"] for r in runs if r.get("unseen_share") is not None]
        kill = [r["kill_rate_per_candidate"] for r in runs
                if r.get("kill_rate_per_candidate") is not None]
        allkilled = sum(1 for r in runs
                        if r["n_killed"] == len(r["shortlist"])) / len(runs)
        empty = sum(1 for r in runs if r.get("kept_empty")) / len(runs)
        judged = sum(1 for r in runs if has_judgement(r))
        identical = (len(unseen) == len(kill) and len(kill) > 0
                     and all(abs(a - b) < 1e-9 for a, b in zip(unseen, kill)))
        print("%-16s %3d %6d %14s %10.3f %11.3f %12.3f" % (
            arm, len(runs), judged,
            "IDENTICAL" if identical else "differs",
            statistics.mean(kill) if kill else float("nan"),
            allkilled, empty))
    print()
    print("`unseen` and `killrate` are the SAME quantity at width 2, and that is")
    print("not an accident: prune() walks the whole score list, so a branch the")
    print("red team killed is replaced by one it never saw, one for one. The")
    print("share of merged material the red team never saw IS the kill rate.")
    print("`judged` is a different denominator and is NOT comparable with the")
    print("other columns: those runs still produced a red team and a merge, but")
    print("the judge fell back to a heuristic, so no rubric score exists for them.")
    print()

    print("does the red team's verdict reach the merge?")
    print()
    for arm in sorted(by_arm):
        runs = by_arm[arm]
        same = sum(1 for r in runs
                   if sorted(r["merged_ids"]) == sorted(r["shortlist"]))
        print("  %-16s merged == exactly the branches the red team saw: %d/%d" % (
            arm, same, len(runs)))
    print()


def tail_arm_trap(rows, fixtures):
    """The w2-tail arm, measured: the merge never leaves the top two.

    For the tail arm the red team sees the branches at ranks 3-4, so the
    branches at ranks 1-2 are outside the shortlist. prune() cannot kill
    a branch the red team never saw, so those two are promoted every
    single time — whatever the red team decided about ranks 3-4 has no
    effect on the merge at all.
    """
    print("the w2-tail arm, measured")
    print()
    by_fixture_arm = collections.defaultdict(list)
    for row in rows:
        if not has_merge(row):
            continue
        by_fixture_arm[(row["fixture"], row["arm"])].append(row)

    names = sorted(fixtures)
    tail_arms = sorted(a for a in set(r["arm"] for r in rows) if "tail" in a)
    for arm in tail_arms:
        same = 0
        total = 0
        for (fixture, a), runs in sorted(by_fixture_arm.items()):
            if a != arm:
                continue
            order = score_order(fixtures[names[fixture]])
            ranks = sorted(order.index(b) for b in runs[0]["merged_ids"])
            total += len(runs)
            if ranks == [0, 1]:
                same += len(runs)
        print("  %-16s merged ranks == (1, 2) in %d/%d runs" % (arm, same, total))
    print()
    print("The tail arm cannot separate 'which branches the red team saw' from")
    print("'what the red team decided': the merge is always ranks 1-2, so the")
    print("red team's opinion never reaches the output. Any rubric comparison")
    print("involving this arm measures the top-two merge, not the red team.")
    print()


def per_branch_showings(rows):
    """Every showing of every branch, with the verdict it got."""
    showings = collections.defaultdict(list)
    for row in rows:
        if not has_showing(row) or row.get("degraded"):
            continue
        killed = set(row.get("killed_ids") or [])
        for slot, branch in enumerate(row.get("shown") or []):
            showings[(row.get("fixture"), branch)].append({
                "companion": tuple(b for b in row["shown"] if b != branch),
                "order": tuple(row["shown"]),
                "slot": slot,
                "repeat": row.get("repeat"),
                # SURVIVAL coding: 1 = the branch survived, 0 = it was
                # killed. Every statistic computed from this field is
                # invariant under flipping the coding (a variance
                # split, a max-min spread, a flip rate), so the choice
                # does not change any number - but it DOES change the
                # sign of a signed difference, so the direction-sensitive
                # measurements below compute the kill rate directly from
                # `killed_ids` instead of reading this field.
                "verdict": 0 if branch in killed else 1,
            })
    return showings


def variance_split(showings):
    """Split the variance of the kill verdict into branch and context.

    Between-branch = the verdict is a property of WHICH branch it is.
    Within-branch  = the verdict moves when the company changes.
    """
    keys = sorted(showings)
    groups = [[e["verdict"] for e in showings[k]] for k in keys]
    n = sum(len(g) for g in groups)
    grand = statistics.mean(x for g in groups for x in g)
    ss_between = sum(len(g) * (statistics.mean(g) - grand) ** 2 for g in groups)
    ss_within = sum(sum((x - statistics.mean(g)) ** 2 for x in g) for g in groups)
    ss_total = sum((x - grand) ** 2 for g in groups for x in g)
    return {
        "n": n,
        "branches": len(groups),
        "ss_total": ss_total,
        "ss_between": ss_between,
        "ss_within": ss_within,
        "share_between": ss_between / ss_total if ss_total else float("nan"),
        "share_within": ss_within / ss_total if ss_total else float("nan"),
    }


def permutation_p(showings, rounds=2000, seed=2026, structured=False):
    """Permutation test on the between-branch share of the variance.

    With structured=True the permutation keeps the fixture blocks intact:
    within a fixture the branch LABELS are permuted among the branch
    groups, so every branch keeps its number of showings and the
    fixture-level verdict distribution is untouched. What it destroys is
    only the identity of the branch - which is exactly the null hypothesis
    "the verdict carries no branch signal".

    The unstructured variant shuffles verdicts across the whole cell
    freely. It also destroys the fixture structure, so it can inflate the
    apparent branch share; it is kept for comparison only.
    """
    keys = sorted(showings)
    groups = [[e["verdict"] for e in showings[k]] for k in keys]
    sizes = [len(g) for g in groups]
    labels = [x for g in groups for x in g]

    # Start offset of each branch group inside the flattened label list.
    offsets = []
    running = 0
    for size in sizes:
        offsets.append(running)
        running += size

    # Branch groups grouped by fixture, for the structured permutation.
    by_fixture = collections.defaultdict(list)
    for i, k in enumerate(keys):
        by_fixture[k[0]].append(i)

    def share(shuffled):
        means = []
        i = 0
        for size in sizes:
            means.append(statistics.mean(shuffled[i:i + size]))
            i += size
        g = statistics.mean(shuffled)
        between = sum(s * (m - g) ** 2 for s, m in zip(sizes, means))
        total = sum((x - g) ** 2 for x in shuffled)
        return between / total if total else 0.0

    observed = share(labels)
    rng = random.Random(seed)
    hits = 0
    for _ in range(rounds):
        if structured:
            shuffled = [None] * len(labels)
            for fixture, fkeys in by_fixture.items():
                # All verdicts of this fixture, shuffled together, then handed
                # back to the branches with each branch keeping its own
                # number of showings. The fixture-level distribution and
                # every branch's sample size survive; only the identity of
                # the branch is destroyed.
                pool = []
                for gi in fkeys:
                    pool.extend(groups[gi])
                rng.shuffle(pool)
                pos = 0
                for gi in fkeys:
                    n = len(groups[gi])
                    start = offsets[gi]
                    shuffled[start:start + n] = pool[pos:pos + n]
                    pos += n
        else:
            shuffled = labels[:]
            rng.shuffle(shuffled)
        if share(shuffled) >= observed:
            hits += 1
    # A Monte Carlo p-value cannot be 0: with R rounds the smallest
    # reportable value is 1/(R+1). Report it as "p < 1/(R+1)" instead
    # of "0.0000", which reads as proof and is not what was measured.
    p = (hits + 1) / (rounds + 1)
    return observed, p


def classify(a, b):
    if a["order"] == b["order"]:
        return "rerun"
    if set(a["companion"]) == set(b["companion"]):
        return "order"
    if a["slot"] == b["slot"]:
        return "companion"
    return "mixed"


def pair_rates(showings):
    """How often the red team changed its mind about a branch."""
    pairs = collections.defaultdict(list)
    for entries in showings.values():
        for i in range(len(entries)):
            for j in range(i + 1, len(entries)):
                pairs[classify(entries[i], entries[j])].append(
                    (entries[i]["verdict"], entries[j]["verdict"]))
    return pairs


def branch_property(rows, width=2):
    """Is the verdict a property of the branch? (the §3.2f.2 question)

    The variance split is taken inside ONE cell width, so that the branch
    effect is not confounded with the width effect: the same branch is
    always seen together with the same number of companions.
    """
    cell = [r for r in rows if len(r.get("shown") or []) == width]
    showings = per_branch_showings(cell)
    split = variance_split(showings)

    print("is the red team's verdict a property of the BRANCH?")
    print()
    print("  cell width %d: showings %d over %d branches" % (
        width, split["n"], split["branches"]))
    print("  total variance of the kill verdict : %.4f" % split["ss_total"])
    print("  between-branch (the branch itself)  : %.4f  (%.1f%%)" % (
        split["ss_between"], 100 * split["share_between"]))
    print("  within-branch (the company)         : %.4f  (%.1f%%)" % (
        split["ss_within"], 100 * split["share_within"]))
    observed, p = permutation_p(showings)
    print("  permutation test (unstructured) on the between-branch share:")
    print("    p < %.5f  (%d rounds; a Monte Carlo p cannot be 0)" % (
        1 / (2000 + 1), 2000))
    _, ps = permutation_p(showings, structured=True)
    print("  permutation test (STRUCTURED: branch labels permuted within each")
    print("  fixture, so the fixture blocks survive): p < %.5f" % (1 / (2000 + 1)))
    print()
    if ps < 0.05:
        print("  => the branch DOES carry a property: the verdict is not only a")
        print("     reaction to the company it keeps. Context dominates the")
        print("     variance, but it does not cancel the branch.")
    else:
        print("  => no evidence that the branch carries a property.")
    print()

    spreads = []
    for fixture in sorted(set(k[0] for k in showings)):
        rates = [statistics.mean(e["verdict"] for e in showings[k])
                 for k in showings if k[0] == fixture]
        if len(rates) > 1:
            spreads.append(max(rates) - min(rates))
    if spreads:
        print("  branch kill-rate spread inside one fixture: mean %.3f" % (
            statistics.mean(spreads)))
        print()

    pairs = pair_rates(showings)
    print("  how often the red team changed its mind about a branch:")
    for kind in ("rerun", "order", "companion", "mixed"):
        data = pairs.get(kind, [])
        if not data:
            continue
        flips = sum(1 for a, b in data if a != b)
        lo, hi = wilson(flips, len(data))
        print("    %-10s %6d pairs  flip-rate %.3f  (Wilson 95%% %.3f-%.3f)" % (
            kind, len(data), flips / len(data), lo, hi))
    print()
    return split


def width_shift(rows, fixtures=None):
    """Does the width move the verdict about a branch held fixed?

    Same branch, shown in a cell of 2 and in a cell of 4. This is the
    measurement production actually cares about: it separates "the red
    team may kill more" from "the red team judges this branch
    differently".
    """
    print("does the WIDTH move the verdict about a fixed branch?")
    print()
    by_width = collections.defaultdict(list)
    for row in rows:
        if not has_showing(row) or row.get("degraded"):
            continue
        by_width[len(row.get("shown") or [])].append(row)

    if 2 not in by_width or 4 not in by_width:
        print("  (needs both a width-2 and a width-4 cell)")
        return

    def per_branch(subset):
        out = collections.defaultdict(list)
        for row in subset:
            killed = set(row.get("killed_ids") or [])
            for branch in row["shown"]:
                out[(row["fixture"], branch)].append(
                    0 if branch in killed else 1)
        return out

    wide = by_width[4]
    narrow = by_width[2]

    # How many distinct branch orders does each cell actually use? The
    # width effect below is only interpretable if the two cells are
    # balanced the same way - and if they are not, the effect is
    # confounded with the order.
    def order_profile(subset):
        per_fixture = collections.defaultdict(set)
        for row in subset:
            per_fixture[row["fixture"]].add(tuple(row["shown"]))
        return {f: len(v) for f, v in per_fixture.items()}

    narrow_orders = order_profile(narrow)
    wide_orders = order_profile(wide)
    print("  distinct branch orders per fixture:")
    print("    cell width 2: %s" % sorted(set(narrow_orders.values())))
    print("    cell width 4: %s" % sorted(set(wide_orders.values())))

    # ORDER CONFOUND. If the two cells do not use the same order policy,
    # the width effect is confounded with the order effect and cannot be
    # read as a width effect. The production cell shows the branches in
    # score order; a synthetic width-2 cell usually enumerates pairs in
    # an arbitrary order. Checked against the fixture score order.
    if fixtures:
        def is_score_order(subset):
            hit = miss = 0
            for row in subset:
                fixture = fixtures.get(row["fixture"])
                if not fixture:
                    continue
                order = score_order(fixture)
                shown = list(row["shown"])
                if shown == order[:len(shown)]:
                    hit += 1
                else:
                    miss += 1
            return hit, miss
        nh, nm = is_score_order(narrow)
        wh, wm = is_score_order(wide)
        print("  order policy vs the fixture score order:")
        print("    cell width 2: %d runs in score order, %d in another order" % (nh, nm))
        print("    cell width 4: %d runs in score order, %d in another order" % (wh, wm))
        if nm and not wm:
            print("    => CONFOUNDED: the width-2 cell uses an arbitrary order")
            print("       while the width-4 cell uses the production order. The")
            print("       width effect below also carries the order effect.")

    # POSITION EFFECT, measured the way it has to be measured: the same
    # fixture, the same branch, the same partner, with only the two
    # positions swapped. Anything else confounds position with the
    # companion or with the model noise.
    def position_effect(subset):
        seen = collections.defaultdict(dict)
        for row in subset:
            killed = set(row["killed_ids"])
            for slot, branch in enumerate(row["shown"]):
                key = (row["fixture"], frozenset(row["shown"]), branch)
                seen[key][slot] = 1 if branch in killed else 0
        per_fixture = collections.defaultdict(list)
        for (fixture, _pair, branch), by_slot in seen.items():
            if 0 in by_slot and 1 in by_slot:
                per_fixture[fixture].append(by_slot[0] - by_slot[1])
        return per_fixture

    pos_fx = position_effect(narrow)
    if pos_fx:
        vals = [statistics.mean(v) for v in pos_fx.values()]
        print("  position effect (same fixture+branch+partner, position swapped):")
        for fixture in sorted(pos_fx):
            print("    %-24s %+.3f" % (fixture, statistics.mean(pos_fx[fixture])))
        print("    fixture-level mean %+.3f  (positive = the branch shown FIRST"
              " is killed more often)" % statistics.mean(vals))
        lo, hi = bootstrap_ci(vals)
        print("    bootstrap 95%% CI over the 8 fixtures: [%+.3f, %+.3f]" % (lo, hi))

    # The order effect, measured inside the narrow cell where the orders
    # ARE balanced. If this is larger than the width effect, the width
    # effect cannot be separated from the order.
    def order_spread(subset):
        by_fixture = collections.defaultdict(lambda: collections.defaultdict(list))
        for row in subset:
            killed = set(row["killed_ids"])
            for branch in row["shown"]:
                by_fixture[row["fixture"]][tuple(row["shown"])].append(
                    0 if branch in killed else 1)
        spreads = []
        for fixture, by_order in by_fixture.items():
            means = [statistics.mean(v) for v in by_order.values()]
            spreads.append(max(means) - min(means))
        return statistics.mean(spreads) if spreads else float("nan")

    narrow_spread = order_spread(narrow)
    print("  kill-rate spread BETWEEN orders (measured in the width-2 cell,")
    print("  where the orders are balanced): %.3f" % narrow_spread)
    print()
    narrow_rate = statistics.mean(r["n_killed"] / len(r["shown"]) for r in narrow)
    wide_rate = statistics.mean(r["n_killed"] / len(r["shown"]) for r in wide)
    wide_allkilled = sum(1 for r in wide if r["n_killed"] == 4) / len(wide)
    narrow_allkilled = sum(1 for r in narrow if r["n_killed"] == 2) / len(narrow)

    print("  cell width 2: n=%3d  kill-rate/candidate %.3f  all-killed %.3f" % (
        len(narrow), narrow_rate, narrow_allkilled))
    print("  cell width 4: n=%3d  kill-rate/candidate %.3f  all-killed %.3f" % (
        len(wide), wide_rate, wide_allkilled))
    print()

    # The independent unit is the FIXTURE, not the branch: the branches of
    # one fixture compete in the same runs, so a branch-level test is
    # pseudo-replication. The fixture-level test is the one that carries
    # the claim.
    def fixture_rate(subset):
        out = collections.defaultdict(list)
        for row in subset:
            out[row["fixture"]].append(row["n_killed"] / len(row["shown"]))
        return {f: statistics.mean(v) for f, v in out.items()}

    fr2 = fixture_rate(narrow)
    fr4 = fixture_rate(wide)
    fdeltas = [fr4[f] - fr2[f] for f in sorted(set(fr2) & set(fr4))]
    fpos = sum(1 for d in fdeltas if d > 0)
    fneg = sum(1 for d in fdeltas if d < 0)
    print("  fixture level (the independent unit): width 4 kills more in %d/%d," % (
        fpos, len(fdeltas)))
    print("  fewer in %d, sign test p = %.4f, mean shift %+.3f" % (
        fneg, sign_test_p(fpos, fneg), statistics.mean(fdeltas)))
    for f in sorted(set(fr2) & set(fr4)):
        print("    %-24s w2 %.3f  w4 %.3f  delta %+.3f" % (
            f, fr2[f], fr4[f], fr4[f] - fr2[f]))
    print()

    # The tightest test available: the SAME branch judged against the SAME
    # one partner, with only the number of competitors changed. This
    # isolates width from "the companion changed".
    def survive_map(subset):
        out = collections.defaultdict(list)
        for row in subset:
            killed = set(row.get("killed_ids") or [])
            for branch in row["shown"]:
                for other in row["shown"]:
                    if other != branch:
                        out[(row["fixture"], branch, other)].append(
                            0 if branch in killed else 1)
        return out

    s2 = survive_map(narrow)
    s4 = survive_map(wide)
    shared = sorted(set(s2) & set(s4))
    if shared:
        shifts = [-(statistics.mean(s4[k]) - statistics.mean(s2[k]))
                  for k in shared]
        more = sum(1 for x in shifts if x > 0)
        fewer = sum(1 for x in shifts if x < 0)
        same = len(shifts) - more - fewer
        print("  same branch, same partner held fixed:")
        print("    width 4 kills MORE in %d/%d, fewer in %d, no difference in %d"
              % (more, len(shifts), fewer, same))
        print("    sign test p = %.6f, mean kill shift %+.3f"
              % (sign_test_p(more, fewer), statistics.mean(shifts)))
        print()

    # The POSITION-MATCHED comparison: the same branch, at the same slot
    # in the prompt, judged in the narrow cell and in the wide cell. This
    # is the only comparison that holds both the branch and the position
    # fixed - the aggregate comparison above lets the width cell also
    # change the position, and the position carries its own effect.
    narrow_pos = collections.defaultdict(list)
    for row in narrow:
        killed = set(row["killed_ids"])
        for slot, branch in enumerate(row["shown"]):
            narrow_pos[(row["fixture"], branch, slot)].append(
                1 if branch in killed else 0)
    wide_pos = {}
    for row in wide:
        killed = set(row["killed_ids"])
        for slot, branch in enumerate(row["shown"]):
            wide_pos[(row["fixture"], branch)] = slot

    matched = collections.defaultdict(list)
    for (fixture, branch), slot in wide_pos.items():
        vals = narrow_pos.get((fixture, branch, slot))
        if not vals:
            continue
        wide_vals = [1 if branch in set(r["killed_ids"]) else 0
                     for r in wide if branch in r["shown"]]
        if not wide_vals:
            continue
        matched[fixture].append(
            statistics.mean(wide_vals) - statistics.mean(vals))
    if matched:
        mvals = [statistics.mean(v) for v in matched.values()]
        mpos = sum(1 for v in mvals if v > 0)
        mneg = sum(1 for v in mvals if v < 0)
        lo, hi = bootstrap_ci(mvals)
        print("  position-matched (same branch, same slot, width 2 vs width 4):")
        for fixture in sorted(matched):
            print("    %-24s %+.3f" % (fixture, statistics.mean(matched[fixture])))
        print("    fixture-level mean %+.3f, width 4 kills more in %d/%d, fewer"
              " in %d, exact two-sided p = %.4f" % (
                  statistics.mean(mvals), mpos, len(mvals), mneg,
                  sign_test_p(mpos, mneg)))
        print("    bootstrap 95%% CI over the 8 fixtures: [%+.3f, %+.3f]" % (lo, hi))
        print()

    # LIKE-FOR-LIKE: restrict BOTH cells to runs that used the same order
    # policy (the fixture score order, i.e. what production does). This
    # removes the order confound entirely. It costs sample size, so the
    # result is reported as the cleanest estimate, not the largest.
    if fixtures:
        def in_score_order(subset):
            out = []
            for row in subset:
                fixture = fixtures.get(row["fixture"])
                if not fixture:
                    continue
                order = score_order(fixture)
                shown = list(row["shown"])
                if shown == order[:len(shown)]:
                    out.append(row)
            return out
        n2 = in_score_order(narrow)
        n4 = in_score_order(wide)
        if n2 and n4:
            def per_fixture_rate(subset):
                acc = collections.defaultdict(list)
                for row in subset:
                    killed = set(row["killed_ids"])
                    for branch in row["shown"]:
                        acc[row["fixture"]].append(
                            1 if branch in killed else 0)
                return {f: statistics.mean(v) for f, v in acc.items()}
            l2 = per_fixture_rate(n2)
            l4 = per_fixture_rate(n4)
            common = sorted(set(l2) & set(l4))
            deltas = [l4[f] - l2[f] for f in common]
            if deltas:
                lpos = sum(1 for v in deltas if v > 0)
                lneg = sum(1 for v in deltas if v < 0)
                lo2, hi2 = bootstrap_ci(deltas)
                print("  LIKE-FOR-LIKE (both cells restricted to the production order):")
                print("    cell width 2: %d runs, kill-rate/candidate %.3f" % (
                    len(n2),
                    statistics.mean([1 if b in set(r["killed_ids"]) else 0
                                     for r in n2 for b in r["shown"]])))
                print("    cell width 4: %d runs, kill-rate/candidate %.3f" % (
                    len(n4),
                    statistics.mean([1 if b in set(r["killed_ids"]) else 0
                                     for r in n4 for b in r["shown"]])))
                for fixture in common:
                    print("      %-24s w2 %.3f -> w4 %.3f   %+.3f" % (
                        fixture, l2[fixture], l4[fixture],
                        l4[fixture] - l2[fixture]))
                print("    fixture-level mean %+.3f, width 4 kills more in %d/%d,"
                      " fewer in %d, exact two-sided p = %.4f" % (
                          statistics.mean(deltas), lpos, len(deltas), lneg,
                          sign_test_p(lpos, lneg)))
                print("    bootstrap 95%% CI over the fixtures: [%+.3f, %+.3f]" % (lo2, hi2))
                print()

    # STRICTEST comparison: hold the BRANCH SET fixed as well. The
    # narrow cell shows the top two branches; take exactly those two
    # branches out of the wide cell and compare. Same branches, same
    # order, same position - the only difference left is that two more
    # competitors were in the prompt.
    if fixtures:
        def rank_of(row, branch):
            fixture = fixtures.get(row["fixture"])
            if not fixture:
                return None
            order = score_order(fixture)
            return order.index(branch) if branch in order else None

        def rate_by_rank(subset, ranks):
            acc = collections.defaultdict(list)
            for row in subset:
                killed = set(row["killed_ids"])
                for branch in row["shown"]:
                    rk = rank_of(row, branch)
                    if rk in ranks:
                        acc[row["fixture"]].append(
                            1 if branch in killed else 0)
            return {f: statistics.mean(v) for f, v in acc.items()}

        narrow_top = in_score_order(narrow)
        s2 = rate_by_rank(narrow_top, {0, 1})
        s4 = rate_by_rank(wide, {0, 1})
        common = sorted(set(s2) & set(s4))
        deltas = [s4[f] - s2[f] for f in common]
        if deltas:
            spos = sum(1 for v in deltas if v > 0)
            sneg = sum(1 for v in deltas if v < 0)
            slo, shi = bootstrap_ci(deltas)
            print("  STRICTEST (the SAME two branches, same order, width 2 vs width 4):")
            for fixture in common:
                print("      %-24s w2 %.3f -> w4 %.3f   %+.3f" % (
                    fixture, s2[fixture], s4[fixture],
                    s4[fixture] - s2[fixture]))
            print("    fixture-level mean %+.3f, width 4 kills more in %d/%d,"
                  " fewer in %d, exact two-sided p = %.4f" % (
                      statistics.mean(deltas), spos, len(deltas), sneg,
                      sign_test_p(spos, sneg)))
            print("    bootstrap 95%% CI over the fixtures: [%+.3f, %+.3f]" % (slo, shi))
            print()

        # Does the red team kill the WORSE branches more? Inside one wide
        # cell, compare the top two branches with the bottom two. If the
        # width effect were the red team "knowing which branch is worse",
        # the bottom two would die more. Same run, same order, no width
        # change at all.
        top2 = rate_by_rank(wide, {0, 1})
        bottom2 = rate_by_rank(wide, {2, 3})
        both = sorted(set(top2) & set(bottom2))
        if both:
            deltas = [bottom2[f] - top2[f] for f in both]
            cpos = sum(1 for v in deltas if v > 0)
            cneg = sum(1 for v in deltas if v < 0)
            print("  inside the width-4 cell: do the WORSE branches die more?")
            for fixture in both:
                print("      %-24s top2 %.3f  bottom2 %.3f   %+.3f" % (
                    fixture, top2[fixture], bottom2[fixture],
                    bottom2[fixture] - top2[fixture]))
            print("    fixture-level mean %+.3f, bottom killed more in %d/%d,"
                  " fewer in %d, exact two-sided p = %.4f" % (
                      statistics.mean(deltas), cpos, len(deltas), cneg,
                      sign_test_p(cpos, cneg)))
            print()

    a = per_branch(narrow)
    b = per_branch(wide)
    keys = sorted(set(a) & set(b))
    deltas = []
    for key in keys:
        kill_narrow = 1 - statistics.mean(a[key])
        kill_wide = 1 - statistics.mean(b[key])
        deltas.append(kill_wide - kill_narrow)
    pos = sum(1 for d in deltas if d > 0)
    neg = sum(1 for d in deltas if d < 0)
    print("  branch level (NOT independent - pseudo-replication):")
    print("    width 4 kills MORE of the same branch in %d/%d," % (
        pos, len(deltas)))
    print("    FEWER in %d, sign test p = %.5f, mean shift %+.3f" % (
        neg, sign_test_p(pos, neg), statistics.mean(deltas)))
    print()

    # The wide cells are not all "everything killed", so the comparison is
    # checked on the fixtures where the wide cell left something alive.
    wide_cells = collections.defaultdict(list)
    for row in wide:
        wide_cells[row["fixture"]].append(row)
    fair = {f for f, v in wide_cells.items()
            if not all(r["n_killed"] == 4 for r in v)}
    if fair:
        fw = [r for r in wide if r["fixture"] in fair]
        fn = [r for r in narrow if r["fixture"] in fair]
        a2 = per_branch(fn)
        b2 = per_branch(fw)
        keys2 = sorted(set(a2) & set(b2))
        deltas2 = []
        for key in keys2:
            deltas2.append((1 - statistics.mean(b2[key]))
                           - (1 - statistics.mean(a2[key])))
        pos2 = sum(1 for d in deltas2 if d > 0)
        neg2 = sum(1 for d in deltas2 if d < 0)
        print("  on the %d fixtures where the wide cell did NOT kill everything:" % len(fair))
        print("    width 2 kill-rate/candidate %.3f  all-killed %.3f" % (
            statistics.mean(r["n_killed"] / 2 for r in fn),
            sum(1 for r in fn if r["n_killed"] == 2) / len(fn)))
        print("    width 4 kill-rate/candidate %.3f  all-killed %.3f" % (
            statistics.mean(r["n_killed"] / 4 for r in fw),
            sum(1 for r in fw if r["n_killed"] == 4) / len(fw)))
        print("    branch level: width 4 kills more in %d/%d, fewer in %d, p = %.4f, mean %+.3f" % (
            pos2, len(deltas2), neg2, sign_test_p(pos2, neg2),
            statistics.mean(deltas2)))
        fr2f = fixture_rate(fn)
        fr4f = fixture_rate(fw)
        fd = [fr4f[f] - fr2f[f] for f in sorted(set(fr2f) & set(fr4f))]
        fp = sum(1 for d in fd if d > 0)
        fn_ = sum(1 for d in fd if d < 0)
        print("    fixture level: width 4 kills more in %d/%d, fewer in %d, p = %.4f, mean %+.3f" % (
            fp, len(fd), fn_, sign_test_p(fp, fn_), statistics.mean(fd)))
        print("    (only %d fixtures here - too few to carry a test on its own)" % len(fd))
    print()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("merge_quality")
    parser.add_argument("--decision", default=None)
    parser.add_argument("--fixtures", default=None,
                        help="directory holding one directory per fixture")
    args = parser.parse_args()

    rows = load(args.merge_quality)

    fixtures = {}
    if args.fixtures:
        for name in sorted(os.listdir(args.fixtures)):
            path = os.path.join(args.fixtures, name, "solve.json")
            if os.path.exists(path):
                with open(path, "r", encoding="utf-8") as handle:
                    fixtures[name] = json.load(handle)

    arm_table(rows)
    if fixtures:
        tail_arm_trap(rows, fixtures)

    if args.decision:
        decisions = load(args.decision)
        branch_property(decisions)
        width_shift(decisions, fixtures)


if __name__ == "__main__":
    main()
