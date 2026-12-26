#!/usr/bin/env python3
"""The width ladder, end to end: red team, merge, and an outside judge.

The question
------------
§3.2f measured what the red team DOES with a wider room: it kills more.
That is the mechanism, not the consequence. The consequence is what the
user of the pipeline gets: an answer, or nothing.

Three numbers, and they answer different questions
---------------------------------------------------
1. Availability: the share of runs that produced an answer at all.
   A wider room gives the red team more to shoot at, so it can kill
   everything. This is the number that decides whether a wider room is
   usable at all.

2. The rubric score, conditioned on there being an answer. This is a
   number with a warning attached: "there is an answer" is itself a
   consequence of the width, so conditioning on it selects on the
   treatment and the difference it reports is biased towards the runs
   that went well. It cannot be read as "wider is better" or "wider is
   worse" on its own.

3. The utility: the rubric score, with a run that produced no answer
   counted as zero. This is the decision metric, because it is what the
   pipeline actually delivers. "Zero" is a choice and not a fact, so the
   ranking is reported under three penalty policies (zero, half, full
   score) and the conclusion only counts if it survives all three.

The design
----------
The ladder replays one fixture under eight layouts and three widths.
Within one layout the widths are PREFIXES of the same order, so the
branch in slot 0 is the same branch in the same slot at every width: a
paired comparison holds the branch, the reading order and the draw
fixed and changes only the number of branches the red team sees.

The red team and the judge are different model families. If the same
model wrote the answer and judged it, the score would be a
self-preference and not a measurement.

Usage
-----
    python3 evals/pairing/run_width_ladder_merge.py \
        --fixture /path/to/solve.json \
        --fixture /path/to/other/solve.json \
        --goot /path/to/goot \
        --merge-model gemini/gemini-3.6-flash \
        --judge-model free-ais \
        --repeats 4 --out /tmp/ab/wlm/raw.jsonl
"""

from __future__ import annotations

import argparse
import concurrent.futures
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time


WIDTHS = (2, 3, 4)
ATTEMPTS = 4
MERGE_ATTEMPTS = 3
RATE_LIMIT_WAIT = 20
SPAWN_ATTEMPTS = 5
GOOT_BIN = None

# The judge is a different family on purpose, so the answer is scored by
# something that did not write it.
DEFAULT_MERGE_MODEL = "gemini/gemini-3.6-flash"
DEFAULT_JUDGE_MODEL = "free-ais"
DEFAULT_BASE_URL = "http://127.0.0.1:8799/v1"
DEFAULT_API_KEY = "sk-local"


def content_words(text):
    """The words of a text, without the stop words."""
    if not text:
        return set()
    words = {w.strip(".,;:!?()[]\"'").lower() for w in str(text).split()}
    return {w for w in words if len(w) > 3}


def caveat_retention(caveats, answer):
    """How much of the red team's caveats survived into the answer.

    A caveat is an object: {id, weakest_link}. The text that has to
    survive is the weakest link, not the id.
    """
    kept = 0
    total = 0
    answer_words = content_words(answer)
    for caveat in caveats or []:
        if isinstance(caveat, dict):
            caveat = caveat.get("weakest_link") or caveat.get("text") or ""
        words = content_words(caveat)
        if not words:
            continue
        total += 1
        overlap = len(words & answer_words) / len(words)
        if overlap >= 0.6:
            kept += 1
    return {
        "caveats_total": total,
        "caveats_kept": kept,
        "caveat_retention": round(kept / total, 3) if total else None,
    }


def load_fixture(path):
    with open(path, encoding="utf-8") as handle:
        raw = json.load(handle)
    order = [s["branch_id"] for s in raw["scores"]]
    by_id = {b["id"]: b for b in raw["branches"]}
    ordered = [by_id[i] for i in order if i in by_id]
    if len(ordered) < max(WIDTHS):
        raise SystemExit("the fixture has fewer than four branches: {}".format(path))
    return {
        "goal": raw.get("goal", ""),
        "ask": raw.get("ask", ""),
        "branches": ordered,
        "scores": raw["scores"],
    }


def layouts(ids):
    """Eight layouts in which every branch sits in every position twice.

    Four cyclic rotations of the score order and four cyclic rotations of
    its reverse. The reverse matters: rotations of the score order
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

    `goot` reads goot-config.json from the directory of its own binary,
    so the config has to sit next to the copy.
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


def run_json(binary, args, timeout, attempts):
    """Run goot and parse its JSON reply, retrying a transport failure."""
    last = {"error": "not attempted"}
    for attempt_no in range(attempts):
        try:
            proc = subprocess.run(
                [binary] + args, capture_output=True, text=True, timeout=timeout
            )
        except subprocess.TimeoutExpired:
            last = {"error": "timeout"}
            continue
        except OSError as exc:
            last = {"error": "spawn failed: {}".format(exc)}
            time.sleep(0.4 * (attempt_no + 1))
            continue
        try:
            payload = json.loads(proc.stdout)
        except Exception:
            stderr = (proc.stderr or "").strip()
            if proc.returncode == 3 and "no answer" in stderr:
                # Exit 3 with "killed every branch" is not a harness
                # failure: it is the arm working as designed. There was
                # nothing to merge, so there is no answer. It is an
                # OUTCOME, kept in the arm and counted as zero in the
                # utility analysis.
                return {
                    "no_answer": True,
                    "all_killed": True,
                    "n_killed": len(args[-1].split(",")) if args[-1] else 0,
                    "killed_ids": args[-1].split(",") if args[-1] else [],
                    "kept": [],
                    "kept_empty": True,
                    "merged_answer": "",
                    "merge_empty": True,
                    "merged_ids": [],
                    "merge_caveats": [],
                    "red_team_degraded": False,
                    "merge_degraded": False,
                }
            last = {
                "error": "exit {}: {}".format(proc.returncode, stderr[:200]),
                "stderr_tail": stderr.splitlines()[-1] if stderr else "",
            }
            if "429" in stderr:
                time.sleep(RATE_LIMIT_WAIT * (attempt_no + 1))
            continue
        payload["_exit"] = proc.returncode
        return payload
    return last


def run_cell(fixture_path, fixture, ids, layout_index, width, repeat, args):
    """One cell of the ladder: red team, merge, then an outside judge."""
    work = tempfile.mkdtemp(prefix="wlm-")
    try:
        merge_bin = write_workdir(
            os.path.join(work, "merge"), args.base_url, args.merge_model, args.api_key
        )
        row = {
            "fixture": os.path.basename(os.path.dirname(fixture_path)),
            "layout": layout_index,
            "width": width,
            "repeat": repeat,
            "shown": list(ids),
            "merge_model": args.merge_model,
            "judge_model": args.judge_model,
        }

        # `merge_degraded` means the MERGE call itself failed (a quota
        # error, a dropped connection) and the pipeline fell back to the
        # single best branch. That is a transport failure, not an
        # outcome of the arm: the answer it produced is not a merge, so
        # it cannot be scored for merge quality. The cell is retried,
        # and only a cell that keeps failing is kept as a provider
        # failure.
        started = time.time()
        payload = {}
        merge_tries = 0
        for merge_tries in range(1, args.merge_attempts + 1):
            payload = run_json(
                merge_bin,
                ["replay", "--fixture", fixture_path,
                 "--shortlist-set", ",".join(ids), "--merge", "--json"],
                args.timeout, ATTEMPTS,
            )
            if payload.get("error"):
                if "429" in str(payload.get("error")):
                    time.sleep(RATE_LIMIT_WAIT * merge_tries)
                    continue
                break
            if not str(payload.get("merged_answer") or "").strip():
                # Nothing to merge: the red team killed everything, or
                # the graph produced no node. There is no merge to
                # score, and no retry can change that.
                break
            if not payload.get("merge_degraded"):
                break
            time.sleep(RATE_LIMIT_WAIT * merge_tries)
        row["merge_elapsed_s"] = round(time.time() - started, 2)
        row["merge_tries"] = merge_tries
        row["backend"] = args.merge_model
        # What the tool reports as the model that answered. NOTE: this is
        # the CONFIGURED alias, not the backend instance that served the
        # request: `curl:<model>` comes from `Llm::label()` in llm.rs, and
        # an alias such as `gemini/gemini-3.5-flash-lite` resolves to
        # different upstream instances from one call to the next. The
        # served instance is only visible in the upstream response header
        # `x-litellm-model-id`, which the tool does not expose, so a
        # row cannot say which instance answered unless the proxy in
        # front of it is logging that header.
        row["backend_label"] = payload.get("llm") or ""

        if payload.get("error"):
            row.update(payload)
            return row
        if payload.get("no_answer"):
            row.update(payload)
            row["no_answer"] = True
            row["n_killed"] = len(ids)
            row["killed_ids"] = list(ids)
            row["kept"] = []
            row["kept_empty"] = True
            row["merged_answer"] = ""
            row["merge_empty"] = True
            row["merged_ids"] = []
            row["merge_caveats"] = []
            row["red_team_degraded"] = False
            row["merge_degraded"] = False
            row["backend_label"] = payload.get("llm") or ""
            row.update(caveat_retention([], ""))
            return row

        row["n_killed"] = len([k for k in (payload.get("kills") or []) if k.get("killed")])
        row["kept"] = payload.get("kept") or []
        row["shortlist"] = payload.get("shortlist") or []
        row["killed_ids"] = payload.get("killed_ids") or []
        row["kept_empty"] = bool(payload.get("kept_empty")) or not row["kept"]
        row["merge_degraded"] = bool(payload.get("merge_degraded"))
        row["red_team_degraded"] = bool(payload.get("degraded"))
        row["merge_empty"] = bool(payload.get("merge_empty"))
        row["merged_ids"] = payload.get("merged_ids") or []
        row["merge_caveats"] = payload.get("merge_caveats") or []
        row["merge_floor"] = payload.get("merge_floor") or {}
        row["merged_answer"] = payload.get("merged_answer") or ""
        row.update(caveat_retention(row["merge_caveats"], row["merged_answer"]))

        if not row["merged_answer"] or row["merge_empty"]:
            # A real outcome: the red team killed everything, so there
            # was nothing to merge. The run stays in the summary and has
            # no rubric score, because there is no answer to score.
            row["no_answer"] = True
            return row
        if row["merge_degraded"]:
            # The merge could not be done: the answer is one branch, not
            # a synthesis. It is kept in the availability count (the run
            # did produce an answer) and excluded from the merge-quality
            # comparison (it is not a merge).
            row["provider_failure"] = "the merge fell back to a single branch"
            return row
        if row["red_team_degraded"]:
            row["provider_failure"] = "red team reply could not be read"
            return row

        # ---- the judge: a different model family, a clean directory -----
        judge_dir = os.path.join(work, "judge")
        judge_bin = write_workdir(
            judge_dir, args.base_url, args.judge_model, args.api_key
        )
        answer_path = os.path.join(judge_dir, "answer.txt")
        with open(answer_path, "w", encoding="utf-8") as handle:
            handle.write(row["merged_answer"])

        started = time.time()
        judged = {}
        judge_tries = 0
        for judge_tries in range(1, args.judge_attempts + 1):
            judged = run_json(
                judge_bin,
                ["score", "--candidate", answer_path,
                 "--goal", fixture["goal"], "--ask", fixture["ask"], "--json"],
                args.timeout, MERGE_ATTEMPTS,
            )
            if judged.get("error"):
                if "429" in str(judged.get("error")):
                    time.sleep(RATE_LIMIT_WAIT * judge_tries)
                    continue
                break
            if not judged.get("degraded"):
                break
            time.sleep(RATE_LIMIT_WAIT * judge_tries)
        row["judge_elapsed_s"] = round(time.time() - started, 2)
        row["judge_tries"] = judge_tries
        if judged.get("error"):
            row["error"] = "the judge reply was not JSON: {}".format(judged.get("error"))
            return row
        if judged.get("degraded"):
            # A heuristic score is not a judgement. It is dropped
            # instead of being averaged in.
            row["error"] = "the judge degraded to the heuristic scorer"
            row["judge_degraded"] = True
            return row
        row["judge_degraded"] = False
        scores = judged.get("scores") or []
        if scores:
            row["rubric_total"] = scores[0].get("total")
        return row
    finally:
        shutil.rmtree(work, ignore_errors=True)


def main():
    global GOOT_BIN

    ap = argparse.ArgumentParser()
    ap.add_argument("--fixture", required=True, action="append")
    ap.add_argument("--goot", required=True)
    ap.add_argument("--merge-model", default=DEFAULT_MERGE_MODEL)
    ap.add_argument("--judge-model", default=DEFAULT_JUDGE_MODEL)
    ap.add_argument("--base-url", default=DEFAULT_BASE_URL)
    ap.add_argument("--api-key", default=DEFAULT_API_KEY)
    ap.add_argument("--repeats", type=int, default=4)
    ap.add_argument("--parallel", type=int, default=6)
    ap.add_argument("--timeout", type=int, default=300)
    ap.add_argument("--merge-attempts", type=int, default=4,
                    help="how often a cell is retried when the merge call fails")
    ap.add_argument("--judge-attempts", type=int, default=4,
                    help="how often the judge is retried when its reply is unusable")
    ap.add_argument("--out", required=True)
    ap.add_argument("--resume", action="store_true",
                    help="keep the cells already in --out and run only the missing ones")
    args = ap.parse_args()

    GOOT_BIN = os.path.abspath(args.goot)
    if not os.path.exists(GOOT_BIN):
        raise SystemExit("no such binary: {}".format(GOOT_BIN))

    jobs = []
    for path in args.fixture:
        fixture = load_fixture(path)
        name = os.path.basename(os.path.dirname(path))
        for layout_index, order in enumerate(layouts([b["id"] for b in fixture["branches"]])):
            for width in WIDTHS:
                for repeat in range(args.repeats):
                    jobs.append((path, fixture, list(order[:width]), layout_index, width, repeat))

    done = set()
    rows_on_disk = []
    if args.resume and os.path.exists(args.out):
        # A cell is identified by what it asked, not by its index: the
        # fixture, the layout, the width, the repeat.  A cell that is
        # already on disk is not asked again.
        for line in open(args.out, "r", encoding="utf-8"):
            line = line.strip()
            if not line:
                continue
            try:
                row = json.loads(line)
            except Exception:
                continue
            rows_on_disk.append(row)
            if row.get("error"):
                continue
            done.add((row.get("fixture"), row.get("layout"), row.get("width"),
                      row.get("repeat")))
        # The models are part of what the cell MEANT.  A cell that was
        # judged by one model and a cell that was judged by another are
        # not the same measurement, so they must not be pooled - and a
        # resume must not treat the old one as done for the new one.
        # Without this, a resumed file silently mixes two judges and
        # every number computed from it is half of one experiment and
        # half of another.
        seen_models = set((row.get("merge_model"), row.get("judge_model"))
                          for row in rows_on_disk)
        wanted = (args.merge_model, args.judge_model)
        # ANY row written with a different pair is a different measurement.
        # A file that mixes two judges holds half of one experiment and
        # half of another, and every number computed from it is then
        # neither.  The check is on the whole set, not on whether the
        # wanted pair happens to appear in it.
        if seen_models and seen_models != {wanted}:
            print("resume: REFUSING to mix models.", flush=True)
            print("  the file on disk holds: {}".format(
                ", ".join("{}/{}".format(m[0], m[1])
                          for m in sorted(seen_models))), flush=True)
            print("  this run uses: {}/{}".format(wanted[0], wanted[1]),
                  flush=True)
            print("  use a different --out, or delete the old file, or run "
                  "the same models again.", flush=True)
            sys.exit(2)
        if seen_models:
            print("resume: file uses {}/{} (matches)".format(
                wanted[0], wanted[1]), flush=True)
        if done:
            jobs = [j for j in jobs
                    if (os.path.basename(os.path.dirname(j[0])), j[3], j[4], j[5])
                    not in done]
        print("resume: {} cells already done, {} left".format(len(done), len(jobs)),
              flush=True)

    print("jobs: {}".format(len(jobs)), flush=True)
    results = []
    errors = 0
    # The rows are written as they arrive. A batch that is killed
    # halfway still leaves every cell it finished on disk.
    mode = "a" if (args.resume and os.path.exists(args.out)) else "w"
    with open(args.out, mode, encoding="utf-8") as handle:
        with concurrent.futures.ThreadPoolExecutor(max_workers=args.parallel) as pool:
            futures = [pool.submit(run_cell, *job, args) for job in jobs]
            for index, future in enumerate(concurrent.futures.as_completed(futures), 1):
                row = future.result()
                results.append(row)
                handle.write(json.dumps(row, sort_keys=True) + "\n")
                handle.flush()
                if row.get("error"):
                    errors += 1
                if index % 20 == 0:
                    print("  {}/{} cells, {} errors".format(index, len(futures), errors),
                          flush=True)

    print("cells: {}  errors: {}".format(len(results), errors))
    print("out: {}".format(args.out))
    return 0


if __name__ == "__main__":
    sys.exit(main())
