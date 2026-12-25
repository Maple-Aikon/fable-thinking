#!/usr/bin/env python3
"""Paired red-team replay: one frozen run, four arms, N repeats each.

Why this exists
---------------
The A/B/C/D batch of 2026-12-24 ran `goot solve` four times over. Every
run wrote its own branches and its own judge scores, so the difference
between two arms was the difference between two generations, not the
difference between two red teams. The generation noise and the judge noise
were folded into the arm difference.

This harness removes that confound. It takes ONE frozen run -- the
branches and the judge scores of a single `goot solve` -- and replays the
red team on it under four arms:

    width 2, no objection      width 2, objection
    width 4, no objection      width 4, objection

The branches and the scores are identical in all four arms. Only the red
team's prompt changes. That makes the comparison paired: the same branch
set, the same judge objection, the same model, the same temperature.

What it measures
----------------
Whether the red team killed anything, and how many branches survived.
It does NOT measure whether the final answer is better. The merge is not
run here: this harness is about the red team's behaviour, and the answer's
quality is a separate question (see the report, §3.2c).

Usage
-----
    python3 evals/pairing/run_paired_replay.py \
        --fixture <frozen.json> --goot <path/to/goot> \
        --base-url http://127.0.0.1:8799/v1 --model free-ais \
        --repeats 10 --out evals/pairing/results/pairing-<date>.jsonl

The frozen run may be a `goot solve` JSON (it has "branches" and
"scores") or a fixture file. Zero dependencies: the standard library only.
"""

import argparse
import concurrent.futures
import json
import math
import os
import shutil
import subprocess
import sys
import tempfile
import time

# The four arms. "width" is how many branches the red team is shown;
# "objection" says whether the judge's objection rides along in the prompt.
ARMS = [
    {"name": "w2-noobj", "width": 2, "objection": False},
    {"name": "w2-obj", "width": 2, "objection": True},
    {"name": "w4-noobj", "width": 4, "objection": False},
    {"name": "w4-obj", "width": 4, "objection": True},
]


# --------------------------------------------------------------------------
# The frozen run
# --------------------------------------------------------------------------
def load_fixture(path):
    """Read a frozen run: a fixture file or a `goot solve` JSON."""
    with open(path, "r", encoding="utf-8") as handle:
        raw = json.load(handle)

    if "branches" not in raw or "scores" not in raw:
        raise SystemExit(
            "the file has no \"branches\" and \"scores\": it is not a run this tool wrote"
        )

    branches = raw["branches"]
    scores = raw["scores"]

    # The red team sees the branches in judge order, best first. The
    # scores carry the order, so the branches are put in that order here
    # and the replay uses that order unchanged.
    order = [s["branch_id"] for s in scores]
    by_id = {b["id"]: b for b in branches}
    ordered = [by_id[i] for i in order if i in by_id]

    keep = len(raw.get("kept") or []) or 2
    return {
        "version": 1,
        "goal": raw.get("goal", ""),
        "ask": raw.get("ask", ""),
        "keep": keep,
        "branches": ordered,
        "scores": scores,
    }


# --------------------------------------------------------------------------
# One replay
# --------------------------------------------------------------------------
def run_once(goot_bin, fixture, arm, base_url, model, api_key, workdir):
    """Run one replay of the red team on the frozen run.

    The binary is copied into a clean directory with its own config, so a
    stray config on the machine cannot change what the replay does.
    """
    os.makedirs(workdir, exist_ok=True)
    binary = os.path.join(workdir, "goot")
    shutil.copy(goot_bin, binary)
    os.chmod(binary, 0o755)

    with open(os.path.join(workdir, "goot-config.json"), "w", encoding="utf-8") as handle:
        json.dump(
            {"api_key": api_key, "base_url": base_url, "model": model}, handle, indent=2
        )

    fixture_path = os.path.join(workdir, "fixture.json")
    with open(fixture_path, "w", encoding="utf-8") as handle:
        json.dump(fixture, handle, ensure_ascii=False)

    args = [
        binary,
        "replay",
        "--fixture",
        fixture_path,
        "--shortlist",
        str(arm["width"]),
        "--json",
    ]
    if not arm["objection"]:
        args.append("--no-objection")

    started = time.time()
    try:
        proc = subprocess.run(args, capture_output=True, text=True, timeout=600)
        stdout, stderr, code = proc.stdout, proc.stderr, proc.returncode
    except subprocess.TimeoutExpired:
        stdout, stderr, code = "", "timeout after 600s", -1
    elapsed = time.time() - started

    record = {
        "arm": arm["name"],
        "width": arm["width"],
        "objection": arm["objection"],
        "exit": code,
        "elapsed_s": round(elapsed, 2),
        "stderr_tail": stderr.strip().splitlines()[-1] if stderr.strip() else "",
    }

    payload = None
    try:
        payload = json.loads(stdout)
    except Exception:
        record["error"] = "the reply was not JSON"
        record["stdout_tail"] = stdout.strip()[-400:]
        return record

    kills = payload.get("kills") or []
    killed = [k for k in kills if k.get("killed")]
    record["shortlist"] = payload.get("shortlist") or []
    record["kills"] = kills
    record["killed_ids"] = [k.get("id") for k in killed]
    record["n_killed"] = len(killed)
    record["kept"] = payload.get("kept") or []
    record["kept_empty"] = bool(payload.get("kept_empty")) or not record["kept"]
    record["degraded"] = bool(payload.get("degraded"))
    record["objection_in_prompt"] = bool(payload.get("objection_in_prompt"))
    record["has_kill"] = len(killed) > 0
    return record


# --------------------------------------------------------------------------
# Statistics
# --------------------------------------------------------------------------
def mcnemar_exact(b, c):
    """Two-sided exact McNemar p-value for the discordant pairs.

    b = pairs where arm 1 said yes and arm 2 said no
    c = pairs where arm 1 said no and arm 2 said yes

    The p-value is the probability of the more extreme tail of the
    binomial distribution with n = b + c trials and p = 0.5.
    """
    n = b + c
    if n == 0:
        return 1.0
    smaller = min(b, c)
    tail = sum(math.comb(n, k) for k in range(smaller + 1))
    p = 2.0 * tail / (2.0 ** n)
    return min(1.0, p)


def wilson(successes, total, z=1.959963984540054):
    """Wilson score interval for a proportion."""
    if total == 0:
        return (0.0, 0.0)
    phat = successes / total
    denom = 1 + z * z / total
    centre = (phat + z * z / (2 * total)) / denom
    margin = z * math.sqrt(phat * (1 - phat) / total + z * z / (4 * total * total)) / denom
    return (max(0.0, centre - margin), min(1.0, centre + margin))


def summarise(records):
    """Per-arm counts and the paired comparisons between them."""
    by_arm = {}
    for record in records:
        if "error" in record:
            continue
        by_arm.setdefault(record["arm"], []).append(record)

    summary = {"arms": {}, "comparisons": []}

    for arm in ARMS:
        rows = by_arm.get(arm["name"], [])
        total = len(rows)
        with_kill = sum(1 for r in rows if r.get("has_kill"))
        killed_empty = sum(1 for r in rows if r.get("kept_empty"))
        degraded = sum(1 for r in rows if r.get("degraded"))
        kills = sum(r.get("n_killed", 0) for r in rows)
        low, high = wilson(with_kill, total)
        summary["arms"][arm["name"]] = {
            "n": total,
            "runs_with_a_kill": with_kill,
            "pct_with_a_kill": round(100.0 * with_kill / total, 1) if total else None,
            "wilson95_pct": [round(100 * low, 1), round(100 * high, 1)] if total else None,
            "kills_total": kills,
            "kills_per_run": round(kills / total, 2) if total else None,
            "runs_with_kept_empty": killed_empty,
            "runs_degraded": degraded,
        }

    # Paired comparisons: the same repeat number, the same frozen run.
    def paired(arm_a, arm_b, field="has_kill"):
        a_rows = {
            (r.get("fixture", 0), r["repeat"]): r
            for r in by_arm.get(arm_a, [])
            if "repeat" in r
        }
        b_rows = {
            (r.get("fixture", 0), r["repeat"]): r
            for r in by_arm.get(arm_b, [])
            if "repeat" in r
        }
        shared = sorted(set(a_rows) & set(b_rows))
        b = c = 0
        for key in shared:
            a_yes = bool(a_rows[key].get(field))
            b_yes = bool(b_rows[key].get(field))
            if a_yes and not b_yes:
                b += 1
            elif b_yes and not a_yes:
                c += 1
        return {
            "arms": [arm_a, arm_b],
            "outcome": field,
            "paired_n": len(shared),
            "a_kill_b_not": b,
            "a_not_b_kill": c,
            "mcnemar_exact_p": round(mcnemar_exact(b, c), 4),
        }

    # The two questions of interest: does the width matter, does the
    # objection matter, and do they interact.
    summary["comparisons"] = [
        paired("w2-noobj", "w4-noobj"),
        paired("w2-obj", "w4-obj"),
        paired("w2-noobj", "w2-obj"),
        paired("w4-noobj", "w4-obj"),
    ]

    # The same four comparisons on the second outcome: the red team killed
    # everything, so there is no answer left to merge. This is the failure
    # D-9 of the 2026-12-24 batch showed, so it is measured on its own.
    summary["comparisons_kept_empty"] = [
        paired("w2-noobj", "w4-noobj", "kept_empty"),
        paired("w2-obj", "w4-obj", "kept_empty"),
        paired("w2-noobj", "w2-obj", "kept_empty"),
        paired("w4-noobj", "w4-obj", "kept_empty"),
    ]

    # The factorial contrast: wide vs narrow, pooled over objection.
    wide_rows = by_arm.get("w4-noobj", []) + by_arm.get("w4-obj", [])
    narrow_rows = by_arm.get("w2-noobj", []) + by_arm.get("w2-obj", [])
    wide_yes = sum(1 for r in wide_rows if r.get("has_kill"))
    narrow_yes = sum(1 for r in narrow_rows if r.get("has_kill"))
    summary["pooled_width"] = {
        "wide": {"n": len(wide_rows), "with_kill": wide_yes},
        "narrow": {"n": len(narrow_rows), "with_kill": narrow_yes},
    }

    obj_rows = by_arm.get("w2-obj", []) + by_arm.get("w4-obj", [])
    noobj_rows = by_arm.get("w2-noobj", []) + by_arm.get("w4-noobj", [])
    summary["pooled_objection"] = {
        "with_objection": {"n": len(obj_rows), "with_kill": sum(1 for r in obj_rows if r.get("has_kill"))},
        "without": {"n": len(noobj_rows), "with_kill": sum(1 for r in noobj_rows if r.get("has_kill"))},
    }

    return summary


# --------------------------------------------------------------------------
def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--fixture",
        required=True,
        action="append",
        help="the frozen run (solve.json or a fixture); give it more than once to replay several runs",
    )
    parser.add_argument("--goot", required=True, help="path to the goot binary")
    parser.add_argument("--base-url", default="http://127.0.0.1:8799/v1")
    parser.add_argument("--model", default="free-ais")
    parser.add_argument("--api-key", default="sk-local")
    parser.add_argument("--repeats", type=int, default=10)
    parser.add_argument("--out", required=True, help="the JSONL file to write")
    parser.add_argument("--keep-root", default=None, help="where the per-run workdirs go")
    parser.add_argument(
        "--parallel", type=int, default=6, help="how many replays run at once (default 6)"
    )
    args = parser.parse_args()

    fixtures = [load_fixture(path) for path in args.fixture]
    for path, fixture in zip(args.fixture, fixtures):
        print(
            "frozen run {}: {} branches, {} scores, keep={}".format(
                path, len(fixture["branches"]), len(fixture["scores"]), fixture["keep"]
            ),
            file=sys.stderr,
        )

    root = args.keep_root or tempfile.mkdtemp(prefix="goot-pairing-")
    os.makedirs(root, exist_ok=True)
    out_dir = os.path.dirname(os.path.abspath(args.out))
    if out_dir:
        os.makedirs(out_dir, exist_ok=True)

    # Every (fixture, repeat, arm) is one job. The jobs run in parallel:
    # the model is the bottleneck and the harness is not. The order inside
    # a repeat is still rotated (the `slot` field), so a reader can check
    # that no arm sat in the same position every time.
    jobs = []
    for fixture_index, fixture in enumerate(fixtures):
        for repeat in range(args.repeats):
            order = ARMS[repeat % len(ARMS):] + ARMS[: repeat % len(ARMS)]
            for slot, arm in enumerate(order):
                jobs.append((fixture_index, fixture, repeat, slot, arm))

    def job(args_tuple):
        fixture_index, fixture, repeat, slot, arm = args_tuple
        workdir = os.path.join(
            root, "f{}-{}-{}".format(fixture_index, arm["name"], repeat)
        )
        record = run_once(
            args.goot, fixture, arm, args.base_url, args.model, args.api_key, workdir
        )
        record["repeat"] = repeat
        record["fixture"] = fixture_index
        record["slot"] = slot
        return record

    records = []
    with concurrent.futures.ThreadPoolExecutor(max_workers=args.parallel) as pool:
        for record in pool.map(job, jobs):
            records.append(record)
            with open(args.out, "a", encoding="utf-8") as handle:
                handle.write(json.dumps(record, ensure_ascii=False) + "\n")
            print(
                "fixture {} repeat {} {}: kills={} kept={} exit={}".format(
                    record["fixture"], record["repeat"],
                    record["arm"],
                    record.get("n_killed", "-"),
                    record.get("kept", "-"),
                    record.get("exit"),
                ),
                file=sys.stderr,
            )

    summary = summarise(records)
    summary_path = args.out.replace(".jsonl", "-summary.json")
    with open(summary_path, "w", encoding="utf-8") as handle:
        json.dump(summary, handle, ensure_ascii=False, indent=2)

    print(json.dumps(summary, ensure_ascii=False, indent=2))
    print("\nraw: {}\nsummary: {}".format(args.out, summary_path), file=sys.stderr)


if __name__ == "__main__":
    main()
