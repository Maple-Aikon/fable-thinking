//! `goot` — Graph-of-Operations Tool for the fable-thinking protocol.

pub mod cli;
pub mod config;
pub mod engine;
pub mod fixture;
pub mod floor;
pub mod graph;
pub mod json;
pub mod judge;
pub mod llm;
pub mod prompts;
pub mod py_sort;
pub mod rank;
pub mod rubric;
pub mod shape;
pub mod thought_score;
pub mod util;
pub mod validate;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
