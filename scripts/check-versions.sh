#!/usr/bin/env bash
# Every file that carries the skill version must carry the same one.
#
#   scripts/check-versions.sh
#
# The version lives in four places — the skill frontmatter, the plugin
# manifest, the marketplace (twice) and the landing page. When they drift
# apart, the install tells the user one version and the page another, and
# nobody notices until a bug report says "I'm on 1.5.0".
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
SKILL="$ROOT/skills/fable-thinking/SKILL.md"
PLUGIN="$ROOT/.claude-plugin/plugin.json"
MARKET="$ROOT/.claude-plugin/marketplace.json"
CARGO="$ROOT/skills/fable-thinking/tools/goot/Cargo.toml"
WEB="$ROOT/web/index.html"

skill_version=$(sed -n 's/^  version: "\(.*\)"$/\1/p' "$SKILL" | head -1)
plugin_version=$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["version"])' "$PLUGIN")
market_version=$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["metadata"]["version"])' "$MARKET")
market_plugin_version=$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["plugins"][0]["version"])' "$MARKET")
# The landing page carries the version in five places (badge, floor bar and
# the two credit lines plus their translations). Reading only the first one
# would let a hand-edit of the other four pass this check, so every
# occurrence has to agree.
web_versions=$(grep -o 'v[0-9][0-9.]*' "$WEB" | tr -d 'v' | sort -u | tr '\n' ' ')
web_version=$(grep -o 'v[0-9][0-9.]*' "$WEB" | head -1 | tr -d 'v')
crate_version=$(sed -n 's/^version = "\(.*\)"$/\1/p' "$CARGO" | head -1)

if [ -z "$skill_version" ]; then
  echo "FAIL: could not read the version out of $SKILL" >&2
  exit 1
fi

fail=0
check() {
  local name="$1" got="$2"
  if [ "$got" != "$skill_version" ]; then
    echo "FAIL: $name says '$got', the skill says '$skill_version'" >&2
    fail=1
  fi
}

check "plugin.json" "$plugin_version"
check "marketplace.json (metadata)" "$market_version"
check "marketplace.json (plugins[0])" "$market_plugin_version"
check "web/index.html" "$web_version"
for v in $web_versions; do
  if [ "$v" != "$skill_version" ]; then
    echo "FAIL: web/index.html also carries '$v' next to '$skill_version'" >&2
    fail=1
  fi
done

if [ "$fail" -ne 0 ]; then
  echo "the versions disagree — run scripts/check-versions.sh after bumping them" >&2
  exit 1
fi

echo "OK: skill version $skill_version everywhere (crate goot $crate_version)"
