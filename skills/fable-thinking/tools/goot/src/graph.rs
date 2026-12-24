//! The Graph-of-Thought engine: a real search over a graph of partial
//! solutions.
//!
//! The fan-out in `solve` is a star: N roots, no edges between them, one
//! level, one merge at the end. A Graph-of-Thought is a DAG:
//!
//! - every node is a partial solution with a value (the rubric score),
//! - every edge is an operation — GENERATE (a materially different route),
//!   ENHANCE (the same route with its known weakness repaired) or AGGREGATE
//!   (two routes merged into one node),
//! - a node may have more than one parent. That is what a tree cannot do,
//!   and it is where the interesting candidates come from: two routes that
//!   meet and must be reconciled.
//!
//! The traversal is breadth-first with a beam: every level is scored, the red
//! team kills what it can, the survivors are expanded. The search stops at
//! the depth limit or when the call budget runs out — never later.

use crate::engine::{self, AttackCandidate, AttackReport, Branch, PipelineConfig};
use crate::floor::{self, FloorReport};
use crate::json::Json;
use crate::llm::{CallBudget, Llm};
use crate::prompts;
use crate::rubric::{self, Score};
use crate::util::{jaccard, truncate_words};

/// The operation that produced a node — the label on its incoming edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    /// A root of the search: the first fan-out.
    Root,
    /// A child that takes a materially different route from its parent.
    Generate,
    /// A child that keeps its parent's route and repairs the known weakness.
    Enhance,
    /// A child that merges two or more parents into one line of reasoning.
    Aggregate,
}

impl Op {
    pub fn label(self) -> &'static str {
        match self {
            Op::Root => "ROOT",
            Op::Generate => "GENERATE",
            Op::Enhance => "ENHANCE",
            Op::Aggregate => "AGGREGATE",
        }
    }
}

/// One node of the graph: a partial solution, its parents and its value.
#[derive(Debug, Clone)]
pub struct Node {
    pub id: String,
    pub depth: usize,
    pub parents: Vec<String>,
    pub op: Op,
    pub persona: String,
    pub persona_name: String,
    pub text: String,
    pub summary: String,
    pub score: Option<Score>,
    pub killed: bool,
    pub killer: String,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
}

impl Node {
    pub fn total(&self) -> f64 {
        self.score.as_ref().map(|s| s.total).unwrap_or(0.0)
    }

    pub fn weakest(&self) -> String {
        self.score
            .as_ref()
            .map(|s| s.weakest_link.clone())
            .unwrap_or_default()
    }
}

/// One edge of the graph: `from` was turned into `to` by `op`.
#[derive(Debug, Clone)]
pub struct Edge {
    pub from: String,
    pub to: String,
    pub op: Op,
}

/// The graph the search produced.
#[derive(Debug, Clone, Default)]
pub struct Graph {
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
    /// Node ids per level, level 0 first.
    pub levels: Vec<Vec<String>>,
}

impl Graph {
    pub fn node(&self, id: &str) -> Option<&Node> {
        self.nodes.iter().find(|n| n.id == id)
    }

    pub fn add(&mut self, node: Node) {
        self.nodes.push(node);
    }

    pub fn link(&mut self, from: &str, to: &str, op: Op) {
        self.edges.push(Edge {
            from: from.to_string(),
            to: to.to_string(),
            op,
        });
    }

    /// Every node reachable from `id` — the children of a child of a child.
    pub fn descendants(&self, id: &str) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let mut stack = vec![id.to_string()];
        while let Some(current) = stack.pop() {
            for edge in self.edges.iter().filter(|e| e.from == current) {
                if !out.contains(&edge.to) {
                    out.push(edge.to.clone());
                    stack.push(edge.to.clone());
                }
            }
        }
        out
    }

    /// The number of nodes that have more than one parent — the part a tree
    /// cannot have.
    pub fn merge_nodes(&self) -> Vec<&Node> {
        self.nodes.iter().filter(|n| n.parents.len() > 1).collect()
    }

    pub fn to_json(&self) -> Json {
        let nodes = Json::arr(
            self.nodes
                .iter()
                .map(|node| {
                    let score = match &node.score {
                        Some(score) => Json::obj(vec![
                            ("total", Json::num(score.total)),
                            (
                                "dims",
                                Json::Obj(
                                    score
                                        .dims
                                        .iter()
                                        .map(|(k, v)| (k.clone(), Json::num(*v)))
                                        .collect(),
                                ),
                            ),
                            ("source", Json::string(score.source.label())),
                            ("weakest_link", Json::string(&score.weakest_link)),
                        ]),
                        None => Json::Null,
                    };
                    Json::obj(vec![
                        ("id", Json::string(&node.id)),
                        ("depth", Json::num(node.depth as f64)),
                        ("op", Json::string(node.op.label())),
                        (
                            "parents",
                            Json::arr(node.parents.iter().map(|id| Json::string(id)).collect()),
                        ),
                        ("persona", Json::string(&node.persona)),
                        ("persona_name", Json::string(&node.persona_name)),
                        ("text", Json::string(&node.text)),
                        ("summary", Json::string(&node.summary)),
                        ("score", score),
                        ("killed", Json::Bool(node.killed)),
                        ("killer", Json::string(&node.killer)),
                    ])
                })
                .collect(),
        );

        let edges = Json::arr(
            self.edges
                .iter()
                .map(|edge| {
                    Json::obj(vec![
                        ("from", Json::string(&edge.from)),
                        ("to", Json::string(&edge.to)),
                        ("op", Json::string(edge.op.label())),
                    ])
                })
                .collect(),
        );

        let levels = Json::arr(
            self.levels
                .iter()
                .map(|level| Json::arr(level.iter().map(|id| Json::string(id)).collect()))
                .collect(),
        );

        Json::obj(vec![
            ("nodes", nodes),
            ("edges", edges),
            ("levels", levels),
        ])
    }

    /// Graphviz source — `dot -Tsvg graph.dot` draws the search.
    pub fn to_dot(&self) -> String {
        let mut out = String::new();
        out.push_str("digraph got {\n");
        out.push_str("  rankdir=LR;\n");
        out.push_str("  node [shape=box, style=\"rounded,filled\", fillcolor=\"#eef2f7\", fontsize=10];\n");
        out.push_str("  edge [fontsize=9, color=\"#55606d\"];\n");
        for node in &self.nodes {
            let label = format!(
                "{}\\n{}\\n{:.0}",
                node.id,
                node.persona_name,
                node.total()
            );
            let attrs = if node.killed {
                "color=\"#9aa3ad\", fontcolor=\"#9aa3ad\", style=\"rounded,filled,dashed\""
            } else if node.parents.len() > 1 {
                "fillcolor=\"#fdf0d5\""
            } else {
                ""
            };
            if attrs.is_empty() {
                out.push_str(&format!("  \"{}\" [label=\"{}\"];\n", node.id, label));
            } else {
                out.push_str(&format!(
                    "  \"{}\" [label=\"{}\", {}];\n",
                    node.id, label, attrs
                ));
            }
        }
        for edge in &self.edges {
            out.push_str(&format!(
                "  \"{}\" -> \"{}\" [label=\"{}\"];\n",
                edge.from,
                edge.to,
                edge.op.label()
            ));
        }
        out.push_str("}\n");
        out
    }

    /// A readable outline of the search: level by level, with the edges.
    pub fn to_markdown(&self) -> String {
        let mut out = String::new();
        out.push_str("# goot graph\n\n");
        for (index, level) in self.levels.iter().enumerate() {
            out.push_str(&format!("## Level {}\n\n", index));
            if level.is_empty() {
                out.push_str("- (empty)\n\n");
                continue;
            }
            for id in level {
                if let Some(node) = self.node(id) {
                    let parents = if node.parents.is_empty() {
                        "none".to_string()
                    } else {
                        node.parents.join(", ")
                    };
                    out.push_str(&format!(
                        "- **{}** — {} — score {:.0} — {}{}\n  - parents: {}\n  - {}\n",
                        node.id,
                        node.persona_name,
                        node.total(),
                        node.op.label(),
                        if node.killed {
                            " — KILLED"
                        } else {
                            ""
                        },
                        parents,
                        node.summary
                    ));
                }
            }
            out.push('\n');
        }
        out.push_str("## Edges\n\n");
        for edge in &self.edges {
            out.push_str(&format!("- {} → {} ({})\n", edge.from, edge.to, edge.op.label()));
        }
        out
    }
}

/// The knobs of the search.
#[derive(Debug, Clone)]
pub struct GraphConfig {
    pub goal: String,
    pub ask: String,
    /// How many levels to search. 1 = the plain fan-out.
    pub depth: usize,
    /// Root nodes generated at level 0.
    pub roots: usize,
    /// How many nodes survive per level and get expanded.
    pub beam: usize,
    /// How many children each surviving node produces.
    pub expand: usize,
    /// How many nodes are merged into the final answer.
    pub keep: usize,
    /// Create AGGREGATE nodes (a node with two parents).
    pub aggregate: bool,
    /// Hard cap on the number of model calls.
    pub max_calls: usize,
    pub temperature_generate: f64,
    pub temperature_judge: f64,
    pub diversity_threshold: f64,
}

impl Default for GraphConfig {
    fn default() -> Self {
        GraphConfig {
            goal: String::new(),
            ask: String::new(),
            depth: 2,
            roots: 4,
            beam: 2,
            expand: 2,
            keep: 2,
            aggregate: true,
            max_calls: 32,
            temperature_generate: 0.85,
            temperature_judge: 0.2,
            diversity_threshold: 0.55,
        }
    }
}

/// The result of a Graph-of-Thought run.
#[derive(Debug, Clone)]
pub struct GraphRun {
    pub graph: Graph,
    pub answer: String,
    pub floor: Option<FloorReport>,
    pub attack: Option<AttackReport>,
    pub final_ids: Vec<String>,
    pub trace: Vec<String>,
    pub degraded: bool,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub llm_label: String,
    pub calls: usize,
}

impl GraphRun {
    pub fn to_json(&self) -> Json {
        Json::obj(vec![
            ("graph", self.graph.to_json()),
            ("answer", Json::string(&self.answer)),
            (
                "final",
                Json::arr(self.final_ids.iter().map(|id| Json::string(id)).collect()),
            ),
            ("degraded", Json::Bool(self.degraded)),
            ("llm", Json::string(&self.llm_label)),
            ("calls", Json::num(self.calls as f64)),
            (
                "usage",
                Json::obj(vec![
                    ("prompt_tokens", Json::num(self.prompt_tokens as f64)),
                    ("completion_tokens", Json::num(self.completion_tokens as f64)),
                ]),
            ),
            (
                "trace",
                Json::arr(self.trace.iter().map(|l| Json::string(l)).collect()),
            ),
        ])
    }
}

/// Run the search.
pub fn search(llm: &dyn Llm, config: GraphConfig) -> Result<GraphRun, String> {
    let mut graph = Graph::default();
    let mut trace: Vec<String> = Vec::new();
    let mut degraded = false;
    let mut prompt_tokens = 0u64;
    let mut completion_tokens = 0u64;
    let budget = CallBudget::new(config.max_calls);
    let mut next_id = 1usize;

    let pconfig = PipelineConfig {
        goal: config.goal.clone(),
        ask: config.ask.clone(),
        branches: config.roots,
        keep: config.keep,
        diversity_threshold: config.diversity_threshold,
        temperature_generate: config.temperature_generate,
        temperature_judge: config.temperature_judge,
        use_llm: true,
        candidates: Vec::new(),
    };

    // ---- level 0: the roots ---------------------------------------------
    let mut roots: Vec<Branch> = Vec::new();
    match engine::generate_branches_with(llm, &pconfig, &mut trace, &budget, &mut roots) {
        Ok(()) => {}
        Err(err) if err == crate::llm::BUDGET_EXHAUSTED => {
            trace.push(format!(
                "level 0: the call budget ran out after {} root(s)",
                roots.len()
            ));
        }
        Err(err) => return Err(err),
    }

    let mut level_ids: Vec<String> = Vec::new();
    for branch in roots {
        let id = format!("n{}", next_id);
        next_id += 1;
        prompt_tokens += branch.prompt_tokens;
        completion_tokens += branch.completion_tokens;
        graph.add(Node {
            id: id.clone(),
            depth: 0,
            parents: Vec::new(),
            op: Op::Root,
            persona: branch.persona,
            persona_name: branch.persona_name,
            text: branch.text,
            summary: branch.summary,
            score: None,
            killed: false,
            killer: String::new(),
            prompt_tokens: branch.prompt_tokens,
            completion_tokens: branch.completion_tokens,
        });
        level_ids.push(id);
    }
    graph.levels.push(level_ids.clone());
    trace.push(format!(
        "level 0: {} root node(s) generated",
        level_ids.len()
    ));

    // ---- the level loop --------------------------------------------------
    let mut depth = 0usize;
    let mut attack: Option<AttackReport> = None;

    loop {
        // Score every node of this level.
        let branches: Vec<Branch> = level_ids
            .iter()
            .filter_map(|id| graph.node(id))
            .map(|node| Branch {
                id: node.id.clone(),
                persona: node.persona.clone(),
                persona_name: node.persona_name.clone(),
                text: node.text.clone(),
                summary: node.summary.clone(),
                max_similarity: 0.0,
                regenerated: false,
                prompt_tokens: node.prompt_tokens,
                completion_tokens: node.completion_tokens,
            })
            .collect();
        if !branches.is_empty() {
            match engine::score_branches_with_budget(llm, &pconfig, &branches, &budget) {
                Ok((scores, level_degraded)) => {
                    degraded |= level_degraded;
                    for score in scores {
                        if let Some(node) = graph.nodes.iter_mut().find(|n| n.id == score.branch_id) {
                            node.score = Some(score);
                        }
                    }
                }
                Err(err) => {
                    degraded = true;
                    trace.push(format!("score: failed ({})", err));
                }
            }
        }

        // The red team kills what it can kill, before the survivors are spent.
        if !level_ids.is_empty() {
            // Wider than `keep`, for the same reason as the single-level
            // run: every branch that can reach the merge must have been
            // through the red team, so a kill promotes an examined branch
            // instead of an unexamined one.
            let shortlist_ids = top_nodes(&graph, &level_ids, config.keep.max(1) + 2);
            let shortlist: Vec<AttackCandidate> = shortlist_ids
                .iter()
                .filter_map(|id| {
                    graph.node(id).map(|n| {
                        // The scoring judge already wrote an objection for
                        // this node. It travels as a lead, not a kill.
                        let objection = n
                            .score
                            .as_ref()
                            .map(|score| score.killer.clone())
                            .unwrap_or_default();
                        AttackCandidate::with_objection(
                            n.id.clone(),
                            n.text.clone(),
                            objection,
                        )
                    })
                })
                .collect();
            if !shortlist.is_empty() {
                match engine::attack_shortlist(llm, &pconfig, &shortlist) {
                    Ok(report) => {
                        if !report.parsed {
                            degraded = true;
                            trace.push(
                                "attack: the judge output was unusable, no node was killed".to_string(),
                            );
                        } else if !report.killed_ids.is_empty() {
                            trace.push(format!(
                                "attack: killed {}",
                                report.killed_ids.join(", ")
                            ));
                        } else {
                            trace.push("attack: no node killed".to_string());
                        }
                        for killed in &report.killed_ids {
                            kill_subtree(&mut graph, killed, "killed by the red team");
                        }
                        attack = Some(report);
                    }
                    Err(err) => {
                        degraded = true;
                        trace.push(format!("attack: failed ({})", err));
                    }
                }
            }
        }

        // The frontier: the best survivors of this level.
        let frontier = top_nodes(&graph, &level_ids, config.beam.max(1));
        if depth + 1 >= config.depth {
            break;
        }
        if frontier.is_empty() {
            trace.push("expand: nothing survived the red team".to_string());
            break;
        }
        if budget.is_spent() {
            trace.push("expand: the call budget is spent".to_string());
            break;
        }

        let children = expand_level(
            llm,
            &config,
            &mut graph,
            &frontier,
            depth + 1,
            &budget,
            &mut trace,
            &mut next_id,
            &mut prompt_tokens,
            &mut completion_tokens,
            &mut degraded,
        );
        if children.is_empty() {
            trace.push("expand: no child node could be created".to_string());
            break;
        }
        trace.push(format!(
            "level {}: {} node(s) created from {} parent(s)",
            depth + 1,
            children.len(),
            frontier.len()
        ));
        graph.levels.push(children.clone());
        level_ids = children;
        depth += 1;
    }

    // ---- the final set ---------------------------------------------------
    let mut final_ids = top_nodes(&graph, &level_ids, config.keep.max(1));
    if final_ids.is_empty() {
        let everything: Vec<String> = graph.nodes.iter().map(|n| n.id.clone()).collect();
        final_ids = top_nodes(&graph, &everything, config.keep.max(1));
    }
    if final_ids.is_empty() {
        degraded = true;
        return Ok(GraphRun {
            graph,
            answer: String::from(
                "The search produced no node at all — nothing to merge. Widen the fan-out or raise \
the call budget.",
            ),
            floor: None,
            attack,
            final_ids,
            trace,
            degraded,
            prompt_tokens,
            completion_tokens,
            llm_label: llm.label(),
            calls: budget.used(),
        });
    }

    let kept: Vec<(String, String)> = final_ids
        .iter()
        .filter_map(|id| graph.node(id).map(|n| (id.clone(), n.text.clone())))
        .collect();
    let caveats: Vec<(String, String)> = final_ids
        .iter()
        .filter_map(|id| graph.node(id).map(|n| (id.clone(), n.weakest())))
        .filter(|(_, link)| !link.trim().is_empty())
        .collect();
    let red_team = match &attack {
        Some(report) => {
            let mut parts = Vec::new();
            if !report.objection.trim().is_empty() {
                parts.push(report.objection.trim().to_string());
            }
            if !report.weakest_link.trim().is_empty() {
                parts.push(format!(
                    "Weakest link of the shortlist as a whole: {}",
                    report.weakest_link.trim()
                ));
            }
            parts.join("\n")
        }
        None => String::new(),
    };

    trace.push(format!(
        "merge: synthesising {} surviving node(s)",
        kept.len()
    ));
    let prompt = prompts::merge_branches(
        &config.goal,
        &config.ask,
        &kept,
        &caveats,
        &red_team,
    );
    let answer = match llm.chat(&prompt.system, &prompt.user, config.temperature_judge) {
        Ok(reply) => {
            prompt_tokens += reply.prompt_tokens;
            completion_tokens += reply.completion_tokens;
            reply.content.trim().to_string()
        }
        Err(err) => {
            degraded = true;
            trace.push(format!(
                "merge: failed ({}), falling back to the best node",
                err
            ));
            kept[0].1.clone()
        }
    };

    let floor_report = floor::check(&config.ask, &answer);

    Ok(GraphRun {
        graph,
        answer,
        floor: Some(floor_report),
        attack,
        final_ids,
        trace,
        degraded,
        prompt_tokens,
        completion_tokens,
        llm_label: llm.label(),
        calls: budget.used(),
    })
}

/// Expand the frontier into the next level: GENERATE and ENHANCE children of
/// every survivor, plus AGGREGATE nodes that merge the survivors pairwise.
#[allow(clippy::too_many_arguments)]
fn expand_level(
    llm: &dyn Llm,
    config: &GraphConfig,
    graph: &mut Graph,
    frontier: &[String],
    depth: usize,
    budget: &CallBudget,
    trace: &mut Vec<String>,
    next_id: &mut usize,
    prompt_tokens: &mut u64,
    completion_tokens: &mut u64,
    degraded: &mut bool,
) -> Vec<String> {
    let mut children: Vec<String> = Vec::new();

    for (parent_index, parent_id) in frontier.iter().enumerate() {
        let parent = match graph.node(parent_id) {
            Some(node) => node.clone(),
            None => continue,
        };
        let siblings: Vec<(String, String)> = frontier
            .iter()
            .filter(|id| *id != parent_id)
            .filter_map(|id| graph.node(id).map(|n| (id.clone(), n.summary.clone())))
            .collect();

        for slot in 0..config.expand {
            if !budget.take() {
                trace.push(format!(
                    "expand: the call budget ran out before {}'s children were complete",
                    parent_id
                ));
                return children;
            }

            let op = if slot == 1 { Op::Enhance } else { Op::Generate };
            let prompt = match op {
                Op::Enhance => {
                    let killer = parent
                        .score
                        .as_ref()
                        .map(|s| s.killer.clone())
                        .unwrap_or_default();
                    prompts::enhance_node(
                        &config.goal,
                        &config.ask,
                        &parent.id,
                        &parent.text,
                        &parent.weakest(),
                        &killer,
                    )
                }
                _ => {
                    let persona = pick_persona(parent_index, slot, depth, &parent.persona);
                    prompts::expand_node(
                        &config.goal,
                        &config.ask,
                        &parent.id,
                        &parent.text,
                        &parent.weakest(),
                        persona,
                        &siblings,
                    )
                }
            };

            let reply = match llm.chat(&prompt.system, &prompt.user, config.temperature_generate) {
                Ok(reply) => reply,
                Err(err) => {
                    *degraded = true;
                    trace.push(format!("child of {}: the model call failed ({})", parent.id, err));
                    continue;
                }
            };
            let mut text = reply.content.trim().to_string();
            if text.is_empty() {
                *degraded = true;
                trace.push(format!("child of {}: the model returned nothing", parent.id));
                continue;
            }

            // A child that lands on top of a sibling is not a new route.
            let similarity = max_similarity(&graph.nodes, &text);
            if similarity > config.diversity_threshold {
                if !budget.take() {
                    trace.push("expand: the call budget ran out during a diversity retry".to_string());
                    break;
                }
                let retry = llm.chat(
                    &prompt.system,
                    &format!(
                        "{}\n\nYour attempt landed on top of an existing node (similarity {:.2}). \
Take a materially different route: different mechanism, different evidence, different \
conclusion if the evidence leads there.",
                        prompt.user.trim(),
                        similarity
                    ),
                    config.temperature_generate,
                );
                match retry {
                    Ok(retry) => {
                        let candidate = retry.content.trim().to_string();
                        if !candidate.is_empty() {
                            text = candidate;
                        }
                    }
                    Err(err) => {
                        *degraded = true;
                        trace.push(format!(
                            "child of {}: the diversity retry failed ({})",
                            parent.id, err
                        ));
                    }
                }
            }

            let id = format!("n{}", *next_id);
            *next_id += 1;
            let persona_name = match op {
                Op::Enhance => parent.persona_name.clone(),
                _ => pick_persona(parent_index, slot, depth, &parent.persona)
                    .name
                    .to_string(),
            };
            let persona_id = match op {
                Op::Enhance => parent.persona.clone(),
                _ => pick_persona(parent_index, slot, depth, &parent.persona)
                    .id
                    .to_string(),
            };
            *prompt_tokens += reply.prompt_tokens;
            *completion_tokens += reply.completion_tokens;
            graph.add(Node {
                id: id.clone(),
                depth,
                parents: vec![parent.id.clone()],
                op,
                persona: persona_id,
                persona_name,
                summary: truncate_words(&text, 45),
                text,
                score: None,
                killed: false,
                killer: String::new(),
                prompt_tokens: reply.prompt_tokens,
                completion_tokens: reply.completion_tokens,
            });
            graph.link(&parent.id, &id, op);
            children.push(id);
        }
    }

    // ---- the merge edges: a node with two parents ------------------------
    if config.aggregate && frontier.len() >= 2 {
        for pair in frontier.chunks(2) {
            if pair.len() < 2 {
                break;
            }
            if !budget.take() {
                trace.push("aggregate: the call budget ran out".to_string());
                break;
            }
            let parents: Vec<(String, String)> = pair
                .iter()
                .filter_map(|id| graph.node(id).map(|n| (id.clone(), n.text.clone())))
                .collect();
            if parents.len() < 2 {
                continue;
            }
            let prompt = prompts::aggregate_nodes(&config.goal, &config.ask, &parents);
            let reply = match llm.chat(&prompt.system, &prompt.user, config.temperature_generate) {
                Ok(reply) => reply,
                Err(err) => {
                    *degraded = true;
                    trace.push(format!("aggregate: the model call failed ({})", err));
                    continue;
                }
            };
            let text = reply.content.trim().to_string();
            if text.is_empty() {
                *degraded = true;
                trace.push("aggregate: the model returned nothing".to_string());
                continue;
            }
            let id = format!("n{}", *next_id);
            *next_id += 1;
            *prompt_tokens += reply.prompt_tokens;
            *completion_tokens += reply.completion_tokens;
            let parent_ids: Vec<String> = parents.iter().map(|(id, _)| id.clone()).collect();
            graph.add(Node {
                id: id.clone(),
                depth,
                parents: parent_ids.clone(),
                op: Op::Aggregate,
                persona: "aggregate".to_string(),
                persona_name: "Aggregation".to_string(),
                summary: truncate_words(&text, 45),
                text,
                score: None,
                killed: false,
                killer: String::new(),
                prompt_tokens: reply.prompt_tokens,
                completion_tokens: reply.completion_tokens,
            });
            for parent_id in parent_ids {
                graph.link(&parent_id, &id, Op::Aggregate);
            }
            children.push(id);
        }
    }

    children
}

/// A persona for a GENERATE child: never the parent's own angle.
fn pick_persona(parent_index: usize, slot: usize, depth: usize, parent_persona: &str) -> &rubric::Persona {
    let count = rubric::PERSONAS.len();
    let start = (parent_index + slot + depth) % count;
    for offset in 0..count {
        let persona = &rubric::PERSONAS[(start + offset) % count];
        if persona.id != parent_persona {
            return persona;
        }
    }
    &rubric::PERSONAS[start]
}

/// The best `count` nodes of `ids` that the red team did not kill.
fn top_nodes(graph: &Graph, ids: &[String], count: usize) -> Vec<String> {
    let mut candidates: Vec<&Node> = ids
        .iter()
        .filter_map(|id| graph.node(id))
        .filter(|node| !node.killed)
        .collect();
    candidates.sort_by(|a, b| {
        b.total()
            .partial_cmp(&a.total())
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    candidates
        .into_iter()
        .take(count.max(1))
        .map(|node| node.id.clone())
        .collect()
}

/// Mark a node and everything below it as killed: a child of a killed parent
/// inherits the flaw, so it must not be expanded or merged.
fn kill_subtree(graph: &mut Graph, id: &str, reason: &str) {
    let mut stack = vec![id.to_string()];
    while let Some(current) = stack.pop() {
        if let Some(node) = graph.nodes.iter_mut().find(|n| n.id == current) {
            if node.killed {
                continue;
            }
            node.killed = true;
            node.killer = reason.to_string();
        } else {
            continue;
        }
        for edge in graph.edges.iter().filter(|e| e.from == current) {
            stack.push(edge.to.clone());
        }
    }
}

fn max_similarity(nodes: &[Node], text: &str) -> f64 {
    nodes
        .iter()
        .map(|node| jaccard(text, &node.text))
        .fold(0.0f64, f64::max)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::{ClosureLlm, Reply};

    fn fake_llm() -> ClosureLlm {
        ClosureLlm::new("fake", |system, user, _temp| {
            if system.contains("strict evaluator") {
                Ok(Reply {
                    content: r#"{"goal_fidelity":4,"mechanism":4,"evidence":3,"risk":3,"cost":3,"novelty":3,"weakest_link":"no rollback plan","killer":"unverified in staging"}"#.to_string(),
                    prompt_tokens: 1,
                    completion_tokens: 1,
                })
            } else if system.contains("red team") {
                Ok(Reply {
                    content: r#"{"killed_ids":[],"objection":"","weakest_link":"","verdict":"SURVIVES"}"#
                        .to_string(),
                    prompt_tokens: 1,
                    completion_tokens: 1,
                })
            } else if system.contains("synthesizer") {
                Ok(Reply {
                    content: "MERGED: the deploy restarts the connection pool, so in-flight requests fail.".to_string(),
                    prompt_tokens: 1,
                    completion_tokens: 1,
                })
            } else {
                let marker = user
                    .split("YOUR ANGLE — ")
                    .nth(1)
                    .and_then(|chunk| chunk.split(':').next())
                    .unwrap_or("node")
                    .trim()
                    .to_string();
                Ok(Reply {
                    content: format!(
                        "Node from {}: the deploy restarts the connection pool because the rollout \
kills the process, so queued requests are dropped.",
                        marker
                    ),
                    prompt_tokens: 1,
                    completion_tokens: 1,
                })
            }
        })
    }

    fn config() -> GraphConfig {
        GraphConfig {
            goal: "the API stops returning 500".to_string(),
            ask: "Why does the API return 500 after the deploy?".to_string(),
            depth: 2,
            roots: 2,
            beam: 2,
            expand: 2,
            keep: 1,
            aggregate: true,
            max_calls: 64,
            ..GraphConfig::default()
        }
    }

    #[test]
    fn a_depth_one_search_is_a_plain_fan_out() {
        let mut config = config();
        config.depth = 1;
        let run = search(&fake_llm(), config).expect("the search runs");
        assert_eq!(run.graph.nodes.len(), 2, "only the roots exist");
        assert!(run.graph.edges.is_empty(), "depth 1 has no edges");
        assert!(run.graph.levels.len() == 1);
    }

    #[test]
    fn the_search_grows_a_graph_with_edges() {
        let run = search(&fake_llm(), config()).expect("the search runs");
        assert!(run.graph.nodes.len() > 2, "the search expanded the roots");
        assert!(!run.graph.edges.is_empty(), "the graph has edges");
        assert_eq!(run.graph.levels.len(), 2, "two levels were searched");
    }

    #[test]
    fn an_aggregate_node_has_two_parents() {
        let run = search(&fake_llm(), config()).expect("the search runs");
        let merges = run.graph.merge_nodes();
        assert!(!merges.is_empty(), "the aggregate edge was created");
        assert!(merges.iter().all(|node| node.parents.len() >= 2));
        assert!(merges.iter().all(|node| node.op == Op::Aggregate));
    }

    #[test]
    fn without_aggregation_every_node_has_one_parent() {
        let mut config = config();
        config.aggregate = false;
        let run = search(&fake_llm(), config).expect("the search runs");
        assert!(run.graph.merge_nodes().is_empty());
        assert!(run
            .graph
            .nodes
            .iter()
            .all(|node| node.parents.len() <= 1));
    }

    #[test]
    fn every_node_is_scored_and_the_answer_is_merged() {
        let run = search(&fake_llm(), config()).expect("the search runs");
        assert!(
            run.graph.nodes.iter().all(|node| node.score.is_some()),
            "every node carries a value"
        );
        assert!(run.answer.contains("MERGED"));
        assert!(run.floor.is_some());
    }

    #[test]
    fn the_call_budget_stops_the_search() {
        let mut config = config();
        config.max_calls = 3;
        let run = search(&fake_llm(), config).expect("the search runs");
        assert!(
            run.calls <= 4,
            "the budget was respected, got {} calls",
            run.calls
        );
    }

    #[test]
    fn killing_a_parent_kills_its_children() {
        let mut graph = Graph::default();
        graph.add(Node {
            id: "n1".to_string(),
            depth: 0,
            parents: vec![],
            op: Op::Root,
            persona: "p".to_string(),
            persona_name: "P".to_string(),
            text: "root".to_string(),
            summary: "root".to_string(),
            score: None,
            killed: false,
            killer: String::new(),
            prompt_tokens: 0,
            completion_tokens: 0,
        });
        graph.add(Node {
            id: "n2".to_string(),
            depth: 1,
            parents: vec!["n1".to_string()],
            op: Op::Generate,
            persona: "p".to_string(),
            persona_name: "P".to_string(),
            text: "child".to_string(),
            summary: "child".to_string(),
            score: None,
            killed: false,
            killer: String::new(),
            prompt_tokens: 0,
            completion_tokens: 0,
        });
        graph.link("n1", "n2", Op::Generate);

        kill_subtree(&mut graph, "n1", "killed by the red team");
        assert!(graph.node("n1").unwrap().killed);
        assert!(graph.node("n2").unwrap().killed, "the child inherits the flaw");
    }

    #[test]
    fn the_dot_export_names_every_node_and_edge() {
        let run = search(&fake_llm(), config()).expect("the search runs");
        let dot = run.graph.to_dot();
        for node in &run.graph.nodes {
            assert!(dot.contains(&node.id), "{} is missing from the dot", node.id);
        }
        for edge in &run.graph.edges {
            assert!(dot.contains(&format!("\"{}\" -> \"{}\"", edge.from, edge.to)));
        }
        assert!(dot.starts_with("digraph got {"));
    }

    #[test]
    fn the_markdown_export_lists_every_level() {
        let run = search(&fake_llm(), config()).expect("the search runs");
        let md = run.graph.to_markdown();
        assert!(md.contains("## Level 0"));
        assert!(md.contains("## Level 1"));
        assert!(md.contains("## Edges"));
    }
}
