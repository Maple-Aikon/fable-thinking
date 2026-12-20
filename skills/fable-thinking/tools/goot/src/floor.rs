//! Deterministic Floor check: did the answer use the details the request
//! actually contained?
//!
//! The Floor's third check ("Leftovers") is mechanical: a request's numbers,
//! money, quoted strings, proper nouns, technical identifiers and content
//! terms are the details most likely to be dropped by a fluent answer. This
//! module finds them in the ask and checks them against the answer — no LLM
//! involved, so the result is an observation, not an opinion.

use std::collections::HashSet;
use std::fmt;

use crate::util::is_stopword;

/// A lowercase word of at least this many characters is treated as a content
/// term: long enough that dropping it usually drops something the request
/// asked for ("zeroclaw", "deployment", "migration").
const LONG_TERM_CHARS: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TermKind {
    Number,
    Money,
    Quoted,
    Proper,
    Technical,
    /// A long content word. Not an identifier — just a word the request
    /// leaned on and the answer may have dropped.
    Term,
}

impl TermKind {
    pub fn label(&self) -> &'static str {
        match self {
            TermKind::Number => "number",
            TermKind::Money => "money",
            TermKind::Quoted => "quoted",
            TermKind::Proper => "proper-noun",
            TermKind::Technical => "identifier",
            TermKind::Term => "term",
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
    for number in scan_numbers(ask) {
        terms.push(SalientTerm {
            surface: number.surface,
            kind: number.kind,
            normalized: number.canonical,
        });
    }

    let tokens = tokenize_with_positions(ask);

    // A word that is capitalized somewhere *other* than at a sentence opening
    // is a proper noun even when it also opens one: "Redis is down? Restart
    // Redis" — the first "Redis" opens the sentence, the second does not, so
    // both are the same proper noun. Without this, a proper noun is only found
    // when the request happens to mention it twice.
    let proper_elsewhere: HashSet<String> = tokens
        .iter()
        .filter(|token| !opens_sentence(token))
        .filter_map(|token| {
            let word = token_word(token);
            if !is_capitalized(&word) || is_structural_identifier(&word) {
                return None;
            }
            let lower = word.to_lowercase();
            if is_stopword(&lower) {
                return None;
            }
            Some(lower)
        })
        .collect();

    for token in &tokens {
        let word = token_word(token);
        // Character count, not byte count: "được" is four characters and
        // eight bytes, and the two must not disagree about what is long.
        if word.chars().count() < 3 {
            continue;
        }
        let lower = word.to_lowercase();
        if is_stopword(&lower) {
            continue;
        }

        let kind = if is_structural_identifier(&word) {
            TermKind::Technical
        } else if is_capitalized(&word)
            && (!opens_sentence(token) || proper_elsewhere.contains(&lower))
        {
            TermKind::Proper
        } else if lower.chars().count() >= LONG_TERM_CHARS
            && lower.chars().all(|c| c.is_alphanumeric())
        {
            TermKind::Term
        } else {
            continue;
        };

        terms.push(SalientTerm {
            surface: word.clone(),
            kind,
            normalized: normalize(&word),
        });
    }

    dedupe(&mut terms);
    terms
}

/// Check which of the request's details the answer never used.
pub fn check(ask: &str, answer: &str) -> FloorReport {
    let ask_terms = salient_terms(ask);
    let missing: Vec<SalientTerm> = ask_terms
        .iter()
        .filter(|term| !term_used(term, answer))
        .cloned()
        .collect();

    FloorReport { ask_terms, missing }
}

/// Does the text use this term?
///
/// One definition, used by the Floor check *and* by the heuristic scorer:
/// two different coverage rules would make the scores depend on which path
/// produced them.
pub fn term_used(term: &SalientTerm, text: &str) -> bool {
    match term.kind {
        // Numbers are compared in their canonical form, so "1,000" in the
        // request matches "1000" in the answer — and "3.5" does not match
        // "35".
        TermKind::Number | TermKind::Money => {
            scan_numbers(text).iter().any(|n| n.canonical == term.normalized)
        }
        _ => {
            let lower = text.to_lowercase();
            if lower.contains(&term.normalized) {
                return true;
            }
            // normalize() strips separators from the term ("file_write" ->
            // "filewrite"), so the answer must be stripped the same way before
            // comparison. Without this, any identifier containing '_' or '-'
            // can never be matched.
            let stripped: String = lower.chars().filter(|c| c.is_alphanumeric()).collect();
            stripped.contains(&term.normalized)
        }
    }
}

/// One detail, reported once. The key is the normalized form alone: the same
/// word counted twice (once as a proper noun, once as a term) is one detail,
/// and reporting it twice teaches the reader to ignore the report.
fn dedupe(terms: &mut Vec<SalientTerm>) {
    let mut seen: HashSet<String> = HashSet::new();
    terms.retain(|term| seen.insert(term.normalized.clone()));
}

fn normalize(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect()
}

fn is_capitalized(word: &str) -> bool {
    word.chars().next().map(|c| c.is_uppercase()).unwrap_or(false)
}

/// Does the token look like a technical identifier?
///
/// Structure, not length: a separator, a digit, an acronym, or a camelCase
/// name. A long plain word ("production", "environment") is not an
/// identifier — it is a content term, and it is labelled as one.
fn is_structural_identifier(word: &str) -> bool {
    // A run of digits is a number, not an identifier — and the number scanner
    // already has it ("1,000" leaves the fragment "000" behind here).
    if word.chars().all(|c| c.is_ascii_digit()) {
        return false;
    }
    if word.contains('-') || word.contains('_') || word.contains('.') {
        return true;
    }
    if word.chars().any(|c| c.is_ascii_digit()) {
        return true;
    }
    let chars: Vec<char> = word.chars().collect();
    if chars.len() < 2 {
        return false;
    }
    // An acronym: XDG, HTTP.
    if chars.iter().all(|c| c.is_uppercase() || !c.is_alphabetic()) {
        return true;
    }
    // camelCase / PascalCase with an internal capital: PostgreSQL, fileWrite.
    chars[1..].iter().any(|c| c.is_uppercase())
}

struct Token {
    text: String,
    /// The last character before the token that is not a space or a tab. A
    /// token preceded by '.', '!', '?' or a newline opens a sentence.
    prev_char: Option<char>,
}

fn opens_sentence(token: &Token) -> bool {
    token
        .prev_char
        .map(|c| c == '.' || c == '!' || c == '?' || c == '\n')
        .unwrap_or(true)
}

fn token_word(token: &Token) -> String {
    token
        .text
        .trim_matches(|c: char| !c.is_alphanumeric())
        .to_string()
}

fn tokenize_with_positions(text: &str) -> Vec<Token> {
    let mut out = Vec::new();
    let mut current = String::new();
    // The last character seen before the current token, spaces and tabs
    // skipped. Word characters count: what matters is whether the previous
    // word ended a sentence, not whether a space came after it.
    let mut last_significant: Option<char> = None;
    // The character before the token being built.
    let mut before: Option<char> = None;

    for ch in text.chars() {
        if ch.is_alphanumeric() || ch == '-' || ch == '_' {
            if current.is_empty() {
                before = last_significant;
            }
            current.push(ch);
            last_significant = Some(ch);
        } else {
            if !current.is_empty() {
                out.push(Token {
                    text: std::mem::take(&mut current),
                    prev_char: before,
                });
            }
            if !ch.is_whitespace() || ch == '\n' {
                last_significant = Some(ch);
            }
        }
    }
    if !current.is_empty() {
        out.push(Token {
            text: current,
            prev_char: before,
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

/// A number found in the text.
struct NumberToken {
    /// As it appears in the text: "1,000", "$1,000", "20%".
    surface: String,
    /// The form used for comparison: "1000", "20", "3.5".
    canonical: String,
    kind: TermKind,
}

/// Every number in the text, in canonical form.
fn scan_numbers(text: &str) -> Vec<NumberToken> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        let money_prefix = matches!(ch, '$' | '€' | '£' | '¥' | '₫');
        if money_prefix && i + 1 < chars.len() && chars[i + 1].is_ascii_digit() {
            let (raw, next) = read_number(&chars, i + 1);
            let unit = take_unit(&chars, next);
            let canonical = canonical_number(&raw);
            if !canonical.is_empty() {
                out.push(NumberToken {
                    surface: format!("{}{}{}", ch, raw, unit),
                    canonical,
                    kind: TermKind::Money,
                });
            }
            i = next;
            continue;
        }
        if ch.is_ascii_digit() {
            // A digit glued to a word belongs to an identifier ("utf8", "v2"),
            // not to a number the request stated.
            if i > 0 && is_word_char(chars[i - 1]) {
                i += 1;
                continue;
            }
            let (raw, next) = read_number(&chars, i);
            let unit = take_unit(&chars, next);
            let canonical = canonical_number(&raw);
            if !canonical.is_empty() {
                out.push(NumberToken {
                    surface: format!("{}{}", raw, unit),
                    canonical,
                    kind: TermKind::Number,
                });
            }
            i = next;
            continue;
        }
        i += 1;
    }
    out
}

/// Read a number: digits, thousand separators and at most one decimal point.
fn read_number(chars: &[char], start: usize) -> (String, usize) {
    let mut j = start;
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
    (chars[start..j].iter().collect(), j)
}

/// The canonical form of a number: thousand separators dropped, at most one
/// decimal point kept ("1,000" -> "1000", "3.5" -> "3.5").
fn canonical_number(raw: &str) -> String {
    let mut out = String::new();
    let mut seen_dot = false;
    for ch in raw.chars() {
        if ch.is_ascii_digit() {
            out.push(ch);
        } else if ch == '.' && !seen_dot {
            seen_dot = true;
            out.push('.');
        }
    }
    while out.ends_with('.') {
        out.pop();
    }
    out
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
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

    // --- regressions -------------------------------------------------------

    #[test]
    fn a_thousand_separator_does_not_hide_the_number() {
        let ask = "We migrated 1,000 rows";
        let answer = "We migrated 1000 rows.";
        let report = check(ask, answer);
        assert!(report.is_clean(), "unexpected missing: {:?}", report.missing);
    }

    #[test]
    fn a_separated_number_is_one_detail_not_two() {
        let terms = salient_terms("We migrated 1,000 rows");
        let numbers: Vec<&str> = terms
            .iter()
            .filter(|t| t.kind == TermKind::Number || t.kind == TermKind::Money)
            .map(|t| t.surface.as_str())
            .collect();
        assert_eq!(numbers, vec!["1,000"], "the fragment must not be a detail");
    }

    #[test]
    fn a_dropped_thousand_separated_number_is_still_reported() {
        let ask = "We migrated 1,000 rows";
        let answer = "We migrated some rows.";
        let report = check(ask, answer);
        assert!(
            report.missing.iter().any(|t| t.surface.contains("1,000")),
            "the separated number must be reported: {:?}",
            report.missing
        );
    }

    #[test]
    fn a_decimal_is_not_matched_by_its_digits_alone() {
        let ask = "It took 3.5 hours";
        let answer = "It took 35 hours.";
        let report = check(ask, answer);
        assert!(
            report.missing.iter().any(|t| t.kind == TermKind::Number),
            "3.5 must not be covered by 35: {:?}",
            report.missing
        );
    }

    #[test]
    fn a_sentence_initial_verb_is_not_a_proper_noun() {
        for (ask, verb) in [
            ("Deploy the service tonight", "Deploy"),
            ("Ship it on Friday", "Ship"),
            ("Check the configuration before you continue", "Check"),
        ] {
            let terms = salient_terms(ask);
            assert!(
                !terms.iter().any(|t| t.surface == verb),
                "sentence-initial verb {} flagged in {:?}: {:?}",
                verb,
                ask,
                terms
            );
        }
    }

    #[test]
    fn a_proper_noun_at_the_start_is_found_when_it_recurs() {
        let terms = salient_terms("Redis is down. Restart Redis to see.");
        let surfaces: Vec<&str> = terms.iter().map(|t| t.surface.as_str()).collect();
        assert!(surfaces.contains(&"Redis"), "terms: {:?}", terms);
    }

    #[test]
    fn a_proper_noun_mid_sentence_is_found() {
        let terms = salient_terms("The cache in Redis never expires");
        let surfaces: Vec<&str> = terms.iter().map(|t| t.surface.as_str()).collect();
        assert!(surfaces.contains(&"Redis"), "terms: {:?}", terms);
    }

    #[test]
    fn length_is_counted_in_characters_not_bytes() {
        // "được" is four characters and eight bytes.
        let terms = salient_terms("Kiểm tra được rồi");
        assert!(
            terms.iter().all(|t| t.surface != "được"),
            "a four-character word must not be a long term: {:?}",
            terms
        );
    }

    #[test]
    fn a_technical_name_is_still_found() {
        let terms = salient_terms(
            "Does the repo run correctly, and what zeroclaw-specific parts remain?",
        );
        let surfaces: Vec<&str> = terms.iter().map(|t| t.surface.as_str()).collect();
        assert!(
            surfaces.iter().any(|s| s.contains("zeroclaw")),
            "terms: {:?}",
            terms
        );
    }

    #[test]
    fn a_long_plain_word_is_a_term_not_an_identifier() {
        let terms = salient_terms("The production environment is down");
        let term = terms
            .iter()
            .find(|t| t.surface == "production")
            .expect("production must be a detail");
        assert_eq!(term.kind, TermKind::Term);
    }

    #[test]
    fn the_same_word_is_reported_once() {
        let terms = salient_terms("Redis is down. Restart Redis to see.");
        let redis = terms.iter().filter(|t| t.surface == "Redis").count();
        assert_eq!(redis, 1, "the same detail must not be reported twice");
    }
}
