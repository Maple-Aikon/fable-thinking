#!/usr/bin/env python3
"""The golden case list for the thought scorer.

Each case is a payload the ORACLE accepts (the success set) plus, where the
plan documents a number, the expectation to check the produced bytes against.

`expect` is checked by `generate.py` against the oracle's own output, so a
wrong expectation here fails loudly instead of silently becoming the spec.

The error paths are NOT here: they are typed errors on the port's side and get
their own Rust tests.
"""

import json


def _d(obj):
    """Compact JSON, so the payloads below stay readable."""
    return json.dumps(obj, ensure_ascii=False)


CASES = [
    # ---- Group 1 -- the three weight tables ------------------------------
    {
        "name": "code_gen",
        "input": _d({
            "task_type": "code-gen",
            "thoughts": [
                {"id": "A", "content": "alpha", "metrics": {
                    "risk_inverted": 0.8, "simplicity": 0.6, "diagnostic_cost": 0.9,
                    "likelihood": 0.7, "uniqueness": 0.5}},
                {"id": "B", "content": "beta", "metrics": {
                    "risk_inverted": 0.2, "simplicity": 0.4, "diagnostic_cost": 0.3,
                    "likelihood": 0.6, "uniqueness": 0.8}},
            ],
        }),
        "expect": {"scores": [['"A"', 0.72, True], ['"B"', 0.41, True]],
                   "selected": ['"A"', '"B"']},
    },
    {
        "name": "research",
        "input": _d({
            "task_type": "research",
            "thoughts": [
                {"id": "R1", "content": "gamma", "metrics": {
                    "diagnostic_cost": 0.9, "likelihood": 0.8, "uniqueness": 0.7,
                    "simplicity": 0.6}},
                {"id": "R2", "content": "delta", "metrics": {
                    "diagnostic_cost": 0.4, "likelihood": 0.5, "uniqueness": 0.3,
                    "simplicity": 0.2}},
            ],
        }),
        "expect": {"scores": [['"R1"', 0.775, True], ['"R2"', 0.375, True]]},
    },
    {
        "name": "debug",
        "input": _d({
            "task_type": "debug",
            "thoughts": [
                {"id": "D1", "content": "epsilon", "metrics": {
                    "diagnostic_cost": 0.8, "likelihood": 0.7, "evidence_fit": 0.9,
                    "simplicity": 0.6}},
            ],
        }),
        "expect": {"scores": [['"D1"', 0.77, True]],
                   "summary": "Selected 1/1 thoughts (threshold=0.15, max_keep=3)"},
    },

    # ---- Group 2 -- metrics ------------------------------------------------
    {
        "name": "missing_metrics",
        "input": _d({"thoughts": [{"id": "A", "content": "one"},
                                   {"id": "B", "content": "two"}]}),
        "expect": {"scores": [['"A"', 0.5, True], ['"B"', 0.5, True]]},
    },
    {
        "name": "one_metric_missing",
        "input": _d({"task_type": "debug", "thoughts": [
            {"id": "A", "content": "one", "metrics": {"likelihood": 0.9}}]}),
        "expect": {"scores": [['"A"', 0.64, True]]},
    },
    {
        "name": "out_of_range_metric",
        "input": _d({"task_type": "debug", "thoughts": [
            {"id": "A", "content": "one", "metrics": {"diagnostic_cost": 1.5}}]}),
        "expect": {"scores": [['"A"', 0.8, True]]},
    },
    {
        "name": "negative_metric",
        "input": _d({"task_type": "debug", "thoughts": [
            {"id": "A", "content": "one", "metrics": {"diagnostic_cost": -1}}]}),
        "expect": {"scores": [['"A"', 0.05, False]]},
    },
    {
        "name": "clamped_to_zero",
        "input": _d({"task_type": "debug", "thoughts": [
            {"id": "A", "content": "one", "metrics": {"likelihood": -1}}]}),
        "expect": {"scores": [['"A"', 0.0, False]]},
    },
    {
        "name": "clamped_to_one",
        "input": _d({"task_type": "code-gen", "thoughts": [
            {"id": "A", "content": "one", "metrics": {
                "risk_inverted": 1.5, "simplicity": 1.5, "diagnostic_cost": 1.5,
                "likelihood": 1.5, "uniqueness": 1.5}}]}),
        "expect": {"scores": [['"A"', 1.0, True]]},
    },
    {
        "name": "missing_metric_defaults",
        "input": _d({"task_type": "debug", "thoughts": [
            {"id": "A", "content": "one", "metrics": {"risk_inverted": 0.1}}]}),
        "expect": {"scores": [['"A"', 0.5, True]]},
    },
    {
        "name": "empty_metrics_object",
        "input": _d({"task_type": "debug", "thoughts": [
            {"id": "A", "content": "one", "metrics": {}}]}),
        "expect": {"scores": [['"A"', 0.5, True]]},
    },
    {
        "name": "metric_bool_true",
        "input": _d({"task_type": "debug", "thoughts": [
            {"id": "A", "content": "one", "metrics": {"diagnostic_cost": True}}]}),
        "expect": {"scores": [['"A"', 0.65, True]]},
    },
    {
        "name": "metric_bool_false",
        "input": _d({"task_type": "debug", "thoughts": [
            {"id": "A", "content": "one", "metrics": {"diagnostic_cost": False}}]}),
        "expect": {"scores": [['"A"', 0.35, True]]},
    },
    {
        "name": "metric_bool_in_code_gen",
        "input": _d({"task_type": "code-gen", "thoughts": [
            {"id": "A", "content": "one", "metrics": {
                "risk_inverted": True, "simplicity": True}}]}),
        "expect": {"scores": [['"A"', 0.75, True]]},
    },

    # ---- Group 3 -- the duplicate rule ------------------------------------
    {
        "name": "duplicate_penalty",
        "input": _d({"thoughts": [{"id": "A", "content": "same"},
                                   {"id": "B", "content": "same"}]}),
        "expect": {"scores": [['"A"', 0.25, True], ['"B"', 0.25, True]]},
    },
    {
        "name": "same_id_same_content",
        "input": _d({"thoughts": [{"id": "A", "content": "same"},
                                   {"id": "A", "content": "same"}]}),
        "expect": {"scores": [['"A"', 0.5, True], ['"A"', 0.5, True]]},
    },
    {
        "name": "three_way_duplicate",
        "input": _d({"thoughts": [{"id": "A", "content": "same"},
                                   {"id": "B", "content": "same"},
                                   {"id": "C", "content": "same"}]}),
        "expect": {"scores": [['"A"', 0.25, True], ['"B"', 0.25, True], ['"C"', 0.25, True]]},
    },
    {
        "name": "id_absent_vs_question_mark",
        "input": _d({"thoughts": [{"content": "same"},
                                   {"id": "?", "content": "same"}]}),
        "expect": {"scores": [['"?"', 0.25, True], ['"?"', 0.25, True]]},
    },
    {
        "name": "id_absent_vs_null",
        "input": _d({"thoughts": [{"content": "same"},
                                   {"id": None, "content": "same"}]}),
        "expect": {"scores": [['"?"', 0.5, True], ["null", 0.5, True]]},
    },
    {
        "name": "id_bool_true_vs_int_one",
        "input": _d({"thoughts": [{"id": True, "content": "same"},
                                   {"id": 1, "content": "same"}]}),
        "expect": {"scores": [["true", 0.5, True], ["1", 0.5, True]]},
    },
    {
        "name": "id_bool_false_vs_int_zero",
        "input": _d({"thoughts": [{"id": False, "content": "same"},
                                   {"id": 0, "content": "same"}]}),
        "expect": {"scores": [["false", 0.5, True], ["0", 0.5, True]]},
    },
    {
        "name": "id_int_vs_float",
        "input": _d({"thoughts": [{"id": 7, "content": "same"},
                                   {"id": 7.0, "content": "same"}]}),
        "expect": {"scores": [["7", 0.5, True], ["7.0", 0.5, True]]},
    },
    {
        "name": "id_int_vs_string",
        "input": _d({"thoughts": [{"id": 7, "content": "same"},
                                   {"id": "7", "content": "same"}]}),
        "expect": {"scores": [["7", 0.25, True], ['"7"', 0.25, True]]},
    },
    {
        "name": "id_big_int",
        "input": _d({"thoughts": [{"id": 12345678901234567890, "content": "one"}]}),
        "expect": {"scores": [["12345678901234567890", 0.5, True]],
                   "selected": ["12345678901234567890"]},
    },

    # ---- Group 4 -- the echoed id shape -----------------------------------
    {
        "name": "id_int",
        "input": _d({"thoughts": [{"id": 7, "content": "one"}]}),
        "expect": {"scores": [["7", 0.5, True]], "selected": ["7"]},
    },
    {
        "name": "id_null",
        "input": _d({"thoughts": [{"id": None, "content": "one"}]}),
        "expect": {"scores": [["null", 0.5, True]], "selected": ["null"]},
    },
    {
        "name": "id_bool",
        "input": _d({"thoughts": [{"id": True, "content": "one"}]}),
        "expect": {"scores": [["true", 0.5, True]], "selected": ["true"]},
    },
    {
        "name": "id_missing",
        "input": _d({"thoughts": [{"content": "one"}]}),
        "expect": {"scores": [['"?"', 0.5, True]], "selected": ['"?"']},
    },
    {
        "name": "id_container",
        "input": _d({"thoughts": [{"id": {"a": 1}, "content": "one"}]}),
        "expect": {"scores": [['{"a": 1}', 0.5, True]], "selected": ['{"a": 1}']},
    },

    # ---- Group 5 -- threshold, max_keep, sorting --------------------------
    {
        "name": "threshold_boundary",
        "input": _d({"prune_threshold": 0.15, "thoughts": [
            {"id": "A", "content": "one", "metrics": {"diagnostic_cost": -1}}]}),
        "expect": {"scores": [['"A"', 0.05, False]]},
    },
    {
        "name": "threshold_below",
        "input": _d({"prune_threshold": 0.06, "thoughts": [
            {"id": "A", "content": "one", "metrics": {"diagnostic_cost": -1}}]}),
        "expect": {"scores": [['"A"', 0.05, False]]},
    },
    {
        "name": "threshold_bool_true",
        "input": _d({"prune_threshold": True, "thoughts": [
            {"id": "A", "content": "one"}]}),
        "expect": {"scores": [['"A"', 0.5, False]],
                   "summary": "Selected 0/1 thoughts (threshold=True, max_keep=3)"},
    },
    {
        "name": "threshold_bool_false",
        "input": _d({"prune_threshold": False, "thoughts": [
            {"id": "A", "content": "one"}]}),
        "expect": {"scores": [['"A"', 0.5, True]],
                   "summary": "Selected 1/1 thoughts (threshold=False, max_keep=3)"},
    },
    {
        "name": "threshold_null_empty_batch",
        "input": _d({"prune_threshold": None, "thoughts": []}),
        "expect": {"scores": [], "selected": [],
                   "summary": "Selected 0/0 thoughts (threshold=None, max_keep=3)"},
    },
    {
        "name": "threshold_int_versus_float",
        "input": _d({"prune_threshold": 1, "thoughts": []}),
        "expect": {"summary": "Selected 0/0 thoughts (threshold=1, max_keep=3)"},
    },
    {
        "name": "threshold_float_versus_int",
        "input": _d({"prune_threshold": 1.0, "thoughts": []}),
        "expect": {"summary": "Selected 0/0 thoughts (threshold=1.0, max_keep=3)"},
    },
    {
        "name": "threshold_exponent_lexeme",
        "input": _d({"prune_threshold": 1E5, "thoughts": []}),
        "expect": {"summary": "Selected 0/0 thoughts (threshold=100000.0, max_keep=3)"},
    },
    {
        "name": "threshold_exponent_lexeme_low",
        "input": _d({"prune_threshold": 1e-05, "thoughts": []}),
        "expect": {"summary": "Selected 0/0 thoughts (threshold=1e-05, max_keep=3)"},
    },
    {
        "name": "max_keep_truncation",
        "input": _d({"max_keep": 2, "thoughts": [
            {"id": "A", "content": "a"}, {"id": "B", "content": "b"},
            {"id": "C", "content": "c"}, {"id": "D", "content": "d"},
            {"id": "E", "content": "e"}]}),
        "expect": {"selected": ['"A"', '"B"']},
    },
    {
        "name": "max_keep_zero",
        "input": _d({"max_keep": 0, "thoughts": [
            {"id": "A", "content": "a"}, {"id": "B", "content": "b"}]}),
        "expect": {"scores": [['"A"', 0.5, True], ['"B"', 0.5, True]], "selected": []},
    },
    {
        "name": "max_keep_null",
        "input": _d({"max_keep": None, "thoughts": [
            {"id": "A", "content": "a"}, {"id": "B", "content": "b"}]}),
        "expect": {"selected": ['"A"', '"B"'],
                   "summary": "Selected 2/2 thoughts (threshold=0.15, max_keep=None)"},
    },
    {
        "name": "max_keep_bool_true",
        "input": _d({"max_keep": True, "thoughts": [
            {"id": "A", "content": "a"}, {"id": "B", "content": "b"}]}),
        "expect": {"selected": ['"A"'],
                   "summary": "Selected 1/2 thoughts (threshold=0.15, max_keep=True)"},
    },
    {
        "name": "max_keep_bool_false",
        "input": _d({"max_keep": False, "thoughts": [
            {"id": "A", "content": "a"}, {"id": "B", "content": "b"}]}),
        "expect": {"selected": [],
                   "summary": "Selected 0/2 thoughts (threshold=0.15, max_keep=False)"},
    },
    {
        "name": "unknown_task_type",
        "input": _d({"task_type": "nonsense", "thoughts": [
            {"id": "A", "content": "one"}]}),
        "expect": {"scores": [['"A"', 0.5, True]]},
    },
    {
        "name": "missing_task_type",
        "input": _d({"thoughts": [{"id": "A", "content": "one"}]}),
        "expect": {"scores": [['"A"', 0.5, True]]},
    },
    {
        "name": "task_type_null",
        "input": _d({"task_type": None, "thoughts": [{"id": "A", "content": "one"}]}),
        "expect": {"scores": [['"A"', 0.5, True]]},
    },
    {
        "name": "stable_sort_ties",
        "input": _d({"thoughts": [{"id": "A", "content": "a"}, {"id": "B", "content": "b"},
                                   {"id": "C", "content": "c"}]}),
        "expect": {"scores": [['"A"', 0.5, True], ['"B"', 0.5, True], ['"C"', 0.5, True]],
                   "selected": ['"A"', '"B"', '"C"']},
    },

    # ---- Group 6 -- content and structure ---------------------------------
    {
        "name": "content_truncation",
        "input": _d({"thoughts": [{"id": "A", "content": "x" * 120}]}),
        "expect": {"scores": [['"A"', 0.5, True]]},
    },
    {
        "name": "content_unicode_truncation",
        "input": _d({"thoughts": [{"id": "A", "content": "é" * 100}]}),
        "expect": {"scores": [['"A"', 0.5, True]]},
    },
    {
        "name": "missing_content",
        "input": _d({"thoughts": [{"id": "A"}]}),
        "expect": {"scores": [['"A"', 0.5, True]]},
    },
    {
        "name": "empty_thoughts",
        "input": _d({"thoughts": []}),
        "expect": {"scores": [], "selected": [],
                   "summary": "Selected 0/0 thoughts (threshold=0.15, max_keep=3)"},
    },
    {
        "name": "existing_angles_ignored",
        "input": _d({"existing_angles": ["x", "y"], "thoughts": [
            {"id": "A", "content": "one"}]}),
        "expect": {"scores": [['"A"', 0.5, True]]},
    },
    {
        "name": "extra_unknown_keys",
        "input": _d({"unknown_top": 1, "thoughts": [
            {"id": "A", "content": "one", "unknown_row": 2}]}),
        "expect": {"scores": [['"A"', 0.5, True]]},
    },

    # ---- Group 7 -- the byte-level contract --------------------------------
    {
        "name": "layout_indent_two",
        "input": _d({"thoughts": [{"id": "A", "content": "one"}]}),
        "expect": {"scores": [['"A"', 0.5, True]]},
    },
    {
        "name": "ensure_ascii_bmp",
        "input": _d({"thoughts": [{"id": "A", "content": "é中"}]}),
        "expect": {"scores": [['"A"', 0.5, True]]},
    },
    {
        "name": "ensure_ascii_astral",
        "input": _d({"thoughts": [{"id": "A", "content": "😀"}]}),
        "expect": {"scores": [['"A"', 0.5, True]]},
    },
    {
        "name": "float_lexeme_one_point_zero",
        "input": _d({"prune_threshold": 1.0, "thoughts": []}),
        "expect": {"summary": "Selected 0/0 thoughts (threshold=1.0, max_keep=3)"},
    },
    {
        "name": "float_lexeme_exponent_high",
        "input": _d({"prune_threshold": 1e16, "thoughts": []}),
        "expect": {"summary": "Selected 0/0 thoughts (threshold=1e+16, max_keep=3)"},
    },
    {
        "name": "float_lexeme_exponent_low",
        "input": _d({"prune_threshold": 1e-05, "thoughts": []}),
        "expect": {"summary": "Selected 0/0 thoughts (threshold=1e-05, max_keep=3)"},
    },
    {
        "name": "float_lexeme_whole",
        "input": _d({"prune_threshold": 1e5, "thoughts": []}),
        "expect": {"summary": "Selected 0/0 thoughts (threshold=100000.0, max_keep=3)"},
    },
    {
        "name": "float_lexeme_negative_zero",
        "input": _d({"prune_threshold": -0.0, "thoughts": []}),
        "expect": {"summary": "Selected 0/0 thoughts (threshold=-0.0, max_keep=3)"},
    },
    {
        "name": "max_keep_negative_slice",
        "input": _d({"max_keep": -1, "thoughts": [
            {"id": "A", "content": "a"}, {"id": "B", "content": "b"},
            {"id": "C", "content": "c"}, {"id": "D", "content": "d"}]}),
        "expect": {"selected": ['"A"', '"B"', '"C"'],
                   "summary": "Selected 3/4 thoughts (threshold=0.15, max_keep=-1)"},
    },
    {
        "name": "max_keep_negative_slice_two",
        "input": _d({"max_keep": -2, "thoughts": [
            {"id": "A", "content": "a"}, {"id": "B", "content": "b"},
            {"id": "C", "content": "c"}, {"id": "D", "content": "d"}]}),
        "expect": {"selected": ['"A"', '"B"'],
                   "summary": "Selected 2/4 thoughts (threshold=0.15, max_keep=-2)"},
    },
    {
        "name": "max_keep_negative_slice_ten",
        "input": _d({"max_keep": -10, "thoughts": [
            {"id": "A", "content": "a"}, {"id": "B", "content": "b"},
            {"id": "C", "content": "c"}, {"id": "D", "content": "d"}]}),
        "expect": {"selected": [],
                   "summary": "Selected 0/4 thoughts (threshold=0.15, max_keep=-10)"},
    },
    {
        "name": "max_keep_big_int",
        "input": _d({"max_keep": 12345678901234567890, "thoughts": [
            {"id": "A", "content": "a"}, {"id": "B", "content": "b"}]}),
        "expect": {"selected": ['"A"', '"B"'],
                   "summary": "Selected 2/2 thoughts (threshold=0.15, max_keep=12345678901234567890)"},
    },
    {
        "name": "metric_infinity",
        "input": _d({"task_type": "debug", "thoughts": [
            {"id": "A", "content": "one", "metrics": {"diagnostic_cost": float("inf")}}]}),
        "expect": {"scores": [['"A"', 1.0, True]]},
    },
    {
        "name": "metric_neg_infinity",
        "input": _d({"task_type": "debug", "thoughts": [
            {"id": "A", "content": "one", "metrics": {"diagnostic_cost": float("-inf")}}]}),
        "expect": {"scores": [['"A"', 0.0, False]]},
    },
    {
        "name": "metric_nan",
        "input": _d({"task_type": "debug", "thoughts": [
            {"id": "A", "content": "one", "metrics": {"diagnostic_cost": float("nan")}}]}),
        "expect": {"scores": [['"A"', "NaN", False]]},
    },
    {
        "name": "threshold_nan",
        "input": _d({"prune_threshold": float("nan"), "thoughts": [
            {"id": "A", "content": "one"}]}),
        "expect": {"scores": [['"A"', 0.5, False]],
                   "summary": "Selected 0/1 thoughts (threshold=nan, max_keep=3)"},
    },
    {
        "name": "id_nan",
        "input": _d({"thoughts": [{"id": float("nan"), "content": "one"}]}),
        "expect": {"scores": [["NaN", 0.25, True]], "selected": ["NaN"]},
    },
    {
        "name": "content_is_array",
        "input": _d({"thoughts": [{"id": "A", "content": [1, 2, 3]}]}),
        "expect": {"scores": [['"A"', 0.5, True]]},
    },
    {
        "name": "content_array_truncation",
        "input": _d({"thoughts": [{"id": "A", "content": list(range(85))}]}),
        "expect": {"scores": [['"A"', 0.5, True]]},
    },
    {
        "name": "content_array_duplicate",
        "input": _d({"thoughts": [{"id": "A", "content": [1, 2, 3]},
                                   {"id": "B", "content": [1, 2, 3]}]}),
        "expect": {"scores": [['"A"', 0.25, True], ['"B"', 0.25, True]]},
    },
    {
        "name": "thoughts_empty_object",
        "input": _d({"thoughts": {}}),
        "expect": {"scores": [], "selected": [],
                   "summary": "Selected 0/0 thoughts (threshold=0.15, max_keep=3)"},
    },
    {
        "name": "thoughts_empty_string",
        "input": _d({"thoughts": ""}),
        "expect": {"scores": [], "selected": [],
                   "summary": "Selected 0/0 thoughts (threshold=0.15, max_keep=3)"},
    },
    {
        "name": "threshold_string_empty_batch",
        "input": _d({"prune_threshold": "abc", "thoughts": []}),
        "expect": {"summary": "Selected 0/0 thoughts (threshold=abc, max_keep=3)"},
    },
    {
        "name": "threshold_list_empty_batch",
        "input": _d({"prune_threshold": [1, True], "thoughts": []}),
        "expect": {"summary": "Selected 0/0 thoughts (threshold=[1, True], max_keep=3)"},
    },
    {
        "name": "threshold_dict_empty_batch",
        "input": _d({"prune_threshold": {"a": 1}, "thoughts": []}),
        "expect": {"summary": "Selected 0/0 thoughts (threshold={'a': 1}, max_keep=3)"},
    },
    {
        "name": "duplicate_json_key_top_level",
        "input": '{"prune_threshold": 0.1, "prune_threshold": 0.9, "thoughts": []}',
        "expect": {"summary": "Selected 0/0 thoughts (threshold=0.9, max_keep=3)"},
    },
    {
        "name": "duplicate_json_key_in_metrics",
        "input": ('{"task_type": "debug", "thoughts": [{"id": "A", "content": "one", '
                  '"metrics": {"diagnostic_cost": 0.1, "diagnostic_cost": 0.9}}]}'),
        "expect": {"scores": [['"A"', 0.62, True]]},
    },
    {
        "name": "duplicate_json_key_in_thought",
        "input": '{"thoughts": [{"id": "A", "content": "first", "content": "second"}]}',
        "expect": {"scores": [['"A"', 0.5, True]]},
    },
    {
        "name": "id_object_key_order",
        "input": _d({"thoughts": [{"id": {"a": 1, "b": 2}, "content": "same"},
                                   {"id": {"b": 2, "a": 1}, "content": "same"}]}),
        "expect": {"scores": [['{"a": 1, "b": 2}', 0.5, True],
                              ['{"b": 2, "a": 1}', 0.5, True]]},
    },
    {
        "name": "id_list_order",
        "input": _d({"thoughts": [{"id": [1, 2], "content": "same"},
                                   {"id": [2, 1], "content": "same"}]}),
        "expect": {"scores": [["[1, 2]", 0.25, True], ["[2, 1]", 0.25, True]]},
    },
    {
        "name": "keep_uses_rounded_score",
        "input": _d({"prune_threshold": 0.45, "task_type": "debug", "thoughts": [
            {"id": "A", "content": "one", "metrics": {"diagnostic_cost": 0.33333333}}]}),
        "expect": {"scores": [['"A"', 0.45, True]]},
    },
    {
        "name": "duplicate_uses_untruncated_content",
        "input": _d({"thoughts": [
            {"id": "A", "content": "x" * 80 + "one"},
            {"id": "B", "content": "x" * 80 + "two"}]}),
        "expect": {"scores": [['"A"', 0.5, True], ['"B"', 0.5, True]]},
    },
    {
        "name": "duplicate_missing_vs_empty_content",
        "input": _d({"thoughts": [{"id": "A"}, {"id": "B", "content": ""}]}),
        "expect": {"scores": [['"A"', 0.25, True], ['"B"', 0.25, True]]},
    },
    {
        "name": "nan_sorts_last",
        "input": _d({"task_type": "debug", "thoughts": [
            {"id": "A", "content": "a", "metrics": {"diagnostic_cost": 0.33333333}},
            {"id": "B", "content": "b", "metrics": {"diagnostic_cost": float("nan")}},
            {"id": "C", "content": "c", "metrics": {"diagnostic_cost": 0.2}}]}),
        "expect": {"scores": [['"A"', 0.45, True], ['"B"', "NaN", False],
                              ['"C"', 0.41, True]]},
    },
]
