#!/usr/bin/env python3
"""Which sort reproduces the oracle, on the ROUNDED scores?

Probe v1 compared candidate algorithms on the RAW metric values. That was
wrong: the oracle sorts the ROUNDED score
(`round(min(max(score, 0.0), 1.0), 4)`), so rounding can create TIES that the
raw values did not have -- and a tie is where the sort's tie-breaking shows.

This probe computes the oracle's real rounded scores, then compares:

  reference  CPython's own `list.sort(key=..., reverse=True)` on those scores
             (the oracle's literal call -- so it must match the oracle 100%)
  candidates the algorithms a Rust port could implement

Run:  python3 tests/golden/probe_sort_algorithm.py
"""
import functools
import json
import os
import random
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
NAN = float("nan")

WEIGHTS_DEBUG = [
    ("diagnostic_cost", 0.30),
    ("likelihood", 0.35),
    ("evidence_fit", 0.25),
    ("simplicity", 0.10),
]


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


def rounded_scores(values):
    """The oracle's rounded score for each supplied diagnostic_cost."""
    scores = []
    for value in values:
        score = 0.0
        for key, weight in WEIGHTS_DEBUG:
            metric = value if key == "diagnostic_cost" else 0.5
            score += metric * weight
        scores.append(round(min(max(score, 0.0), 1.0), 4))
    return scores


def oracle_order(values):
    """The oracle's row order, by input index."""
    thoughts = [{
        "id": chr(ord("A") + index),
        "content": "content-{}".format(index),
        "metrics": {"diagnostic_cost": value},
    } for index, value in enumerate(values)]
    payload = json.dumps({"task_type": "debug", "thoughts": thoughts})
    proc = subprocess.run(
        [sys.executable, ORACLE], input=payload.encode("utf-8"),
        stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    if proc.returncode != 0:
        raise RuntimeError(proc.stderr.decode("utf-8", "replace"))
    doc = json.loads(proc.stdout.decode("utf-8"))
    index_by_id = {chr(ord("A") + i): i for i in range(len(values))}
    return [index_by_id[row["id"]] for row in doc["scores"]]


def cpython_order(scores):
    """CPython's `list.sort(key=..., reverse=True)` -- the oracle's own call."""
    rows = list(range(len(scores)))
    rows.sort(key=lambda i: scores[i], reverse=True)
    return rows


# ---------------------------------------------------------------------------
# Candidates
# ---------------------------------------------------------------------------

def cand_nan_equal_everything(scores):
    """NaN compares EQUAL to everything (so it is a tie with every row)."""
    rows = list(range(len(scores)))

    def cmp(a, b):
        va, vb = scores[a], scores[b]
        if va != va or vb != vb:
            return 0
        if va < vb:
            return -1
        if va > vb:
            return 1
        return 0

    rows.sort(key=functools.cmp_to_key(cmp), reverse=True)
    return rows


def cand_nan_last(scores):
    """The plan's claim: NaN sorts last."""
    rows = list(range(len(scores)))

    def key(index):
        value = scores[index]
        return (1, 0.0) if value != value else (0, -value)

    rows.sort(key=key)
    return rows


def cand_reverse_insertion(scores):
    """reverse -> stable insertion sort (ascending) -> reverse."""
    rows = list(range(len(scores)))
    rows.reverse()
    for i in range(1, len(rows)):
        key = rows[i]
        value = scores[key]
        j = i - 1
        while j >= 0 and scores[rows[j]] < value:
            rows[j + 1] = rows[j]
            j -= 1
        rows[j + 1] = key
    rows.reverse()
    return rows


def cand_reverse_merge(scores):
    """reverse -> stable merge sort (ascending) -> reverse."""
    rows = list(range(len(scores)))

    def merge_sort(items):
        if len(items) <= 1:
            return items
        mid = len(items) // 2
        left = merge_sort(items[:mid])
        right = merge_sort(items[mid:])
        out = []
        i = j = 0
        while i < len(left) and j < len(right):
            if scores[left[i]] < scores[right[j]]:
                out.append(left[i])
                i += 1
            else:
                out.append(right[j])
                j += 1
        out.extend(left[i:])
        out.extend(right[j:])
        return out

    rows.reverse()
    rows = merge_sort(rows)
    rows.reverse()
    return rows


CANDIDATES = {
    "nan-equal-everything": cand_nan_equal_everything,
    "nan-last (the plan's claim)": cand_nan_last,
    "reverse+stable-insertion": cand_reverse_insertion,
    "reverse+stable-merge": cand_reverse_merge,
}


def random_batch(rng, size):
    values = []
    for _ in range(size):
        roll = rng.random()
        if roll < 0.3:
            values.append(NAN)
        elif roll < 0.6:
            values.append(round(rng.uniform(-1, 1), 4))
        else:
            values.append(round(rng.uniform(-1, 1), 2))
    return values


def main():
    if not os.path.exists(ORACLE):
        print("the oracle is gone:", ORACLE)
        return 1

    rng = random.Random(20261222)
    mismatches = {name: 0 for name in CANDIDATES}
    ref_mismatch = 0
    total = 0
    first_fail = {}
    nan_batch_fail = {name: 0 for name in CANDIDATES}
    nan_batches = 0

    for size in (2, 3, 4, 5, 8, 12, 20, 40, 80):
        for _ in range(80):
            values = random_batch(rng, size)
            total += 1
            has_nan = any(v != v for v in values)
            if has_nan:
                nan_batches += 1
            scores = rounded_scores(values)
            expected = oracle_order(values)
            reference = cpython_order(scores)
            if reference != expected:
                ref_mismatch += 1
                if "reference" not in first_fail:
                    first_fail["reference"] = (values, scores, expected, reference)
            for name, candidate in CANDIDATES.items():
                got = candidate(scores)
                if got != expected:
                    mismatches[name] += 1
                    if has_nan:
                        nan_batch_fail[name] += 1
                    if name not in first_fail:
                        first_fail[name] = (values, scores, expected, got)

    print("batches: {}  (with NaN: {})".format(total, nan_batches))
    print("REFERENCE  cpython list.sort(reverse=True) on rounded scores:")
    print("            mismatches vs the oracle: {}/{}".format(ref_mismatch, total))
    print()
    for name in CANDIDATES:
        print("  {:28s} mismatches: {}/{}   (nan batches: {})".format(
            name, mismatches[name], total, nan_batch_fail[name]))

    print()
    for name, (values, scores, expected, got) in first_fail.items():
        print("--- first failure for {} ---".format(name))
        print("  values : {}".format(["nan" if v != v else v for v in values]))
        print("  scores : {}".format(["nan" if s != s else s for s in scores]))
        print("  oracle : {}".format(expected))
        print("  algo   : {}".format(got))

    return 0


if __name__ == "__main__":
    sys.exit(main())
