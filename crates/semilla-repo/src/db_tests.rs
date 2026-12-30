//! The tests of the database of the store.

use super::*;

/// The variable that makes a run of the test binary a child process of a test.
const CHILD: &str = "SEMILLA_RECSTORE_TEST_CHILD";

/// The place of a stop in the middle of a write in this process: the child of the stop
/// test sets it, and the process ends after that entry, with the transaction open.
pub(super) fn stop_point(at: usize) {
    if std::env::var(CHILD).is_ok_and(|role| role == format!("stop-after-{at}")) {
        std::process::exit(0);
    }
}

/// Runs one test of this binary as a child process with a role.
fn child(test: &str, role: &str, dir: &Path) -> std::process::Child {
    std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test, "--nocapture", "--test-threads", "1"])
        .env(CHILD, role)
        .env("SEMILLA_RECSTORE_TEST_DIR", dir)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap()
}

fn entries(prefix: &str, count: usize) -> Vec<Put> {
    (0..count)
        .map(|at| {
            (
                kind_of(at),
                format!("{prefix} {at}"),
                "test-format-1",
                format!("{prefix} payload {at}").repeat(50).into_bytes(),
            )
        })
        .collect()
}

/// [R89.1-1] The kind of the test entry with this number: the kinds of the tree entries in
/// turn, so that the tests of R88.4-2 and R88.4-3 write and read each kind ([R91.1-1] also
/// the stored results of the items).
fn kind_of(at: usize) -> Kind {
    [Kind::Syntax, Kind::Opaque, Kind::Item][at % 3]
}

fn read(db: &Db, key: &str) -> Option<Vec<u8>> {
    let at: usize = key.rsplit(' ').next().and_then(|number| number.parse().ok()).unwrap_or(0);
    db.get(kind_of(at), key, "test-format-1", |payload| Some(payload.to_vec()))
}

// [R88.1-1] The database keeps an entry by its key; another key text or another kind gives
// no entry.
// rule+ R88.1-1
#[test]
fn the_database_gives_the_entry_of_a_key() {
    let dir = tempfile::tempdir().unwrap();
    let db = open_database(dir.path()).unwrap();
    db.put(&entries("a", 3)).unwrap();
    assert_eq!(read(&db, "a 1").unwrap(), "a payload 1".repeat(50).into_bytes());
    assert!(database_for(&dir.path().join("shared/x/mir")).is_some_and(|found| Arc::ptr_eq(&found, &db)));
}

// rule- R88.1-1
#[test]
fn another_key_or_another_kind_gives_no_entry() {
    let dir = tempfile::tempdir().unwrap();
    let db = open_database(dir.path()).unwrap();
    db.put(&entries("a", 1)).unwrap();
    assert!(read(&db, "a 2").is_none());
    assert!(db.get(Kind::Index, "a 0", "test-format-1", |payload| Some(payload.to_vec())).is_none());
    // A folder outside each cache folder has no database.
    assert!(database_for(Path::new("/no/cache/folder")).is_none());
}

// [R88.1-1] Only this module opens the database: no other source file names the crate.
// rule+ R88.1-1
#[test]
fn only_the_store_names_the_database_crate() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut found = Vec::new();
    for entry in std::fs::read_dir(&src).unwrap().flatten() {
        let text = std::fs::read_to_string(entry.path()).unwrap_or_default();
        if text.contains(concat!("lib", "mdbx::")) && entry.file_name() != "db.rs" {
            found.push(entry.file_name());
        }
    }
    assert!(found.is_empty(), "{found:?}");
}

// [R88.4-1] An entry with another format key is not read: the caller builds it again.
// rule+ R88.4-1
#[test]
fn an_entry_of_this_format_is_read() {
    let dir = tempfile::tempdir().unwrap();
    let db = open_database(dir.path()).unwrap();
    db.put(&[(Kind::Syntax, "k".to_string(), "test-format-1", b"one".to_vec())]).unwrap();
    assert_eq!(read(&db, "k").as_deref(), Some(&b"one"[..]));
}

// rule- R88.4-1
#[test]
fn an_entry_of_another_format_is_not_read() {
    let dir = tempfile::tempdir().unwrap();
    let db = open_database(dir.path()).unwrap();
    db.put(&[(Kind::Syntax, "k".to_string(), "test-format-0", b"old".to_vec())]).unwrap();
    let before = semilla_core::timing::total(DB_PHASE)
        .counts
        .get("entries of another format")
        .copied()
        .unwrap_or(0);
    assert!(read(&db, "k").is_none());
    assert!(
        semilla_core::timing::total(DB_PHASE)
            .counts
            .get("entries of another format")
            .copied()
            .unwrap_or(0)
            > before
    );
}

/// The child of the stop test: a write of 5 entries that stops after the third one.
#[test]
fn child_stop_in_the_middle_of_a_write() {
    let Ok(dir) = std::env::var("SEMILLA_RECSTORE_TEST_DIR") else { return };
    if !std::env::var(CHILD).is_ok_and(|role| role.starts_with("stop-after-")) {
        return;
    }
    let db = open_database(Path::new(&dir)).unwrap();
    let _ = db.put(&entries("new", 5));
    // The stop point ends the process before this line.
    std::process::exit(3);
}

// [R88.4-2] A write is one transaction: a process that stops in the middle of a write
// leaves the old state, and the next run reads it and writes again.
// rule+ R88.4-2
#[test]
fn a_stop_in_the_middle_of_a_write_leaves_the_old_state() {
    let dir = tempfile::tempdir().unwrap();
    {
        let db = Db::open(dir.path()).unwrap();
        db.put(&entries("old", 2)).unwrap();
    }
    let status = child("db::tests::child_stop_in_the_middle_of_a_write", "stop-after-2", dir.path())
        .wait()
        .unwrap();
    assert_eq!(status.code(), Some(0), "the child stops at its stop point");
    let db = open_database(dir.path()).unwrap();
    for at in 0..5 {
        assert!(read(&db, &format!("new {at}")).is_none(), "entry {at} of the stopped write");
    }
    assert!(read(&db, "old 1").is_some());
    db.put(&entries("new", 5)).unwrap();
    assert_eq!(read(&db, "new 4").unwrap(), "new payload 4".repeat(50).into_bytes());
}

// rule- R88.4-2
#[test]
fn a_write_that_completes_has_each_entry() {
    let dir = tempfile::tempdir().unwrap();
    let status = child("db::tests::child_stop_in_the_middle_of_a_write", "stop-after-9", dir.path())
        .wait()
        .unwrap();
    // No stop point: the child completes its write.
    assert_eq!(status.code(), Some(3));
    let db = open_database(dir.path()).unwrap();
    for at in 0..5 {
        assert!(read(&db, &format!("new {at}")).is_some(), "entry {at}");
    }
}

/// The child of the test of two processes: it writes its entries and reads each entry of
/// the other child that is there.
#[test]
fn child_of_two_processes() {
    let (Ok(dir), Ok(role)) = (std::env::var("SEMILLA_RECSTORE_TEST_DIR"), std::env::var(CHILD)) else {
        return;
    };
    let Some(me) = role.strip_prefix("writer-") else { return };
    let db = open_database(Path::new(&dir)).unwrap();
    let other = if me == "a" { "b" } else { "a" };
    for round in 0..40 {
        db.put(&entries(&format!("{me} {round}"), 5)).unwrap();
        for at in 0..5 {
            if let Some(found) = read(&db, &format!("{other} {round} {at}"))
                && found != format!("{other} {round} payload {at}").repeat(50).into_bytes()
            {
                std::process::exit(4);
            }
        }
    }
    std::process::exit(0);
}

// [R88.4-3] Two processes on one database: each one writes and reads, and each entry is
// whole after the two.
// rule+ R88.4-3
#[test]
fn two_processes_write_and_read_one_database() {
    let dir = tempfile::tempdir().unwrap();
    let mut children = vec![
        child("db::tests::child_of_two_processes", "writer-a", dir.path()),
        child("db::tests::child_of_two_processes", "writer-b", dir.path()),
    ];
    for child in &mut children {
        assert_eq!(child.wait().unwrap().code(), Some(0));
    }
    let db = open_database(dir.path()).unwrap();
    for me in ["a", "b"] {
        for round in 0..40 {
            for at in 0..5 {
                assert_eq!(
                    read(&db, &format!("{me} {round} {at}")).unwrap(),
                    format!("{me} {round} payload {at}").repeat(50).into_bytes()
                );
            }
        }
    }
}

// rule- R88.4-3
#[test]
fn a_process_that_opens_the_database_again_gets_the_one_database() {
    // In one process a database opens one time: a second open gives the same value, so
    // two handles of one process never use one file in two ways.
    let dir = tempfile::tempdir().unwrap();
    let (one, two) = (open_database(dir.path()).unwrap(), open_database(dir.path()).unwrap());
    assert!(Arc::ptr_eq(&one, &two));
}

/// The count of the index entries of the database whose key text starts with a text.
fn index_entries(db: &Db, start: &str) -> usize {
    let txn = db.env.begin_ro_txn().unwrap();
    let table = txn.open_table(None).unwrap();
    let mut cursor = txn.cursor(&table).unwrap();
    cursor
        .iter_from::<std::borrow::Cow<'_, [u8]>, std::borrow::Cow<'_, [u8]>>(&[Kind::Index.byte()])
        .map(|entry| entry.unwrap())
        .take_while(|(key, _)| key.first() == Some(&Kind::Index.byte()))
        .filter(|(_, value)| split_value(value).is_some_and(|((_, text), _)| text.starts_with(start.as_bytes())))
        .count()
}

/// The child of the stop test of a remove: it stops after the first removed entry.
#[test]
fn child_stop_in_the_middle_of_a_remove() {
    let Ok(dir) = std::env::var("SEMILLA_RECSTORE_TEST_DIR") else { return };
    if !std::env::var(CHILD).is_ok_and(|role| role.starts_with("stop-after-")) {
        return;
    }
    let db = open_database(Path::new(&dir)).unwrap();
    let _ = db.remove_where(Kind::Index, |_| true);
    std::process::exit(3);
}

/// [R89.4-1] The negative case: a process that stops in the middle of a remove leaves
/// each entry (one transaction), and a remove of a folder with no entry removes nothing.
// rule- R89.4-1
#[test]
fn a_stop_in_the_middle_of_a_remove_leaves_each_entry() {
    let dir = tempfile::tempdir().unwrap();
    {
        let db = Db::open(dir.path()).unwrap();
        let puts: Vec<_> = (0..3)
            .map(|at| (Kind::Index, format!("index shared/x/{at}.jsonl"), "test-format-1", b"p".to_vec()))
            .collect();
        db.put(&puts).unwrap();
        assert_eq!(db.remove_where(Kind::Index, |key| key.starts_with("index shared/y/")).unwrap(), 0);
    }
    let status = child("db::tests::child_stop_in_the_middle_of_a_remove", "stop-after-0", dir.path())
        .wait()
        .unwrap();
    assert_eq!(status.code(), Some(0), "the child stops at its stop point");
    let db = open_database(dir.path()).unwrap();
    assert_eq!(index_entries(&db, "index shared/x/"), 3);
}

/// [R91.1-1] The key of the stored result of one item (here the part of one file, R91.2-1)
/// has the name of the phase, the digest of each input (the text and the context), and the
/// identity of the binary; the entry is read with its format key.
// rule+ R91.1-1
#[test]
fn the_key_of_a_file_part_has_the_text_the_context_and_the_binary() {
    use semilla_syntax::load::FileSyntaxStore as _;
    let dir = tempfile::tempdir().unwrap();
    let _db = open_database(dir.path()).unwrap();
    let store = FileSyntaxDb::of(dir.path()).unwrap();
    let key = FileSyntaxDb::key("context", "text");
    let words: Vec<&str> = key.split(' ').collect();
    assert_eq!(
        words,
        [
            FILE_PHASE,
            &hex_digest(b"text"),
            &hex_digest(b"context"),
            &crate::store::binary_identity()
        ]
    );
    store.put("context", "text", b"part".to_vec());
    assert_eq!(store.get("context", "text"), None, "a part is written at the end of the load");
    store.finish();
    let store = FileSyntaxDb::of(dir.path()).unwrap();
    assert_eq!(store.get("context", "text").as_deref(), Some(&b"part"[..]));
}

/// [R91.1-1] The negative case: another text, another context, or another format gives no
/// stored result.
// rule- R91.1-1
#[test]
fn another_text_another_context_or_another_format_gives_no_stored_result() {
    use semilla_syntax::load::FileSyntaxStore as _;
    let dir = tempfile::tempdir().unwrap();
    let db = open_database(dir.path()).unwrap();
    let store = FileSyntaxDb::of(dir.path()).unwrap();
    store.put("context", "text", b"part".to_vec());
    store.finish();
    let store = FileSyntaxDb::of(dir.path()).unwrap();
    assert_eq!(store.get("context", "text 2"), None);
    assert_eq!(store.get("context 2", "text"), None);
    assert_ne!(FileSyntaxDb::key("a", "bc"), FileSyntaxDb::key("ab", "c"));
    db.put(&[(Kind::Item, FileSyntaxDb::key("context", "text"), "semilla-file-syntax-0", b"old".to_vec())])
        .unwrap();
    assert_eq!(store.get("context", "text"), None, "an entry of another format is not read");
}

/// The resident pages of the files that the process maps, in kB.
fn file_pages() -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    status
        .lines()
        .find_map(|line| line.strip_prefix("RssFile:"))
        .and_then(|rest| rest.trim().trim_end_matches(" kB").trim().parse().ok())
        .unwrap_or(0)
}

/// The two tests of the resident pages run one at a time: the measure is of the process.
static PAGES: Mutex<()> = Mutex::new(());

/// A database with one entry of 48 MB, and the sum of its bytes.
fn large_entry(dir: &Path) -> (Arc<Db>, u64) {
    let db = open_database(dir).unwrap();
    let payload: Vec<u8> = (0..48u32 << 20).map(|at| (at % 251) as u8).collect();
    let sum = payload.iter().map(|byte| u64::from(*byte)).sum();
    db.put(&[(Kind::Syntax, "large".to_string(), "test-format-1", payload)]).unwrap();
    (db, sum)
}

/// [R89.7-1] A read of a value gives its pages back after the read: the resident pages of
/// the map do not grow by the size of the value, and a second read gives the same bytes.
// rule+ R89.7-1
#[test]
fn a_read_of_the_database_keeps_no_pages_of_the_value() {
    let _one = PAGES.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let dir = tempfile::tempdir().unwrap();
    let (db, sum) = large_entry(dir.path());
    let before = file_pages();
    let read = || {
        db.get(Kind::Syntax, "large", "test-format-1", |payload| {
            Some(payload.iter().map(|byte| u64::from(*byte)).sum::<u64>())
        })
    };
    assert_eq!(read(), Some(sum));
    let grown = file_pages().saturating_sub(before);
    assert!(grown < 16 << 10, "the map keeps {grown} kB");
    assert_eq!(read(), Some(sum));
}

/// [R89.7-1] The negative case: a read of the map with no release keeps the pages of the
/// value (the measure of the positive case sees them).
// rule- R89.7-1
#[test]
fn a_read_with_no_release_keeps_the_pages_of_the_value() {
    let _one = PAGES.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let dir = tempfile::tempdir().unwrap();
    let (db, sum) = large_entry(dir.path());
    let before = file_pages();
    let txn = db.env.begin_ro_txn().unwrap();
    let table = txn.open_table(None).unwrap();
    let value: std::borrow::Cow<'_, [u8]> = txn.get(&table, Db::key(Kind::Syntax, "large")).unwrap().unwrap();
    let (_, payload) = split_value(&value).unwrap();
    assert_eq!(payload.iter().map(|byte| u64::from(*byte)).sum::<u64>(), sum);
    let grown = file_pages().saturating_sub(before);
    assert!(grown > 32 << 10, "the map keeps only {grown} kB");
}

/// The child of the test of the steady point: it opens a database, waits, and ends with the
/// count of its steady points as its exit code.
#[test]
fn child_of_the_steady_point() {
    let Ok(dir) = std::env::var("SEMILLA_RECSTORE_TEST_DIR") else { return };
    if !std::env::var(CHILD).is_ok_and(|role| role == "steady") {
        return;
    }
    let _db = open_database(Path::new(&dir)).unwrap();
    let mut count = 0;
    for _ in 0..100 {
        count = semilla_core::timing::total(SYNC_PHASE).counts.get("steady points").copied().unwrap_or(0);
        if count > 0 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    std::process::exit(i32::try_from(count).expect("the count of the child is small"));
}

fn steady_points(no_sync: bool) -> i32 {
    let dir = tempfile::tempdir().unwrap();
    let mut command = std::process::Command::new(std::env::current_exe().unwrap());
    command
        .args(["--exact", "db::tests::child_of_the_steady_point", "--nocapture", "--test-threads", "1"])
        .env(CHILD, "steady")
        .env("SEMILLA_RECSTORE_TEST_DIR", dir.path());
    command.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    if no_sync {
        command.env(NO_BACKGROUND_SYNC, "1");
    } else {
        command.env_remove(NO_BACKGROUND_SYNC);
    }
    command.status().unwrap().code().unwrap()
}

// [R93.2-1] A process that opens the database makes a steady point in a thread of its own:
// the write of the command does not wait for the sync of the data of earlier commands.
// rule+ R93.2-1
#[test]
fn a_process_makes_a_steady_point_in_a_thread_of_its_own() {
    assert_eq!(steady_points(false), 1);
}

// rule- R93.2-1
#[test]
fn with_no_background_sync_the_process_makes_no_steady_point() {
    assert_eq!(steady_points(true), 0);
}

// [R93.7-1] The parts of the files of a load wait for a write only up to a limit of bytes:
// a larger batch goes into the store at once, so a cold load does not hold each part.
// rule+ R93.7-1
#[test]
fn a_large_batch_of_file_parts_goes_into_the_store_at_once() {
    use semilla_syntax::load::FileSyntaxStore as _;
    let dir = tempfile::tempdir().unwrap();
    let _db = open_database(dir.path()).unwrap();
    let store = FileSyntaxDb::of(dir.path()).unwrap();
    store.put("context", "fn a() {}", vec![7; MOST_WAITING + 1]);
    assert!(store.get("context", "fn a() {}").is_some());
    assert!(store.puts.borrow().is_empty());
}

// rule- R93.7-1
#[test]
fn a_small_part_waits_for_the_end_of_the_load() {
    use semilla_syntax::load::FileSyntaxStore as _;
    let dir = tempfile::tempdir().unwrap();
    let _db = open_database(dir.path()).unwrap();
    let store = FileSyntaxDb::of(dir.path()).unwrap();
    store.put("context", "fn b() {}", vec![7; 16]);
    assert!(store.get("context", "fn b() {}").is_none());
    store.finish();
    let again = FileSyntaxDb::of(dir.path()).unwrap();
    assert!(again.get("context", "fn b() {}").is_some());
}
