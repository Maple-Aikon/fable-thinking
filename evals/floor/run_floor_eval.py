#!/usr/bin/env python3
"""Measure the Floor check against labelled cases.

The Floor check is the one part of the fable-thinking protocol that claims
to *catch* something. This harness makes that claim measurable instead of
asserted, and it runs offline: the Floor check is deterministic, so no model
call is involved and the numbers are reproducible.

    python3 evals/floor/run_floor_eval.py [--goot PATH] [--json OUT]

What it reports
---------------
* **recall**   -- of the details a case labels as omitted, how many the Floor
                  check actually flagged.
* **precision** -- of the details the Floor check flagged, how many the case
                  labels as omitted. A flag on a detail the answer *did* use is
                  a false positive.
* **CI**        -- Wilson score intervals, because a point estimate on a
                  handful of cases is not a number to trust.
* **by kind**  -- the same numbers split by case kind. The kinds that matter
                  most are the negative controls: `paraphrase`, `irrelevant`
                  and `redundant` exist to catch false positives, and a
                  protocol that only looks good on `omission` cases is not
                  measuring anything useful.

The label set
-------------
Each case in `cases.jsonl` carries:
  ask      -- the request
  answer   -- the response under test
  omitted  -- the details the answer failed to use (the ground truth)
  kind     -- omission | coverage | paraphrase | irrelevant | redundant

`omitted` is the ground truth *as a set of detail surfaces*. The Floor check
reports the details it thinks are missing. Both sides are compared on the
surface string, after the same normalisation the check itself applies
(case-folded, separators stripped), so a difference in the two is a real
difference in judgement and not a formatting artefact.
"""

from __future__ import annotations

import argparse
import json
import math
import os
import re
import subprocess
import sys
from collections import defaultdict

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(os.path.dirname(HERE))
DEFAULT_CASES = os.path.join(HERE, "cases.jsonl")
DEFAULT_GOOT = os.path.join(
    REPO, "skills", "fable-thinking", "tools", "goot", "target", "release", "goot"
)

# The kinds that are negative controls: the answer should not trip the check.
CONTROL_KINDS = {"paraphrase", "irrelevant", "redundant"}
# The kind that is a pure omission case: every detail should trip it.
OMISSION_KINDS = {"omission"}


def normalise(surface: str) -> str:
    """The comparison key: case-folded, separators stripped.

    The Floor check strips separators when it compares an identifier, so
    "file_write" and "filewrite" are the same detail. The labels have to use
    the same rule or a spelling difference would show up as a wrong answer.
    """
    return re.sub(r"[^0-9a-zÀ-ỹ]+", "", surface.lower())


def wilson(successes: int, total: int, z: float = 1.959963985) -> tuple:
    """Wilson score interval -- the interval to quote for a small n."""
    if total == 0:
        return (0.0, 0.0)
    p = successes / total
    denom = 1 + z * z / total
    centre = (p + z * z / (2 * total)) / denom
    margin = z * math.sqrt(p * (1 - p) / total + z * z / (4 * total * total)) / denom
    return (max(0.0, centre - margin), min(1.0, centre + margin))


def run_floor(goot: str, ask: str, answer: str) -> dict:
    """Ask the binary what it thinks is missing."""
    proc = subprocess.run(
        [goot, "floor", "--ask", ask, "--answer-text", answer, "--json"],
        capture_output=True,
        text=True,
    )
    if proc.returncode != 0:
        raise RuntimeError(
            "goot floor failed (rc=%d): %s" % (proc.returncode, proc.stderr.strip())
        )
    return json.loads(proc.stdout)


def load_cases(path: str) -> list:
    cases = []
    with open(path, encoding="utf-8") as fh:
        for lineno, line in enumerate(fh, 1):
            line = line.strip()
            if not line or line.startswith("//"):
                continue
            try:
                cases.append(json.loads(line))
            except json.JSONDecodeError as err:
                raise SystemExit("%s:%d is not valid JSON: %s" % (path, lineno, err))
    return cases


def evaluate(cases: list, goot: str) -> dict:
    per_kind = defaultdict(lambda: {"tp": 0, "fp": 0, "fn": 0, "tn": 0, "cases": 0})
    rows = []
    mismatches = []

    out_of_scope = []

    for case in cases:
        kind = case.get("kind", "omission")
        report = run_floor(goot, case["ask"], case["answer"])
        flagged = {normalise(t) for t in report.get("missing", [])}

        # The checker's own surface: the details it considers load-bearing at
        # all. A labelled detail outside this set is one the checker cannot
        # see at all -- a limitation of the surface-based extraction, not a
        # miss. Counting those as misses would measure the labels against the
        # wrong definition; dropping them silently would hide the limit.
        surface = {
            normalise(t)
            for t in run_floor(goot, case["ask"], "").get("missing", [])
        }

        truth = {normalise(t) for t in case.get("omitted", [])}
        in_scope = truth & surface
        out_of_scope_here = truth - surface

        bucket = per_kind[kind]
        bucket["cases"] += 1
        for term in in_scope:
            if term in flagged:
                bucket["tp"] += 1
            else:
                bucket["fn"] += 1
        for term in flagged - truth:
            bucket["fp"] += 1
        for term in in_scope - flagged:
            mismatches.append(
                {"id": case["id"], "kind": kind, "missed": term, "why": case.get("note", "")}
            )
        for term in out_of_scope_here:
            out_of_scope.append(
                {
                    "id": case["id"],
                    "kind": kind,
                    "detail": term,
                    "why": "the checker does not treat this surface as a salient term",
                }
            )

        rows.append(
            {
                "id": case["id"],
                "kind": kind,
                "expected_missing": sorted(case.get("omitted", [])),
                "flagged": sorted(report.get("missing", [])),
                "in_scope": sorted(in_scope),
                "out_of_scope": sorted(out_of_scope_here),
                "true_positives": sorted(in_scope & flagged),
                "false_positives": sorted(flagged - truth),
                "false_negatives": sorted(in_scope - flagged),
                "note": case.get("note", ""),
            }
        )

    def summarise(bucket: dict) -> dict:
        tp, fp, fn = bucket["tp"], bucket["fp"], bucket["fn"]
        recall = tp / (tp + fn) if (tp + fn) else None
        precision = tp / (tp + fp) if (tp + fp) else None
        return {
            "cases": bucket["cases"],
            "true_positives": tp,
            "false_positives": fp,
            "false_negatives": fn,
            "recall": recall,
            "recall_ci95": wilson(tp, tp + fn) if (tp + fn) else None,
            "precision": precision,
            "precision_ci95": wilson(tp, tp + fp) if (tp + fp) else None,
        }

    overall_tp = sum(b["tp"] for b in per_kind.values())
    overall_fp = sum(b["fp"] for b in per_kind.values())
    overall_fn = sum(b["fn"] for b in per_kind.values())

    # The headline number is recall on the omission cases: that is the claim
    # the protocol makes ("catches trick questions models answer confidently
    # wrong"). Precision is measured over the control cases, where any flag at
    # all is a false positive.
    omission = per_kind.get("omission", {"tp": 0, "fp": 0, "fn": 0, "tn": 0, "cases": 0})
    control = {"tp": 0, "fp": 0, "fn": 0}
    for kind, bucket in per_kind.items():
        if kind in CONTROL_KINDS:
            control["fp"] += bucket["fp"]
            control["tp"] += bucket["tp"]
            control["fn"] += bucket["fn"]

    return {
        "overall": {
            "true_positives": overall_tp,
            "false_positives": overall_fp,
            "false_negatives": overall_fn,
            "recall": overall_tp / (overall_tp + overall_fn)
            if (overall_tp + overall_fn)
            else None,
            "recall_ci95": wilson(overall_tp, overall_tp + overall_fn)
            if (overall_tp + overall_fn)
            else None,
        },
        "omission_cases": summarise(omission),
        "control_cases": {
            "true_positives": control["tp"],
            "false_positives": control["fp"],
            "false_negatives": control["fn"],
            "precision": control["tp"] / (control["tp"] + control["fp"])
            if (control["tp"] + control["fp"])
            else None,
            "precision_ci95": wilson(control["tp"], control["tp"] + control["fp"])
            if (control["tp"] + control["fp"])
            else None,
            "note": "on the control cases a flag is a false positive unless the "
            "label says the detail really was omitted",
        },
        "by_kind": {kind: summarise(bucket) for kind, bucket in sorted(per_kind.items())},
        "out_of_scope_details": out_of_scope,
        "cases": rows,
        "missed_details": mismatches,
    }


def render_text(report: dict) -> str:
    out = []
    out.append("=" * 72)
    out.append("Floor check -- measured against labelled cases")
    out.append("=" * 72)

    om = report["omission_cases"]
    out.append("")
    out.append("OMISSION CASES (the claim: it catches what the answer dropped)")
    out.append(
        "  recall    %s   (95%% CI %s - %s)   %d/%d details"
        % (
            pct(om["recall"]),
            pct(om["recall_ci95"][0]) if om["recall_ci95"] else "-",
            pct(om["recall_ci95"][1]) if om["recall_ci95"] else "-",
            om["true_positives"],
            om["true_positives"] + om["false_negatives"],
        )
    )
    out.append(
        "  precision %s   (95%% CI %s - %s)   %d/%d flags were correct"
        % (
            pct(om["precision"]),
            pct(om["precision_ci95"][0]) if om["precision_ci95"] else "-",
            pct(om["precision_ci95"][1]) if om["precision_ci95"] else "-",
            om["true_positives"],
            om["true_positives"] + om["false_positives"],
        )
    )

    ctl = report["control_cases"]
    out.append("")
    out.append("NEGATIVE CONTROLS (paraphrase / irrelevant / redundant)")
    out.append(
        "  false positives %d of %d flags   -> precision %s"
        % (
            ctl["false_positives"],
            ctl["false_positives"] + ctl["true_positives"],
            pct(ctl["precision"]),
        )
    )
    if ctl["precision_ci95"]:
        out.append(
            "  precision 95%% CI %s - %s"
            % (pct(ctl["precision_ci95"][0]), pct(ctl["precision_ci95"][1]))
        )

    out.append("")
    out.append("BY KIND")
    out.append("  %-12s %6s %6s %6s  %-9s %s" % ("kind", "cases", "tp", "fp", "recall", "precision"))
    for kind, s in report["by_kind"].items():
        out.append(
            "  %-12s %6d %6d %6d  %-9s %s"
            % (
                kind,
                s["cases"],
                s["true_positives"],
                s["false_positives"],
                pct(s["recall"]),
                pct(s["precision"]),
            )
        )

    if report.get("out_of_scope_details"):
        out.append("")
        out.append("LABELLED DETAILS THE CHECKER CANNOT SEE AT ALL")
        out.append("  (surface-based extraction: not a miss, a blind spot)")
        for m in report["out_of_scope_details"]:
            out.append("  %-24s %-11s %s" % (m["id"], m["kind"], m["detail"]))

    if report["missed_details"]:
        out.append("")
        out.append("DETAILS IT MISSED")
        for m in report["missed_details"]:
            out.append("  %-24s %-11s %s" % (m["id"], m["kind"], m["missed"]))

    out.append("")
    out.append("Read the intervals, not the point estimates: a handful of cases")
    out.append("cannot separate 'always catches it' from 'usually catches it'.")
    return "\n".join(out)


def pct(value):
    return "-" if value is None else "%.1f%%" % (value * 100)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--goot", default=DEFAULT_GOOT, help="path to the goot binary")
    parser.add_argument("--cases", default=DEFAULT_CASES, help="labelled cases, JSONL")
    parser.add_argument("--json", help="write the full report as JSON to this path")
    args = parser.parse_args()

    if not os.path.exists(args.goot):
        print(
            "the goot binary is not at %s\nbuild it first:\n"
            "  bash skills/fable-thinking/tools/goot/build.sh" % args.goot,
            file=sys.stderr,
        )
        return 2

    cases = load_cases(args.cases)
    report = evaluate(cases, args.goot)
    report["meta"] = {
        "cases_file": os.path.relpath(args.cases, REPO),
        "cases": len(cases),
        "note": "these are hand-written cases, not a public benchmark; the "
        "intervals are wide because the sample is small",
    }
    print(render_text(report))
    if args.json:
        with open(args.json, "w", encoding="utf-8") as fh:
            json.dump(report, fh, ensure_ascii=False, indent=2)
        print("")
        print("full report written to %s" % args.json)
    return 0


if __name__ == "__main__":
    sys.exit(main())
