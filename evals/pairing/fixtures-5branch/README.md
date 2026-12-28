# fixtures-5branch — the pool production actually has

The frozen fixtures in `../fixtures/` have FOUR branches. Production fans
out to FIVE (`goot solve --branches` defaults to 5) and shows the red team
`keep + 2 = 4` of them, so one branch always sits OUTSIDE the shortlist and
`prune()` can promote it when the red team kills everything on the shortlist.
All-killed therefore cannot happen in production, and the 43.8% all-killed
rate measured on the 4-branch fixtures is a structural artifact of the
measurement set, not a production probability.

This directory holds the same eight tasks frozen with FIVE branches, so the
width ladder can be measured against the production pool.

## How they were made

    python3 evals/pairing/gen_fixtures.py \
      --goot skills/fable-thinking/tools/goot/target/release/goot \
      --out evals/pairing/fixtures-5branch \
      --config evals/pairing/fixtures-5branch/.goot-config.json \
      --branches 5 --keep 2 --timeout 900 --resume

Red team and judge are the same local Qwen server for every fixture
(`base_url` in `.goot-config.json`), so nothing here rotates between
backends. Each fixture directory carries `fixture-meta.json` with the
generation date, the branch and keep counts, and the model that wrote it.

## Why this matters for the audit

§3.2f.11 of `projects/goot-audit/REPORT-2026-12-24.md` states the finding.
The width conclusion does not depend on it — widening the shortlist makes
the red team kill more of the same branches, which is measured directly and
does not involve all-killed at all — but every statement about the
all-killed RATE has to carry "in the 4-branch measurement set" until this
set is used.

## Caveat

The branches and the `scores` in a fixture are model-dependent ground
truth: the judge that wrote `scores` is the same family used elsewhere in
the audit. A fixture with 5 branches carries 5 scores, and the rank order
those scores define is what the red team's kill-precision reads.
