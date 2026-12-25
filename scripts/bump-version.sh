#!/usr/bin/env bash
# Move the skill version everywhere at once.
#
#   scripts/bump-version.sh 1.16.0
#
# The version lives in five places: the skill frontmatter, the plugin
# manifest, the marketplace (twice) and the landing page. Bumping one of
# them by hand is how the CI job "versions and metadata" went red twice —
# the check exists precisely to catch a half-landed bump, but a bump that
# fails in CI is a bump that has to be undone by hand. This does it in
# one step and then proves it with scripts/check-versions.sh.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
NEW="${1:-}"

if [ -z "$NEW" ]; then
  echo "usage: scripts/bump-version.sh <version>" >&2
  exit 2
fi
if ! printf '%s' "$NEW" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+$'; then
  echo "the version must look like 1.16.0" >&2
  exit 2
fi

OLD=$(sed -n 's/^  version: "\(.*\)"$/\1/p' "$ROOT/skills/fable-thinking/SKILL.md" | head -1)
if [ -z "$OLD" ]; then
  echo "could not read the current version out of the skill frontmatter" >&2
  exit 1
fi
if [ "$OLD" = "$NEW" ]; then
  echo "already at $NEW"
  exit 0
fi

python3 - "$ROOT" "$OLD" "$NEW" <<'PY'
import re, sys
root, old, new = sys.argv[1], sys.argv[2], sys.argv[3]

def sub_file(path, pattern, repl, required=True):
    with open(path, encoding="utf-8") as fh:
        text = fh.read()
    out, n = re.subn(pattern, repl, text, flags=re.M)
    if required and n == 0:
        raise SystemExit("nothing to change in {}".format(path))
    with open(path, "w", encoding="utf-8") as fh:
        fh.write(out)
    return n

sub_file(
    root + "/skills/fable-thinking/SKILL.md",
    r'^  version: "{}"$'.format(re.escape(old)),
    '  version: "{}"'.format(new),
)
sub_file(
    root + "/.claude-plugin/plugin.json",
    r'"version": "{}"'.format(re.escape(old)),
    '"version": "{}"'.format(new),
)
sub_file(
    root + "/.claude-plugin/marketplace.json",
    r'"version": "{}"'.format(re.escape(old)),
    '"version": "{}"'.format(new),
)
sub_file(
    root + "/web/index.html",
    r'v{}\b'.format(re.escape(old)),
    'v{}'.format(new),
)
print("bumped {} -> {}".format(old, new))
PY

# The marketplace carries the version twice, so the first sub may only have
# replaced one of them. check-versions.sh is the proof that all of them
# landed.
bash "$ROOT/scripts/check-versions.sh"
