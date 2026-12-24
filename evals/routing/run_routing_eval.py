#!/usr/bin/env python3
"""Run the 5-keyword routing rule over labelled cases and report its hits.

The routing rule decides the *shape* of the search: BFS (a beam of
candidates) by default, GoO (a graph that merges and repairs) when the
request matches one of five keyword groups. It is a heuristic, and a
heuristic that is never run is a heuristic that is never checked.

    python3 evals/routing/run_routing_eval.py [--json OUT]

The rule itself lives in `skills/fable-thinking/references/routing.md` as
pseudocode, and in the routing table in `SKILL.md`. This harness is the
executable copy of that rule, so a change in the tables has to be mirrored
here -- and the case list below is the thing that would notice.

The one thing this harness exists to catch: a keyword that can never match.
The matcher lowercases the text but, until this commit, did not lowercase
the keyword, so the two group-D keywords that contain capitals
(`from N sources`, `N nguồn`) were dead. The `d_*` cases below are exactly
those two, and they are in the case list so the dead group cannot come back
without a failing case.
"""

from __future__ import annotations

import argparse
import json
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(os.path.dirname(HERE))

# The five keyword groups, verbatim from references/routing.md.
# Group D is the one that used to be dead.
GROUPS = {
    "A": ["gộp", "merge", "compose", "synthesis", "synthesize", "kết hợp", "ghép"],
    "B": ["chia nhỏ rồi tổng hợp", "phân tích rồi tổng hợp"],
    "C": ["sửa lại", "cải thiện", "iterate", "improve", "refine"],
    "D": ["tổng hợp từ", "synthesize from", "from N sources", "N nguồn"],
    "E": ["parallel", "rồi merge", "rồi gộp"],
}

# Terms that must never trigger a graph: each is a single-path question.
FP_GUARD = ["chọn", "analyze", "phân tích", "best", "top N"]


def keyword_matches(keyword: str, text: str) -> bool:
    """Does the keyword occur in the text?

    Two things matter here, and both were wrong before this commit:

    1. The keyword is lowercased, like the text. A keyword holding a
       capital could never match a lowercased text, so the two group-D
       keywords were dead.
    2. A keyword may hold the placeholder `N` -- "from N sources" means
       "from several sources", so it must match "from 3 sources" and
       "from 12 sources", not the literal letters "from n sources".
       Lowercasing alone does not fix that: "n nguồn" still never occurs
       in a real request.

    A keyword without the placeholder stays a plain substring test, so the
    rule stays as cheap as it was.
    """
    lowered = keyword.lower()
    parts = lowered.split(" ")
    if "n" not in parts:
        # No placeholder: a plain, case-folded substring test.
        return lowered in text

    # The placeholder stands for a count. "N nguồn" is "3 nguồn"; the
    # request writes the number, never the letter. The placeholder is
    # replaced before escaping, because re.escape also escapes the spaces
    # and a literal "\d" would then not survive.
    rendered = []
    for part in parts:
        if part == "n":
            rendered.append(r"\d+")
        else:
            rendered.append(re.escape(part))
    # The keyword may sit anywhere in the request, so the pattern is
    # anchored on word boundaries rather than on the ends of the text.
    pattern = r"\b" + " ".join(rendered) + r"\b"
    return re.search(pattern, text) is not None


def select_mode(request: str) -> tuple:
    """The routing rule. Returns (mode, [(group, keyword), ...])."""
    text = request.lower()
    hits = []
    for group, keywords in GROUPS.items():
        for keyword in keywords:
            if keyword_matches(keyword, text):
                hits.append((group, keyword))
    return ("GoO" if hits else "BFS"), hits


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--json", help="write the report as JSON to this path")
    args = parser.parse_args()

    cases_path = os.path.join(HERE, "cases.jsonl")
    cases = []
    with open(cases_path, encoding="utf-8") as fh:
        for line in fh:
            line = line.strip()
            if line:
                cases.append(json.loads(line))

    results = []
    failures = []
    for case in cases:
        mode, hits = select_mode(case["request"])
        expected = case["expected"]
        ok = mode == expected
        # A positive case must also hit the group it is supposed to hit --
        # routing to GoO for the wrong reason is still a wrong answer.
        if ok and "expect_group" in case:
            groups = {g for g, _ in hits}
            ok = case["expect_group"] in groups
        results.append(
            {
                "id": case["id"],
                "request": case["request"],
                "expected": expected,
                "got": mode,
                "hits": hits,
                "pass": ok,
            }
        )
        if not ok:
            failures.append(results[-1])

    passed = sum(1 for r in results if r["pass"])
    total = len(results)

    print("=" * 72)
    print("Routing rule -- 5 keyword groups")
    print("=" * 72)
    print("")
    print("%d / %d pass" % (passed, total))
    print("")
    print("%-6s %-4s %-8s %s" % ("id", "ok", "mode", "hits"))
    for r in results:
        groups = ",".join(sorted({g for g, _ in r["hits"]})) or "-"
        print(
            "%-6s %-4s %-8s %s"
            % (r["id"], "ok" if r["pass"] else "FAIL", r["got"], groups)
        )

    # Every keyword must be reachable: a keyword that no case exercises is
    # a keyword that might be dead.
    exercised = {kw.lower() for r in results for _, kw in r["hits"]}
    dead = []
    for group, keywords in GROUPS.items():
        for keyword in keywords:
            if keyword.lower() not in exercised:
                dead.append((group, keyword))

    print("")
    if dead:
        print("KEYWORDS NO CASE EXERCISES (a dead keyword is a bug waiting to happen)")
        for group, keyword in dead:
            print("  group %s: %s" % (group, keyword))
    else:
        print("Every keyword is exercised by at least one case.")

    if failures:
        print("")
        print("FAILURES")
        for f in failures:
            print("  %s: expected %s, got %s (%s)" % (f["id"], f["expected"], f["got"], f["hits"]))

    if args.json:
        with open(args.json, "w", encoding="utf-8") as fh:
            json.dump(
                {
                    "passed": passed,
                    "total": total,
                    "results": results,
                    "failures": failures,
                    "unexercised_keywords": dead,
                },
                fh,
                ensure_ascii=False,
                indent=2,
            )
        print("")
        print("full report written to %s" % args.json)

    return 0 if not failures else 1


if __name__ == "__main__":
    sys.exit(main())
