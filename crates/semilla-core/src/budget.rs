//! The size rule of a changed text of a line (design 71.1, R71.1-1).
//!
//! A changed value or a changed part of an expansion has one budget: [`BUDGET_CHARS`] characters
//! and [`BUDGET_LINES`] lines. A pair of texts under the budget shows in full. A pair over the
//! budget shows each changed part (the changed elements of two arrays, else the changed tokens)
//! with a short context, and the sizes. A pair that is not two arrays and has more than one line
//! shows in full.
//!
//! The rule never hides an edit up to the limit of the user ([`CHANGED_MOST`], 50 kB of changed
//! text). Only over that limit, the line shows the first changed parts and the count of the
//! others. The module also has the commands that show a text in full.

use std::fmt::Write as _;

/// The most characters of one text of a line (Decided by Claude).
const BUDGET_CHARS: usize = 2000;

/// The most lines of one text of a line (Decided by Claude).
const BUDGET_LINES: usize = 20;

/// The equal tokens before and after a changed run of tokens.
const CONTEXT_TOKENS: usize = 4;

/// The most bytes of the changed part of a text that a line shows (the number of the user,
/// 2026-11-25: 50 kB). Over it, the line gives the first changed parts, the count of the
/// others, and the sizes.
const CHANGED_MOST: usize = 50_000;

/// The first tokens of a text before a changed part far from its start: they name the text.
const HEAD_TOKENS: usize = 3;

/// The command that shows the full text of a step (R76.1-1): `semilla expand --step S`. Each
/// other line of the step names it: a line of a section of the step, and a count of lines or
/// items whose full list is in a section of the step (the bodies of the control flow section,
/// the reached bodies, the calls of a macro).
#[must_use]
pub fn step_text_command(step: usize) -> String {
    format!("semilla expand --step {step}")
}

/// The command that shows the expansion of a macro call at a place in full (R76.1-1):
/// `semilla expand PLACE --step S`.
#[must_use]
pub fn expansion_command(place: &str, step: usize) -> String {
    format!("semilla expand {place} --step {step}")
}

/// A text of an output about a commit (a tag after the commit, `semilla status REV`, the review
/// of a commit): each full-text command (R76.1-1) gets `--commit SHORT`, so that it names the
/// step of the note of the commit, and not a step of the session.
pub fn with_commit(text: &str, short: &str) -> String {
    const HEAD: &str = "semilla expand ";
    const STEP: &str = "--step ";
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(HEAD) {
        let start = at + HEAD.len();
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        // The option `--step N` of the same command: no end mark of a command before it.
        let end = rest.find(['`', ')', ';', '\n']).unwrap_or(rest.len());
        let Some(step) = rest[..end].find(STEP) else { continue };
        let digits = rest[step + STEP.len()..].chars().take_while(char::is_ascii_digit).count();
        if digits == 0 {
            continue;
        }
        let after = step + STEP.len() + digits;
        out.push_str(&rest[..after]);
        rest = &rest[after..];
        if !rest.starts_with(" --commit ") {
            let _ = write!(out, " --commit {short}");
        }
    }
    out.push_str(rest);
    out
}

/// The count of the lines of a text.
fn line_count(text: &str) -> usize {
    text.matches('\n').count() + 1
}

/// True if a text is over the budget: more characters or more lines.
fn over(text: &str) -> bool {
    text.chars().count() > BUDGET_CHARS || line_count(text) > BUDGET_LINES
}

/// The sizes of two texts: `3000 → 3000 lines, 61.2 kB → 61.4 kB`.
fn sizes(old: &str, new: &str) -> String {
    let kb = |text: &str| format!("{:.1} kB", crate::num::count_f64(text.len()) / 1000.0);
    let (a, b) = (line_count(old), line_count(new));
    if a > 1 || b > 1 {
        format!("{a} → {b} lines, {} → {}", kb(old), kb(new))
    } else {
        format!("{} → {}", kb(old), kb(new))
    }
}

/// The elements of an array value (`[a, b]` or `&[a, b]`), as texts with no spaces. `None` if
/// the value is not an array, or if it is a repeat array (`[0; 4]`).
fn array_elements(value: &str) -> Option<Vec<String>> {
    let inner = value.trim().trim_start_matches('&').trim().strip_prefix('[')?.strip_suffix(']')?;
    let mut elements = vec![String::new()];
    let mut depth = 0usize;
    let mut quote: Option<char> = None;
    let mut escape = false;
    for ch in inner.chars() {
        if let Some(open) = quote {
            elements.last_mut()?.push(ch);
            if escape {
                escape = false;
            } else if ch == '\\' {
                escape = true;
            } else if ch == open {
                quote = None;
            }
            continue;
        }
        match ch {
            '"' => quote = Some(ch),
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.checked_sub(1)?,
            ',' if depth == 0 => {
                elements.push(String::new());
                continue;
            }
            ';' if depth == 0 => return None,
            _ => {}
        }
        if !ch.is_whitespace() {
            elements.last_mut()?.push(ch);
        }
    }
    // A comma after the last element adds no element.
    if elements.last().is_some_and(String::is_empty) {
        elements.pop();
    }
    Some(elements)
}

/// The element form of the changed part of two values:
/// `[2] 3 → 9, [5] 6 → 1 (2 of 8 elements differ)`. Each changed element has its
/// text, up to [`CHANGED_MOST`] bytes; past it, the text names the count of the others. `None`
/// if a value is not an array, the lengths differ, the arrays have fewer than two elements, or
/// each element differs: then the elements are not the changed part.
fn array_change(old: &str, new: &str) -> Option<String> {
    let (a, b) = (array_elements(old)?, array_elements(new)?);
    if a.len() != b.len() || a.len() < 2 {
        return None;
    }
    let changed: Vec<usize> = (0..a.len()).filter(|index| a[*index] != b[*index]).collect();
    if changed.is_empty() || changed.len() == a.len() {
        return None;
    }
    let mut parts: Vec<String> = Vec::new();
    let mut length = 0;
    for index in &changed {
        let part = format!("[{index}] {} → {}", a[*index], b[*index]);
        length += part.len();
        if length > CHANGED_MOST && !parts.is_empty() {
            break;
        }
        parts.push(part);
    }
    if parts.len() < changed.len() {
        let more = changed.len() - parts.len();
        parts.push(format!("and {more} more (over {} kB of changed text)", CHANGED_MOST / 1000));
    }
    Some(format!("{} ({} of {} elements differ)", parts.join(", "), changed.len(), a.len()))
}

/// The text of a changed value in a line of the compiled check (a constant that a body reads,
/// R71.1-1): two arrays of one length show their changed elements (for an array the elements
/// are the changed part, also under the budget: the form of R68.6-3 before batch 11c); each
/// other pair shows `OLD → NEW`, or its changed tokens over the budget.
#[must_use]
pub fn value_pair(old: &str, new: &str) -> String {
    if let Some(change) = array_change(old, new) {
        return change;
    }
    large_pair(old, new).unwrap_or_else(|| format!("{old} → {new}"))
}

/// The byte ranges of the tokens of a text: a word (letters, digits, `_`), a string literal, or
/// one other character. White space is no token.
fn tokens(text: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut chars = text.char_indices().peekable();
    let word = |c: char| c.is_alphanumeric() || c == '_';
    while let Some((start, c)) = chars.next() {
        if c.is_whitespace() {
            continue;
        }
        let mut end = start + c.len_utf8();
        if word(c) {
            while let Some(&(at, next)) = chars.peek() {
                if !word(next) {
                    break;
                }
                end = at + next.len_utf8();
                chars.next();
            }
        } else if c == '"' {
            let mut escape = false;
            for (at, next) in chars.by_ref() {
                end = at + next.len_utf8();
                if escape {
                    escape = false;
                } else if next == '\\' {
                    escape = true;
                } else if next == '"' {
                    break;
                }
            }
        }
        out.push((start, end));
    }
    out
}

/// The tokens of a text, as texts (a word, a string literal, or one other character).
#[must_use]
pub fn token_texts(text: &str) -> Vec<&str> {
    tokens(text).into_iter().map(|(start, end)| &text[start..end]).collect()
}

/// The pairs of equal entries of two lists in order (a shortest edit script, Myers 1986), after
/// the equal start and the equal end. Two lists with more than [`MOST_EDITS`] differences give
/// no pair in the middle: one changed part from the first difference to the last one.
fn common(a: &[&str], b: &[&str]) -> Vec<(usize, usize)> {
    let start = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let end = a[start..].iter().rev().zip(b[start..].iter().rev()).take_while(|(x, y)| x == y).count();
    let mut pairs: Vec<(usize, usize)> = (0..start).map(|index| (index, index)).collect();
    let (x, y) = (&a[start..a.len() - end], &b[start..b.len() - end]);
    if let Some(middle) = myers(x, y) {
        pairs.extend(middle.into_iter().map(|(i, j)| (start + i, start + j)));
    }
    pairs.extend((0..end).map(|offset| (a.len() - end + offset, b.len() - end + offset)));
    pairs
}

/// The most differences of the compare of two lists.
const MOST_EDITS: usize = 2000;

/// A length as an `isize`: a length in memory is at most `isize::MAX`.
fn signed(length: usize) -> isize {
    isize::try_from(length).expect("a length in memory is at most isize::MAX")
}

/// A position of the edit graph as an index: each position that the walk reads is not negative.
fn unsigned(position: isize) -> usize {
    usize::try_from(position).expect("a position of the edit graph is not negative")
}

/// The equal pairs of a shortest edit script of two lists, or `None` past [`MOST_EDITS`].
// The names follow the paper of Myers (1986): `n`, `m`, `d`, `k`, `v`, and the points `x`, `y`.
#[allow(clippy::many_single_char_names)]
fn myers(x: &[&str], y: &[&str]) -> Option<Vec<(usize, usize)>> {
    let (n, m) = (signed(x.len()), signed(y.len()));
    if n == 0 || m == 0 {
        return Some(Vec::new());
    }
    let most = signed(MOST_EDITS).min(n + m);
    let offset = most + 1;
    let mut v = vec![0isize; unsigned(2 * most + 3)];
    let mut trace: Vec<Vec<isize>> = Vec::new();
    let mut found = None;
    'search: for d in 0..=most {
        trace.push(v.clone());
        let mut k = -d;
        while k <= d {
            let index = unsigned(k + offset);
            let mut i = if k == -d || (k != d && v[index - 1] < v[index + 1]) {
                v[index + 1]
            } else {
                v[index - 1] + 1
            };
            let mut j = i - k;
            while i < n && j < m && x[unsigned(i)] == y[unsigned(j)] {
                i += 1;
                j += 1;
            }
            v[index] = i;
            if i >= n && j >= m {
                found = Some(d);
                break 'search;
            }
            k += 2;
        }
    }
    let last = found?;
    // The path back from the end: each diagonal run is a list of equal pairs.
    let mut pairs = Vec::new();
    let (mut i, mut j) = (n, m);
    for d in (0..=last).rev() {
        let v = &trace[unsigned(d)];
        let k = i - j;
        let index = unsigned(k + offset);
        let previous = if d == 0 {
            0
        } else if k == -d || (k != d && v[index - 1] < v[index + 1]) {
            k + 1
        } else {
            k - 1
        };
        let (start_i, start_j) = if d == 0 {
            (0, 0)
        } else {
            let pi = v[unsigned(previous + offset)];
            (pi, pi - previous)
        };
        // The snake of this step: from the end of the move to (i, j).
        let (mid_i, mid_j) = if d == 0 {
            (0, 0)
        } else if previous == k + 1 {
            (start_i, start_j + 1)
        } else {
            (start_i + 1, start_j)
        };
        let (mut a, mut b) = (i, j);
        while a > mid_i && b > mid_j {
            a -= 1;
            b -= 1;
            pairs.push((unsigned(a), unsigned(b)));
        }
        (i, j) = (start_i, start_j);
    }
    pairs.reverse();
    Some(pairs)
}

/// The changed runs of two lists: each run is the range of the old entries and the range of
/// the new entries between two pairs.
fn runs(a: usize, b: usize, pairs: &[(usize, usize)]) -> Vec<((usize, usize), (usize, usize))> {
    let mut out = Vec::new();
    let (mut i, mut j) = (0, 0);
    for &(x, y) in pairs.iter().chain(std::iter::once(&(a, b))) {
        if x > i || y > j {
            out.push(((i, x), (j, y)));
        }
        (i, j) = (x + 1, y + 1);
    }
    out
}

/// The changed parts of two texts of tokens, each with [`CONTEXT_TOKENS`] tokens of context:
/// the old text and the new text of each part. Two runs with a short equal part between them
/// are one part.
fn token_parts(old: &str, new: &str) -> Vec<(String, String)> {
    let (a, b) = (tokens(old), tokens(new));
    let text = |source: &'_ str, list: &[(usize, usize)]| -> Vec<String> { list.iter().map(|(s, e)| source[*s..*e].to_string()).collect() };
    let (x, y) = (text(old, &a), text(new, &b));
    let (xs, ys): (Vec<&str>, Vec<&str>) = (x.iter().map(String::as_str).collect(), y.iter().map(String::as_str).collect());
    let pairs = common(&xs, &ys);
    let mut found = runs(a.len(), b.len(), &pairs);
    // Join two runs with at most two times the context between them.
    let mut joined: Vec<((usize, usize), (usize, usize))> = Vec::new();
    for run in found.drain(..) {
        match joined.last_mut() {
            Some(last) if run.0.0 - last.0.1 <= 2 * CONTEXT_TOKENS && run.1.0 - last.1.1 <= 2 * CONTEXT_TOKENS => {
                last.0.1 = run.0.1;
                last.1.1 = run.1.1;
            }
            _ => joined.push(run),
        }
    }
    // The first tokens of the text name it (`table!(`), then the changed part with its context.
    let part = |source: &str, list: &[(usize, usize)], (from, to): (usize, usize)| -> String {
        let first = from.saturating_sub(CONTEXT_TOKENS);
        let last = (to + CONTEXT_TOKENS).min(list.len());
        if first >= last {
            return String::new();
        }
        let (start, end) = (list[first].0, list[last - 1].1);
        let before = match first {
            0 => String::new(),
            _ if first <= HEAD_TOKENS => format!("{} ", source[list[0].0..start].trim_end()),
            _ => format!("{} … ", &source[list[0].0..list[HEAD_TOKENS - 1].1]),
        };
        let after = if last < list.len() { " …" } else { "" };
        format!("{before}{}{after}", &source[start..end])
    };
    joined
        .into_iter()
        .map(|(old_run, new_run)| (part(old, &a, old_run), part(new, &b, new_run)))
        .collect()
}

/// The changed parts of two texts with one of them over the budget (R71.1-1), and the sizes: the
/// changed elements of two arrays, else each changed run of tokens as `` `OLD` → `NEW` ``. The
/// parts stop past [`CHANGED_MOST`] bytes, and the text gives the count of the parts. `None` if
/// the two texts are under the budget, or if a text that is not an array has more than one line:
/// they show in full.
#[must_use]
pub fn large_pair(old: &str, new: &str) -> Option<String> {
    if !over(old) && !over(new) {
        return None;
    }
    let sizes = sizes(old, new);
    if let Some(elements) = array_change(old, new) {
        return Some(format!("{elements} (a large text: {sizes})"));
    }
    if line_count(old) > 1 || line_count(new) > 1 {
        return None;
    }
    let parts: Vec<String> = token_parts(old, new).into_iter().map(|(from, to)| format!("`{from}` → `{to}`")).collect();
    let mut length = 0;
    // The first part shows at each length.
    let shown = parts.iter().enumerate().take_while(|(index, part)| {
        length += part.len();
        *index == 0 || length <= CHANGED_MOST
    });
    let (shown, count) = (shown.count(), parts.len());
    let words = if shown < count {
        format!(
            "{count} changed parts, the first {shown} shown (over {} kB of changed text)",
            CHANGED_MOST / 1000
        )
    } else {
        format!("{count} changed part{}", if count == 1 { "" } else { "s" })
    };
    Some(format!("{} (a large text: {sizes}; {words})", parts[..shown].join(", ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(changes: &[(usize, &str)]) -> String {
        let mut numbers: Vec<String> = (0..9000).map(|n| (n * 7 % 10007).to_string()).collect();
        for (at, text) in changes {
            numbers[*at] = text.to_string();
        }
        format!("table!( {} )", numbers.join(", "))
    }

    // rule+ R71.1-1
    #[test]
    fn a_text_over_the_budget_shows_the_changed_part_and_the_sizes() {
        // A value of 9000 numbers with one changed number: the changed tokens with their
        // context, not the full value.
        let text = large_pair(&table(&[]), &table(&[(4321, "77777")])).expect("a large text");
        assert!(
            text.starts_with("`table!( … 212, 219, 226, 233, 240 …` → `table!( … 212, 219, 77777, 233, 240 …` (a large text: "),
            "{text}"
        );
        assert!(text.ends_with(" kB; 1 changed part)"), "{text}");
        // Two arrays of one length: the changed elements (the form of R68.6-3).
        let array = |change: &str| {
            let numbers = (0..3000).map(|n| if n == 7 { change.to_string() } else { n.to_string() });
            format!("[{}]", numbers.collect::<Vec<_>>().join(", "))
        };
        let text = large_pair(&array("7"), &array("9")).expect("a large text");
        assert!(text.starts_with("[7] 7 → 9 (1 of 3000 elements differ) (a large text: "), "{text}");
    }

    // rule- R71.1-1
    #[test]
    fn a_pair_under_the_budget_has_no_form_and_each_changed_part_of_a_pair_shows() {
        assert_eq!(large_pair("[1, 2, 3]", "[1, 5, 3]"), None);
        assert_eq!(value_pair("7", "6"), "7 → 6");
        // Each changed part shows: two changes far apart are two parts.
        let parts = token_parts(&table(&[(10, "1"), (5000, "5")]), &table(&[(10, "2"), (5000, "6")]));
        assert_eq!(parts.len(), 2, "{parts:?}");
        assert!(
            parts[0].0.contains(" 1,") && parts[0].1.contains(" 2,") && parts[1].0.contains(" 5,") && parts[1].1.contains(" 6,"),
            "{parts:?}"
        );
    }

    // R71.1-1, the element form (R68.6-3 before batch 11c).
    // rule+ R71.1-1
    #[test]
    fn two_arrays_of_one_length_show_their_changed_elements() {
        assert_eq!(
            array_change("[1, 2, 3, 4]", "[1, 2, 9, 4]").as_deref(),
            Some("[2] 3 → 9 (1 of 4 elements differ)")
        );
        let old: Vec<String> = (0..20).map(|n| n.to_string()).collect();
        let new: Vec<String> = (0..20).map(|n| if n < 10 { (n + 100).to_string() } else { n.to_string() }).collect();
        let text = array_change(&format!("[{}]", old.join(", ")), &format!("[{}]", new.join(", "))).unwrap();
        assert!(text.starts_with("[0] 0 → 100, [1] 1 → 101,"), "{text}");
        // R71.1-1: each changed element shows (before batch 11c: at most 8, then "and 2 more").
        assert!(text.ends_with("[8] 8 → 108, [9] 9 → 109 (10 of 20 elements differ)"), "{text}");
    }

    // rule- R71.1-1
    #[test]
    fn other_values_keep_their_full_text() {
        // A scalar, two lengths, each element changed, one element.
        assert_eq!(array_change("7", "6"), None);
        assert_eq!(array_change("[1, 2]", "[1, 2, 3]"), None);
        assert_eq!(array_change("[1, 2]", "[3, 4]"), None);
        assert_eq!(array_change("[1]", "[2]"), None);
    }

    // rule+ R71.1-1
    #[test]
    fn the_parts_of_a_large_text_stop_past_the_limit_and_the_first_part_always_shows() {
        // 30 changed words of 3 kB, far apart. Each part has the changed word and the first word of
        // the text on the two sides, 12 kB: the parts after 50 kB do not show.
        let words = |fill: &str| {
            (0..30)
                .map(|n| format!("{}{n} a b c d e f g h i j", fill.repeat(3000)))
                .collect::<Vec<_>>()
                .join(" ")
        };
        let text = large_pair(&words("x"), &words("y")).expect("a large text");
        assert!(
            text.ends_with("30 changed parts, the first 4 shown (over 50 kB of changed text))"),
            "{}",
            &text[text.len() - 120..]
        );
        let text = large_pair(&"x".repeat(60_000), &"y".repeat(60_000)).expect("a large text");
        assert!(text.ends_with("; 1 changed part)"), "{}", &text[text.len() - 120..]);
    }

    // rule- R71.1-1
    #[test]
    fn a_large_text_with_more_than_one_line_shows_in_full() {
        let lines = |change: &str| (0..100).map(|n| if n == 50 { change } else { "line" }).collect::<Vec<_>>().join("\n");
        assert_eq!(large_pair(&lines("line"), &lines("changed")), None);
    }

    // rule+ R71.1-1
    #[test]
    fn each_changed_element_of_two_large_arrays_shows() {
        let (a, b) = (
            format!("[{}]", (0..3000).map(|n| n.to_string()).collect::<Vec<_>>().join(", ")),
            format!(
                "[{}]",
                (0..3000)
                    .map(|n| if n % 100 == 0 { "1".to_string() } else { n.to_string() })
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        );
        let changed = array_change(&a, &b).expect("the elements");
        assert!(
            changed.contains("[2900] 2900 → 1") && changed.ends_with("(30 of 3000 elements differ)"),
            "{changed}"
        );
    }

    // R76.1-1: one form of the full-text command for each kind of cut text, and the scope of a
    // commit. The negative part: a command with no `--step` and a text with no full-text
    // command do not change.
    // rule+ R76.1-1
    // rule- R76.1-1
    #[test]
    fn each_kind_of_cut_text_has_one_command_and_an_output_of_a_commit_names_the_commit() {
        assert_eq!(step_text_command(2), "semilla expand --step 2");
        assert_eq!(expansion_command("src/lib.rs:4", 2), "semilla expand src/lib.rs:4 --step 2");
        let text = "a (`semilla expand f1 --step 0` shows the full line); … 3 more (semilla expand --step 0)\nthe full text: semilla expand src/lib.rs:4 --step 12)";
        assert_eq!(
            with_commit(text, "abc1234"),
            "a (`semilla expand f1 --step 0 --commit abc1234` shows the full line); … 3 more (semilla expand --step 0 --commit abc1234)\nthe full text: semilla expand src/lib.rs:4 --step 12 --commit abc1234)"
        );
        // Two passes give one option.
        assert_eq!(with_commit(&with_commit(text, "abc1234"), "abc1234"), with_commit(text, "abc1234"));
        for same in [
            "semilla expand src/lib.rs:4 (no step)",
            "`semilla status --verbose`",
            "semilla fact --step 0 --change 'x=y'",
            "no command",
        ] {
            assert_eq!(with_commit(same, "abc1234"), same);
        }
    }
}
