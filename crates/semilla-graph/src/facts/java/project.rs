//! The description of a Java project.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use regex::Regex;
use semilla_tools::paths::TreePath;

/// The package of a file.
static PACKAGE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^\s*package\s+([\w.]+)\s*;").expect("a correct pattern"));

/// The folders where the packages start, such as `src/main/java`.
pub(super) struct Roots(BTreeSet<String>);

impl Roots {
    /// The two trees have one name for the project: it is a part of the address of a library file.
    const PROJECT: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<projectDescription>
  <name>semilla</name>
  <buildSpec><buildCommand><name>org.eclipse.jdt.core.javabuilder</name></buildCommand></buildSpec>
  <natures><nature>org.eclipse.jdt.core.javanature</nature></natures>
</projectDescription>
"#;

    /// The patterns that each root excludes. The server needs a folder for the classes, and that
    /// folder must not be a part of a root. With a description of a module, the server would need a
    /// project for each module.
    const EXCLUDED: &str = "**/module-info.java|.semilla-classes/";

    /// The folder of a file and its package give the root. A file whose folder has not the name of
    /// its package gives none, but a file outside of each root needs one.
    pub(super) fn of(files: &BTreeMap<String, String>) -> Roots {
        let roots = files.iter().filter_map(|(path, text)| Roots::root(path.folder(), text)).collect();
        files.keys().fold(Roots(roots), |mut roots, path| {
            if !roots.0.iter().any(|root| path.inside(root).is_some()) {
                roots.0.insert(path.folder().to_string());
            }
            roots
        })
    }

    fn root(folder: &str, text: &str) -> Option<String> {
        let Some(package) = PACKAGE.captures(text) else {
            return Some(folder.to_string());
        };
        let package = package[1].replace('.', "/");
        let root = folder.strip_suffix(&package)?;
        root.strip_suffix('/').or_else(|| root.is_empty().then_some(root)).map(str::to_string)
    }

    /// The files of the description.
    pub(super) fn description(&self) -> Vec<(String, String)> {
        let entries = self.0.iter().map(|root| {
            let inner = self.0.iter().filter_map(|other| other.inside(root)).filter(|inner| !inner.is_empty());
            let excluded: Vec<String> = std::iter::once(Roots::EXCLUDED.to_string())
                .chain(inner.map(|inner| format!("{inner}/")))
                .collect();
            let (root, excluded) = (Roots::escaped(root), Roots::escaped(&excluded.join("|")));
            format!("  <classpathentry kind=\"src\" path=\"{root}\" excluding=\"{excluded}\"/>\n")
        });
        let classes = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<classpath>\n{}  <classpathentry kind=\"con\" path=\"org.eclipse.jdt.launching.JRE_CONTAINER\"/>\n  \
             <classpathentry kind=\"output\" path=\".semilla-classes\"/>\n</classpath>\n",
            entries.collect::<String>()
        );
        vec![(".project".to_string(), Roots::PROJECT.to_string()), (".classpath".to_string(), classes)]
    }

    fn escaped(text: &str) -> String {
        text.replace('&', "&amp;").replace('<', "&lt;").replace('"', "&quot;")
    }
}
