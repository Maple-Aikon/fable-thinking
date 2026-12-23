#!/usr/bin/env python3
"""Parity harness: the Rust scorer vs the live Python oracle, byte for byte.

⚠️ This is a LOCAL, deeper check — it needs Python, so it is NOT part of CI.
The CI contract is `tests/golden/thought_score_vectors.json` (87 vectors,
checked by `cargo test`). This harness generates >= 2 000 randomised cases
plus the golden inputs, runs both implementations, and compares the STDOUT
BYTES — not the parsed values.

Contract (from the plan, "The parity decision"):
  * oracle exits 0  -> the Rust command must exit 0 and write the SAME bytes
  * oracle crashes  -> the Rust command must exit 2 and write a typed error
    to stderr (the oracle's own stdout `{"error": ...}` is not compared)

On a mismatch it prints the first differing byte offset, both sides around
it, and the parsed forms of both — so a layout/escape defect is told apart
from a value defect.

Usage:
  python3 tests/parity/check_parity.py            # full run (>= 2000 cases)
  python3 tests/parity/check_parity.py --quick    # 200 cases, for a fast loop
"""

import json
import os
import random
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
GOOT_DIR = os.path.dirname(os.path.dirname(HERE))
SKILL_DIR = os.path.dirname(os.path.dirname(GOOT_DIR))
SCRIPT_ORACLE = os.path.join(SKILL_DIR, "scripts", "evaluate_thought.py")
GOLDEN = os.path.join(GOOT_DIR, "tests", "golden", "thought_score_vectors.json")
BINARY = os.path.join(GOOT_DIR, "target", "release", "goot")

# Once Task 5 deletes scripts/evaluate_thought.py, the oracle lives on as the
# INLINED COPY inside tests/golden/generate.py (verified byte-for-byte against
# the real script before deletion). Prefer the script while it exists so the
# harness keeps comparing against the original; fall back to the inlined copy.
sys.path.insert(0, os.path.join(GOOT_DIR, "tests", "golden"))
from generate import oracle_stdout as _inlined_oracle_stdout  # noqa: E402


def oracle_fn(text: str) -> str:
    if os.path.exists(SCRIPT_ORACLE):
        return subprocess.run(
            [sys.executable, SCRIPT_ORACLE],
            input=text.encode("utf-8"),
            capture_output=True, check=True,
        ).stdout.decode("utf-8")
    return _inlined_oracle_stdout(text)


random.seed(20261223)  # reproducible corpus


def run_oracle(text: str):
    if os.path.exists(SCRIPT_ORACLE):
        proc = subprocess.run(
            [sys.executable, SCRIPT_ORACLE],
            input=text.encode("utf-8"),
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
        )
        return proc.returncode, proc.stdout
    # Script deleted (Task 5): use the verified inlined copy.
    try:
        return 0, _inlined_oracle_stdout(text).encode("utf-8")
    except Exception as exc:
        return 1, str(exc).encode("utf-8")


def run_rust(text: str):
    proc = subprocess.run(
        [BINARY, "score-thoughts"],
        input=text.encode("utf-8"),
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
    )
    return proc.returncode, proc.stdout, proc.stderr


def first_diff(a: bytes, b: bytes):
    for i in range(min(len(a), len(b))):
        if a[i] != b[i]:
            return i
    return min(len(a), len(b)) if len(a) != len(b) else -1


def report(case_name: str, text: str, rc_o, out_o, rc_r, out_r, err_r):
    print(f"\n=== MISMATCH [{case_name}] ===")
    print(f"input: {text[:400]}")
    print(f"oracle: exit {rc_o}, {len(out_o)} bytes")
    print(f"rust:   exit {rc_r}, {len(out_r)} bytes (stderr: {err_r[:200]!r})")
    off = first_diff(out_o, out_r)
    print(f"first differing byte offset: {off}")
    lo = max(0, off - 40)
    hi = off + 80
    print(f"oracle[{lo}:{hi}]: {out_o[lo:hi]!r}")
    print(f"rust[{lo}:{hi}]:   {out_r[lo:hi]!r}")
    # The parsed view: is this a layout defect or a value defect?
    for label, raw in (("oracle", out_o), ("rust", out_r)):
        try:
            print(f"{label} parsed: {json.dumps(json.loads(raw), ensure_ascii=False)[:300]}")
        except Exception as exc:
            print(f"{label} parsed: <unparsable: {exc}>")


def check_case(name: str, text: str, failures: list) -> bool:
    rc_o, out_o = run_oracle(text)
    rc_r, out_r, err_r = run_rust(text)

    if rc_o == 0:
        # Success path: byte-level parity is the gate.
        if rc_r != 0:
            failures.append((name, f"oracle exit 0, rust exit {rc_r} (stderr: {err_r[:200]!r})"))
            report(name, text, rc_o, out_o, rc_r, out_r, err_r)
            return False
        if out_o != out_r:
            failures.append((name, "stdout bytes differ"))
            report(name, text, rc_o, out_o, rc_r, out_r, err_r)
            return False
        return True

    # Crash path: the port must exit 2 with a typed error on stderr.
    if rc_r != 2:
        failures.append((name, f"oracle crashed (exit {rc_o}), rust exit {rc_r} (expected 2)"))
        report(name, text, rc_o, out_o, rc_r, out_r, err_r)
        return False
    if not err_r.strip():
        failures.append((name, "oracle crashed, rust exit 2 but stderr is empty"))
        report(name, text, rc_o, out_o, rc_r, out_r, err_r)
        return False
    return True


# ---------------------------------------------------------------- corpus ----

def rand_metric():
    kind = random.random()
    if kind < 0.55:
        return repr(round(random.uniform(0.0, 1.0), random.choice([1, 2, 3, 4, 6, 10])))
    if kind < 0.65:
        return str(random.randint(0, 1))
    if kind < 0.75:
        return random.choice(["true", "false"])
    if kind < 0.85:
        return random.choice(["NaN", "Infinity", "-Infinity"])
    if kind < 0.92:
        return repr(random.uniform(-2.0, 3.0))
    return random.choice(["0", "1", "0.5", "1e16", "12345678901234567890"])


def rand_content():
    kind = random.random()
    if kind < 0.30:
        return json.dumps("".join(random.choice("abcxyz") for _ in range(random.randint(1, 90))))
    if kind < 0.45:
        return json.dumps("".join(random.choice("αβγđếổự") for _ in range(random.randint(1, 90))))
    if kind < 0.55:
        # Astral plane (surrogate pair under ensure_ascii).
        return json.dumps("".join(random.choice("🚀🌟✨😀") for _ in range(random.randint(1, 40))))
    if kind < 0.65:
        return json.dumps("x" * random.randint(70, 120))  # crosses the 80-char cut
    if kind < 0.72:
        return json.dumps(json.dumps(["a", "b", "c"])[1:-1].split(", "))
    if kind < 0.80:
        return json.dumps(json.dumps(["elem-{:02d}".format(i) for i in range(random.randint(80, 95))]))
    if kind < 0.88:
        return json.dumps(random.choice(["", " ", "\n", "\t", '"quoted"', "back\\slash", "café"]))
    return json.dumps("".join(random.choice("aà€\U0001F600") for _ in range(random.randint(1, 100))))


def rand_id():
    kind = random.random()
    if kind < 0.55:
        return json.dumps("id-{}".format(random.randint(0, 50)))
    if kind < 0.65:
        return str(random.randint(0, 100))
    if kind < 0.72:
        return random.choice(["true", "false", "null"])
    if kind < 0.80:
        # Object ids with different key orders — dict equality is order-insensitive.
        a = json.dumps({"k": random.randint(0, 9), "z": random.randint(0, 9)})
        b = json.dumps({"z": random.randint(0, 9), "k": random.randint(0, 9)})
        return random.choice([a, b])
    return json.dumps("id-{}".format(random.randint(0, 3)))


def rand_threshold():
    kind = random.random()
    if kind < 0.45:
        return repr(round(random.uniform(-0.5, 1.5), random.choice([1, 2, 4])))
    if kind < 0.55:
        return random.choice(["true", "false"])
    if kind < 0.62:
        return random.choice(["NaN", "Infinity", "-Infinity"])
    if kind < 0.70:
        return json.dumps(random.choice(["abc", "", "0.5"]))
    if kind < 0.78:
        return json.dumps([random.randint(0, 2), True])
    if kind < 0.86:
        return json.dumps({"a": random.randint(0, 3)})
    return random.choice(["null", "0", "1", "1e16", "12345678901234567890"])


def rand_max_keep():
    kind = random.random()
    if kind < 0.45:
        return str(random.randint(0, 6))
    if kind < 0.60:
        return str(-random.randint(1, 6))  # negative slice
    if kind < 0.70:
        return random.choice(["true", "false"])
    if kind < 0.78:
        return "null"
    if kind < 0.86:
        return random.choice(["1e16", "12345678901234567890", "-12345678901234567890"])
    if kind < 0.93:
        return random.choice(["1.5", "0.5"])  # float -> oracle TypeError even when empty
    return random.choice(['"3"', "[1]", '{"a":1}'])  # string/list/dict -> TypeError


def rand_task_type():
    kind = random.random()
    if kind < 0.70:
        return json.dumps(random.choice(["code-gen", "research", "debug"]))
    if kind < 0.80:
        return json.dumps(random.choice(["nonsense", "", "CODE-GEN", "Research"]))
    if kind < 0.90:
        return "null"
    if kind < 0.95:
        return str(random.randint(0, 5))
    return random.choice(["[\"a\"]", '{"a": 1}', "true"])


def rand_batch():
    n = random.randint(0, 6)
    thoughts = []
    for _ in range(n):
        metrics = {}
        for key in random.sample(
            ["risk_inverted", "simplicity", "diagnostic_cost", "likelihood", "uniqueness", "evidence_fit"],
            random.randint(0, 6),
        ):
            metrics[key] = rand_metric()
        metrics_json = ", ".join('"{}": {}'.format(k, v) for k, v in metrics.items())
        thought_parts = []
        if random.random() >= 0.08:
            thought_parts.append('"id": ' + rand_id())
        if random.random() >= 0.06:
            thought_parts.append('"content": ' + rand_content())
        thought_parts.append('"metrics": {' + metrics_json + '}')
        thoughts.append("{" + ", ".join(thought_parts) + "}")

    # Duplicate pattern: repeat one thought verbatim, or with a different id.
    if n >= 2 and random.random() < 0.35:
        src = thoughts[random.randrange(n)]
        if '"id": ' in src and random.random() < 0.5:
            head = src.split('"id": ')[1].split(",")[0]
            thoughts.append(src.replace(head, '"dup"', 1))
        else:
            thoughts.append(src)  # identical, id included

    parts = []
    if random.random() < 0.85:
        parts.append('"task_type": ' + rand_task_type())
    parts.append('"thoughts": [' + ", ".join(thoughts) + "]")
    if random.random() < 0.55:
        parts.append('"prune_threshold": ' + rand_threshold())
    if random.random() < 0.55:
        parts.append('"max_keep": ' + rand_max_keep())
    return "{" + ", ".join(parts) + "}"


def rand_duplicate_key_batch():
    """A batch with a duplicated JSON key — Python keeps the LAST value."""
    first, second = random.choice([("0.1", "0.9"), ("0.9", "0.1")])
    return (
        '{"task_type": "code-gen", "prune_threshold": %s, "prune_threshold": %s, '
        '"thoughts": [{"id": "A", "content": "alpha", "metrics": {"likelihood": 0.9}}]}'
        % (first, second)
    )


def main():
    quick = "--quick" in sys.argv
    total_target = 200 if quick else 2000

    if not os.path.exists(BINARY):
        print("building the release binary ...", file=sys.stderr)
        subprocess.run(["cargo", "build", "--release", "--offline"], cwd=GOOT_DIR, check=True)

    failures = []
    cases = 0

    # 1. The golden inputs, verbatim.
    with open(GOLDEN, "r", encoding="utf-8") as fh:
        golden = json.load(fh)
    for case in golden:
        text = json.dumps(case["input"]) + "\n"
        cases += 1
        check_case(case["name"], text, failures)

    # 2. Randomised batches.
    while cases < total_target:
        cases += 1
        text = rand_batch()
        check_case("rand-{:05d}".format(cases), text, failures)

    # 3. Duplicate-key batches (a handful, they are cheap and sharp).
    for i in range(20):
        cases += 1
        check_case("dupkey-{:02d}".format(i), rand_duplicate_key_batch(), failures)

    print("\n{} cases, {} failures".format(cases, len(failures)))
    if failures:
        for name, why in failures[:10]:
            print("  - {}: {}".format(name, why))
        return 1
    print("parity: {}/{} cases agree (bytes on success, exit-2 on crash)".format(cases, cases))
    return 0


if __name__ == "__main__":
    sys.exit(main())