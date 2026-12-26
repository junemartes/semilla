//! The layout of one line of Rust for a narrow screen. The layout changes only white space.
//!
//! A line that fits stays as it is. A longer line breaks at the first of these places:
//!
//! 1. after an opening bracket that has no closing bracket on the line,
//! 2. before a binary operator (`&&`, `||`, `|`),
//! 3. after `=` when the right side then fits,
//! 4. before the calls of a method chain,
//! 5. inside the largest bracket group, where the items fill each line.
//!
//! A token that is longer than the screen stays whole. The page wraps it.

use super::tokens::{Flat, Group, Part};

/// The count of the characters on one line of the page.
pub(super) const COLUMNS: usize = 42;
/// The characters of one indent level on the page.
const STEP: usize = 2;

/// One line of the page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Laid {
    pub(super) indent: usize,
    pub(super) text: String,
}

/// The text that must stay with the first and with the last part of a layout.
#[derive(Clone, Copy, Debug, Default)]
struct Around<'t> {
    before: &'t str,
    after: &'t str,
}

/// The parts of a line, as the layout reads them.
#[derive(Clone, Copy)]
struct Parts<'p, 'a>(&'p [Part<'a>]);

impl Laid {
    /// The lines of one source line. A line that the tokens do not give again stays whole: a
    /// comment, or a part of a string on more than one line.
    pub(super) fn of(line: &str, indent: usize) -> Vec<Laid> {
        let line = line.trim();
        if Self::fits(indent, line) || line.starts_with("//") || line.matches('"').count() % 2 == 1 {
            return vec![Self::whole(indent, line)];
        }
        let parts = Part::of(line);
        if parts.flat() == line {
            Parts(&parts).lay(indent, Around::default())
        } else {
            vec![Self::whole(indent, line)]
        }
    }

    pub(super) fn whole(indent: usize, text: &str) -> Laid {
        Laid {
            indent,
            text: text.to_string(),
        }
    }

    fn fits(indent: usize, text: &str) -> bool {
        STEP * indent + text.chars().count() <= COLUMNS
    }
}

impl<'t> Around<'t> {
    fn put(self, text: &str) -> String {
        format!("{}{text}{}", self.before, self.after)
    }

    /// The text for the first of two layouts.
    fn first(self) -> Around<'t> {
        Around { after: "", ..self }
    }

    /// The text for the last of two layouts.
    fn last(self) -> Around<'t> {
        Around { before: "", ..self }
    }
}

/// The largest group of a line, while its content opens more groups on the same line.
struct Opened<'p, 'a> {
    outer: &'p Group<'a>,
    head: String,
    items: Parts<'p, 'a>,
    close: String,
}

/// Lines that take as many parts as fit.
struct Fill<'p, 'a, 't> {
    parts: Parts<'p, 'a>,
    around: Around<'t>,
    /// The indent of each line after the first line.
    next: usize,
    lines: Vec<Laid>,
    /// The parts of the open line.
    from: usize,
    to: usize,
    indent: usize,
    before: &'t str,
}

impl<'a> Parts<'_, 'a> {
    /// The tokens before a `|` that starts the parameters of a closure.
    const BEFORE_CLOSURE: [&'static str; 11] = ["(", "[", "{", ",", "=", "=>", "&&", "||", "move", "return", ":"];

    fn cut(self, at: usize) -> (Self, Self) {
        let (first, last) = self.0.split_at(at);
        (Parts(first), Parts(last))
    }

    fn position(self, found: impl Fn(&Part<'a>) -> bool) -> Option<usize> {
        self.0.iter().position(found)
    }

    /// The first part with this property that has a part after it.
    fn inner_position(self, found: impl Fn(&Part<'a>) -> bool) -> Option<usize> {
        self.position(found).filter(|at| at + 1 < self.0.len())
    }

    /// The count of the parts that are the parameters of a closure at the start.
    fn closure(self) -> usize {
        let start = usize::from(self.0.first().is_some_and(|part| part.is("move")));
        let rest = self.0.get(start..).unwrap_or_default();
        match rest.first().and_then(Part::token) {
            Some("||") => start + 1,
            Some("|") => rest[1..].iter().position(|part| part.is("|")).map_or(0, |end| start + end + 2),
            _ => 0,
        }
    }

    /// The places of the binary operators. A `|` can be the bracket of the parameters of a
    /// closure.
    fn operators(self) -> Vec<usize> {
        let starts = |at: usize| at == 0 || self.0[at - 1].token().is_some_and(|text| Self::BEFORE_CLOSURE.contains(&text));
        let mut in_closure = false;
        let mut splits = |at: usize, part: &Part<'a>| match part.token() {
            Some("&&") => true,
            Some("||") => !starts(at),
            Some("|") => {
                let bracket = in_closure || starts(at);
                in_closure = bracket && !in_closure;
                !bracket
            }
            _ => false,
        };
        self.places(|at, part| splits(at, part)).filter(|&at| at > 0).collect()
    }

    fn places(self, mut found: impl FnMut(usize, &Part<'a>) -> bool) -> impl Iterator<Item = usize> {
        self.0.iter().enumerate().filter(move |(at, part)| found(*at, part)).map(|(at, _)| at)
    }

    /// The place of the dot of each `.name(`.
    fn calls(self) -> Vec<usize> {
        let is_call = |parts: &[Part<'a>]| parts[0].is(".") && parts[1].token().is_some() && (parts[2].is("(") || parts[2].token().is_none());
        self.0
            .windows(3)
            .enumerate()
            .filter(|(_, parts)| is_call(parts))
            .map(|(at, _)| at)
            .collect()
    }

    fn lay(self, indent: usize, around: Around<'_>) -> Vec<Laid> {
        let text = around.put(&self.0.flat());
        if self.0.is_empty() || Laid::fits(indent, &text) {
            return vec![Laid { indent, text }];
        }
        self.after_open_bracket(indent, around)
            .or_else(|| self.at_operators(indent, around))
            .or_else(|| self.after_equal_sign(indent, around))
            .or_else(|| self.at_calls(indent, around))
            .or_else(|| self.in_group(indent, around))
            .or_else(|| self.at_last_choice(indent, around))
            .unwrap_or_else(|| vec![Laid { indent, text }])
    }

    /// A line for the first parts, then the layout of the other parts one level deeper.
    fn break_at(self, at: usize, indent: usize, around: Around<'_>) -> Option<Vec<Laid>> {
        let (first, last) = self.cut(at);
        let text = around.first().put(&first.0.flat());
        Laid::fits(indent, &text).then(|| {
            std::iter::once(Laid { indent, text })
                .chain(last.lay(indent + 1, around.last()))
                .collect()
        })
    }

    fn after_open_bracket(self, indent: usize, around: Around<'_>) -> Option<Vec<Laid>> {
        self.break_at(self.inner_position(Part::hangs)? + 1, indent, around)
    }

    fn at_operators(self, indent: usize, around: Around<'_>) -> Option<Vec<Laid>> {
        let cuts = self.operators();
        (!cuts.is_empty()).then(|| self.fill(&cuts, [indent, indent + 1], around))
    }

    fn after_equal_sign(self, indent: usize, around: Around<'_>) -> Option<Vec<Laid>> {
        let at = self.inner_position(|part| part.is("="))? + 1;
        let right = around.last().put(&self.cut(at).1.0.flat());
        Laid::fits(indent + 1, &right).then(|| self.break_at(at, indent, around))?
    }

    fn at_calls(self, indent: usize, around: Around<'_>) -> Option<Vec<Laid>> {
        let calls = self.calls();
        let cuts: Vec<usize> = calls.iter().copied().filter(|&at| at > 0).collect();
        (calls.len() > 1).then(|| self.fill(&cuts, [indent, indent + 1], around))
    }

    /// The break after `=` or `=>`, after the parameters of a closure, or before the one call.
    fn at_last_choice(self, indent: usize, around: Around<'_>) -> Option<Vec<Laid>> {
        let sign = self.inner_position(|part| part.is("=") || part.is("=>")).map(|at| at + 1);
        let closure = Some(self.closure()).filter(|&at| at > 0 && at < self.0.len());
        let call = self.calls().into_iter().find(|&at| at > 0);
        [sign, closure, call]
            .into_iter()
            .flatten()
            .find_map(|at| self.break_at(at, indent, around))
    }

    fn fill(self, cuts: &[usize], [indent, next]: [usize; 2], around: Around<'_>) -> Vec<Laid> {
        let fill = Fill {
            parts: self,
            around,
            next,
            lines: Vec::new(),
            from: 0,
            to: 0,
            indent,
            before: around.before,
        };
        cuts.iter().copied().chain([self.0.len()]).fold(fill, Fill::add).end()
    }

    /// The breaks inside the largest group of the line.
    fn in_group(self, indent: usize, around: Around<'_>) -> Option<Vec<Laid>> {
        let size = |at: &usize| self.0[*at..=*at].flat().chars().count();
        // The first of the largest groups: `max_by_key` gives the last one.
        let at = self
            .places(|_, part| part.group().is_some())
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .max_by_key(size)?;
        let outer = self.0[at].group()?;
        let space = if outer.open.spaced && at > 0 { " " } else { "" };
        let start = Opened {
            outer,
            head: format!("{}{}{space}{}", around.before, self.cut(at).0.0.flat(), outer.open.text),
            items: Parts(&outer.items),
            close: outer.close.text.to_string(),
        };
        let opened = std::iter::successors(Some(start), |opened| opened.deeper(indent)).last()?;
        opened.lay(indent, around, self.cut(at + 1).1)
    }
}

impl<'p, 'a> Opened<'p, 'a> {
    /// The place after each comma that has an item after it.
    fn commas(&self) -> Vec<usize> {
        let size = self.items.0.len();
        self.items
            .places(|_, part| part.is(","))
            .map(|at| at + 1)
            .filter(|&at| at < size)
            .collect()
    }

    /// The group at the end of the items, when the two groups open on one line: `f(g(`.
    fn deeper(&self, indent: usize) -> Option<Self> {
        let (last, first) = self.items.0.split_last()?;
        let group = last.group()?;
        let one_item = self.items.closure() == 0 && self.commas().is_empty() && !first.is_empty();
        let block = self.outer.open.text == "{" || group.open.text == "{";
        (one_item && !block && !Laid::fits(indent + 1, &self.items.0.flat())).then(|| Opened {
            outer: self.outer,
            head: format!(
                "{}{}{}{}",
                self.head,
                first.flat(),
                if group.open.spaced { " " } else { "" },
                group.open.text
            ),
            items: Parts(&group.items),
            close: format!("{}{}", group.close.text, self.close),
        })
    }

    fn lay(&self, indent: usize, around: Around<'_>, tail: Parts<'p, 'a>) -> Option<Vec<Laid>> {
        let commas = self.commas();
        let after = format!("{}{}{}", self.close, tail.0.flat_after(), around.after);
        let params = self.items.closure();
        let head = format!("{}{}", self.head, self.items.cut(params).0.0.flat());
        if params > 0 && commas.is_empty() && Laid::fits(indent, &head) {
            let body = self.items.cut(params).1.lay(indent + 1, Around { before: "", after: &after });
            return Some(std::iter::once(Laid { indent, text: head }).chain(body).collect());
        }
        if !Laid::fits(indent, &self.head) {
            return None;
        }
        let only_bracket = self.head.strip_prefix(around.before) == Some(self.outer.open.text);
        if only_bracket && self.close.len() == 1 && self.outer.open.text != "{" {
            let around = Around {
                before: &self.head,
                after: &after,
            };
            return Some(self.items.fill(&commas, [indent, indent + 1], around));
        }
        let space = if tail.0.first().is_some_and(Part::spaced) { " " } else { "" };
        let close = format!("{}{space}", self.close);
        let end = tail.lay(indent, Around { before: &close, ..around });
        let items = self.items.fill(&commas, [indent + 1, indent + 1], Around::default());
        Some(std::iter::once(Laid::whole(indent, &self.head)).chain(items).chain(end).collect())
    }
}

impl Fill<'_, '_, '_> {
    /// Puts the parts to `end` on the open line, or on a new line.
    fn add(mut self, end: usize) -> Self {
        let after = if end == self.parts.0.len() { self.around.after } else { "" };
        if self.fits(end, after) {
            self.to = end;
            return self;
        }
        if self.from < self.to {
            self.close("");
        }
        if !self.fits(end, after) {
            let around = Around { before: self.before, after };
            self.lines.extend(Parts(&self.parts.0[self.from..end]).lay(self.indent, around));
            self.start(end);
        }
        self.to = end;
        self
    }

    fn text(&self, end: usize) -> String {
        format!("{}{}", self.before, self.parts.0[self.from..end].flat())
    }

    fn fits(&self, end: usize, after: &str) -> bool {
        Laid::fits(self.indent, &(self.text(end) + after))
    }

    /// Ends the open line.
    fn close(&mut self, after: &str) {
        let text = self.text(self.to) + after;
        self.lines.push(Laid { indent: self.indent, text });
        self.start(self.to);
    }

    /// Starts a line at a part.
    fn start(&mut self, at: usize) {
        self.from = at;
        self.indent = self.next;
        self.before = "";
    }

    fn end(mut self) -> Vec<Laid> {
        if self.from < self.to {
            self.close(self.around.after);
        }
        self.lines
    }
}

#[cfg(test)]
mod tests {
    use super::Laid;

    fn lay(line: &str) -> Vec<(usize, String)> {
        Laid::of(line, 0).into_iter().map(|laid| (laid.indent, laid.text)).collect()
    }

    fn lines(texts: &[(usize, &str)]) -> Vec<(usize, String)> {
        texts.iter().map(|&(indent, text)| (indent, text.to_string())).collect()
    }

    #[test]
    fn a_line_that_fits_or_that_is_a_comment_stays() {
        assert_eq!(lay("let a = b;"), lines(&[(0, "let a = b;")]));
        let comment = "// A comment that is longer than the screen of a phone";
        assert_eq!(lay(comment), lines(&[(0, comment)]));
    }

    #[test]
    fn an_open_bracket_comes_before_an_operator() {
        let expected = [(0, "if is_ready(the_first_value) && other("), (1, "the_second_value,")];
        assert_eq!(lay("if is_ready(the_first_value) && other(the_second_value,"), lines(&expected));
    }

    #[test]
    fn an_operator_starts_the_next_line() {
        let expected = [
            (0, "first_condition(value)"),
            (1, "&& second_condition(value)"),
            (1, "&& third_condition"),
        ];
        assert_eq!(
            lay("first_condition(value) && second_condition(value) && third_condition"),
            lines(&expected)
        );
    }

    #[test]
    fn the_right_side_goes_to_the_next_line_when_it_then_fits() {
        let expected = [(0, "let the_long_name_of_a_value ="), (1, "the_name_of_a_function(value);")];
        assert_eq!(lay("let the_long_name_of_a_value = the_name_of_a_function(value);"), lines(&expected));
    }

    #[test]
    fn each_call_of_a_chain_fills_the_lines() {
        let expected = [(0, "values.iter().filter(is_known)"), (1, ".map(name_of).collect()")];
        assert_eq!(lay("values.iter().filter(is_known).map(name_of).collect()"), lines(&expected));
    }

    #[test]
    fn the_items_of_the_largest_group_fill_the_lines() {
        let expected = [(0, "call("), (1, "first_argument, second_argument,"), (1, "third_argument"), (0, ")")];
        assert_eq!(lay("call(first_argument, second_argument, third_argument)"), lines(&expected));
    }
}
