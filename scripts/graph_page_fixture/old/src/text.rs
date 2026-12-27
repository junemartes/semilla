//! Functions for texts.

/// Replace each run of spaces by one space.
pub fn squeeze(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The text in capital letters.
pub fn shout(text: &str) -> String {
    text.to_uppercase()
}

/// Break a text into lines of at most `width` characters.
///
/// A word that is longer than a line stays whole:
///
/// ```text
/// wrap("a long word", 3) = ["a", "long", "word"]
/// ```
pub fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = vec![String::new()];
    for word in text.split(' ') {
        let line = lines.last_mut().unwrap();
        if line.is_empty() {
            line.push_str(word);
        } else if line.len() + word.len() < width {
            line.push(' ');
            line.push_str(word);
        } else {
            lines.push(word.to_owned());
        }
    }
    lines
}
