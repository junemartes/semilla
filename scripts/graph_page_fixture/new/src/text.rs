//! Functions for texts.

/// Split the day from the text of a task.
pub fn split_day(rest: &str) -> (Option<u32>, &str) {
    match rest.split_once(' ') {
        Some((day, title)) if day.parse::<u32>().is_ok() => (day.parse().ok(), title),
        _ => (None, rest),
    }
}

/// Replace each run of spaces by one space.
pub fn collapse(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}
