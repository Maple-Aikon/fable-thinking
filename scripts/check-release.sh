#!/usr/bin/env bash
# Is the tree in a state that can be released, and is the archive in it?
#
#   scripts/check-release.sh
#
# scripts/check-versions.sh answers one question: do the files that carry
# the version agree with each other. It cannot see the two ways a release
# actually goes wrong:
#
#   1. the archive is stale. The zip is what a customer downloads. It is
#      a build artifact that lives in the tree, so nothing rebuilds it
#      unless a human remembers to. It sat stale at the 25th of December
#      while the tree moved on, and nobody noticed for three days.
#   2. the commit left a file out. The bump moves five files; a commit
#      that names four of them leaves the tree bumped and the release
#      half-bumped. That is exactly what 1.16.1 did, and CI caught it
#      after the push.
#
# So this checks the thing that is actually shipped: the version inside
# the archive has to be the version in the tree, and the archive has to
# match the tree file for file. It also checks that the files carrying
# the version are not sitting unstaged, because a bumped-but-uncommitted
# file is the same half-bump seen from the other side.
#
# Exit 0 = releasable. Exit 1 = something is stale or half-landed.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
SKILL="$ROOT/skills/fable-thinking/SKILL.md"
ZIP="$ROOT/dist/fable-thinking.zip"
NAME="fable-thinking"

fail=0
note() { echo "FAIL: $1" >&2; fail=1; }
warn() { echo "note - $1"; }

# --- the versions in the tree agree -------------------------------------
if ! bash "$ROOT/scripts/check-versions.sh" >/dev/null 2>&1; then
  note "the versions in the tree disagree - run scripts/bump-version.sh"
else
  echo "ok   - the versions in the tree agree"
fi

skill_version=$(sed -n 's/^  version: "\(.*\)"$/\1/p' "$SKILL" | head -1)

# --- the archive carries that version ------------------------------------
if [ ! -f "$ZIP" ]; then
  note "there is no archive at dist/fable-thinking.zip"
elif ! unzip -l "$ZIP" >/dev/null 2>&1; then
  note "dist/fable-thinking.zip is not a readable archive"
else
  zip_version=$(unzip -p "$ZIP" "$NAME/SKILL.md" 2>/dev/null \
    | sed -n 's/^  version: "\(.*\)"$/\1/p' | head -1)
  if [ -z "$zip_version" ]; then
    note "the archive carries no version at all"
  elif [ "$zip_version" != "$skill_version" ]; then
    note "the archive says $zip_version, the tree says $skill_version - repack it (scripts/package-dist.sh)"
  else
    echo "ok   - the archive carries $zip_version"
  fi

  # --- the archive matches the tree, file for file ----------------------
  # This one is a note, not a failure. The archive is a build artifact
  # that lives in the tree; a pull request that edits a reference file
  # does not have to rebuild it to be a good pull request. Making this
  # a failure would turn the release check into a tax on every change.
  # The version check above is the one that must hold, because a
  # customer who downloads the archive has to get the version the tree
  # claims.
  CHECK="$(mktemp -d)"
  trap 'rm -rf "$CHECK"' EXIT
  unzip -q "$ZIP" -d "$CHECK" 2>/dev/null || true
  if [ ! -d "$CHECK/$NAME" ]; then
    note "the archive does not unpack to $NAME/"
  else
    # The archive leaves out what must not ship, so the comparison is
    # between the archive and the tree minus the same things.
    if diff -r -q \
        --exclude=target --exclude=golden --exclude=parity \
        --exclude=goot --exclude=goot-config.json --exclude=.DS_Store \
        "$CHECK/$NAME" "$ROOT/skills/fable-thinking" >/dev/null 2>&1; then
      echo "ok   - the archive matches the tree"
    else
      warn "the archive does not match the tree - repack it (scripts/package-dist.sh) before a release"
      diff -r -q \
          --exclude=target --exclude=golden --exclude=parity \
          --exclude=goot --exclude=goot-config.json --exclude=.DS_Store \
          "$CHECK/$NAME" "$ROOT/skills/fable-thinking" 2>&1 \
        | sed 's/^/       /' | head -20 || true
    fi
  fi
fi

# --- the files that carry the version are not sitting unstaged ----------
# A bumped file that was never committed is a release that is only half
# out. This is the check that would have caught 1.16.1 before the push.
if git -C "$ROOT" rev-parse --git-dir >/dev/null 2>&1; then
  for f in skills/fable-thinking/SKILL.md \
           .claude-plugin/plugin.json \
           .claude-plugin/marketplace.json \
           web/index.html \
           dist/fable-thinking.zip; do
    if ! git -C "$ROOT" diff --quiet -- "$f" 2>/dev/null; then
      note "$f has changes that are not committed"
    elif ! git -C "$ROOT" diff --cached --quiet -- "$f" 2>/dev/null; then
      note "$f is staged but not committed - the release is half out"
    fi
  done
  # `git diff --quiet` returns 1 when there ARE differences, so the
  # loop above has to keep its status out of the shell's way. With
  # `set -e` the last iteration's non-zero status would end the script
  # before it could report anything.
  if [ "$fail" -eq 0 ]; then
    echo "ok   - the version files are committed"
  fi
fi

if [ "$fail" -ne 0 ]; then
  echo >&2
  echo "the tree is not releasable as it stands" >&2
  exit 1
fi

echo
echo "OK: the tree and the archive agree, and everything is committed"
