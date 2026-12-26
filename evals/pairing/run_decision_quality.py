#!/usr/bin/env python3
"""The red team's decision, measured without the ordering.

Why this exists
---------------
§3.2c/§3.2e compared widths. That comparison cannot separate two things:

  (a) how many branches the red team was shown, and
  (b) how well the red team judged the ones it was shown.

A width-2 shortlist sees 2 of 4 branches, so it cannot kill all four, so
the survivors are never empty — the "answer availability" of width 2 is
arithmetic, not a better red team. And the survivors it merges are often
branches the red team never looked at, because `prune()` walks the whole
score list and promotes whatever was not killed.

The clean measurement holds the number of branches shown FIXED and varies
WHICH branches are shown, and in which order.

What this measures — and what it does not
-----------------------------------------
The metric is the red team's CONSISTENCY: does its verdict about a branch
change when a different branch sits next to it?

There is no label saying which branch should have been killed, so this is
NOT a measurement of accuracy, calibration or red-team quality. A red
team that always kills, or always keeps, can be perfectly consistent. A
verdict that changes with the companion can also be legitimate, if the
branches genuinely interact. So what comes out of this is an EXPLORATORY
stability measurement: how much of the red team's verdict is a property
of the branch, and how much is a property of the company it keeps?

That is still the thing §3.2e could not separate. The width difference
there mixed "how many branches it saw" with "what it decided", and the
number of branches it sees is exactly the kind of context that this
measurement varies on purpose.

The design
----------
Four branches give six unordered two-branch sets; each branch is in
exactly three of them, so no branch is judged more or less often than any
other. Each set is shown in BOTH orders, because the order of the
branches in the prompt can matter on its own. Each cell is repeated, so
that the effect of the companion can be told apart from the model's
sampling noise.

The four-branch arm is a REFERENCE, not a control: it sees a different
number of branches, a different amount of text and each branch only
once, so it is not a like-for-like comparison against the pairs.

Usage
-----
    python3 evals/pairing/run_decision_quality.py \
        --fixture /tmp/ab/fx2/queue-backlog-r0/solve.json \
        --goot /tmp/ab/goot-dec --model free-ais \
        --repeats 4 --parallel 3 \
        --out evals/pairing/results/decision-quality-<date>.jsonl

Zero dependencies: the standard library only.
"""

import argparse
import concurrent.futures
import errno
import itertools
import json
import os
import random
import shutil
import subprocess
import sys
import tempfile
import time

# How many times a call is retried when the transport fails. A transport
# failure is not a measurement: the model never answered, so it is not
# "the red team kept the branch".
ATTEMPTS = 4
SPAWN_ATTEMPTS = 5
# The proxy's quota is per day, so a 429 can need a real wait.
RATE_LIMIT_WAIT = 45

# The reference arm: the red team sees every branch. This is the
# production configuration (width 4, objection on).
REFERENCE_SIZE = 4


def load_fixture(path):
    """Read a frozen run and return the branches in score order."""
    with open(path, "r", encoding="utf-8") as handle:
        raw = json.load(handle)
    if "branches" not in raw or "scores" not in raw:
        raise SystemExit(
            "the file has no \"branches\" and \"scores\": it is not a run this tool wrote"
        )
    order = [s["branch_id"] for s in raw["scores"]]
    by_id = {b["id"]: b for b in raw["branches"]}
    ordered = [by_id[i] for i in order if i in by_id]
    if len(ordered) < REFERENCE_SIZE:
        raise SystemExit("the fixture has fewer than four branches: {}".format(path))
    return {
        "goal": raw.get("goal", ""),
        "ask": raw.get("ask", ""),
        "branches": ordered,
        "scores": raw["scores"],
    }


def write_workdir(workdir, base_url, model, api_key):
    """A directory with its own copy of the binary and its own config.

    `goot` reads goot-config.json from the directory of its own binary, so
    the config has to sit next to the copy.
    """
    os.makedirs(workdir, exist_ok=True)
    binary = os.path.join(workdir, "goot")
    shutil.copy(GOOT_BIN, binary)
    os.chmod(binary, 0o755)
    with open(os.path.join(workdir, "goot-config.json"), "w", encoding="utf-8") as handle:
        json.dump(
            {"api_key": api_key, "base_url": base_url, "model": model},
            handle,
            indent=2,
        )
    return binary


def attempt(binary, fixture_path, ids, timeout, objection):
    """One replay of the red team on a named set of branches.

    `--decision-only` is what keeps this a measurement of the red team:
    the branches it was shown are the only branches that can survive, so
    nothing outside the set is promoted into the answer and the outcome
    does not depend on the score ordering.
    """
    cmd = [
        binary, "replay",
        "--fixture", fixture_path,
        "--shortlist-set", ",".join(ids),
        "--decision-only",
        "--json",
    ]
    if not objection:
        cmd.append("--no-objection")

    started = time.time()
    # A freshly copied binary can still be held open by the kernel for a
    # moment ("Text file busy"); that is not a failure of the call, so the
    # spawn is retried with a short backoff.
    proc = None
    for attempt_no in range(SPAWN_ATTEMPTS):
        try:
            proc = subprocess.run(
                cmd, cwd=os.path.dirname(binary), capture_output=True, text=True,
                timeout=timeout,
            )
            break
        except subprocess.TimeoutExpired:
            return {"error": "timeout", "elapsed_s": round(time.time() - started, 1)}
        except OSError as exc:
            if exc.errno != errno.ETXTBSY or attempt_no == SPAWN_ATTEMPTS - 1:
                return {
                    "error": "spawn failed: {}".format(exc),
                    "elapsed_s": round(time.time() - started, 1),
                }
            time.sleep(0.4 * (attempt_no + 1))
    if proc is None:
        return {"error": "not spawned", "elapsed_s": round(time.time() - started, 1)}
    elapsed = time.time() - started

    if proc.returncode != 0:
        stderr = proc.stderr.strip()
        return {
            "error": "exit {}: {}".format(proc.returncode, stderr[:200]),
            # The proxy answers 429 when its daily quota for a deployment is
            # spent. That is a wait, not a wrong answer, so it is told apart
            # from a real failure and retried slowly.
            "rate_limited": "429" in stderr,
            "elapsed_s": round(elapsed, 1),
        }

    try:
        data = json.loads(proc.stdout)
    except Exception as exc:  # noqa: BLE001
        return {"error": "unreadable output: {}".format(exc), "elapsed_s": round(elapsed, 1)}

    killed = [k for k in (data.get("kills") or []) if k.get("killed")]
    killed_ids = [k["id"] for k in killed]
    return {
        "shown": list(data.get("shortlist") or ids),
        # The proxy's alias can point at different backends over time, so the
        # model that actually answered is recorded with every cell.
        "backend": data.get("llm"),
        "killed_ids": killed_ids,
        "n_killed": len(killed_ids),
        "kept": data.get("kept") or [],
        "kept_empty": bool(data.get("kept_empty")),
        "degraded": bool(data.get("degraded")),
        "elapsed_s": round(elapsed, 1),
    }


def run_cell(fixture_path, ids, repeat, base_url, model, api_key, timeout, objection):
    """One cell of the design, retried while the transport fails."""
    work = tempfile.mkdtemp(prefix="dq-")
    try:
        binary = write_workdir(work, base_url, model, api_key)
        row = {"error": "not attempted"}
        tries = 0
        for attempt_no in range(ATTEMPTS):
            tries += 1
            row = attempt(binary, fixture_path, ids, timeout, objection)
            if not row.get("error"):
                break
            if row.get("rate_limited"):
                # Quota, not a bad call: wait longer and try again.
                time.sleep(RATE_LIMIT_WAIT * (attempt_no + 1))
        row["arm"] = "set-" + "-".join(ids)
        row["fixture"] = os.path.basename(os.path.dirname(fixture_path))
        row["model"] = model
        row["shown"] = row.get("shown", list(ids))
        row["repeat"] = repeat
        row["tries"] = tries
        row["reference"] = len(ids) == REFERENCE_SIZE
        return row
    finally:
        shutil.rmtree(work, ignore_errors=True)


def main():
    global GOOT_BIN

    ap = argparse.ArgumentParser()
    ap.add_argument("--fixture", required=True, action="append",
                    help="frozen run to replay; repeat for several fixtures")
    ap.add_argument("--goot", required=True, help="the goot binary to use")
    ap.add_argument("--model", required=True, help="model for the red team")
    ap.add_argument("--base-url", default="http://127.0.0.1:8799/v1")
    ap.add_argument("--api-key", default="sk-local")
    ap.add_argument("--repeats", type=int, default=4)
    ap.add_argument("--parallel", type=int, default=3)
    ap.add_argument("--timeout", type=int, default=300)
    ap.add_argument("--no-objection", action="store_true",
                    help="replay without the judge's objection in the prompt")
    ap.add_argument("--out", required=True)
    args = ap.parse_args()

    GOOT_BIN = os.path.abspath(args.goot)

    # Each fixture is a separate design: four branches give six unordered
    # two-branch sets, each shown in both orders. All fixtures are laid out
    # one after the other and then shuffled, so a slow drift of the proxy
    # cannot line up with one cell of one fixture.
    designs = []
    for raw_path in args.fixture:
        path = os.path.abspath(raw_path)
        fixture = load_fixture(path)
        ids = [b["id"] for b in fixture["branches"]][:REFERENCE_SIZE]
        if len(ids) != REFERENCE_SIZE:
            raise SystemExit("the fixture does not have four branches: {}".format(path))
        pairs = list(itertools.permutations(ids, 2))
        name = os.path.basename(os.path.dirname(path))
        designs.append((path, name, pairs + [tuple(ids)]))

    jobs = []
    for path, name, cells in designs:
        for repeat in range(args.repeats):
            for cell in cells:
                jobs.append((path, name, cell, repeat))
    random.Random(20261226).shuffle(jobs)

    results = []
    with concurrent.futures.ThreadPoolExecutor(max_workers=args.parallel) as pool:
        futures = [
            pool.submit(
                run_cell, path, cell, repeat, args.base_url, args.model,
                args.api_key, args.timeout, not args.no_objection,
            )
            for path, name, cell, repeat in jobs
        ]
        for index, future in enumerate(concurrent.futures.as_completed(futures), 1):
            row = future.result()
            results.append(row)
            if index % 20 == 0:
                print("  {}/{} cells".format(index, len(futures)), flush=True)

    with open(args.out, "w", encoding="utf-8") as handle:
        for row in results:
            handle.write(json.dumps(row, sort_keys=True) + "\n")

    errors = [r for r in results if r.get("error")]
    retried = [r for r in results if r.get("tries", 1) > 1]
    print("\ncells: {}  errors: {}  retried: {}".format(len(results), len(errors), len(retried)))
    for row in errors[:10]:
        print("  ! {}".format(row.get("error")))
    print("out: {}".format(args.out))
    return 0 if results and not errors else 1


if __name__ == "__main__":
    sys.exit(main())
