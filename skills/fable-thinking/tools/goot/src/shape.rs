//! The shape of a search — what the graph of operations actually looked like.
//!
//! Two searches, two topologies. `solve` fans out into N independent
//! branches: a star, one level, no edges between branches. `graph` walks a
//! DAG: levels of nodes, edges that carry an operation, and nodes that can
//! have two parents.
//!
//! `goot graph` reports the shape that actually happened, every run — there
//! is no flag to remember. The point is the uncomfortable case: a DAG search
//! whose merge never fired is a star wearing a DAG's clothes — and it was
//! paid for at the DAG's price.
//!
//! But a star is not always a failure. A search asked for one level is a
//! fan-out on purpose; a search with merging turned off cannot grow a merge
//! edge. The verdict therefore reads the *intent* of the run as well as its
//! result: [`Intent`] carries what was asked for, so the report can say
//! whether the shape is what the run was for, or whether the merge silently
//! never fired.

use crate::engine::Pipeline;
use crate::graph::{GraphRun, Op};
use crate::json::Json;

/// What the search was asked to do.
///
/// A shape on its own cannot tell a collapse from a choice: one level with
/// no merge edge is exactly what `--depth 1` asks for. The verdict has to
/// know the intent before it can call anything a failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Intent {
    /// Levels the search was asked to walk. 1 = the plain fan-out.
    pub depth: usize,
    /// Whether the search was allowed to merge two parents into one node.
    pub aggregate: bool,
}

impl Intent {
    pub fn new(depth: usize, aggregate: bool) -> Self {
        Intent { depth, aggregate }
    }
}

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
    /// What the search was asked to do, when the search had an intent to
    /// read: a graph run knows its depth and whether merging was allowed.
    pub intent: Option<Intent>,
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
    ///
    /// The verdict answers "does this shape match what the run was for?",
    /// not just "what is this shape?". A star that was asked for is not a
    /// collapse, and saying so is the difference between a report people
    /// read and a red label they learn to ignore.
    pub fn verdict(&self) -> String {
        match (self.source, self.kind) {
            (Source::Graph, Kind::Dag) => format!(
                "a real DAG — {} merge node(s) reconciled routes, which a tree cannot do",
                self.merge_nodes
            ),
            (Source::Graph, Kind::Star) => self.star_verdict(),
            (Source::Fanout, _) => {
                "a fan-out — one level, every branch independent; `goot graph` adds levels and \
                 merge edges when the work has stages or two routes must be reconciled"
                    .to_string()
            }
        }
    }

    /// A graph run that produced no merge edge. Which reading is right
    /// depends on what the run was asked to do.
    fn star_verdict(&self) -> String {
        let intent = match self.intent {
            Some(intent) => intent,
            // Without an intent the honest reading is the cautious one: the
            // artifact does not say what the run was asked for, so nothing
            // here may claim that the merge was supposed to fire.
            None => {
                return "no merge edge was produced — and this artifact does not record what \
                        the run was asked for, so it cannot be called a collapse on its own: it \
                        may be a requested fan-out (depth 1) or a tree (--no-aggregate)"
                    .to_string()
            }
        };

        if intent.depth <= 1 {
            // One level cannot have a merge edge. The star is the point.
            return "a plain fan-out by request — you asked for depth 1, so a star is what you \
                    bought; go deeper (--depth 2) when the work has stages"
                .to_string();
        }

        if !intent.aggregate {
            // Merging was turned off: no merge edge could appear.
            return "a tree, not a DAG — you turned merging off (--no-aggregate), so no merge edge \
                    could appear"
                .to_string();
        }

        // Depth 2 or more, merging allowed, and still no merge edge: the
        // merge never fired. This one is a real warning.
        "collapsed to a STAR — the merge never fired: no node got two parents (widen --beam, \
         add --roots, or go deeper if the merge mattered)"
            .to_string()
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
        match self.intent {
            Some(intent) => out.push(format!(
                "intent: depth {} · merge {}",
                intent.depth,
                if intent.aggregate { "allowed" } else { "off" }
            )),
            // A graph run whose artifact did not carry its intent: say so
            // instead of leaving the reader to assume there was one.
            None if self.source == Source::Graph => out.push(
                "intent: not recorded in this artifact — the verdict cannot call a collapse on \
                 its own"
                    .to_string(),
            ),
            None => {}
        }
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
            (
                "intent",
                match self.intent {
                    Some(intent) => Json::obj(vec![
                        ("depth", Json::num(intent.depth as f64)),
                        ("aggregate", Json::Bool(intent.aggregate)),
                    ]),
                    None => Json::Null,
                },
            ),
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
            // The verdict is the part a caller has to read: the shape alone
            // cannot tell a requested fan-out from a collapse.
            ("verdict", Json::string(self.verdict())),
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

    /// Read a shape back from its own JSON.
    ///
    /// The round trip is what lets a later session ask what shape an old run
    /// had: the report travels with the artifact — intent included — so the
    /// verdict read back is the verdict that was made, not a fresh guess.
    pub fn from_json(value: &Json) -> Option<Shape> {
        let kind = match value.get("kind").and_then(|v| v.as_str())? {
            "star" => Kind::Star,
            "dag" => Kind::Dag,
            _ => return None,
        };
        let source = match value.get("source").and_then(|v| v.as_str())? {
            "graph" => Source::Graph,
            "fanout" => Source::Fanout,
            _ => return None,
        };
        let intent = match value.get("intent").and_then(|v| v.get("depth")) {
            Some(depth) => Some(Intent {
                depth: depth.as_f64()? as usize,
                aggregate: value
                    .get("intent")
                    .and_then(|v| v.get("aggregate"))
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false),
            }),
            None => None,
        };
        let levels = value.get("levels").and_then(|v| v.as_f64())? as usize;
        let width: Vec<usize> = value
            .get("width")
            .and_then(|v| v.as_arr())
            .map(|items| {
                items
                    .iter()
                    .filter_map(|v| v.as_f64())
                    .map(|n| n as usize)
                    .collect()
            })
            .unwrap_or_default();
        let nodes = value.get("nodes").and_then(|v| v.as_f64())? as usize;
        let edges = value.get("edges").and_then(|v| v.as_f64())? as usize;
        let mut ops: Vec<(&'static str, usize)> =
            vec![("GENERATE", 0), ("ENHANCE", 0), ("AGGREGATE", 0)];
        if let Some(Json::Obj(fields)) = value.get("ops") {
            for (label, count) in fields {
                let count = count.as_f64().unwrap_or(0.0) as usize;
                if let Some(slot) = ops.iter_mut().find(|(l, _)| *l == label.as_str()) {
                    slot.1 = count;
                }
            }
        }
        let merge_nodes = value.get("merge_nodes").and_then(|v| v.as_f64())? as usize;
        let killed = value.get("killed").and_then(|v| v.as_f64())? as usize;
        let final_ids: Vec<String> = value
            .get("final")
            .and_then(|v| v.as_arr())
            .map(|items| {
                items
                    .iter()
                    .filter_map(|v| v.as_str())
                    .map(|id| id.to_string())
                    .collect()
            })
            .unwrap_or_default();
        let calls = value.get("calls").and_then(|v| v.as_f64()).map(|n| n as usize);
        let prompt_tokens = value.get("prompt_tokens").and_then(|v| v.as_f64()).unwrap_or(0.0) as u64;
        let completion_tokens = value
            .get("completion_tokens")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0) as u64;

        Some(Shape {
            source,
            kind,
            intent,
            levels,
            width,
            nodes,
            edges,
            ops,
            merge_nodes,
            killed,
            final_ids,
            calls,
            prompt_tokens,
            completion_tokens,
        })
    }
}

/// Read the shape out of an artifact: a graph run's `run.json`, a bare
/// `graph.json`, or a fan-out's `pipeline.json`.
///
/// A document that carries the shape answers with it verbatim — the intent
/// included, so the verdict is the one that was made. A document that does
/// not carry one is rebuilt from what it does carry, and the rebuild says
/// plainly that the intent was lost rather than inventing one.
pub fn from_document(doc: &Json) -> Option<Shape> {
    if let Some(stored) = doc.get("shape") {
        if let Some(shape) = Shape::from_json(stored) {
            return Some(shape);
        }
    }
    // The shape on its own: the file `goot graph --out` writes as shape.json.
    if doc.get("kind").is_some() && doc.get("source").is_some() {
        if let Some(shape) = Shape::from_json(doc) {
            return Some(shape);
        }
    }
    if let Some(graph) = doc.get("graph") {
        let mut shape = of_graph_document(graph)?;
        // A run document carries what the graph alone does not.
        if let Some(finals) = doc.get("final").and_then(|v| v.as_arr()) {
            shape.final_ids = finals
                .iter()
                .filter_map(|v| v.as_str())
                .map(|id| id.to_string())
                .collect();
        }
        if let Some(calls) = doc.get("calls").and_then(|v| v.as_f64()) {
            shape.calls = Some(calls as usize);
        }
        if let Some(usage) = doc.get("usage") {
            shape.prompt_tokens = usage
                .get("prompt_tokens")
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0) as u64;
            shape.completion_tokens = usage
                .get("completion_tokens")
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0) as u64;
        }
        return Some(shape);
    }
    if doc.get("nodes").is_some() {
        return of_graph_document(doc);
    }
    if doc.get("branches").is_some() {
        return of_pipeline_document(doc);
    }
    None
}

/// Rebuild the shape of a search from the graph document alone.
///
/// The graph does not record what the run was asked for, so the rebuild has
/// no intent: the verdict may not call the result a collapse.
fn of_graph_document(graph: &Json) -> Option<Shape> {
    let nodes = graph.get("nodes")?.as_arr()?;
    let empty: &[Json] = &[];
    let edges = graph.get("edges").and_then(|v| v.as_arr()).unwrap_or(empty);
    let levels = graph.get("levels").and_then(|v| v.as_arr()).unwrap_or(empty);

    let mut ops: Vec<(&'static str, usize)> =
        vec![("GENERATE", 0), ("ENHANCE", 0), ("AGGREGATE", 0)];
    for edge in edges {
        if let Some(label) = edge.get("op").and_then(|v| v.as_str()) {
            if let Some(slot) = ops.iter_mut().find(|(l, _)| *l == label) {
                slot.1 += 1;
            }
        }
    }
    let aggregates = ops
        .iter()
        .find(|(l, _)| *l == "AGGREGATE")
        .map(|(_, c)| *c)
        .unwrap_or(0);
    let merge_nodes = nodes
        .iter()
        .filter(|node| {
            node.get("parents")
                .and_then(|v| v.as_arr())
                .map(|parents| parents.len() > 1)
                .unwrap_or(false)
        })
        .count();
    let killed = nodes
        .iter()
        .filter(|node| node.get("killed").and_then(|v| v.as_bool()).unwrap_or(false))
        .count();
    let width: Vec<usize> = levels
        .iter()
        .map(|level| level.as_arr().map(|ids| ids.len()).unwrap_or(0))
        .collect();

    Some(Shape {
        source: Source::Graph,
        kind: if aggregates > 0 { Kind::Dag } else { Kind::Star },
        intent: None,
        levels: width.len(),
        width,
        nodes: nodes.len(),
        edges: edges.len(),
        ops,
        merge_nodes,
        killed,
        final_ids: Vec::new(),
        calls: None,
        prompt_tokens: 0,
        completion_tokens: 0,
    })
}

/// The shape of a fan-out, read back from a `pipeline.json`.
///
/// A fan-out is one level with no edges by definition: the shape carries no
/// information the trace does not already carry, and the tool never reports
/// it during a run. It is still readable here, because the question "what
/// did that run do?" deserves an answer.
fn of_pipeline_document(doc: &Json) -> Option<Shape> {
    let branches = doc.get("branches")?.as_arr()?;
    let kept: Vec<String> = doc
        .get("kept")
        .and_then(|v| v.as_arr())
        .map(|items| {
            items
                .iter()
                .filter_map(|v| v.as_str())
                .map(|id| id.to_string())
                .collect()
        })
        .unwrap_or_default();
    let killed = doc
        .get("attack")
        .and_then(|attack| attack.get("killed_ids"))
        .and_then(|v| v.as_arr())
        .map(|items| items.len())
        .unwrap_or(0);
    let (prompt_tokens, completion_tokens) = match doc.get("usage") {
        Some(usage) => (
            usage
                .get("prompt_tokens")
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0) as u64,
            usage
                .get("completion_tokens")
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0) as u64,
        ),
        None => (0, 0),
    };

    Some(Shape {
        source: Source::Fanout,
        kind: Kind::Star,
        intent: None,
        levels: 1,
        width: vec![branches.len()],
        nodes: branches.len(),
        edges: 0,
        ops: vec![("GENERATE", 0), ("ENHANCE", 0), ("AGGREGATE", 0)],
        merge_nodes: 0,
        killed,
        final_ids: kept,
        calls: None,
        prompt_tokens,
        completion_tokens,
    })
}

/// The shape of a `goot graph` search, read against what it was asked to do.
pub fn of_graph(run: &GraphRun, intent: Intent) -> Shape {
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
        intent: Some(intent),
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
///
/// A fan-out is one level with no edges by definition, so the shape carries
/// no information the trace does not already carry: the tool never reports
/// it. The function stays for callers that want the shape as data.
pub fn of_pipeline(pipeline: &Pipeline) -> Shape {
    let killed = pipeline
        .attack
        .as_ref()
        .map(|a| a.killed_ids.len())
        .unwrap_or(0);
    Shape {
        source: Source::Fanout,
        kind: Kind::Star,
        intent: None,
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
    use crate::engine::{AttackReport, Branch, Kill, PipelineConfig};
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

        let shape = of_graph(&run_with(g, vec!["n3"], 7), Intent::new(2, true));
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

        let shape = of_graph(&run_with(g, vec!["n2"], 3), Intent::new(2, true));
        assert_eq!(shape.kind, Kind::Star);
        assert_eq!(shape.merge_nodes, 0);
        assert!(shape.verdict().contains("collapsed to a STAR"));
    }

    #[test]
    fn a_one_level_run_is_a_fan_out_by_request_not_a_collapse() {
        let mut g = Graph::default();
        g.add(node("n1", &[]));
        g.add(node("n2", &[]));
        g.levels = vec![vec!["n1".into(), "n2".into()]];

        let shape = of_graph(&run_with(g, vec!["n1"], 2), Intent::new(1, true));
        assert_eq!(shape.kind, Kind::Star);
        let verdict = shape.verdict();
        assert!(
            verdict.contains("fan-out by request"),
            "a requested fan-out is not a collapse: {}",
            verdict
        );
        assert!(
            !verdict.contains("collapsed"),
            "a requested fan-out must not be labelled a collapse: {}",
            verdict
        );
    }

    #[test]
    fn a_run_with_merging_off_is_a_tree_not_a_collapse() {
        let mut g = Graph::default();
        g.add(node("n1", &[]));
        g.add(node("n2", &["n1"]));
        g.link("n1", "n2", Op::Generate);
        g.levels = vec![vec!["n1".into()], vec!["n2".into()]];

        let shape = of_graph(&run_with(g, vec!["n2"], 3), Intent::new(2, false));
        let verdict = shape.verdict();
        assert!(
            verdict.contains("tree, not a DAG"),
            "merging was turned off, so no merge edge could appear: {}",
            verdict
        );
        assert!(
            !verdict.contains("collapsed"),
            "a tree that was asked for is not a collapse: {}",
            verdict
        );
    }

    #[test]
    fn the_report_shows_the_intent_it_read_the_verdict_against() {
        let mut g = Graph::default();
        g.add(node("n1", &[]));
        g.add(node("n2", &["n1"]));
        g.link("n1", "n2", Op::Generate);
        g.levels = vec![vec!["n1".into()], vec!["n2".into()]];

        let shape = of_graph(&run_with(g, vec!["n2"], 3), Intent::new(3, true));
        let report = shape.lines().join("\n");
        assert!(report.contains("intent: depth 3 · merge allowed"));
    }

    #[test]
    fn the_machine_readable_shape_carries_the_verdict() {
        let mut g = Graph::default();
        g.add(node("n1", &[]));
        g.add(node("n2", &["n1"]));
        g.link("n1", "n2", Op::Generate);
        g.levels = vec![vec!["n1".into()], vec!["n2".into()]];

        let shape = of_graph(&run_with(g, vec!["n2"], 3), Intent::new(2, true));
        let json = shape.to_json();
        let verdict = json
            .get("verdict")
            .and_then(|v| v.as_str())
            .expect("the verdict travels with the shape");
        assert!(
            verdict.contains("collapsed to a STAR"),
            "the collapse has to survive the trip to JSON: {}",
            verdict
        );
        let intent = json.get("intent").expect("the intent travels too");
        assert_eq!(intent.get("depth").and_then(|v| v.as_f64()), Some(2.0));
        assert_eq!(intent.get("aggregate").and_then(|v| v.as_bool()), Some(true));
    }

    #[test]
    fn killed_nodes_are_counted() {
        let mut g = Graph::default();
        let mut dead = node("n1", &[]);
        dead.killed = true;
        g.add(dead);
        g.add(node("n2", &[]));
        g.levels = vec![vec!["n1".into(), "n2".into()]];

        let shape = of_graph(&run_with(g, vec!["n2"], 2), Intent::new(2, true));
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
                candidates: Vec::new(),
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
                kills: vec![Kill {
                    branch_id: "c2".to_string(),
                    reason: "the branch states a mechanism that does not hold".to_string(),
                }],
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

        let shape = of_graph(&run_with(g, vec!["n2"], 3), Intent::new(2, true));
        let report = shape.lines().join("\n");
        assert!(report.contains("topology: STAR"));
        assert!(report.contains("width: 1 → 1"));
        assert!(report.contains("3 model calls"));
        assert!(report.contains("verdict:"));
    }

    #[test]
    fn a_shape_survives_the_round_trip_through_json() {
        let mut g = Graph::default();
        g.add(node("n1", &[]));
        g.add(node("n2", &[]));
        g.add(node("n3", &["n1", "n2"]));
        g.link("n1", "n3", Op::Aggregate);
        g.link("n2", "n3", Op::Aggregate);
        g.levels = vec![vec!["n1".into(), "n2".into()], vec!["n3".into()]];

        let original = of_graph(&run_with(g, vec!["n3"], 7), Intent::new(2, true));
        let read_back = Shape::from_json(&original.to_json()).expect("the shape reads back");
        assert_eq!(read_back.kind, original.kind);
        assert_eq!(read_back.source, original.source);
        assert_eq!(read_back.intent, original.intent);
        assert_eq!(read_back.levels, original.levels);
        assert_eq!(read_back.width, original.width);
        assert_eq!(read_back.nodes, original.nodes);
        assert_eq!(read_back.edges, original.edges);
        assert_eq!(read_back.ops, original.ops);
        assert_eq!(read_back.merge_nodes, original.merge_nodes);
        assert_eq!(read_back.killed, original.killed);
        assert_eq!(read_back.final_ids, original.final_ids);
        assert_eq!(read_back.calls, original.calls);
        assert_eq!(
            read_back.verdict(),
            original.verdict(),
            "the verdict read back must be the verdict that was made"
        );
    }

    #[test]
    fn a_graph_document_without_an_intent_does_not_get_one() {
        let mut g = Graph::default();
        g.add(node("n1", &[]));
        g.add(node("n2", &["n1"]));
        g.link("n1", "n2", Op::Generate);
        g.levels = vec![vec!["n1".into()], vec!["n2".into()]];

        let rebuilt = from_document(&g.to_json()).expect("the graph document reconstructs");
        assert!(rebuilt.intent.is_none());
        assert!(
            !rebuilt.verdict().contains("collapsed"),
            "without the intent the rebuild may not call the run a collapse: {}",
            rebuilt.verdict()
        );
    }

    #[test]
    fn a_run_document_reads_the_shape_it_carries() {
        let mut g = Graph::default();
        g.add(node("n1", &[]));
        g.add(node("n2", &["n1"]));
        g.link("n1", "n2", Op::Generate);
        g.levels = vec![vec!["n1".into()], vec!["n2".into()]];

        let run = run_with(g, vec!["n2"], 3);
        let intent = Intent::new(3, true);
        let document = Json::obj(vec![
            ("graph", run.graph.to_json()),
            ("shape", of_graph(&run, intent).to_json()),
            (
                "final",
                Json::arr(vec![Json::string("n2")]),
            ),
            ("calls", Json::num(3.0)),
        ]);
        let read_back = from_document(&document).expect("the run document reads back");
        assert_eq!(read_back.intent, Some(intent));
        assert_eq!(read_back.final_ids, vec!["n2".to_string()]);
        assert_eq!(read_back.calls, Some(3));
    }

    #[test]
    fn a_fan_out_document_reads_back_as_a_fan_out() {
        let document = Json::obj(vec![
            (
                "branches",
                Json::arr(vec![Json::string("one"), Json::string("two")]),
            ),
            ("kept", Json::arr(vec![Json::string("c1")])),
            (
                "attack",
                Json::obj(vec![(
                    "killed_ids",
                    Json::arr(vec![Json::string("c2")]),
                )]),
            ),
        ]);
        let read_back = from_document(&document).expect("the fan-out document reads back");
        assert_eq!(read_back.source, Source::Fanout);
        assert_eq!(read_back.kind, Kind::Star);
        assert_eq!(read_back.nodes, 2);
        assert_eq!(read_back.killed, 1);
        assert_eq!(read_back.final_ids, vec!["c1".to_string()]);
    }
}
