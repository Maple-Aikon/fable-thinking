#!/usr/bin/env python3
"""Tests for the dedupe rule of the pool-five analyzer.

The raw file of a resumed run can hold more than one row for one
cell: the first attempt was lost to the transport, the second was
measured. Reading the first row would keep the loss; reading the last
row blindly would keep a loss even when a good row follows it. The
rule under test: among the rows of one cell, the last row that
carries a MEASUREMENT wins; if none carries one, the cell is lost.

Run: python3 evals/pairing/test_dedupe.py
"""
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

from analyze_pool5 import cell_utility, dedupe  # noqa: E402


def row(fixture, repeat, arm, **kw):
    base = {"fixture": fixture, "repeat": repeat, "arm": arm}
    base.update(kw)
    return base


def check():
    cases = []

    # A loss followed by a measurement: the measurement wins.
    rows = [row(0, 0, "w2", error="lost"),
            row(0, 0, "w2", rubric_total=50, rubric_source="LLM_JUDGE")]
    rows, dup = dedupe(rows)
    assert len(rows) == 1 and rows[0]["rubric_total"] == 50, rows
    assert dup == 1
    cases.append("a loss followed by a measurement: the measurement wins")

    # A measurement followed by a loss: the measurement still wins.
    rows = [row(0, 0, "w2", rubric_total=50, rubric_source="LLM_JUDGE"),
            row(0, 0, "w2", error="lost")]
    rows, dup = dedupe(rows)
    assert len(rows) == 1 and rows[0]["rubric_total"] == 50, rows
    cases.append("a measurement followed by a loss: the measurement wins")

    # Only losses: one row is kept and the cell still counts as lost.
    rows = [row(0, 0, "w2", error="a"), row(0, 0, "w2", error="b")]
    rows, dup = dedupe(rows)
    assert len(rows) == 1 and cell_utility(rows[0]) is None, rows
    assert dup == 1
    cases.append("only losses: one row, and the cell is still lost")

    # No answer IS a measurement (utility 0), not a loss.
    rows = [row(0, 0, "w2", merged_answer="", no_answer=True,
                rubric_total=0, rubric_source="LLM_JUDGE"),
            row(0, 0, "w2", error="lost")]
    rows, dup = dedupe(rows)
    assert len(rows) == 1 and cell_utility(rows[0]) == 0.0, rows
    cases.append("no answer (utility 0) beats a later loss")

    # Distinct cells are untouched and keep their order.
    rows = [row(0, 0, "w2", rubric_total=10, rubric_source="LLM_JUDGE"),
            row(0, 1, "w2", rubric_total=20, rubric_source="LLM_JUDGE"),
            row(1, 0, "w2", rubric_total=30, rubric_source="LLM_JUDGE")]
    rows, dup = dedupe(rows)
    assert len(rows) == 3 and dup == 0
    assert [r["repeat"] for r in rows] == [0, 1, 0]
    cases.append("distinct cells are kept, in order")

    for case in cases:
        print("PASS", case)
    print("ALL", len(cases), "PASS")


if __name__ == "__main__":
    check()
