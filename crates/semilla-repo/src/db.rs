//! The database of the store (design 88).
//!
//! [R88.1-1] One database (libmdbx) in the cache folder of a repository holds each stored entry
//! that Semilla makes. Only this module opens it.

use anyhow::Result;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// The name of the folder of the database in the cache folder of a repository.
pub(crate) const DATABASE: &str = "store";

/// The kind of an entry of the database: the first byte of its key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The index of a record file (R88.2-1).
    Index,
    /// The syntax data of a tree (R88.5-1).
    Syntax,
    /// The output of `cargo metadata` for a tree (R88.5-1).
    Metadata,
    /// An entry of an earlier version of Semilla (the opaque inputs of design 89). No command
    /// writes or reads it: the clean of the cache removes it.
    Opaque,
    /// [R91.1-1] The stored result of one item of a phase (design 91): the key text starts
    /// with the name of the phase.
    Item,
    /// [R93.1-1] The stored result of a step check (design 93.1).
    Step,
    /// [R93.3-1] The record of one body by its key (design 93.3).
    Body,
}

impl Kind {
    fn byte(self) -> u8 {
        match self {
            Kind::Index => b'i',
            Kind::Syntax => b's',
            Kind::Metadata => b'm',
            Kind::Opaque => b'o',
            Kind::Item => b'r',
            Kind::Step => b't',
            Kind::Body => b'b',
        }
    }
}

/// One entry for a write: the kind, the key text, the format key, and the payload.
pub type Put = (Kind, String, &'static str, Vec<u8>);

/// [R88.1-1] The database of the store: one libmdbx database in the cache folder of a
/// repository. A value has the format key, the full key text, and the payload: a read checks the
/// two (R88.4-1). A write of a list of entries is one transaction (R88.4-2): a stop in the
/// middle leaves the old state or the new state. libmdbx serves two processes on one database
/// with its lock file (R88.4-3).
pub struct Db {
    env: libmdbx::Database<libmdbx::NoWriteMap>,
    /// The cache folder of the repository: the parent of the folder of the database.
    pub cache: PathBuf,
}

/// The largest size of the database file (a map of the address space, not of the disk).
const MOST_BYTES: isize = 1 << 40;

/// The step by which the database file grows.
const GROWTH: isize = 1 << 26;

impl Db {
    fn open(cache: &Path) -> Result<Db> {
        let dir = cache.join(DATABASE);
        std::fs::create_dir_all(&dir)?;
        // A commit writes no sync to the disk: a stop of the system can lose the last
        // transactions, but the database stays whole (the entries are data that Semilla can
        // make again). A stop of a process loses no committed transaction.
        let options = libmdbx::DatabaseOptions {
            mode: libmdbx::Mode::ReadWrite(libmdbx::ReadWriteOptions {
                sync_mode: libmdbx::SyncMode::SafeNoSync,
                max_size: Some(MOST_BYTES),
                growth_step: Some(GROWTH),
                ..Default::default()
            }),
            ..Default::default()
        };
        let env = libmdbx::Database::open_with_options(&dir, options)?;
        Ok(Db {
            env,
            cache: cache.to_path_buf(),
        })
    }

    /// The key of an entry in the database: the kind, then a digest of the key text (a key of
    /// the database has a limit of size). The value has the full key text.
    fn key(kind: Kind, key: &str) -> Vec<u8> {
        let mut out = vec![kind.byte()];
        out.extend_from_slice(&semilla_host::digest::digest(key));
        out
    }

    /// Reads the payload of an entry with `read`, in one read transaction. `None` if the entry
    /// is not there, has another format key or another key text, or `read` does not accept it.
    pub fn get<R>(&self, kind: Kind, key: &str, format: &str, read: impl FnOnce(&[u8]) -> Option<R>) -> Option<R> {
        let started = std::time::Instant::now();
        let result = (|| {
            let txn = self.env.begin_ro_txn().ok()?;
            let table = txn.open_table(None).ok()?;
            let value: std::borrow::Cow<'_, [u8]> = txn.get(&table, Db::key(kind, key)).ok()??;
            let (head, payload) = split_value(&value)?;
            if head.0 != format.as_bytes() {
                semilla_core::timing::count(DB_PHASE, "entries of another format", 1);
                return None;
            }
            if head.1 != key.as_bytes() {
                return None;
            }
            let result = read(payload);
            // [R89.7-1] The pages of the value leave the memory of the process after the read.
            if let std::borrow::Cow::Borrowed(bytes) = &value {
                release_pages(bytes);
            }
            result
        })();
        semilla_core::timing::add(DB_PHASE, started);
        result
    }

    /// Writes each entry in one write transaction.
    ///
    /// # Errors
    /// Returns the error of the database when the transaction does not start, when a write fails,
    /// or when the commit fails. Then the database has no entry of the list.
    pub fn put(&self, entries: &[Put]) -> Result<()> {
        if entries.is_empty() {
            return Ok(());
        }
        let started = std::time::Instant::now();
        let result = (|| -> Result<()> {
            let txn = self.env.begin_rw_txn()?;
            semilla_core::timing::add(DB_WAIT_PHASE, started);
            let table = txn.open_table(None)?;
            for (at, (kind, key, format, payload)) in entries.iter().enumerate() {
                txn.put(&table, Db::key(*kind, key), join_value(format, key, payload), libmdbx::WriteFlags::UPSERT)?;
                #[cfg(test)]
                tests::stop_point(at);
                #[cfg(not(test))]
                let _ = at;
            }
            let commit = std::time::Instant::now();
            txn.commit()?;
            semilla_core::timing::add(DB_COMMIT_PHASE, commit);
            Ok(())
        })();
        semilla_core::timing::add(DB_PHASE, started);
        semilla_core::timing::count(DB_PHASE, "entries written", entries.len() as u64);
        semilla_core::timing::count(DB_PHASE, "write transactions", 1);
        semilla_core::timing::count(
            DB_PHASE,
            "bytes written",
            entries
                .iter()
                .map(|(_, key, format, payload)| (key.len() + format.len() + payload.len()) as u64)
                .sum(),
        );
        result
    }
}

/// [R93.2-1] A variable for the tests only: with it, a process makes no steady point in the
/// background (the test of the wait before the file grows).
pub(crate) const NO_BACKGROUND_SYNC: &str = "SEMILLA_TEST_NO_BACKGROUND_SYNC";

/// [R93.2-1] The phase name of the steady points of the database in the timing lines.
pub(crate) const SYNC_PHASE: &str = "the steady point of the database (a thread of its own)";

impl Db {
    /// [R93.2-1] Makes a steady point: the data of the earlier commands goes to the disk, and the
    /// pages that they freed can serve the writes of this command. A commit does not sync
    /// (`SafeNoSync`), and libmdbx makes a steady point before its file grows: then the write
    /// waits for the sync of each page that is not on the disk yet. libmdbx writes the pages
    /// first with no lock (a pre-sync), so a write of this command does not wait for them. An
    /// error changes nothing: the next steady point syncs the data.
    pub(crate) fn steady_point(&self) {
        let started = std::time::Instant::now();
        let synced = self.env.sync(true).is_ok();
        semilla_core::timing::add(SYNC_PHASE, started);
        semilla_core::timing::count(SYNC_PHASE, if synced { "steady points" } else { "failed steady points" }, 1);
    }
}

impl Db {
    /// [R93.3-1] The key texts of each entry of a kind, in one read transaction.
    pub fn key_texts(&self, kind: Kind) -> Vec<String> {
        let started = std::time::Instant::now();
        let found = (|| -> Result<Vec<String>> {
            let txn = self.env.begin_ro_txn()?;
            let table = txn.open_table(None)?;
            let mut found = Vec::new();
            let mut cursor = txn.cursor(&table)?;
            for entry in cursor.iter_from::<std::borrow::Cow<'_, [u8]>, std::borrow::Cow<'_, [u8]>>(&[kind.byte()]) {
                let (key, value) = entry?;
                if key.first() != Some(&kind.byte()) {
                    break;
                }
                if let Some(((_, text), _)) = split_value(&value)
                    && let Ok(text) = std::str::from_utf8(text)
                {
                    found.push(text.to_string());
                }
            }
            Ok(found)
        })()
        .unwrap_or_default();
        semilla_core::timing::add(DB_PHASE, started);
        found
    }
}

impl Db {
    /// [R89.4-1, R89.4-2] Removes each entry of a kind whose key text `remove` accepts, in one write
    /// transaction (a stop in the middle leaves each entry). The result is the count of the
    /// removed entries.
    ///
    /// # Errors
    /// Returns the error of the database when the transaction does not start, when a read or a
    /// remove fails, or when the commit fails. Then the database keeps each entry.
    pub fn remove_where(&self, kind: Kind, remove: impl Fn(&str) -> bool) -> Result<usize> {
        let started = std::time::Instant::now();
        let result = (|| -> Result<usize> {
            let txn = self.env.begin_rw_txn()?;
            let table = txn.open_table(None)?;
            let mut gone: Vec<Vec<u8>> = Vec::new();
            {
                let mut cursor = txn.cursor(&table)?;
                for entry in cursor.iter_from::<std::borrow::Cow<'_, [u8]>, std::borrow::Cow<'_, [u8]>>(&[kind.byte()]) {
                    let (key, value) = entry?;
                    if key.first() != Some(&kind.byte()) {
                        break;
                    }
                    // A value of another form has no key text: it stays.
                    let Some(((_, text), _)) = split_value(&value) else { continue };
                    if std::str::from_utf8(text).is_ok_and(&remove) {
                        gone.push(key.to_vec());
                    }
                }
            }
            for (at, key) in gone.iter().enumerate() {
                txn.del(&table, key, None)?;
                #[cfg(test)]
                tests::stop_point(at);
                #[cfg(not(test))]
                let _ = at;
            }
            txn.commit()?;
            Ok(gone.len())
        })();
        semilla_core::timing::add(DB_PHASE, started);
        if let Ok(count) = &result {
            semilla_core::timing::count(DB_PHASE, "entries removed", *count as u64);
        }
        result
    }
}

/// [R89.7-1] Gives the whole pages of a value of the map of the database back to the system
/// (`madvise` with `MADV_DONTNEED`). The map is a read-only map of the file: the pages stay in
/// the cache of the file system, and a later read of the value maps them again. So a read of
/// the index of each record file does not keep the bytes of the index in the memory of the
/// process (the peak memory of a step of design 88 had them).
fn release_pages(bytes: &[u8]) {
    const PAGE: usize = 4096;
    const MADV_DONTNEED: i32 = 4;
    unsafe extern "C" {
        fn madvise(addr: *mut std::ffi::c_void, len: usize, advice: i32) -> i32;
    }
    let start = (bytes.as_ptr() as usize).div_ceil(PAGE) * PAGE;
    let end = (bytes.as_ptr() as usize + bytes.len()) / PAGE * PAGE;
    if end > start {
        // SAFETY: the range is inside the map of the database, and the map is not written in
        // this process (`NoWriteMap`, a read transaction). The call only drops the pages from
        // the page table of the process; each later read faults them in from the file.
        unsafe {
            madvise(start as *mut std::ffi::c_void, end - start, MADV_DONTNEED);
        }
    }
}

/// The value of an entry: the format key, a line end, the key text, a line end, the payload.
fn join_value(format: &str, key: &str, payload: &[u8]) -> Vec<u8> {
    let mut value = Vec::with_capacity(format.len() + key.len() + payload.len() + 2);
    value.extend_from_slice(format.as_bytes());
    value.push(b'\n');
    value.extend_from_slice(key.as_bytes());
    value.push(b'\n');
    value.extend_from_slice(payload);
    value
}

/// The parts of a stored value: the format and the key, and the payload.
type ValueParts<'a> = Option<((&'a [u8], &'a [u8]), &'a [u8])>;

/// The format key and the key text of a value, and its payload.
fn split_value(value: &[u8]) -> ValueParts<'_> {
    let first = value.iter().position(|byte| *byte == b'\n')?;
    let rest = &value[first + 1..];
    let second = rest.iter().position(|byte| *byte == b'\n')?;
    Some(((&value[..first], &rest[..second]), &rest[second + 1..]))
}

/// The phase name of the database in the timing lines.
pub const DB_PHASE: &str = "the database of the store";

/// The phase name of the wait for the start of a write transaction (one writer at a time).
pub(crate) const DB_WAIT_PHASE: &str = "the database of the store: the start of a write transaction";

/// The phase name of the commits of the write transactions.
pub(crate) const DB_COMMIT_PHASE: &str = "the database of the store: the commits";

/// [R88.6-1] The phase name of the counts of the new work of a command in the timing lines:
/// the bodies from the index and the bodies decoded, the files from the store and the files
/// parsed, the trees written, and the cargo commands run.
pub const WORK_PHASE: &str = semilla_core::timing::WORK_PHASE;

/// [R88.1-1] The entries by content next to the record folders (design 88, F5): the syntax data
/// and the cargo metadata of a tree. The cache folder names the database.
pub trait ContentStore {
    /// The payload of an entry with this format key, or `None`.
    fn content(&self, cache: &Path, kind: Kind, key: &str, format: &str) -> Option<Vec<u8>>;
    /// Writes one entry (one transaction).
    ///
    /// # Errors
    /// Returns the error of the store when the write fails.
    fn put_content(&self, cache: &Path, kind: Kind, key: &str, format: &'static str, payload: Vec<u8>) -> Result<()>;
}

/// The content entries of the database of a cache folder.
pub struct Contents;

impl ContentStore for Contents {
    fn content(&self, cache: &Path, kind: Kind, key: &str, format: &str) -> Option<Vec<u8>> {
        database_for(cache)?.get(kind, key, format, |payload| Some(payload.to_vec()))
    }

    fn put_content(&self, cache: &Path, kind: Kind, key: &str, format: &'static str, payload: Vec<u8>) -> Result<()> {
        match database_for(cache) {
            Some(db) => db.put(&[(kind, key.to_string(), format, payload)]),
            None => Ok(()),
        }
    }
}

/// [R91.1-1] The text of a digest of the stored results of design 91: the first 16 bytes of
/// SHA-256, as hexadecimal.
#[must_use]
pub fn hex_digest(bytes: &[u8]) -> String {
    semilla_host::digest::hex(&semilla_host::digest::digest_bytes(bytes))
}

/// [R91.2-1] The name of the phase of the stored syntax data of one file.
pub const FILE_PHASE: &str = "file-syntax";

/// [R91.2-1] The store of the syntax data of each file in the database of a cache folder. A read
/// is one read transaction; the parts of the parsed files of one load are written in batches of
/// at most [`MOST_WAITING`] bytes, each one write transaction (R93.7-1), and the last batch at
/// [`FileSyntaxDb::finish`].
pub struct FileSyntaxDb {
    db: Arc<Db>,
    puts: std::cell::RefCell<Vec<Put>>,
    /// [R93.7-1] The bytes of the parts that wait for a write.
    waiting: std::cell::Cell<usize>,
    counts: std::cell::Cell<(u64, u64)>,
}

/// [R93.7-1] The most bytes of the parts of the files that wait for a write: a larger batch is
/// one write transaction now, so the memory of a cold load does not hold the parts of each file.
pub const MOST_WAITING: usize = 4 << 20;

impl FileSyntaxDb {
    /// The store of the database of a cache folder, or `None` (no database).
    #[must_use]
    pub fn of(cache: &Path) -> Option<FileSyntaxDb> {
        Some(FileSyntaxDb {
            db: database_for(cache)?,
            puts: std::cell::RefCell::default(),
            waiting: std::cell::Cell::default(),
            counts: std::cell::Cell::default(),
        })
    }

    /// [R91.2-1] The key text of the part of a file: the name of the phase, the digest of the
    /// content of the file, the digest of its context (the path, the module path, the test
    /// state, the folder of the child modules, the edition, and the crate), and the identity of
    /// the Semilla binary (the version of the parser and of the loader).
    #[must_use]
    pub fn key(context: &str, text: &str) -> String {
        format!(
            "{FILE_PHASE} {} {} {}",
            hex_digest(text.as_bytes()),
            hex_digest(context.as_bytes()),
            crate::store::binary_identity()
        )
    }

    /// Writes the parts of the parsed files (one transaction), and gives the count of the files
    /// from the store and of the files parsed.
    pub fn finish(self) -> (u64, u64) {
        let _ = self.db.put(&self.puts.take());
        self.counts.get()
    }
}

impl semilla_syntax::load::FileSyntaxStore for FileSyntaxDb {
    fn get(&self, context: &str, text: &str) -> Option<Vec<u8>> {
        self.db.get(
            Kind::Item,
            &FileSyntaxDb::key(context, text),
            semilla_syntax::stored::FILE_FORMAT,
            |payload| Some(payload.to_vec()),
        )
    }

    fn put(&self, context: &str, text: &str, bytes: Vec<u8>) {
        self.waiting.set(self.waiting.get() + bytes.len());
        self.puts
            .borrow_mut()
            .push((Kind::Item, FileSyntaxDb::key(context, text), semilla_syntax::stored::FILE_FORMAT, bytes));
        if self.waiting.get() > MOST_WAITING {
            self.waiting.set(0);
            let _ = self.db.put(&self.puts.take());
        }
    }

    fn count(&self, from_store: bool) {
        let (stored, parsed) = self.counts.get();
        self.counts.set(if from_store { (stored + 1, parsed) } else { (stored, parsed + 1) });
    }
}

/// The databases of this process, by cache folder (`None`: the database does not open).
static DATABASES: Mutex<Vec<(PathBuf, Option<Arc<Db>>)>> = Mutex::new(Vec::new());

/// Opens the database of the cache folder of a repository, one time in a process. A database
/// that does not open gives one note, and the store works with the files only.
pub fn open_database(cache: &Path) -> Option<Arc<Db>> {
    let mut all = DATABASES.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((_, db)) = all.iter().find(|(dir, _)| dir == cache) {
        return db.clone();
    }
    let db = match Db::open(cache) {
        Ok(db) => {
            let db = Arc::new(db);
            // [R93.2-1] The steady point of the data of the earlier commands runs in a thread of
            // its own, while this command does its other work.
            if std::env::var_os(NO_BACKGROUND_SYNC).is_none() {
                let background = Arc::clone(&db);
                std::thread::spawn(move || background.steady_point());
            }
            Some(db)
        }
        Err(error) => {
            eprintln!(
                "note: Semilla cannot open the database of the store in {} ({error:#}); it reads the record files with no index",
                cache.display()
            );
            None
        }
    };
    all.push((cache.to_path_buf(), db.clone()));
    db
}

/// The database of the cache folder that has the path (the longest cache folder that is a
/// start of the path), or `None`.
pub fn database_for(path: &Path) -> Option<Arc<Db>> {
    let all = DATABASES.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    all.iter()
        .filter(|(dir, _)| path.starts_with(dir))
        .max_by_key(|(dir, _)| dir.as_os_str().len())
        .and_then(|(_, db)| db.clone())
}

#[cfg(test)]
#[path = "db_tests.rs"]
mod tests;
