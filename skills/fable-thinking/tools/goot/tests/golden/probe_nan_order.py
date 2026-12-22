#!/usr/bin/env python3
"""Measure EXACTLY how the oracle orders NaN scores.

The plan claimed "NaN sorts last". That is false. CPython's
``list.sort(key=..., reverse=True)`` reverses, stable-sorts ascending, then
reverses again -- and a NaN key makes the comparator inconsistent.

This probe answers the question the port needs: given a batch, where does
each NaN row end up? It runs the REAL oracle (not a re-implementation) and
checks every permutation, so the Rust comparator is written from evidence.

Run:  python3 tests/golden/probe_nan_order.py
"""
import itertools
import json
import os
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))


def _find_oracle():
    probe = HERE
    for _ in range(6):
        candidate = os.path.join(probe, "scripts", "evaluate_thought.py")
        if os.path.exists(candidate):
            return candidate
        parent = os.path.dirname(probe)
        if parent == probe:
            break
        probe = parent
    return os.path.join(probe, "scripts", "evaluate_thought.py")


ORACLE = _find_oracle()
NAN = float("nan")


def run(payload):
    proc = subprocess.run(
        [sys.executable, ORACLE],
        input=payload.encode("utf-8"),
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
    )
    if proc.returncode != 0:
        raise RuntimeError(proc.stderr.decode("utf-8", "replace"))
    return json.loads(proc.stdout.decode("utf-8"))


def batch(values):
    """One thought per value, with a distinct content so nothing duplicates."""
    thoughts = []
    for index, value in enumerate(values):
        metrics = {"diagnostic_cost": value}
        thoughts.append({
            "id": chr(ord("A") + index),
            "content": "content-{}".format(index),
            "metrics": metrics,
        })
    return {"task_type": "debug", "thoughts": thoughts}


def order_of(values):
    """The oracle's row order, as a list of input indexes."""
    doc = run(json.dumps(batch(values)))
    index_by_id = {chr(ord("A") + i): i for i in range(len(values))}
    return [index_by_id[row["id"]] for row in doc["scores"]]


def main():
    if not os.path.exists(ORACLE):
        print("the oracle is gone:", ORACLE)
        return 1

    print("=== where does a single NaN end up? ===")
    # Every permutation of one NaN among three distinct values.
    values_pool = [NAN, 0.59, 0.53]
    holds_input_position = True
    for perm in itertools.permutations(values_pool):
        got = order_of(list(perm))
        nan_at = perm.index(NAN)
        ok = got.index(nan_at) == nan_at
        holds_input_position = holds_input_position and ok
        print("  input {} -> order {}  nan_index {} -> position {}  {}".format(
            ["nan" if v != v else "%.2f" % v for v in perm],
            got, nan_at, got.index(nan_at),
            "OK" if ok else "MOVED"))
    print("single NaN always keeps its input position:", holds_input_position)

    print()
    print("=== two NaNs, five slots ===")
    pool2 = [NAN, NAN, 0.59, 0.53, 0.41]
    moved = 0
    total = 0
    for perm in itertools.permutations(pool2):
        got = order_of(list(perm))
        total += 1
        nan_positions = [i for i, v in enumerate(perm) if v != v]
        got_nan_positions = [got.index(i) for i in nan_positions]
        if sorted(got_nan_positions) != nan_positions:
            moved += 1
            if moved <= 5:
                print("  MOVED: input nan slots {} -> order {}".format(
                    nan_positions, got))
    print("permutations with two NaNs: {}; moved: {}".format(total, moved))

    print()
    print("=== does the NaN row keep its neighbours' relative order? ===")
    for perm in itertools.permutations([NAN, 0.59, 0.53]):
        got = order_of(list(perm))
        print("  input {} -> {}".format(
            ["nan" if v != v else "%.2f" % v for v in perm], got))

    return 0


if __name__ == "__main__":
    sys.exit(main())
