//! The graph view: the review page for a phone.
//!
//! The page reads its data from the folder `graph/` next to it:
//!
//! - `state.json`: the title, the steps, and the state of the facts ([`PageState`]);
//! - `DATA/STEP/NAME`: the files of one step. `DATA` is a field of the state.
//!
//! The first data has no names and no types, so the page opens soon. The full data comes when
//! the language servers are ready. The two have different folders, so a page never mixes them.

use std::collections::BTreeMap;
use std::io::Write as _;

use base64::Engine as _;
use flate2::Compression;
use flate2::write::GzEncoder;
use serde::Serialize;

mod folder;
mod offline;
mod serve;

pub use serve::{GraphFeed, router};

/// The answer to `graph/state.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PageState {
    pub title: String,
    /// The change that the page shows. The browser keeps the read marks under this text.
    pub key: String,
    pub steps: Vec<StepTitle>,
    pub facts: FactsState,
    pub data: DataFolder,
    /// What the reviewer must know about the facts.
    pub note: Option<String>,
    pub links: Vec<PageLink>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct StepTitle {
    pub step: usize,
    pub title: String,
}

/// A link in the menu of the page to a different view of the same change.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PageLink {
    pub label: String,
    pub href: String,
}

/// The names and the types of the language servers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum FactsState {
    Ready,
    Working,
    None,
}

/// The folder of the data that the page reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum DataFolder {
    First,
    Full,
}

impl DataFolder {
    /// The name of the folder, as `state.json` gives it.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::First => "first",
            Self::Full => "full",
        }
    }
}

/// One version of the data of a page.
#[derive(Clone, Debug)]
pub struct GraphData {
    pub state: PageState,
    /// The JSON text of each file by `STEP/NAME`, for example `1/index.json`.
    pub files: BTreeMap<String, String>,
}

/// The gzip form of the files of one version. A review of a large project has 40 MiB of text.
#[derive(Clone, Debug)]
pub struct PackedGraph {
    pub state: PageState,
    files: BTreeMap<String, Vec<u8>>,
}

fn gzip(bytes: &[u8]) -> std::io::Result<Vec<u8>> {
    let mut out = GzEncoder::new(Vec::new(), Compression::new(4));
    out.write_all(bytes)?;
    out.finish()
}

impl GraphData {
    /// # Errors
    /// The compression of a file fails.
    pub fn packed(&self) -> std::io::Result<PackedGraph> {
        let files: Vec<(&String, &String)> = self.files.iter().collect();
        let workers = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
        let parts = std::thread::scope(|scope| {
            let threads: Vec<_> = files
                .chunks(files.len().div_ceil(workers).max(64))
                .map(|part| scope.spawn(move || part.iter().map(|(name, text)| Ok(((*name).clone(), gzip(text.as_bytes())?))).collect()))
                .collect();
            threads
                .into_iter()
                .map(|thread| thread.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)))
                .collect::<std::io::Result<Vec<Vec<_>>>>()
        })?;
        Ok(PackedGraph {
            state: self.state.clone(),
            files: parts.into_iter().flatten().collect(),
        })
    }

    /// The base64 text of one gzip file with all data: an object with the parsed value of
    /// `state.json` and of each file.
    fn embedded(&self) -> anyhow::Result<String> {
        let mut out = GzEncoder::new(Vec::new(), Compression::new(6));
        write!(out, "{{\"state.json\":{}", serde_json::to_string(&self.state)?)?;
        self.files
            .iter()
            .try_for_each(|(name, text)| write!(out, ",{}:{text}", serde_json::Value::from(name.as_str())))?;
        out.write_all(b"}")?;
        Ok(base64::engine::general_purpose::STANDARD.encode(out.finish()?))
    }
}
