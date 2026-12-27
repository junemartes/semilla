//! The graph view as one file that works with no server.

use super::GraphData;
use crate::assets::{AssetKind, GRAPH_ASSETS, GRAPH_PAGE, GraphAsset};

impl GraphData {
    /// One HTML file with the page, its styles, its scripts, and all data.
    ///
    /// # Errors
    /// The data cannot be encoded, or the page does not load one of its files.
    pub fn offline_html(&self) -> anyhow::Result<String> {
        let page = GRAPH_ASSETS
            .iter()
            .try_fold(GRAPH_PAGE.text.to_string(), |page, asset| asset.placed_in(&page))?;
        let data = format!(
            "<script type=\"application/octet-stream\" id=\"graph-data\">{}</script>\n</head>",
            self.embedded()?
        );
        Ok(page.replacen("</head>", &data, 1))
    }
}

impl GraphAsset {
    /// The page with the text of this file in place of the tag that loads it.
    fn placed_in(&self, page: &str) -> anyhow::Result<String> {
        let (tag, text) = match self.kind {
            AssetKind::Page => anyhow::bail!("the page does not load itself"),
            AssetKind::Style => (
                format!("<link rel=\"stylesheet\" href=\"{}\">", self.name),
                format!("<style>\n{}</style>", self.text),
            ),
            AssetKind::Script => (
                format!("<script src=\"{}\"></script>", self.name),
                format!("<script>\n{}</script>", self.text.replace("</script", "<\\/script")),
            ),
        };
        anyhow::ensure!(page.contains(&tag), "the page does not load {}", self.name);
        Ok(page.replacen(&tag, &text, 1))
    }
}
