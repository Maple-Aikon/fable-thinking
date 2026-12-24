//! The Constraint Loop's missing half: a mechanical validator.
//!
//! The protocol asks the agent to repair an answer until it satisfies a
//! constraint -- forbidden characters, an exact count, a strict format --
//! and to say plainly that the constraint is a contract between the agent
//! and the reader, not something the binary guarantees.
//!
//! That contract had no machine side at all: `goot` merged and repaired
//! branches but never checked a constraint, so the loop ran on the agent's
//! word alone. This module is that machine side. It is deterministic, it
//! needs no model, and it is deliberately narrow: it checks the constraints
//! that can be stated as data, and it refuses to guess at the ones that
//! cannot.
//!
//! # The spec
//!
//! A spec is a JSON object:
//!
//! ```json
//! {
//!   "version": 1,
//!   "rules": [
//!     {"kind": "forbidden_chars", "chars": ["U+2028"]},
//!     {"kind": "forbidden_terms", "terms": ["emoji"]},
//!     {"kind": "exact_word_count", "count": 150},
//!     {"kind": "exact_line_count", "count": 3},
//!     {"kind": "max_chars", "count": 4000},
//!     {"kind": "min_chars", "count": 10},
//!     {"kind": "required_terms", "terms": ["Conclusion"]},
//!     {"kind": "required_line_prefix", "prefix": "- "},
//!     {"kind": "no_empty_lines"}
//!   ]
//! }
//! ```
//!
//! Every rule is optional except that at least one must be present, and a
//! rule the validator does not know is an **error**, not a warning: a
//! silently ignored constraint is exactly the failure this module exists to
//! prevent.
//!
//! # Counting
//!
//! `exact_word_count` counts **whitespace-separated tokens**, and says so in
//! its own output. The alternative -- counting by some language's notion of
//! a word -- has no single answer, and a constraint whose count depends on
//! which counting rule you picked is not checkable.

use crate::json::Json;

/// One rule, as it came out of the spec.
#[derive(Debug, Clone, PartialEq)]
pub enum Rule {
    /// These characters must not appear anywhere in the text.
    ForbiddenChars(Vec<String>),
    /// These substrings must not appear (case-insensitive).
    ForbiddenTerms(Vec<String>),
    /// These substrings must appear (case-insensitive).
    RequiredTerms(Vec<String>),
    /// Every non-empty line must start with this prefix.
    RequiredLinePrefix(String),
    /// The text must have exactly this many whitespace-separated tokens.
    ExactWordCount(usize),
    /// The text must have exactly this many lines.
    ExactLineCount(usize),
    /// The text must be at most this many characters.
    MaxChars(usize),
    /// The text must be at least this many characters.
    MinChars(usize),
    /// No line may be empty (a trailing newline does not count as one).
    NoEmptyLines,
}

/// A rule that was broken.
#[derive(Debug, Clone, PartialEq)]
pub struct Violation {
    /// Which rule was broken.
    pub rule: String,
    /// What the rule wanted.
    pub expected: String,
    /// What the text actually had.
    pub found: String,
    /// Where in the text, when the rule has a position.
    pub position: Option<usize>,
}

/// The result of checking one text against one spec.
#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    pub violations: Vec<Violation>,
    /// The rule count, so a caller can tell "nothing was checked" from
    /// "everything was checked and nothing was broken".
    pub rules_checked: usize,
    /// The counts the rules were checked against.
    pub counts: Vec<(String, usize)>,
}

impl Report {
    pub fn is_clean(&self) -> bool {
        self.violations.is_empty()
    }
}

/// Parse a spec.
///
/// Returns every problem it finds rather than only the first, so a broken
/// spec can be fixed in one pass.
pub fn parse_spec(text: &str) -> Result<Vec<Rule>, Vec<String>> {
    let root =
        Json::parse(text).map_err(|err| vec![format!("the spec is not valid JSON: {err}")])?;

    let mut errors = Vec::new();

    if let Some(version) = root.get("version") {
        match version.as_f64() {
            Some(v) if v == 1.0 => {}
            Some(v) => errors.push(format!("unsupported spec version {v} (only version 1)")),
            None => errors.push("'version' must be a number".to_string()),
        }
    }

    let rules_value = match root.get("rules") {
        Some(value) => value,
        None => {
            errors.push("the spec has no 'rules' array".to_string());
            return Err(errors);
        }
    };

    let rules_array = match rules_value.as_arr() {
        Some(array) => array,
        None => {
            errors.push("'rules' must be an array".to_string());
            return Err(errors);
        }
    };

    let mut rules = Vec::new();
    for (index, rule_value) in rules_array.iter().enumerate() {
        match parse_rule(rule_value) {
            Ok(rule) => rules.push(rule),
            Err(err) => errors.push(format!("rule {index}: {err}")),
        }
    }

    if rules.is_empty() && errors.is_empty() {
        errors.push("the spec has no usable rules".to_string());
    }

    if errors.is_empty() {
        Ok(rules)
    } else {
        Err(errors)
    }
}

fn parse_rule(value: &Json) -> Result<Rule, String> {
    let kind = value
        .str_at("kind")
        .ok_or_else(|| "a rule needs a 'kind'".to_string())?;

    match kind {
        "forbidden_chars" => {
            let chars = string_list(value, "chars")?;
            if chars.is_empty() {
                return Err("'chars' is empty".to_string());
            }
            Ok(Rule::ForbiddenChars(chars))
        }
        "forbidden_terms" => {
            let terms = string_list(value, "terms")?;
            if terms.is_empty() {
                return Err("'terms' is empty".to_string());
            }
            Ok(Rule::ForbiddenTerms(terms))
        }
        "required_terms" => {
            let terms = string_list(value, "terms")?;
            if terms.is_empty() {
                return Err("'terms' is empty".to_string());
            }
            Ok(Rule::RequiredTerms(terms))
        }
        "required_line_prefix" => {
            let prefix = value
                .str_at("prefix")
                .ok_or_else(|| "'prefix' is required".to_string())?;
            Ok(Rule::RequiredLinePrefix(prefix.to_string()))
        }
        "exact_word_count" => Ok(Rule::ExactWordCount(count_of(value, "count")?)),
        "exact_line_count" => Ok(Rule::ExactLineCount(count_of(value, "count")?)),
        "max_chars" => Ok(Rule::MaxChars(count_of(value, "count")?)),
        "min_chars" => Ok(Rule::MinChars(count_of(value, "count")?)),
        "no_empty_lines" => Ok(Rule::NoEmptyLines),
        other => Err(format!(
            "unknown rule kind '{other}' -- a rule the validator does not understand \
             is an error, not a warning"
        )),
    }
}

fn string_list(value: &Json, key: &str) -> Result<Vec<String>, String> {
    let items = value
        .get(key)
        .and_then(|v| v.as_arr())
        .ok_or_else(|| format!("'{key}' must be an array"))?;
    let mut out = Vec::new();
    for (index, item) in items.iter().enumerate() {
        let text = item
            .as_str()
            .ok_or_else(|| format!("'{key}[{index}]' must be a string"))?;
        out.push(text.to_string());
    }
    Ok(out)
}

fn count_of(value: &Json, key: &str) -> Result<usize, String> {
    let number = value
        .get(key)
        .and_then(|v| v.as_f64())
        .ok_or_else(|| format!("'{key}' must be a number"))?;
    if number < 0.0 {
        return Err(format!("'{key}' must not be negative"));
    }
    Ok(number as usize)
}

/// Count the whitespace-separated tokens in a text.
///
/// This is the count `exact_word_count` checks, and it is a deliberately
/// simple one: split on whitespace, ignore empty pieces.
pub fn word_count(text: &str) -> usize {
    text.split_whitespace().count()
}

/// Count the lines in a text.
///
/// A trailing newline does not add a line, so "a\nb\n" is two lines.
pub fn line_count(text: &str) -> usize {
    text.lines().count()
}

/// Check one text against a list of rules.
pub fn check(text: &str, rules: &[Rule]) -> Report {
    let mut violations = Vec::new();

    let words = word_count(text);
    let lines = line_count(text);
    let chars = text.chars().count();
    let counts = vec![
        ("word_count".to_string(), words),
        ("line_count".to_string(), lines),
        ("char_count".to_string(), chars),
    ];

    for rule in rules {
        match rule {
            Rule::ForbiddenChars(chars_forbidden) => {
                for needle in chars_forbidden {
                    if let Some(position) = text.find(needle.as_str()) {
                        violations.push(Violation {
                            rule: "forbidden_chars".to_string(),
                            expected: format!("no {needle:?} in the text"),
                            found: format!("{needle:?} at character {position}"),
                            position: Some(position),
                        });
                    }
                }
            }
            Rule::ForbiddenTerms(terms) => {
                let lower = text.to_lowercase();
                for needle in terms {
                    let lowered = needle.to_lowercase();
                    if let Some(position) = lower.find(&lowered) {
                        violations.push(Violation {
                            rule: "forbidden_terms".to_string(),
                            expected: format!("no {needle:?} in the text"),
                            found: format!("{needle:?} at character {position}"),
                            position: Some(position),
                        });
                    }
                }
            }
            Rule::RequiredTerms(terms) => {
                let lower = text.to_lowercase();
                for needle in terms {
                    let lowered = needle.to_lowercase();
                    if !lower.contains(&lowered) {
                        violations.push(Violation {
                            rule: "required_terms".to_string(),
                            expected: format!("the text contains {needle:?}"),
                            found: "it does not".to_string(),
                            position: None,
                        });
                    }
                }
            }
            Rule::RequiredLinePrefix(prefix) => {
                for (index, line) in text.lines().enumerate() {
                    if line.trim().is_empty() {
                        continue;
                    }
                    if !line.starts_with(prefix.as_str()) {
                        violations.push(Violation {
                            rule: "required_line_prefix".to_string(),
                            expected: format!("every line starts with {prefix:?}"),
                            found: format!("line {} starts with {:?}", index + 1, line),
                            position: None,
                        });
                    }
                }
            }
            Rule::ExactWordCount(expected) => {
                if words != *expected {
                    violations.push(Violation {
                        rule: "exact_word_count".to_string(),
                        expected: format!("{expected} words"),
                        found: format!("{words} words"),
                        position: None,
                    });
                }
            }
            Rule::ExactLineCount(expected) => {
                if lines != *expected {
                    violations.push(Violation {
                        rule: "exact_line_count".to_string(),
                        expected: format!("{expected} lines"),
                        found: format!("{lines} lines"),
                        position: None,
                    });
                }
            }
            Rule::MaxChars(expected) => {
                if chars > *expected {
                    violations.push(Violation {
                        rule: "max_chars".to_string(),
                        expected: format!("at most {expected} characters"),
                        found: format!("{chars} characters"),
                        position: None,
                    });
                }
            }
            Rule::MinChars(expected) => {
                if chars < *expected {
                    violations.push(Violation {
                        rule: "min_chars".to_string(),
                        expected: format!("at least {expected} characters"),
                        found: format!("{chars} characters"),
                        position: None,
                    });
                }
            }
            Rule::NoEmptyLines => {
                for (index, line) in text.lines().enumerate() {
                    if line.trim().is_empty() {
                        violations.push(Violation {
                            rule: "no_empty_lines".to_string(),
                            expected: "no empty line".to_string(),
                            found: format!("line {} is empty", index + 1),
                            position: None,
                        });
                    }
                }
            }
        }
    }

    Report {
        violations,
        rules_checked: rules.len(),
        counts,
    }
}

/// The JSON the command prints.
pub fn report_json(text: &str, rules: &[Rule]) -> Json {
    let report = check(text, rules);
    let counts = Json::Obj(
        report
            .counts
            .iter()
            .map(|(k, v)| (k.clone(), Json::num(*v as f64)))
            .collect(),
    );
    let violations = Json::arr(
        report
            .violations
            .iter()
            .map(|v| {
                Json::obj(vec![
                    ("rule", Json::string(v.rule.clone())),
                    ("expected", Json::string(v.expected.clone())),
                    ("found", Json::string(v.found.clone())),
                    (
                        "position",
                        match v.position {
                            Some(p) => Json::num(p as f64),
                            None => Json::Null,
                        },
                    ),
                ])
            })
            .collect(),
    );
    Json::obj(vec![
        ("pass", Json::Bool(report.is_clean())),
        ("rules_checked", Json::num(report.rules_checked as f64)),
        ("counts", counts),
        ("violations", violations),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a spec from the JSON of its rules.
    fn spec(rules: &str) -> Vec<Rule> {
        let text = format!("{{\"version\":1,\"rules\":[{rules}]}}");
        parse_spec(&text).expect("the spec should parse")
    }

    /// The same, from a list of rule objects.
    fn spec_of(rules: &[&str]) -> Vec<Rule> {
        let joined = rules.join(",");
        spec(&joined)
    }

    const REQUIRED_TERMS: &str = r#"{"kind":"required_terms","terms":["Conclusion"]}"#;
    const REQUIRED_TERMS_LOWER: &str = r#"{"kind":"required_terms","terms":["conclusion"]}"#;
    const FORBIDDEN_CHARS: &str = r#"{"kind":"forbidden_chars","chars":["\u2028"]}"#;
    const FORBIDDEN_TERMS: &str = r#"{"kind":"forbidden_terms","terms":["Emoji"]}"#;
    const EXACT_WORD_COUNT: &str = r#"{"kind":"exact_word_count","count":3}"#;
    const EXACT_LINE_COUNT: &str = r#"{"kind":"exact_line_count","count":2}"#;
    const MAX_CHARS: &str = r#"{"kind":"max_chars","count":3}"#;
    const MIN_CHARS: &str = r#"{"kind":"min_chars","count":2}"#;
    const LINE_PREFIX: &str = r#"{"kind":"required_line_prefix","prefix":"- "}"#;
    const NO_EMPTY_LINES: &str = r#"{"kind":"no_empty_lines"}"#;

    #[test]
    fn a_clean_text_has_no_violations() {
        let rules = spec_of(&[REQUIRED_TERMS]);
        let report = check("The Conclusion stands.", &rules);
        assert!(report.is_clean());
        assert_eq!(report.rules_checked, 1);
    }

    #[test]
    fn a_missing_required_term_is_a_violation() {
        let rules = spec_of(&[REQUIRED_TERMS]);
        let report = check("Nothing here.", &rules);
        assert!(!report.is_clean());
        assert_eq!(report.violations[0].rule, "required_terms");
    }

    #[test]
    fn required_terms_are_case_insensitive() {
        let rules = spec_of(&[REQUIRED_TERMS_LOWER]);
        assert!(check("CONCLUSION", &rules).is_clean());
        assert!(check("Conclusion", &rules).is_clean());
    }

    #[test]
    fn forbidden_chars_are_found_with_a_position() {
        let rules = spec_of(&[FORBIDDEN_CHARS]);
        let text = "line\u{2028}break";
        let report = check(text, &rules);
        assert!(!report.is_clean());
        assert_eq!(report.violations[0].position, Some(4));
    }

    #[test]
    fn forbidden_terms_are_case_insensitive() {
        let rules = spec_of(&[FORBIDDEN_TERMS]);
        assert!(!check("an emoji here", &rules).is_clean());
        assert!(!check("an EMOJI here", &rules).is_clean());
        assert!(check("nothing here", &rules).is_clean());
    }

    #[test]
    fn exact_word_count_counts_whitespace_tokens() {
        let rules = spec_of(&[EXACT_WORD_COUNT]);
        assert!(check("one two three", &rules).is_clean());
        let report = check("one two", &rules);
        assert!(!report.is_clean());
        assert!(report.violations[0].found.contains("2 words"));
    }

    #[test]
    fn word_count_ignores_extra_whitespace() {
        assert_eq!(word_count("  a   b \n c  "), 3);
        assert_eq!(word_count(""), 0);
    }

    #[test]
    fn line_count_does_not_count_a_trailing_newline_as_a_line() {
        assert_eq!(line_count("a\nb\n"), 2);
        assert_eq!(line_count("a\nb"), 2);
        assert_eq!(line_count(""), 0);
    }

    #[test]
    fn exact_line_count_is_checked() {
        let rules = spec_of(&[EXACT_LINE_COUNT]);
        assert!(check("a\nb", &rules).is_clean());
        assert!(!check("a\nb\nc", &rules).is_clean());
    }

    #[test]
    fn max_and_min_chars_are_checked() {
        let rules = spec_of(&[MAX_CHARS, MIN_CHARS]);
        assert!(check("abc", &rules).is_clean());
        assert!(!check("abcd", &rules).is_clean());
        assert!(!check("a", &rules).is_clean());
    }

    #[test]
    fn required_line_prefix_is_checked_per_line() {
        let rules = spec_of(&[LINE_PREFIX]);
        assert!(check("- one\n- two", &rules).is_clean());
        let report = check("- one\ntwo", &rules);
        assert!(!report.is_clean());
        assert!(report.violations[0].found.contains("line 2"));
    }

    #[test]
    fn no_empty_lines_is_checked() {
        let rules = spec_of(&[NO_EMPTY_LINES]);
        assert!(check("a\nb", &rules).is_clean());
        assert!(!check("a\n\nb", &rules).is_clean());
    }

    #[test]
    fn an_unknown_rule_kind_is_an_error() {
        let text = "{\"version\":1,\"rules\":[{\"kind\":\"vibes\"}]}";
        let errors = parse_spec(text).expect_err("an unknown rule must be rejected");
        assert!(errors[0].contains("vibes"));
    }

    #[test]
    fn a_spec_without_rules_is_an_error() {
        let errors = parse_spec("{\"version\":1,\"rules\":[]}").expect_err("no rules is an error");
        assert!(!errors.is_empty());
    }

    #[test]
    fn every_problem_in_a_spec_is_reported_at_once() {
        let text = "{\"version\":1,\"rules\":[{\"kind\":\"vibes\"},{\"kind\":\"nope\"}]}";
        let errors = parse_spec(text).expect_err("both rules are broken");
        assert_eq!(errors.len(), 2);
    }

    #[test]
    fn an_unsupported_version_is_an_error() {
        let text = "{\"version\":2,\"rules\":[{\"kind\":\"no_empty_lines\"}]}";
        let errors = parse_spec(text).expect_err("version 2 is not supported");
        assert!(errors[0].contains("version"));
    }

    #[test]
    fn the_report_json_carries_the_counts_and_the_verdict() {
        let rules = spec_of(&[r#"{"kind":"exact_word_count","count":2}"#]);
        let payload = report_json("one two", &rules);
        assert_eq!(payload.get("pass").and_then(|v| v.as_bool()), Some(true));
        assert_eq!(
            payload.path("counts.word_count").and_then(|v| v.as_f64()),
            Some(2.0)
        );
    }
}
