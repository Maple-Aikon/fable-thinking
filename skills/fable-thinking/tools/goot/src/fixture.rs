//! A frozen run: the branches and the judge's scores, saved so the red
//! team can be run again on exactly the same material.
//!
//! A live `goot solve` run writes its branches, its scores and its answer
//! in one go. Comparing two red-team strategies on that run is not
//! possible: every new run writes new branches and a new set of scores, so
//! the difference between two arms is the difference between two
//! generations, not the difference between two red teams.
//!
//! A fixture removes that confound. It holds the branches and their scores
//! still; only the red team is run again. Two arms of a comparison then
//! differ in the red team's prompt alone.
//!
//! The format is deliberately small and versioned:
//!
//! ```json
//! {
//!   "version": 1,
//!   "goal": "...",
//!   "ask": "...",
//!   "keep": 2,
//!   "branches": [{"id": "b1", "text": "...", "persona": "...", "persona_name": "..."}],
//!   "scores":   [{"branch_id": "b1", "total": 7.5, "dims": {...},
//!                 "weakest_link": "...", "killer": "..."}]
//! }
//! ```
//!
//! `version` is checked on read: a fixture written by another version of
//! the tool is refused rather than half-read.

use crate::engine::Branch;
use crate::json::Json;
use crate::rubric::{Score, ScoreSource};
use std::collections::BTreeMap;

/// The version of the fixture format this build writes and reads.
pub const FIXTURE_VERSION: i64 = 1;

/// A frozen set of branches and the judge's scores for them.
#[derive(Debug, Clone)]
pub struct Fixture {
    pub goal: String,
    pub ask: String,
    /// How many branches the merge may take.
    pub keep: usize,
    pub branches: Vec<Branch>,
    pub scores: Vec<Score>,
}

impl Fixture {
    /// Read a fixture from the text of a JSON file.
    pub fn parse(text: &str) -> Result<Fixture, String> {
        let root = Json::parse(text).map_err(|err| format!("the fixture is not valid JSON: {}", err))?;

        match root.path("version").and_then(|v| v.as_f64()) {
            Some(v) if v == FIXTURE_VERSION as f64 => {}
            Some(v) => {
                return Err(format!(
                    "the fixture is version {}, but this build reads version {}",
                    v as i64, FIXTURE_VERSION
                ))
            }
            None => return Err("the fixture has no \"version\" field".to_string()),
        }

        let goal = root
            .str_at("goal")
            .ok_or("the fixture has no \"goal\"")?
            .to_string();
        let ask = root
            .str_at("ask")
            .ok_or("the fixture has no \"ask\"")?
            .to_string();
        let keep = root
            .path("keep")
            .and_then(|v| v.as_f64())
            .map(|v| v as usize)
            .unwrap_or(2);

        let mut branches = Vec::new();
        let branch_list = root
            .path("branches")
            .and_then(|v| v.as_arr())
            .ok_or("the fixture has no \"branches\" array")?;
        for (index, entry) in branch_list.iter().enumerate() {
            let id = entry
                .get("id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| format!("branch {} has no \"id\"", index))?
                .to_string();
            let text = entry
                .get("text")
                .and_then(|v| v.as_str())
                .ok_or_else(|| format!("branch {} has no \"text\"", index))?
                .to_string();
            branches.push(Branch {
                id,
                persona: entry
                    .get("persona")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                persona_name: entry
                    .get("persona_name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                text,
                summary: entry
                    .get("summary")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                max_similarity: entry
                    .get("max_similarity")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.0),
                regenerated: entry
                    .get("regenerated")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false),
                prompt_tokens: 0,
                completion_tokens: 0,
            });
        }

        let mut scores = Vec::new();
        let score_list = root
            .path("scores")
            .and_then(|v| v.as_arr())
            .ok_or("the fixture has no \"scores\" array")?;
        for (index, entry) in score_list.iter().enumerate() {
            let branch_id = entry
                .get("branch_id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| format!("score {} has no \"branch_id\"", index))?
                .to_string();
            let mut dims: BTreeMap<String, f64> = BTreeMap::new();
            if let Some(Json::Obj(fields)) = entry.get("dims") {
                for (key, value) in fields {
                    if let Some(number) = value.as_f64() {
                        dims.insert(key.clone(), number);
                    }
                }
            }
            scores.push(Score {
                branch_id,
                dims,
                total: entry
                    .get("total")
                    .and_then(|v| v.as_f64())
                    .ok_or_else(|| format!("score {} has no \"total\"", index))?,
                weakest_link: entry
                    .get("weakest_link")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                killer: entry
                    .get("killer")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                source: ScoreSource::Heuristic,
            });
        }

        if branches.is_empty() {
            return Err("the fixture has no branches".to_string());
        }

        Ok(Fixture {
            goal,
            ask,
            keep,
            branches,
            scores,
        })
    }

    /// Read a fixture from a file.
    pub fn read(path: &str) -> Result<Fixture, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|err| format!("cannot read the fixture {}: {}", path, err))?;
        Fixture::parse(&text)
    }

    /// Read a fixture from the pipeline JSON a live run wrote.
    ///
    /// `goot solve --out <dir>` writes `pipeline.json` with the branches,
    /// the scores and the kept ids. That is everything a fixture needs, so
    /// a run can be frozen without re-running it.
    pub fn from_pipeline_json(text: &str) -> Result<Fixture, String> {
        let root =
            Json::parse(text).map_err(|err| format!("the pipeline JSON is not valid JSON: {}", err))?;
        let branches = root
            .path("branches")
            .and_then(|v| v.as_arr())
            .ok_or("the file has no \"branches\": it is not a run this tool wrote")?;
        let scores = root
            .path("scores")
            .and_then(|v| v.as_arr())
            .ok_or("the file has no \"scores\": it is not a run this tool wrote")?;
        let keep = root
            .path("kept")
            .and_then(|v| v.as_arr())
            .map(|ids| ids.len())
            .unwrap_or(2);

        // The pipeline JSON carries its own "version" (the tool version, a
        // string). The fixture version is a different thing, so the fixture
        // is rebuilt here rather than reusing the pipeline object.
        let frozen = Json::obj(vec![
            ("version", Json::num(FIXTURE_VERSION as f64)),
            (
                "goal",
                Json::string(root.str_at("goal").unwrap_or_default()),
            ),
            (
                "ask",
                Json::string(root.str_at("ask").unwrap_or_default()),
            ),
            ("keep", Json::num(keep.max(1) as f64)),
            ("branches", Json::arr(branches.to_vec())),
            ("scores", Json::arr(scores.to_vec())),
        ]);
        Fixture::parse(&frozen.to_json_string())
    }

    /// Read a fixture from a file that is either a fixture or a pipeline
    /// JSON, so the caller does not have to know which one it has.
    pub fn read_any(path: &str) -> Result<Fixture, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|err| format!("cannot read the fixture {}: {}", path, err))?;
        match Fixture::parse(&text) {
            Ok(fixture) => Ok(fixture),
            Err(fixture_err) => Fixture::from_pipeline_json(&text).map_err(|_| fixture_err),
        }
    }

    /// Write the fixture as JSON.
    pub fn to_json(&self) -> Json {
        let branches = Json::arr(
            self.branches
                .iter()
                .map(|branch| {
                    Json::obj(vec![
                        ("id", Json::string(&branch.id)),
                        ("text", Json::string(&branch.text)),
                        ("persona", Json::string(&branch.persona)),
                        ("persona_name", Json::string(&branch.persona_name)),
                        ("summary", Json::string(&branch.summary)),
                        ("max_similarity", Json::num(branch.max_similarity)),
                        ("regenerated", Json::Bool(branch.regenerated)),
                    ])
                })
                .collect(),
        );

        let scores = Json::arr(
            self.scores
                .iter()
                .map(|score| {
                    let dims = Json::Obj(
                        score
                            .dims
                            .iter()
                            .map(|(k, v)| (k.clone(), Json::num(*v)))
                            .collect(),
                    );
                    Json::obj(vec![
                        ("branch_id", Json::string(&score.branch_id)),
                        ("total", Json::num(score.total)),
                        ("dims", dims),
                        ("weakest_link", Json::string(&score.weakest_link)),
                        ("killer", Json::string(&score.killer)),
                    ])
                })
                .collect(),
        );

        Json::obj(vec![
            ("version", Json::num(FIXTURE_VERSION as f64)),
            ("goal", Json::string(&self.goal)),
            ("ask", Json::string(&self.ask)),
            ("keep", Json::num(self.keep as f64)),
            ("branches", branches),
            ("scores", scores),
        ])
    }

    /// Write the fixture to a file.
    pub fn write(&self, path: &str) -> Result<(), String> {
        std::fs::write(path, self.to_json().to_json_string())
            .map_err(|err| format!("cannot write the fixture {}: {}", path, err))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> String {
        r#"{
          "version": 1,
          "goal": "a goal",
          "ask": "a question",
          "keep": 2,
          "branches": [
            {"id": "b1", "text": "first", "persona": "p", "persona_name": "P"},
            {"id": "b2", "text": "second"}
          ],
          "scores": [
            {"branch_id": "b1", "total": 7.5, "dims": {"mech": 3.0},
             "weakest_link": "the mechanism", "killer": "the objection"},
            {"branch_id": "b2", "total": 5.0, "dims": {}}
          ]
        }"#
        .to_string()
    }

    #[test]
    fn reads_a_fixture() {
        let fixture = Fixture::parse(&sample()).expect("the fixture should read");
        assert_eq!(fixture.goal, "a goal");
        assert_eq!(fixture.ask, "a question");
        assert_eq!(fixture.keep, 2);
        assert_eq!(fixture.branches.len(), 2);
        assert_eq!(fixture.branches[0].id, "b1");
        assert_eq!(fixture.branches[1].text, "second");
        assert_eq!(fixture.scores.len(), 2);
        assert_eq!(fixture.scores[0].total, 7.5);
        assert_eq!(fixture.scores[0].killer, "the objection");
        assert_eq!(fixture.scores[0].dims.get("mech"), Some(&3.0));
    }

    #[test]
    fn refuses_another_version() {
        let text = r#"{"version": 2, "goal": "g", "ask": "a", "branches": [], "scores": []}"#;
        let err = Fixture::parse(text).expect_err("version 2 should be refused");
        assert!(err.contains("version 2"), "the error should name the version: {}", err);
    }

    #[test]
    fn refuses_a_fixture_without_a_version() {
        let text = r#"{"goal": "g", "ask": "a", "branches": [], "scores": []}"#;
        let err = Fixture::parse(text).expect_err("a missing version should be refused");
        assert!(err.contains("version"), "the error should mention the version: {}", err);
    }

    #[test]
    fn refuses_a_fixture_without_branches() {
        let text = r#"{"version": 1, "goal": "g", "ask": "a", "branches": [], "scores": []}"#;
        let err = Fixture::parse(text).expect_err("an empty fixture should be refused");
        assert!(err.contains("no branches"), "the error should say so: {}", err);
    }

    #[test]
    fn refuses_a_fixture_without_a_score_total() {
        let text = r#"{"version": 1, "goal": "g", "ask": "a",
            "branches": [{"id": "b1", "text": "t"}],
            "scores": [{"branch_id": "b1"}]}"#;
        let err = Fixture::parse(text).expect_err("a score without a total should be refused");
        assert!(err.contains("total"), "the error should say so: {}", err);
    }

    #[test]
    fn round_trips_through_json() {
        let fixture = Fixture::parse(&sample()).expect("the fixture should read");
        let text = fixture.to_json().to_json_string();
        let again = Fixture::parse(&text).expect("the written fixture should read back");
        assert_eq!(again.goal, fixture.goal);
        assert_eq!(again.ask, fixture.ask);
        assert_eq!(again.keep, fixture.keep);
        assert_eq!(again.branches.len(), fixture.branches.len());
        assert_eq!(again.scores.len(), fixture.scores.len());
        assert_eq!(again.scores[0].killer, "the objection");
        assert_eq!(again.scores[0].total, 7.5);
    }

    /// The shape `goot solve --out <dir>` writes as pipeline.json.
    fn pipeline_sample() -> String {
        r#"{
          "version": "0.7.0",
          "answer": "the answer",
          "goal": "a goal",
          "ask": "a question",
          "degraded": false,
          "llm": "free-ais",
          "kept": ["b1", "b2"],
          "branches": [
            {"id": "b1", "persona": "p", "persona_name": "P", "max_similarity": 0.1,
             "regenerated": false, "text": "first"},
            {"id": "b2", "persona": "q", "persona_name": "Q", "max_similarity": 0.2,
             "regenerated": false, "text": "second"}
          ],
          "scores": [
            {"branch_id": "b1", "total": 7.5, "source": "LLM_JUDGE",
             "meaning": "judge_assessment", "dims": {"mech": 3.0},
             "weakest_link": "the mechanism", "killer": "the objection"},
            {"branch_id": "b2", "total": 5.0, "source": "LLM_JUDGE",
             "meaning": "judge_assessment", "dims": {}, "weakest_link": "", "killer": ""}
          ],
          "attack": null, "floor": null, "trace": [], "usage": {}
        }"#
        .to_string()
    }

    #[test]
    fn freezes_a_live_run_from_its_pipeline_json() {
        let fixture =
            Fixture::from_pipeline_json(&pipeline_sample()).expect("the pipeline should freeze");
        assert_eq!(fixture.goal, "a goal");
        assert_eq!(fixture.ask, "a question");
        // "kept" had two entries, so the merge takes two.
        assert_eq!(fixture.keep, 2);
        assert_eq!(fixture.branches.len(), 2);
        assert_eq!(fixture.branches[0].text, "first");
        assert_eq!(fixture.scores.len(), 2);
        assert_eq!(fixture.scores[0].killer, "the objection");
        assert_eq!(fixture.scores[0].total, 7.5);
    }

    #[test]
    fn refuses_a_file_that_is_not_a_run() {
        let err = Fixture::from_pipeline_json(r#"{"hello": "world"}"#)
            .expect_err("a file without branches should be refused");
        assert!(
            err.contains("branches"),
            "the error should say what is missing: {}",
            err
        );
    }
}
