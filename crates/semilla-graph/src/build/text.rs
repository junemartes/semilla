//! The characters and the words of a source text.

/// The rules for the text of a line. A position is a count of characters.
pub(super) trait SourceText {
    /// The count of the characters before the first character that is not white space.
    fn indent(&self) -> usize;
    /// The position of each character that is not white space.
    fn solid(&self) -> Vec<usize>;
    /// The position of a byte. A byte in a character has the position of the character.
    fn position(&self, byte: usize) -> usize;
    /// The longest parts that have only word characters or only other characters.
    fn runs(&self) -> Runs<'_>;
    /// The last word of the text. The characters after it do not count.
    fn last_word(&self) -> &str;
    /// True when the text has `part` with no character that `joins` accepts at its two ends.
    fn has_alone(&self, part: &str, joins: Joins) -> bool;
}

/// The characters that make a found part a piece of a longer name.
#[derive(Clone, Copy, Debug)]
pub(super) enum Joins {
    /// The name of an item: a word character on each side.
    Word,
    /// The name of a file: also `-` on each side and `.` before it.
    FileName,
}

impl Joins {
    fn before(self, ch: char) -> bool {
        ch.in_word() || matches!(self, Joins::FileName) && matches!(ch, '.' | '-')
    }

    fn after(self, ch: char) -> bool {
        ch.in_word() || matches!(self, Joins::FileName) && ch == '-'
    }
}

/// The kind of one character.
pub(super) trait WordChar {
    /// True for a letter, a digit, and `_`.
    fn in_word(self) -> bool;
}

impl WordChar for char {
    fn in_word(self) -> bool {
        self.is_alphanumeric() || self == '_'
    }
}

/// The parts of a text, in their order. Together they are the full text.
#[derive(Clone, Debug)]
pub(super) struct Runs<'a>(&'a str);

impl<'a> Iterator for Runs<'a> {
    type Item = &'a str;

    fn next(&mut self) -> Option<&'a str> {
        let word = self.0.chars().next()?.in_word();
        let end = self.0.find(|ch: char| ch.in_word() != word).unwrap_or(self.0.len());
        let (run, rest) = self.0.split_at(end);
        self.0 = rest;
        Some(run)
    }
}

impl<'a> Runs<'a> {
    /// Only the parts with word characters.
    pub(super) fn words(self) -> impl Iterator<Item = &'a str> {
        self.filter(|run| run.starts_with(WordChar::in_word))
    }
}

impl SourceText for str {
    fn indent(&self) -> usize {
        self.chars().take_while(|ch| ch.is_whitespace()).count()
    }

    fn solid(&self) -> Vec<usize> {
        self.chars().enumerate().filter(|(_, ch)| !ch.is_whitespace()).map(|(at, _)| at).collect()
    }

    fn position(&self, byte: usize) -> usize {
        self[..self.floor_char_boundary(byte)].chars().count()
    }

    fn runs(&self) -> Runs<'_> {
        Runs(self)
    }

    fn last_word(&self) -> &str {
        let text = self.trim_end_matches(|ch: char| !ch.in_word());
        text.rfind(|ch: char| !ch.in_word())
            .map_or(text, |at| text[at..].trim_start_matches(|ch: char| !ch.in_word()))
    }

    fn has_alone(&self, part: &str, joins: Joins) -> bool {
        self.match_indices(part).any(|(at, _)| {
            let before = self[..at].chars().next_back();
            let after = self[at + part.len()..].chars().next();
            !before.is_some_and(|ch| joins.before(ch)) && !after.is_some_and(|ch| joins.after(ch))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{Joins, SourceText};

    #[test]
    fn a_position_counts_characters_and_a_byte_in_a_character_goes_back_to_its_start() {
        assert_eq!([0, 1, 2, 3, 9].map(|byte| "aéb".position(byte)), [0, 1, 1, 2, 3]);
    }

    #[test]
    fn the_last_word_of_a_symbol_has_no_sign_after_it() {
        assert_eq!("lib/a/impl#[T][`Into<U>`]into().".last_word(), "into");
        assert_eq!("lib/a/Map#".last_word(), "Map");
        assert_eq!("##".last_word(), "");
    }

    #[test]
    fn a_file_name_in_a_longer_name_is_not_found() {
        assert!("open('web/app.js')".has_alone("app.js", Joins::FileName));
        assert!(!"open('my.app.js')".has_alone("app.js", Joins::FileName));
        assert!(!"open('app.js-old')".has_alone("app.js", Joins::FileName));
        assert!("app.js-old".has_alone("app.js", Joins::Word));
    }
}
