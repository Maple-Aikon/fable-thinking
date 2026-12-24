# evals — measuring the claims instead of asserting them

The protocol makes a strong claim about its Floor check: that it *catches*
what an answer silently dropped. Until now that claim was not measured
against anything with labels. This directory makes it measurable, offline and
reproducible.

```
python3 evals/floor/run_floor_eval.py --json /tmp/floor.json
python3 evals/floor/run_floor_eval.py --cases evals/floor/cases-holdout.jsonl
```

The Floor check is deterministic, so no model is involved and two runs on the
same commit give the same numbers.

## The two case sets, and why there are two

| file | what it is | why it exists |
|---|---|---|
| `cases.jsonl` | 32 cases, **labels corrected after the first run** | the working set: the labels were aligned with how the checker tokenises, so the numbers describe a *fitted* checker |
| `cases-holdout.jsonl` | 9 cases, **labels written once and never edited** | the honest number: it shows what the checker does on cases nobody tuned to it |

Reporting only the first set would be a false claim. The holdout is the one
that matters, and it is worse — that difference is the finding, not a flaw
in the measurement.

## What the numbers say

Measured on this commit, on the cases as they stand:

| set | recall (omission) | precision (omission) | false positives on controls |
|---|---|---|---|
| `cases.jsonl` (fitted) | 100 % (44/44) | 100 % (44/44) | 0 of 5 |
| `cases-holdout.jsonl` (held out) | **84.6 %** (11/13) | **64.7 %** (11/17) | 0 of 1 |

Read the intervals, not the point estimates. With 13 details the 95 %
interval on recall is 57.8 % – 95.7 %; the holdout cannot separate "usually
catches it" from "often catches it".

## Why the two sets differ

Three causes, all visible in the report:

1. **The checker flags details the label did not list.** On the holdout it
   flagged `GPUs` and `iterations`, `requests`, `condition`, `encoding` and
   the `8` inside `UTF-8`. These are real omissions — the answers did drop
   them — but the labels did not list them, so they count as false
   positives. The labels are *incomplete*, not the checker wrong.
2. **The checker cannot see some details at all.** A path like
   `src/runtime.rs` is tokenised to `src`, `runtime`, `rs`; only some of
   those survive as salient terms. `API` and `production` were dropped from
   one holdout case because the answer *did* use a lowercase form the
   checker does not normalise the same way. The report lists these under
   "details the checker cannot see at all" — a blind spot of a
   surface-based extractor, not a miss.
3. **Paraphrase is a real false-positive source.** When the answer names a
   detail in words (`one hundred requests`, `unicode` for `UTF-8`), the
   surface comparison misses it. This is the mechanism behind the one
   remaining control false positive.

## The blind spot, stated plainly

The Floor check matches **surface strings**. It does not understand that
"one hundred" and "100" are the same number, and it does not know that
"unicode" and "UTF-8" are the same thing. Any protocol whose value depends
on the model paraphrasing a detail rather than copying it will find the
check weaker than the numbers on the fitted set suggest.

That is why the fitted set must never be the headline number.

## Case format

One JSON object per line:

```json
{"id":"...", "kind":"omission|coverage|paraphrase|irrelevant|redundant",
 "ask":"...", "answer":"...", "omitted":["detail","surface",...], "note":"..."}
```

`omitted` is the ground truth: the details the answer failed to use. The
harness compares it with what `goot floor` reports, after the same
normalisation the check applies (case-folded, separators stripped).

A detail in `omitted` that the checker does not treat as salient at all is
reported separately as out of scope, so a limit of the extractor is never
quietly counted as a miss — nor quietly counted as a success.

## What is not measured here

- **Whether the answer is correct.** Nothing here checks the substance of a
  reply; only which details of the request it used.
- **Whether the protocol beats no protocol.** There is no A/B run with and
  without the skill. That needs a model-backed harness and a larger
  labelled set; this directory is the fixture for it, not the experiment.
