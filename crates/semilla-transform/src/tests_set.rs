//! The tests of the runner of a set and of the compare of two result files.

use std::num::{NonZeroU64, NonZeroUsize};
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::set::{Fnv1a, Properties, RowCheck, SetList, SetOptions, Split, TreeCache};
use crate::setcompare::SetCompare;

/// A list in a temporary folder: one `open` row and one `validation` row on the same two
/// commits of a git repository in the folder. The folder goes away with the value.
struct Fixture {
    root: PathBuf,
    old: String,
    new: String,
}

impl Fixture {
    fn new(name: &str) -> Fixture {
        let root = std::env::temp_dir().join(format!("semilla-set-test-{}-{name}", std::process::id()));
        let mut fixture = Fixture {
            root,
            old: String::new(),
            new: String::new(),
        };
        fixture.write(
            "intent/one.intent",
            "step \"Change the argument.\" {\n    file \"src/lib.rs\" {\n        replace { b(1) } => { b(2) }\n    }\n}\n",
        );
        fixture.git(&["init", "-q", "work"]);
        fixture.old = fixture.commit("fn f() {\n    b(1);\n}\n");
        fixture.new = fixture.commit("fn f() {\n    b(2);\n}\n");
        let rows = format!(
            "# id\trepo\told\tnew\tintent\tsplit\nsecret-name\twork/.git\t{old}\t{new}\tintent/one.intent\topen\nother-secret\twork/.git\t{old}\t{new}\tintent/one.intent\tvalidation\tan upstream text\n",
            old = fixture.old,
            new = fixture.new
        );
        fixture.write("list.tsv", &rows);
        fixture
    }

    fn write(&self, path: &str, text: &str) {
        let path = self.root.join(path);
        std::fs::create_dir_all(path.parent().unwrap_or(&self.root)).unwrap_or_else(|error| panic!("{error}"));
        std::fs::write(&path, text).unwrap_or_else(|error| panic!("{error}"));
    }

    /// The standard output of a git command in the folder of the fixture.
    fn git(&self, args: &[&str]) -> String {
        let output = std::process::Command::new("git")
            .current_dir(&self.root)
            .args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"])
            .args(args)
            .output()
            .unwrap_or_else(|error| panic!("{error}"));
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        String::from_utf8_lossy(&output.stdout).trim().to_string()
    }

    /// The hash of a new commit of the repository with `text` in `src/lib.rs`.
    fn commit(&self, text: &str) -> String {
        self.write("work/src/lib.rs", text);
        self.git(&["-C", "work", "add", "src/lib.rs"]);
        self.git(&["-C", "work", "commit", "-q", "-m", "c"]);
        self.git(&["-C", "work", "rev-parse", "HEAD"])
    }

    fn options(split: Option<Split>) -> SetOptions {
        SetOptions {
            git_dir: PathBuf::from("/no/git/folder"),
            required: false,
            cache: None,
            only: None,
            split,
            view: true,
            timeout: NonZeroU64::MIN,
            threads: NonZeroUsize::MIN,
            warnings: crate::Warnings::Allow,
            measure: false,
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// Each row gets one result line; the line of a `validation` row has the row number and no id.
#[test]
fn the_runner_gives_one_line_for_each_row_and_masks_the_validation_row() {
    let fixture = Fixture::new("mask");
    let list = SetList::read(&fixture.root.join("list.tsv")).unwrap_or_else(|error| panic!("{error}"));
    let results = list.run(&Fixture::options(None), |_| {});
    let lines: Vec<&str> = results.iter().map(|result| result.line.as_str()).collect();
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(
        lines[0].starts_with("secret-name EQUAL statements=1 false=0 coarse=0 refused=0 warnings=open:0,confirmed:0,runs:0 named=yes origins=yes"),
        "{lines:?}"
    );
    assert!(lines[1].starts_with("row-2 EQUAL statements=1 "), "{lines:?}");
    assert!(!lines[1].contains("secret") && !lines[1].contains("lib.rs"), "{lines:?}");
    assert!(results.iter().all(|result| result.passed));
}

/// A `validation` row that fails gives no reason; an `open` row that fails names its id.
#[test]
fn the_reason_of_a_failure_prints_only_for_an_open_row() {
    let fixture = Fixture::new("reason");
    fixture.write("intent/one.intent", "file \"src/lib.rs\" {\n    replace { b(1) } => { b(3) }\n}\n");
    let list = SetList::read(&fixture.root.join("list.tsv")).unwrap_or_else(|error| panic!("{error}"));
    let results = list.run(&Fixture::options(None), |_| {});
    assert!(results.iter().all(|result| !result.passed));
    assert!(
        results[0].reason.starts_with("secret-name: the check does not accept"),
        "{}",
        results[0].reason
    );
    assert!(
        results[1].reason.is_empty() && results[1].line.starts_with("row-2 NOT-EQUAL "),
        "{:?}",
        results[1]
    );
}

/// Rows that run at the same time give the same answer as rows that run one after the other: the
/// order of the list, and one call of `each` for each row. All rows here need the same two
/// commits, and the cache then holds the two trees and no part of a tree.
#[test]
fn rows_that_run_at_the_same_time_keep_the_order_and_share_the_trees() {
    let fixture = Fixture::new("threads");
    let row = |number: usize| format!("id-{number}\twork/.git\t{}\t{}\tintent/one.intent\topen\n", fixture.old, fixture.new);
    let ids: Vec<String> = (0..24).map(|number| format!("id-{number}")).collect();
    fixture.write("many.tsv", &(0..ids.len()).map(row).collect::<String>());
    let list = SetList::read(&fixture.root.join("many.tsv")).unwrap_or_else(|error| panic!("{error}"));
    let options = SetOptions {
        cache: Some(fixture.root.join("cache")),
        threads: NonZeroUsize::new(8).unwrap_or(NonZeroUsize::MIN),
        timeout: SetOptions::DEFAULT_TIMEOUT,
        ..Fixture::options(None)
    };
    let mut ready = Vec::new();
    let results = list.run(&options, |result| ready.push(result.line.clone()));
    let id = |line: &String| line.split(' ').next().unwrap_or_default().to_string();
    assert_eq!(results.iter().map(|result| id(&result.line)).collect::<Vec<_>>(), ids);
    assert!(results.iter().all(|result| result.passed), "{results:?}");
    ready.sort_unstable();
    let mut lines: Vec<String> = results.into_iter().map(|result| result.line).collect();
    lines.sort_unstable();
    assert_eq!(ready, lines);
    let trees = std::fs::read_dir(fixture.root.join("cache/tree-v2")).unwrap_or_else(|error| panic!("{error}"));
    let mut names: Vec<String> = trees
        .map(|entry| entry.unwrap_or_else(|error| panic!("{error}")).file_name().to_string_lossy().into_owned())
        .collect();
    names.sort_unstable();
    let mut commits = vec![fixture.old.clone(), fixture.new.clone()];
    commits.sort_unstable();
    assert_eq!(names, commits);
}

/// The options select the rows of one split.
#[test]
fn the_split_option_selects_its_rows() {
    let fixture = Fixture::new("split");
    let list = SetList::read(&fixture.root.join("list.tsv")).unwrap_or_else(|error| panic!("{error}"));
    let results = list.run(&Fixture::options(Some(Split::Validation)), |_| {});
    assert_eq!(results.len(), 1);
    assert!(results[0].line.starts_with("row-2 "));
}

/// A row with a missing field or a commit that is not a full hash is an error of the list.
#[test]
fn a_row_with_a_wrong_field_is_an_error_of_the_list() {
    let fixture = Fixture::new("wrong");
    let path = fixture.root.join("list.tsv");
    let hash = "a".repeat(40);
    std::fs::write(&path, format!("one\t.\tHEAD\t{hash}\tone.intent\topen\n")).unwrap_or_else(|error| panic!("{error}"));
    let error = SetList::read(&path).err().unwrap_or_default();
    assert!(error.contains("line 1: the old and the new commit are full hashes"), "{error}");
    std::fs::write(&path, format!("one\t.\t{hash}\t{hash}\tone.intent\n")).unwrap_or_else(|error| panic!("{error}"));
    let error = SetList::read(&path).err().unwrap_or_default();
    assert!(error.contains("line 1: a row has 6 or 7 fields"), "{error}");
    assert!(SetList::read(Path::new("/no/list.tsv")).is_err());
}

/// A row whose repository does not have its commits is skipped, or fails when the options
/// require the commits.
#[test]
fn a_row_with_no_commits_is_skipped_or_fails_when_they_are_required() {
    let fixture = Fixture::new("missing");
    let path = fixture.root.join("list.tsv");
    let other = "b".repeat(40);
    let row = format!("one\twork/.git\t{}\t{other}\tintent/one.intent\topen\n", fixture.old);
    std::fs::write(&path, row).unwrap_or_else(|error| panic!("{error}"));
    let list = SetList::read(&path).unwrap_or_else(|error| panic!("{error}"));
    let skipped = list.run(&Fixture::options(None), |_| {});
    assert!(skipped[0].passed && skipped[0].line.starts_with("one SKIPPED "), "{skipped:?}");
    assert!(skipped[0].reason.contains(&format!("the commit {other} is not in")), "{skipped:?}");
    let options = SetOptions {
        required: true,
        ..Fixture::options(None)
    };
    let failed = list.run(&options, |_| {});
    assert!(!failed[0].passed && failed[0].line.starts_with("one ERROR "), "{failed:?}");
}

/// A cache folder keeps the tree of each commit under its hash, and a later run uses the tree
/// that the cache has: a change of a tree in the cache changes the result.
#[test]
fn a_cache_folder_keeps_each_tree_and_a_later_run_uses_it() {
    let fixture = Fixture::new("cache");
    let list = SetList::read(&fixture.root.join("list.tsv")).unwrap_or_else(|error| panic!("{error}"));
    let cache = fixture.root.join("cache");
    let options = SetOptions {
        cache: Some(cache.clone()),
        ..Fixture::options(Some(Split::Open))
    };
    assert!(list.run(&options, |_| {})[0].passed);
    let mut names: Vec<String> = std::fs::read_dir(cache.join("tree-v2"))
        .unwrap_or_else(|error| panic!("{error}"))
        .map(|entry| entry.map_or_else(|error| error.to_string(), |entry| entry.file_name().to_string_lossy().to_string()))
        .collect();
    names.sort();
    let mut expected = vec![fixture.old.clone(), fixture.new.clone()];
    expected.sort();
    assert_eq!(names, expected);
    fixture.write(&format!("cache/tree-v2/{}/src/lib.rs", fixture.old), "fn f() {\n    b(5);\n}\n");
    let result = &list.run(&options, |_| {})[0];
    assert!(!result.passed && result.line.starts_with("secret-name NOT-EQUAL "), "{result:?}");
}

#[test]
fn the_cache_keeps_export_subst_placeholders_literal() {
    let fixture = Fixture::new("export-subst");
    let placeholder = "node: $Format:%H$\n";
    fixture.write("work/.gitattributes", "version.txt export-subst\n");
    fixture.write("work/version.txt", placeholder);
    fixture.git(&["-C", "work", "add", ".gitattributes", "version.txt"]);
    let old = fixture.commit("fn f() { b(1); }\n");
    let new = fixture.commit("fn f() { b(2); }\n");
    fixture.write("list.tsv", &format!("one\twork/.git\t{old}\t{new}\tintent/one.intent\topen\n"));
    let list = SetList::read(&fixture.root.join("list.tsv")).unwrap();
    let cache = fixture.root.join("cache");
    let options = SetOptions {
        cache: Some(cache.clone()),
        ..Fixture::options(None)
    };
    fixture.write(&format!("cache/{old}/version.txt"), "expanded by commit archive");
    assert!(list.run(&options, |_| {})[0].passed);
    for hash in [old, new] {
        assert_eq!(
            std::fs::read_to_string(cache.join("tree-v2").join(hash).join("version.txt")).unwrap(),
            placeholder
        );
    }
}

/// The compare names a row that loses its accept, a property that gets worse, and a slower row.
#[test]
fn the_compare_names_each_change_that_is_worse() {
    let base = "# list rows=2\nrow-1 EQUAL statements=2 false=0 coarse=0 refused=0 named=yes nodes=yes view=a seconds=1.00\nrow-2 EQUAL statements=1 false=0 coarse=0 refused=0 named=yes nodes=yes view=b seconds=1.00\n";
    let new = "# list rows=2\nrow-1 NOT-EQUAL statements=2 false=1 coarse=0 refused=0 named=no nodes=no view=- seconds=1.00\nrow-2 EQUAL statements=1 false=0 coarse=0 refused=0 named=yes nodes=no view=b seconds=4.00\n";
    let compared = SetCompare::new(base, new).compare().unwrap_or_else(|error| panic!("{error}"));
    assert!(!compared.same_or_better);
    let text = &compared.text;
    assert!(
        text.contains("row-1: accepted by the base and not by the new binary: EQUAL -> NOT-EQUAL"),
        "{text}"
    );
    assert!(text.contains("row-2: worse: nodes yes -> no"), "{text}");
    assert!(text.contains("row-2: slower: 1.0 s -> 4.0 s"), "{text}");
    assert!(
        text.contains("rows 2; only in the base file: 0; only in the new file: 0; accepted by the base and not by the new binary: 1; the reverse: 0; rows with a worse property: 2;"),
        "{text}"
    );
    assert!(SetCompare::new(base, base).compare().is_ok_and(|compared| compared.same_or_better));
    let off = base.replace("view=a", "view=off");
    let compared = SetCompare::new(base, &off).compare().unwrap_or_else(|error| panic!("{error}"));
    assert!(compared.text.contains("rows with another review text: 0;"), "{}", compared.text);
}

#[test]
fn comparing_two_accepted_runs_shows_a_change_in_warnings() {
    let base = "# list rows=1\n42 EQUAL warnings=open:1,confirmed:0,runs:1\n";
    let new = base.replace("open:1,confirmed:0,runs:1", "open:0,confirmed:1,runs:0");
    let compared = SetCompare::new(base, &new).compare().expect("two reports");
    assert!(compared.text.contains("warnings open:1,confirmed:0,runs:1 -> open:0,confirmed:1,runs:0"));
}

/// Each error of the list format names the line of the file, and the comment lines count.
#[test]
fn the_list_format_refuses_a_bad_id_a_second_id_and_a_carriage_return() {
    let fixture = Fixture::new("format");
    let path = fixture.root.join("list.tsv");
    let row = |id: &str| format!("{id}\t.\t{hash}\t{hash}\tone.intent\topen\n", hash = "a".repeat(40));
    let errors = [
        (
            format!("# c\n\n{}", row("bad/id")),
            "line 3: the id is one word of the characters A-Z a-z 0-9 . _ -",
        ),
        (row(""), "line 1: the id is one word"),
        (format!("# c\n{}# c\n{}", row("one"), row("one")), "line 4: the id is also on line 2"),
        (format!("# c\r\n{}", row("one")), "line 1: the line ends with a carriage return"),
        ("# c\n# d\none\t\tH\tH\tone.intent\topen\n".to_string(), "line 3: the repo is"),
    ];
    let wrong: Vec<String> = errors
        .iter()
        .filter_map(|(text, expected)| {
            std::fs::write(&path, text).unwrap_or_else(|error| panic!("{error}"));
            let error = SetList::read(&path).err().unwrap_or_default();
            (!error.contains(expected)).then(|| format!("{text:?}: {error}"))
        })
        .collect();
    assert!(wrong.is_empty(), "{wrong:?}");
    std::fs::write(&path, format!("# c\n{}", row("A-z.0_9"))).unwrap_or_else(|error| panic!("{error}"));
    let list = SetList::read(&path).unwrap_or_else(|error| panic!("{error}"));
    assert_eq!((list.rows[0].number, list.rows[0].line), (1, 2));
    assert_eq!(list.header(), "# list rows=1");
}

#[test]
fn each_review_property_is_required_to_pass_the_row() {
    assert_eq!(Properties::from_holds([true; 7]).failure(), None);
    for (index, name) in ["named", "origins", "nodes", "lines", "view-statements", "view-places", "map-full"]
        .into_iter()
        .enumerate()
    {
        let mut holds = [true; 7];
        holds[index] = false;
        assert_eq!(Properties::from_holds(holds).failure(), Some(name));
    }
}

/// The digest of the review is FNV-1a with 64 bits: its value is fixed for a fixed input.
#[test]
fn the_digest_of_the_review_has_a_fixed_value() {
    assert_eq!(Fnv1a::start().add(b"").value(), 0xcbf2_9ce4_8422_2325);
    assert_eq!(Fnv1a::start().add(b"a").value(), 0xaf63_dc4c_8601_ec8c);
    assert_eq!(Fnv1a::start().add(b"foobar").value(), 0x8594_4171_f739_67e8);
    let texts = ["old".to_string(), "new".to_string(), "view".to_string()];
    assert_eq!(Fnv1a::texts(&texts), "36ac8000ca4bb97e");
}

/// A panic of a row gives the word `PANIC`; the message goes only into the reason of an `open`
/// row. A row over the time limit gets the word `TIMEOUT`, also when its answer comes late.
#[test]
fn a_panic_or_a_late_answer_fails_only_its_row() {
    let fixture = Fixture::new("panic");
    let list = SetList::read(&fixture.root.join("list.tsv")).unwrap_or_else(|error| panic!("{error}"));
    let options = Fixture::options(None);
    let cache = TreeCache::new(None);
    let start = std::time::Instant::now();
    let checks: Vec<RowCheck> = list
        .rows
        .iter()
        .map(|row| RowCheck {
            row,
            list: &list,
            options: &options,
            cache: &cache,
        })
        .collect();
    let panicked = |check: &RowCheck| check.finish(Err(Box::new("the text of the change")), start);
    let open = panicked(&checks[0]);
    assert!(!open.passed && open.line.starts_with("secret-name PANIC seconds="), "{open:?}");
    assert_eq!(open.reason, "secret-name: the row panics: the text of the change");
    let masked = panicked(&checks[1]);
    assert!(!masked.passed && masked.line.starts_with("row-2 PANIC seconds="), "{masked:?}");
    assert!(masked.reason.is_empty() && !masked.line.contains("text"), "{masked:?}");
    let late = start.checked_sub(Duration::from_secs(2)).unwrap_or(start);
    let answer = checks[0].finish(Ok(checks[0].run()), late);
    assert!(!answer.passed && answer.line.starts_with("secret-name TIMEOUT seconds=2."), "{answer:?}");
    assert!(answer.reason.contains("the limit is 1 s"), "{answer:?}");
    let ok = checks[0].finish(Ok(checks[0].run()), std::time::Instant::now());
    assert!(ok.passed, "{ok:?}");
}

/// The compare counts a lost row and a missing property as worse, and lists a new row.
#[test]
fn the_compare_counts_a_lost_row_and_a_missing_property_as_worse() {
    let base = "# list rows=3\nrow-1 EQUAL named=yes origins=yes seconds=1\nrow-2 EQUAL named=yes seconds=1\n";
    let lost = "# list rows=3\nrow-1 EQUAL named=yes origins=yes seconds=1\nrow-3 EQUAL named=yes seconds=1\n";
    let compared = SetCompare::new(base, lost).compare().unwrap_or_else(|error| panic!("{error}"));
    assert!(!compared.same_or_better, "{}", compared.text);
    assert!(compared.text.contains("row-2: only in the base file"), "{}", compared.text);
    assert!(compared.text.contains("row-3: only in the new file"), "{}", compared.text);
    assert!(
        compared.text.contains("only in the base file: 1; only in the new file: 1"),
        "{}",
        compared.text
    );
    let missing = "# list rows=3\nrow-1 EQUAL named=yes seconds=1\nrow-2 EQUAL named=yes seconds=1\n";
    let compared = SetCompare::new(base, missing).compare().unwrap_or_else(|error| panic!("{error}"));
    assert!(
        !compared.same_or_better && compared.text.contains("row-1: worse: origins yes -> -"),
        "{}",
        compared.text
    );
}

/// The compare refuses a file with a row two times, a file with no header, and two lists with
/// other row counts, unless the option says that the list changed.
#[test]
fn the_compare_refuses_two_ids_and_lists_of_other_sizes() {
    let base = "# list rows=2\nrow-1 EQUAL seconds=1\n";
    let twice = "# list rows=2\nrow-1 EQUAL seconds=1\nrow-1 EQUAL seconds=1\n";
    let error = SetCompare::new(base, twice).compare().err().unwrap_or_default();
    assert!(error.contains("the new file has the row `row-1` two times"), "{error}");
    let error = SetCompare::new("row-1 EQUAL seconds=1\n", base).compare().err().unwrap_or_default();
    assert!(error.contains("the base file has no line `# list rows=N`"), "{error}");
    let other = "# list rows=3\nrow-1 EQUAL seconds=1\n";
    let error = SetCompare::new(base, other).compare().err().unwrap_or_default();
    assert!(
        error.contains("the list of the base file has 2 rows, the list of the new file has 3"),
        "{error}"
    );
    let changed = SetCompare {
        list_changed: true,
        ..SetCompare::new(base, other)
    };
    assert!(changed.compare().is_ok_and(|compared| compared.same_or_better));
}
