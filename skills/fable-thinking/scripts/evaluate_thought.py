#!/usr/bin/env python3
"""
Fable Thinking — Thought Evaluation Helper

Reads a batch of thoughts from stdin (JSON) and outputs weighted scores.
Used by the fable-thinking skill for deterministic, fast evaluation without LLM calls.

Input format (stdin):
{
    "task_type": "code-gen" | "research" | "debug",
    "thoughts": [
        {
            "id": "A",
            "content": "Use a decorator to wrap the function with retry logic",
            "metrics": {
                "diagnostic_cost": 0.8,   // 0-1, higher = cheaper to verify
                "likelihood": 0.7,        // estimated match
                "risk_inverted": 0.8,     // 1 - crg_risk
                "simplicity": 0.6,        // fewer changes = higher
                "uniqueness": 0.9,        // different from others
                "evidence_fit": 0.7       // how well it fits known facts
            }
        }
    ],
    "existing_angles": [],  // for uniqueness calculation
    "prune_threshold": 0.15
}

Output (stdout):
{
    "scores": [{"id": "A", "content": "...", "score": 0.82, "keep": true}],
    "selected": ["A", "B"],
    "summary": "Selected 2/4 thoughts (threshold=0.15, max_keep=3)"
}
"""

import json
import sys
from typing import Any


WEIGHTS = {
    "code-gen": {
        "risk_inverted": 0.25,
        "simplicity": 0.25,
        "diagnostic_cost": 0.20,
        "likelihood": 0.20,
        "uniqueness": 0.10,
    },
    "research": {
        "diagnostic_cost": 0.30,  # gap-filling potential
        "likelihood": 0.30,        # source availability
        "uniqueness": 0.25,
        "simplicity": 0.15,        # actionability
    },
    "debug": {
        "diagnostic_cost": 0.30,
        "likelihood": 0.35,
        "evidence_fit": 0.25,
        "simplicity": 0.10,         # impact
    },
}


def score_thought(thought: dict, weights: dict, all_thoughts: list) -> float:
    metrics = thought.get("metrics", {})
    score = 0.0

    for key, weight in weights.items():
        value = metrics.get(key, 0.5)  # default neutral
        score += value * weight

    # Penalize exact duplicates within the batch
    content = thought.get("content", "")
    duplicates = sum(
        1 for t in all_thoughts
        if t.get("content", "") == content and t.get("id") != thought.get("id")
    )
    if duplicates > 0:
        score *= 0.5  # heavy penalty for exact duplicates

    return round(min(max(score, 0.0), 1.0), 4)


def main():
    try:
        raw = sys.stdin.read()
        if not raw.strip():
            print(json.dumps({"error": "Empty input"}))
            sys.exit(1)

        data = json.loads(raw)
    except json.JSONDecodeError as e:
        print(json.dumps({"error": f"Invalid JSON: {e}"}))
        sys.exit(1)

    task_type = data.get("task_type", "debug")
    thoughts = data.get("thoughts", [])
    threshold = data.get("prune_threshold", 0.15)
    max_keep = data.get("max_keep", 3)

    weights = WEIGHTS.get(task_type, WEIGHTS["debug"])

    results = []
    for thought in thoughts:
        score = score_thought(thought, weights, thoughts)
        results.append({
            "id": thought.get("id", "?"),
            "content": thought.get("content", "")[:80],
            "score": score,
            "keep": score >= threshold,
        })

    # Sort by score desc
    results.sort(key=lambda r: r["score"], reverse=True)

    # Select top N above threshold
    kept = [r for r in results if r["keep"]]
    selected_ids = [r["id"] for r in kept[:max_keep]]

    output = {
        "scores": results,
        "selected": selected_ids,
        "summary": f"Selected {len(selected_ids)}/{len(thoughts)} thoughts (threshold={threshold}, max_keep={max_keep})",
    }

    print(json.dumps(output, indent=2))


if __name__ == "__main__":
    main()
