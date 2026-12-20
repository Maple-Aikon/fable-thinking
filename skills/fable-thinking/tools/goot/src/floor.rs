//! Deterministic Floor check: did the answer use the details the request
//! actually contained?
//!
//! The Floor's third check ("Leftovers") is mechanical: a request's numbers,
//! money, quoted strings, proper nouns and technical identifiers are the
//! details most likely to be dropped by a fluent answer. This module finds
//! them in the ask and checks them against the answer — no LLM involved, so
//! the result is an observation, not an opinion.

use std::fmt;

use crate::util::{is_stopword, words};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TermKind {
    Number,
    Money,
    Quoted,
    Proper,
    Technical,
}

impl TermKind {
    pub fn label(&self) -> &'static str {
        match self {
            TermKind::Number => "number",
            TermKind::Money => "money",
            TermKind::Quoted => "quoted",
            TermKind::Proper => "proper-noun",
            TermKind::Technical => "identifier",
        }
    }
}

#[derive(Debug, Clone)]
pub struct SalientTerm {
    pub surface: String,
    pub kind: TermKind,
    /// Normalized form used for the coverage test.
    pub normalized: String,
}

#[derive(Debug, Clone)]
pub struct FloorReport {
    pub ask_terms: Vec<SalientTerm>,
    pub missing: Vec<SalientTerm>,
}

impl FloorReport {
    pub fn covered_ratio(&self) -> f64 {
        if self.ask_terms.is_empty() {
            return 1.0;
        }
        let missing = self.missing.len() as f64;
        (1.0 - missing / self.ask_terms.len() as f64).max(0.0)
    }

    pub fn is_clean(&self) -> bool {
        self.missing.is_empty()
    }

    pub fn to_markdown(&self) -> String {
        let mut out = String::new();
        out.push_str("# Floor — leftovers check\n\n");
        if self.ask_terms.is_empty() {
            out.push_str("No salient details were detected in the request.\n");
            return out;
        }
        out.push_str(&format!(
            "Request details: {} · unused: {}\n\n",
            self.ask_terms.len(),
            self.missing.len()
        ));
        if self.missing.is_empty() {
            out.push_str("All detected details appear in the answer. ✔\n");
            return out;
        }
        out.push_str("## Unused details (candidates for Leftovers)\n\n");
        for term in &self.missing {
            out.push_str(&format!(
                "- `{}` — {}\n",
                term.surface,
                term.kind.label()
            ));
        }
        out.push_str("\nEach unused detail is either a trap or a constraint that was ignored. Use it, or state why it does not matter.\n");
        out
    }
}

impl fmt::Display for FloorReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "floor: {}/{} request details used, {} unused",
            self.ask_terms.len() - self.missing.len(),
            self.ask_terms.len(),
            self.missing.len()
        )
    }
}

const UNITS: &[&str] = &[
    "km", "kg", "mg", "gb", "mb", "tb", "kb", "ms", "s", "h", "hz", "mhz", "ghz", "v", "a", "w",
    "px", "rem", "em", "usd", "vnd", "eur", "jpy", "đ", "dollar", "dollars", "percent", "billion",
    "million", "ngày", "tuần", "tháng", "năm", "giờ", "phút", "giây", "km/h", "m2", "m3",
];

/// Extract the load-bearing details of a request.
pub fn salient_terms(ask: &str) -> Vec<SalientTerm> {
    let mut terms: Vec<SalientTerm> = Vec::new();

    // Quoted strings first: they are explicit user intent.
    for quote in quoted_spans(ask) {
        terms.push(SalientTerm {
            normalized: normalize(&quote),
            surface: quote,
            kind: TermKind::Quoted,
        });
    }

    // Numbers, money and percentages (with their units).
    for (surface, kind, normalized) in scan_numbers(ask) {
        terms.push(SalientTerm {
            surface,
            kind,
            normalized,
        });
    }

    // Proper nouns (capitalized, not sentence-initial) and technical identifiers.
    for token in tokenize_with_positions(ask) {
        let word = token.text.trim_matches(|c: char| !c.is_alphanumeric());
        if word.len() < 3 {
            continue;
        }
        let lower = word.to_lowercase();
        if is_stopword(&lower) {
            continue;
        }
        let starts_capitalized = word.chars().next().map(|c| c.is_uppercase()).unwrap_or(false);
        let is_identifier = word.contains('-')
            || word.contains('_')
            || (word.len() >= 8 && lower.chars().all(|c| c.is_alphanumeric()));
        let sentence_initial = token
            .prev_char
            .map(|c| c == '.' || c == '!' || c == '?' || c == '\n')
            .unwrap_or(true);

        if is_identifier {
            terms.push(SalientTerm {
                surface: word.to_string(),
                kind: TermKind::Technical,
                normalized: normalize(word),
            });
        } else if starts_capitalized && !sentence_initial {
            terms.push(SalientTerm {
                surface: word.to_string(),
                kind: TermKind::Proper,
                normalized: normalize(word),
            });
        }
    }

    dedupe(&mut terms);
    terms
}

/// Check which of the request's details the answer never used.
pub fn check(ask: &str, answer: &str) -> FloorReport {
    let ask_terms = salient_terms(ask);
    let answer_lower = answer.to_lowercase();
    let answer_words: Vec<String> = words(answer);

    let missing: Vec<SalientTerm> = ask_terms
        .iter()
        .filter(|term| !is_covered(term, &answer_lower, &answer_words))
        .cloned()
        .collect();

    FloorReport { ask_terms, missing }
}

fn is_covered(term: &SalientTerm, answer_lower: &str, answer_words: &[String]) -> bool {
    match term.kind {
        TermKind::Number | TermKind::Money => answer_words.iter().any(|w| w == &term.normalized),
        _ => {
            if answer_lower.contains(&term.normalized) {
                return true;
            }
            // normalize() strips separators from the term ("file_write" -> "filewrite"),
            // so the answer must be stripped the same way before comparison. Without
            // this, any identifier containing '_' or '-' can never be matched.
            let stripped: String = answer_lower
                .chars()
                .filter(|c| c.is_alphanumeric())
                .collect();
            stripped.contains(&term.normalized)
        }
    }
}

fn dedupe(terms: &mut Vec<SalientTerm>) {
    let mut seen: Vec<String> = Vec::new();
    terms.retain(|term| {
        let key = format!("{:?}:{}", term.kind, term.normalized);
        if seen.contains(&key) {
            false
        } else {
            seen.push(key);
            true
        }
    });
}

fn normalize(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect()
}

struct Token {
    text: String,
    prev_char: Option<char>,
}

fn tokenize_with_positions(text: &str) -> Vec<Token> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut prev: Option<char> = None;
    for ch in text.chars() {
        if ch.is_alphanumeric() || ch == '-' || ch == '_' {
            if current.is_empty() {
                prev = Some(ch);
            }
            current.push(ch);
        } else {
            if !current.is_empty() {
                out.push(Token {
                    text: std::mem::take(&mut current),
                    prev_char: prev,
                });
            }
            prev = Some(ch);
        }
    }
    if !current.is_empty() {
        out.push(Token {
            text: current,
            prev_char: prev,
        });
    }
    out
}

fn quoted_spans(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let quote = chars[i];
        if quote == '"' || quote == '\'' {
            let mut inner = String::new();
            let mut j = i + 1;
            while j < chars.len() && chars[j] != quote {
                inner.push(chars[j]);
                j += 1;
            }
            let trimmed = inner.trim().to_string();
            if !trimmed.is_empty() && trimmed.chars().count() <= 120 {
                out.push(trimmed);
            }
            i = j + 1;
        } else {
            i += 1;
        }
    }
    out
}

/// Returns (surface, kind, normalized) for every number-like token.
fn scan_numbers(text: &str) -> Vec<(String, TermKind, String)> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        let money_prefix = matches!(ch, '$' | '€' | '£' | '¥' | '₫');
        if money_prefix && i + 1 < chars.len() && chars[i + 1].is_ascii_digit() {
            let mut j = i + 1;
            let mut digits = String::new();
            while j < chars.len() && (chars[j].is_ascii_digit() || chars[j] == ',' || chars[j] == '.') {
                digits.push(chars[j]);
                j += 1;
            }
            let unit = take_unit(&chars, j);
            let surface = format!("{}{}{}", ch, digits, unit);
            out.push((surface, TermKind::Money, normalize_digits(&digits)));
            i = j;
            continue;
        }
        if ch.is_ascii_digit() {
            let start = i;
            let mut j = i;
            let mut seen_dot = false;
            while j < chars.len() {
                let c = chars[j];
                if c.is_ascii_digit() {
                    j += 1;
                } else if c == ',' && j + 1 < chars.len() && chars[j + 1].is_ascii_digit() {
                    j += 1;
                } else if c == '.' && !seen_dot && j + 1 < chars.len() && chars[j + 1].is_ascii_digit() {
                    seen_dot = true;
                    j += 1;
                } else {
                    break;
                }
            }
            let digits: String = chars[start..j].iter().collect();
            let unit = take_unit(&chars, j);
            let is_percent = unit.starts_with('%');
            let kind = if is_percent { TermKind::Number } else { TermKind::Number };
            out.push((
                format!("{}{}", digits, unit),
                kind,
                normalize_digits(&digits),
            ));
            i = j;
            continue;
        }
        i += 1;
    }
    out
}

fn take_unit(chars: &[char], start: usize) -> String {
    let mut j = start;
    if j < chars.len() && chars[j] == '%' {
        return "%".to_string();
    }
    let mut unit = String::new();
    while j < chars.len() && chars[j].is_alphabetic() && unit.chars().count() < 5 {
        unit.push(chars[j]);
        j += 1;
    }
    let lower = unit.to_lowercase();
    if UNITS.contains(&lower.as_str()) {
        unit
    } else {
        String::new()
    }
}

fn normalize_digits(digits: &str) -> String {
    digits
        .chars()
        .filter(|c| c.is_ascii_digit())
        .collect::<String>()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_numbers_with_units_and_money() {
        let terms = salient_terms("Ship it in 3 ngày with a $1,000 budget at 20% margin");
        let surfaces: Vec<&str> = terms.iter().map(|t| t.surface.as_str()).collect();
        assert!(surfaces.iter().any(|s| s.contains("3")));
        assert!(surfaces.iter().any(|s| s.contains("1,000")));
        assert!(surfaces.iter().any(|s| s.contains("20")));
    }

    #[test]
    fn finds_proper_nouns_but_not_sentence_start() {
        let terms = salient_terms("Can Firefox lose the profile? Firefox keeps it in XDG.");
        let surfaces: Vec<&str> = terms.iter().map(|t| t.surface.as_str()).collect();
        assert!(surfaces.contains(&"Firefox"));
        assert!(surfaces.contains(&"XDG"));
    }

    #[test]
    fn reports_unused_details() {
        let ask = "Move 12 files from /tmp to the backup in 5 minutes";
        let answer = "Moved the files to the backup.";
        let report = check(ask, answer);
        assert!(!report.is_clean());
        assert!(report.missing.iter().any(|t| t.normalized == "12"));
        assert!(report.missing.iter().any(|t| t.normalized == "5"));
    }

    #[test]
    fn clean_answer_passes() {
        let ask = "Move 12 files from /tmp to the backup in 5 minutes";
        let answer = "Moved 12 files from /tmp into the backup; it took 5 minutes.";
        let report = check(ask, answer);
        assert!(report.is_clean(), "unexpected missing: {:?}", report.missing);
    }

    #[test]
    fn quoted_string_counts_as_detail() {
        let ask = r#"Fix the "stale cache" bug in Redis"#;
        let answer = "The cache refresh path was wrong.";
        let report = check(ask, answer);
        assert!(report.missing.iter().any(|t| t.kind == TermKind::Quoted));
    }
    #[test]
    fn identifier_with_separator_is_matched() {
        let ask = "The file_write tool was blocked";
        let answer = "Yes, file_write was blocked by policy.";
        let report = check(ask, answer);
        assert!(
            report.is_clean(),
            "unexpected missing: {:?}",
            report.missing
        );
    }
}
