#!/usr/bin/env python3
"""Regenerate and verify the golden vectors for the Rust thought scorer.

The vectors hold the ORACLE'S EXACT STDOUT BYTES -- the contract is
byte-level, not value-level.  `scripts/evaluate_thought.py` is deleted once
the Rust port reaches parity, so this file carries an INLINED COPY of the
oracle's arithmetic and can regenerate the vectors without it.

Usage:
  python3 tests/golden/generate.py             regenerate the golden file
  python3 tests/golden/generate.py --check      fail if the committed file is stale
  python3 tests/golden/generate.py --verify     also diff against the real
                                                 oracle script, when it still exists

`--verify` is the evidence that the inlined copy still IS the oracle: it runs
both implementations on every case and reports every byte difference.
"""

import json
import os
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))


def _find_oracle():
    """Walk up from the golden dir until `scripts/evaluate_thought.py` appears.

    The goot tree lives at `<skill>/tools/goot/`, so the oracle is a few
    levels up. Walking up is more durable than counting levels.
    """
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
GOLDEN = os.path.join(HERE, "thought_score_vectors.json")

sys.path.insert(0, HERE)
from cases import CASES  # noqa: E402


# ---------------------------------------------------------------------------
# INLINED COPY of skills/fable-thinking/scripts/evaluate_thought.py
#
# Kept verbatim so the vectors stay regenerable after the script is deleted.
# `--verify` proves this copy still matches the original, byte for byte.
# ---------------------------------------------------------------------------

WEIGHTS = {
    "code-gen": {
        "risk_inverted": 0.25,
        "simplicity": 0.25,
        "diagnostic_cost": 0.20,
        "likelihood": 0.20,
        "uniqueness": 0.10,
    },
    "research": {
        "diagnostic_cost": 0.30,
        "likelihood": 0.30,
        "uniqueness": 0.25,
        "simplicity": 0.15,
    },
    "debug": {
        "diagnostic_cost": 0.30,
        "likelihood": 0.35,
        "evidence_fit": 0.25,
        "simplicity": 0.10,
    },
}


def score_thought(thought, weights, all_thoughts):
    metrics = thought.get("metrics", {})
    score = 0.0

    for key, weight in weights.items():
        value = metrics.get(key, 0.5)
        score += value * weight

    content = thought.get("content", "")
    duplicates = sum(
        1 for t in all_thoughts
        if t.get("content", "") == content and t.get("id") != thought.get("id")
    )
    if duplicates > 0:
        score *= 0.5

    return round(min(max(score, 0.0), 1.0), 4)


def oracle_stdout(payload):
    """The oracle's stdout for one payload, computed by the inlined copy."""
    data = json.loads(payload)
    task_type = data.get("task_type", "debug")
    thoughts = data.get("thoughts", [])
    threshold = data.get("prune_threshold", 0.15)
    max_keep = data.get("max_keep", 3)

    weights = WEIGHTS.get(task_type, WEIGHTS["debug"])

    results = []
    for thought in thoughts:
        score = score_thought(thought, weights, thoughts)
        results.append({
            "id": thought.get("id", "?"),
            "content": thought.get("content", "")[:80],
            "score": score,
            "keep": score >= threshold,
        })

    results.sort(key=lambda r: r["score"], reverse=True)

    kept = [r for r in results if r["keep"]]
    selected_ids = [r["id"] for r in kept[:max_keep]]

    output = {
        "scores": results,
        "selected": selected_ids,
        "summary": "Selected {}/{} thoughts (threshold={}, max_keep={})".format(
            len(selected_ids), len(thoughts), threshold, max_keep),
    }

    return json.dumps(output, indent=2) + chr(10)


def real_oracle_stdout(payload):
    """The oracle's stdout, straight from the real script."""
    proc = subprocess.run(
        [sys.executable, ORACLE],
        input=payload.encode("utf-8"),
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
    )
    if proc.returncode != 0:
        raise RuntimeError(
            "oracle exited {}: {}".format(proc.returncode, proc.stderr.decode("utf-8", "replace")))
    return proc.stdout.decode("utf-8")


def check_expectations(case, stdout):
    """Check the numbers the plan documents, against the produced bytes."""
    problems = []
    parsed = json.loads(stdout)
    expect = case.get("expect")
    if not expect:
        return problems

    rows = parsed["scores"]
    want_scores = expect.get("scores")
    if want_scores is not None:
        if len(rows) != len(want_scores):
            problems.append("expected {} rows, got {}".format(len(want_scores), len(rows)))
        else:
            for index, want in enumerate(want_scores):
                got = rows[index]
                if want[0] is not None and json.dumps(got["id"]) != want[0]:
                    problems.append(
                        "row {}: id is {}, expected {}".format(index, json.dumps(got["id"]), want[0]))
                want_score = want[1]
                got_score = got["score"]
                if isinstance(want_score, str):
                    same = got_score != got_score  # NaN
                else:
                    same = abs(got_score - want_score) < 1e-12
                if not same:
                    problems.append(
                        "row {}: score is {}, expected {}".format(index, got_score, want_score))
                if len(want) > 2 and got["keep"] != want[2]:
                    problems.append(
                        "row {}: keep is {}, expected {}".format(index, got["keep"], want[2]))

    want_selected = expect.get("selected")
    if want_selected is not None:
        got_selected = [json.dumps(v) for v in parsed["selected"]]
        if got_selected != want_selected:
            problems.append(
                "selected is {}, expected {}".format(got_selected, want_selected))

    want_summary = expect.get("summary")
    if want_summary is not None and parsed["summary"] != want_summary:
        problems.append("summary is {!r}, expected {!r}".format(parsed["summary"], want_summary))

    return problems


def main():
    check_only = "--check" in sys.argv
    verify = "--verify" in sys.argv

    oracle_present = os.path.exists(ORACLE)
    if verify and not oracle_present:
        print("cannot --verify: the oracle script is gone ({})".format(ORACLE))
        return 1

    records = []
    mismatches = []
    failures = []

    for case in CASES:
        payload = case["input"]
        expected = oracle_stdout(payload)

        if verify:
            real = real_oracle_stdout(payload)
            if real != expected:
                mismatches.append(case["name"])

        problems = check_expectations(case, expected)
        if problems:
            failures.append((case["name"], problems))

        records.append({
            "name": case["name"],
            "task_type": case.get("task_type"),
            "input": payload,
            "expected_stdout": expected,
        })

    if mismatches:
        print("INLINED COPY DIVERGES FROM THE ORACLE on {} case(s): {}".format(
            len(mismatches), ", ".join(mismatches)))
        return 1

    if failures:
        print("DOCUMENTED CLAIMS FAILED on {} case(s):".format(len(failures)))
        for name, problems in failures:
            print("  {}:".format(name))
            for problem in problems:
                print("    - {}".format(problem))
        return 1

    blob = json.dumps(records, indent=2, ensure_ascii=True) + chr(10)

    if check_only:
        if not os.path.exists(GOLDEN):
            print("the golden file is missing: {}".format(GOLDEN))
            return 1
        with open(GOLDEN, "r", encoding="utf-8") as handle:
            current = handle.read()
        if current != blob:
            print("the golden file is STALE -- rerun: python3 tests/golden/generate.py")
            return 1
        print("golden file is current ({} cases)".format(len(records)))
        return 0

    with open(GOLDEN, "w", encoding="utf-8") as handle:
        handle.write(blob)

    print("wrote {} cases to {}".format(len(records), GOLDEN))
    if verify:
        print("verified byte-for-byte against {}".format(ORACLE))
    return 0


if __name__ == "__main__":
    sys.exit(main())
