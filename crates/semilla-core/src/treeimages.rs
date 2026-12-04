//! [R148-1] The image map of the library as data for the pairs of the bodies and of the
//! definitions (design 148): each old node with its image, and each new node. A node is a
//! function, a closure, a constant, a static, or a module.
//!
//! The node of a body or of a definition is the smallest node of its kind that holds its byte
//! range (the record of the compiler gives the range). An old item and a new item are one item
//! when the image of the node of the old item is the node of the new item.

use std::collections::BTreeMap;

/// A node of one tree: its file, its byte range (with its attributes and docs), and its kind
/// (`fn`, `closure`, `const`, `static`, or `module`).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct NodeAt {
    pub file: String,
    pub bytes: (usize, usize),
    pub kind: &'static str,
}

/// The nodes of the two trees: each old node with its image (`None` when no image exists), and
/// each new node.
#[derive(Clone, Debug, Default)]
pub struct NodeImages {
    pub old: Vec<(NodeAt, Option<NodeAt>)>,
    pub new: Vec<NodeAt>,
}

/// The nodes of one side by file.
type ByFile<'a> = BTreeMap<&'a str, Vec<&'a NodeAt>>;

/// The nodes of the two sides by file, for the lookups of one step.
pub struct ImageIndex<'a> {
    old: ByFile<'a>,
    new: ByFile<'a>,
    images: BTreeMap<&'a NodeAt, &'a NodeAt>,
}

impl NodeImages {
    /// The index of the nodes by file.
    #[must_use]
    pub fn index(&self) -> ImageIndex<'_> {
        let mut index = ImageIndex {
            old: ByFile::new(),
            new: ByFile::new(),
            images: BTreeMap::new(),
        };
        self.old.iter().for_each(|(node, image)| {
            index.old.entry(node.file.as_str()).or_default().push(node);
            if let Some(image) = image {
                index.images.insert(node, image);
            }
        });
        self.new
            .iter()
            .for_each(|node| index.new.entry(node.file.as_str()).or_default().push(node));
        index
    }
}

impl ImageIndex<'_> {
    /// The smallest node of one side of one of the kinds that holds the byte range.
    #[must_use]
    pub fn node_of(&self, old: bool, file: &str, (start, end): (usize, usize), kinds: &[&str]) -> Option<&NodeAt> {
        let side = if old { &self.old } else { &self.new };
        side.get(file)?
            .iter()
            .filter(|node| kinds.contains(&node.kind) && node.bytes.0 <= start && end <= node.bytes.1)
            .min_by_key(|node| node.bytes.1 - node.bytes.0)
            .copied()
    }

    /// The image of an old node, `None` when it has no image.
    #[must_use]
    pub fn image_of(&self, node: &NodeAt) -> Option<&NodeAt> {
        self.images.get(node).copied()
    }

    /// The image of the smallest old node of one of the kinds that holds the byte range.
    #[must_use]
    pub fn image(&self, file: &str, bytes: (usize, usize), kinds: &[&str]) -> Option<&NodeAt> {
        self.node_of(true, file, bytes, kinds).and_then(|node| self.images.get(node)).copied()
    }
}
