//! The compare of two result files of a set (see `tests/dogfood/README.md`): the rows that the
//! base accepts and the new binary does not, the reverse, each property that gets worse, each
//! change of the answers, each change of the review text, and each row that is slower.

use std::collections::BTreeMap;
use std::fmt::Write as _;

/// The properties of a result line, as `yes` or `no`.
const PROPERTIES: [&str; 6] = ["named", "origins", "nodes", "lines", "view-statements", "map-full"];

/// The counts of the answers of a result line.
const ANSWERS: [&str; 4] = ["statements", "false", "coarse", "mixed"];

/// A row is slower when its new time is more than this factor times its base time ...
const SLOWER_FACTOR: f64 = 2.0;

/// ... and more than this count of seconds.
const SLOWER_SECONDS: f64 = 3.0;

/// The texts of two result files: the base and the new one.
#[derive(Clone, Copy, Debug)]
pub struct SetCompare<'a> {
    pub base: &'a str,
    pub new: &'a str,
}

/// The report of a compare, and true when no row loses its accept and no property gets worse.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Compared {
    pub text: String,
    pub same_or_better: bool,
}

/// One result line: the name of the row, the result word, and the `key=value` fields.
#[derive(Clone, Debug, Default)]
struct Line {
    word: String,
    fields: BTreeMap<String, String>,
}

/// The two lines of one row.
struct RowPair<'a> {
    name: &'a str,
    base: &'a Line,
    new: &'a Line,
}

/// The counts of the summary line.
#[derive(Default)]
struct Totals {
    rows: usize,
    worse: usize,
    better: usize,
    properties: usize,
    answers: usize,
    view: usize,
    slower: usize,
    base_seconds: f64,
    new_seconds: f64,
}

impl SetCompare<'_> {
    /// The report: one line for each change of a row, then the summary line.
    #[must_use]
    pub fn compare(&self) -> Compared {
        let base = Line::all(self.base);
        let new = Line::all(self.new);
        let mut text = String::new();
        let mut totals = Totals::default();
        base.keys().filter(|name| !new.contains_key(*name)).for_each(|name| {
            let _ = writeln!(text, "{name}: only in the base file");
        });
        new.keys().filter(|name| !base.contains_key(*name)).for_each(|name| {
            let _ = writeln!(text, "{name}: only in the new file");
        });
        let pairs = base.iter().filter_map(|(name, line)| {
            new.get(name).map(|other| RowPair {
                name,
                base: line,
                new: other,
            })
        });
        pairs.for_each(|pair| pair.write(&mut text, &mut totals));
        let _ = writeln!(
            text,
            "rows {}; accepted by the base and not by the new binary: {}; the reverse: {}; rows with a worse property: {}; rows with other answers: {}; rows with another review text: {}; slower: {}; total time {:.0} s -> {:.0} s",
            totals.rows,
            totals.worse,
            totals.better,
            totals.properties,
            totals.answers,
            totals.view,
            totals.slower,
            totals.base_seconds,
            totals.new_seconds
        );
        Compared {
            text,
            same_or_better: totals.worse == 0 && totals.properties == 0,
        }
    }
}

impl Line {
    /// The lines of a result file by the name of the row.
    fn all(text: &str) -> BTreeMap<String, Line> {
        text.lines().filter(|line| !line.trim().is_empty()).map(Line::parse).collect()
    }

    fn parse(text: &str) -> (String, Line) {
        let mut words = text.split(' ');
        let name = words.next().unwrap_or_default().to_string();
        let word = words.next().unwrap_or_default().to_string();
        let fields = words
            .filter_map(|field| field.split_once('='))
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect();
        (name, Line { word, fields })
    }

    fn field(&self, key: &str) -> &str {
        self.fields.get(key).map_or("-", String::as_str)
    }

    fn seconds(&self) -> f64 {
        self.field("seconds").parse().unwrap_or_default()
    }

    fn accepted(&self) -> bool {
        self.word == "EQUAL"
    }
}

impl RowPair<'_> {
    /// Writes each change of the row and adds it to the totals.
    fn write(&self, text: &mut String, totals: &mut Totals) {
        let (name, base, new) = (self.name, self.base, self.new);
        totals.rows += 1;
        totals.base_seconds += base.seconds();
        totals.new_seconds += new.seconds();
        if base.accepted() != new.accepted() {
            let which = if base.accepted() {
                "accepted by the base and not by the new binary"
            } else {
                "accepted by the new binary and not by the base"
            };
            let _ = writeln!(text, "{name}: {which}: {} -> {}", base.word, new.word);
            totals.worse += usize::from(base.accepted());
            totals.better += usize::from(new.accepted());
        }
        let worse: Vec<String> = PROPERTIES
            .iter()
            .filter(|key| base.field(key) == "yes" && new.field(key) == "no")
            .map(|key| format!("{key} yes -> no"))
            .collect();
        if !worse.is_empty() {
            let _ = writeln!(text, "{name}: worse: {}", worse.join(", "));
            totals.properties += 1;
        }
        let answers: Vec<String> = ANSWERS
            .iter()
            .filter(|key| base.field(key) != new.field(key))
            .map(|key| format!("{key} {} -> {}", base.field(key), new.field(key)))
            .collect();
        if !answers.is_empty() || base.word != new.word {
            let _ = writeln!(text, "{name}: other answers: {} -> {}; {}", base.word, new.word, answers.join(", "));
            totals.answers += 1;
        }
        let views = (base.field("view"), new.field("view"));
        if views.0 != views.1 && views.0 != "off" && views.1 != "off" {
            let _ = writeln!(text, "{name}: the review text differs");
            totals.view += 1;
        }
        let (before, after) = (base.seconds(), new.seconds());
        if after > SLOWER_FACTOR * before && after > SLOWER_SECONDS {
            let _ = writeln!(text, "{name}: slower: {before:.1} s -> {after:.1} s");
            totals.slower += 1;
        }
    }
}
