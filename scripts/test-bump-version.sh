#!/usr/bin/env bash
# Prove what scripts/bump-version.sh promises.
#
#   scripts/test-bump-version.sh
#
# The bump script claims to be atomic: a tree that is already inconsistent
# must come out of it untouched, because the failure mode it was written
# for is a bump that lands in half of the files and has to be undone by
# hand. That claim was never checked by anything, so this script checks
# it - against a COPY of the tree, never the real one.
#
# Four cases:
#
#   1. a consistent tree bumps cleanly, and every version moves with it
#   2. a tree that already disagrees is refused, and nothing is written
#   3. a landing page carrying another version is refused, and nothing is
#      written  (the page must not carry a version history)
#   4. an argument that is not a version is refused
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

pass=0
fail=0

ok() { echo "  ok   - $1"; pass=$((pass + 1)); }
no() { echo "  FAIL - $1" >&2; fail=$((fail + 1)); }

# A copy of the parts of the tree the bump touches, plus the scripts.
make_tree() {
  local dst="$1"
  mkdir -p "$dst/scripts" "$dst/skills/fable-thinking" "$dst/.claude-plugin" \
           "$dst/web" "$dst/skills/fable-thinking/tools/goot"
  cp "$ROOT/scripts/bump-version.sh" "$ROOT/scripts/check-versions.sh" "$dst/scripts/"
  cp "$ROOT/skills/fable-thinking/SKILL.md" "$dst/skills/fable-thinking/"
  cp "$ROOT/skills/fable-thinking/tools/goot/Cargo.toml" \
     "$dst/skills/fable-thinking/tools/goot/"
  cp "$ROOT/.claude-plugin/plugin.json" "$ROOT/.claude-plugin/marketplace.json" \
     "$dst/.claude-plugin/"
  cp "$ROOT/web/index.html" "$dst/web/"
}

version_of() { bash "$1/scripts/check-versions.sh" 2>/dev/null | sed -n 's/^OK: skill version \([^ ]*\).*/\1/p'; }

# --- case 1: a consistent tree bumps, and every occurrence moves ---------
echo "case 1: a consistent tree bumps cleanly"
T="$WORK/consistent"; make_tree "$T"
OLD="$(version_of "$T")"
if bash "$T/scripts/bump-version.sh" 1.99.0 >/dev/null 2>&1; then
  ok "the bump succeeded"
else
  no "the bump failed on a consistent tree"
fi
if [ "$(version_of "$T")" = "1.99.0" ]; then
  ok "check-versions agrees the tree is now 1.99.0"
else
  no "the tree does not agree it is 1.99.0"
fi
# Count occurrences, not lines: the page carries the version five times,
# and two of those share a line with nothing else.
old_count="$(grep -o "v${OLD}" "$ROOT/web/index.html" | wc -l)"
new_count="$(grep -o 'v1\.99\.0' "$T/web/index.html" | wc -l)"
if [ "$old_count" -gt 0 ] && [ "$new_count" = "$old_count" ]; then
  ok "every occurrence on the landing page moved ($new_count of $old_count)"
else
  no "the landing page moved $new_count of $old_count occurrences"
fi
if grep -q "$OLD" "$T/skills/fable-thinking/SKILL.md"; then
  no "the skill frontmatter kept the old version"
else
  ok "the skill frontmatter moved"
fi

# --- case 2: a tree that already disagrees is refused, untouched ---------
echo "case 2: a tree that already disagrees is refused"
T="$WORK/disagree"; make_tree "$T"
sed -i 's/^  version: ".*"$/  version: "0.0.1"/' "$T/skills/fable-thinking/SKILL.md"
BEFORE="$(md5sum "$T/web/index.html" "$T/.claude-plugin/plugin.json" | md5sum)"
if bash "$T/scripts/bump-version.sh" 1.99.0 >/dev/null 2>&1; then
  no "the bump accepted a tree whose versions already disagree"
else
  ok "the bump refused the tree"
fi
AFTER="$(md5sum "$T/web/index.html" "$T/.claude-plugin/plugin.json" | md5sum)"
if [ "$BEFORE" = "$AFTER" ]; then
  ok "nothing was written"
else
  no "the refused bump still touched a file"
fi

# --- case 3: a landing page carrying another version is refused ---------
echo "case 3: the landing page must not carry a version history"
T="$WORK/history"; make_tree "$T"
python3 - "$T/web/index.html" <<'PY'
import re, sys
p = sys.argv[1]
s = open(p, encoding="utf-8").read()
s = s.replace("</body>", "  <p>Older releases: v1.14.0</p>\n</body>")
open(p, "w", encoding="utf-8").write(s)
PY
BEFORE="$(md5sum "$T/web/index.html" "$T/skills/fable-thinking/SKILL.md" | md5sum)"
if bash "$T/scripts/bump-version.sh" 1.99.0 >/dev/null 2>&1; then
  no "the bump rewrote a page that carries a historical version"
else
  ok "the bump refused the page"
fi
AFTER="$(md5sum "$T/web/index.html" "$T/skills/fable-thinking/SKILL.md" | md5sum)"
if [ "$BEFORE" = "$AFTER" ]; then
  ok "nothing was written"
else
  no "the refused bump still touched a file"
fi

# --- case 4: an argument that is not a version is refused ---------------
echo "case 4: an argument that is not a version"
T="$WORK/valid"; make_tree "$T"
if bash "$T/scripts/bump-version.sh" "not-a-version" >/dev/null 2>&1; then
  no "the bump accepted a malformed version"
else
  ok "the bump refused it"
fi

echo
echo "$pass passed, $fail failed"
[ "$fail" -eq 0 ]
