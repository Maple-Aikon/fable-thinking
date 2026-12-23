//! The deterministic BFS thought scorer.
//!
//! Ported from `skills/fable-thinking/scripts/evaluate_thought.py` so the
//! skill ships one scorer instead of a Python file the binary cannot call.
//! The arithmetic is deliberately identical: same three weight tables, same
//! neutral 0.5 for a missing metric, same x0.5 penalty for an exact
//! duplicate, same clamp, same four-decimal rounding, same sort, same
//! 80-element truncation.
//!
//! The *values* the oracle echoes back -- ids, the threshold, `max_keep` --
//! keep their **Python type**, because the oracle's bytes are the contract:
//! Python's `json.dumps` prints the type it parsed, and the oracle's
//! duplicate rule compares with Python's `!=`.

use crate::json::{is_integer_token, python_repr_f64};

/// The metric a task type weights. The name is the key used in `metrics`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Metric {
    RiskInverted,
    Simplicity,
    DiagnosticCost,
    Likelihood,
    Uniqueness,
    EvidenceFit,
}

impl Metric {
    pub fn key(self) -> &'static str {
        match self {
            Metric::RiskInverted => "risk_inverted",
            Metric::Simplicity => "simplicity",
            Metric::DiagnosticCost => "diagnostic_cost",
            Metric::Likelihood => "likelihood",
            Metric::Uniqueness => "uniqueness",
            Metric::EvidenceFit => "evidence_fit",
        }
    }

    pub fn from_key(key: &str) -> Option<Metric> {
        match key {
            "risk_inverted" => Some(Metric::RiskInverted),
            "simplicity" => Some(Metric::Simplicity),
            "diagnostic_cost" => Some(Metric::DiagnosticCost),
            "likelihood" => Some(Metric::Likelihood),
            "uniqueness" => Some(Metric::Uniqueness),
            "evidence_fit" => Some(Metric::EvidenceFit),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TaskType {
    CodeGen,
    Research,
    Debug,
}

impl TaskType {
    /// Unknown, missing and null all land on Debug -- the oracle's fallback.
    /// A list or an object is REJECTED by the caller, not folded into
    /// Debug: the oracle raises TypeError on an unhashable key.
    pub fn from_key(key: &str) -> TaskType {
        match key {
            "code-gen" => TaskType::CodeGen,
            "research" => TaskType::Research,
            _ => TaskType::Debug,
        }
    }

    /// The weights for this task type, in the oracle's iteration order.
    pub fn weights(self) -> &'static [(Metric, f64)] {
        match self {
            TaskType::CodeGen => &[
                (Metric::RiskInverted, 0.25),
                (Metric::Simplicity, 0.25),
                (Metric::DiagnosticCost, 0.20),
                (Metric::Likelihood, 0.20),
                (Metric::Uniqueness, 0.10),
            ],
            TaskType::Research => &[
                (Metric::DiagnosticCost, 0.30),
                (Metric::Likelihood, 0.30),
                (Metric::Uniqueness, 0.25),
                (Metric::Simplicity, 0.15),
            ],
            TaskType::Debug => &[
                (Metric::DiagnosticCost, 0.30),
                (Metric::Likelihood, 0.35),
                (Metric::EvidenceFit, 0.25),
                (Metric::Simplicity, 0.10),
            ],
        }
    }
}

/// A metric value that the oracle accepts.
///
/// The oracle is Python: `metrics.get(key, 0.5)` then `value * weight`. A
/// bool is an `int` subclass in Python, so `True` multiplies as `1` and
/// `False` as `0` -- the oracle succeeds on a bool metric (measured:
/// `diagnostic_cost: true` gives score `0.65`, `false` gives `0.35`).
///
/// A string, `null` or a list metric is a TypeError in the oracle; that check
/// happens in the CLI layer, before a `Thought` is ever built.
///
/// `NaN` and `Infinity` are accepted: `Infinity` scores `1.0`, `-Infinity`
/// scores `0.0`, `NaN` scores `NaN`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MetricValue {
    Num(f64),
    Bool(bool),
}

impl MetricValue {
    /// The value the arithmetic sees. `true` -> 1, `false` -> 0.
    pub fn as_number(self) -> f64 {
        match self {
            MetricValue::Num(n) => n,
            MetricValue::Bool(b) => if b { 1.0 } else { 0.0 },
        }
    }
}

/// A thought's content, in the two shapes the oracle accepts.
#[derive(Clone, Debug, PartialEq)]
pub enum Content {
    /// A string, truncated to `CONTENT_CHARS` code points.
    Text(String),
    /// A JSON array, truncated to `CONTENT_CHARS` elements.
    Items(Vec<Id>),
}

impl Content {
    /// The value this content carries as a `Json`.
    ///
    /// A string stays a string; an array stays an array (the oracle echoes
    /// `[1, 2, 3]`, not `"[1, 2, 3]"`).
    pub fn to_json(&self) -> crate::json::Json {
        use crate::json::Json;
        match self {
            Content::Text(text) => Json::Str(text.clone()),
            Content::Items(items) => Json::Arr(items.iter().map(|i| i.to_json()).collect()),
        }
    }
}

/// A thought id that is not necessarily a string.
///
/// The oracle echoes `thought.get("id", "?")` verbatim into both
/// `scores[].id` and `selected[]`, so `null` prints as `null`, `7` prints
/// as `7` and `true` prints as `true`. A Rust `String` cannot do that.
///
/// The comparison is `python_eq`, hand-written -- Python's `!=` on the
/// **parsed** values, not Rust's `PartialEq`. See `python_eq`.
#[derive(Clone, Debug)]
pub enum Id {
    /// no `"id"` key at all -- prints `"?"`, compares as Python `None`
    Absent,
    /// `"id": null` -- prints `null`, compares as Python `None`
    Null,
    Bool(bool),
    /// an integer literal that fits in `i64` -- prints in decimal
    Int(i64),
    /// an integer literal too large for `i64` -- keeps the exact digits.
    ///
    /// **Why a string and not `f64`:** `12345678901234567890` does not fit in
    /// `i64`, and through `f64` it becomes `12345678901234567168` -- the
    /// digits are lost. The exact digits must survive as text.
    ///
    /// **Why not `i128`:** Python ints are **unbounded** -- `10**100` is a
    /// legal Python int and a legal JSON number. A string covers every case
    /// with no new variant on the number enum.
    BigInt(String),
    /// a float literal -- prints with Python's `repr` rules
    Float(f64),
    Str(String),
    /// nested JSON -- Python compares lists element-wise, order matters
    Arr(Vec<Id>),
    /// nested JSON -- Python compares dicts by CONTENT, order does NOT matter
    Obj(Vec<(String, Id)>),
}

impl PartialEq for Id {
    /// Rust's `==` on an id is Python's `==` on the parsed JSON value.
    ///
    /// The derived structural equality would be WRONG: Python compares
    /// `Absent`/`Null` as the same `None`, a bool as `0`/`1`, an int as an
    /// equal float, and a dict by content rather than by key order.
    fn eq(&self, other: &Self) -> bool {
        self.python_eq(other)
    }
}

impl Id {
    /// The id an arbitrary JSON value carries.
    ///
    /// This is the associated form of the free `id_from_json`; the
    /// parser layer calls it as `Id::from_json`.
    pub fn from_json(value: &crate::json::Json) -> Id {
        id_from_json(value)
    }

    /// Python's `==` on the parsed JSON values.
    ///
    /// `Absent` and `Null` are both Python's `None` => equal. A bool equals
    /// `0`/`1` and the float `0.0`/`1.0` => equal. An int equals a float
    /// with the same exact value => equal (and *only* when exact: Python
    /// compares `12345678901234567890` and its `f64` image by value, and
    /// they differ). A dict compares by content, not by key order. A list
    /// compares by order.
    ///
    /// A big int is compared **exactly**: `12345678901234567890` vs its
    /// `f64` image `12345678901234567168.0` are different, so the pair is
    /// penalised.
    pub fn python_eq(&self, other: &Id) -> bool {
        match (self, other) {
            // Both are Python's `None`.
            (Id::Absent, Id::Null) | (Id::Null, Id::Absent) => true,
            (Id::Absent, Id::Absent) | (Id::Null, Id::Null) => true,
            (Id::Bool(a), Id::Bool(b)) => a == b,
            (Id::Int(a), Id::Int(b)) => a == b,
            (Id::BigInt(a), Id::BigInt(b)) => a == b,
            (Id::Str(a), Id::Str(b)) => a == b,
            (Id::Float(a), Id::Float(b)) => a == b,
            // A bool is an int subclass in Python: True == 1, False == 0.
            (Id::Bool(a), Id::Int(b)) | (Id::Int(b), Id::Bool(a)) => {
                let n = if *a { 1 } else { 0 };
                n == *b
            }
            (Id::Bool(a), Id::Float(b)) | (Id::Float(b), Id::Bool(a)) => {
                let n = if *a { 1.0 } else { 0.0 };
                n == *b
            }
            // An int equals a float only when the value is exactly equal.
            (Id::Int(a), Id::Float(b)) | (Id::Float(b), Id::Int(a)) => {
                *a as f64 == *b
            }
            // A big int equals a float only when the float holds EXACTLY
            // that integer. Python compares int and float by exact value,
            // so `12345678901234567890 == 12345678901234567168.0` is False
            // -- the f64 image of the big int is a different integer.
            (Id::BigInt(a), Id::Float(b)) | (Id::Float(b), Id::BigInt(a)) => {
                if !b.is_finite() || b.fract() != 0.0 {
                    return false;
                }
                // `{:?}` on an f64 that is integral prints the exact decimal
                // expansion of the binary value, which is what Python's
                // exact int/float comparison tests against.
                format!("{:?}", b) == *a
            }
            (Id::Arr(a), Id::Arr(b)) => {
                a.len() == b.len() && a.iter().zip(b.iter()).all(|(x, y)| x.python_eq(y))
            }
            // Python dicts compare by content: key order does not matter.
            (Id::Obj(a), Id::Obj(b)) => {
                if a.len() != b.len() {
                    return false;
                }
                a.iter().all(|(k, v)| match b.iter().find(|(k2, _)| k2 == k) {
                    Some((_, v2)) => v.python_eq(v2),
                    None => false,
                })
            }
            _ => false,
        }
    }

    /// The value this id carries as a `Json`, with its **type intact**.
    ///
    /// The oracle echoes `thought.get("id", "?")` verbatim, so the id's
    /// JSON kind is part of the contract: `7` prints as `7`, `null` as
    /// `null`, `true` as `true`.
    pub fn to_json(&self) -> crate::json::Json {
        use crate::json::Json;
        match self {
            // Absent prints `"?"` -- the oracle's default.
            Id::Absent => Json::Str("?".to_string()),
            Id::Null => Json::Null,
            Id::Bool(b) => Json::Bool(*b),
            // An int keeps its exact digits: the raw token carries them.
            Id::Int(n) => Json::num_with_token(*n as f64, &n.to_string()),
            Id::BigInt(digits) => {
                let value = digits.parse::<f64>().unwrap_or(f64::NAN);
                Json::num_with_token(value, digits)
            }
            // A float prints with Python's repr rules.
            Id::Float(x) => Json::num_with_token(*x, &python_repr_f64(*x)),
            Id::Str(s) => Json::Str(s.clone()),
            Id::Arr(items) => Json::Arr(items.iter().map(|i| i.to_json()).collect()),
            Id::Obj(fields) => Json::Obj(
                fields
                    .iter()
                    .map(|(k, v)| (k.clone(), v.to_json()))
                    .collect(),
            ),
        }
    }

    /// The bytes the oracle prints for this id, as a JSON fragment.
    ///
    /// `Absent` prints `"?"` (the oracle's default), `Null` prints `null`,
    /// `Int(7)` prints `7`, `Float(7.0)` prints `7.0`.
    pub fn to_json_fragment(&self) -> String {
        match self {
            Id::Absent => "\"?\"".to_string(),
            Id::Null => "null".to_string(),
            Id::Bool(b) => if *b { "true" } else { "false" }.to_string(),
            Id::Int(n) => n.to_string(),
            Id::BigInt(digits) => digits.clone(),
            Id::Float(x) => python_repr_f64(*x),
            Id::Str(s) => crate::json::Json::Str(s.clone()).to_python_string(),
            Id::Arr(items) => {
                let parts: Vec<String> = items.iter().map(|i| i.to_json_fragment()).collect();
                format!("[{}]", parts.join(", "))
            }
            Id::Obj(fields) => {
                let parts: Vec<String> = fields
                    .iter()
                    .map(|(k, v)| {
                        format!(
                            "{}: {}",
                            crate::json::Json::Str(k.clone()).to_python_string(),
                            v.to_json_fragment()
                        )
                    })
                    .collect();
                format!("{{{}}}", parts.join(", "))
            }
        }
    }
}

/// One thought to score.
#[derive(Clone, Debug)]
pub struct Thought {
    /// The id as it appeared in the JSON -- it may be a string, a number,
    /// a bool, null, a list, an object, or absent. `Id` keeps the JSON kind
    /// so the value can be echoed back unchanged, exactly as the oracle does.
    pub id: Id,
    /// The content as it appeared in the JSON. A string is cut to the first
    /// 80 CODE POINTS; an array is cut to the first 80 ELEMENTS and stays an
    /// array.
    pub content: Content,
    /// The metrics as they appeared in the JSON. A missing metric is
    /// neutral 0.5; a value outside 0..1 is used as given.
    pub metrics: Vec<(String, MetricValue)>,
    /// The UNTRUNCATED content, used for duplicate detection -- the oracle
    /// compares `t.get("content", "")` before it truncates for the output.
    ///
    /// ⚠️ It is an `Id`, not a `String`, because the oracle compares the
    /// content with Python's `==`, and a JSON **array** content compares
    /// element-wise (order matters). A missing content is Python's `""`,
    /// so it is stored as an empty string -- NOT as "absent".
    pub raw_content: Id,
}

impl Thought {
    /// The value a metric takes, or the neutral 0.5 when it was not supplied.
    pub fn metric(&self, metric: Metric) -> f64 {
        match self.metrics.iter().find(|(k, _)| k == metric.key()) {
            Some((_, value)) => value.as_number(),
            None => NEUTRAL,
        }
    }
}

/// The neutral value a metric that was not supplied takes.
pub const NEUTRAL: f64 = 0.5;
/// The penalty an exact duplicate takes.
pub const DUPLICATE_PENALTY: f64 = 0.5;
/// The default prune threshold.
pub const DEFAULT_THRESHOLD: f64 = 0.15;
/// The default number of thoughts that survive.
pub const DEFAULT_MAX_KEEP: usize = 3;
/// How many characters (or elements) of the content survive into the output.
pub const CONTENT_CHARS: usize = 80;

/// The threshold as it was supplied, so the summary can echo it the way
/// Python does.
///
/// A plain `f64` cannot represent the oracle's other threshold values.
/// Measured (all with an EMPTY batch, so the oracle exits 0 and echoes):
/// `true` compares as `1` (a 0.5-scored thought is **dropped**), `false`
/// compares as `0` (it is **kept**), `null` prints `None`, a string prints
/// bare (`abc`), a list prints Python's repr (`[1, True]`), a dict prints
/// Python's repr (`{'a': 1}`), `NaN` prints `nan` and compares false
/// against everything.
///
/// The non-numeric arms are NOT errors at parse time -- they only fail when
/// there is at least one thought to compare against.
#[derive(Clone, Debug)]
pub enum Threshold {
    /// absent -> 0.15
    Default,
    /// a number (including `NaN` and `Infinity`)
    ///
    /// The RAW TOKEN travels with the value because the summary echoes
    /// Python's `str()`, and `str(1)` is "1" while `str(1.0)` is "1.0".
    /// The value alone cannot tell them apart.
    Num { value: f64, raw: String },
    /// `true` -> compares as 1, `false` -> compares as 0
    Bool(bool),
    /// `null` -> prints `None`; error **only if** the batch has >=1 thought
    Null,
    /// a string -> prints the bare string
    Str(String),
    /// a list -> prints Python's list repr
    Arr(Vec<Id>),
    /// an object -> prints Python's dict repr
    Obj(Vec<(String, Id)>),
}

impl Threshold {
    /// The number the comparison uses, when the threshold is numeric.
    pub fn as_number(&self) -> Option<f64> {
        match self {
            Threshold::Default => Some(DEFAULT_THRESHOLD),
            Threshold::Num { value, .. } => Some(*value),
            Threshold::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
            _ => None,
        }
    }

    /// The summary fragment -- Python's `str()` of the raw value.
    pub fn summary(&self) -> String {
        match self {
            Threshold::Default => "0.15".to_string(),
            Threshold::Num { value, raw } => python_str_number(*value, raw),
            Threshold::Bool(b) => if *b { "True" } else { "False" }.to_string(),
            Threshold::Null => "None".to_string(),
            Threshold::Str(s) => s.clone(),
            Threshold::Arr(items) => python_str_list(items),
            Threshold::Obj(fields) => python_str_dict(fields),
        }
    }
}

/// The cap as it was supplied.
///
/// `usize` cannot represent `null`, `true`, a negative number, or a value
/// beyond `i64`, and the oracle accepts all of them (measured on a
/// 4-thought batch): `null` keeps **every** kept row (a `None` slice) and
/// prints `max_keep=None`; `true` keeps 1; `false` keeps 0; `-1` keeps 3 of
/// 4 (all but the last), `-2` keeps 2, `-10` keeps 0; and
/// `12345678901234567890` prints in full.
#[derive(Clone, Debug)]
pub enum MaxKeep {
    /// absent -> default 3
    Default,
    /// an explicit non-negative integer
    Count(usize),
    /// `null` -> the oracle's `None` slice: keep every kept row
    Null,
    /// `true` -> 1, `false` -> 0
    Bool(bool),
    /// a negative integer -> the oracle's negative slice: keep all but the
    /// last `abs(n)` rows
    Negative(i64),
    /// an integer too large for `i64` -> every kept row (the slice bound
    /// exceeds the row count), printed in full
    BigInt(String),
}

impl MaxKeep {
    /// The summary fragment -- Python's `str()` of the raw value.
    pub fn summary(&self) -> String {
        match self {
            MaxKeep::Default => DEFAULT_MAX_KEEP.to_string(),
            MaxKeep::Count(n) => n.to_string(),
            MaxKeep::Null => "None".to_string(),
            MaxKeep::Bool(b) => if *b { "True" } else { "False" }.to_string(),
            MaxKeep::Negative(n) => n.to_string(),
            MaxKeep::BigInt(digits) => digits.clone(),
        }
    }

    /// How many of the kept rows survive the slice.
    ///
    /// This is Python's `kept[:n]` with `n` possibly negative: a negative
    /// index counts from the end, so `kept[:-1]` drops the last row.
    pub fn slice_len(&self, kept_len: usize) -> usize {
        match self {
            MaxKeep::Default => DEFAULT_MAX_KEEP.min(kept_len),
            MaxKeep::Count(n) => (*n).min(kept_len),
            MaxKeep::Null => kept_len,
            MaxKeep::Bool(b) => {
                if *b {
                    1.min(kept_len)
                } else {
                    0
                }
            }
            MaxKeep::Negative(n) => {
                let magnitude = n.unsigned_abs() as usize;
                kept_len.saturating_sub(magnitude)
            }
            // A bound beyond the row count keeps everything; a negative
            // bound that far out keeps nothing.
            MaxKeep::BigInt(digits) => {
                if digits.starts_with('-') {
                    0
                } else {
                    kept_len
                }
            }
        }
    }
}

/// One scored row.
#[derive(Clone, Debug)]
pub struct ScoredThought {
    pub id: Id,
    pub content: Content,
    pub score: f64,
    pub keep: bool,
}

/// The result of scoring one batch.
#[derive(Clone, Debug)]
pub struct ScoreResult {
    pub scores: Vec<ScoredThought>,
    pub selected: Vec<Id>,
    pub summary: String,
}

/// Round to four decimals the way Python's `round(x, 4)` does.
///
/// `format!("{:.4}", x)` matches Python's *rounding mode* on every value
/// measured; the tempting `(x * 10000.0).round() / 10000.0` does not.
///
/// NOTE: this fixes the **rounding mode**, not the **serialized bytes**:
/// `format!("{:.4}", 0.5)` gives `"0.5000"` where Python's `repr(0.5)` gives
/// `"0.5"`. The two are different facts and the port needs both -- `round4`
/// for the score value, `python_repr_f64` for the bytes.
pub fn round4(x: f64) -> f64 {
    if !x.is_finite() {
        return x;
    }
    format!("{:.4}", x).parse::<f64>().unwrap_or(x)
}

/// Clamp a score to `[0, 1]` the way Python's `min(max(x, 0.0), 1.0)` does.
///
/// Python's `min` and `max` are **not** Rust's:
///
/// - `max(nan, 0.0)` is `nan`, because `max` returns the first argument
///   unless the second is strictly greater, and `0.0 > nan` is False.
/// - `min(nan, 1.0)` is `nan`, because `1.0 < nan` is False.
/// - `max(-0.0, 0.0)` is `-0.0`, because `0.0 > -0.0` is False.
///
/// Rust's `f64::min`/`f64::max` follow IEEE minNum instead: they drop the
/// NaN and return the other operand. Using them would turn a NaN score
/// into `0.0` or `1.0` -- a byte divergence on every NaN case.
pub fn python_clamp(x: f64) -> f64 {
    // max(x, 0.0): keep x unless 0.0 is strictly greater.
    let lower = if 0.0 > x { 0.0 } else { x };
    // min(lower, 1.0): keep lower unless 1.0 is strictly smaller.
    if 1.0 < lower {
        1.0
    } else {
        lower
    }
}

/// Truncate to `limit` **code points**, not bytes.
pub fn truncate_chars(s: &str, limit: usize) -> String {
    s.chars().take(limit).collect()
}

/// Truncate a JSON array to `limit` **elements**.
pub fn truncate_items(items: &[Id], limit: usize) -> Vec<Id> {
    items.iter().take(limit).cloned().collect()
}

/// Render a value the way Python's `str()` does.
///
/// `str(True)` is `True`, `str(None)` is `None`, `str(1)` is `1`,
/// `str(1.0)` is `1.0`, `str([1, True])` is `[1, True]`,
/// `str({'a': 1})` is `{'a': 1}`. The list and dict forms are **Python
/// reprs**, not JSON: single quotes, a space after the comma, and `True` /
/// `None` rather than `true` / `null`.
pub fn python_str(value: &Id) -> String {
    match value {
        Id::Absent => "None".to_string(),
        Id::Null => "None".to_string(),
        Id::Bool(b) => if *b { "True" } else { "False" }.to_string(),
        Id::Int(n) => n.to_string(),
        Id::BigInt(digits) => digits.clone(),
        Id::Float(x) => python_repr_f64(*x),
        Id::Str(s) => s.clone(),
        Id::Arr(items) => python_str_list(items),
        Id::Obj(fields) => python_str_dict(fields),
    }
}

/// Python's `repr` of a list.
fn python_str_list(items: &[Id]) -> String {
    let parts: Vec<String> = items.iter().map(python_str).collect();
    format!("[{}]", parts.join(", "))
}

/// Python's `repr` of a dict.
fn python_str_dict(fields: &[(String, Id)]) -> String {
    let parts: Vec<String> = fields
        .iter()
        .map(|(k, v)| format!("{}: {}", python_repr_str(k), python_str(v)))
        .collect();
    format!("{{{}}}", parts.join(", "))
}

/// Python's `repr` of a string: single quotes, unless the string contains a
/// single quote (and no double quote), in which case Python uses double
/// quotes.
fn python_repr_str(s: &str) -> String {
    let has_single = s.contains('\'');
    let has_double = s.contains('"');
    let quote = if has_single && !has_double { '"' } else { '\'' };
    let mut out = String::new();
    out.push(quote);
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\n"),
            '\r' => out.push_str("\r"),
            '\t' => out.push_str("\t"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

/// Score one batch. `threshold` decides `keep`; `max_keep` caps `selected`.
pub fn score_batch(
    task_type: TaskType,
    thoughts: &[Thought],
    threshold: &Threshold,
    max_keep: &MaxKeep,
) -> ScoreResult {
    // The oracle's weighted sum, then the duplicate penalty, then ONE clamp.
    let mut rows: Vec<ScoredThought> = Vec::with_capacity(thoughts.len());
    for thought in thoughts {
        let mut score = 0.0f64;
        for (metric, weight) in task_type.weights() {
            score += thought.metric(*metric) * weight;
        }
        // Penalize exact duplicates within the batch. The comparison uses
        // the UNTRUNCATED content and requires a DIFFERENT id -- and the
        // content comparison is Python's `==`, so an array content
        // compares element-wise.
        let duplicates = thoughts
            .iter()
            .filter(|other| other.raw_content.python_eq(&thought.raw_content))
            .filter(|other| !other.id.python_eq(&thought.id))
            .count();
        if duplicates > 0 {
            score *= DUPLICATE_PENALTY;
        }
        // The clamp is applied ONCE, to the whole sum, and AFTER the
        // duplicate penalty -- never per metric.
        //
        // ⚠️ The clamp must use PYTHON's `min`/`max`, not Rust's. Rust's
        // `f64::min`/`f64::max` follow IEEE minNum: they IGNORE a NaN and
        // return the other operand. Python's `min(a, b)` keeps `a` unless
        // `b < a` is true, so a NaN SURVIVES the clamp:
        //   max(nan, 0.0) -> nan   (0.0 > nan is False)
        //   min(nan, 1.0) -> nan   (1.0 < nan is False)
        // The oracle therefore prints a NaN score for a NaN metric, and
        // `f64::min`/`f64::max` would silently turn it into 0.0 or 1.0.
        // `-0.0` also survives: Python's `max(-0.0, 0.0)` is `-0.0`,
        // because `0.0 > -0.0` is False.
        let clamped = python_clamp(score);
        let score = round4(clamped);
        rows.push(ScoredThought {
            id: thought.id.clone(),
            content: match &thought.content {
                Content::Text(text) => Content::Text(text.clone()),
                Content::Items(items) => Content::Items(items.clone()),
            },
            score,
            keep: false,
        });
    }

    // `keep` compares the ROUNDED score against the threshold.
    let threshold_number = threshold.as_number();
    for row in rows.iter_mut() {
        row.keep = match threshold_number {
            Some(t) => row.score >= t,
            // A non-numeric threshold only fails when there is a row to
            // compare. With zero rows the oracle never compares, so it
            // exits 0 and echoes the raw value.
            None => false,
        };
    }

    // The sort: CPython's `list.sort(key=..., reverse=True)`.
    //
    // CPython's comparator is ONE-WAY ("is x < y"), so a NaN score ties
    // with every other score -- and that tie relation is not transitive.
    // Which of the tied rows comes first is decided by CPython's
    // ALGORITHM, not by its comparator, so the port reproduces the
    // algorithm (see `crate::py_sort`).
    //
    // ⚠️ The plan claimed "NaN sorts last". That is FALSE and was
    // withdrawn by measurement: the repo's own
    // `tests/golden/probe_sort_algorithm.py` fails 567 of 720 randomised
    // batches under that rule, and an exhaustive enumeration of every
    // permutation of {NaN, 0, 1} shows a NaN's final position depends on
    // the whole input order.
    let mut keyed: Vec<(f64, ScoredThought)> = rows
        .into_iter()
        .map(|row| (row.score, row))
        .collect();
    crate::py_sort::sort_desc(&mut keyed);
    let rows: Vec<ScoredThought> = keyed.into_iter().map(|(_, row)| row).collect();

    let kept: Vec<&ScoredThought> = rows.iter().filter(|r| r.keep).collect();
    let take = max_keep.slice_len(kept.len());
    let selected: Vec<Id> = kept.iter().take(take).map(|r| r.id.clone()).collect();

    let summary = format!(
        "Selected {}/{} thoughts (threshold={}, max_keep={})",
        selected.len(),
        thoughts.len(),
        threshold.summary(),
        max_keep.summary()
    );

    ScoreResult {
        scores: rows,
        selected,
        summary,
    }
}

/// Render a number the way Python's `str()` does.
///
/// Python's `str()` of an int is the decimal digits; of a float it is
/// `repr`, so `str(1)` is "1" and `str(1.0)` is "1.0". The raw token is
/// what tells the two apart.
///
/// A non-finite value prints in Python's `str()` form -- `nan`, `inf`,
/// `-inf` -- which is NOT the bare JSON token (`NaN`, `Infinity`).
pub fn python_str_number(value: f64, raw: &str) -> String {
    if value.is_nan() {
        return "nan".to_string();
    }
    if value.is_infinite() {
        return python_repr_f64(value);
    }
    if is_integer_token(raw) {
        // Python prints an int canonically, so `-0` prints as `0`.
        if let Ok(int) = raw.parse::<i128>() {
            return int.to_string();
        }
        return raw.to_string();
    }
    python_repr_f64(value)
}

/// Is this number token one of Python's non-finite literals?
pub fn is_non_finite_token(raw: &str) -> bool {
    matches!(raw, "NaN" | "Infinity" | "-Infinity")
}

/// A typed error, standing in for the oracle's Python traceback.
///
/// The parity contract says: for every input the oracle **crashes** on, the
/// port writes a typed error to **stderr** and exits **2**. The message
/// wording is not part of the contract; the exit code and the
/// stdout/stderr split are.
#[derive(Debug, Clone, PartialEq)]
pub enum ScoreError {
    /// The stdin was empty.
    EmptyInput,
    /// The stdin was not valid JSON.
    InvalidJson(String),
    /// The top level was not an object -- the oracle calls `data.get(...)`.
    NotAnObject,
    /// `task_type` was a list or an object -- Python raises `TypeError:
    /// unhashable type` on the table lookup.
    UnhashableTaskType,
    /// `thoughts` was null, a number or a bool -- `TypeError: not iterable`.
    UnhashableThoughts,
    /// A `thoughts` element was not an object.
    ThoughtNotAnObject,
    /// `content` was null, a number or a bool -- `TypeError: not
    /// subscriptable`.
    ContentNotSubscriptable,
    /// `content` was an object -- `KeyError: slice(None, 80, None)`.
    ContentNotSliceable,
    /// `metrics` was present but not an object.
    MetricsNotAnObject,
    /// A metric the task type **weights** was not a number or a bool.
    MetricNotANumber,
    /// `prune_threshold` was not a number and the batch had a thought to
    /// compare against.
    ThresholdNotANumber,
    /// `max_keep` was not an integer, a bool or null.
    MaxKeepNotAnInteger,
}

impl std::fmt::Display for ScoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ScoreError::EmptyInput => {
                write!(f, "empty input: expected one JSON object on stdin")
            }
            ScoreError::InvalidJson(msg) => write!(f, "invalid JSON: {}", msg),
            ScoreError::NotAnObject => write!(f, "the batch must be a JSON object"),
            ScoreError::UnhashableTaskType => {
                write!(f, "task_type must be a string, a number, a bool or null")
            }
            ScoreError::UnhashableThoughts => {
                write!(f, "thoughts must be a list, an empty object or an empty string")
            }
            ScoreError::ThoughtNotAnObject => {
                write!(f, "every element of thoughts must be an object")
            }
            ScoreError::ContentNotSubscriptable => {
                write!(f, "content must be a string or an array")
            }
            ScoreError::ContentNotSliceable => write!(f, "content must not be an object"),
            ScoreError::MetricsNotAnObject => write!(f, "metrics must be an object"),
            ScoreError::MetricNotANumber => {
                write!(f, "every metric must be a number or a bool")
            }
            ScoreError::ThresholdNotANumber => {
                write!(f, "prune_threshold must be a number or a bool")
            }
            ScoreError::MaxKeepNotAnInteger => {
                write!(f, "max_keep must be an integer, a bool or null")
            }
        }
    }
}

impl std::error::Error for ScoreError {}

/// A parsed batch: the scorer's whole input.
#[derive(Clone, Debug)]
pub struct Batch {
    pub task_type: TaskType,
    pub thoughts: Vec<Thought>,
    pub threshold: Threshold,
    pub max_keep: MaxKeep,
}

/// Parse one JSON batch, exactly as the oracle reads it.
///
/// Every rejection here is a place the oracle raises: the port must fail
/// with a typed error and exit 2, on the same inputs.
pub fn parse_batch(input: &str) -> Result<Batch, ScoreError> {
    if input.trim().is_empty() {
        return Err(ScoreError::EmptyInput);
    }
    let doc = crate::json::Json::parse(input).map_err(ScoreError::InvalidJson)?;
    if !matches!(doc, crate::json::Json::Obj(_)) {
        return Err(ScoreError::NotAnObject);
    }

    // `task_type` -- a string (known or not), null, a number or a bool all
    // land on the debug weights; a list or an object is unhashable in
    // Python and raises.
    let task_type = match doc.get("task_type") {
        None => TaskType::Debug,
        Some(crate::json::Json::Str(key)) => TaskType::from_key(key),
        Some(crate::json::Json::Null)
        | Some(crate::json::Json::Bool(_))
        | Some(crate::json::Json::Num { .. }) => TaskType::Debug,
        Some(crate::json::Json::Arr(_)) | Some(crate::json::Json::Obj(_)) => {
            return Err(ScoreError::UnhashableTaskType)
        }
    };

    // `thoughts` -- a list, or a container that iterates zero times.
    let mut thoughts: Vec<Thought> = Vec::new();
    match doc.get("thoughts") {
        None => {}
        Some(crate::json::Json::Arr(items)) => {
            for item in items {
                thoughts.push(parse_thought(item, task_type)?);
            }
        }
        // An empty object and an empty string iterate zero times; a
        // non-empty one iterates its keys or its characters, and each of
        // those is a string, so the oracle raises on the first one.
        Some(crate::json::Json::Obj(fields)) => {
            if !fields.is_empty() {
                return Err(ScoreError::ThoughtNotAnObject);
            }
        }
        Some(crate::json::Json::Str(text)) => {
            if !text.is_empty() {
                return Err(ScoreError::ThoughtNotAnObject);
            }
        }
        Some(crate::json::Json::Null)
        | Some(crate::json::Json::Bool(_))
        | Some(crate::json::Json::Num { .. }) => {
            return Err(ScoreError::UnhashableThoughts)
        }
    }

    // `prune_threshold` -- a number or a bool compares; anything else only
    // fails when there is a thought to compare against.
    let threshold = match doc.get("prune_threshold") {
        None => Threshold::Default,
        Some(crate::json::Json::Num { value, raw }) => Threshold::Num {
            value: *value,
            raw: raw.clone(),
        },
        Some(crate::json::Json::Bool(b)) => Threshold::Bool(*b),
        Some(crate::json::Json::Null) => Threshold::Null,
        Some(crate::json::Json::Str(text)) => Threshold::Str(text.clone()),
        Some(crate::json::Json::Arr(items)) => {
            Threshold::Arr(items.iter().map(Id::from_json).collect())
        }
        Some(crate::json::Json::Obj(fields)) => Threshold::Obj(
            fields
                .iter()
                .map(|(k, v)| (k.clone(), Id::from_json(v)))
                .collect(),
        ),
    };
    if !thoughts.is_empty() && threshold.as_number().is_none() {
        return Err(ScoreError::ThresholdNotANumber);
    }

    // `max_keep` -- an integer, a bool or null. The slice is taken
    // unconditionally, so a bad value fails even with an empty batch.
    let max_keep = match doc.get("max_keep") {
        None => MaxKeep::Default,
        Some(crate::json::Json::Null) => MaxKeep::Null,
        Some(crate::json::Json::Bool(b)) => MaxKeep::Bool(*b),
        Some(crate::json::Json::Num { raw, .. }) => {
            // `NaN` / `Infinity` / `-Infinity` are floats in Python, and a
            // float is not a legal slice index.
            if !is_integer_token(raw) || is_non_finite_token(raw) {
                return Err(ScoreError::MaxKeepNotAnInteger);
            }
            match raw.parse::<i64>() {
                Ok(n) if n >= 0 => MaxKeep::Count(n as usize),
                Ok(n) => MaxKeep::Negative(n),
                // Too big for an i64: the sign still decides the slice.
                Err(_) => MaxKeep::BigInt(raw.clone()),
            }
        }
        Some(_) => return Err(ScoreError::MaxKeepNotAnInteger),
    };

    Ok(Batch {
        task_type,
        thoughts,
        threshold,
        max_keep,
    })
}

/// Parse one thought, exactly as the oracle reads it.
fn parse_thought(
    value: &crate::json::Json,
    task_type: TaskType,
) -> Result<Thought, ScoreError> {
    if !matches!(value, crate::json::Json::Obj(_)) {
        return Err(ScoreError::ThoughtNotAnObject);
    }
    // `id` -- any JSON type is accepted and echoed back with its type.
    let id = match value.get("id") {
        Some(raw) => Id::from_json(raw),
        None => Id::Absent,
    };
    // `content` -- a string, cut to 80 code points, or an array, cut to 80
    // elements and echoed as an array.
    let (content, raw_content) = match value.get("content") {
        None => (Content::Text(String::new()), Id::Str(String::new())),
        Some(crate::json::Json::Str(text)) => (
            Content::Text(truncate_chars(text, CONTENT_CHARS)),
            Id::Str(text.clone()),
        ),
        Some(crate::json::Json::Arr(items)) => {
            let ids: Vec<Id> = items.iter().map(Id::from_json).collect();
            (
                Content::Items(truncate_items(&ids, CONTENT_CHARS)),
                Id::Arr(ids),
            )
        }
        Some(crate::json::Json::Null)
        | Some(crate::json::Json::Bool(_))
        | Some(crate::json::Json::Num { .. }) => {
            return Err(ScoreError::ContentNotSubscriptable)
        }
        Some(crate::json::Json::Obj(_)) => return Err(ScoreError::ContentNotSliceable),
    };
    // `metrics` -- a missing key and an empty object are both neutral.
    let mut metrics: Vec<(String, MetricValue)> = Vec::new();
    match value.get("metrics") {
        None => {}
        Some(crate::json::Json::Obj(fields)) => {
            for (key, raw) in fields {
                match metric_value_from_json(raw) {
                    Some(metric) => metrics.push((key.clone(), metric)),
                    None => {
                        // The oracle only READS the metrics its weight
                        // table names (`for key, weight in weights.items()`),
                        // so a bad value on a metric the task does not
                        // weigh is never touched -- and never raises.
                        let weighted = task_type
                            .weights()
                            .iter()
                            .any(|(metric, _)| metric.key() == key);
                        if weighted {
                            return Err(ScoreError::MetricNotANumber);
                        }
                    }
                }
            }
        }
        Some(_) => return Err(ScoreError::MetricsNotAnObject),
    }
    Ok(Thought {
        id,
        content,
        metrics,
        raw_content,
    })
}

/// Render a scored batch as the JSON document the oracle prints.
///
/// The key order is the oracle's: `scores`, `selected`, `summary`; and
/// inside a row: `id`, `content`, `score`, `keep`.
pub fn render_document(result: &ScoreResult) -> crate::json::Json {
    use crate::json::Json;
    let scores = Json::Arr(
        result
            .scores
            .iter()
            .map(|row| {
                Json::obj(vec![
                    ("id", row.id.to_json()),
                    ("content", row.content.to_json()),
                    (
                        "score",
                        Json::num_with_token(row.score, &python_repr_f64(row.score)),
                    ),
                    ("keep", Json::Bool(row.keep)),
                ])
            })
            .collect(),
    );
    let selected = Json::Arr(result.selected.iter().map(|id| id.to_json()).collect());
    Json::obj(vec![
        ("scores", scores),
        ("selected", selected),
        ("summary", Json::Str(result.summary.clone())),
    ])
}

/// The number a metric value carries, for the CLI's readers.
pub fn metric_value_from_json(value: &crate::json::Json) -> Option<MetricValue> {
    match value {
        crate::json::Json::Num { value, .. } => Some(MetricValue::Num(*value)),
        crate::json::Json::Bool(b) => Some(MetricValue::Bool(*b)),
        _ => None,
    }
}

/// The id an arbitrary JSON value carries.
pub fn id_from_json(value: &crate::json::Json) -> Id {
    match value {
        crate::json::Json::Null => Id::Null,
        crate::json::Json::Bool(b) => Id::Bool(*b),
        crate::json::Json::Str(s) => Id::Str(s.clone()),
        crate::json::Json::Arr(items) => Id::Arr(items.iter().map(id_from_json).collect()),
        crate::json::Json::Obj(fields) => Id::Obj(
            fields
                .iter()
                .map(|(k, v)| (k.clone(), id_from_json(v)))
                .collect(),
        ),
        crate::json::Json::Num { value, raw } => {
            // An integer token keeps its exact digits -- `12345678901234567890`
            // must not become `12345678901234567168`.
            if is_integer_token(raw) {
                match raw.parse::<i64>() {
                    Ok(n) => Id::Int(n),
                    Err(_) => Id::BigInt(raw.clone()),
                }
            } else {
                Id::Float(*value)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn thought(id: Id, content: &str, metrics: &[(&str, MetricValue)]) -> Thought {
        Thought {
            id,
            content: Content::Text(content.to_string()),
            metrics: metrics
                .iter()
                .map(|(k, v)| (k.to_string(), *v))
                .collect(),
            raw_content: Id::Str(content.to_string()),
        }
    }

    #[test]
    fn round4_uses_the_rounding_mode_not_the_scaled_form() {
        // The values where `(x * 10000.0).round() / 10000.0` disagrees.
        assert_eq!(round4(0.00005), 0.0001);
        assert_eq!(round4(0.00035), 0.0003);
        assert_eq!(round4(0.0625), 0.0625);
        assert_eq!(round4(0.5), 0.5);
        assert_eq!(round4(1.0), 1.0);
        assert_eq!(round4(0.0), 0.0);
        assert_eq!(round4(-0.0), -0.0);
        // Non-finite values pass through.
        assert!(round4(f64::NAN).is_nan());
        assert_eq!(round4(f64::INFINITY), f64::INFINITY);
    }

    #[test]
    fn truncate_chars_counts_code_points() {
        assert_eq!(truncate_chars("abc", 80), "abc");
        let accented = "é".repeat(100);
        assert_eq!(truncate_chars(&accented, 80).chars().count(), 80);
        // A multi-byte char must not be cut in half.
        let out = truncate_chars(&"中".repeat(100), 80);
        assert_eq!(out.chars().count(), 80);
    }

    #[test]
    fn truncate_items_cuts_the_array_length() {
        let items: Vec<Id> = (0..85).map(|i| Id::Int(i)).collect();
        assert_eq!(truncate_items(&items, 80).len(), 80);
        assert_eq!(truncate_items(&items, 80)[79], Id::Int(79));
    }

    #[test]
    fn task_type_falls_back_to_debug() {
        assert_eq!(TaskType::from_key("code-gen"), TaskType::CodeGen);
        assert_eq!(TaskType::from_key("research"), TaskType::Research);
        assert_eq!(TaskType::from_key("debug"), TaskType::Debug);
        assert_eq!(TaskType::from_key("nonsense"), TaskType::Debug);
        assert_eq!(TaskType::from_key(""), TaskType::Debug);
    }

    #[test]
    fn python_eq_follows_python_semantics() {
        // Absent vs explicit "?" -> DIFFERENT.
        assert!(!Id::Absent.python_eq(&Id::Str("?".to_string())));
        // Absent vs absent -> same.
        assert!(Id::Absent.python_eq(&Id::Absent));
        // Absent vs null -> SAME (both are Python's None).
        assert!(Id::Absent.python_eq(&Id::Null));
        assert!(Id::Null.python_eq(&Id::Absent));
        // true vs 1 -> same.
        assert!(Id::Bool(true).python_eq(&Id::Int(1)));
        assert!(Id::Int(1).python_eq(&Id::Bool(true)));
        // false vs 0 -> same.
        assert!(Id::Bool(false).python_eq(&Id::Int(0)));
        // 7 vs 7.0 -> same.
        assert!(Id::Int(7).python_eq(&Id::Float(7.0)));
        assert!(Id::Float(7.0).python_eq(&Id::Int(7)));
        // 7 vs "7" -> different.
        assert!(!Id::Int(7).python_eq(&Id::Str("7".to_string())));
        // Dict key order does NOT matter.
        let a = Id::Obj(vec![
            ("a".to_string(), Id::Int(1)),
            ("b".to_string(), Id::Int(2)),
        ]);
        let b = Id::Obj(vec![
            ("b".to_string(), Id::Int(2)),
            ("a".to_string(), Id::Int(1)),
        ]);
        assert!(a.python_eq(&b));
        // List order DOES matter.
        assert!(!Id::Arr(vec![Id::Int(1), Id::Int(2)])
            .python_eq(&Id::Arr(vec![Id::Int(2), Id::Int(1)])));
        // A big int differs from its f64 image.
        let big = Id::BigInt("12345678901234567890".to_string());
        assert!(!big.python_eq(&Id::Float(12345678901234567890.0)));
    }

    #[test]
    fn python_str_uses_python_reprs() {
        assert_eq!(python_str(&Id::Bool(true)), "True");
        assert_eq!(python_str(&Id::Null), "None");
        assert_eq!(python_str(&Id::Int(1)), "1");
        assert_eq!(python_str(&Id::Float(1.0)), "1.0");
        assert_eq!(
            python_str(&Id::Arr(vec![Id::Int(1), Id::Bool(true)])),
            "[1, True]"
        );
        assert_eq!(
            python_str(&Id::Obj(vec![("a".to_string(), Id::Int(1))])),
            "{'a': 1}"
        );
    }

    #[test]
    fn python_repr_f64_matches_python() {
        assert_eq!(python_repr_f64(1e-05), "1e-05");
        assert_eq!(python_repr_f64(1e16), "1e+16");
        assert_eq!(python_repr_f64(1e15), "1000000000000000.0");
        assert_eq!(python_repr_f64(0.15), "0.15");
        assert_eq!(python_repr_f64(-0.0), "-0.0");
        assert_eq!(python_repr_f64(1.0), "1.0");
        assert_eq!(python_repr_f64(f64::INFINITY), "inf");
        assert_eq!(python_repr_f64(f64::NEG_INFINITY), "-inf");
        assert_eq!(python_repr_f64(f64::NAN), "nan");
    }

    #[test]
    fn the_clamp_happens_after_the_sum_and_the_penalty() {
        // A metric of 1.5 in a debug batch gives 0.8, NOT 1.0: the clamp is
        // applied once, to the whole sum.
        let thoughts = vec![thought(
            Id::Str("A".to_string()),
            "one",
            &[("diagnostic_cost", MetricValue::Num(1.5))],
        )];
        let result = score_batch(
            TaskType::Debug,
            &thoughts,
            &Threshold::Default,
            &MaxKeep::Default,
        );
        assert_eq!(result.scores[0].score, 0.8);
    }

    #[test]
    fn the_clamp_reaches_both_bounds() {
        let high = vec![thought(
            Id::Str("A".to_string()),
            "one",
            &[("diagnostic_cost", MetricValue::Num(1.5))],
        )];
        let all_high = vec![thought(
            Id::Str("A".to_string()),
            "one",
            &[
                ("risk_inverted", MetricValue::Num(1.5)),
                ("simplicity", MetricValue::Num(1.5)),
                ("diagnostic_cost", MetricValue::Num(1.5)),
                ("likelihood", MetricValue::Num(1.5)),
                ("uniqueness", MetricValue::Num(1.5)),
            ],
        )];
        let low = vec![thought(
            Id::Str("A".to_string()),
            "one",
            &[("likelihood", MetricValue::Num(-1.0))],
        )];
        let r = score_batch(TaskType::Debug, &high, &Threshold::Default, &MaxKeep::Default);
        assert_eq!(r.scores[0].score, 0.8);
        let r = score_batch(TaskType::CodeGen, &all_high, &Threshold::Default, &MaxKeep::Default);
        assert_eq!(r.scores[0].score, 1.0);
        let r = score_batch(TaskType::Debug, &low, &Threshold::Default, &MaxKeep::Default);
        assert_eq!(r.scores[0].score, 0.0);
    }

    #[test]
    fn the_sort_is_stable_for_equal_scores() {
        let thoughts: Vec<Thought> = ["a", "b", "c"]
            .iter()
            .enumerate()
            .map(|(i, c)| {
                thought(
                    Id::Str(((b'A' + i as u8) as char).to_string()),
                    c,
                    &[],
                )
            })
            .collect();
        let result = score_batch(
            TaskType::Debug,
            &thoughts,
            &Threshold::Default,
            &MaxKeep::Default,
        );
        let ids: Vec<&str> = result
            .scores
            .iter()
            .map(|r| match &r.id {
                Id::Str(s) => s.as_str(),
                _ => "?",
            })
            .collect();
        assert_eq!(ids, vec!["A", "B", "C"]);
    }

    #[test]
    fn nan_compares_equal_to_everything() {
        // Measured against CPython: NaN is a tie with every row, so it keeps
        // its position relative to its neighbours. "NaN sorts last" is wrong.
        let thoughts = vec![
            thought(
                Id::Str("A".to_string()),
                "a",
                &[("diagnostic_cost", MetricValue::Num(0.33333333))],
            ),
            thought(
                Id::Str("B".to_string()),
                "b",
                &[("diagnostic_cost", MetricValue::Num(f64::NAN))],
            ),
            thought(
                Id::Str("C".to_string()),
                "c",
                &[("diagnostic_cost", MetricValue::Num(0.2))],
            ),
        ];
        let result = score_batch(
            TaskType::Debug,
            &thoughts,
            &Threshold::Default,
            &MaxKeep::Default,
        );
        let ids: Vec<&str> = result
            .scores
            .iter()
            .map(|r| match &r.id {
                Id::Str(s) => s.as_str(),
                _ => "?",
            })
            .collect();
        assert_eq!(ids, vec!["A", "B", "C"]);
        assert!(result.scores[1].score.is_nan());
        assert!(!result.scores[1].keep);
    }

    #[test]
    fn keep_compares_the_rounded_score() {
        // The raw weighted sum is 0.449999999; the oracle rounds first and
        // compares 0.45 >= 0.45 -> true.
        let thoughts = vec![thought(
            Id::Str("A".to_string()),
            "one",
            &[("diagnostic_cost", MetricValue::Num(0.33333333))],
        )];
        let result = score_batch(
            TaskType::Debug,
            &thoughts,
            &Threshold::Num {
                value: 0.45,
                raw: "0.45".to_string(),
            },
            &MaxKeep::Default,
        );
        assert_eq!(result.scores[0].score, 0.45);
        assert!(result.scores[0].keep);
    }

    #[test]
    fn duplicate_detection_uses_the_untruncated_content() {
        // Two contents identical for the first 80 chars but differing after
        // are NOT duplicates.
        let long_a = format!("{}TAIL", "x".repeat(100));
        let long_b = format!("{}HEAD", "x".repeat(100));
        let thoughts = vec![
            thought(Id::Str("A".to_string()), &long_a, &[]),
            thought(Id::Str("B".to_string()), &long_b, &[]),
        ];
        let result = score_batch(
            TaskType::Debug,
            &thoughts,
            &Threshold::Default,
            &MaxKeep::Default,
        );
        assert_eq!(result.scores[0].score, 0.5);
        assert_eq!(result.scores[1].score, 0.5);
    }

    #[test]
    fn a_missing_content_and_an_empty_content_are_duplicates() {
        let mut a = thought(Id::Str("A".to_string()), "", &[]);
        a.raw_content = Id::Str(String::new());
        let b = thought(Id::Str("B".to_string()), "", &[]);
        let result = score_batch(
            TaskType::Debug,
            &[a, b],
            &Threshold::Default,
            &MaxKeep::Default,
        );
        assert_eq!(result.scores[0].score, 0.25);
        assert_eq!(result.scores[1].score, 0.25);
    }

    #[test]
    fn a_bool_metric_is_one_or_zero() {
        let thoughts = vec![thought(
            Id::Str("A".to_string()),
            "one",
            &[("diagnostic_cost", MetricValue::Bool(true))],
        )];
        let result = score_batch(
            TaskType::Debug,
            &thoughts,
            &Threshold::Default,
            &MaxKeep::Default,
        );
        // 0.30 * 1 + the three neutral metrics at 0.5.
        assert_eq!(result.scores[0].score, 0.65);
    }

    #[test]
    fn max_keep_slices_like_python() {
        let kept: Vec<&ScoredThought> = Vec::new();
        assert_eq!(MaxKeep::Default.slice_len(4), 3);
        assert_eq!(MaxKeep::Count(0).slice_len(4), 0);
        assert_eq!(MaxKeep::Null.slice_len(4), 4);
        assert_eq!(MaxKeep::Bool(true).slice_len(4), 1);
        assert_eq!(MaxKeep::Bool(false).slice_len(4), 0);
        assert_eq!(MaxKeep::Negative(-1).slice_len(4), 3);
        assert_eq!(MaxKeep::Negative(-2).slice_len(4), 2);
        assert_eq!(MaxKeep::Negative(-10).slice_len(4), 0);
        assert_eq!(MaxKeep::BigInt("12345678901234567890".to_string()).slice_len(4), 4);
        let _ = kept;
    }

    #[test]
    fn the_summary_echoes_python_str() {
        let thoughts: Vec<Thought> = Vec::new();
        let result = score_batch(
            TaskType::Debug,
            &thoughts,
            &Threshold::Num {
                value: 1e-05,
                raw: "1e-05".to_string(),
            },
            &MaxKeep::Default,
        );
        assert_eq!(
            result.summary,
            "Selected 0/0 thoughts (threshold=1e-05, max_keep=3)"
        );
    }
}
