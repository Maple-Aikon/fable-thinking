//! Judge files: scores produced outside this binary.
//!
//! The tool does not need a model of its own to be judged *by* one. When the
//! agent around it can call a model — a sub-agent, a child task, a plain
//! completion — that agent can score the branches itself and hand the result
//! over as a file. This module reads that file and binds it to the branches it
//! was asked about.
//!
//! The tool never invents provenance: a score is only reported as judged when
//! the file says so. A file that omits `source` yields heuristic scores and a
//! degraded run, exactly like `rank` does.

use std::collections::BTreeMap;
use std::path::Path;

use crate::json::Json;
use crate::rubric::{self, Score, ScoreSource};

/// The outcome of reading a judge file.
#[derive(Debug, Clone)]
pub struct JudgeResult {
    /// Who judged, as the file claims it.
    pub judge: String,
    /// The scores, bound to the branches.
    pub scores: Vec<Score>,
    /// True when at least one score could not be claimed as judged.
    pub degraded: bool,
}

/// Read a judge file and bind it to `branch_ids`.
///
/// The file may be an object with a `scores` array (the shape `goot score
/// --json` emits) or a bare array of scores. A `judge` field names the judge;
/// without one the judge is simply "external".
///
/// Binding rules: a score with a `branch_id` is matched by that id, a score
/// without one takes the branch at the same position. Every branch must end
/// up with exactly one score — a missing score or a score for an unknown
/// branch is an error, never a silent drop.
pub fn parse_judge_file(path: &Path, branch_ids: &[String]) -> Result<JudgeResult, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("cannot read {}: {}", path.display(), e))?;
    let root = Json::parse(&text)
        .map_err(|e| format!("{} is not valid JSON: {}", path.display(), e))?;

    let array: Vec<Json> = match &root {
        Json::Obj(_) => root
            .get("scores")
            .ok_or("no 'scores' array in the judge file")?
            .as_arr()
            .ok_or("'scores' is not an array")?
            .to_vec(),
        Json::Arr(items) => items.clone(),
        _ => {
            return Err(
                "expected a JSON object with a 'scores' array, or an array of scores".to_string(),
            )
        }
    };

    let judge = root
        .get("judge")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "external".to_string());

    let mut by_id: BTreeMap<String, Score> = BTreeMap::new();
    let mut positional: Vec<Score> = Vec::with_capacity(array.len());
    let mut degraded = false;

    for (index, value) in array.iter().enumerate() {
        if !matches!(value, Json::Obj(_)) {
            return Err(format!("score #{} is not an object", index + 1));
        }
        let explicit_id = value
            .get("branch_id")
            .or_else(|| value.get("id"))
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        let mut dims = rubric::read_dims(value)
            .map_err(|err| format!("score #{}: {}", index + 1, err))?;
        if dims.is_empty() {
            return Err(format!(
                "score #{} has neither 'dims' nor dimension values",
                index + 1
            ));
        }
        // The rubric scores 0..5 per dimension; a file on a percentage scale
        // is rescaled, not clamped. A file that mixes the two scales is an
        // error: rescaling it would destroy the 0..5 values.
        rubric::normalize_dims(&mut dims)?;

        // The total always comes from the rubric weights: the file reports
        // dimensions, the tool does the arithmetic.
        let total = rubric::total_from(&dims);

        let (source, claimed) = match value.get("source").and_then(|v| v.as_str()) {
            Some(raw) => {
                let upper = raw.trim().to_ascii_uppercase();
                match upper.as_str() {
                    "LLM_JUDGE" | "LLM-JUDGE" | "JUDGE" => (ScoreSource::LlmJudge, true),
                    "HEURISTIC" => (ScoreSource::Heuristic, true),
                    _ => (ScoreSource::Heuristic, false),
                }
            }
            None => (ScoreSource::Heuristic, false),
        };
        if !claimed {
            degraded = true;
        }

        let score = Score {
            branch_id: explicit_id.clone().unwrap_or_default(),
            dims,
            total,
            weakest_link: value
                .get("weakest_link")
                .or_else(|| value.get("weakest"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            killer: value
                .get("killer")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            source,
        };

        match explicit_id {
            Some(id) => {
                by_id.insert(id, score);
            }
            None => positional.push(score),
        }
    }

    // Bind: by id where the file named one, by position where it did not.
    let mut scores: Vec<Score> = Vec::with_capacity(branch_ids.len());
    let mut used_positional = 0usize;
    for branch_id in branch_ids {
        if let Some(score) = by_id.remove(branch_id) {
            scores.push(score);
            continue;
        }
        match positional.get(used_positional) {
            Some(score) => {
                let mut score = score.clone();
                score.branch_id = branch_id.clone();
                scores.push(score);
                used_positional += 1;
            }
            None => {
                return Err(format!(
                    "the judge file has no score for branch '{}'",
                    branch_id
                ))
            }
        }
    }

    if !by_id.is_empty() {
        let mut unknown: Vec<&String> = by_id.keys().collect();
        unknown.sort();
        return Err(format!(
            "the judge file scores unknown branch(es): {}",
            unknown
                .iter()
                .map(|id| id.as_str())
                .collect::<Vec<&str>>()
                .join(", ")
        ));
    }

    Ok(JudgeResult {
        judge,
        scores,
        degraded,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(n: usize) -> Vec<String> {
        (1..=n).map(|i| format!("c{}", i)).collect()
    }

    fn write(name: &str, body: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("goot-judge-test-{}-{}", std::process::id(), name));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("judges.json");
        std::fs::write(&path, body).unwrap();
        path
    }

    const DIMS: &str = r#"{"goal_fidelity":4,"mechanism":3,"evidence":3,"risk":2,"cost":4,"novelty":3}"#;

    #[test]
    fn binds_scores_to_the_branches_by_id() {
        let path = write(
            "by-id",
            &format!(
                r#"{{"judge":"external:agent","scores":[
                   {{"branch_id":"c2","dims":{},"source":"LLM_JUDGE","weakest_link":"w2"}},
                   {{"branch_id":"c1","dims":{},"source":"LLM_JUDGE","weakest_link":"w1"}}]}}"#,
                DIMS, DIMS
            ),
        );
        let result = parse_judge_file(&path, &ids(2)).unwrap();
        assert_eq!(result.judge, "external:agent");
        assert_eq!(result.scores.len(), 2);
        assert_eq!(result.scores[0].branch_id, "c1");
        assert_eq!(result.scores[0].weakest_link, "w1");
        assert!(!result.degraded);
    }

    #[test]
    fn binds_scores_positionally_when_no_id_is_given() {
        let path = write(
            "positional",
            &format!(
                r#"{{"scores":[{{"dims":{},"source":"LLM_JUDGE"}},{{"dims":{},"source":"LLM_JUDGE"}}]}}"#,
                DIMS, DIMS
            ),
        );
        let result = parse_judge_file(&path, &ids(2)).unwrap();
        assert_eq!(result.scores[0].branch_id, "c1");
        assert_eq!(result.scores[1].branch_id, "c2");
    }

    #[test]
    fn the_total_always_comes_from_the_rubric_weights() {
        let path = write(
            "total",
            &format!(
                r#"[{{"branch_id":"c1","total":99,"dims":{},"source":"LLM_JUDGE"}}]"#,
                DIMS
            ),
        );
        let result = parse_judge_file(&path, &ids(1)).unwrap();
        assert!(result.scores[0].total < 90.0, "the file's total is ignored");
        assert!(result.scores[0].total > 0.0);
    }

    #[test]
    fn a_score_without_a_source_is_not_claimed_as_judged() {
        let path = write(
            "no-source",
            &format!(r#"[{{"branch_id":"c1","dims":{}}}]"#, DIMS),
        );
        let result = parse_judge_file(&path, &ids(1)).unwrap();
        assert_eq!(result.scores[0].source, ScoreSource::Heuristic);
        assert!(result.degraded);
    }

    #[test]
    fn a_missing_score_is_an_error_not_a_silent_drop() {
        let path = write(
            "missing",
            &format!(r#"[{{"branch_id":"c1","dims":{},"source":"LLM_JUDGE"}}]"#, DIMS),
        );
        let err = parse_judge_file(&path, &ids(2)).unwrap_err();
        assert!(err.contains("c2"), "the error must name the branch");
    }

    #[test]
    fn a_score_for_an_unknown_branch_is_an_error() {
        let path = write(
            "unknown",
            &format!(
                r#"[{{"branch_id":"c1","dims":{},"source":"LLM_JUDGE"}},
                    {{"branch_id":"c9","dims":{},"source":"LLM_JUDGE"}}]"#,
                DIMS, DIMS
            ),
        );
        let err = parse_judge_file(&path, &ids(1)).unwrap_err();
        assert!(err.contains("c9"));
    }

    #[test]
    fn a_broken_file_is_an_error() {
        let path = write("broken", "{not json");
        assert!(parse_judge_file(&path, &ids(1)).is_err());
    }

    #[test]
    fn an_unknown_dimension_is_an_error_not_a_silent_zero() {
        let path = write(
            "unknown-dim",
            r#"[{"branch_id":"c1","dims":{"goal":4,"mechanism":3,"evidence":3,"risk":2,"cost":4,"novelty":3}}]"#,
        );
        let err = parse_judge_file(&path, &ids(1)).unwrap_err();
        assert!(err.contains("goal"), "the error must name the key: {}", err);
    }

    #[test]
    fn a_missing_dimension_is_an_error_not_a_silent_zero() {
        let path = write(
            "missing-dim",
            r#"[{"branch_id":"c1","dims":{"goal_fidelity":4,"mechanism":3,"evidence":3}}]"#,
        );
        let err = parse_judge_file(&path, &ids(1)).unwrap_err();
        assert!(err.contains("missing dimension"), "unexpected error: {}", err);
    }

    #[test]
    fn a_file_that_mixes_scales_is_an_error() {
        let path = write(
            "mixed-scale",
            r#"[{"branch_id":"c1","dims":{"goal_fidelity":90,"mechanism":4,"evidence":4,"risk":2,"cost":4,"novelty":3}}]"#,
        );
        let err = parse_judge_file(&path, &ids(1)).unwrap_err();
        assert!(err.contains("scale"), "unexpected error: {}", err);
    }

    #[test]
    fn a_percentage_scale_is_rescaled_not_clamped() {
        let path = write(
            "percentage",
            r#"[{"branch_id":"c1","dims":{"goal_fidelity":80,"mechanism":40,"evidence":60,"risk":20,"cost":20,"novelty":20},"source":"LLM_JUDGE"}]"#,
        );
        let result = parse_judge_file(&path, &ids(1)).unwrap();
        assert_eq!(result.scores[0].dims.get("goal_fidelity"), Some(&4.0));
        assert_eq!(result.scores[0].dims.get("mechanism"), Some(&2.0));
    }
}
