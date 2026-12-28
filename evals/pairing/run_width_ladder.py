#!/usr/bin/env python3
"""The width ladder: how much does one more branch in the room change the red team?

Why this exists
---------------
§3.2f measured the red team's DECISION and found that opening the branch
set from 2 to 4 moves it towards killing more. Two things were left open.

  (1) The consequence. A red team that kills more is not obviously a
      better red team: it can be killing a good branch to get there. The
      only thing that settles it is the answer that comes out of the
      merge.

  (2) The sample. The four-branch cell of §3.2f was 40 runs over 8
      fixtures, and it always showed the branches in SCORE ORDER — the
      production order. So the width effect was measured against a
      particular order policy. A width effect that only exists under
      one order policy is not a width effect.

This harness answers (2) directly, and hands (1) the cleanest possible
input.

The ladder
----------
For every fixture, four branches are taken in SCORE order and then laid
out in eight permutations:

  four cyclic rotations of the score order, and four cyclic rotations
  of its reverse.

That gives eight layouts in which every branch occupies every position
exactly twice. So the layout effect cancels in the totals: a branch that
is killed more often cannot be an artefact of where it sat, because
each branch sat in each position the same number of times.

Each layout is then TRUNCATED, never rearranged:

  w2 = layout[0:2]
  w3 = layout[0:3]
  w4 = layout[0:4]

The prefix is the point. w2, w3 and w4 share the same first branch,
the same second branch and the same reading order; the only thing that
changes is how many rivals are in the room. That makes the ladder a
clean dose-response curve for the number of branches shown, with the
order policy held fixed by construction instead of held fixed by
hope.

Every cell is run through `goot replay --decision-only`, so the
branches the red team was shown are the only branches that can survive:
the survivor set cannot be inflated by a branch promoted from outside
the shortlist, which would otherwise make "how many survived" a
function of the score order rather than of the red team's decision.

Usage
-----
    python3 evals/pairing/run_width_ladder.py \
        --fixture /tmp/ab/fx2/queue-backlog-r0/solve.json \
        --goot /tmp/ab/goot-v2 \
        --model gemini/gemini-3.5-flash-lite \
        --repeats 3 --parallel 3 \
        --out evals/pairing/results/width-ladder-<date>.jsonl

Zero dependencies: the standard library only.
"""

import argparse
import concurrent.futures
import errno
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

# The widths of the ladder. They are prefixes of one layout, so they
# share their first branches and their reading order.
WIDTHS = (2, 3, 4)


def load_fixture(path, min_branches=4):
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
    if len(ordered) < min_branches:
        raise SystemExit(
            "the fixture has fewer than {} branches: {}".format(
                min_branches, path))
    # NOTE: the whole pool is kept, not just the first max(WIDTHS) of it.
    # A pool of N branches with a shortlist of max(WIDTHS) leaves N - max(WIDTHS)
    # branches outside the shortlist — exactly the situation production is in
    # (pool 5, shortlist keep+2 = 4). Truncating the pool here would recreate
    # the four-branch condition and hide that branch.
    return {
        "goal": raw.get("goal", ""),
        "ask": raw.get("ask", ""),
        "branches": ordered,
        "scores": raw["scores"],
    }


def layouts(ids):
    """Eight layouts in which every branch sits in every position twice.

    Four cyclic rotations of the score order and four cyclic rotations of
    its reverse. The reverse matters: a rotation of the score order
    alone would leave the first and last positions systematically
    different (the best branch is only ever first), so the layout
    effect would not cancel.
    """
    n = len(ids)
    forward = [tuple(ids[(i + shift) % n] for i in range(n)) for shift in range(n)]
    reverse = [tuple(ids[(n - 1 - i + shift) % n] for i in range(n)) for shift in range(n)]
    return forward + reverse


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


def attempt(binary, fixture_path, ids, timeout, objection=True, production_path=False,
            offset=0):
    """One replay of the red team on a named set of branches.

    By default the replay measures the red team's DECISION alone: the
    branches it was shown are the only branches that can survive
    (`--shortlist-set` + `--decision-only`).

    With `production_path` the replay goes through the PRODUCTION branch of
    `goot replay`: the width selects the shortlist by score rank, and
    `prune()` then walks the WHOLE score list, so a branch outside the
    shortlist can be promoted into the survivors. That is the only mode in
    which all-killed can be observed at all, and the only one that says
    anything about production.
    """
    if production_path:
        cmd = [
            binary, "replay",
            "--fixture", fixture_path,
            "--shortlist", str(len(ids)),
            "--json",
        ]
        if offset:
            cmd += ["--shortlist-offset", str(offset)]
    else:
        cmd = [
            binary, "replay",
            "--fixture", fixture_path,
            "--shortlist-set", ",".join(ids),
            "--decision-only",
            "--json",
        ]
    if not objection:
        # The judge's objection ("the killer") is put in the red team's
        # prompt. It is a strong lead, and the red team is told it may
        # disagree with it. Turning it off makes the red team read the
        # branch on its own, which is the arm that isolates how much of
        # the decision comes from the branch and how much from the judge.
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


def run_cell(fixture_path, ids, layout_index, width, repeat, base_url, model,
             api_key, timeout, attempts=ATTEMPTS, objection=True,
             production_path=False, offset=0):
    """One cell of the ladder, retried while the transport fails."""
    work = tempfile.mkdtemp(prefix="wl-")
    try:
        binary = write_workdir(work, base_url, model, api_key)
        row = {"error": "not attempted"}
        tries = 0
        for attempt_no in range(attempts):
            tries += 1
            row = attempt(binary, fixture_path, ids, timeout,
                          objection=objection,
                          production_path=production_path,
                          offset=offset)
            if not row.get("error"):
                break
            if row.get("rate_limited"):
                # Quota, not a bad call: wait longer and try again.
                time.sleep(RATE_LIMIT_WAIT * (attempt_no + 1))
        row["width"] = width
        row["layout"] = layout_index
        row["offset"] = offset
        row["fixture"] = os.path.basename(os.path.dirname(fixture_path))
        row["model"] = model
        row["shown"] = row.get("shown", list(ids))
        row["repeat"] = repeat
        row["tries"] = tries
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
    ap.add_argument("--repeats", type=int, default=3)
    ap.add_argument("--parallel", type=int, default=3)
    ap.add_argument("--timeout", type=int, default=300)
    ap.add_argument("--attempts", type=int, default=ATTEMPTS,
                    help="how often a cell is retried while the transport fails")
    ap.add_argument("--resume", action="store_true",
                    help="keep the cells already in --out and run only the missing ones")
    ap.add_argument("--out", required=True)
    ap.add_argument("--widths", default=",".join(str(w) for w in WIDTHS),
                    help="the widths to run, comma separated. The widths of "
                         "one cell are prefixes of one layout, so they share "
                         "their first branches and their reading order.")
    ap.add_argument("--no-objection", action="store_true",
                    help="run the red team WITHOUT the scoring judge's "
                         "objection in its prompt (isolates the objection's "
                         "influence on the decision)")
    ap.add_argument("--production-path", action="store_true",
                    help="replay through the PRODUCTION branch of `goot "
                         "replay`: the shortlist is chosen by score rank and "
                         "prune() walks the whole score list, so a branch "
                         "outside the shortlist can be promoted. Without this "
                         "flag the replay measures the red team's decision "
                         "alone and no promotion happens, which makes "
                         "all-killed unobservable.")
    args = ap.parse_args()

    GOOT_BIN = os.path.abspath(args.goot)

    # Each fixture is a separate design: eight layouts, three widths per
    # layout. All cells are laid out one after the other and then shuffled,
    # so a slow drift of the proxy cannot line up with one cell of one
    # fixture.
    widths = tuple(int(w) for w in args.widths.split(",") if w.strip())
    if not widths:
        raise SystemExit("--widths named no width")
    designs = []
    for raw_path in args.fixture:
        path = os.path.abspath(raw_path)
        fixture = load_fixture(path, min_branches=max(widths))
        ids = [b["id"] for b in fixture["branches"]]
        name = os.path.basename(os.path.dirname(path))
        designs.append((path, name, layouts(ids)))

    # A job is (path, name, ids, layout_index, width, repeat, offset).
    #
    # In the decision-only mode the shortlist IS the set of branch ids, so
    # the layouts (eight permutations of the pool) are what balances the
    # design: every branch sits in every position twice.
    #
    # In the production mode the shortlist is chosen by SCORE RANK, so a
    # permutation of the ids changes nothing - the red team sees the same
    # branches in the same order whatever the ids are called. Balancing
    # there has to come from the rank OFFSET: how far down the score list
    # the shortlist starts. With a pool of N and a width of W there are
    # N - W + 1 offsets, and the offsets are what make every branch of the
    # pool appear in the shortlist the same number of times.
    jobs = []
    for path, name, layout_list in designs:
        pool_size = len(layout_list[0])
        for repeat in range(args.repeats):
            if args.production_path:
                for width in widths:
                    for offset in range(0, pool_size - width + 1):
                        ids = layout_list[0][:width]
                        jobs.append((path, name, ids, offset, width, repeat,
                                     offset))
            else:
                for layout_index, layout in enumerate(layout_list):
                    for width in widths:
                        jobs.append((path, name, layout[:width], layout_index,
                                     width, repeat, 0))

    random.Random(20261226).shuffle(jobs)

    # A run that is interrupted (a quota that runs out, a machine that is
    # rebooted) is resumed rather than started over: every cell already
    # on disk without an error is kept, and only the missing ones are
    # run. The cell key is fixture + layout + width + repeat.
    done = set()
    kept_rows = []
    if args.resume and os.path.exists(args.out):
        for line in open(args.out, encoding="utf-8"):
            line = line.strip()
            if not line:
                continue
            try:
                row = json.loads(line)
            except ValueError:
                continue
            if row.get("error"):
                continue
            done.add((row.get("fixture"), row.get("layout"), row.get("width"),
                      row.get("repeat")))
            kept_rows.append(row)
        print("  resuming: {} cells already done".format(len(done)), flush=True)
        jobs = [job for job in jobs
                if (job[1], job[3], job[4], job[2]) not in done]

    results = list(kept_rows)
    with concurrent.futures.ThreadPoolExecutor(max_workers=args.parallel) as pool:
        futures = [
            pool.submit(
                run_cell, path, ids, layout_index, width, repeat, args.base_url,
                args.model, args.api_key, args.timeout, args.attempts,
                not args.no_objection, args.production_path, offset,
            )
            for path, name, ids, layout_index, width, repeat, offset in jobs
        ]
        # The rows are written as they arrive. A batch that is killed
        # halfway (a backend that runs out of quota, a machine that is
        # rebooted) still leaves every cell it finished on disk, which
        # is worth far more than a file that only exists at the end.
        mode = "a" if (args.resume and os.path.exists(args.out)) else "w"
        with open(args.out, mode, encoding="utf-8") as handle:
            for index, future in enumerate(concurrent.futures.as_completed(futures), 1):
                row = future.result()
                results.append(row)
                handle.write(json.dumps(row, sort_keys=True) + "\n")
                handle.flush()
                if index % 20 == 0:
                    print("  {}/{} cells".format(index, len(futures)), flush=True)

    errors = [r for r in results if r.get("error")]
    retried = [r for r in results if r.get("tries", 1) > 1]
    print("\ncells: {}  errors: {}  retried: {}".format(len(results), len(errors), len(retried)))
    for row in errors[:10]:
        print("  ! {}".format(row.get("error")))
    print("out: {}".format(args.out))
    return 0 if results and not errors else 1


if __name__ == "__main__":
    sys.exit(main())
