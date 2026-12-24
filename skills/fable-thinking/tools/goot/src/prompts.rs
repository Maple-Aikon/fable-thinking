//! Prompt templates for the Graph-of-Operations pipeline.
//!
//! Every prompt asks for structure that can be parsed back: the judge and the
//! red team must return JSON, the branch generator must avoid the angles the
//! sibling branches already took.

use crate::engine::AttackCandidate;
use crate::rubric::Persona;

pub struct Prompt {
    pub system: String,
    pub user: String,
}

fn block(label: &str, body: &str) -> String {
    format!("{}:\n{}\n", label, body.trim())
}

/// Prompt for one branch of the fan-out.
pub fn generate_branch(goal: &str, ask: &str, persona: &Persona, prior: &[(String, String)]) -> Prompt {
    let mut prior_block = String::new();
    if !prior.is_empty() {
        prior_block.push_str("EXISTING BRANCHES (take a different route — do not restate them):\n");
        for (id, summary) in prior {
            prior_block.push_str(&format!("- [{}] {}\n", id, summary));
        }
        prior_block.push('\n');
    }

    Prompt {
        system: "You are a specialist inside a Graph-of-Operations run. You produce ONE branch of a \
reasoning fan-out: a concrete, self-contained answer path for the goal you are given. You are not \
the final answer. You never dress a prior as an observation: mark unverified things as ASSUMED. \
You do not write preambles, you do not apologise, and you do not summarise the request back."
            .to_string(),
        user: format!(
            "{}{}{}\n{}\n{}\n\nWrite your branch in this shape:\n\
             1. MOVE — what you would actually do or conclude (2-4 sentences, concrete).\n\
             2. MECHANISM — the causal chain, and the link most likely to break.\n\
             3. EVIDENCE — what is observed vs assumed (mark each load-bearing claim OBSERVED, DERIVED, PRIOR or ASSUMED).\n\
             4. COST & RISK — time, reversibility, and what breaks if this is wrong.\n\
             5. WEAKEST LINK — the single step you are least sure of.\n\n\
             Length: 150-350 words. Plain prose, no headings, no meta-commentary.",
            block("GOAL (end-state in the world, option-free)", goal),
            block("REQUEST (as asked)", ask),
            format!("YOUR ANGLE — {}: {}\n{}\n", persona.name, persona.brief, persona.angle),
            prior_block,
            "YOUR BRANCH:"
        ),
    }
}

/// Prompt for the judge that scores a single branch.
pub fn judge_branch(goal: &str, ask: &str, branch_text: &str) -> Prompt {
    let mut dims_help = String::new();
    for dim in crate::rubric::DIMENSIONS {
        dims_help.push_str(&format!("- {} (0-5): {}\n", dim.key, dim.question));
    }

    Prompt {
        system: "You are a strict evaluator inside a Graph-of-Operations run. You score ONE candidate \
branch against a goal. You are adversarial: a fluent, well-structured branch that stops at a \
milestone instead of the goal end-state scores LOW no matter how confident it sounds. You reply with \
a single JSON object and nothing else — no prose, no markdown fence, no code block."
            .to_string(),
        user: format!(
            "{}{}{}\nScore every dimension from 0 (worst) to 5 (best):\n{}\n\
             Then add:\n\
             - \"weakest_link\": one sentence naming the weakest step of this branch.\n\
             - \"killer\": the strongest concrete objection that could kill this branch (empty string if none).\n\n\
             Reply with ONLY this JSON object:\n\
             {{\"goal_fidelity\":0,\"mechanism\":0,\"evidence\":0,\"risk\":0,\"cost\":0,\"novelty\":0,\
             \"weakest_link\":\"\",\"killer\":\"\"}}",
            block("GOAL", goal),
            block("REQUEST", ask),
            block("BRANCH", branch_text),
            dims_help
        ),
    }
}

/// Prompt for the red team that tries to kill the shortlist.
pub fn attack_shortlist(
    goal: &str,
    ask: &str,
    shortlist: &[AttackCandidate],
) -> Prompt {
    let mut list = String::new();
    for candidate in shortlist {
        list.push_str(&format!("--- {} ---\n{}\n\n", candidate.id, candidate.text));
        let objection = candidate.judge_objection.trim();
        if !objection.is_empty() {
            list.push_str(&format!(
                "THE SCORING JUDGE'S OBJECTION TO {} (a hypothesis, not a verdict): {}\n\n",
                candidate.id, objection
            ));
        }
    }

    Prompt {
        system: "You are the red team inside a Graph-of-Operations run. Your job is to KILL the \
shortlisted branches before they are merged. You may only kill a branch if you can name a concrete \
failure: a wrong mechanism, a missing object, a violated constraint, a fact that does not hold. \
Style complaints are not kills. A branch the scoring judge objected to is not automatically dead: \
the judge is a hypothesis, you check it yourself and you may disagree. You reply with a single \
JSON object and nothing else."
            .to_string(),
        user: format!(
            "{}{}{}\n\
             For each branch, decide whether it survives. Kill only with a concrete, checkable reason.\n\
             The scoring judge may have named an objection to a branch. That objection is a lead, not\n\
             a verdict: confirm it with your own concrete failure, or let the branch live.\n\n\
             Reply with ONLY this JSON object:\n\
             {{\"kills\":[],\"objection\":\"the strongest objection across the shortlist\",\
             \"weakest_link_of_merge\":\"the weakest link the merged answer will have\",\
             \"verdict\":\"SURVIVES\"}}\n\
             - \"kills\": array of objects, one per branch you drop, each {{\"id\":\"the branch id\",\
             \"reason\":\"the concrete failure that makes it unusable\"}}. Both fields are required:\n\
             a kill with no reason is not a kill and the branch survives. Leave the array empty if\n\
             every branch survives.\n\
             - \"verdict\": \"KILLED\" only if every branch must be dropped, otherwise \"SURVIVES\".",
            block("GOAL", goal),
            block("REQUEST", ask),
            block("SHORTLIST", &list)
        ),
    }
}

/// Prompt that merges the surviving branches into the final answer.
///
/// `caveats` carries the weakest link of every surviving branch, `red_team`
/// the objection and the weakest link the attack stage found in the merge.
/// Both travel into the prompt so the final answer cannot quietly drop them.
pub fn merge_branches(
    goal: &str,
    ask: &str,
    kept: &[(String, String)],
    caveats: &[(String, String)],
    red_team: &str,
) -> Prompt {
    let mut list = String::new();
    for (id, text) in kept {
        list.push_str(&format!("--- {} ---\n{}\n\n", id, text));
    }

    let mut caveat_lines = String::new();
    for (id, link) in caveats {
        let link = link.trim();
        if link.is_empty() {
            continue;
        }
        caveat_lines.push_str(&format!("- [{}] {}\n", id, link));
    }
    let caveat_block = if caveat_lines.is_empty() {
        String::new()
    } else {
        format!(
            "{}\n\
             Rules for the caveats above:\n\
             - Every caveat must survive into the final answer, in plain words, even if it makes \
             the answer less confident.\n\
             - Do not drop a caveat because the other branches disagreed with it.\n\
             - If a caveat no longer holds, say why in one clause instead of deleting it.\n",
            block("CAVEATS THAT MUST SURVIVE", &caveat_lines)
        )
    };

    let red_team_block = if red_team.trim().is_empty() {
        String::new()
    } else {
        format!(
            "{}\n\
             Rules for the red team objection above:\n\
             - If the objection applies to your answer, answer it in one or two sentences.\n\
             - If it does not apply, say why in one clause. Never leave it unaddressed.\n",
            block("RED TEAM OBJECTION", red_team.trim())
        )
    };

    Prompt {
        system: "You are the synthesizer inside a Graph-of-Operations run. You merge the surviving \
branches into ONE final answer for a reader who did not watch the work. You never mention branches, \
votes, scores or the process itself. You state the outcome first, then the reasoning that survived, \
then what is still open."
            .to_string(),
        user: format!(
            "{}{}{}{}{}\n\
             Produce the final answer with this shape:\n\
             1. First sentence: the outcome — the answer, verdict or change. No preamble.\n\
             2. Then the reasoning that survived, including the mechanism chain.\n\
             3. Then the weakest link and anything still open, stated plainly.\n\
             4. Mark load-bearing claims as OBSERVED, DERIVED, PRIOR or ASSUMED.\n\n\
             Rules:\n\
             - If two branches disagree, resolve it explicitly: say which one wins and why.\n\
             - Keep what was verified; keep the open questions.\n\
             - Match the language of the request (Vietnamese request → Vietnamese answer; English request → English answer).\n\
             - Do not mention branches, scores, voting or this process.",
            block("GOAL", goal),
            block("REQUEST", ask),
            block("SURVIVING BRANCHES", &list),
            caveat_block,
            red_team_block
        ),
    }
}

/// Prompt for a child node that takes a materially different route from its
/// parent. Used by the Graph-of-Thought engine (GENERATE edge).
pub fn expand_node(
    goal: &str,
    ask: &str,
    parent_id: &str,
    parent_text: &str,
    parent_weakest: &str,
    persona: &Persona,
    siblings: &[(String, String)],
) -> Prompt {
    let mut sibling_block = String::new();
    if !siblings.is_empty() {
        sibling_block.push_str("SIBLING NODES ALREADY IN THIS LEVEL (do not restate them):\n");
        for (id, summary) in siblings {
            sibling_block.push_str(&format!("- [{}] {}\n", id, summary));
        }
        sibling_block.push('\n');
    }
    let weakness = if parent_weakest.trim().is_empty() {
        "the judge did not name one — find the weakest step yourself".to_string()
    } else {
        parent_weakest.trim().to_string()
    };

    Prompt {
        system: "You are a node inside a Graph-of-Thought search. You take ONE route through the \
problem, and it must be materially different from the route your parent took and from the routes \
your siblings took. You are not the final answer. You never dress a prior as an observation: mark \
unverified things as ASSUMED. You do not write preambles and you do not summarise the request back."
            .to_string(),
        user: format!(
            "{}{}{}{}\n{}\n{}\n{}\n\nWrite your node in this shape:\n\
             1. MOVE — what you would actually do or conclude (2-4 sentences, concrete).\n\
             2. MECHANISM — the causal chain, and the link most likely to break.\n\
             3. EVIDENCE — what is observed vs assumed (mark each load-bearing claim).\n\
             4. COST & RISK — time, reversibility, and what breaks if this is wrong.\n\
             5. WEAKEST LINK — the single step you are least sure of.\n\n\
             Length: 150-350 words. Plain prose, no headings, no meta-commentary.\n\n\
             Do not repeat the parent's move. Take a materially different route: different \
mechanism, different evidence, a different conclusion if the evidence leads there. In one line, say \
what your route buys you that the parent's route does not.",
            block("GOAL (end-state in the world, option-free)", goal),
            block("REQUEST (as asked)", ask),
            block(&format!("PARENT NODE {}", parent_id), parent_text),
            block("THE PARENT'S WEAKEST LINK — do not inherit it", &weakness),
            format!("YOUR ANGLE — {}: {}\n{}\n", persona.name, persona.brief, persona.angle),
            sibling_block,
            "YOUR NODE:"
        ),
    }
}

/// Prompt for a child node that keeps the parent's route and repairs the
/// weakness the judge found in it. Used by the Graph-of-Thought engine
/// (ENHANCE edge).
pub fn enhance_node(
    goal: &str,
    ask: &str,
    parent_id: &str,
    parent_text: &str,
    weakest: &str,
    killer: &str,
) -> Prompt {
    let weakest = if weakest.trim().is_empty() {
        "the judge did not name one — pick the weakest step yourself".to_string()
    } else {
        weakest.trim().to_string()
    };
    let killer = if killer.trim().is_empty() {
        "none recorded".to_string()
    } else {
        killer.trim().to_string()
    };

    Prompt {
        system: "You are a node inside a Graph-of-Thought search. You repair one existing node: you \
keep its mechanism and its conclusion, and you fix the specific weakness it was judged to have. \
You are not the final answer. You never dress a prior as an observation: mark unverified things as \
ASSUMED. You do not write preambles and you do not summarise the request back."
            .to_string(),
        user: format!(
            "{}{}{}{}{}{}\n\nWrite the repaired node in this shape:\n\
             1. MOVE — what you would actually do or conclude (2-4 sentences, concrete).\n\
             2. MECHANISM — the causal chain, and the link most likely to break.\n\
             3. EVIDENCE — what is observed vs assumed (mark each load-bearing claim).\n\
             4. COST & RISK — time, reversibility, and what breaks if this is wrong.\n\
             5. WEAKEST LINK — the single step you are least sure of.\n\n\
             Length: 150-350 words. Plain prose, no headings, no meta-commentary.\n\n\
             Keep what the parent got right. Say in one line what you repaired and what it costs.",
            block("GOAL (end-state in the world, option-free)", goal),
            block("REQUEST (as asked)", ask),
            block(&format!("PARENT NODE {}", parent_id), parent_text),
            block("THE WEAKNESS YOU MUST REPAIR", &weakest),
            block("THE OBJECTION THAT COULD KILL THE PARENT", &killer),
            "YOUR REPAIRED NODE:"
        ),
    }
}

/// Prompt for an aggregation node: two (or more) parent nodes are merged into
/// one. Used by the Graph-of-Thought engine (AGGREGATE edge) — the edge a
/// tree cannot have, because the new node has more than one parent.
pub fn aggregate_nodes(goal: &str, ask: &str, parents: &[(String, String)]) -> Prompt {
    let mut list = String::new();
    for (id, text) in parents {
        list.push_str(&format!("--- {} ---\n{}\n\n", id, text));
    }

    Prompt {
        system: "You are an aggregation node inside a Graph-of-Thought search. Two routes reached the \
same goal state; you merge them into one line of reasoning that keeps what both got right and \
resolves where they disagree. You are not the final answer. You never dress a prior as an \
observation: mark unverified things as ASSUMED. You do not write preambles and you do not summarise \
the request back."
            .to_string(),
        user: format!(
            "{}{}{}\n\nMerge the parent nodes into ONE route:\n\
             1. MOVE — the merged conclusion (2-4 sentences, concrete).\n\
             2. MECHANISM — the causal chain the merged route relies on, and its weakest link.\n\
             3. EVIDENCE — what is observed vs assumed (mark each load-bearing claim).\n\
             4. COST & RISK — time, reversibility, and what breaks if this is wrong.\n\
             5. WEAKEST LINK — the single step you are least sure of.\n\n\
             Length: 150-350 words. Plain prose, no headings, no meta-commentary.\n\n\
             Where the parents disagree, resolve it explicitly: say which parent wins on that point \
and why. Never average two contradictions.",
            block("GOAL (end-state in the world, option-free)", goal),
            block("REQUEST (as asked)", ask),
            block("PARENT NODES", &list)
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rubric::PERSONAS;

    #[test]
    fn generate_prompt_contains_goal_and_angle() {
        let persona = &PERSONAS[0];
        let p = generate_branch("goal state", "the question", persona, &[]);
        assert!(p.user.contains("goal state"));
        assert!(p.user.contains(persona.name));
        assert!(p.system.to_lowercase().contains("branch"));
    }

    #[test]
    fn judge_prompt_asks_for_json_only() {
        let p = judge_branch("g", "q", "branch text");
        assert!(p.user.contains("\"goal_fidelity\""));
        assert!(p.system.to_lowercase().contains("json"));
    }

    #[test]
    fn attack_prompt_lists_shortlist_ids() {
        let p = attack_shortlist("g", "q", &[AttackCandidate::new("b1", "text")]);
        assert!(p.user.contains("b1"));
        // The prompt asks for a reason with every kill.
        assert!(p.user.contains("kills"));
        assert!(p.user.contains("reason"));
    }

    #[test]
    fn merge_prompt_forbids_mentioning_process() {
        let p = merge_branches(
            "g",
            "q",
            &[("b1".to_string(), "text".to_string())],
            &[],
            "",
        );
        assert!(p.user.contains("b1"));
        assert!(p.user.to_lowercase().contains("do not mention branches"));
    }

    #[test]
    fn merge_prompt_carries_caveats_and_red_team() {
        let p = merge_branches(
            "g",
            "q",
            &[("b1".to_string(), "text".to_string())],
            &[("b1".to_string(), "the latency claim was never measured".to_string())],
            "the merge assumes the API is idempotent",
        );
        assert!(p.user.contains("the latency claim was never measured"));
        assert!(p.user.contains("CAVEATS THAT MUST SURVIVE"));
        assert!(p.user.contains("the merge assumes the API is idempotent"));
        assert!(p.user.contains("RED TEAM OBJECTION"));
    }

    #[test]
    fn merge_prompt_without_caveats_has_no_empty_blocks() {
        let p = merge_branches(
            "g",
            "q",
            &[("b1".to_string(), "text".to_string())],
            &[("b1".to_string(), "   ".to_string())],
            "  ",
        );
        assert!(!p.user.contains("CAVEATS THAT MUST SURVIVE"));
        assert!(!p.user.contains("RED TEAM OBJECTION"));
    }

    #[test]
    fn expand_prompt_carries_the_parent_and_its_weakness() {
        let p = expand_node(
            "g",
            "q",
            "n3",
            "parent text",
            "the latency claim was never measured",
            &PERSONAS[0],
            &[("n1".to_string(), "sibling summary".to_string())],
        );
        assert!(p.user.contains("n3"));
        assert!(p.user.contains("parent text"));
        assert!(p.user.contains("the latency claim was never measured"));
        assert!(p.user.contains("sibling summary"));
        assert!(p.user.to_lowercase().contains("different"));
    }

    #[test]
    fn enhance_prompt_carries_the_killer() {
        let p = enhance_node(
            "g",
            "q",
            "n3",
            "parent text",
            "no rollback plan",
            "the merge assumes the API is idempotent",
        );
        assert!(p.user.contains("n3"));
        assert!(p.user.contains("no rollback plan"));
        assert!(p.user.contains("the merge assumes the API is idempotent"));
    }

    #[test]
    fn aggregate_prompt_lists_every_parent() {
        let p = aggregate_nodes(
            "g",
            "q",
            &[
                ("n1".to_string(), "first".to_string()),
                ("n4".to_string(), "second".to_string()),
            ],
        );
        assert!(p.user.contains("n1"));
        assert!(p.user.contains("n4"));
        assert!(p.user.contains("first"));
        assert!(p.user.contains("second"));
    }
}
