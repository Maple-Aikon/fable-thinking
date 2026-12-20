#!/usr/bin/env python3
"""Print the non-secret fields of a goot-config.json (never the api_key)."""
import json
import sys

for path in sys.argv[1:]:
    try:
        with open(path) as handle:
            data = json.load(handle)
    except Exception as exc:  # noqa: BLE001
        print(f"{path}: ERROR {exc}")
        continue
    key = data.get("api_key") or ""
    print(f"{path}:")
    print(f"  base_url = {data.get('base_url')}")
    print(f"  model    = {data.get('model')}")
    print(f"  api_key  = {'set, len %d' % len(key) if key else 'MISSING'}")
