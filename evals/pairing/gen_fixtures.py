#!/usr/bin/env python3
"""Generate frozen fixtures for the merged-answer eval, one per task.

Each task is a different debugging/decision problem, so the fixtures are not
repeats of one cluster: the report treats a fixture as the unit of independence.
Every fixture is a real `goot solve` run (4 branches, 4 judge scores), frozen to
JSON so the replay harness can replay it against different arms.

Usage:
  gen_fixtures.py --goot <bin> --out <dir> [--config <path>] [--repeat N]

The config file (goot-config.json) is copied next to the binary's directory and
into each work dir, because `goot` reads the config next to the binary.
"""

import argparse
import json
import os
import shutil
import subprocess
import sys
import time

# Eight distinct tasks. Each is a real-world engineering decision problem with
# enough room for genuinely different approaches (so the branches differ).
TASKS = [
    {
        "slug": "etl-overrun",
        "goal": "the nightly batch job finishes before the reporting deadline",
        "ask": "Our nightly ETL batch overruns the 6am reporting deadline. Where does the time actually go, and how do we cut it without dropping rows?",
    },
    {
        "slug": "cache-stampede",
        "goal": "the CDN cache serves stale content after a publish",
        "ask": "After publishing new content the CDN keeps serving the old version for a few minutes. What causes the stale window, and how do we make a publish invalidate immediately?",
    },
    {
        "slug": "queue-backlog",
        "goal": "the message queue backlog drains within the hour",
        "ask": "Our queue backlog grew to two million messages after a deploy and takes hours to drain. What is actually blocking the workers, and what do we change so a backlog clears within an hour?",
    },
    {
        "slug": "flaky-test",
        "goal": "the end-to-end suite stops failing intermittently",
        "ask": "Our end-to-end suite fails about one run in eight with no obvious pattern. What is the real cause of the flakiness, and how do we make the suite trustworthy enough to block merges?",
    },
    {
        "slug": "db-replica-lag",
        "goal": "read queries stop hitting a lagging replica",
        "ask": "Reads started returning stale rows right after we added a replica. Where does the replication lag come from, and how do we route reads so users never see stale data?",
    },
    {
        "slug": "memory-leak",
        "goal": "the worker service stops growing in memory over days",
        "ask": "The worker service's RSS grows a few hundred megabytes a day and the pod gets OOM-killed every third day. What is holding the memory, and how do we stop the growth?",
    },
    {
        "slug": "cold-start",
        "goal": "the serverless function starts serving in under 300 ms",
        "ask": "Our serverless function's p99 cold start is over two seconds. Which part of the startup path costs the most, and what do we change to get p99 under 300 ms?",
    },
    {
        "slug": "disk-fill",
        "goal": "the log volume halves without losing incident data",
        "ask": "Log volume is eating the disk budget and we are about to run out. What is actually being logged, and how do we cut the volume without losing anything we need during an incident?",
    },
]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--goot", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--config", required=True, help="goot-config.json to use")
    ap.add_argument("--repeat", type=int, default=1,
                    help="independent frozen runs per task (different model samples)")
    ap.add_argument("--branches", type=int, default=4)
    ap.add_argument("--keep", type=int, default=2)
    ap.add_argument("--timeout", type=int, default=1200)
    ap.add_argument("--resume", action="store_true",
                    help="skip a fixture whose solve.json is already usable "
                         "(same branch/score count as requested)")
    args = ap.parse_args()

    # The binary is copied into each work dir and run with cwd=work, so a
    # relative --goot path would be resolved against the work dir, not the
    # repo. Resolve it once, here.
    args.goot = os.path.abspath(args.goot)
    args.config = os.path.abspath(args.config)
    args.out = os.path.abspath(args.out)

    os.makedirs(args.out, exist_ok=True)

    made = []
    for task in TASKS:
        for rep in range(args.repeat):
            slug = "{}-r{}".format(task["slug"], rep)
            work = os.path.join(args.out, slug)
            os.makedirs(work, exist_ok=True)
            target = os.path.join(work, "solve.json")
            if args.resume and os.path.exists(target):
                try:
                    prev = json.load(open(target))
                    n_br = len(prev.get("branches") or [])
                    n_sc = len(prev.get("scores") or [])
                    if n_br == args.branches and n_sc == args.branches:
                        print("{} skip (resume, {} branches already frozen)".format(
                            slug, n_br), flush=True)
                        made.append(target)
                        continue
                except Exception:  # noqa: BLE001 - unreadable: redo it
                    pass
            # `goot` reads goot-config.json from the directory of ITS OWN binary,
            # so copy the binary in and put the config beside it (same trick the
            # replay harness uses).
            local_bin = os.path.join(work, "goot")
            # Copy through a temp name and rename: a plain copy onto a path
            # that a previous run still has open fails with ETXTBSY.
            tmp_bin = local_bin + ".new"
            shutil.copy(args.goot, tmp_bin)
            os.chmod(tmp_bin, 0o755)
            os.replace(tmp_bin, local_bin)
            shutil.copy(args.config, os.path.join(work, "goot-config.json"))
            errfile = os.path.join(work, "solve.err")
            cmd = [
                local_bin, "solve",
                "--goal", task["goal"],
                "--ask", task["ask"],
                "--branches", str(args.branches),
                "--keep", str(args.keep),
                "--json", "--allow-degraded",
            ]
            started = time.time()
            with open(target, "w") as out, open(errfile, "w") as err:
                try:
                    proc = subprocess.run(cmd, cwd=work, stdout=out, stderr=err,
                                          timeout=args.timeout)
                    code = proc.returncode
                except subprocess.TimeoutExpired:
                    code = -1
            elapsed = time.time() - started
            try:
                data = json.load(open(target))
                n_br = len(data.get("branches") or [])
                n_sc = len(data.get("scores") or [])
                ok = n_br == args.branches and n_sc == args.branches
                if not ok:
                    print("  ! {} has {} branches / {} scores, wanted {}".format(
                        slug, n_br, n_sc, args.branches), flush=True)
            except Exception as exc:  # noqa: BLE001
                ok = False
                print("  ! {} unreadable: {}".format(slug, exc))
            print("{} exit={} ok={} {:.0f}s".format(slug, code, ok, elapsed), flush=True)
            if ok:
                meta = {
                    "generated": time.strftime("%Y-%m-%dT%H:%M:%S%z"),
                    "branches": args.branches,
                    "keep": args.keep,
                    "model": None,
                    "base_url": None,
                    "note": "branches and scores are model-dependent ground "
                            "truth; the judge that wrote `scores` is the same "
                            "family used elsewhere in the audit.",
                }
                try:
                    cfg = json.load(open(os.path.join(work, "goot-config.json")))
                    meta["model"] = cfg.get("model")
                    meta["base_url"] = cfg.get("base_url")
                except Exception:  # noqa: BLE001
                    pass
                with open(os.path.join(work, "fixture-meta.json"), "w") as fh:
                    json.dump(meta, fh, indent=2)
                made.append(target)
            else:
                print("  ! skipping {} (not a usable fixture)".format(slug), flush=True)

    print("\nfixtures: {}".format(len(made)))
    for path in made:
        print("  " + path)
    return 0 if made else 1


if __name__ == "__main__":
    sys.exit(main())
