//! The Graph-of-Operations engine.
//!
//! Pipeline: Generate (fan-out) → Score (judge) → Attack (red team) →
//! Prune → Merge (fan-in) → Floor (leftovers check).
//!
//! The point of running this in a binary instead of in the harness context:
//! the branch bodies never enter the caller's transcript. What comes back is
//! the merged answer, the score table, and a trace of what the run did.

use std::collections::BTreeMap;

use crate::floor::{self, FloorReport};
use crate::json::{extract_json_object, Json};
use crate::llm::{CallBudget, Llm};
use crate::prompts;
use crate::rubric::{self, Persona, Score, ScoreSource};
use crate::util::{jaccard, truncate_words};

#[derive(Debug, Clone)]
pub struct Branch {
    pub id: String,
    pub persona: String,
    pub persona_name: String,
    pub text: String,
    pub summary: String,
    pub max_similarity: f64,
    pub regenerated: bool,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
}

/// One branch the red team is asked about.
///
/// `judge_objection` is the objection the scoring judge already wrote for
/// this branch. It travels into the red team's prompt as a hypothesis to
/// check, never as a verdict: the red team still has to name its own
/// concrete reason before a branch dies. Without it the judge reasons in
/// one stage and throws them away, and the red team has to find the same
/// objection again from the raw text.
#[derive(Debug, Clone, PartialEq)]
pub struct AttackCandidate {
    pub id: String,
    pub text: String,
    /// The judge's objection, empty when the judge named none.
    pub judge_objection: String,
}

impl AttackCandidate {
    pub fn new(id: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            text: text.into(),
            judge_objection: String::new(),
        }
    }

    pub fn with_objection(
        id: impl Into<String>,
        text: impl Into<String>,
        judge_objection: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            text: text.into(),
            judge_objection: judge_objection.into(),
        }
    }
}

/// One branch the red team killed, and the reason it gave.
#[derive(Debug, Clone, PartialEq)]
pub struct Kill {
    pub branch_id: String,
    /// Why the branch must go. Never empty: a kill without a stated reason
    /// is not a kill, it is a verdict with nothing behind it.
    pub reason: String,
}

#[derive(Debug, Clone)]
pub struct AttackReport {
    pub killed_ids: Vec<String>,
    /// The kills, each with its reason. `killed_ids` and this list always
    /// agree: an id without a reason is not in either.
    pub kills: Vec<Kill>,
    pub objection: String,
    pub weakest_link: String,
    pub verdict: String,
    pub parsed: bool,
}

#[derive(Debug, Clone)]
pub struct PipelineConfig {
    pub goal: String,
    pub ask: String,
    pub branches: usize,
    pub keep: usize,
    /// Branches more similar than this to an existing sibling get regenerated once.
    pub diversity_threshold: f64,
    pub temperature_generate: f64,
    pub temperature_judge: f64,
    /// When false, the tool runs fully offline (heuristic scoring, no fan-out).
    pub use_llm: bool,
    /// The branches the caller already has.
    ///
    /// Offline there is no model to fan out with, so these are the branches
    /// the run scores, prunes and returns. Empty means there is nothing to
    /// work on — the tool says so rather than inventing an answer.
    pub candidates: Vec<String>,
}

impl Default for PipelineConfig {
    fn default() -> Self {
        PipelineConfig {
            goal: String::new(),
            ask: String::new(),
            branches: 5,
            keep: 2,
            diversity_threshold: 0.55,
            temperature_generate: 0.85,
            temperature_judge: 0.2,
            use_llm: true,
            candidates: Vec::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Pipeline {
    pub config: PipelineConfig,
    pub branches: Vec<Branch>,
    pub scores: Vec<Score>,
    pub attack: Option<AttackReport>,
    pub kept_ids: Vec<String>,
    pub answer: String,
    pub floor: Option<FloorReport>,
    pub trace: Vec<String>,
    /// True when any stage fell back to a weaker path (heuristic scoring, no LLM, ...).
    pub degraded: bool,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub llm_label: String,
}

impl Pipeline {
    pub fn score_of(&self, branch_id: &str) -> Option<&Score> {
        self.scores.iter().find(|s| s.branch_id == branch_id)
    }

    pub fn kept_branches(&self) -> Vec<&Branch> {
        self.kept_ids
            .iter()
            .filter_map(|id| self.branches.iter().find(|b| &b.id == id))
            .collect()
    }
}

/// What one merge produced.
#[derive(Debug, Clone)]
pub struct MergeOutcome {
    /// The merged answer, or the "nothing survived" text when no branch did.
    pub answer: String,
    /// The branches that went into the merge, in the order they were kept.
    pub merged_ids: Vec<String>,
    /// The caveats the merge was asked to carry: the weakest link of every
    /// surviving branch.
    pub caveats: Vec<(String, String)>,
    /// The red team text the merge was asked to carry: the objection and the
    /// weakest link the red team found in the shortlist as a whole.
    pub red_team: String,
    /// The user prompt that was sent, so a reader can check what the merge
    /// saw.
    pub prompt: String,
    /// The raw reply, so a reader can check what the merge said.
    pub response: String,
    /// True when the merge could not run and the best branch was returned
    /// instead.
    pub degraded: bool,
    /// True when no branch survived, so there was no answer to merge.
    pub empty: bool,
    /// The lines the trace gained.
    pub trace: Vec<String>,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
}

/// Merge the surviving branches into one answer.
///
/// This is the merge of the pipeline, lifted out of `run()` so that it can
/// be called on branches and scores that did not come from a live run — the
/// frozen run of a replay, for instance. The contract is the same one the
/// pipeline uses: the weakest link of every surviving branch travels into
/// the prompt as a caveat, the red team's objection and its weakest link in
/// the shortlist travel in as well, and the answer must not silently drop
/// either.
///
/// `run()` calls this with the production settings, so the shipped run
/// behaves exactly as before.
pub fn merge_survivors(
    llm: &dyn Llm,
    goal: &str,
    ask: &str,
    branches: &[Branch],
    scores: &[Score],
    kept_ids: &[String],
    objection: &str,
    weakest_link: &str,
    temperature: f64,
) -> MergeOutcome {
    let kept: Vec<(String, String)> = kept_ids
        .iter()
        .filter_map(|id| {
            branches
                .iter()
                .find(|b| &b.id == id)
                .map(|b| (b.id.clone(), b.text.clone()))
        })
        .collect();

    if kept.is_empty() {
        return MergeOutcome {
            answer: String::from("No branch survived pruning. This run produced no answer — widen the fan-out or lower the diversity threshold."),
            merged_ids: Vec::new(),
            caveats: Vec::new(),
            red_team: String::new(),
            prompt: String::new(),
            response: String::new(),
            degraded: true,
            empty: true,
            trace: Vec::new(),
            prompt_tokens: 0,
            completion_tokens: 0,
        };
    }

    let mut trace = vec![format!("merge: synthesising {} branches", kept.len())];

    // The caveats the merge must carry: the weakest link of every
    // surviving branch, plus the objection the red team raised about
    // the shortlist and the weakest link it found in the merge.
    let caveats: Vec<(String, String)> = kept_ids
        .iter()
        .filter_map(|id| {
            scores
                .iter()
                .find(|score| &score.branch_id == id)
                .map(|score| (score.branch_id.clone(), score.weakest_link.clone()))
        })
        .filter(|(_, link)| !link.trim().is_empty())
        .collect();

    let mut parts = Vec::new();
    if !objection.trim().is_empty() {
        parts.push(objection.trim().to_string());
    }
    if !weakest_link.trim().is_empty() {
        parts.push(format!(
            "Weakest link of the shortlist as a whole: {}",
            weakest_link.trim()
        ));
    }
    let red_team = parts.join("\n");

    if !caveats.is_empty() {
        trace.push(format!(
            "merge: carrying {} branch caveat(s) and the red team objection",
            caveats.len()
        ));
    }

    let prompt = prompts::merge_branches(goal, ask, &kept, &caveats, &red_team);
    match llm.chat(&prompt.system, &prompt.user, temperature) {
        Ok(reply) => MergeOutcome {
            answer: reply.content.trim().to_string(),
            merged_ids: kept_ids.to_vec(),
            caveats,
            red_team,
            prompt: prompt.user.clone(),
            response: reply.content.clone(),
            degraded: false,
            empty: false,
            trace,
            prompt_tokens: reply.prompt_tokens,
            completion_tokens: reply.completion_tokens,
        },
        Err(err) => {
            trace.push(format!(
                "merge: failed ({}), falling back to best branch",
                err
            ));
            MergeOutcome {
                answer: kept[0].1.clone(),
                merged_ids: kept_ids.to_vec(),
                caveats,
                red_team,
                prompt: prompt.user.clone(),
                response: String::new(),
                degraded: true,
                empty: false,
                trace,
                prompt_tokens: 0,
                completion_tokens: 0,
            }
        }
    }
}

pub fn run(llm: Option<&dyn Llm>, config: PipelineConfig) -> Result<Pipeline, String> {
    let mut trace: Vec<String> = Vec::new();
    let mut degraded = false;
    let mut prompt_tokens = 0u64;
    let mut completion_tokens = 0u64;

    let mut branches: Vec<Branch> = Vec::new();
    let mut scores: Vec<Score> = Vec::new();

    if config.use_llm {
        let llm = llm.ok_or(crate::llm::NO_LLM)?;
        trace.push(format!("generate: {} branches", config.branches));
        branches = generate_branches(llm, &config, &mut trace)?;
        for branch in &branches {
            prompt_tokens += branch.prompt_tokens;
            completion_tokens += branch.completion_tokens;
        }

        trace.push(format!("score: judging {} branches", branches.len()));
        let (judged, judge_degraded) = score_branches(llm, &config, &branches)?;
        degraded |= judge_degraded;
        scores = judged;

        // Attack the shortlist before merging.
        //
        // The shortlist is wider than `keep` on purpose: every branch that
        // can reach the merge must have been through the red team. With a
        // shortlist of exactly `keep`, the red team sees only the branches
        // that were going to be merged anyway, so killing one of them just
        // promotes a branch nobody has examined. With `keep + 2` the
        // red team also sees the runners-up, and a kill among the top
        // `keep` promotes an examined branch instead of an unexamined one.
        let shortlist = build_shortlist(
            &scores,
            &branches,
            config.keep.max(2) + 2,
            true,
        );
        let attack = if shortlist.is_empty() {
            None
        } else {
            trace.push(format!(
                "attack: red-teaming {} shortlisted branches",
                shortlist.len()
            ));
            match attack_shortlist(llm, &config, &shortlist) {
                Ok(report) => {
                    if !report.parsed {
                        degraded = true;
                        trace.push("attack: judge output unusable, no branch killed".to_string());
                    } else {
                        // A branch the red team named but gave no reason for
                        // was not killed. Say so, or the run would look
                        // like a failure to kill rather than a refusal to
                        // kill without a reason.
                        let unreasoned: Vec<&str> = report
                            .kills
                            .iter()
                            .filter(|k| k.reason.is_empty())
                            .map(|k| k.branch_id.as_str())
                            .collect();
                        if !unreasoned.is_empty() {
                            trace.push(format!(
                                "attack: {} named without a reason, so it survives: {}",
                                if unreasoned.len() == 1 {
                                    "1 branch was"
                                } else {
                                    "branches were"
                                },
                                unreasoned.join(", ")
                            ));
                        }
                        if !report.killed_ids.is_empty() {
                            let reasons: Vec<String> = report
                                .kills
                                .iter()
                                .filter(|k| !k.reason.is_empty())
                                .map(|k| format!("{} ({})", k.branch_id, k.reason))
                                .collect();
                            trace.push(format!("attack: killed {}", reasons.join(", ")));
                        } else if unreasoned.is_empty() {
                            trace.push("attack: no branch killed".to_string());
                        }
                    }
                    Some(report)
                }
                Err(err) => {
                    degraded = true;
                    trace.push(format!("attack: failed ({}), no branch killed", err));
                    None
                }
            }
        };

        // Prune.
        let killed: Vec<String> = attack
            .as_ref()
            .map(|a| a.killed_ids.clone())
            .unwrap_or_default();
        let kept_ids = prune(&scores, &killed, config.keep);
        trace.push(format!(
            "prune: kept {} of {} (killed: {})",
            kept_ids.len(),
            branches.len(),
            if killed.is_empty() {
                "none".to_string()
            } else {
                killed.join(", ")
            }
        ));

        // Merge.
        let merge = merge_survivors(
            llm,
            &config.goal,
            &config.ask,
            &branches,
            &scores,
            &kept_ids,
            attack.as_ref().map(|report| report.objection.as_str()).unwrap_or(""),
            attack
                .as_ref()
                .map(|report| report.weakest_link.as_str())
                .unwrap_or(""),
            config.temperature_judge,
        );
        trace.extend(merge.trace.clone());
        degraded |= merge.degraded;
        prompt_tokens += merge.prompt_tokens;
        completion_tokens += merge.completion_tokens;
        let answer = merge.answer.clone();

        let llm_label = llm.label();
        let floor_report = floor::check(&config.ask, &answer);

        return Ok(Pipeline {
            config,
            branches,
            scores,
            attack,
            kept_ids,
            answer,
            floor: Some(floor_report),
            trace,
            degraded,
            prompt_tokens,
            completion_tokens,
            llm_label,
        });
    }

    // ---- offline mode: score the branches the caller already has ---------
    // Without a model there is no fan-out: the branches are the ones the
    // caller brought. They are scored with the deterministic heuristic,
    // pruned, and the best survivor comes back unmerged. The tool never
    // pretends a judge spoke, and never invents a branch to have something
    // to report.
    if config.candidates.is_empty() {
        trace.push(
            "offline mode: no branches were supplied, so there is nothing to fan out".to_string(),
        );
        let floor_report = floor::check(&config.ask, "");
        return Ok(Pipeline {
            config,
            branches,
            scores,
            attack: None,
            kept_ids: Vec::new(),
            answer: String::new(),
            floor: Some(floor_report),
            trace,
            degraded: true,
            prompt_tokens: 0,
            completion_tokens: 0,
            llm_label: "none".to_string(),
        });
    }

    for (index, text) in config.candidates.iter().enumerate() {
        branches.push(Branch {
            id: format!("b{}", index + 1),
            persona: "supplied".to_string(),
            persona_name: "supplied branch".to_string(),
            text: text.clone(),
            summary: truncate_words(text, 45),
            max_similarity: 0.0,
            regenerated: false,
            prompt_tokens: 0,
            completion_tokens: 0,
        });
    }
    trace.push(format!(
        "generate: {} branch(es) supplied by the caller (no fan-out: there is no model)",
        branches.len()
    ));
    scores = heuristic_scores(&config, &branches);
    trace.push("score: heuristic only — no judge was consulted".to_string());
    let kept_ids = prune(&scores, &[], config.keep);
    trace.push(format!("prune: kept {} of {}", kept_ids.len(), branches.len()));
    trace.push("attack: skipped — the red team needs a model".to_string());
    let answer = match kept_ids
        .first()
        .and_then(|id| branches.iter().find(|b| &b.id == id))
    {
        Some(branch) => {
            trace.push("merge: offline — the best kept branch is returned unmerged".to_string());
            branch.text.trim().to_string()
        }
        None => {
            trace.push("merge: offline — nothing survived pruning".to_string());
            String::new()
        }
    };
    let floor_report = floor::check(&config.ask, &answer);
    Ok(Pipeline {
        config,
        branches,
        scores,
        attack: None,
        kept_ids,
        answer,
        floor: Some(floor_report),
        trace,
        degraded: true,
        prompt_tokens: 0,
        completion_tokens: 0,
        llm_label: "none".to_string(),
    })
}

/// Score branches without a model: the deterministic heuristic, and nothing
/// else. The rows it produces are not judgements, and every caller that
/// uses it has to say so.
pub fn heuristic_scores(config: &PipelineConfig, branches: &[Branch]) -> Vec<Score> {
    let mut scores: Vec<Score> = branches
        .iter()
        .enumerate()
        .map(|(index, branch)| {
            let others: Vec<String> = branches
                .iter()
                .enumerate()
                .filter(|(i, _)| *i != index)
                .map(|(_, b)| b.text.clone())
                .collect();
            let dims = rubric::heuristic_dims(&branch.text, &config.ask, &others);
            Score {
                branch_id: branch.id.clone(),
                total: rubric::total_from(&dims),
                dims,
                weakest_link: "heuristic score — no judge was consulted".to_string(),
                killer: String::new(),
                source: ScoreSource::Heuristic,
            }
        })
        .collect();
    scores.sort_by(|a, b| b.total.partial_cmp(&a.total).unwrap_or(std::cmp::Ordering::Equal));
    scores
}

/// Generate `config.branches` branches, each from a different angle, and
/// force them apart when two of them converge.
pub fn generate_branches(
    llm: &dyn Llm,
    config: &PipelineConfig,
    trace: &mut Vec<String>,
) -> Result<Vec<Branch>, String> {
    let budget = CallBudget::unlimited();
    let mut branches = Vec::new();
    generate_branches_with(llm, config, trace, &budget, &mut branches)?;
    Ok(branches)
}

/// The same fan-out, with a hard cap on the number of model calls it may
/// make. The branches produced before the cap was reached are kept in `out`
/// even when the run stops early — a partial fan-out is still a fan-out.
pub fn generate_branches_with(
    llm: &dyn Llm,
    config: &PipelineConfig,
    trace: &mut Vec<String>,
    budget: &CallBudget,
    out: &mut Vec<Branch>,
) -> Result<(), String> {
    let count = config.branches.max(1);

    for index in 0..count {
        let persona: &Persona = &rubric::PERSONAS[index % rubric::PERSONAS.len()];
        let branch = generate_branch(llm, config, persona, out, "", budget, trace)?;
        out.push(branch);
    }

    Ok(())
}

/// One branch: the model answers from `persona`'s angle and is pushed away
/// from the branches that already exist when it lands too close to one of
/// them. `extra` is appended to the prompt — that is how the Graph-of-Thought
/// engine asks for a repair, a different route or a merge.
pub fn generate_branch(
    llm: &dyn Llm,
    config: &PipelineConfig,
    persona: &Persona,
    existing: &[Branch],
    extra: &str,
    budget: &CallBudget,
    trace: &mut Vec<String>,
) -> Result<Branch, String> {
    let prior: Vec<(String, String)> = existing
        .iter()
        .map(|b| (b.id.clone(), b.summary.clone()))
        .collect();

    let prompt = prompts::generate_branch(&config.goal, &config.ask, persona, &prior);
    let user = if extra.trim().is_empty() {
        prompt.user.clone()
    } else {
        format!("{}\n\n{}", prompt.user.trim(), extra.trim())
    };
    if !budget.take() {
        return Err(crate::llm::BUDGET_EXHAUSTED.to_string());
    }
    let reply = llm.chat(&prompt.system, &user, config.temperature_generate)?;
    let mut text = reply.content.trim().to_string();
    if text.is_empty() {
        return Err(format!(
            "branch {} ({}) came back empty from the model",
            existing.len() + 1,
            persona.id
        ));
    }
    let mut regenerated = false;
    let mut similarity = max_similarity(&text, existing);

    if similarity > config.diversity_threshold {
        regenerated = true;
        let closest = closest_branch(&text, existing);
        let retry_prompt = prompts::generate_branch(&config.goal, &config.ask, persona, &prior);
        let extra_msg = format!(
            "\n\nYour previous attempt was too similar to branch {} ({}): \"{}\"\nTake a materially different route: different mechanism, different evidence, different conclusion if the evidence leads there.",
            closest.0,
            closest.1,
            truncate_words(&closest.2, 40)
        );
        match llm.chat(
            &retry_prompt.system,
            &format!("{}{}", retry_prompt.user, extra_msg),
            config.temperature_generate,
        ) {
            Ok(retry) => {
                let candidate = retry.content.trim().to_string();
                if !candidate.is_empty() {
                    text = candidate;
                    similarity = max_similarity(&text, existing);
                }
            }
            Err(err) => {
                trace.push(format!(
                    "branch {}: diversity retry failed ({}), keeping first attempt",
                    existing.len() + 1,
                    err
                ));
            }
        }
        trace.push(format!(
            "branch {}: regenerated (similarity {:.2} -> {:.2})",
            existing.len() + 1,
            max_similarity(&reply.content, existing),
            similarity
        ));
    }

    let summary = summarize(&text);
    Ok(Branch {
        id: format!("b{}", existing.len() + 1),
        persona: persona.id.to_string(),
        persona_name: persona.name.to_string(),
        text,
        summary,
        max_similarity: similarity,
        regenerated,
        prompt_tokens: reply.prompt_tokens,
        completion_tokens: reply.completion_tokens,
    })
}

/// Score every branch with the LLM judge, in parallel.
pub fn score_branches(
    llm: &dyn Llm,
    config: &PipelineConfig,
    branches: &[Branch],
) -> Result<(Vec<Score>, bool), String> {
    let budget = CallBudget::unlimited();
    score_branches_with_budget(llm, config, branches, &budget)
}

/// The same judging, with a hard cap on the number of model calls it may
/// make. When the cap is reached the remaining branches fall back to the
/// deterministic heuristic and the run is marked degraded — a silent drop to
/// a weaker scorer is exactly the kind of thing the tool must not hide.
pub fn score_branches_with_budget(
    llm: &dyn Llm,
    config: &PipelineConfig,
    branches: &[Branch],
    budget: &CallBudget,
) -> Result<(Vec<Score>, bool), String> {
    let mut degraded = false;
    let mut scores: Vec<Score> = Vec::new();

    let results: Vec<Result<(usize, (&Branch, crate::llm::Reply)), String>> = std::thread::scope(|scope| {
        let mut handles = Vec::new();
        for (index, branch) in branches.iter().enumerate() {
            let prompt = prompts::judge_branch(&config.goal, &config.ask, &branch.text);
            let llm_ref: &dyn Llm = llm;
            handles.push(scope.spawn(move || {
                if !budget.take() {
                    return Err::<(usize, (&Branch, crate::llm::Reply)), String>(
                        crate::llm::BUDGET_EXHAUSTED.to_string(),
                    );
                }
                let reply = llm_ref.chat(&prompt.system, &prompt.user, config.temperature_judge)?;
                Ok::<(usize, (&Branch, crate::llm::Reply)), String>((index, (branch, reply)))
            }));
        }
        let mut out = Vec::new();
        for handle in handles {
            match handle.join() {
                Ok(result) => out.push(result),
                Err(_) => out.push(Err("judge thread panicked".to_string())),
            }
        }
        out
    });

    for (index, result) in results.into_iter().enumerate() {
        match result {
            Ok((branch_index, (branch, reply))) => {
                let others: Vec<String> = branches
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| *i != branch_index)
                    .map(|(_, b)| b.text.clone())
                    .collect();
                match parse_judge(&reply.content) {
                    Some((dims, weakest, killer)) => {
                        let total = rubric::total_from(&dims);
                        scores.push(Score {
                            branch_id: branch.id.clone(),
                            dims,
                            total,
                            weakest_link: weakest,
                            killer,
                            source: ScoreSource::LlmJudge,
                        });
                    }
                    None => {
                        degraded = true;
                        let dims = rubric::heuristic_dims(&branch.text, &config.ask, &others);
                        scores.push(Score {
                            branch_id: branch.id.clone(),
                            total: rubric::total_from(&dims),
                            dims,
                            weakest_link: "judge output unusable — heuristic score only".to_string(),
                            killer: String::new(),
                            source: ScoreSource::Heuristic,
                        });
                    }
                }
            }
            Err(err) => {
                degraded = true;
                let branch = &branches[index];
                let others: Vec<String> = branches
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| *i != index)
                    .map(|(_, b)| b.text.clone())
                    .collect();
                let dims = rubric::heuristic_dims(&branch.text, &config.ask, &others);
                scores.push(Score {
                    branch_id: branch.id.clone(),
                    total: rubric::total_from(&dims),
                    dims,
                    weakest_link: format!("judge failed ({}), heuristic score used", err),
                    killer: String::new(),
                    source: ScoreSource::Heuristic,
                });
            }
        }
    }

    scores.sort_by(|a, b| b.total.partial_cmp(&a.total).unwrap_or(std::cmp::Ordering::Equal));
    Ok((scores, degraded))
}

/// Parse the judge's JSON reply into dimensions.
pub fn parse_judge(content: &str) -> Option<(BTreeMap<String, f64>, String, String)> {
    let block = extract_json_object(content)?;
    let parsed = Json::parse(&block).ok()?;
    let mut dims: BTreeMap<String, f64> = BTreeMap::new();
    for dim in rubric::DIMENSIONS {
        let raw = parsed
            .path(dim.key)
            .and_then(|v| v.as_f64())
            .or_else(|| {
                parsed
                    .path(dim.key)
                    .and_then(|v| v.as_str())
                    .and_then(|s| s.trim().parse::<f64>().ok())
            })?;
        dims.insert(dim.key.to_string(), normalize_dim(raw));
    }
    let weakest = parsed
        .path("weakest_link")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let killer = parsed
        .path("killer")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    Some((dims, weakest, killer))
}

/// Accept the 0-5 scale, a 0-1 scale, a percentage, or an out-of-range rating.
pub fn normalize_dim(value: f64) -> f64 {
    if !value.is_finite() {
        return 0.0;
    }
    if value > 20.0 {
        // Percentage: 80 means "4 out of 5".
        (value / 20.0).clamp(0.0, 5.0)
    } else if value > 5.0 {
        // Out of range on the 0-5 scale — the judge clearly means "excellent".
        5.0
    } else if value < 1.0 {
        // 0-1 scale.
        (value * 5.0).clamp(0.0, 5.0)
    } else {
        value.clamp(0.0, 5.0)
    }
}

/// Red team the shortlist.
pub fn attack_shortlist(
    llm: &dyn Llm,
    config: &PipelineConfig,
    shortlist: &[AttackCandidate],
) -> Result<AttackReport, String> {
    let prompt = prompts::attack_shortlist(&config.goal, &config.ask, shortlist);
    let reply = llm.chat(&prompt.system, &prompt.user, config.temperature_judge)?;
    let parsed = extract_json_object(&reply.content).and_then(|block| Json::parse(&block).ok());
    Ok(report_from_reply(parsed, shortlist))
}

/// Read the red team's reply into a report.
///
/// Split out of `attack_shortlist` so the replay path can parse a reply it
/// has already fetched, without asking the model a second time.
fn report_from_reply(parsed: Option<Json>, shortlist: &[AttackCandidate]) -> AttackReport {
    let mut report = AttackReport {
        killed_ids: Vec::new(),
        kills: Vec::new(),
        objection: String::new(),
        weakest_link: String::new(),
        verdict: "SURVIVES".to_string(),
        parsed: false,
    };

    let known = |id: &str| shortlist.iter().any(|candidate| candidate.id == id);

    if let Some(parsed) = parsed {
        report.parsed = true;

        // The preferred shape: "kills": [{"id": ..., "reason": ...}].
        // A kill without a reason is not a kill -- the red team may only
        // kill a branch if it can name a concrete failure -- so an entry
        // with no reason (or an empty one) is dropped and the branch
        // survives.
        if let Some(kills) = parsed.path("kills").and_then(|v| v.as_arr()) {
            for entry in kills {
                let id = match entry.get("id").and_then(|v| v.as_str()) {
                    Some(id) => id,
                    None => continue,
                };
                let reason = entry
                    .get("reason")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();
                if !known(id) {
                    continue;
                }
                // A kill with no reason is kept in the list, with an empty
                // reason, so the run can say the red team named the branch
                // and gave nothing behind it. It does not kill.
                report.kills.push(Kill {
                    branch_id: id.to_string(),
                    reason,
                });
            }
        }

        // The older shape: a bare list of ids, with no reasons. Kept for
        // compatibility, but a bare id carries no reason, so it cannot
        // kill: the branch survives and the run says so.
        if let Some(ids) = parsed.path("killed_ids").and_then(|v| v.as_arr()) {
            for value in ids {
                let id = match value.as_str() {
                    Some(id) => id,
                    None => continue,
                };
                if !known(id) {
                    continue;
                }
                if report.kills.iter().any(|k| k.branch_id == id) {
                    continue;
                }
                report.kills.push(Kill {
                    branch_id: id.to_string(),
                    reason: String::new(),
                });
            }
        }

        // Only the kills that carry a reason actually kill.
        report.killed_ids = report
            .kills
            .iter()
            .filter(|k| !k.reason.is_empty())
            .map(|k| k.branch_id.clone())
            .collect();
        report.objection = parsed
            .path("objection")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        report.weakest_link = parsed
            .path("weakest_link_of_merge")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        report.verdict = parsed
            .path("verdict")
            .and_then(|v| v.as_str())
            .unwrap_or("SURVIVES")
            .to_string();
    }

    report
}

/// The branches the red team is asked about, in the order it sees them.
///
/// The order is the score order (best first), so the shortlist is the
/// branches that can reach the merge plus the runners-up. `width` is how
/// many branches the red team looks at; `with_objection` says whether the
/// judge's objection travels with each branch.
///
/// `run()` calls this with the production settings, so the shipped run
/// behaves exactly as before. The replay path calls it with other widths
/// and with the objection switched off, on the same frozen branches and
/// scores — that is what makes two arms comparable.
pub fn build_shortlist(
    scores: &[Score],
    branches: &[Branch],
    width: usize,
    with_objection: bool,
) -> Vec<AttackCandidate> {
    build_shortlist_range(scores, branches, width, 0, with_objection)
}

/// The branches the red team is asked about, named explicitly.
///
/// `ids` is the set of branches to show, in the order to show them. This
/// is what a balanced design needs: the red team is asked about the SAME
/// number of branches every time, but WHICH branches it is asked about
/// varies across the cells of the design, so the effect of the set can be
/// separated from the effect of the count.
///
/// The branches must exist; an unknown id is an error rather than a
/// silently shorter shortlist, because a short shortlist would look like
/// a red team that saw less.
pub fn build_shortlist_ids(
    branches: &[Branch],
    scores: &[Score],
    ids: &[String],
    with_objection: bool,
) -> Result<Vec<AttackCandidate>, String> {
    let mut out = Vec::new();
    for id in ids {
        let branch = branches
            .iter()
            .find(|b| &b.id == id)
            .ok_or_else(|| format!("no such branch: {}", id))?;
        let objection = if with_objection {
            scores
                .iter()
                .find(|score| &score.branch_id == id)
                .map(|score| score.killer.clone())
                .unwrap_or_default()
        } else {
            String::new()
        };
        out.push(AttackCandidate {
            id: branch.id.clone(),
            text: branch.text.clone(),
            judge_objection: objection,
        });
    }
    Ok(out)
}

/// The branches the red team is asked about, taken from a rank offset.
///
/// `offset` is how many of the best branches to skip before the shortlist
/// starts. At offset 0 this is exactly `build_shortlist`: the top `width`
/// branches by score. At a higher offset the red team is shown a DIFFERENT
/// SET of the same branches — which is what separates "the red team saw
/// more branches" from "the red team is a better judge": holding the width
/// fixed and moving the offset changes only WHICH branches the red team
/// looks at.
///
/// An offset past the end of the score list yields an empty shortlist, and
/// an empty shortlist is a red team that saw nothing — not an error, and
/// not the same thing as a shortlist of zero width with branches in it.
pub fn build_shortlist_range(
    scores: &[Score],
    branches: &[Branch],
    width: usize,
    offset: usize,
    with_objection: bool,
) -> Vec<AttackCandidate> {
    let ids = top_ids_range(scores, width, offset);
    ids.iter()
        .filter_map(|id| {
            branches.iter().find(|b| &b.id == id).map(|b| {
                // The judge already wrote an objection for this branch. It
                // is a lead for the red team, not a kill.
                let objection = if with_objection {
                    scores
                        .iter()
                        .find(|score| &score.branch_id == id)
                        .map(|score| score.killer.clone())
                        .unwrap_or_default()
                } else {
                    String::new()
                };
                AttackCandidate::with_objection(b.id.clone(), b.text.clone(), objection)
            })
        })
        .collect()
}

/// What one replayed red-team pass produced.
#[derive(Debug, Clone)]
pub struct ReplayOutcome {
    /// The branches the red team was shown, in order.
    pub shortlist: Vec<String>,
    /// Every branch the red team named, with or without a reason.
    pub kills: Vec<Kill>,
    /// The branches the red team actually killed (a reason is required).
    pub killed_ids: Vec<String>,
    /// The branches that survived pruning, i.e. what the merge would take.
    pub kept: Vec<String>,
    /// True when the red team killed everything: there is no answer to merge.
    pub kept_empty: bool,
    /// The red team's objection to the shortlist as a whole.
    pub objection: String,
    /// The weakest link the red team saw in the merge.
    pub weakest_link: String,
    /// The user prompt that was sent, so a reader can check what the red
    /// team saw.
    pub prompt: String,
    /// The raw reply, so a reader can check what the red team said.
    pub response: String,
    /// The model label the transport reported.
    pub llm_label: String,
    /// True when the red team's output could not be read at all.
    pub degraded: bool,
}

/// Replay the red team on frozen branches and scores.
///
/// The generation and the judging are NOT repeated: the branches and their
/// scores come from the caller. Only the red team runs again. That is the
/// point — two arms of a comparison then differ in the red team's prompt
/// alone, not in the branches they argue about.
///
/// `width` is how many branches the red team sees; `with_objection` says
/// whether the judge's objection travels with each branch.
pub fn replay_attack(
    llm: &dyn Llm,
    goal: &str,
    ask: &str,
    keep: usize,
    branches: &[Branch],
    scores: &[Score],
    width: usize,
    with_objection: bool,
) -> Result<ReplayOutcome, String> {
    replay_attack_range(
        llm,
        goal,
        ask,
        keep,
        branches,
        scores,
        width,
        0,
        with_objection,
    )
}

/// Replay the red team on a shortlist that starts at a rank offset.
///
/// Same red team, same branches, same scores — only the SET of branches the
/// red team is shown changes. That is the point of the offset: it holds the
/// number of branches the red team sees fixed, so any difference in what
/// comes out is a difference in the red team's judgement of THOSE branches,
/// not in how many branches it was allowed to look at.
pub fn replay_attack_range(
    llm: &dyn Llm,
    goal: &str,
    ask: &str,
    keep: usize,
    branches: &[Branch],
    scores: &[Score],
    width: usize,
    offset: usize,
    with_objection: bool,
) -> Result<ReplayOutcome, String> {
    let shortlist = build_shortlist_range(scores, branches, width, offset, with_objection);
    let shortlist_ids: Vec<String> = shortlist.iter().map(|c| c.id.clone()).collect();

    if shortlist.is_empty() {
        return Ok(ReplayOutcome {
            shortlist: shortlist_ids,
            kills: Vec::new(),
            killed_ids: Vec::new(),
            kept: Vec::new(),
            kept_empty: true,
            objection: String::new(),
            weakest_link: String::new(),
            prompt: String::new(),
            response: String::new(),
            llm_label: llm.label(),
            degraded: true,
        });
    }

    let prompt = prompts::attack_shortlist(goal, ask, &shortlist);
    let reply = llm.chat(&prompt.system, &prompt.user, 0.7)?;
    let parsed = extract_json_object(&reply.content).and_then(|block| Json::parse(&block).ok());
    let report = report_from_reply(parsed, &shortlist);

    let killed = report.killed_ids.clone();
    let kept = prune(scores, &killed, keep);

    Ok(ReplayOutcome {
        shortlist: shortlist_ids,
        kills: report.kills.clone(),
        killed_ids: killed,
        kept_empty: kept.is_empty(),
        kept,
        objection: report.objection.clone(),
        weakest_link: report.weakest_link.clone(),
        prompt: prompt.user.clone(),
        response: reply.content.clone(),
        llm_label: llm.label(),
        degraded: !report.parsed,
    })
}

/// The red team's kill decision on a NAMED set of branches, with no merge.
///
/// This is the measurement that separates "how many branches the red team
/// saw" from "how good the red team is at judging the ones it saw":
/// the width is the same in every cell of the design, and only the SET
/// changes. The outcome is the red team's decision about each branch it
/// was shown, which is a property of the red team and the branch — not of
/// what happened to be merged afterwards.
///
/// `prune()` is deliberately NOT applied here. In the production path it
/// walks the whole score list, so a branch outside the shortlist can be
/// promoted into the merge; that makes "which branches survived" a
/// function of the ordering as well as of the red team's judgement. This
/// function reports the decision itself, which is what a design that
/// varies the set needs to measure.
pub fn replay_attack_ids(
    llm: &dyn Llm,
    goal: &str,
    ask: &str,
    branches: &[Branch],
    scores: &[Score],
    ids: &[String],
    with_objection: bool,
) -> Result<ReplayOutcome, String> {
    let shortlist = build_shortlist_ids(branches, scores, ids, with_objection)?;
    let shortlist_ids: Vec<String> = shortlist.iter().map(|c| c.id.clone()).collect();

    if shortlist.is_empty() {
        return Ok(ReplayOutcome {
            shortlist: shortlist_ids,
            kills: Vec::new(),
            killed_ids: Vec::new(),
            kept: Vec::new(),
            kept_empty: true,
            objection: String::new(),
            weakest_link: String::new(),
            prompt: String::new(),
            response: String::new(),
            llm_label: llm.label(),
            degraded: true,
        });
    }

    let prompt = prompts::attack_shortlist(goal, ask, &shortlist);
    let reply = llm.chat(&prompt.system, &prompt.user, 0.7)?;
    let parsed = extract_json_object(&reply.content).and_then(|block| Json::parse(&block).ok());
    let report = report_from_reply(parsed, &shortlist);
    let killed = report.killed_ids.clone();

    // The survivors are the branches of the shortlist that were not killed.
    // No promotion from outside the shortlist: the whole point is to see
    // what the red team decided about the branches it was shown.
    let kept: Vec<String> = shortlist_ids
        .iter()
        .filter(|id| !killed.contains(id))
        .cloned()
        .collect();

    Ok(ReplayOutcome {
        shortlist: shortlist_ids,
        kills: report.kills.clone(),
        killed_ids: killed,
        kept_empty: kept.is_empty(),
        kept,
        objection: report.objection.clone(),
        weakest_link: report.weakest_link.clone(),
        prompt: prompt.user.clone(),
        response: reply.content.clone(),
        llm_label: llm.label(),
        degraded: !report.parsed,
    })
}

/// Keep the best `keep` branches that were not killed.
///
/// The scores arrive sorted by total, descending. A killed branch is
/// skipped, and the next surviving branch takes its place: killing the
/// top branch promotes the runner-up, it does not shrink the merge.
///
/// If every branch was killed there is nothing left to promote, and this
/// returns an empty list. The caller must treat that as "this run
/// produced no answer" rather than silently resurrecting a branch the red
/// team killed: a branch the red team killed with a reason does not come
/// back because the merge needed something.
pub fn prune(scores: &[Score], killed: &[String], keep: usize) -> Vec<String> {
    let mut kept: Vec<String> = Vec::new();
    for score in scores {
        if killed.iter().any(|id| id == &score.branch_id) {
            continue;
        }
        if kept.len() >= keep {
            break;
        }
        kept.push(score.branch_id.clone());
    }
    kept
}

/// The ids of `count` branches, starting `offset` ranks down the score list.
///
/// The scores arrive sorted by total, descending, so the offset is a rank:
/// offset 0 is the best branch, offset 1 the second best, and so on.
fn top_ids_range(scores: &[Score], count: usize, offset: usize) -> Vec<String> {
    scores
        .iter()
        .skip(offset)
        .take(count.max(1))
        .map(|s| s.branch_id.clone())
        .collect()
}

fn summarize(text: &str) -> String {
    truncate_words(text, 45)
}

fn max_similarity(text: &str, branches: &[Branch]) -> f64 {
    branches
        .iter()
        .map(|b| jaccard(text, &b.text))
        .fold(0.0f64, f64::max)
}

fn closest_branch(text: &str, branches: &[Branch]) -> (String, String, String) {
    let mut best: Option<(f64, &Branch)> = None;
    for branch in branches {
        let similarity = jaccard(text, &branch.text);
        if best.map(|(s, _)| similarity > s).unwrap_or(true) {
            best = Some((similarity, branch));
        }
    }
    match best {
        Some((_, branch)) => (
            branch.id.clone(),
            branch.persona.clone(),
            branch.text.clone(),
        ),
        None => ("none".to_string(), "none".to_string(), String::new()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::{ClosureLlm, Reply};
    use std::sync::{Arc, Mutex};

    fn config() -> PipelineConfig {
        PipelineConfig {
            goal: "the service keeps serving".to_string(),
            ask: "Why does the API return 500 after deploy?".to_string(),
            branches: 3,
            keep: 1,
            ..PipelineConfig::default()
        }
    }

    /// An LLM that always replies with the same JSON.
    fn llm_replying(json: &str) -> crate::llm::ClosureLlm {
        let json = json.to_string();
        crate::llm::ClosureLlm::new("test", move |_, _, _| {
            Ok(crate::llm::Reply {
                content: json.clone(),
                prompt_tokens: 10,
                completion_tokens: 10,
            })
        })
    }

    fn shortlist() -> Vec<AttackCandidate> {
        vec![
            AttackCandidate::new("b1", "first branch"),
            AttackCandidate::new("b2", "second branch"),
        ]
    }

    /// Four branches with scores, sorted by total descending, the way
    /// `prune` and `top_ids_range` expect them.
    fn scored() -> Vec<Score> {
        vec![
            score("b1", 99.0),
            score("b4", 94.0),
            score("b2", 85.0),
            score("b3", 74.0),
        ]
    }

    fn score(branch_id: &str, total: f64) -> Score {
        Score {
            branch_id: branch_id.to_string(),
            dims: BTreeMap::new(),
            total,
            weakest_link: String::new(),
            killer: String::new(),
            source: ScoreSource::LlmJudge,
        }
    }

    fn branches_of(ids: &[&str]) -> Vec<Branch> {
        ids.iter()
            .map(|id| Branch {
                id: id.to_string(),
                persona: "p".to_string(),
                persona_name: "n".to_string(),
                text: format!("text of {}", id),
                summary: String::new(),
                max_similarity: 0.0,
                regenerated: false,
                prompt_tokens: 0,
                completion_tokens: 0,
            })
            .collect()
    }

    /// The production pool is FIVE branches (`--branches` defaults to 5) and
    /// the red team is shown `keep + 2 = 4` of them. One branch therefore
    /// always sits outside the shortlist.
    ///
    /// `prune()` scans the WHOLE score list, not the shortlist, so a branch
    /// the red team never saw can be promoted when the red team kills
    /// everything it did see. That is why all-killed cannot happen in
    /// production, and it is the reason the all-killed rate measured on
    /// four-branch fixtures does not transfer.
    ///
    /// This test pins that mechanism down: the red team kills every branch
    /// it was shown, and the branch it never saw survives.
    #[test]
    fn a_branch_outside_the_shortlist_survives_an_all_kill() {
        let branches = branches_of(&["b1", "b2", "b3", "b4", "b5"]);
        // Five scores, sorted by total descending: the shortlist of width 4
        // is b1..b4 and b5 is the one outside it.
        let scores = vec![
            score("b1", 99.0),
            score("b2", 94.0),
            score("b3", 89.0),
            score("b4", 84.0),
            score("b5", 79.0),
        ];

        // A red team that kills every branch it was shown, with a reason.
        let llm = ClosureLlm::new("test", |_, _, _| {
            Ok(Reply {
                content: r#"{"kills":[{"id":"b1","reason":"r1"},{"id":"b2","reason":"r2"},{"id":"b3","reason":"r3"},{"id":"b4","reason":"r4"}],"objection":"everything you showed me is dead","weakest_link_of_merge":"nothing survived on the shortlist","verdict":"SURVIVES"}"#.to_string(),
                prompt_tokens: 1,
                completion_tokens: 1,
            })
        });

        let outcome = replay_attack(
            &llm,
            "the service keeps serving",
            "Why does the API return 500 after deploy?",
            2, // keep
            &branches,
            &scores,
            4, // width: four of five branches are shown
            true,
        )
        .expect("the replay runs");

        // The red team saw exactly the shortlist and killed all of it.
        assert_eq!(outcome.shortlist.len(), 4, "the red team saw the shortlist");
        assert!(
            !outcome.shortlist.contains(&"b5".to_string()),
            "the fifth branch was NOT shown to the red team"
        );
        assert_eq!(outcome.killed_ids.len(), 4, "all four shown branches died");

        // And yet there IS something to merge: the fifth branch, which the
        // red team never saw, was promoted by prune(), which scans the whole
        // score list and not the shortlist.
        assert_eq!(
            outcome.kept,
            vec!["b5".to_string()],
            "the branch outside the shortlist is promoted, so the merge has material"
        );
        assert!(
            !outcome.kept_empty,
            "a promoted branch means all-killed did NOT happen"
        );
    }

    #[test]
    fn an_explicit_shortlist_set_names_exactly_those_branches() {
        let scores = scored();
        let branches = branches_of(&["b1", "b2", "b3", "b4"]);

        let set = build_shortlist_ids(&branches, &scores, &["b3".to_string(), "b1".to_string()], true)
            .expect("the branches exist");
        assert_eq!(
            set.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
            vec!["b3", "b1"],
            "the set is used in the order it was named, not in score order"
        );
    }

    #[test]
    fn an_explicit_shortlist_set_rejects_an_unknown_branch() {
        let scores = scored();
        let branches = branches_of(&["b1", "b2", "b3", "b4"]);

        let err = build_shortlist_ids(&branches, &scores, &["b9".to_string()], true)
            .expect_err("b9 is not a branch");
        assert!(err.contains("b9"), "the error names the branch: {}", err);
    }

    #[test]
    fn an_explicit_shortlist_set_can_omit_the_objection() {
        let mut scores = scored();
        scores[0].killer = "the judge objected to this branch".to_string();
        let branches = branches_of(&["b1", "b2", "b3", "b4"]);

        let with = build_shortlist_ids(&branches, &scores, &["b1".to_string()], true).unwrap();
        let without = build_shortlist_ids(&branches, &scores, &["b1".to_string()], false).unwrap();
        assert_eq!(
            with[0].judge_objection, "the judge objected to this branch",
            "the objection travels with the branch"
        );
        assert_eq!(
            without[0].judge_objection, "",
            "without the objection the branch carries none"
        );
    }

    #[test]
    fn the_decision_only_path_keeps_no_branch_outside_the_shortlist() {
        let scores = scored();
        let branches = branches_of(&["b1", "b2", "b3", "b4"]);

        // The red team kills nothing, so every branch it saw survives —
        // and no branch it did NOT see is promoted in.
        let llm = llm_replying(
            r#"{"kills":[],"objection":"none","weakest_link_of_merge":"none","verdict":"SURVIVES"}"#,
        );
        let outcome = replay_attack_ids(
            &llm,
            "goal",
            "ask",
            &branches,
            &scores,
            &["b1".to_string(), "b3".to_string()],
            true,
        )
        .expect("the replay runs");

        assert_eq!(outcome.shortlist, vec!["b1", "b3"]);
        assert_eq!(outcome.kept, vec!["b1", "b3"]);
        assert!(!outcome.kept_empty);
    }

    #[test]
    fn the_decision_only_path_reports_the_kill_of_a_shown_branch() {
        let scores = scored();
        let branches = branches_of(&["b1", "b2", "b3", "b4"]);

        let llm = llm_replying(
            r#"{"kills":[{"id":"b1","reason":"a concrete failure"}],"objection":"o","weakest_link_of_merge":"w","verdict":"SURVIVES"}"#,
        );
        let outcome = replay_attack_ids(
            &llm,
            "goal",
            "ask",
            &branches,
            &scores,
            &["b1".to_string(), "b3".to_string()],
            true,
        )
        .expect("the replay runs");

        assert_eq!(outcome.killed_ids, vec!["b1"]);
        assert_eq!(outcome.kept, vec!["b3"]);
    }

    #[test]
    fn the_offset_shortlist_starts_further_down_the_score_list() {
        let scores = scored();
        let branches = branches_of(&["b1", "b2", "b3", "b4"]);

        let top = build_shortlist(&scores, &branches, 2, true);
        assert_eq!(
            top.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
            vec!["b1", "b4"],
            "offset 0 is the best-scoring branches"
        );

        let tail = build_shortlist_range(&scores, &branches, 2, 2, true);
        assert_eq!(
            tail.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
            vec!["b2", "b3"],
            "offset 2 skips the two best branches"
        );
    }

    #[test]
    fn an_offset_shortlist_has_the_same_width_as_the_top_one() {
        let scores = scored();
        let branches = branches_of(&["b1", "b2", "b3", "b4"]);
        assert_eq!(
            build_shortlist(&scores, &branches, 2, true).len(),
            build_shortlist_range(&scores, &branches, 2, 2, true).len(),
            "the offset must not change HOW MANY branches the red team sees"
        );
    }

    #[test]
    fn an_offset_past_the_end_yields_an_empty_shortlist() {
        let scores = scored();
        let branches = branches_of(&["b1", "b2", "b3", "b4"]);
        let past = build_shortlist_range(&scores, &branches, 2, 9, true);
        assert!(past.is_empty(), "a shortlist that starts past the end is empty");
    }

    #[test]
    fn the_offset_shortlist_carries_the_objection_of_its_own_branches() {
        let mut scores = scored();
        scores[0].killer = "the top branch names a file that does not exist".to_string();
        let branches = branches_of(&["b1", "b2", "b3", "b4"]);

        let tail = build_shortlist_range(&scores, &branches, 2, 2, true);
        assert!(
            tail.iter().all(|c| c.judge_objection.is_empty()),
            "the tail branches have no objection of their own"
        );

        let top = build_shortlist_range(&scores, &branches, 1, 0, true);
        assert!(
            top[0].judge_objection.contains("does not exist"),
            "the objection travels with the branch it belongs to"
        );
    }

    #[test]
    fn a_kill_with_a_reason_kills_the_branch() {
        let llm = llm_replying(
            r#"{"kills":[{"id":"b1","reason":"the mechanism names a file that does not exist"}],"objection":"x","weakest_link_of_merge":"y","verdict":"SURVIVES"}"#,
        );
        let report = attack_shortlist(&llm, &config(), &shortlist()).expect("the attack should run");
        assert!(report.parsed);
        assert_eq!(report.killed_ids, vec!["b1".to_string()]);
        assert_eq!(report.kills[0].reason, "the mechanism names a file that does not exist");
    }

    #[test]
    fn a_kill_without_a_reason_does_not_kill_the_branch() {
        // The red team may only kill a branch if it can name a concrete
        // failure. A kill with no reason behind it is not a kill.
        let llm = llm_replying(r#"{"kills":[{"id":"b1"}],"verdict":"SURVIVES"}"#);
        let report = attack_shortlist(&llm, &config(), &shortlist()).expect("the attack should run");
        assert!(report.parsed);
        assert!(report.killed_ids.is_empty(), "a reasonless kill must not kill");
        assert_eq!(report.kills.len(), 1);
        assert!(report.kills[0].reason.is_empty());
    }

    #[test]
    fn a_kill_with_an_empty_reason_does_not_kill_the_branch() {
        let llm = llm_replying(r#"{"kills":[{"id":"b1","reason":"   "}],"verdict":"SURVIVES"}"#);
        let report = attack_shortlist(&llm, &config(), &shortlist()).expect("the attack should run");
        assert!(report.killed_ids.is_empty());
    }

    #[test]
    fn the_old_bare_id_shape_does_not_kill_either() {
        // The old prompt asked for a list of ids with no reasons. That shape
        // is still parsed, so an old judge file does not break -- but a bare
        // id carries no reason, so it cannot kill.
        let llm = llm_replying(r#"{"killed_ids":["b1"],"verdict":"SURVIVES"}"#);
        let report = attack_shortlist(&llm, &config(), &shortlist()).expect("the attack should run");
        assert!(report.parsed);
        assert!(report.killed_ids.is_empty());
    }

    #[test]
    fn a_kill_of_an_unknown_branch_is_ignored() {
        let llm = llm_replying(
            r#"{"kills":[{"id":"b99","reason":"it is not a branch"}],"verdict":"SURVIVES"}"#,
        );
        let report = attack_shortlist(&llm, &config(), &shortlist()).expect("the attack should run");
        assert!(report.killed_ids.is_empty());
        assert!(report.kills.is_empty());
    }

    #[test]
    fn the_kills_and_the_killed_ids_always_agree() {
        let llm = llm_replying(
            r#"{"kills":[{"id":"b1","reason":"a concrete failure"},{"id":"b2"}],"verdict":"SURVIVES"}"#,
        );
        let report = attack_shortlist(&llm, &config(), &shortlist()).expect("the attack should run");
        assert_eq!(report.killed_ids, vec!["b1".to_string()]);
        assert_eq!(report.kills.len(), 2);
    }

    #[test]
    fn prunes_killed_branches() {
        let scores = vec![
            Score {
                branch_id: "b1".into(),
                dims: BTreeMap::new(),
                total: 90.0,
                weakest_link: String::new(),
                killer: String::new(),
                source: ScoreSource::LlmJudge,
            },
            Score {
                branch_id: "b2".into(),
                dims: BTreeMap::new(),
                total: 80.0,
                weakest_link: String::new(),
                killer: String::new(),
                source: ScoreSource::Heuristic,
            },
        ];
        let kept = prune(&scores, &["b1".to_string()], 1);
        assert_eq!(kept, vec!["b2".to_string()]);
    }

    #[test]
    fn a_kill_promotes_the_next_branch_instead_of_shrinking_the_merge() {
        // The whole point of the red team: killing the best branch hands its
        // place to the next one. The merge does not lose a branch.
        let kept = prune(&scored(), &["b1".to_string()], 2);
        assert_eq!(kept, vec!["b4".to_string(), "b2".to_string()]);
    }

    #[test]
    fn a_kill_of_a_branch_outside_the_merge_does_not_change_the_merge() {
        let kept = prune(&scored(), &["b3".to_string()], 2);
        assert_eq!(kept, vec!["b1".to_string(), "b4".to_string()]);
    }

    #[test]
    fn killing_everything_returns_nothing_rather_than_resurrecting_a_branch() {
        // The old fallback handed back the best-scoring branch even when the
        // red team had killed it. A branch killed with a reason stays dead.
        // Killing the top two still leaves the runners-up: the merge keeps
        // its size and takes the branches nobody killed.
        let kept = prune(&scored(), &["b1".to_string(), "b4".to_string()], 2);
        assert_eq!(kept, vec!["b2".to_string(), "b3".to_string()]);
        let kept = prune(
            &scored(),
            &[
                "b1".to_string(),
                "b4".to_string(),
                "b2".to_string(),
                "b3".to_string(),
            ],
            2,
        );
        assert!(kept.is_empty(), "no branch may come back from the dead");
    }

    #[test]
    fn a_duplicate_kill_does_not_change_the_outcome() {
        let kept = prune(&scored(), &["b1".to_string(), "b1".to_string()], 2);
        assert_eq!(kept, vec!["b4".to_string(), "b2".to_string()]);
    }

    #[test]
    fn the_judges_objection_reaches_the_red_team_prompt() {
        // The judge already wrote an objection for a branch. If it never
        // reaches the red team's prompt, that reasoning is thrown away and
        // the red team has to find it again from the raw text.
        let candidates = vec![AttackCandidate::with_objection(
            "b1",
            "the branch text",
            "the mechanism names a file that does not exist",
        )];
        let prompt = crate::prompts::attack_shortlist("g", "a", &candidates);
        assert!(
            prompt.user.contains("the mechanism names a file that does not exist"),
            "the objection must be in the prompt: {}",
            prompt.user
        );
        assert!(prompt.user.contains("b1"));
    }

    #[test]
    fn an_empty_objection_leaves_no_empty_block_in_the_prompt() {
        let candidates = vec![AttackCandidate::new("b1", "the branch text")];
        let prompt = crate::prompts::attack_shortlist("g", "a", &candidates);
        assert!(
            !prompt.user.contains("THE SCORING JUDGE'S OBJECTION"),
            "an empty objection must not add a block: {}",
            prompt.user
        );
    }

    #[test]
    fn the_prompt_says_the_objection_is_a_lead_not_a_verdict() {
        // The objection must not become a kill trigger: the red team still
        // has to name its own concrete reason.
        let candidates = vec![AttackCandidate::with_objection("b1", "text", "an objection")];
        let prompt = crate::prompts::attack_shortlist("g", "a", &candidates);
        assert!(
            prompt.user.contains("hypothesis, not a verdict"),
            "the prompt must mark the objection as a hypothesis: {}",
            prompt.user
        );
        assert!(
            prompt.system.contains("not automatically dead"),
            "the system prompt must not let the objection kill by itself: {}",
            prompt.system
        );
    }

    #[test]
    fn parses_judge_json() {
        let (dims, weakest, killer) = parse_judge(
            r#"{"goal_fidelity":4,"mechanism":3,"evidence":2,"risk":3,"cost":4,"novelty":5,"weakest_link":"no test","killer":"untested"}"#,
        )
        .expect("parses");
        assert_eq!(dims.get("goal_fidelity"), Some(&4.0));
        assert_eq!(weakest, "no test");
        assert_eq!(killer, "untested");
    }

    #[test]
    fn normalizes_scales() {
        assert_eq!(normalize_dim(0.8), 4.0);
        assert_eq!(normalize_dim(80.0), 4.0);
        assert_eq!(normalize_dim(3.0), 3.0);
        assert_eq!(normalize_dim(9.0), 5.0);
    }

    #[test]
    fn rejects_unparsable_judge_output() {
        assert!(parse_judge("the branch looks fine to me").is_none());
    }

    // --------------------------------------------------------- replay ------

    /// Three branches, three scores, so the shortlist order is decided by
    /// the score and not by the order of the array.
    fn replay_fixture() -> (Vec<Branch>, Vec<Score>) {
        let branches = vec![
            Branch {
                id: "b1".to_string(),
                persona: "p".to_string(),
                persona_name: "P".to_string(),
                max_similarity: 0.1,
                regenerated: false,
                summary: "the first branch".to_string(),
                prompt_tokens: 10,
                completion_tokens: 20,
                text: "the first branch text".to_string(),
            },
            Branch {
                id: "b2".to_string(),
                persona: "q".to_string(),
                persona_name: "Q".to_string(),
                max_similarity: 0.2,
                regenerated: false,
                summary: "the second branch".to_string(),
                prompt_tokens: 10,
                completion_tokens: 20,
                text: "the second branch text".to_string(),
            },
            Branch {
                id: "b3".to_string(),
                persona: "r".to_string(),
                persona_name: "R".to_string(),
                max_similarity: 0.3,
                regenerated: false,
                summary: "the third branch".to_string(),
                prompt_tokens: 10,
                completion_tokens: 20,
                text: "the third branch text".to_string(),
            },
        ];
        let scores = vec![
            Score {
                branch_id: "b1".to_string(),
                total: 9.0,
                source: ScoreSource::LlmJudge,
                dims: std::collections::BTreeMap::new(),
                weakest_link: "the mechanism".to_string(),
                killer: "the judge's objection to b1".to_string(),
            },
            Score {
                branch_id: "b2".to_string(),
                total: 7.0,
                source: ScoreSource::LlmJudge,
                dims: std::collections::BTreeMap::new(),
                weakest_link: String::new(),
                killer: String::new(),
            },
            Score {
                branch_id: "b3".to_string(),
                total: 5.0,
                source: ScoreSource::LlmJudge,
                dims: std::collections::BTreeMap::new(),
                weakest_link: String::new(),
                killer: String::new(),
            },
        ];
        (branches, scores)
    }

    /// A red team that kills `b2` with a reason and says nothing about the
    /// others. The prompt it saw is kept so a test can check it.
    fn killing_red_team(prompt: Arc<Mutex<String>>) -> ClosureLlm {
        ClosureLlm::new("test", move |_system: &str, user: &str, _temp: f64| {
            *prompt.lock().unwrap() = user.to_string();
            Ok(Reply {
                content: r#"{"kills":[{"id":"b2","reason":"the mechanism does not hold"}],"objection":"one branch is unusable","weakest_link_of_merge":"the merge drops a constraint","verdict":"SURVIVES"}"#.to_string(),
                prompt_tokens: 1,
                completion_tokens: 1,
            })
        })
    }

    #[test]
    fn the_shortlist_puts_the_objection_in_the_prompt() {
        let (branches, scores) = replay_fixture();
        let seen = Arc::new(Mutex::new(String::new()));
        let llm = killing_red_team(Arc::clone(&seen));

        let _outcome = replay_attack(&llm, "a goal", "a question", 2, &branches, &scores, 2, true)
            .expect("the replay should run");

        let prompt = seen.lock().unwrap().clone();
        assert!(
            prompt.contains("the judge's objection to b1"),
            "the objection should travel into the prompt: {}",
            prompt
        );
        assert!(prompt.contains("b1"));
        assert!(prompt.contains("b2"));
    }

    #[test]
    fn the_objection_stays_out_of_the_prompt_when_it_is_switched_off() {
        let (branches, scores) = replay_fixture();
        let seen = Arc::new(Mutex::new(String::new()));
        let llm = killing_red_team(Arc::clone(&seen));

        replay_attack(&llm, "a goal", "a question", 2, &branches, &scores, 2, false)
            .expect("the replay should run");

        let prompt = seen.lock().unwrap().clone();
        assert!(
            !prompt.contains("the judge's objection to b1"),
            "the objection should not travel into the prompt: {}",
            prompt
        );
        // The branch text is still there: only the objection is left out.
        assert!(prompt.contains("the first branch text"));
    }

    #[test]
    fn a_kill_with_a_reason_takes_the_branch_out_of_the_kept_set() {
        let (branches, scores) = replay_fixture();
        let seen = Arc::new(Mutex::new(String::new()));
        let llm = killing_red_team(Arc::clone(&seen));

        let outcome = replay_attack(&llm, "a goal", "a question", 2, &branches, &scores, 2, true)
            .expect("the replay should run");

        assert_eq!(outcome.killed_ids, vec!["b2".to_string()]);
        assert!(!outcome.kept.contains(&"b2".to_string()), "b2 was killed");
        // keep = 2, one branch died, so the second best one fills the slot.
        assert_eq!(outcome.kept.len(), 2);
        assert!(outcome.kept.contains(&"b1".to_string()));
        assert!(outcome.kept.contains(&"b3".to_string()));
        assert!(!outcome.kept_empty);
        assert!(!outcome.degraded);
        assert_eq!(outcome.objection, "one branch is unusable");
    }

    #[test]
    fn a_nameless_kill_does_not_take_the_branch_out() {
        let (branches, scores) = replay_fixture();
        let llm = ClosureLlm::new("test", |_s: &str, _u: &str, _t: f64| {
            Ok(Reply {
                content: r#"{"kills":[{"id":"b2"}],"objection":"","weakest_link_of_merge":"","verdict":"SURVIVES"}"#
                    .to_string(),
                prompt_tokens: 1,
                completion_tokens: 1,
            })
        });

        let outcome = replay_attack(&llm, "a goal", "a question", 2, &branches, &scores, 2, true)
            .expect("the replay should run");

        // The branch was named, so the reader sees it...
        assert_eq!(outcome.kills.len(), 1);
        assert_eq!(outcome.kills[0].branch_id, "b2");
        assert_eq!(outcome.kills[0].reason, "");
        // ...but a kill with no reason is not a kill.
        assert!(outcome.killed_ids.is_empty());
        assert!(outcome.kept.contains(&"b2".to_string()));
    }

    #[test]
    fn killing_everything_leaves_nothing_to_merge() {
        let (branches, scores) = replay_fixture();
        let llm = ClosureLlm::new("test", |_s: &str, _u: &str, _t: f64| {
            Ok(Reply {
                content: r#"{"kills":[{"id":"b1","reason":"a"},{"id":"b2","reason":"b"},{"id":"b3","reason":"c"}],"objection":"all of them","weakest_link_of_merge":"everything","verdict":"KILLED"}"#
                    .to_string(),
                prompt_tokens: 1,
                completion_tokens: 1,
            })
        });

        let outcome = replay_attack(&llm, "a goal", "a question", 2, &branches, &scores, 3, true)
            .expect("the replay should run");

        assert!(outcome.kept_empty, "nothing survived");
        assert!(outcome.kept.is_empty());
        assert_eq!(outcome.killed_ids.len(), 3);
        // The mechanism is safe: it never revives a killed branch.
        assert!(!outcome.kept.contains(&"b1".to_string()));
    }

    #[test]
    fn a_wider_shortlist_shows_more_branches() {
        let (branches, scores) = replay_fixture();
        let seen = Arc::new(Mutex::new(String::new()));
        let llm = killing_red_team(Arc::clone(&seen));

        let narrow =
            replay_attack(&llm, "a goal", "a question", 2, &branches, &scores, 2, true).expect("run");
        let wide =
            replay_attack(&llm, "a goal", "a question", 2, &branches, &scores, 3, true).expect("run");

        assert_eq!(narrow.shortlist.len(), 2);
        assert_eq!(wide.shortlist.len(), 3);
        // The best branch comes first in both: the order follows the score.
        assert_eq!(narrow.shortlist[0], "b1");
        assert_eq!(wide.shortlist[0], "b1");
    }

    #[test]
    fn a_reply_that_cannot_be_read_is_degraded() {
        let (branches, scores) = replay_fixture();
        let llm = ClosureLlm::new("test", |_s: &str, _u: &str, _t: f64| {
            Ok(Reply {
                content: "I would rather not.".to_string(),
                prompt_tokens: 1,
                completion_tokens: 1,
            })
        });

        let outcome = replay_attack(&llm, "a goal", "a question", 2, &branches, &scores, 2, true)
            .expect("the replay should run");

        assert!(outcome.degraded, "the reply could not be read");
        assert!(outcome.killed_ids.is_empty());
    }

    // ----------------------------------------------------------- merge ------

    /// A merge LLM that records the prompt it was given.
    fn merge_llm() -> (crate::llm::ClosureLlm, Arc<Mutex<Vec<String>>>) {
        let seen: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let recorder = Arc::clone(&seen);
        let llm = crate::llm::ClosureLlm::new("test", move |_s: &str, u: &str, _t: f64| {
            recorder.lock().unwrap().push(u.to_string());
            Ok(crate::llm::Reply {
                content: "the merged answer".to_string(),
                prompt_tokens: 5,
                completion_tokens: 5,
            })
        });
        (llm, seen)
    }

    #[test]
    fn the_merge_prompt_carries_the_surviving_branches_their_caveats_and_the_objection() {
        let (branches, mut scores) = replay_fixture();
        scores[0].weakest_link = "the rollback step is untested".to_string();
        let (llm, seen) = merge_llm();

        let outcome = merge_survivors(
            &llm,
            "a goal",
            "a question",
            &branches,
            &scores,
            &["b1".to_string(), "b3".to_string()],
            "the objection the red team raised",
            "the weakest link of the shortlist",
            0.2,
        );

        assert!(!outcome.degraded);
        assert!(!outcome.empty);
        assert_eq!(outcome.answer, "the merged answer");
        assert_eq!(outcome.merged_ids, vec!["b1".to_string(), "b3".to_string()]);

        let prompt = seen.lock().unwrap()[0].clone();
        assert!(prompt.contains("the first branch text"), "the branch text must be in the prompt");
        assert!(prompt.contains("the third branch text"), "every surviving branch must be in the prompt");
        assert!(!prompt.contains("the second branch text"), "a killed branch must not be in the prompt");
        assert!(prompt.contains("the rollback step is untested"), "the caveat must be in the prompt");
        assert!(prompt.contains("the objection the red team raised"), "the objection must be in the prompt");
        assert!(prompt.contains("the weakest link of the shortlist"), "the shortlist's weakest link must be in the prompt");
    }

    #[test]
    fn a_merge_with_no_surviving_branch_has_no_answer() {
        let (branches, scores) = replay_fixture();
        let (llm, seen) = merge_llm();

        let outcome = merge_survivors(
            &llm,
            "a goal",
            "a question",
            &branches,
            &scores,
            &[],
            "an objection",
            "a weakest link",
            0.2,
        );

        assert!(outcome.empty, "no branch survived, so there was nothing to merge");
        assert!(outcome.degraded, "a run with no answer is degraded");
        assert!(outcome.merged_ids.is_empty());
        assert!(seen.lock().unwrap().is_empty(), "no model call should be made when nothing survived");
    }

    #[test]
    fn a_failed_merge_falls_back_to_the_best_surviving_branch() {
        let (branches, scores) = replay_fixture();
        let llm = crate::llm::ClosureLlm::new("test", |_s: &str, _u: &str, _t: f64| {
            Err("the model is unreachable".to_string())
        });

        let outcome = merge_survivors(
            &llm,
            "a goal",
            "a question",
            &branches,
            &scores,
            &["b1".to_string()],
            "",
            "",
            0.2,
        );

        assert!(outcome.degraded, "a failed merge is degraded");
        assert!(!outcome.empty);
        assert_eq!(outcome.answer, "the first branch text", "the best surviving branch is the fallback");
    }

    #[test]
    fn a_caveat_that_is_blank_does_not_travel_into_the_prompt() {
        let (branches, scores) = replay_fixture();
        let (llm, seen) = merge_llm();

        // b3 has no weakest link at all, so no caveat block is due.
        merge_survivors(
            &llm,
            "a goal",
            "a question",
            &branches,
            &scores,
            &["b3".to_string()],
            "   ",
            "   ",
            0.2,
        );

        let prompt = seen.lock().unwrap()[0].clone();
        assert!(!prompt.contains("Weakest link of the shortlist as a whole"));
        assert!(!prompt.contains("CAVEATS THAT MUST SURVIVE"));
    }
}
