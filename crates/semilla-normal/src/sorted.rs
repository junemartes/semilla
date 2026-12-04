//! [R145-1] The lists of a MIR text that the driver sorts by the text of their entries: the
//! fields of an aggregate (`HEAD fields {PATH: OPERAND, …}`) and the arms of a `switchInt` on a
//! discriminant (`-> [PATH: bbN, …, otherwise: bbM]`). The entries start with a member path, so
//! a rename map that gives a member a new name can change their order. A text that a rename
//! changes gets each such list sorted again, as the driver sorts it.

/// A MIR text after a rename.
pub(crate) struct Sorted<'t> {
    pub(crate) text: &'t str,
}

/// The mark of the list of the fields of an aggregate.
const FIELDS: &str = " fields {";
/// The start of a switch, and the mark of its arms after it.
const SWITCH: &str = "switchInt(";
const ARMS: &str = ") -> [";

impl Sorted<'_> {
    /// The text with each list of fields and each list of named arms sorted again.
    pub(crate) fn again(&self) -> String {
        let mut out = String::with_capacity(self.text.len());
        let mut rest = self.text;
        while let Some((at, mark)) = Sorted::next_mark(rest) {
            let start = at + mark.len();
            out.push_str(&rest[..start]);
            let end = start + Sorted::list_end(&rest[start..]);
            out.push_str(&Sorted::sorted(&rest[start..end], mark == ARMS));
            rest = &rest[end..];
        }
        out.push_str(rest);
        out
    }

    /// The first mark of a list in a text, with its place.
    fn next_mark(text: &str) -> Option<(usize, &'static str)> {
        let fields = text.find(FIELDS).map(|at| (at, FIELDS));
        let arms = text.find(SWITCH).and_then(|at| text[at..].find(ARMS).map(|end| (at + end, ARMS)));
        [fields, arms].into_iter().flatten().min()
    }

    /// The length of the entries of a list: the text up to its close bracket.
    fn list_end(text: &str) -> usize {
        let mut depth = 0usize;
        let mut quoted = false;
        let mut before = ' ';
        let end = text.char_indices().find(|(_, c)| {
            let found = Sorted::step(&mut depth, &mut quoted, before, *c);
            before = *c;
            found
        });
        end.map_or(text.len(), |(at, _)| at)
    }

    /// One character of a list: the change of the depth of brackets and quotes. True at the close
    /// bracket of the list.
    fn step(depth: &mut usize, quoted: &mut bool, before: char, c: char) -> bool {
        match c {
            '"' if before != '\\' => *quoted = !*quoted,
            _ if *quoted => {}
            '(' | '[' | '{' | '<' => *depth += 1,
            '>' if before == '-' => {}
            ')' | ']' | '}' | '>' if *depth == 0 => return true,
            ')' | ']' | '}' | '>' => *depth -= 1,
            _ => {}
        }
        false
    }

    /// The entries of a list sorted. The arms of a switch keep `otherwise` at the end, and a list
    /// of arms by value (a digit first) keeps its order: the driver sorts only named arms.
    fn sorted(list: &str, arms: bool) -> String {
        let mut entries = Sorted::entries(list);
        let otherwise = if arms { entries.pop() } else { None };
        let named = entries.iter().all(|entry| !entry.starts_with(|c: char| c.is_ascii_digit()));
        if named {
            entries.sort_unstable();
        }
        entries.extend(otherwise);
        entries.join(", ")
    }

    /// The entries of a list: the parts between the commas at the depth of the list.
    fn entries(list: &str) -> Vec<&str> {
        let mut depth = 0usize;
        let mut quoted = false;
        let mut before = ' ';
        let mut start = 0;
        let mut entries = Vec::new();
        list.char_indices().for_each(|(at, c)| {
            if c == ',' && depth == 0 && !quoted {
                entries.push(list[start..at].trim());
                start = at + 1;
            }
            Sorted::step(&mut depth, &mut quoted, before, c);
            before = c;
        });
        entries.push(list[start..].trim());
        entries
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn again(text: &str) -> String {
        Sorted { text }.again()
    }

    #[test]
    fn the_fields_of_an_aggregate_and_the_named_arms_are_sorted_again() {
        assert_eq!(
            again("_0 = k::Pair fields {k::Pair.left: const 1_u64, k::Pair.b: const 2_u64};"),
            "_0 = k::Pair fields {k::Pair.b: const 2_u64, k::Pair.left: const 1_u64};"
        );
        assert_eq!(
            again("switchInt(move _2) -> [k::E::NoItem: bb1, k::E::Full: bb2, otherwise: bb3]"),
            "switchInt(move _2) -> [k::E::Full: bb2, k::E::NoItem: bb1, otherwise: bb3]"
        );
    }

    #[test]
    fn arms_by_value_and_text_outside_a_list_keep_their_order() {
        let text = "switchInt(move _2) -> [10: bb1, 2: bb2, otherwise: bb3]; f(b, a) -> [return: bb4]";
        assert_eq!(again(text), text);
        let nested = "_0 = k::W fields {k::W.z: const \"x, y\", k::W.a: const k::f::<u8, u16>};";
        assert_eq!(again(nested), "_0 = k::W fields {k::W.a: const k::f::<u8, u16>, k::W.z: const \"x, y\"};");
    }
}
