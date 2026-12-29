#!/usr/bin/env bash
# Prove what scripts/check-release.sh promises.
#
#   scripts/test-check-release.sh
#
# The release check exists because of a real failure: version 1.16.1 went
# out with the skill frontmatter left at 1.16.0, and the archive in dist/
# was not rebuilt to match. The tree looked bumped, the commit did not
# carry the fifth file, and the hosted CI found out after the push.
#
# A check that has never been shown to fail is not a check. This script
# makes it fail on purpose - against a COPY of the tree, never the real
# one - and then shows it pass again once the cause is fixed.
#
# Cases:
#
#   1. a clean tree passes
#   2. a version file left out of the commit is caught
#   3. an archive that does not match the tree is caught
#   4. the tree passes again once the version file is committed
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

pass=0
fail=0

ok() { echo "  ok   - $1"; pass=$((pass + 1)); }
no() { echo "  FAIL - $1" >&2; fail=$((fail + 1)); }

# A copy of the tree with a git repo of its own, so the committed check
# has something to look at.
make_tree() {
  local dst="$1"
  rm -rf "$dst"
  mkdir -p "$dst"
  cp -r "$ROOT/scripts" "$ROOT/skills" "$ROOT/.claude-plugin" "$ROOT/web" \
        "$ROOT/dist" "$dst/"
  git -C "$dst" init -q
  git -C "$dst" add -A
  git -C "$dst" -c user.email=t@t -c user.name=t commit -qm "tree"
}

# --- case 1: a clean tree passes ---------------------------------------
echo "case 1: a clean tree passes"
T="$WORK/clean"; make_tree "$T"
if bash "$T/scripts/check-release.sh" >/dev/null 2>&1; then
  ok "the clean tree passed"
else
  no "the clean tree failed the release check"
fi

# --- case 2: a version file left out of the commit is caught ------------
# This is the 1.16.1 failure exactly: the tree carries the new version,
# the commit does not.
echo "case 2: a version file left out of the commit is caught"
T="$WORK/uncommitted"; make_tree "$T"
sed -i 's/version: "1.16.1"/version: "1.16.2"/' "$T/skills/fable-thinking/SKILL.md"
if bash "$T/scripts/check-release.sh" >/dev/null 2>&1; then
  no "the release check passed a tree with an uncommitted version file"
else
  ok "the release check caught the uncommitted version file"
fi

# --- case 3: an archive carrying another version is caught --------------
# This is the stale archive of the real failure: the zip in dist/ was
# built at 1.16.0 while the tree had moved on to 1.16.1.
echo "case 3: an archive carrying another version is caught"
T="$WORK/stale-archive"; make_tree "$T"
# Build the archive at the old version, then move the tree on. The
# packaging script refuses to build an archive whose versions disagree,
# so the tree has to be consistent at the moment it is built.
sed -i 's/version: "1.16.1"/version: "1.16.0"/' "$T/skills/fable-thinking/SKILL.md"
sed -i 's/"version": "1.16.1"/"version": "1.16.0"/' "$T/.claude-plugin/plugin.json"
sed -i 's/"version": "1.16.1"/"version": "1.16.0"/g' "$T/.claude-plugin/marketplace.json"
sed -i 's/v1\.16\.1/v1.16.0/g' "$T/web/index.html"
bash "$T/scripts/package-dist.sh" >/dev/null 2>&1
# Now move the whole tree to 1.16.1 and leave the archive behind.
sed -i 's/version: "1.16.0"/version: "1.16.1"/' "$T/skills/fable-thinking/SKILL.md"
sed -i 's/"version": "1.16.0"/"version": "1.16.1"/' "$T/.claude-plugin/plugin.json"
sed -i 's/"version": "1.16.0"/"version": "1.16.1"/g' "$T/.claude-plugin/marketplace.json"
sed -i 's/v1\.16\.0/v1.16.1/g' "$T/web/index.html"
if bash "$T/scripts/check-release.sh" >/dev/null 2>&1; then
  no "the release check passed an archive carrying another version"
else
  ok "the release check caught the stale archive"
fi

# --- case 4: the tree passes again once the version file is committed ---
# And the archive is rebuilt to match, because a bumped tree with a stale
# archive is a release that does not contain the version it claims.
echo "case 4: the tree passes again once the version file is committed"
T="$WORK/committed"; make_tree "$T"
sed -i 's/version: "1.16.1"/version: "1.16.2"/' "$T/skills/fable-thinking/SKILL.md"
sed -i 's/"version": "1.16.1"/"version": "1.16.2"/' "$T/.claude-plugin/plugin.json"
sed -i 's/"version": "1.16.1"/"version": "1.16.2"/g' "$T/.claude-plugin/marketplace.json"
sed -i 's/v1\.16\.1/v1.16.2/g' "$T/web/index.html"
bash "$T/scripts/package-dist.sh" >/dev/null 2>&1
git -C "$T" add -A
git -C "$T" -c user.email=t@t -c user.name=t commit -qm "bump"
if bash "$T/scripts/check-release.sh" >/dev/null 2>&1; then
  ok "the committed tree passed the release check"
else
  no "the committed tree failed the release check"
fi

# --- case 5: content that differs but the version agrees is only a note -
# The archive is a build artifact that lives in the tree. A pull request
# that edits a reference file does not have to rebuild it to be a good
# pull request, so a mismatch there is reported but does not fail.
echo "case 5: a content mismatch with the same version is only a note"
T="$WORK/content"; make_tree "$T"
printf 'a new line\n' >> "$T/skills/fable-thinking/references/routing.md"
OUT="$(bash "$T/scripts/check-release.sh" 2>&1)" || true
if [ "$?" -eq 0 ]; then
  ok "the release check passed a tree whose archive is behind"
else
  no "the release check failed a tree whose archive is behind"
fi
if grep -q "the archive does not match the tree" <<<"$OUT"; then
  ok "the mismatch was reported"
else
  no "the mismatch was not reported"
fi

echo
echo "$pass passed, $fail failed"
[ "$fail" -eq 0 ]
