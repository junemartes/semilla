//! The parts of an item path: the owner, the name, and a twin number.

mod paths;
pub(crate) use paths::OwnPaths;

/// The owner of an entity: the struct of a field, else the parent path.
pub(crate) fn owner(path: &str) -> &str {
    if let Some((owner, field)) = path.rsplit_once('.').filter(|(_, field)| !field.contains("::")) {
        let _ = field;
        return owner;
    }
    path.rsplit_once("::").map_or("", |(parent, _)| parent)
}

pub(crate) fn name(path: &str) -> &str {
    let last = path.rsplit("::").next().unwrap_or(path);
    last.rsplit_once('.').map_or(last, |(_, field)| field)
}

/// The plain path of a twin key (`a::f#1` → `a::f`), or `None` for a path with no twin number.
pub(crate) fn twin_base(path: &str) -> Option<&str> {
    let (base, number) = path.rsplit_once('#')?;
    (!number.is_empty() && number.chars().all(|c| c.is_ascii_digit()) && !base.is_empty()).then_some(base)
}
