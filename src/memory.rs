use crate::{
    catalog::{self, rows},
    db, files, workspace as ws,
};
use anyhow::{ensure, Context, Result};
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use uuid::Uuid;

mod sources;
mod study;
pub use sources::Background;
mod chronicle;
mod links;
mod revisit;
#[cfg(test)]
pub(crate) mod tests;
pub use chronicle::{annual, imports, timeline};
pub use links::{add_link, adjacent, ideas, mentions, remove_link};
use revisit::verified_clue;
pub use revisit::{clues, evidence_scope, observe, refresh, respond, toggle_scope};
pub use study::{attempt, change_status, configure, draft, promote, questions, story};

fn field<'a>(r: &'a Value, key: &str) -> &'a str {
    r[key].as_str().unwrap_or("")
}
fn local(db: &Connection) -> Result<()> {
    ensure!(!db::is_demo(db), "演示只读");
    Ok(())
}
fn today() -> String {
    chrono::Local::now().date_naive().to_string()
}
