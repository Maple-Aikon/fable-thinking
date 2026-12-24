//! The rubric: what a branch is judged on, and the branch personas that make
//! the fan-out genuinely diverse.
//!
//! Weights are the protocol's priorities made mechanical: reaching the goal
//! end-state beats elegance, mechanism beats prose, evidence beats confidence.

use std::collections::BTreeMap;

use crate::json::Json;
use crate::util::{contains_any, count_any, jaccard, words};

#[derive(Debug, Clone, Copy)]
pub struct Dimension {
    pub key: &'static str,
    pub weight: f64,
    pub question: &'static str,
}

/// Ordered by weight. The order is also the tie-break order.
pub const DIMENSIONS: &[Dimension] = &[
    Dimension {
        key: "goal_fidelity",
        weight: 0.30,
        question: "Does this branch reach the goal end-state in the world, option-free, or does it stop at a milestone?",
    },
    Dimension {
        key: "mechanism",
        weight: 0.25,
        question: "Is there a checkable causal chain (X causes Y because Z), or only an assertion?",
    },
    Dimension {
        key: "evidence",
        weight: 0.20,
        question: "Are load-bearing facts observed/derived/typed, or asserted as priors?",
    },
    Dimension {
        key: "risk",
        weight: 0.10,
        question: "Does it name the failure mode, the trigger, and what breaks?",
    },
    Dimension {
        key: "cost",
        weight: 0.10,
        question: "Is it proportionate — the cheapest thing that actually works, not gold-plating?",
    },
    Dimension {
        key: "novelty",
        weight: 0.05,
        question: "Does it add something the other branches do not?",
    },
];

pub fn total_from(dims: &BTreeMap<String, f64>) -> f64 {
    let mut total = 0.0;
    let mut weight_sum = 0.0;
    for dim in DIMENSIONS {
        let value = dims.get(dim.key).copied().unwrap_or(0.0).clamp(0.0, 5.0);
        total += value * dim.weight;
        weight_sum += dim.weight;
    }
    if weight_sum == 0.0 {
        0.0
    } else {
        (total / weight_sum) * 20.0 // 0..5 -> 0..100
    }
}

/// Is this a rubric dimension key?
pub fn is_dimension(key: &str) -> bool {
    DIMENSIONS.iter().any(|d| d.key == key)
}

/// Read the dimension values of one score: either a nested `dims` object, or
/// the six rubric keys sitting at the top level (the shape a judge usually
/// returns).
///
/// Two things are errors rather than silent adjustments:
/// - an unknown key inside `dims` — a judge file that spells "goal" instead
///   of "goal_fidelity" would otherwise score every branch as zero on the
///   heaviest dimension while looking perfectly well formed;
/// - a missing dimension — the total is computed from the rubric weights, so
///   a missing dimension counts as zero and the score is quietly deflated.
///
/// An empty result means the file carried no dimensions at all; the caller
/// decides what to say about that.
pub fn read_dims(value: &Json) -> Result<BTreeMap<String, f64>, String> {
    let mut dims: BTreeMap<String, f64> = BTreeMap::new();
    if let Some(Json::Obj(fields)) = value.get("dims") {
        let mut unknown: Vec<&str> = Vec::new();
        for (key, raw) in fields {
            if !is_dimension(key) {
                unknown.push(key.as_str());
                continue;
            }
            match raw.as_f64() {
                Some(number) => {
                    dims.insert(key.clone(), number);
                }
                None => return Err(format!("dimension '{}' is not a number", key)),
            }
        }
        if !unknown.is_empty() {
            unknown.sort();
            return Err(format!(
                "unknown dimension(s): {} — the rubric dimensions are {}",
                unknown.join(", "),
                DIMENSIONS
                    .iter()
                    .map(|d| d.key)
                    .collect::<Vec<&str>>()
                    .join(", ")
            ));
        }
    }
    if dims.is_empty() {
        for dim in DIMENSIONS {
            if let Some(number) = value.get(dim.key).and_then(|v| v.as_f64()) {
                dims.insert(dim.key.to_string(), number);
            }
        }
    }
    if dims.is_empty() {
        return Ok(dims);
    }
    let missing: Vec<&str> = DIMENSIONS
        .iter()
        .map(|d| d.key)
        .filter(|key| !dims.contains_key(*key))
        .collect();
    if !missing.is_empty() {
        return Err(format!(
            "missing dimension(s): {} — every score needs all six",
            missing.join(", ")
        ));
    }
    Ok(dims)
}

/// Bring the dimensions onto the rubric's 0..5 scale.
///
/// A file on a 0..100 scale is rescaled, not clamped. A file that mixes the
/// two scales is an error: rescaling it would multiply the 0..5 values by
/// 0.05 and quietly destroy them.
///
/// Returns whether the values had to be rescaled.
pub fn normalize_dims(dims: &mut BTreeMap<String, f64>) -> Result<bool, String> {
    let over = dims.values().any(|v| *v > 5.0);
    let mixed = dims.values().any(|v| *v > 0.0 && *v <= 5.0);
    if over && mixed {
        return Err(
            "the dimensions mix scales: some are above 5 (a 0..100 scale) and some are between 0 and 5"
                .to_string(),
        );
    }
    if over {
        for value in dims.values_mut() {
            *value = (*value * 0.05).clamp(0.0, 5.0);
        }
    }
    for value in dims.values_mut() {
        *value = value.clamp(0.0, 5.0);
    }
    Ok(over)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScoreSource {
    /// Scored by the LLM judge.
    LlmJudge,
    /// Scored by the deterministic heuristic (no LLM available or judge output unusable).
    Heuristic,
}

impl ScoreSource {
    pub fn label(&self) -> &'static str {
        match self {
            ScoreSource::LlmJudge => "LLM_JUDGE",
            ScoreSource::Heuristic => "HEURISTIC",
        }
    }

    /// What the number attached to this score actually means.
    ///
    /// The judge reads the branch and scores it; the heuristic only counts
    /// markers and lengths. A number from the heuristic is a **formal
    /// signal** -- a shape the text has -- not a verdict on whether the
    /// reasoning is any good. The distinction matters because the two are
    /// easy to read as the same thing: the heuristic can be earned by
    /// pasting the right words into an empty paragraph.
    pub fn meaning(&self) -> &'static str {
        match self {
            ScoreSource::LlmJudge => "judge_assessment",
            ScoreSource::Heuristic => "formal_signal_not_a_verdict",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Score {
    pub branch_id: String,
    pub dims: BTreeMap<String, f64>,
    pub total: f64,
    pub weakest_link: String,
    pub killer: String,
    pub source: ScoreSource,
}

#[derive(Debug, Clone)]
pub struct Persona {
    pub id: &'static str,
    pub name: &'static str,
    pub brief: &'static str,
    pub angle: &'static str,
}

/// Eight deliberately different angles. A fan-out where every branch says the
/// same thing is worse than no fan-out: it manufactures false agreement.
pub const PERSONAS: &[Persona] = &[
    Persona {
        id: "first_principles",
        name: "First principles",
        brief: "Derive the answer from the constraints in front of you. Ignore what is usually done.",
        angle: "State what must be true, then construct the answer from that.",
    },
    Persona {
        id: "mechanism",
        name: "Mechanism tracer",
        brief: "Trace the causal chain step by step with concrete values.",
        angle: "X causes Y because Z. Name the link that could break.",
    },
    Persona {
        id: "contrarian",
        name: "Contrarian",
        brief: "Invert the default assumption and argue the opposite case.",
        angle: "Argue the position a smart dissenter would hold, and where it would win.",
    },
    Persona {
        id: "empirical",
        name: "Empirical",
        brief: "Design the observation that would settle the question.",
        angle: "What do we run, and what result would change the plan?",
    },
    Persona {
        id: "minimal",
        name: "Minimalist",
        brief: "Find the simplest sufficient solution and delete what is not load-bearing.",
        angle: "The cheapest version that actually works.",
    },
    Persona {
        id: "systemic",
        name: "Systemic",
        brief: "Look at second-order effects, incentives, and who pushes back.",
        angle: "What happens after this ships, and to whom.",
    },
    Persona {
        id: "red_team",
        name: "Red team",
        brief: "Assume the plan fails. Find the failure mode, its trigger, and its blast radius.",
        angle: "Kill it if you can. If you cannot, say what you tried.",
    },
    Persona {
        id: "operator",
        name: "Operator",
        brief: "Judge it as the person who must run it: time, cost, reversibility, daily ops.",
        angle: "Time, money, blast radius of a mistake, and how it is operated.",
    },
];

pub fn persona_by_id(id: &str) -> Option<&'static Persona> {
    PERSONAS.iter().find(|p| p.id == id)
}

const MECHANISM_MARKERS: &[&str] = &[
    "because", "therefore", "so that", "leads to", "causes", "->", "→", "hence", "as a result",
    "because of", "nguyên nhân", "vì", "nên", "do đó", "suy ra", "dẫn đến",
];

const EVIDENCE_MARKERS: &[&str] = &[
    "observed", "verified", "measured", "tested", "reproduced", "ran", "log", "output",
    "đã kiểm tra", "đã chạy", "đo", "quan sát",
];

const RISK_MARKERS: &[&str] = &[
    "risk", "fails", "failure", "unless", "if ", "break", "breaks", "worst case", "rollback",
    "rủi ro", "nếu", "lỗi", "hỏng", "đường lui",
];

const COST_MARKERS: &[&str] = &[
    "cheapest", "simplest", "minimal", "least effort", "reversible", "rẻ nhất", "đơn giản nhất",
    "tối thiểu",
];

/// Deterministic scoring used when no LLM judge is available (offline mode,
/// or when the judge's output could not be parsed).
pub fn heuristic_dims(
    branch_text: &str,
    ask: &str,
    other_branch_texts: &[String],
) -> BTreeMap<String, f64> {
    let mut dims: BTreeMap<String, f64> = BTreeMap::new();

    // goal_fidelity: how much of the request's salient detail the branch uses.
    // The coverage rule is the Floor's own, so a branch that uses every
    // detail scores the same here and there.
    let ask_terms = crate::floor::salient_terms(ask);
    let covered = ask_terms
        .iter()
        .filter(|term| crate::floor::term_used(term, branch_text))
        .count();
    let coverage = if ask_terms.is_empty() {
        0.4
    } else {
        covered as f64 / ask_terms.len() as f64
    };
    dims.insert("goal_fidelity".to_string(), (coverage * 5.0).clamp(0.0, 5.0));

    // mechanism: does it carry a causal chain?
    let mechanism_hits = count_any(branch_text, MECHANISM_MARKERS);
    dims.insert("mechanism".to_string(), ((mechanism_hits as f64 / 2.0) * 5.0).clamp(0.0, 5.0));

    // evidence: typed claims and observations.
    let evidence_hits = count_any(branch_text, EVIDENCE_MARKERS);
    dims.insert("evidence".to_string(), (evidence_hits as f64).clamp(0.0, 5.0));

    // risk: named failure modes.
    let risk_hits = count_any(branch_text, RISK_MARKERS);
    dims.insert("risk".to_string(), (risk_hits as f64).clamp(0.0, 5.0));

    // cost: length sanity + proportionality markers.
    let word_count = words(branch_text).len();
    let length_score = if word_count < 30 {
        1.5
    } else if word_count <= 220 {
        4.0
    } else if word_count <= 900 {
        3.0
    } else {
        2.0
    };
    let cost_score: f64 = if contains_any(branch_text, COST_MARKERS) {
        length_score + 0.5
    } else {
        length_score
    };
    dims.insert("cost".to_string(), cost_score.clamp(0.0, 5.0));

    // novelty: distance from the closest sibling branch.
    let max_similarity = other_branch_texts
        .iter()
        .map(|other| jaccard(branch_text, other))
        .fold(0.0f64, f64::max);
    dims.insert("novelty".to_string(), ((1.0 - max_similarity) * 5.0).clamp(0.0, 5.0));

    dims
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weights_sum_to_one() {
        let sum: f64 = DIMENSIONS.iter().map(|d| d.weight).sum();
        assert!((sum - 1.0).abs() < 1e-9, "weights sum to {}", sum);
    }

    #[test]
    fn total_is_percentage_like() {
        let mut dims = BTreeMap::new();
        for dim in DIMENSIONS {
            dims.insert(dim.key.to_string(), 5.0);
        }
        assert!((total_from(&dims) - 100.0).abs() < 1e-6);

        let mut zero = BTreeMap::new();
        for dim in DIMENSIONS {
            zero.insert(dim.key.to_string(), 0.0);
        }
        assert!((total_from(&zero) - 0.0).abs() < 1e-6);
    }

    #[test]
    fn heuristic_prefers_mechanistic_detailed_text() {
        let ask = "Why does the cache expire after 60 minutes?";
        let thin = "The cache expires because of time.";
        let rich = "The cache expires because the TTL is 60 minutes; the eviction worker sweeps keys whose age exceeds it. Verified by reading the config.";
        let dims_thin = heuristic_dims(thin, ask, &[]);
        let dims_rich = heuristic_dims(rich, ask, &[]);
        assert!(total_from(&dims_rich) > total_from(&dims_thin));
    }

    #[test]
    fn novelty_drops_for_duplicate_branches() {
        let a = "the cache expires because the ttl is sixty minutes";
        let dims = heuristic_dims(a, "ttl", &[a.to_string()]);
        assert!(dims.get("novelty").copied().unwrap() < 1.0);
    }

    #[test]
    fn personas_are_distinct() {
        let mut ids: Vec<&str> = PERSONAS.iter().map(|p| p.id).collect();
        ids.sort();
        let count = ids.len();
        ids.dedup();
        assert_eq!(count, ids.len());
        assert!(count >= 6);
    }
}
