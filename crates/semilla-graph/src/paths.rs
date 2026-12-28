//! The paths of a tree.

/// The rules for a path in a tree. The top of the tree is the empty path.
pub(crate) trait TreePath {
    /// The path `path` from this folder. A path out of the tree and a full path give none.
    fn join(&self, path: &str) -> Option<String>;
    /// This path as a path from the folder `folder`: `./b` or `./../a`.
    fn seen_from(&self, folder: &str) -> String;
    /// The path of this file from the folder `folder`, or `None` for a file that is not in it.
    fn inside(&self, folder: &str) -> Option<&str>;
    /// The names of the folders and of the file.
    fn names(&self) -> Vec<&str>;
    /// The folder of a file or of a folder. The top of the tree is in itself.
    fn folder(&self) -> &str;
    /// The folders of a file, from the nearest folder to the top of the tree. The top has none.
    fn folders(&self) -> impl Iterator<Item = &str>;
    fn file_name(&self) -> &str;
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

    fn inside(&self, folder: &str) -> Option<&str> {
        if folder.is_empty() {
            return Some(self);
        }
        self.strip_prefix(folder)?.strip_prefix('/')
    }

    fn names(&self) -> Vec<&str> {
        self.split('/').filter(|name| !name.is_empty()).collect()
    }

    fn folder(&self) -> &str {
        self.rsplit_once('/').map_or("", |(folder, _)| folder)
    }

    fn folders(&self) -> impl Iterator<Item = &str> {
        let own = std::iter::successors(Some(self), |path| (!path.is_empty()).then(|| path.folder()));
        own.skip(1)
    }

    fn file_name(&self) -> &str {
        self.rsplit_once('/').map_or(self, |(_, name)| name)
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
        assert_eq!(("a/b.ts".inside(""), "a/b.ts".inside("a")), (Some("a/b.ts"), Some("b.ts")));
        assert_eq!(("ab/c".inside("a"), "a".inside("a")), (None, None));
    }

    #[test]
    fn the_nearest_folder_of_a_path_comes_first() {
        assert_eq!("a/b/c.ts".folders().collect::<Vec<_>>(), ["a/b", "a", ""]);
        assert_eq!("".folders().count(), 0);
    }
}
