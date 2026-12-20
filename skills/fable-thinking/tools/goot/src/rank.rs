//! Offline ranking: turn a scores file into a kept set.
//!
//! The judge does not have to live inside this binary. When an agent scores
//! its own branches with its own model, the *mechanical* part — normalize the
//! scores against the rubric, drop the branches the red team killed, prune to
//! the top K — still has to be mechanical, or the selection silently becomes
//! a matter of taste.
//!
//! `rank` is that mechanical part with no model call at all: it reads a scores
//! file, normalizes it, and prints the kept set with the reasons for every
//! drop. It never claims a score was judged unless the file says so.

use crate::json::Json;
use crate::rubric::{self, Score, ScoreSource};

/// What the parser had to assume while reading a scores file.
#[derive(Debug, Clone, Copy, Default)]
pub struct ParseNotes {
    /// A dimension was larger than 5, so the file used a 0..100 scale and the
    /// values were rescaled down to the rubric's 0..5 range.
    pub rescaled: bool,
    /// No score carried a `source` field, so none of them can be claimed as
    /// judged. They are treated as heuristic, which is the honest default:
    /// the tool will not invent provenance it was not told.
    pub assumed_heuristic: bool,
}

/// A branch that did not survive, and why.
#[derive(Debug, Clone)]
pub struct Dropped {
    pub branch_id: String,
    pub reason: String,
}

/// The outcome of a ranking run.
#[derive(Debug, Clone)]
pub struct RankResult {
    /// Kept branch ids, best first.
    pub kept: Vec<String>,
    /// Every branch that did not survive, with the reason.
    pub dropped: Vec<Dropped>,
    /// The scores, normalized and sorted best first.
    pub scores: Vec<Score>,
    pub notes: ParseNotes,
}

/// Read a scores file. Accepts what `goot score --json` and `goot solve
/// --json` emit, a bare array of scores, and hand-written files.
pub fn parse_scores(root: &Json) -> Result<(Vec<Score>, ParseNotes), String> {
    let array: Vec<Json> = match root {
        Json::Obj(_) => {
            let value = root
                .get("scores")
                .ok_or("no 'scores' array in the file (expected 'scores', or a bare array)")?;
            value
                .as_arr()
                .ok_or("'scores' is not an array")?
                .to_vec()
        }
        Json::Arr(items) => items.clone(),
        _ => {
            return Err(
                "expected a JSON object with a 'scores' array, or an array of scores".to_string(),
            )
        }
    };

    let mut notes = ParseNotes::default();
    let mut scores: Vec<Score> = Vec::with_capacity(array.len());
    for (index, value) in array.iter().enumerate() {
        scores.push(parse_score(value, index, &mut notes)?);
    }
    if scores.is_empty() {
        return Err("the scores array is empty".to_string());
    }
    Ok((scores, notes))
}

fn parse_score(value: &Json, index: usize, notes: &mut ParseNotes) -> Result<Score, String> {
    if !matches!(value, Json::Obj(_)) {
        return Err(format!("score #{} is not an object", index + 1));
    }

    let branch_id = value
        .get("branch_id")
        .or_else(|| value.get("id"))
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("score #{} has no 'branch_id'", index + 1))?;

    let mut dims = rubric::read_dims(value).map_err(|err| format!("score '{}': {}", branch_id, err))?;
    if dims.is_empty() {
        return Err(format!(
            "score '{}' has neither 'dims' nor dimension values",
            branch_id
        ));
    }
    // The rubric scores 0..5 per dimension; a file that reports more is
    // using a percentage scale. Rescale instead of silently clamping.
    if rubric::normalize_dims(&mut dims)? {
        notes.rescaled = true;
    }

    let total = match value.get("total").and_then(|v| v.as_f64()) {
        Some(total) => total.clamp(0.0, 100.0),
        None => rubric::total_from(&dims),
    };

    let (source, source_known) = match value.get("source").and_then(|v| v.as_str()) {
        Some(raw) => {
            let upper = raw.trim().to_ascii_uppercase();
            match upper.as_str() {
                "LLM_JUDGE" | "LLM-JUDGE" | "JUDGE" => (ScoreSource::LlmJudge, true),
                "HEURISTIC" => (ScoreSource::Heuristic, true),
                _ => (ScoreSource::Heuristic, false),
            }
        }
        None => {
            notes.assumed_heuristic = true;
            (ScoreSource::Heuristic, false)
        }
    };
    if !source_known && value.get("source").is_some() {
        notes.assumed_heuristic = true;
    }

    let weakest_link = value
        .get("weakest_link")
        .or_else(|| value.get("weakest"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let killer = value
        .get("killer")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    Ok(Score {
        branch_id,
        dims,
        total,
        weakest_link,
        killer,
        source,
    })
}

/// Prune to the top `keep` branches, honouring the branches the red team
/// killed. Deterministic: the same scores always produce the same kept set.
pub fn rank(scores: &[Score], killed: &[String], keep: usize) -> RankResult {
    let mut sorted = scores.to_vec();
    // Stable sort: equal totals keep the order the file gave them.
    sorted.sort_by(|a, b| b.total.partial_cmp(&a.total).unwrap_or(std::cmp::Ordering::Equal));

    let kept = crate::engine::prune(&sorted, killed, keep.max(1));

    let mut dropped: Vec<Dropped> = Vec::new();
    for (index, score) in sorted.iter().enumerate() {
        if kept.iter().any(|id| id == &score.branch_id) {
            continue;
        }
        let reason = if killed.iter().any(|id| id == &score.branch_id) {
            "killed by the red team".to_string()
        } else {
            format!("below the cut — rank {}", index + 1)
        };
        dropped.push(Dropped {
            branch_id: score.branch_id.clone(),
            reason,
        });
    }

    RankResult {
        kept,
        dropped,
        scores: sorted,
        notes: ParseNotes::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn score(id: &str, total: f64, source: ScoreSource) -> Score {
        let mut dims = BTreeMap::new();
        dims.insert("goal_fidelity".to_string(), 3.0);
        Score {
            branch_id: id.to_string(),
            dims,
            total,
            weakest_link: "w".to_string(),
            killer: String::new(),
            source,
        }
    }

    #[test]
    fn keeps_the_best_and_drops_the_rest() {
        let scores = vec![
            score("b1", 90.0, ScoreSource::LlmJudge),
            score("b2", 70.0, ScoreSource::LlmJudge),
            score("b3", 40.0, ScoreSource::LlmJudge),
        ];
        let result = rank(&scores, &[], 2);
        assert_eq!(result.kept, vec!["b1".to_string(), "b2".to_string()]);
        assert_eq!(result.dropped.len(), 1);
        assert_eq!(result.dropped[0].branch_id, "b3");
        assert!(result.dropped[0].reason.contains("below the cut"));
    }

    #[test]
    fn a_killed_branch_is_never_kept() {
        let scores = vec![
            score("b1", 90.0, ScoreSource::LlmJudge),
            score("b2", 70.0, ScoreSource::LlmJudge),
            score("b3", 40.0, ScoreSource::LlmJudge),
        ];
        let result = rank(&scores, &["b1".to_string()], 2);
        assert_eq!(result.kept, vec!["b2".to_string(), "b3".to_string()]);
        let dropped_b1 = result
            .dropped
            .iter()
            .find(|d| d.branch_id == "b1")
            .expect("b1 must be reported as dropped");
        assert_eq!(dropped_b1.reason, "killed by the red team");
    }

    #[test]
    fn parses_the_shape_the_tool_prints() {
        let raw = r#"{"scores":[{"branch_id":"c1","total":81.5,"source":"LLM_JUDGE",
            "dims":{"goal_fidelity":4,"mechanism":4,"evidence":3,"risk":2,"cost":4,"novelty":3},
            "weakest_link":"no rollback plan","killer":""}]}"#;
        let root = Json::parse(raw).unwrap();
        let (scores, notes) = parse_scores(&root).unwrap();
        assert_eq!(scores.len(), 1);
        assert_eq!(scores[0].branch_id, "c1");
        assert_eq!(scores[0].source, ScoreSource::LlmJudge);
        assert!(!notes.assumed_heuristic);
        assert!(!notes.rescaled);
    }

    #[test]
    fn a_score_without_a_source_is_never_claimed_as_judged() {
        let raw = r#"[{"branch_id":"c1","dims":{"goal_fidelity":3,"mechanism":3,"evidence":3,"risk":3,"cost":3,"novelty":3}}]"#;
        let root = Json::parse(raw).unwrap();
        let (scores, notes) = parse_scores(&root).unwrap();
        assert_eq!(scores[0].source, ScoreSource::Heuristic);
        assert!(notes.assumed_heuristic);
        // No total in the file: it comes from the rubric weights.
        assert!(scores[0].total > 0.0);
    }

    #[test]
    fn flat_dimension_values_are_accepted() {
        let raw = r#"{"scores":[{"branch_id":"c1","goal_fidelity":5,"mechanism":4,"evidence":4,"risk":3,"cost":3,"novelty":2}]}"#;
        let root = Json::parse(raw).unwrap();
        let (scores, _) = parse_scores(&root).unwrap();
        assert_eq!(scores[0].dims.get("goal_fidelity"), Some(&5.0));
        assert!(scores[0].total > 0.0);
    }

    #[test]
    fn a_percentage_scale_is_rescaled_not_clamped() {
        let raw = r#"[{"branch_id":"c1","dims":{"goal_fidelity":80,"mechanism":40,"evidence":60,"risk":20,"cost":20,"novelty":20}}]"#;
        let root = Json::parse(raw).unwrap();
        let (scores, notes) = parse_scores(&root).unwrap();
        assert!(notes.rescaled);
        assert_eq!(scores[0].dims.get("goal_fidelity"), Some(&4.0));
        assert_eq!(scores[0].dims.get("mechanism"), Some(&2.0));
    }

    #[test]
    fn a_score_without_total_or_dims_is_an_error() {
        let raw = r#"[{"branch_id":"c1"}]"#;
        let root = Json::parse(raw).unwrap();
        assert!(parse_scores(&root).is_err());
    }

    #[test]
    fn an_unknown_dimension_is_an_error_not_a_silent_zero() {
        let raw = r#"[{"branch_id":"c1","dims":{"goal":4,"mechanism":3,"evidence":3,"risk":2,"cost":4,"novelty":3}}]"#;
        let root = Json::parse(raw).unwrap();
        let err = parse_scores(&root).unwrap_err();
        assert!(err.contains("goal"), "the error must name the key: {}", err);
    }

    #[test]
    fn a_missing_dimension_is_an_error_not_a_silent_zero() {
        let raw = r#"[{"branch_id":"c1","dims":{"goal_fidelity":4,"mechanism":3,"evidence":3}}]"#;
        let root = Json::parse(raw).unwrap();
        let err = parse_scores(&root).unwrap_err();
        assert!(err.contains("missing dimension"), "unexpected error: {}", err);
    }

    #[test]
    fn a_file_that_mixes_scales_is_an_error() {
        let raw = r#"[{"branch_id":"c1","dims":{"goal_fidelity":90,"mechanism":4,"evidence":4,"risk":2,"cost":4,"novelty":3}}]"#;
        let root = Json::parse(raw).unwrap();
        let err = parse_scores(&root).unwrap_err();
        assert!(err.contains("scale"), "unexpected error: {}", err);
    }
}
