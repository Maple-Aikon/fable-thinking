//! Small text helpers shared by the scoring and floor checks.

use std::collections::HashSet;

/// Lowercase alphanumeric word tokens. Works for Latin and Vietnamese text
/// (diacritics are preserved, which is fine for similarity purposes).
pub fn words(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    for ch in text.chars() {
        if ch.is_alphanumeric() {
            current.push(ch.to_ascii_lowercase());
        } else if !current.is_empty() {
            out.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

pub fn word_set(text: &str) -> HashSet<String> {
    words(text).into_iter().collect()
}

/// Jaccard similarity of the word sets of two texts (0.0 ..= 1.0).
pub fn jaccard(a: &str, b: &str) -> f64 {
    let set_a = word_set(a);
    let set_b = word_set(b);
    if set_a.is_empty() && set_b.is_empty() {
        return 1.0;
    }
    if set_a.is_empty() || set_b.is_empty() {
        return 0.0;
    }
    let intersection = set_a.intersection(&set_b).count() as f64;
    let union = set_a.union(&set_b).count() as f64;
    intersection / union
}

/// Truncate to at most `max_words` words, appending an ellipsis marker.
pub fn truncate_words(text: &str, max_words: usize) -> String {
    let parts: Vec<&str> = text.split_whitespace().collect();
    if parts.len() <= max_words {
        return text.trim().to_string();
    }
    let mut out = parts[..max_words].join(" ");
    out.push_str(" …");
    out
}

/// Very common words (English + Vietnamese) that carry no signal when we look
/// for "details the answer forgot to use".
pub fn is_stopword(word: &str) -> bool {
    const STOP: &[&str] = &[
        // english
        "the", "a", "an", "and", "or", "but", "if", "then", "than", "that", "this", "these",
        "those", "is", "are", "was", "were", "be", "been", "being", "to", "of", "in", "on", "at",
        "by", "for", "with", "about", "as", "from", "into", "over", "after", "before", "between",
        "it", "its", "i", "we", "you", "he", "she", "they", "them", "their", "there", "here",
        "do", "does", "did", "not", "no", "yes", "so", "such", "can", "could", "would", "should",
        "will", "may", "might", "must", "have", "has", "had", "what", "which", "who", "how", "why",
        "when", "where", "all", "any", "some", "each", "more", "most", "other", "also", "just",
        "only", "very", "much", "many", "one", "two", "my", "our", "your", "me", "us", "up", "out",
        "own", "same", "too", "now", "new", "old", "need", "want", "get", "got", "make", "made",
        // vietnamese
        "va", "hoac", "nhung", "ma", "neu", "thi", "la", "co", "cac", "nhieu", "mot", "de", "duoc",
        "voi", "tu", "trong", "ngoai", "tren", "duoi", "cho", "ve", "tai", "theo", "sau", "truoc",
        "khi", "den", "thi", "day", "do", "vi", "nen", "roi", "se", "da", "dang", "cai", "nhan",
        "nhu", "hay", "moi", "khac", "ra", "vao", "bi", "the", "noi", "boi", "va", "hay", "neu",
        "khong", "gi", "ai", "nay", "do", "toan", "boi", "nua", "cung", "ve", "sau", "truoc",
    ];
    STOP.contains(&word)
}

/// Does the text contain any of the given marker phrases (case-insensitive)?
pub fn contains_any(text: &str, markers: &[&str]) -> bool {
    let lower = text.to_lowercase();
    markers.iter().any(|m| lower.contains(&m.to_lowercase()))
}

/// Count marker hits in the text (case-insensitive).
pub fn count_any(text: &str, markers: &[&str]) -> usize {
    let lower = text.to_lowercase();
    markers
        .iter()
        .map(|m| lower.matches(&m.to_lowercase()).count())
        .sum()
}

/// Percent-encode nothing — we only need a filesystem-safe slug.
pub fn slug(text: &str, max: usize) -> String {
    let mut out = String::new();
    for ch in text.chars() {
        if ch.is_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if !out.ends_with('-') {
            out.push('-');
        }
        if out.len() >= max {
            break;
        }
    }
    out.trim_matches('-').to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_splits_on_punctuation() {
        assert_eq!(words("Hello, world! 42"), vec!["hello", "world", "42"]);
    }

    #[test]
    fn jaccard_detects_overlap() {
        let a = "the cache is broken because the eviction policy drops keys";
        let b = "the cache is broken because the eviction policy drops keys";
        assert!(jaccard(a, b) > 0.99);
        let c = "roll back the migration and pin the driver version";
        assert!(jaccard(a, c) < 0.2);
    }

    #[test]
    fn truncate_marks_cut() {
        let out = truncate_words("a b c d e", 3);
        assert!(out.starts_with("a b c"));
        assert!(out.ends_with('…'));
    }

    #[test]
    fn stopwords_cover_both_languages() {
        assert!(is_stopword("the"));
        assert!(is_stopword("va"));
        assert!(!is_stopword("cache"));
    }
}
