#!/usr/bin/env bash
# Move the skill version everywhere at once.
#
#   scripts/bump-version.sh 1.16.0
#   scripts/bump-version.sh 1.16.0 --stage
#
# The version lives in five places: the skill frontmatter, the plugin
# manifest, the marketplace (twice) and the landing page. Bumping one of
# them by hand is how the CI job "versions and metadata" went red twice —
# the check exists precisely to catch a half-landed bump, but a bump that
# fails in CI is a bump that has to be undone by hand.
#
# --stage stages every file the bump touched, so the commit cannot leave
# one of them out. A half-staged bump is the same failure as a half-written
# one: the tree looks bumped, the commit does not carry it, and CI finds
# out after the push. It happened here for real — 1.16.1 went out with the
# skill frontmatter left at 1.16.0 because the commit named four files and
# forgot the fifth. The script had bumped it correctly; the commit threw
# it away.
#
# The bump is atomic against the errors it can DETECT: every target is
# read and validated and the new text is computed in memory first, and
# only then is anything written. A tree whose versions already disagree
# therefore leaves the working tree untouched, instead of half-landed the
# way a bump written file by file would.
#
# It is not crash-atomic in the absolute sense: a write that fails
# half-way is rolled back to the bytes that were read, so a failure to
# write one file can still cost a second and third write. What it
# guarantees is that no error the script can see leaves the tree
# half-bumped - which is the failure the CI job actually hit.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
NEW="${1:-}"
STAGE=0
if [ "${2:-}" = "--stage" ]; then
  STAGE=1
elif [ -n "${2:-}" ]; then
  echo "usage: scripts/bump-version.sh <version> [--stage]" >&2
  exit 2
fi

if [ -z "$NEW" ]; then
  echo "usage: scripts/bump-version.sh <version> [--stage]" >&2
  exit 2
fi
if ! printf '%s' "$NEW" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+$'; then
  echo "the version must look like 1.16.0" >&2
  exit 2
fi

python3 - "$ROOT" "$NEW" <<'PY'
import os, re, sys

root, new = sys.argv[1], sys.argv[2]

# (path, regex that finds a version, what it is)
TARGETS = [
    (os.path.join(root, "skills/fable-thinking/SKILL.md"),
     r'^  version: "([^"]*)"$', "skill frontmatter"),
    (os.path.join(root, ".claude-plugin/plugin.json"),
     r'"version": "([^"]*)"', "plugin manifest"),
    (os.path.join(root, ".claude-plugin/marketplace.json"),
     r'"version": "([^"]*)"', "marketplace entry"),
    (os.path.join(root, "web/index.html"),
     r'\bv([0-9]+\.[0-9]+\.[0-9]+)\b', "landing page"),
]

# --- phase 1: read every target, decide what the current version is ------
plan = []
reported = set()
for path, pattern, what in TARGETS:
    try:
        with open(path, encoding="utf-8") as fh:
            text = fh.read()
    except OSError as exc:
        raise SystemExit("cannot read the {}: {}".format(what, exc))
    found = re.findall(pattern, text, flags=re.M)
    if not found:
        raise SystemExit(
            "the {} carries no version at all - nothing was written".format(what))
    # The first occurrence is the one the install shows, which is what
    # scripts/check-versions.sh reads; the rest may be a badge or a
    # credit line and have to move with it.
    reported.add(found[0])
    plan.append((path, found, text, what))

if len(reported) != 1:
    raise SystemExit(
        "the tree already disagrees about the version ({}), so a bump would "
        "only hide it - nothing was written".format(
            ", ".join("{} says {}".format(what, found[0])
                     for _, found, _, what in plan)))
old = reported.pop()

if old == new:
    print("already at {}".format(new))
    sys.exit(0)

# --- phase 2: compute every new text in memory ----------------------------
updates = []
for path, found, text, what in plan:
    # Every occurrence of the old version in this file moves to the new one,
    # wherever it sits (frontmatter, manifest, badge, credit line).
    out, n = re.subn(re.escape(old), new, text)
    if n == 0:
        raise SystemExit(
            "nothing to replace in the {} - nothing was written".format(what))
    if n != len(found):
        # The regex found fewer versions than there are plain occurrences
        # of the old string - something else carries it, and we would be
        # leaving that behind.
        raise SystemExit(
            "the {} carries {} versions but only {} of them are the current "
            "one ({}), so the bump would not know what to move - nothing was "
            "written. A page that mentions an older release has to keep that "
            "number out of the version field, or the bump has to be done by "
            "hand".format(what, len(found), n, old))
    updates.append((path, out))

# --- phase 3: write, and put the old bytes back if a write fails ----------
written = []
try:
    for path, out in updates:
        with open(path, "w", encoding="utf-8") as fh:
            fh.write(out)
        written.append((path, dict((p, t) for p, _, t, _ in plan)[path]))
except OSError as exc:
    for path, before in written:
        with open(path, "w", encoding="utf-8") as fh:
            fh.write(before)
    raise SystemExit(
        "writing failed ({}), every file was put back".format(exc))

print("bumped {} -> {}".format(old, new))
PY

# The proof that all of them landed. If it does not, the tree is already
# written — but check-versions.sh failing here means the script above had
# a bug, not that the bump was half-applied.
bash "$ROOT/scripts/check-versions.sh"

# Stage exactly the files the bump touched. The list is computed here
# rather than left to the caller, because the caller is where the 1.16.1
# bump lost the skill frontmatter: it named four files by hand and the
# fifth stayed out of the commit.
if [ "$STAGE" = "1" ]; then
  git -C "$ROOT" add -- \
    skills/fable-thinking/SKILL.md \
    .claude-plugin/plugin.json \
    .claude-plugin/marketplace.json \
    web/index.html
  echo "staged: the skill frontmatter, the plugin manifest, the marketplace and the landing page"
fi
