#!/usr/bin/env bash
# Package the skill into dist/fable-thinking.zip.
#
#   scripts/package-dist.sh
#
# The zip ships the skill directory as `fable-thinking/` at the root — the
# same layout the previous release used — with these things deliberately
# left out:
#
#   - bin/goot-config.json  holds an API key; it is created on first run
#   - bin/goot              the prebuilt binary is NOT shipped: users build
#                           it themselves (README "Building goot"), so the
#                           zip carries no platform-specific artifact
#   - tools/goot/target/    build artifacts, hundreds of megabytes
#   - tools/goot/tests/golden/  dev-only: golden vectors + generator, not
#                               on the runtime path (Task 1 packaging
#                               decision: strip, do not ship)
#   - tools/goot/tests/parity/  dev-only: local parity harness, needs
#                               Python; not on the runtime path
#   - .DS_Store / __MACOSX  macOS packaging junk
#
# The script verifies the result and exits non-zero if anything that must
# not ship is inside the archive.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
SRC="$ROOT/skills/fable-thinking"
OUT="$ROOT/dist/fable-thinking.zip"
NAME="fable-thinking"

[ -d "$SRC" ] || { echo "missing skill dir: $SRC" >&2; exit 1; }
command -v python3 >/dev/null 2>&1 || { echo "python3 is not installed" >&2; exit 1; }

# The version lives in five places and a bump that misses one of them turns
# the CI job red. That happened twice (1.13->1.14, 1.14->1.15), so the
# packaging step refuses to produce an archive whose versions disagree.
bash "$ROOT/scripts/check-versions.sh" || {
  echo "the versions disagree - fix them before packaging (scripts/bump-version.sh does it for you)" >&2
  exit 1
}

STAGE="$(mktemp -d)"
CHECK="$(mktemp -d)"
trap 'rm -rf "$STAGE" "$CHECK"' EXIT

mkdir -p "$STAGE/$NAME"
cp -a "$SRC/." "$STAGE/$NAME/"

rm -rf "$STAGE/$NAME/tools/goot/target"
rm -rf "$STAGE/$NAME/tools/goot/tests/golden"
rm -rf "$STAGE/$NAME/tools/goot/tests/parity"
rm -f "$STAGE/$NAME/bin/goot" "$STAGE/$NAME/bin/goot-config.json"
rmdir "$STAGE/$NAME/bin" 2>/dev/null || true
find "$STAGE" -name '.DS_Store' -delete
find "$STAGE" -name '__MACOSX' -type d -prune -exec rm -rf {} +

mkdir -p "$ROOT/dist"
rm -f "$OUT"
if command -v zip >/dev/null 2>&1; then
  ( cd "$STAGE" && zip -q -r -X "$OUT" "$NAME" )
else
  python3 - "$STAGE" "$OUT" "$NAME" <<'PY'
import os, sys, zipfile
stage, out, name = sys.argv[1], sys.argv[2], sys.argv[3]
with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as zf:
    for root, dirs, files in os.walk(os.path.join(stage, name)):
        for f in sorted(files):
            p = os.path.join(root, f)
            zf.write(p, os.path.relpath(p, stage))
PY
fi

echo "=== wrote $OUT ==="
unzip -l "$OUT" | tail -1
sha256sum "$OUT"

echo "=== verify ==="
fail=0
# Capture the listing once: `unzip -l | grep -q` would kill unzip with SIGPIPE,
# and with `set -o pipefail` that turns a successful check into a failure.
LISTING="$(unzip -l "$OUT")"
if grep -q "goot-config.json" <<<"$LISTING"; then
  echo "FAIL: the config file (it holds a key) is inside the zip"; fail=1
fi
if grep -q "tools/goot/target" <<<"$LISTING"; then
  echo "FAIL: build artifacts are inside the zip"; fail=1
fi
if grep -q "__MACOSX\|\.DS_Store" <<<"$LISTING"; then
  echo "FAIL: packaging junk is inside the zip"; fail=1
fi
grep -q "bin/goot$" <<<"$LISTING" && { echo "FAIL: the binary is inside the zip (users build it themselves)"; fail=1; }
grep -q "tools/goot/src/cli.rs" <<<"$LISTING" || { echo "FAIL: the goot sources are missing"; fail=1; }

unzip -q "$OUT" -d "$CHECK"
[ -x "$CHECK/$NAME/tools/goot/build.sh" ] || { echo "FAIL: build.sh lost its executable bit"; fail=1; }

if [ "$fail" -eq 0 ]; then
  echo "OK: $(awk '{print $2}' <<<"$LISTING" | tail -1) entries, exec bits kept, nothing to strip"
else
  echo "the archive did not pass its checks" >&2
fi
exit "$fail"
