#!/usr/bin/env python3
"""Check a Floor report against a floor -- a minimum, not a target.

The point of this gate is to notice a **drop**, not to demand a number
nobody has earned. The Floor check's honest number is the holdout set's, and
the holdout is small: with 13 details, a single changed detail moves recall
by more than seven points. So the gate is deliberately loose, and the
numbers themselves stay in the report for a human to read.

    python3 evals/check_floor.py /tmp/floor-holdout.json --min-recall 0.70

Exit 0 when the floor holds, 1 when it does not, 2 when the report cannot
be read.
"""

from __future__ import annotations

import argparse
import json
import sys


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("report", help="the JSON report written by run_floor_eval.py")
    parser.add_argument("--min-recall", type=float, default=0.70)
    parser.add_argument("--max-false-positives", type=int, default=None)
    args = parser.parse_args()

    try:
        with open(args.report, encoding="utf-8") as fh:
            report = json.load(fh)
    except (OSError, json.JSONDecodeError) as err:
        print("cannot read the report %s: %s" % (args.report, err), file=sys.stderr)
        return 2

    omission = report.get("omission_cases", {})
    recall = omission.get("recall")
    if recall is None:
        print("the report has no recall for the omission cases", file=sys.stderr)
        return 2

    failures = []
    if recall < args.min_recall:
        failures.append(
            "recall %.1f%% is below the floor of %.1f%%"
            % (recall * 100, args.min_recall * 100)
        )

    control = report.get("control_cases", {})
    false_positives = control.get("false_positives", 0)
    if args.max_false_positives is not None and false_positives > args.max_false_positives:
        failures.append(
            "%d false positives on the control cases, more than the allowed %d"
            % (false_positives, args.max_false_positives)
        )

    print("recall on the omission cases: %.1f%% (floor %.1f%%)"
          % (recall * 100, args.min_recall * 100))
    print("false positives on the control cases: %d" % false_positives)

    if failures:
        print("")
        for failure in failures:
            print("FAIL: %s" % failure)
        return 1

    print("")
    print("OK: the floor holds.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
