#!/usr/bin/env python3
"""Merge quality on the frozen runs: does the red team's arm change the answer?

Why this exists
---------------
The paired replay of §3.2c measured the red team's BEHAVIOUR: did it kill
anything, how many branches survived. It did not measure the thing the red
team is supposed to protect: the quality of the final answer.

That is the endpoint that matters. A red team that kills every branch and
leaves nothing to merge has not protected anything. A red team that kills
nothing and lets a bad branch into the answer has not protected anything
either. Only the answer can settle it.

What this harness does
----------------------
For each frozen run (fixture) and each arm (width x objection) and each
repeat:

  1. `goot replay --merge` runs the red team on the frozen branches and
     scores, then merges the survivors with the production merge contract
     (caveats must survive, the red team's objection must be answered).
     Model: MERGE (the same model the red team uses).

  2. The merged answer is then scored by a JUDGE that is a different model
     family from the one that wrote it, through `goot score` (the same
     rubric, `rubric::total_from`). The judge never sees the branches, only
     the answer, so it cannot reward a branch for being a branch.

  3. Two deterministic checks run on the merged answer:
       - Floor coverage: does the answer still carry the request's salient
         terms? (the binary already reports this in `merge_floor`)
       - Caveat retention: did the caveats that the merge was told must
         survive actually make it into the answer?

The judge is a different family on purpose. If the same model wrote and
judged the answer, the score would be a self-preference, not a measurement.

Usage
-----
    python3 evals/pairing/run_merge_quality.py \
        --fixture /tmp/ab/A-1/solve.json \
        --goot /tmp/ab/goot-merge \
        --merge-model free-ais --judge-model local-qwen-pro \
        --repeats 10 --parallel 2 \
        --out evals/pairing/results/merge-quality-<date>.jsonl

Zero dependencies: the standard library only.
"""

import argparse
import concurrent.futures
import json
import math
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time

ARMS = [
    {"name": "w2-noobj", "width": 2, "objection": False, "offset": 0},
    {"name": "w2-obj", "width": 2, "objection": True, "offset": 0},
    {"name": "w4-noobj", "width": 4, "objection": False, "offset": 0},
    {"name": "w2-tail-obj", "width": 2, "objection": True, "offset": 2},
    {"name": "w2-tail-noobj", "width": 2, "objection": False, "offset": 2},
    {"name": "w4-obj", "width": 4, "objection": True, "offset": 0},
]

# The arms of the clean measurement (§3.2f). The four historical arms are
# kept in ARMS so the counterbalance covers them too, but these are the
# pairs the clean measurement asks about.
#
# The problem: a width-2 shortlist sees 2 of 4 branches, so it cannot kill
# all four, so the survivors are never empty — the "answer availability" of
# width 2 is arithmetic, not a better red team. And the survivors it merges
# are often branches the red team never looked at. So comparing widths
# compares "how many branches the red team saw" with "how good the red
# team is", and they cannot be told apart.
#
# The clean measurement holds the width fixed and moves the OFFSET: the
# same red team, the same branches, the same scores, but a different SET of
# branches to look at. w2-obj vs w2-tail-obj then measures the red team's
# judgement of a different set at the same width — if they come out the
# same, the quality does not depend on which branches it saw.
CLEAN_PAIRS = [
    ("w2-obj", "w2-tail-obj"),
    ("w2-noobj", "w2-tail-noobj"),
    ("w2-tail-obj", "w4-obj"),
    ("w2-tail-noobj", "w4-noobj"),
]


def parse_arm_spec(spec):
    """Parse an arm list given on the command line.

    Format: `name:width:offset:objection`, comma separated, e.g.
        `--arms "w2-obj:2:0:1,w3-obj:3:0:1,w4-obj:4:0:1"`

    Why a spec instead of hard-coded arms: the width ladder on the
    production pool (5 branches) needs width 3 as well, and it needs the
    SAME arm set at several offsets. Hard-coding them would freeze the
    old 4-branch design into the harness.
    """
    arms = []
    for chunk in spec.split(","):
        chunk = chunk.strip()
        if not chunk:
            continue
        parts = chunk.split(":")
        if len(parts) != 4:
            raise SystemExit(
                "bad arm '{}': expected name:width:offset:objection".format(chunk)
            )
        name, width, offset, objection = parts
        arms.append({
            "name": name,
            "width": int(width),
            "offset": int(offset),
            "objection": bool(int(objection)),
        })
    if not arms:
        raise SystemExit("--arms was empty")
    return arms

# Words that carry no meaning for caveat retention.
STOPWORDS = {
    "the", "and", "for", "that", "this", "with", "from", "they", "them",
    "there", "their", "what", "when", "which", "while", "would", "could",
    "should", "cannot", "have", "has", "had", "been", "being", "will",
    "into", "than", "then", "also", "but", "not", "are", "was", "were",
    "our", "any", "all", "one", "two", "can", "may", "might", "does",
    "how", "why", "who", "its", "it's", "about", "over", "under", "some",
    "such", "each", "other", "same", "most", "more", "very", "much",
    "because", "before", "after", "during", "between", "through",
    "branch", "branches", "answer", "answers",
}

# A caveat is kept when at least this share of its content words shows up
# in the merged answer. Not 1.0: a merge paraphrases, and a paraphrase is
# the point. Below 0.5 the caveat is gone.
CAVEAT_RETENTION_FLOOR = 0.5

# How many times a merge is retried when the transport fails (not when the
# answer is bad). The proxy's free model falls back to a model that is gone.
# A degraded merge counts as a transport failure: it is one model call
# that timed out, not a property of the arm.
MERGE_ATTEMPTS = 3

# The judge gets more attempts than the merge. The judge is a proxy that
# rotates backends, and one backend being gone (404) is a transport
# failure, not a judgement — a degraded judge row is NOT a score, and
# dropping it would silently shrink the sample.
JUDGE_ATTEMPTS = 4
# Seconds to wait before a judge retry, multiplied by the attempt number.
JUDGE_BACKOFF_S = 3.0


# --------------------------------------------------------------------------
# Helpers
# --------------------------------------------------------------------------
def load_fixture(path):
    """Read a frozen run: a fixture file or a `goot solve` JSON."""
    with open(path, "r", encoding="utf-8") as handle:
        raw = json.load(handle)

    if "branches" not in raw or "scores" not in raw:
        raise SystemExit(
            "the file has no \"branches\" and \"scores\": it is not a run this tool wrote"
        )

    order = [s["branch_id"] for s in raw["scores"]]
    by_id = {b["id"]: b for b in raw["branches"]}
    ordered = [by_id[i] for i in order if i in by_id]

    keep = len(raw.get("kept") or []) or 2
    return {
        "version": 1,
        "goal": raw.get("goal", ""),
        "ask": raw.get("ask", ""),
        "keep": keep,
        "branches": ordered,
        "scores": raw["scores"],
    }


def content_words(text):
    """Lowercased words that carry meaning, for overlap checks."""
    words = re.findall(r"[a-z0-9][a-z0-9'\-]{3,}", (text or "").lower())
    return {w for w in words if w not in STOPWORDS}


def caveat_retention(caveats, answer):
    """How many of the caveats that had to survive actually survived.

    `caveats` is a list of {id, weakest_link}. Each is checked on its own:
    the share of its content words that appear in the merged answer.
    """
    answer_words = content_words(answer)
    total = 0
    kept = 0
    detail = []
    for caveat in caveats or []:
        text = caveat.get("weakest_link") or ""
        words = content_words(text)
        if not words:
            continue
        total += 1
        overlap = len(words & answer_words) / len(words)
        survived = overlap >= CAVEAT_RETENTION_FLOOR
        if survived:
            kept += 1
        detail.append({
            "id": caveat.get("id"),
            "overlap": round(overlap, 3),
            "survived": survived,
        })
    return {
        "caveats_total": total,
        "caveats_kept": kept,
        "caveat_retention": round(kept / total, 3) if total else None,
        "caveat_detail": detail,
    }


def write_config(workdir, base_url, model, api_key, name):
    """A clean directory with its own config and its own copy of the binary.

    Two directories per run: one for the merge model, one for the judge.
    They point at different models, so a merge can never be scored by the
    model that wrote it.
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


GOOT_BIN = None


# --------------------------------------------------------------------------
# One run
# --------------------------------------------------------------------------
def run_once(
    fixture, arm, base_url, merge_model, judge_model, api_key, root, timeout,
    judge_base_url=None, judge_api_key=None, goot_timeout=None,
):
    """One (fixture, arm, repeat) run: red team + merge, then an outside judge.

    `judge_base_url` and `judge_api_key` may point the judge at a different
    server than the merge. That is how the judge can be a different model
    FAMILY (not just a different model name on the same host): the merge
    runs on the red team's server, the judge on another one.
    """
    tag = "{}-{}".format(arm["name"], id(fixture) % 100000)
    workdir = os.path.join(root, tag)
    binary = write_config(workdir, base_url, merge_model, api_key, "merge")

    fixture_path = os.path.join(workdir, "fixture.json")
    with open(fixture_path, "w", encoding="utf-8") as handle:
        json.dump(fixture, handle, ensure_ascii=False)

    args = [
        binary, "replay",
        "--fixture", fixture_path,
        "--shortlist", str(arm["width"]),
        "--merge",
        "--json",
    ]
    if goot_timeout:
        # goot's own per-request timeout. Its default is 120s, which a
        # loaded local server can exceed: curl then gives up with exit
        # 28 and the merge silently falls back to a single branch. The
        # harness timeout is a different thing (it bounds the whole
        # cell), so both are set.
        args.extend(["--timeout", str(goot_timeout)])
    if not arm["objection"]:
        args.append("--no-objection")
    offset = arm.get("offset", 0)
    if offset:
        args.extend(["--shortlist-offset", str(offset)])

    record = {
        "arm": arm["name"],
        "width": arm["width"],
        "objection": arm["objection"],
        "offset": offset,
        # Provenance: which model produced this row. A row that cannot
        # say which model answered it cannot be compared with another
        # row, and a proxy that rotates its backend behind one alias
        # makes two arms look different when only the backend moved.
        "merge_model": merge_model,
        "merge_base_url": base_url,
        "judge_base_url": judge_base_url,
    }

    started = time.time()
    attempts = 0
    stdout, stderr, code = "", "", -1
    payload = None
    # The proxy's free model falls back to a model that is gone (404), so
    # one transient failure is retried. Every attempt is counted, so the
    # report can say how flaky the transport was.
    #
    # A DEGRADED merge (the merge fell back to a single branch because
    # one of its model calls timed out) is ALSO retried: it is a
    # transport failure of the merge, not a quality outcome of the arm.
    # Retrying it keeps the pairing fair — every arm must get the same
    # number of chances, or the arms are not comparable.
    while attempts < MERGE_ATTEMPTS:
        attempts += 1
        try:
            proc = subprocess.run(args, capture_output=True, text=True, timeout=timeout)
            stdout, stderr, code = proc.stdout, proc.stderr, proc.returncode
        except subprocess.TimeoutExpired:
            stdout, stderr, code = "", "timeout after {}s".format(timeout), -1
        try:
            payload = json.loads(stdout)
        except Exception:
            # Either a transport error or a reply that could not be read.
            # Both are mostly proxy flakiness, and both are random, so
            # the run is retried: the arms must get the same number of
            # chances or the pairing is not fair.
            payload = None
            if attempts < MERGE_ATTEMPTS:
                continue
            break
        # A degraded merge is not a clean measurement of the arm: retry.
        if payload.get("merge_degraded") or payload.get("degraded"):
            if attempts < MERGE_ATTEMPTS:
                continue
        break
    record["merge_elapsed_s"] = round(time.time() - started, 2)
    record["merge_attempts"] = attempts
    record["merge_exit"] = code
    record["merge_stderr_tail"] = stderr.strip().splitlines()[-1] if stderr.strip() else ""

    if payload is None:
        record["error"] = "the merge reply was not JSON"
        record["merge_stdout_tail"] = stdout.strip()[-400:]
        return record

    record["n_killed"] = len([k for k in (payload.get("kills") or []) if k.get("killed")])
    record["kept"] = payload.get("kept") or []
    record["shortlist"] = payload.get("shortlist") or []

    # The confound, measured directly.
    #
    # `shortlist` is the set of branches the red team was shown. `kept` is
    # what survived and went into the merge. A kept branch outside the
    # shortlist is a branch the red team never looked at — its survival is
    # an accident of the ordering, not a judgement.
    #
    # `rank` is the position of a branch in the score order (0 = best).
    rank_of = {sid: i for i, sid in enumerate(
        [sc["branch_id"] for sc in fixture.get("scores") or []]
    )}
    shortlist = set(record["shortlist"])
    kept = record["kept"]
    unseen = [b for b in kept if b not in shortlist]
    record["n_unseen_kept"] = len(unseen)
    record["unseen_share"] = round(len(unseen) / len(kept), 3) if kept else None
    record["kill_ranks"] = sorted(
        rank_of[k["id"]] for k in (payload.get("kills") or [])
        if k.get("killed") and k.get("id") in rank_of
    )
    record["kill_rate_per_candidate"] = (
        round(record["n_killed"] / len(record["shortlist"]), 3)
        if record["shortlist"] else None
    )
    record["kept_empty"] = bool(payload.get("kept_empty")) or not record["kept"]
    record["merge_degraded"] = bool(payload.get("merge_degraded"))
    # `degraded` is the RED TEAM's flag: the reply could not be parsed, so
    # its kills cannot be trusted. That is a transport/model failure of the
    # run, not an outcome of the arm, and the two must not be pooled.
    record["red_team_degraded"] = bool(payload.get("degraded"))
    record["merge_empty"] = bool(payload.get("merge_empty"))
    record["merged_ids"] = payload.get("merged_ids") or []
    record["merge_caveats"] = payload.get("merge_caveats") or []
    record["merge_floor"] = payload.get("merge_floor") or {}
    record["merged_answer"] = payload.get("merged_answer") or ""

    # The caveat retention is deterministic: the caveat text is in the
    # merge output, the answer is in the merge output.
    retention = caveat_retention(record["merge_caveats"], record["merged_answer"])
    record.update(retention)

    if not record["merged_answer"] or record.get("merge_empty"):
        # A real outcome, not a harness error: the red team killed
        # everything, so there was nothing to merge. The run stays in the
        # summary (it counts towards the empty-merge rate) but it has no
        # rubric score, because there is no answer to score.
        record["no_answer"] = True
        return record

    if record["merge_degraded"] and not record.get("merge_empty"):
        # The merge itself fell back to the best surviving branch, so the
        # answer is not a merge of several branches. It is still text, but
        # it is not a measurement of the merge quality: flag it as a
        # provider failure and keep it out of the quality comparison.
        record["provider_failure"] = "the merge fell back to a single branch"
        return record

    if record["red_team_degraded"]:
        # The red team replied but the reply could not be read, so the
        # branches it killed are not trustworthy. The run still produced an
        # answer, but it is not a clean measurement of the arm: mark it as a
        # provider failure and keep it out of the quality comparison.
        record["provider_failure"] = "red team reply could not be read"
        return record

    # ---- the judge: a different model family, a clean directory -----------
    judge_dir = os.path.join(root, tag + "-judge")
    judge_bin = write_config(
        judge_dir,
        judge_base_url or base_url,
        judge_model,
        judge_api_key or api_key,
        "judge",
    )

    answer_path = os.path.join(judge_dir, "answer.txt")
    with open(answer_path, "w", encoding="utf-8") as handle:
        handle.write(record["merged_answer"])

    score_args = [
        judge_bin, "score",
        "--candidate", answer_path,
        "--goal", fixture["goal"],
        "--ask", fixture["ask"],
        "--json",
    ]

    started = time.time()
    judged = None
    judge_attempts = 0
    score_out, score_err, score_code = "", "", -1
    while judge_attempts < JUDGE_ATTEMPTS:
        judge_attempts += 1
        if judge_attempts > 1:
            # The judge backend answers in a couple of seconds when it
            # works and fails fast when it does not. Four attempts with
            # no gap between them are four attempts against the same
            # bad moment. A short backoff spreads them out.
            time.sleep(JUDGE_BACKOFF_S * judge_attempts)
        try:
            proc = subprocess.run(score_args, capture_output=True, text=True, timeout=timeout)
            score_out, score_err, score_code = proc.stdout, proc.stderr, proc.returncode
        except subprocess.TimeoutExpired:
            score_out, score_err, score_code = "", "timeout after {}s".format(timeout), -1
        try:
            judged = json.loads(score_out)
            if judged.get("degraded"):
                # A degraded judge row is a HEURISTIC score, not a
                # judgement. It is a transport failure of the judge
                # (a backend that is gone), so the run is retried
                # instead of being recorded as a judgement.
                judged = None
                if judge_attempts < JUDGE_ATTEMPTS:
                    continue
            break
        except Exception:
            judged = None
            if judge_attempts < JUDGE_ATTEMPTS:
                continue
            break
    record["judge_attempts"] = judge_attempts
    record["judge_elapsed_s"] = round(time.time() - started, 2)
    record["judge_exit"] = score_code
    record["judge_model"] = judge_model

    if judged is None:
        # The label matters. A reply that parses but says "degraded" is
        # a judge that fell back to the heuristic scorer, which is not a
        # judgement at all; a reply that does not parse is a different
        # failure. Both are lost measurements, but they are not the same
        # thing and the log has to say which one happened.
        record["error"] = ("the judge degraded to the heuristic scorer: not a judgement"
                           if score_out.strip().startswith("{") and "degraded" in score_out
                           else "the judge reply was not JSON")
        record["judge_stdout_tail"] = score_out.strip()[-400:]
        record["judge_stderr"] = score_err.strip()[-4000:]
        record["judge_stderr_tail"] = score_err.strip().splitlines()[-1] if score_err.strip() else ""
        return record

    record["judge_degraded"] = bool(judged.get("degraded"))
    record["judge_stderr"] = score_err.strip()[-4000:]
    record["judge_stderr_tail"] = score_err.strip().splitlines()[-1] if score_err.strip() else ""
    if record["judge_degraded"]:
        # The judge fell back to the offline scorer. A heuristic score is
        # NOT a judgement, so it is dropped instead of being averaged in.
        record["error"] = "the judge degraded to the heuristic scorer: not a judgement"
        record.pop("rubric_total", None)
        return record
    rows = judged.get("scores") or []
    if rows:
        record["rubric_total"] = rows[0].get("total")
        record["rubric_dims"] = rows[0].get("dims") or {}
        # Where the score came from. Only LLM_JUDGE is a judgement; the
        # heuristic rows are dropped above, so this stays informative.
        record["rubric_source"] = rows[0].get("source")
    return record


# --------------------------------------------------------------------------
# Statistics
# --------------------------------------------------------------------------
def sign_test(pairs):
    """Two-sided exact sign test on paired differences (non-ties only)."""
    pos = sum(1 for d in pairs if d > 0)
    neg = sum(1 for d in pairs if d < 0)
    ties = len(pairs) - pos - neg
    n = pos + neg
    if n == 0:
        return {"n": 0, "pos": 0, "neg": 0, "ties": ties, "p": 1.0}
    smaller = min(pos, neg)
    tail = sum(math.comb(n, k) for k in range(smaller + 1))
    p = min(1.0, 2.0 * tail / (2.0 ** n))
    return {"n": n, "pos": pos, "neg": neg, "ties": ties, "p": round(p, 6)}


def fmt_p(p):
    """Show a p-value without rounding a tiny one to zero.

    An exact McNemar p of 2/2^53 is a real number; printing it as 0.0
    loses the fact that it was computed at all.
    """
    if p is None:
        return "n/a"
    if p < 1e-6:
        return "<1e-6"
    return "{:.6f}".format(p)

def mcnemar_exact(b, c):
    n = b + c
    if n == 0:
        return 1.0
    smaller = min(b, c)
    tail = sum(math.comb(n, k) for k in range(smaller + 1))
    return min(1.0, 2.0 * tail / (2.0 ** n))


def holm(pvalues):
    """Holm-Bonferroni adjusted p-values, keeping the order."""
    items = sorted(pvalues.items(), key=lambda kv: kv[1])
    m = len(items)
    adjusted = {}
    running = 0.0
    for index, (key, value) in enumerate(items):
        adjusted_value = min(1.0, (m - index) * value)
        running = max(running, adjusted_value)
        adjusted[key] = round(running, 6)
    return adjusted


def summarise(records, arms=None, pairs=None):
    by_arm = {}
    for record in records:
        if "error" in record:
            continue
        by_arm.setdefault(record["arm"], []).append(record)

    summary = {"arms": {}, "comparisons": []}

    arms = arms or ARMS
    for arm in arms:
        rows = by_arm.get(arm["name"], [])
        totals = [r["rubric_total"] for r in rows if r.get("rubric_total") is not None]
        retentions = [r["caveat_retention"] for r in rows if r.get("caveat_retention") is not None]
        floors = [r for r in rows if r.get("merge_floor")]
        clean = sum(1 for r in floors if (r.get("merge_floor") or {}).get("clean"))
        summary["arms"][arm["name"]] = {
            "n": len(rows),
            "judged": len(totals),
            "judge_degraded": sum(1 for r in rows if r.get("judge_degraded")),
            "rubric_total_mean": round(sum(totals) / len(totals), 2) if totals else None,
            "rubric_total_median": round(sorted(totals)[len(totals) // 2], 2) if totals else None,
            "rubric_total_min": min(totals) if totals else None,
            "rubric_total_max": max(totals) if totals else None,
            "caveat_retention_mean": round(sum(retentions) / len(retentions), 3) if retentions else None,
            "floor_clean": clean,
            "floor_n": len(floors),
            "kept_empty": sum(1 for r in rows if r.get("kept_empty")),
            "no_answer": sum(1 for r in rows if r.get("no_answer")),
            "merge_degraded": sum(1 for r in rows if r.get("merge_degraded")),
            "merged_branches_mean": round(
                sum(len(r.get("merged_ids") or []) for r in rows) / len(rows), 2
            ) if rows else None,
        }

    def paired(arm_a, arm_b, field):
        a_rows = {(r.get("fixture", 0), r["repeat"]): r for r in by_arm.get(arm_a, []) if "repeat" in r}
        b_rows = {(r.get("fixture", 0), r["repeat"]): r for r in by_arm.get(arm_b, []) if "repeat" in r}
        shared = sorted(set(a_rows) & set(b_rows))
        diffs = []
        for key in shared:
            a = a_rows[key].get(field)
            b = b_rows[key].get(field)
            if a is None or b is None:
                continue
            diffs.append(a - b)
        return sign_test(diffs)

    def paired_binary(arm_a, arm_b, field):
        a_rows = {(r.get("fixture", 0), r["repeat"]): r for r in by_arm.get(arm_a, []) if "repeat" in r}
        b_rows = {(r.get("fixture", 0), r["repeat"]): r for r in by_arm.get(arm_b, []) if "repeat" in r}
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
            "a_yes_b_not": b,
            "a_not_b_yes": c,
            "mcnemar_exact_p": mcnemar_exact(b, c),
        }

    # The comparisons are given by the caller: which arms to compare,
    # and under which name. Hard-coding them would freeze the old
    # 4-branch arm set into the harness.
    pairs = pairs or [
        ("wide_vs_narrow_noobj", ("w2-noobj", "w4-noobj")),
        ("wide_vs_narrow_obj", ("w2-obj", "w4-obj")),
        ("objection_vs_none_narrow", ("w2-noobj", "w2-obj")),
        ("objection_vs_none_wide", ("w4-noobj", "w4-obj")),
    ]

    summary["rubric_total_sign_tests"] = {
        name: paired(a, b, "rubric_total") for name, (a, b) in pairs
    }
    summary["rubric_total_sign_tests_holm"] = holm(
        {name: result["p"] for name, result in summary["rubric_total_sign_tests"].items()}
    )

    summary["caveat_retention_sign_tests"] = {
        name: paired(a, b, "caveat_retention") for name, (a, b) in pairs
    }
    summary["caveat_retention_sign_tests_holm"] = holm(
        {
            name: result["p"]
            for name, result in summary["caveat_retention_sign_tests"].items()
        }
    )

    # The branch count that went into the merge: the confound. A wider
    # shortlist leaves fewer survivors to merge, so a lower score there
    # can be a consequence of the kill rate rather than of a better kill.
    summary["confound_merged_branches"] = {
        name: summary["arms"][name]["merged_branches_mean"]
        for name in summary["arms"]
    }

    summary["comparisons_binary"] = [
        paired_binary(a, b, "merge_degraded") for _, (a, b) in pairs
    ]
    return summary


# --------------------------------------------------------------------------
def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--fixture", required=True, action="append")
    parser.add_argument("--goot", required=True, help="path to the goot binary")
    parser.add_argument("--base-url", default="http://127.0.0.1:8799/v1")
    parser.add_argument("--merge-model", default="free-ais")
    parser.add_argument("--judge-model", default="local-qwen-pro")
    parser.add_argument("--api-key", default="sk-local")
    parser.add_argument("--repeats", type=int, default=10)
    parser.add_argument("--timeout", type=int, default=600)
    parser.add_argument("--parallel", type=int, default=2)
    parser.add_argument(
        "--goot-timeout",
        type=int,
        default=None,
        help="goot's own per-request timeout (its default is 120s, which "
             "a loaded local server can exceed)",
    )
    parser.add_argument("--out", required=True)
    parser.add_argument("--keep-root", default=None)
    parser.add_argument(
        "--arms",
        default=None,
        help="arm list: name:width:offset:objection, comma separated. "
             "Default: the historical 4-branch arm set.",
    )
    parser.add_argument(
        "--pairs",
        default=None,
        help="comparison list: name=armA|armB, comma separated. "
             "Default: the historical four comparisons.",
    )
    parser.add_argument(
        "--judge-base-url",
        default=None,
        help="a different server for the judge (a different model family)",
    )
    parser.add_argument("--judge-api-key", default=None)
    parser.add_argument(
        "--resume",
        action="store_true",
        help="skip (fixture, arm, repeat) cells that are already in --out",
    )
    args = parser.parse_args()

    global GOOT_BIN
    GOOT_BIN = os.path.abspath(args.goot)

    arms = parse_arm_spec(args.arms) if args.arms else ARMS

    pairs = None
    if args.pairs:
        pairs = []
        for chunk in args.pairs.split(","):
            chunk = chunk.strip()
            if not chunk:
                continue
            name, _, ab = chunk.partition("=")
            # The arm names contain dashes and the list is comma
            # separated, so the two arms are separated by a pipe:
            # `name=armA|armB`.
            a, _, b = ab.partition("|")
            pairs.append((name.strip(), (a.strip(), b.strip())))

    fixtures = [load_fixture(path) for path in args.fixture]
    for path, fixture in zip(args.fixture, fixtures):
        print(
            "frozen run {}: {} branches, keep={}".format(
                path, len(fixture["branches"]), fixture["keep"]
            ),
            file=sys.stderr,
        )

    root = args.keep_root or tempfile.mkdtemp(prefix="goot-mergeq-")
    os.makedirs(root, exist_ok=True)
    out_dir = os.path.dirname(os.path.abspath(args.out))
    if out_dir:
        os.makedirs(out_dir, exist_ok=True)

    jobs = []
    for fixture_index, fixture in enumerate(fixtures):
        for repeat in range(args.repeats):
            order = arms[repeat % len(arms):] + arms[: repeat % len(arms)]
            for slot, arm in enumerate(order):
                jobs.append((fixture_index, fixture, repeat, slot, arm))

    # Resume: a cell that is already in the output file is not run again.
    # The key is (fixture, repeat, arm): the fixture index is stable as
    # long as the --fixture order is stable, so the key is checked
    # against the file that was written with the same order.
    done = set()
    if args.resume and os.path.exists(args.out):
        with open(args.out, "r", encoding="utf-8") as handle:
            for line in handle:
                line = line.strip()
                if not line:
                    continue
                try:
                    row = json.loads(line)
                except Exception:
                    continue
                if "fixture" not in row or "repeat" not in row or "arm" not in row:
                    continue
                # A cell that was LOST (transport error, or a judge that
                # could not deliver a judgement) is not done: it must be
                # measured again, or the sample silently shrinks to the
                # cells that happened to succeed.
                if row.get("error") or row.get("provider_failure"):
                    continue
                if row.get("rubric_total") is None and row.get("judge_exit") not in (0, None):
                    continue
                done.add((row["fixture"], row["repeat"], row["arm"]))
        print("resume: {} cells already in {}".format(len(done), args.out), file=sys.stderr)
    if done:
        jobs = [j for j in jobs if (j[0], j[2], j[4]["name"]) not in done]

    def job(args_tuple):
        fixture_index, fixture, repeat, slot, arm = args_tuple
        record = run_once(
            fixture, arm, args.base_url, args.merge_model, args.judge_model,
            args.api_key, os.path.join(root, "f{}-r{}".format(fixture_index, repeat)),
            args.timeout,
            judge_base_url=args.judge_base_url,
            judge_api_key=args.judge_api_key,
            goot_timeout=args.goot_timeout,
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
                "fixture {} repeat {} {}: rubric={} caveat_ret={} kept={} exit={}".format(
                    record["fixture"], record["repeat"], record["arm"],
                    record.get("rubric_total"),
                    record.get("caveat_retention"),
                    record.get("kept"),
                    record.get("merge_exit"),
                ),
                file=sys.stderr,
            )

    # The summary covers the whole file, not just this run: a resumed run
    # must still summarise the cells it skipped.
    all_records = list(records)
    if args.resume and os.path.exists(args.out):
        with open(args.out, "r", encoding="utf-8") as handle:
            all_records = []
            for line in handle:
                line = line.strip()
                if not line:
                    continue
                try:
                    all_records.append(json.loads(line))
                except Exception:
                    continue

    summary = summarise(all_records, arms=arms, pairs=pairs)
    summary["config"] = {
        "merge_model": args.merge_model,
        "judge_model": args.judge_model,
        "merge_base_url": args.base_url,
        "judge_base_url": args.judge_base_url or args.base_url,
        "repeats": args.repeats,
        "fixtures": args.fixture,
        "arms": arms,
        "caveat_retention_floor": CAVEAT_RETENTION_FLOOR,
        # The measurement conditions. These are part of the result: a
        # different concurrency or a different per-request timeout is a
        # different measurement.
        "parallel": args.parallel,
        "cell_timeout_s": args.timeout,
        "goot_timeout_s": args.goot_timeout,
        "merge_attempts": MERGE_ATTEMPTS,
        "judge_attempts": JUDGE_ATTEMPTS,
    }
    summary_path = args.out.replace(".jsonl", "-summary.json")
    with open(summary_path, "w", encoding="utf-8") as handle:
        json.dump(summary, handle, ensure_ascii=False, indent=2)

    print(json.dumps(summary, ensure_ascii=False, indent=2))
    print("\nraw: {}\nsummary: {}".format(args.out, summary_path), file=sys.stderr)


if __name__ == "__main__":
    main()
