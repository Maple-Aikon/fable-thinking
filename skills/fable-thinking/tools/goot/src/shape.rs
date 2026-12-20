//! The shape of a search — what the graph of operations actually looked like.
//!
//! Two searches, two topologies. `solve` fans out into N independent
//! branches: a star, one level, no edges between branches. `graph` walks a
//! DAG: levels of nodes, edges that carry an operation, and nodes that can
//! have two parents.
//!
//! `--explain-shape` reports the shape that actually happened. The point is
//! the uncomfortable case: a DAG search whose merge never fired is a star
//! wearing a DAG's clothes — and it was paid for at the DAG's price.

use crate::engine::Pipeline;
use crate::graph::{GraphRun, Op};
use crate::json::Json;

/// Which command produced the search.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// `goot graph` — a search that was supposed to walk a DAG.
    Graph,
    /// `goot solve` — a fan-out, one level, no edges between branches.
    Fanout,
}

/// The topology a search actually took.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Independent branches: one level, no edges between them.
    Star,
    /// A DAG: at least one merge edge, a node with two parents.
    Dag,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Star => "STAR",
            Kind::Dag => "DAG",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Kind::Star => "star",
            Kind::Dag => "dag",
        }
    }
}

/// What the search looked like from the outside.
#[derive(Debug, Clone)]
pub struct Shape {
    pub source: Source,
    pub kind: Kind,
    /// Levels walked. A fan-out is one level.
    pub levels: usize,
    /// Nodes per level, level 0 first.
    pub width: Vec<usize>,
    pub nodes: usize,
    pub edges: usize,
    /// Edge operations in a fixed order: GENERATE, ENHANCE, AGGREGATE.
    pub ops: Vec<(&'static str, usize)>,
    /// Nodes with more than one parent.
    pub merge_nodes: usize,
    /// Nodes the red team killed.
    pub killed: usize,
    /// The nodes that carried the answer forward.
    pub final_ids: Vec<String>,
    /// Model calls, when the engine counted them.
    pub calls: Option<usize>,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
}

impl Shape {
    /// One sentence: what this shape really was.
    pub fn verdict(&self) -> String {
        match (self.source, self.kind) {
            (Source::Graph, Kind::Dag) => format!(
                "a real DAG — {} merge node(s) reconciled routes, which a tree cannot do",
                self.merge_nodes
            ),
            (Source::Graph, Kind::Star) => {
                "collapsed to a STAR — no merge edge was produced: this run is a fan-out in \
                 graph clothing (widen --beam, add --roots or go deeper if the merge mattered)"
                    .to_string()
            }
            (Source::Fanout, _) => {
                "a fan-out — one level, every branch independent; `goot graph` adds levels and \
                 merge edges when the work has stages or two routes must be reconciled"
                    .to_string()
            }
        }
    }

    /// The human report: what ran, what it cost, what it really was.
    pub fn lines(&self) -> Vec<String> {
        let mut out = Vec::new();
        out.push(format!(
            "topology: {} · levels: {} · width: {}",
            self.kind.label(),
            self.levels,
            self.width
                .iter()
                .map(|w| w.to_string())
                .collect::<Vec<_>>()
                .join(" → ")
        ));
        let edges = if self.edges == 0 {
            "0 — no edges between branches".to_string()
        } else {
            format!(
                "{} — {}",
                self.edges,
                self.ops
                    .iter()
                    .map(|(l, c)| format!("{} {}", l, c))
                    .collect::<Vec<_>>()
                    .join(" · ")
            )
        };
        out.push(format!(
            "nodes: {} (killed {}) · edges: {}",
            self.nodes, self.killed, edges
        ));
        if !self.final_ids.is_empty() {
            out.push(format!("final: {}", self.final_ids.join(", ")));
        }
        out.push(format!("verdict: {}", self.verdict()));
        let tokens = self.prompt_tokens + self.completion_tokens;
        out.push(match self.calls {
            Some(c) => format!(
                "cost: {} model calls · {} prompt + {} completion = {} tokens",
                c, self.prompt_tokens, self.completion_tokens, tokens
            ),
            None => format!(
                "cost: {} prompt + {} completion = {} tokens",
                self.prompt_tokens, self.completion_tokens, tokens
            ),
        });
        out
    }

    /// The machine-readable shape.
    pub fn to_json(&self) -> Json {
        Json::obj(vec![
            ("kind", Json::string(self.kind.key())),
            ("source", Json::string(match self.source {
                Source::Graph => "graph",
                Source::Fanout => "fanout",
            })),
            ("levels", Json::num(self.levels as f64)),
            (
                "width",
                Json::arr(self.width.iter().map(|w| Json::num(*w as f64)).collect()),
            ),
            ("nodes", Json::num(self.nodes as f64)),
            ("edges", Json::num(self.edges as f64)),
            (
                "ops",
                Json::obj(
                    self.ops
                        .iter()
                        .map(|(l, c)| (*l, Json::num(*c as f64)))
                        .collect(),
                ),
            ),
            ("merge_nodes", Json::num(self.merge_nodes as f64)),
            ("killed", Json::num(self.killed as f64)),
            (
                "final",
                Json::arr(self.final_ids.iter().map(|id| Json::string(id)).collect()),
            ),
            (
                "calls",
                match self.calls {
                    Some(c) => Json::num(c as f64),
                    None => Json::Null,
                },
            ),
            ("prompt_tokens", Json::num(self.prompt_tokens as f64)),
            ("completion_tokens", Json::num(self.completion_tokens as f64)),
        ])
    }
}

/// The shape of a `goot graph` search.
pub fn of_graph(run: &GraphRun) -> Shape {
    let mut ops: Vec<(&'static str, usize)> =
        vec![("GENERATE", 0), ("ENHANCE", 0), ("AGGREGATE", 0)];
    for edge in &run.graph.edges {
        let label = edge.op.label();
        if let Some(slot) = ops.iter_mut().find(|(l, _)| *l == label) {
            slot.1 += 1;
        }
    }
    let aggregates = ops
        .iter()
        .find(|(l, _)| *l == "AGGREGATE")
        .map(|(_, c)| *c)
        .unwrap_or(0);
    Shape {
        source: Source::Graph,
        kind: if aggregates > 0 { Kind::Dag } else { Kind::Star },
        levels: run.graph.levels.len(),
        width: run.graph.levels.iter().map(|ids| ids.len()).collect(),
        nodes: run.graph.nodes.len(),
        edges: run.graph.edges.len(),
        ops,
        merge_nodes: run.graph.merge_nodes().len(),
        killed: run.graph.nodes.iter().filter(|n| n.killed).count(),
        final_ids: run.final_ids.clone(),
        calls: Some(run.calls),
        prompt_tokens: run.prompt_tokens,
        completion_tokens: run.completion_tokens,
    }
}

/// The shape of a `goot solve` fan-out.
pub fn of_pipeline(pipeline: &Pipeline) -> Shape {
    let killed = pipeline
        .attack
        .as_ref()
        .map(|a| a.killed_ids.len())
        .unwrap_or(0);
    Shape {
        source: Source::Fanout,
        kind: Kind::Star,
        levels: 1,
        width: vec![pipeline.branches.len()],
        nodes: pipeline.branches.len(),
        edges: 0,
        ops: vec![("GENERATE", 0), ("ENHANCE", 0), ("AGGREGATE", 0)],
        merge_nodes: 0,
        killed,
        final_ids: pipeline.kept_ids.clone(),
        calls: None,
        prompt_tokens: pipeline.prompt_tokens,
        completion_tokens: pipeline.completion_tokens,
    }
}

/// The edge operations, in report order.
pub fn op_label(op: Op) -> &'static str {
    op.label()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{AttackReport, Branch, PipelineConfig};
    use crate::graph::{Graph, Node};

    fn node(id: &str, parents: &[&str]) -> Node {
        Node {
            id: id.to_string(),
            depth: 0,
            parents: parents.iter().map(|p| p.to_string()).collect(),
            op: Op::Root,
            persona: "analyst".to_string(),
            persona_name: "Analyst".to_string(),
            text: String::new(),
            summary: String::new(),
            score: None,
            killed: false,
            killer: String::new(),
            prompt_tokens: 0,
            completion_tokens: 0,
        }
    }

    fn run_with(graph: Graph, final_ids: Vec<&str>, calls: usize) -> GraphRun {
        GraphRun {
            graph,
            answer: String::new(),
            floor: None,
            attack: None,
            final_ids: final_ids.iter().map(|id| id.to_string()).collect(),
            trace: Vec::new(),
            degraded: false,
            prompt_tokens: 100,
            completion_tokens: 20,
            llm_label: "test".to_string(),
            calls,
        }
    }

    #[test]
    fn a_merge_node_makes_the_shape_a_dag() {
        let mut g = Graph::default();
        g.add(node("n1", &[]));
        g.add(node("n2", &[]));
        g.add(node("n3", &["n1", "n2"]));
        // The engine links one AGGREGATE edge per parent.
        g.link("n1", "n3", Op::Aggregate);
        g.link("n2", "n3", Op::Aggregate);
        g.levels = vec![vec!["n1".into(), "n2".into()], vec!["n3".into()]];

        let shape = of_graph(&run_with(g, vec!["n3"], 7));
        assert_eq!(shape.kind, Kind::Dag);
        assert_eq!(shape.merge_nodes, 1);
        assert_eq!(shape.levels, 2);
        assert_eq!(shape.width, vec![2, 1]);
        assert_eq!(shape.calls, Some(7));
        assert_eq!(shape.edges, 2);
        assert_eq!(
            shape.ops,
            vec![("GENERATE", 0), ("ENHANCE", 0), ("AGGREGATE", 2)]
        );
        assert!(shape.verdict().contains("real DAG"));
    }

    #[test]
    fn a_graph_without_a_merge_is_a_star() {
        let mut g = Graph::default();
        g.add(node("n1", &[]));
        g.add(node("n2", &["n1"]));
        g.link("n1", "n2", Op::Generate);
        g.levels = vec![vec!["n1".into()], vec!["n2".into()]];

        let shape = of_graph(&run_with(g, vec!["n2"], 3));
        assert_eq!(shape.kind, Kind::Star);
        assert_eq!(shape.merge_nodes, 0);
        assert!(shape.verdict().contains("collapsed to a STAR"));
    }

    #[test]
    fn killed_nodes_are_counted() {
        let mut g = Graph::default();
        let mut dead = node("n1", &[]);
        dead.killed = true;
        g.add(dead);
        g.add(node("n2", &[]));
        g.levels = vec![vec!["n1".into(), "n2".into()]];

        let shape = of_graph(&run_with(g, vec!["n2"], 2));
        assert_eq!(shape.killed, 1);
        assert_eq!(shape.nodes, 2);
    }

    #[test]
    fn the_fan_out_is_always_a_star() {
        let pipeline = Pipeline {
            config: PipelineConfig {
                goal: "g".to_string(),
                ask: "a".to_string(),
                branches: 3,
                keep: 2,
                diversity_threshold: 0.5,
                temperature_generate: 0.8,
                temperature_judge: 0.2,
                use_llm: false,
            },
            branches: vec![
                Branch {
                    id: "c1".to_string(),
                    persona: "analyst".to_string(),
                    persona_name: "Analyst".to_string(),
                    text: String::new(),
                    summary: String::new(),
                    max_similarity: 0.0,
                    regenerated: false,
                    prompt_tokens: 0,
                    completion_tokens: 0,
                },
                Branch {
                    id: "c2".to_string(),
                    persona: "contrarian".to_string(),
                    persona_name: "Contrarian".to_string(),
                    text: String::new(),
                    summary: String::new(),
                    max_similarity: 0.0,
                    regenerated: false,
                    prompt_tokens: 0,
                    completion_tokens: 0,
                },
            ],
            scores: Vec::new(),
            attack: Some(AttackReport {
                killed_ids: vec!["c2".to_string()],
                objection: String::new(),
                weakest_link: String::new(),
                verdict: String::new(),
                parsed: false,
            }),
            kept_ids: vec!["c1".to_string()],
            answer: String::new(),
            floor: None,
            trace: Vec::new(),
            degraded: false,
            prompt_tokens: 10,
            completion_tokens: 5,
            llm_label: "test".to_string(),
        };
        let shape = of_pipeline(&pipeline);
        assert_eq!(shape.kind, Kind::Star);
        assert_eq!(shape.source, Source::Fanout);
        assert_eq!(shape.nodes, 2);
        assert_eq!(shape.killed, 1);
        assert_eq!(shape.width, vec![2]);
        assert_eq!(shape.calls, None);
        assert!(shape.verdict().contains("fan-out"));
    }

    #[test]
    fn the_report_names_the_topology_and_the_price() {
        let mut g = Graph::default();
        g.add(node("n1", &[]));
        g.add(node("n2", &["n1"]));
        g.link("n1", "n2", Op::Generate);
        g.levels = vec![vec!["n1".into()], vec!["n2".into()]];

        let shape = of_graph(&run_with(g, vec!["n2"], 3));
        let report = shape.lines().join("\n");
        assert!(report.contains("topology: STAR"));
        assert!(report.contains("width: 1 → 1"));
        assert!(report.contains("3 model calls"));
        assert!(report.contains("verdict:"));
    }
}
