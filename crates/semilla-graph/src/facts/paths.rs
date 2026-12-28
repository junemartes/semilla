//! The paths of a tree.

/// The rules for a path in a tree. The top of the tree is the empty path.
pub(super) trait TreePath {
    /// The path `path` from this folder. A path out of the tree and a full path give none.
    fn join(&self, path: &str) -> Option<String>;
    /// This path as a path from the folder `folder`: `./b` or `./../a`.
    fn seen_from(&self, folder: &str) -> String;
    /// The names of the folders and of the file.
    fn names(&self) -> Vec<&str>;
}

impl TreePath for str {
    fn join(&self, path: &str) -> Option<String> {
        if path.starts_with('/') {
            return None;
        }
        let all = path.split('/').filter(|name| !matches!(*name, "" | "."));
        let joined = all.into_iter().try_fold(self.names(), |mut names, name| {
            if name == ".." {
                names.pop()?;
            } else {
                names.push(name);
            }
            Some(names)
        });
        joined.map(|names| names.join("/"))
    }

    fn seen_from(&self, folder: &str) -> String {
        let (names, folder) = (self.names(), folder.names());
        let common = names.iter().zip(&folder).take_while(|(name, other)| name == other).count();
        let up = std::iter::repeat_n("..", folder.len() - common);
        let parts: Vec<&str> = std::iter::once(".").chain(up).chain(names[common..].iter().copied()).collect();
        parts.join("/")
    }

    fn names(&self) -> Vec<&str> {
        self.split('/').filter(|name| !name.is_empty()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::TreePath;

    #[test]
    fn a_path_from_a_folder() {
        assert_eq!("a/b".join("./c/../d/*").as_deref(), Some("a/b/d/*"));
        assert_eq!("a".join("../../d"), None);
        assert_eq!("a".join("/d"), None);
        assert_eq!("a/b.ts".seen_from(""), "./a/b.ts");
        assert_eq!("a/b.ts".seen_from("a/c/d"), "./../../b.ts");
        assert_eq!("a".seen_from("a"), ".");
    }
}
