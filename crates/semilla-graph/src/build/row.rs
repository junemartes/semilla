//! One line of a card, with the changed characters and the links of its names.

use std::fmt::{self, Display, Formatter, Write as _};

use super::layout::Laid;
use super::text::SourceText;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Side {
    Old,
    New,
}

/// What a row shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Class {
    /// A line with no change.
    Plain,
    Added,
    Deleted,
    /// A note of the check in place of code.
    Note,
    /// A line that has a different place and no other change.
    Moved,
    /// All lines of one move, by the number of the move.
    Move(usize),
}

/// The target of a name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Target {
    /// A variable or a type parameter, by its number in the file.
    Variable(u32),
    Item {
        member: usize,
        library: bool,
    },
    /// A field, a variant, or a name with no card, and the item that has its definition.
    Part {
        part: usize,
        home: Option<usize>,
        library: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Link {
    pub(super) target: Target,
    /// True for the name in its own definition.
    pub(super) definition: bool,
}

/// The characters from the first position to the character before the second position.
pub(super) type Range = [usize; 2];

/// The properties of one character.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Mark {
    changed: bool,
    link: Option<Link>,
}

/// Characters that are side by side and have the same properties.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Piece {
    size: usize,
    mark: Mark,
}

/// The text of a row.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Code {
    pub(super) indent: usize,
    pub(super) text: String,
    pieces: Vec<Piece>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Row {
    pub(super) class: Class,
    pub(super) code: Code,
    /// The line of the new file that the row shows, or that the row is next to. It is 0 when
    /// the item has no text in the new tree.
    pub(super) line: u32,
    /// The line of the old file, for a row with old text.
    pub(super) old_line: Option<u32>,
}

/// The text of one source line without the white space at its ends. The positions count from
/// the start of this text.
pub(super) struct Paint<'s> {
    pub(super) text: &'s str,
    pub(super) changed: &'s [Range],
    /// A later link replaces an earlier link at the same characters.
    pub(super) links: &'s [(Range, Link)],
}

impl Paint<'_> {
    /// The rows of the line. The layout changes only the white space, so a mark of the source
    /// goes to a row by the count of the other characters before it.
    pub(super) fn rows(&self, laid: Vec<Laid>) -> Vec<Code> {
        let marks = if self.changed.is_empty() && self.links.is_empty() {
            Vec::new()
        } else {
            self.marks()
        };
        let mut marks = marks.into_iter();
        laid.into_iter().map(|laid| Code::marked(laid, &mut marks)).collect()
    }

    /// The mark of each character that is not white space.
    fn marks(&self) -> Vec<Mark> {
        let solid = self.text.solid();
        let mut marks = vec![Mark::default(); solid.len()];
        let rank = |position: usize| solid.partition_point(|&at| at < position);
        let span = |[first, last]: Range| rank(first)..rank(last);
        self.changed.iter().for_each(|&range| {
            marks.get_mut(span(range)).into_iter().flatten().for_each(|mark| mark.changed = true);
        });
        self.links.iter().for_each(|&(range, link)| {
            marks.get_mut(span(range)).into_iter().flatten().for_each(|mark| mark.link = Some(link));
        });
        marks
    }
}

impl Code {
    /// A line with no mark.
    pub(super) fn plain(indent: usize, text: String) -> Code {
        Code::marked(Laid { indent, text }, &mut Vec::new().into_iter())
    }

    /// The row takes the next marks for its characters. A space between two changed characters
    /// is changed.
    fn marked(laid: Laid, marks: &mut std::vec::IntoIter<Mark>) -> Code {
        let Laid { indent, text } = laid;
        let found: Vec<Mark> = text
            .chars()
            .map(|ch| if ch.is_whitespace() { None } else { marks.next() }.unwrap_or_default())
            .collect();
        let near = |at: Option<usize>| at.and_then(|at| found.get(at)).is_some_and(|mark| mark.changed);
        let between = |(at, ch): (usize, char)| Mark {
            changed: found[at].changed || ch == ' ' && near(at.checked_sub(1)) && near(Some(at + 1)),
            ..found[at]
        };
        let marks: Vec<Mark> = text.chars().enumerate().map(between).collect();
        let pieces = marks
            .chunk_by(|a, b| a == b)
            .map(|run| Piece {
                size: run.len(),
                mark: run[0],
            })
            .collect();
        Code { indent, text, pieces }
    }

    /// Each link, and true for a link in a changed part.
    pub(super) fn links(&self) -> impl Iterator<Item = (Link, bool)> {
        self.pieces.iter().filter_map(|piece| Some((piece.mark.link?, piece.mark.changed)))
    }

    /// True when a character from the first position to the character before the last position
    /// is changed.
    pub(super) fn is_changed_in(&self, [first, last]: Range) -> bool {
        let mut end = 0;
        self.pieces.iter().any(|piece| {
            let start = end;
            end += piece.size;
            piece.mark.changed && start < last && first < end
        })
    }

    pub(super) fn size(&self) -> usize {
        self.pieces.iter().map(|piece| piece.size).sum()
    }

    /// The positions of some characters as a browser counts them: in units of UTF-16. A position
    /// after the end of the row stays after it.
    pub(super) fn units(&self, range: Range) -> Range {
        if self.text.is_ascii() {
            return range;
        }
        range.map(|position| {
            let wide = self.text.chars().take(position).filter(|ch| ch.len_utf16() > 1).count();
            position + wide
        })
    }

    /// For each character that is not white space: true for a changed character.
    pub(super) fn solid_marks(&self) -> impl Iterator<Item = bool> {
        let marks = self.pieces.iter().flat_map(|piece| std::iter::repeat_n(piece.mark.changed, piece.size));
        self.text.chars().zip(marks).filter(|(ch, _)| !ch.is_whitespace()).map(|(_, mark)| mark)
    }

    /// The text with the signs of the page. `tag` is the element of a changed part.
    fn write(&self, tag: &str, out: &mut String) -> fmt::Result {
        let mut rest = self.text.as_str();
        self.pieces.iter().try_for_each(|piece| {
            let end = rest.char_indices().nth(piece.size).map_or(rest.len(), |(at, _)| at);
            let (text, after) = rest.split_at(end);
            rest = after;
            match piece.mark {
                Mark { changed: false, link: None } => write!(out, "{}", Escaped(text)),
                Mark {
                    changed: false,
                    link: Some(link),
                } => write!(out, "<a {link}>{}</a>", Escaped(text)),
                Mark { changed: true, link: None } => write!(out, "<{tag}>{}</{tag}>", Escaped(text)),
                Mark {
                    changed: true,
                    link: Some(link),
                } => write!(out, "<{tag}><a {link}>{}</a></{tag}>", Escaped(text)),
            }
        })
    }
}

impl Row {
    pub(super) fn note(text: String, line: u32) -> Row {
        Row {
            class: Class::Note,
            code: Code::plain(0, text),
            line,
            old_line: None,
        }
    }

    /// The side and the line of the source text. A note has none.
    pub(super) fn source(&self) -> Option<(Side, u32)> {
        match (self.class, self.old_line) {
            (Class::Note | Class::Move(_), _) => None,
            (_, Some(line)) => Some((Side::Old, line)),
            (_, None) => Some((Side::New, self.line)),
        }
        .filter(|(_, line)| *line > 0)
    }

    pub(super) fn html(&self) -> String {
        let mut out = String::new();
        let written = match self.class {
            Class::Move(number) => write!(out, "{number}"),
            Class::Note => write!(out, "{}", Quoted(&self.code.text)),
            _ => self.code.write(if self.old_line.is_some() { "del" } else { "ins" }, &mut out),
        };
        // A string takes each text, so the result is always `Ok`.
        written.map_or_default(|()| out)
    }
}

impl Class {
    /// The number of the class on the page.
    pub(super) fn number(self) -> u8 {
        match self {
            Class::Plain => 0,
            Class::Added => 1,
            Class::Deleted => 2,
            Class::Note => 3,
            Class::Moved => 4,
            Class::Move(_) => 5,
        }
    }
}

impl Display for Link {
    /// The attributes of the link: `v` is a variable, `data-go` is the item with the
    /// definition, `f` is a part, `e` is a name of a library, and `d` is the definition.
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let far = |library: bool| if library { " e" } else { "" };
        match self.target {
            Target::Variable(number) => write!(f, "v={number}")?,
            Target::Item { member, library } => write!(f, "data-go={member}{}", far(library))?,
            Target::Part {
                part,
                home: Some(home),
                library,
            } => write!(f, "data-go={home} f={part}{}", far(library))?,
            Target::Part { part, home: None, library } => write!(f, "f={part}{}", far(library))?,
        }
        f.write_str(if self.definition { " d" } else { "" })
    }
}

/// A text of the project in the content of an element.
struct Escaped<'t>(&'t str);

/// A text of the project that can also be in an attribute.
struct Quoted<'t>(&'t str);

impl Display for Escaped<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        self.0.split_inclusive(['&', '<', '>']).try_for_each(|part| {
            let sign = part.chars().next_back().and_then(Escaped::entity);
            match sign {
                Some(entity) => write!(f, "{}{entity}", &part[..part.len() - 1]),
                None => f.write_str(part),
            }
        })
    }
}

impl Escaped<'_> {
    fn entity(ch: char) -> Option<&'static str> {
        match ch {
            '&' => Some("&amp;"),
            '<' => Some("&lt;"),
            '>' => Some("&gt;"),
            _ => None,
        }
    }
}

impl Display for Quoted<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let text = Escaped(self.0).to_string();
        f.write_str(&text.replace('"', "&quot;").replace('\'', "&#x27;"))
    }
}

#[cfg(test)]
mod tests {
    use super::{Class, Code, Laid, Link, Paint, Range, Row, Target};

    fn row(code: Code) -> Row {
        Row {
            class: Class::Added,
            code,
            line: 1,
            old_line: None,
        }
    }

    fn html(text: &str, changed: &[Range], links: &[(Range, Link)]) -> String {
        let laid = vec![Laid::whole(0, text)];
        row(Paint { text, changed, links }.rows(laid).remove(0)).html()
    }

    #[test]
    fn a_space_between_two_changed_words_is_changed() {
        assert_eq!(html("a b c d", &[[2, 3], [4, 5]], &[]), "a <ins>b c</ins> d");
    }

    #[test]
    fn the_text_of_the_project_is_escaped() {
        assert_eq!(html("a < b && c", &[], &[]), "a &lt; b &amp;&amp; c");
        assert_eq!(Row::note("<b class=\"x\">'".to_string(), 0).html(), "&lt;b class=&quot;x&quot;&gt;&#x27;");
    }

    #[test]
    fn a_link_is_inside_the_changed_part_and_the_layout_does_not_move_it() {
        let link = Link {
            target: Target::Part {
                part: 3,
                home: Some(7),
                library: false,
            },
            definition: true,
        };
        let paint = Paint {
            text: "let a = b.c;",
            changed: &[[8, 11]],
            links: &[([10, 11], link)],
        };
        let rows = paint.rows(vec![Laid::whole(0, "let a ="), Laid::whole(1, "b.c;")]);
        let rows: Vec<String> = rows.into_iter().map(|code| row(code).html()).collect();
        assert_eq!(rows, ["let a =", "<ins>b.</ins><ins><a data-go=7 f=3 d>c</a></ins>;"]);
    }

    #[test]
    fn a_name_of_a_library_says_so() {
        let item = Target::Item { member: 4, library: true };
        let part = Target::Part {
            part: 2,
            home: None,
            library: true,
        };
        let texts = [item, part, Target::Variable(5)].map(|target| Link { target, definition: false }.to_string());
        assert_eq!(texts, ["data-go=4 e", "f=2 e", "v=5"]);
    }
}
