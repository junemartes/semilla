//! The store of the records of the cache folders (design 86, S4; design 88).
//!
//! Each read and each write of a record folder goes through [`RecordStore`]: the records of
//! the bodies, the unit records, the expansions, and the marks of a folder (`.complete` and the
//! other mark files). The callers do not know the files. [`FileStore`] keeps the record files of
//! the driver in the folders, and the data that Semilla makes from them in one database (design
//! 88): the index of each record file. The entries by content of that database are in
//! [`semilla_repo::db::Contents`].
//!
//! [R86.1-1] The store reads each part of a folder one time in a process: a second read gives
//! the value in memory, with no copy (R86.3-2). The key of a value is the folder and the time
//! of its `.complete` file: a build that makes the folder again gives a new key.

use anyhow::Result;
use semilla_repo::db::{DB_PHASE, Db, FILE_PHASE, Kind, MOST_WAITING, Put, WORK_PHASE, database_for, hex_digest};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

#[path = "recstore_resolve.rs"]
mod resolve;
use resolve::{Resolved, last_line_start, read_from, write_resolved};

/// The key of a folder in memory: the folder and the time of its `.complete` file.
pub(crate) type FolderKey = (PathBuf, std::time::SystemTime);

/// The name of the mark file of a complete folder.
const COMPLETE: &str = ".complete";

/// The read and the write of the record folders.
pub trait RecordStore: Sync {
    /// True if the folder is complete: a build wrote each of its records.
    fn is_complete(&self, folder: &Path) -> bool;
    /// The key of a complete folder, or `None`.
    fn key(&self, folder: &Path) -> Option<FolderKey>;
    /// The body records of a complete folder, in the order of their units.
    ///
    /// # Errors
    /// Returns an error when the store cannot read a record file of the folder.
    fn records(&self, folder: &Path) -> Result<semilla_normal::Records>;
    /// The unit records of a folder (`None`: a file has no unit record).
    fn units(&self, folder: &Path) -> Option<Arc<Vec<semilla_normal::UnitRecord>>>;
    /// The expansions of each unit of a folder (`None`: a file has no expansion list). The
    /// name of the configuration of each unit is empty: the caller sets it.
    fn expansions(&self, folder: &Path) -> Option<Arc<Vec<semilla_verify::expand::ExpansionUnit>>>;
    /// The text of a mark file of a folder (`.failed`, `.no-sandbox`), or `None`.
    fn mark(&self, folder: &Path, name: &str) -> Option<String>;
    /// Writes a mark file of a folder.
    ///
    /// # Errors
    /// Returns an error when the store cannot write the file.
    fn set_mark(&self, folder: &Path, name: &str, text: &str) -> Result<()>;
    /// Removes a folder and each of its values in memory.
    fn remove(&self, folder: &Path);
    /// Makes an empty folder (after `remove`).
    ///
    /// # Errors
    /// Returns an error when the store cannot make the folder.
    fn create(&self, folder: &Path) -> Result<()>;
    /// Copies one record file of a build into a folder.
    ///
    /// # Errors
    /// Returns an error when the store cannot copy the file.
    fn put_file(&self, folder: &Path, name: &str, from: &Path) -> Result<()>;
    /// Marks a folder complete.
    ///
    /// # Errors
    /// Returns an error when the store cannot write the mark file.
    fn complete(&self, folder: &Path) -> Result<()>;
}

/// The most folders in memory: the folders of two steps with four configurations.
const MOST_FOLDERS: usize = 48;

/// The values of the folders in memory, by kind.
#[derive(Default)]
struct Memory {
    records: BTreeMap<FolderKey, semilla_normal::Records>,
    units: BTreeMap<FolderKey, Option<Arc<Vec<semilla_normal::UnitRecord>>>>,
    expansions: BTreeMap<FolderKey, Option<Arc<Vec<semilla_verify::expand::ExpansionUnit>>>>,
}

/// The store in the files of the cache folder, with the values of this process in memory.
#[derive(Default)]
pub struct FileStore {
    memory: Mutex<Memory>,
}

/// The store of this process.
pub fn store() -> &'static FileStore {
    static STORE: std::sync::OnceLock<FileStore> = std::sync::OnceLock::new();
    STORE.get_or_init(FileStore::default)
}

/// The phase name of the reads of the store in the timing lines.
pub const READ_PHASE: &str = "read the records of a cache folder";

impl FileStore {
    fn memory(&self) -> std::sync::MutexGuard<'_, Memory> {
        self.memory.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The value of a folder in memory, or a new read that goes into memory. With no key (the
    /// folder is not complete), each call reads again.
    fn cached<T: Clone>(&self, folder: &Path, map: fn(&mut Memory) -> &mut BTreeMap<FolderKey, T>, read: impl FnOnce() -> T) -> T {
        let key = self.key(folder);
        if let Some(key) = &key
            && let Some(known) = map(&mut self.memory()).get(key)
        {
            return known.clone();
        }
        let value = read();
        if let Some(key) = key {
            let mut memory = self.memory();
            let entries = map(&mut memory);
            if entries.len() >= MOST_FOLDERS {
                entries.clear();
            }
            entries.insert(key, value.clone());
        }
        value
    }

    /// The count of the folders with records in memory (for a test).
    #[cfg(test)]
    pub(crate) fn in_memory(&self, folder: &Path) -> usize {
        self.memory().records.keys().filter(|(path, _)| path == folder).count()
    }
}

impl RecordStore for FileStore {
    fn is_complete(&self, folder: &Path) -> bool {
        folder.join(COMPLETE).exists()
    }

    fn key(&self, folder: &Path) -> Option<FolderKey> {
        std::fs::metadata(folder.join(COMPLETE))
            .and_then(|file| file.modified())
            .ok()
            .map(|time| (folder.to_path_buf(), time))
    }

    fn records(&self, folder: &Path) -> Result<semilla_normal::Records> {
        // An error is not kept: the next read tries again.
        let key = self.key(folder);
        if let Some(known) = key.as_ref().and_then(|key| self.memory().records.get(key).cloned()) {
            return Ok(known);
        }
        let started = std::time::Instant::now();
        let records = match database_for(folder) {
            Some(db) => read_indexed(&db, folder, key.as_ref()),
            None => semilla_normal::read_records(folder),
        }
        .map(semilla_normal::Records::from);
        semilla_core::timing::add(READ_PHASE, started);
        if let Ok(records) = &records {
            semilla_core::timing::count(READ_PHASE, "records parsed", records.len() as u64);
        }
        if let (Some(key), Ok(records)) = (key, &records) {
            let mut memory = self.memory();
            if memory.records.len() >= MOST_FOLDERS {
                memory.records.clear();
            }
            memory.records.insert(key, records.clone());
        }
        records
    }

    fn units(&self, folder: &Path) -> Option<Arc<Vec<semilla_normal::UnitRecord>>> {
        self.cached(
            folder,
            |memory| &mut memory.units,
            || {
                semilla_core::timing::phase("read the unit records of a cache folder", || {
                    semilla_normal::read_units(folder).map(Arc::new)
                })
            },
        )
    }

    fn expansions(&self, folder: &Path) -> Option<Arc<Vec<semilla_verify::expand::ExpansionUnit>>> {
        self.cached(
            folder,
            |memory| &mut memory.expansions,
            || semilla_core::timing::phase(EXPANSIONS_PHASE, || read_expansions(folder).map(Arc::new)),
        )
    }

    fn mark(&self, folder: &Path, name: &str) -> Option<String> {
        std::fs::read_to_string(folder.join(name)).ok()
    }

    fn set_mark(&self, folder: &Path, name: &str, text: &str) -> Result<()> {
        std::fs::write(folder.join(name), text)?;
        Ok(())
    }

    fn remove(&self, folder: &Path) {
        // [R89.4-1] The entries of the files of the folder go in one transaction, before the
        // files: no entry stays with no folder.
        if let Some(db) = database_for(folder) {
            let prefix = folder_prefix(&db, folder);
            let _ = db.remove_where(Kind::Index, |key| key.starts_with(&prefix));
        }
        let mut memory = self.memory();
        memory.records.retain(|(path, _), _| path != folder);
        memory.units.retain(|(path, _), _| path != folder);
        memory.expansions.retain(|(path, _), _| path != folder);
        drop(memory);
        let _ = std::fs::remove_dir_all(folder);
    }

    fn create(&self, folder: &Path) -> Result<()> {
        std::fs::create_dir_all(folder)?;
        Ok(())
    }

    fn put_file(&self, folder: &Path, name: &str, from: &Path) -> Result<()> {
        std::fs::copy(from, folder.join(name))?;
        Ok(())
    }

    fn complete(&self, folder: &Path) -> Result<()> {
        std::fs::write(folder.join(COMPLETE), "")?;
        // [R88.2-2] The index of each record file of the build, one time, when the build
        // completes. A store with no database reads the files.
        if let (Some(db), Some(key)) = (database_for(folder), self.key(folder)) {
            semilla_core::timing::phase(INDEX_PHASE, || index_folder(&db, folder, &key));
        }
        Ok(())
    }
}

/// The phase name of the index of a record folder in the timing lines.
pub(crate) const INDEX_PHASE: &str = "the index of a record folder";

/// [R89.4-1] The key texts of the index entries of the files of a folder start with this text.
fn folder_prefix(db: &Db, folder: &Path) -> String {
    let rel = folder.strip_prefix(&db.cache).unwrap_or(folder);
    format!("index {}/", rel.display())
}

/// [R91.4-1] The inputs that the stored steps can use: the pair of trees of each stored step
/// (`OLD:NEW`), and the digest of the content of each Rust file of the trees of the stored
/// steps.
#[derive(Clone, Debug, Default)]
pub struct Live {
    /// The pair of trees of each stored step, as `OLD:NEW`.
    pub pairs: std::collections::BTreeSet<String>,
    /// The digest of the content of each Rust file of the trees of the stored steps.
    pub texts: std::collections::BTreeSet<String>,
    /// [R93.4-1] The keys of the body records of the records folders of the trees of the stored
    /// steps (the pointer lists, [`BODIES_FILE`]).
    pub bodies: std::collections::BTreeSet<String>,
}

/// [R89.4-2] `semilla cache --clean`: removes each entry of the database that no folder of the
/// cache can use: the index of a record file that is not there, and an entry of a tree (the
/// syntax data, the opaque inputs) of another Semilla binary (its key has the identity of the
/// binary that made it). [R91.4-1] It also removes each stored result of a pair of trees that
/// no stored step has (a construction of the opaque inputs), and the syntax data of each file
/// whose content no file of a tree of a stored step has. The result is the count of the
/// removed entries.
///
/// # Errors
/// Returns an error when the database does not remove the entries of a kind.
pub fn clean_database(cache: &Path, live: &Live) -> Result<usize> {
    // [R99.8-1] The new body records of this process are in the store before the clean.
    join_body_writes();
    let Some(db) = database_for(cache) else { return Ok(0) };
    let root = db.cache.clone();
    let mut count = db.remove_where(Kind::Index, |key| key.strip_prefix("index ").is_none_or(|rel| !root.join(rel).is_file()))?;
    let identity = semilla_repo::store::binary_identity();
    count += db.remove_where(Kind::Syntax, |key| !key.ends_with(&format!(" {identity}")))?;
    count += db.remove_where(Kind::Opaque, |key| !keeps(key, &identity, live))?;
    count += db.remove_where(Kind::Item, |key| !keeps(key, &identity, live))?;
    // [R93.4-1] The stored step results of a pair of trees that no stored step has, and each
    // body record that no records folder of a tree of a stored step uses.
    count += db.remove_where(Kind::Step, |key| !keeps(key, &identity, live))?;
    count += db.remove_where(Kind::Body, |key| {
        !key.strip_prefix(BODY_PHASE)
            .and_then(|rest| rest.strip_prefix(' '))
            .is_some_and(|body| live.bodies.contains(body))
    })?;
    Ok(count)
}

/// [R89.4-2, R91.4-1] True if the clean keeps an entry of a stored result: the entry is of this
/// binary, and a stored step can use it. A key of another form is not kept.
fn keeps(key: &str, identity: &str, live: &Live) -> bool {
    let words: Vec<&str> = key.split(' ').collect();
    match words.as_slice() {
        // `opaque DIGEST BINARY OLD:NEW SLOT` (R89.1-1 with the pair of R91.4-1).
        // `file-syntax TEXT CONTEXT BINARY` (R91.2-1).
        [FILE_PHASE, text, _, binary] => *binary == identity && live.texts.contains(*text),
        // `step OLD:NEW DIGEST BINARY` (R93.1-1). `macros DIGEST BINARY OLD:NEW` (R127-7).
        ["opaque", _, binary, pair, _] | ["macros", _, binary, pair] | [STEP_PHASE, pair, _, binary] => {
            *binary == identity && live.pairs.contains(*pair)
        }
        _ => false,
    }
}

/// [R88.6-1] Adds the counts of the new work since the last timing lines: each of the six counts
/// has a value, also 0.
pub fn count_work() {
    use std::sync::atomic::Ordering::Relaxed;
    let decoded = semilla_core::timing::total(READ_PHASE).counts.get("records parsed").copied().unwrap_or(0);
    semilla_core::timing::count(WORK_PHASE, "bodies from the index", semilla_normal::FROM_INDEX.swap(0, Relaxed));
    semilla_core::timing::count(WORK_PHASE, "bodies decoded", decoded);
    semilla_core::timing::count(WORK_PHASE, "files from the store", 0);
    semilla_core::timing::count(WORK_PHASE, "files parsed", 0);
    semilla_core::timing::count(WORK_PHASE, "trees written", 0);
    semilla_core::timing::count(WORK_PHASE, "cargo commands run", semilla_host::cargo::CARGO_RUNS.swap(0, Relaxed));
    // [R89.5-1] The counts of each stored kind of design 89: from the store, and computed.
    for name in [semilla_verify::OPAQUE_FROM_STORE, semilla_verify::OPAQUE_COMPUTED] {
        semilla_core::timing::count(WORK_PHASE, name, 0);
    }
}

/// [R89.1-1] The format key of a stored construction of the opaque inputs: the JSON list of the
/// queries of the rule of the build configuration with their answers, a line end, and the JSON
/// form of the construction.
pub(crate) const OPAQUE_FORMAT: &str = "semilla-opaque-1";

/// [R127-7] The format key of a stored outcome of the compare of the expanded code: its JSON form.
pub(crate) const MACROS_FORMAT: &str = "semilla-macros-1";

/// [R89.1-1] The store of the phase results of the verifier in the database of a cache folder.
pub struct PhaseDb {
    db: Arc<Db>,
    /// [R91.4-1] The pair of trees of the step (`OLD:NEW`).
    pair: String,
}

impl PhaseDb {
    /// The store of the database of a cache folder for the check of a step with these trees, or
    /// `None` (no database).
    #[must_use]
    pub fn of(cache: &Path, before: &str, after: &str) -> Option<Arc<PhaseDb>> {
        let db = database_for(cache)?;
        Some(Arc::new(PhaseDb {
            db,
            pair: format!("{before}:{after}"),
        }))
    }

    fn kind(kind: semilla_verify::PhaseKind) -> (Kind, &'static str, &'static str) {
        match kind {
            semilla_verify::PhaseKind::Opaque => (Kind::Opaque, "opaque", OPAQUE_FORMAT),
            semilla_verify::PhaseKind::Macros => (Kind::Item, "macros", MACROS_FORMAT),
        }
    }
}

impl semilla_verify::PhaseStore for PhaseDb {
    /// The key text: the name of the kind, the digest of the inputs (each with its length), the
    /// identity of the Semilla binary (the code of the phase), and [R91.4-1] the pair of trees of
    /// the step (the clean removes the entries of a pair that no stored step has).
    fn key(&self, kind: semilla_verify::PhaseKind, inputs: &[&[u8]]) -> String {
        let mut all = Vec::with_capacity(inputs.iter().map(|input| input.len() + 8).sum());
        for input in inputs {
            all.extend_from_slice(&(input.len() as u64).to_le_bytes());
            all.extend_from_slice(input);
        }
        let digest: String = semilla_host::digest::hex(&semilla_host::digest::digest_bytes(&all));
        format!(
            "{} {digest} {} {}",
            PhaseDb::kind(kind).1,
            semilla_repo::store::binary_identity(),
            self.pair
        )
    }

    fn get(&self, kind: semilla_verify::PhaseKind, key: &str) -> Option<Vec<u8>> {
        let (kind, _, format) = PhaseDb::kind(kind);
        self.db.get(kind, key, format, |payload| Some(payload.to_vec()))
    }

    fn put(&self, kind: semilla_verify::PhaseKind, key: &str, payload: Vec<u8>) {
        let (kind, _, format) = PhaseDb::kind(kind);
        let _ = self.db.put(&[(kind, key.to_string(), format, payload)]);
    }
}

/// [R93.1-1] The name of the kind of a stored step result in its key text.
pub(crate) const STEP_PHASE: &str = "step";

/// [R93.1-1] The format key of a stored step result: the JSON of the stored form (the result of
/// the check, the configurations of the step, and the records folders that the check read).
pub(crate) const STEP_FORMAT: &str = "semilla-step-2";

/// [R93.1-1] The key text of a stored step result: the pair of trees of the step (for the
/// clean), the digest of each other input of the check, and the identity of the Semilla binary.
pub(crate) fn step_key(before: &str, after: &str, inputs: &str) -> String {
    format!(
        "{STEP_PHASE} {before}:{after} {} {}",
        hex_digest(inputs.as_bytes()),
        semilla_repo::store::binary_identity()
    )
}

/// [R93.3-1] The name of the kind of a body record in its key text: `body KEY`. The key of the
/// driver has each input of the record, also the driver and the tool chain (design 93.3).
pub(crate) const BODY_PHASE: &str = "body";

/// [R93.3-1] The format key of a body record. [R99.8-1] The payload is the item list of the
/// places of the record (`relocate::Used`, one JSON line), then the JSON line of the record.
pub(crate) const BODY_FORMAT: &str = "semilla-body-2";

/// [R93.4-1] The mark of a records folder with the keys of its body records (its pointer list),
/// one key for each line.
pub const BODIES_FILE: &str = ".bodies";

/// [R93.6-1] The phase name of the body records of the store in the timing lines.
pub(crate) const BODY_STORE_PHASE: &str = "the body records of the store (design 93)";

/// [R93.3-1] The keys of the body records of the store: the file of the known keys of a build.
pub(crate) fn known_bodies(db: &Db) -> String {
    join_body_writes();
    let mut text = String::new();
    for key in db.key_texts(Kind::Body) {
        if let Some(body) = key.strip_prefix(BODY_PHASE).and_then(|rest| rest.strip_prefix(' ')) {
            text.push_str(body);
            text.push('\n');
        }
    }
    text
}

/// [R93.3-1] An error of a record file of a build with the keys on: a pointer line whose record
/// the store does not have. The build runs again with no keys.
#[derive(Debug)]
pub(crate) struct MissingBody(pub(crate) String);

impl std::fmt::Display for MissingBody {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "the store has no body record with the key {}", self.0)
    }
}

impl std::error::Error for MissingBody {}

/// [R93.3-1] Makes a record file of a build with the keys on into a full record file: each
/// pointer line gets the stored record of its key, and the last line (the keys) goes. Each new
/// record with a key goes into the store, in one write transaction. The keys of the lines of
/// the file go to `keys` (the pointer list of the file). A file with no keys line (a fresh
/// unit, or a build with no keys) does not change.
pub(crate) fn resolve_bodies(db: &Arc<Db>, file: &Path, keys: &Path) -> Result<()> {
    // [R93.7-1] A stream of the lines: the file is read two times (the place of the last line,
    // then each line), and no text of the whole file is in memory.
    let (last_seen, count) = last_line_start(file)?;
    let tail = read_from(file, last_seen)?;
    let Ok(serde_json::Value::Object(tail)) = serde_json::from_str::<serde_json::Value>(tail.trim_end()) else {
        return Ok(());
    };
    let Some(serde_json::Value::Array(list)) = tail.get(KEYS_MEMBER) else {
        return Ok(());
    };
    let list: Vec<Option<String>> = list.iter().map(|key| key.as_str().map(str::to_string)).collect();
    // [R99.8-1] The table of the items of the unit (design 99.8): a stored record moves by the
    // start of each item in this tree, and a new record goes into the store with its items.
    let table = semilla_normal::anchors::Table::new(
        tail.get(ANCHORS_MEMBER)
            .and_then(|found| serde_json::from_value::<Vec<semilla_normal::anchors::FileAnchors>>(found.clone()).ok())
            .unwrap_or_default(),
    );
    drop(tail);
    // The first line is the unit record; each other line but the last is a body line.
    if count != list.len() + 2 {
        anyhow::bail!("the keys line of {} does not have one key for each body line", file.display());
    }
    let temporary = file.with_extension("resolve");
    let Resolved {
        fresh,
        from_store,
        new,
        written,
        moved,
    } = write_resolved(db, file, &temporary, &list, &table, count)?;
    std::fs::rename(&temporary, file)?;
    if let Some(parent) = keys.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(
        keys,
        list.iter().fold(String::new(), |mut out, key| {
            let _ = writeln!(out, "{}", key.as_deref().unwrap_or("-"));
            out
        }),
    )?;
    store_fresh(db, table, fresh);
    semilla_core::timing::count(BODY_STORE_PHASE, "records from the store", from_store);
    semilla_core::timing::count(BODY_STORE_PHASE, "stored records moved to new places", moved);
    semilla_core::timing::count(BODY_STORE_PHASE, "records written", new);
    semilla_core::timing::count(BODY_STORE_PHASE, "bytes written", written);
    Ok(())
}

/// [R99.8-1] Writes the new records of a record file into the store: the payload is the item list
/// of the places of a record (`relocate::Used`), then the record; a record with no item list
/// does not go into the store. [R93.7-1] A batch of 4 MB is one write transaction. [R96.9-2,
/// R127-10] In a command, the work goes to the writer thread (the end of the command waits for
/// it): the unit task does not wait for the walk of each new record. A key that is not in the
/// store yet is not in the file of the known keys of a later build, so that build prints its
/// record.
fn store_fresh(db: &Arc<Db>, table: semilla_normal::anchors::Table, fresh: Vec<(String, String)>) {
    if fresh.is_empty() {
        return;
    }
    if !ASYNC_WRITES.load(std::sync::atomic::Ordering::SeqCst) {
        write_fresh(db, &table, fresh);
        return;
    }
    send_write(WriteWork::Bodies(db.clone(), table, fresh));
}

/// [R99.8-1] The write of the new records of a record file (see [`store_fresh`]).
fn write_fresh(db: &Db, table: &semilla_normal::anchors::Table, fresh: Vec<(String, String)>) {
    let mut puts: Vec<Put> = Vec::new();
    let mut waiting = 0usize;
    for (key, text) in fresh {
        let Some(used) = crate::relocate::used(&text, table) else { continue };
        let Ok(head) = serde_json::to_string(&used) else { continue };
        let mut payload = head.into_bytes();
        payload.push(b'\n');
        payload.extend_from_slice(text.as_bytes());
        waiting += payload.len();
        puts.push((Kind::Body, format!("{BODY_PHASE} {key}"), BODY_FORMAT, payload));
        if waiting > MOST_WAITING {
            let _ = db.put(&std::mem::take(&mut puts));
            waiting = 0;
        }
    }
    let _ = db.put(&puts);
}

/// [R127-10] One write of the store on the writer thread, or the wait for the writes before it.
enum WriteWork {
    /// The new body records of a record file (see [`store_fresh`]).
    Bodies(Arc<Db>, semilla_normal::anchors::Table, Vec<(String, String)>),
    /// The writer thread answers when each write before it is done.
    Done(std::sync::mpsc::Sender<()>),
}

/// [R127-10] The writer thread of the new body records: libmdbx has one write transaction at a
/// time, so one thread does these writes of a command in order. A thread for each write waited for the
/// write transaction of the others: the time of the store in the timing lines was mostly that
/// wait, and it changed with the count of the threads that waited at the same time.
static WRITER: std::sync::OnceLock<std::sync::mpsc::Sender<WriteWork>> = std::sync::OnceLock::new();

/// [R127-10] Gives a write to the writer thread (the first write starts the thread).
fn send_write(work: WriteWork) {
    let writer = WRITER.get_or_init(|| {
        let (sender, receiver) = std::sync::mpsc::channel::<WriteWork>();
        std::thread::spawn(move || run_writes(&receiver));
        sender
    });
    let _ = writer.send(work);
}

/// [R127-10] The loop of the writer thread: each write in the order of the channel.
fn run_writes(receiver: &std::sync::mpsc::Receiver<WriteWork>) {
    semilla_core::timing::count(DB_PHASE, "writer threads", 1);
    for work in receiver {
        match work {
            WriteWork::Bodies(db, table, fresh) => {
                let _span = semilla_core::tasks::span("the write of the new body records");
                write_fresh(&db, &table, fresh);
            }
            WriteWork::Done(answer) => {
                let _ = answer.send(());
            }
        }
    }
}

/// [R99.8-1, R127-10] Waits for each write of the writer thread: the file of the known keys of a
/// build then has each record of the builds before it, and the end of a command has each write.
pub(crate) fn join_body_writes() {
    let Some(writer) = WRITER.get() else { return };
    let (answer, done) = std::sync::mpsc::channel();
    if writer.send(WriteWork::Done(answer)).is_ok() {
        let _ = done.recv();
    }
}

/// [R93.3-1] The member of a pointer line of the driver.
const POINTER_MEMBER: &str = "semilla-body";

/// [R93.3-1] The member of the keys line of the driver.
const KEYS_MEMBER: &str = "semilla-keys";

/// [R99.8-1] The member of the keys line of the driver with the table of the items of the unit.
const ANCHORS_MEMBER: &str = "semilla-anchors";

// ----- the task of a unit at its message (design 96) -----

/// [R96.2-1] The size and the time (nanoseconds) of a file: a change of the file changes them.
fn plain_state(file: &Path) -> Option<[u64; 2]> {
    let meta = std::fs::metadata(file).ok()?;
    let time = semilla_repo::num::time_u64(meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos());
    Some([meta.len(), time])
}

/// [R96.2-1] The results of the unit tasks of this process, by the path of the record file in
/// the records folder of the build: the state of the file after the task, and its index (`None`:
/// the lines do not have the plain form).
type UnitDone = BTreeMap<PathBuf, ([u64; 2], Option<semilla_normal::index::UnitIndex>)>;
static UNIT_DONE: Mutex<UnitDone> = Mutex::new(BTreeMap::new());

/// [R96.2-1] The indexes of the copies of the record files in a cache folder that is not
/// complete yet: the size of the copy and its index. `complete` takes them.
type CopyIndex = BTreeMap<PathBuf, (u64, Option<semilla_normal::index::UnitIndex>)>;
static COPY_INDEX: Mutex<CopyIndex> = Mutex::new(BTreeMap::new());

/// [R96.2-1] The phase name of the unit tasks in the timing lines.
pub(crate) const UNIT_PHASE: &str = "the tasks of the units at their messages (design 96)";

/// [R96.2-1] The task of one unit at the message of cargo: the pointer lines of its record file
/// get their records (R93.3-1), then the index of the file. The build of the other units runs
/// at the same time. The task reads the file only after the message of its unit (the caller
/// gives only the files of [`semilla_normal::cargo::message_units`]).
pub(crate) fn unit_task(db: &Arc<Db>, file: &Path, keys: &Path) -> Result<()> {
    let started = std::time::Instant::now();
    resolve_bodies(db, file, keys)?;
    // [R99.5-2] The index of the file is a stream (design 99): one line is in memory at a time,
    // and the task keeps no record. A file that changes while the task reads it gets no result:
    // the end of the build makes its index again.
    let Some(state) = plain_state(file) else { return Ok(()) };
    let index = semilla_normal::index::build_stream(std::io::BufReader::new(std::fs::File::open(file)?));
    if plain_state(file) != Some(state) {
        return Ok(());
    }
    UNIT_DONE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(file.to_path_buf(), (state, index));
    semilla_core::timing::add(UNIT_PHASE, started);
    semilla_core::timing::count(UNIT_PHASE, "units done during the build", 1);
    Ok(())
}

/// [R96.2-1] True if a unit task resolved the file and the file did not change after the task.
pub(crate) fn resolved_by_task(file: &Path) -> bool {
    let done = UNIT_DONE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    done.get(file).is_some_and(|(state, _)| plain_state(file).as_ref() == Some(state))
}

/// [R96.2-1] Forgets the unit tasks of the files of a records folder (a new build of the folder
/// starts).
pub(crate) fn forget_unit_tasks(folder: &Path) {
    UNIT_DONE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .retain(|file, _| !file.starts_with(folder));
}

/// [R96.2-1] The copy `to` of the record file `from` is in a cache folder: if a unit task made
/// the index of `from`, and `from` did not change after the task, the index is the index of
/// the copy (the copy has the same bytes).
pub(crate) fn index_for_copy(from: &Path, to: &Path) {
    let found = UNIT_DONE.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(from);
    let Some((state, index)) = found else { return };
    if plain_state(from) != Some(state) {
        return;
    }
    COPY_INDEX
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(to.to_path_buf(), (state[0], index));
}

/// [R96.2-1] The index of a unit task for a file of a cache folder, if the file has the size of
/// the bytes of the task. `None`: no such index (the caller makes the index).
// The doc comment gives the meaning of each of the three states.
#[allow(clippy::option_option)]
fn take_copy_index(file: &Path, size: u64) -> Option<Option<semilla_normal::index::UnitIndex>> {
    let (known, index) = COPY_INDEX.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(file)?;
    (known == size).then_some(index)
}

/// The data that says if an index is the index of a record file now: the size and the time of
/// the file, and the time of the `.complete` file of its folder (in nanoseconds).
fn file_state(file: &Path, complete: std::time::SystemTime) -> Option<[u64; 3]> {
    let meta = std::fs::metadata(file).ok()?;
    let nanos = |time: std::time::SystemTime| {
        time.duration_since(std::time::UNIX_EPOCH)
            .ok()
            .map(|since| semilla_repo::num::time_u64(since.as_nanos()))
    };
    Some([meta.len(), nanos(meta.modified().ok()?)?, nanos(complete)?])
}

/// [R88.2-2] The key text of the index of a record file: the folder (from the cache folder: the
/// folder set, the tree, the level, the configuration, and the tool settings) and the file name
/// (the unit).
fn index_key(db: &Db, file: &Path) -> String {
    let rel = file.strip_prefix(&db.cache).unwrap_or(file);
    format!("index {}", rel.display())
}

/// The payload of a stored index: the state of the file, then the encoded index.
fn index_payload(state: [u64; 3], index: &semilla_normal::index::UnitIndex) -> Vec<u8> {
    let mut out = Vec::new();
    for number in state {
        out.extend_from_slice(&number.to_le_bytes());
    }
    out.extend(semilla_normal::index::encode(index));
    out
}

/// The record files of a folder, in the order of their units.
fn record_files(folder: &Path) -> Result<Vec<PathBuf>> {
    use anyhow::Context as _;
    Ok(semilla_normal::unit_order(
        std::fs::read_dir(folder)
            .with_context(|| format!("cannot read {}", folder.display()))?
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .filter(|path| path.extension().is_some_and(|extension| extension == "jsonl"))
            .collect(),
    ))
}

/// Builds and writes the index of each record file of a complete folder, in one transaction.
/// [R96.2-1] The index that a unit task made for the bytes of the file is the index of the file.
fn index_folder(db: &Arc<Db>, folder: &Path, key: &FolderKey) {
    let Ok(files) = record_files(folder) else { return };
    let mut puts = Vec::new();
    for file in files {
        let Some(state) = file_state(&file, key.1) else { continue };
        let index = match take_copy_index(&file, state[0]) {
            Some(made) => made,
            // [R99.5-2] The index of a file as a stream.
            None => match std::fs::File::open(&file) {
                Ok(handle) => semilla_normal::index::build_stream(std::io::BufReader::new(handle)),
                Err(_) => continue,
            },
        };
        if let Some(index) = index {
            puts.push((
                Kind::Index,
                index_key(db, &file),
                semilla_normal::index::FORMAT,
                index_payload(state, &index),
            ));
            INDEXED
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .insert(file.clone(), (state, Arc::new(index)));
        }
    }
    semilla_core::timing::count(INDEX_PHASE, "units indexed", puts.len() as u64);
    // [R96.9-2] The write of the index goes to a thread of its own: this process reads the
    // index from memory, and the end of the command waits for the write (`join_writes`).
    if !ASYNC_WRITES.load(std::sync::atomic::Ordering::SeqCst) {
        let _ = db.put(&puts);
        return;
    }
    let db = db.clone();
    let write = std::thread::spawn(move || {
        let _span = semilla_core::tasks::span("the write of the index of a record folder");
        let _ = db.put(&puts);
    });
    WRITES.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(write);
}

/// [R96.9-2] True if the writes of the index run in their own threads: the command turns it on
/// (it waits for the writes at its end). A test of the store writes at once.
static ASYNC_WRITES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// [R96.9-2] Turns on the writes in their own threads (for a command that calls `join_writes`).
pub fn async_writes() {
    ASYNC_WRITES.store(true, std::sync::atomic::Ordering::SeqCst);
}

/// The index of each file with its state.
type IndexMemo = Mutex<BTreeMap<PathBuf, ([u64; 3], Arc<semilla_normal::index::UnitIndex>)>>;

/// [R96.9-2] The index of each record file of a folder that this process completed, by the
/// file: the state of the file (as in the database) and the index.
static INDEXED: IndexMemo = Mutex::new(BTreeMap::new());

/// [R96.9-2] The writes of the index that run in their own threads.
static WRITES: Mutex<Vec<std::thread::JoinHandle<()>>> = Mutex::new(Vec::new());

/// [R96.9-2, R127-10] Waits for each write of the writer thread and for each write of the index.
/// The end of each command calls it.
pub fn join_writes() {
    join_body_writes();
    let writes = std::mem::take(&mut *WRITES.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
    for write in writes {
        let _ = write.join();
    }
}

/// [R88.2-1] The records of a complete folder through the index of each record file: the index
/// from the database if it is the index of the file now, else a new index that goes into the
/// database. A file whose lines do not have the plain form takes the full parse, with its
/// errors. The result is the result of `semilla_normal::read_records`.
fn read_indexed(db: &Arc<Db>, folder: &Path, key: Option<&FolderKey>) -> Result<Vec<semilla_normal::BodyRecord>> {
    let files = record_files(folder)?;
    // [R88.2-1] The files decode in parallel; the records join in the order of the files, so
    // the result does not depend on the threads. [R99.5-1] Each file is a job of the pool of the
    // tasks (the CPU share of R96.5-1).
    let jobs: Vec<_> = files
        .iter()
        .map(|file| {
            let (db, file, key) = (db.clone(), file.clone(), key.cloned());
            move || read_unit(&db, &file, key.as_ref())
        })
        .collect();
    let results: Vec<(usize, Result<UnitRead>)> = semilla_core::tasks::run_all(jobs)
        .into_iter()
        .map(|done| done.unwrap_or_else(|_| Err(anyhow::anyhow!("a read of a record file stopped"))))
        .enumerate()
        .collect();
    let mut records = Vec::new();
    let mut puts = Vec::new();
    let (mut from_index, mut indexed, mut full) = (0u64, 0u64, 0u64);
    for (_, read) in results {
        let read = read?;
        match &read.put {
            None if read.full => full += 1,
            None if read.from_index => from_index += 1,
            Some(_) | None => indexed += 1,
        }
        puts.extend(read.put);
        let mut found = read.records;
        records.append(&mut found);
    }
    semilla_core::timing::count(READ_PHASE, "units from the index", from_index);
    semilla_core::timing::count(READ_PHASE, "units indexed now", indexed);
    if full > 0 {
        semilla_core::timing::count(READ_PHASE, "units with the full parse", full);
    }
    let _ = db.put(&puts);
    Ok(records)
}

/// The read of one record file.
struct UnitRead {
    records: Vec<semilla_normal::BodyRecord>,
    /// The new index of the file, for the database.
    put: Option<Put>,
    from_index: bool,
    /// True if the file took the full parse.
    full: bool,
}

/// The records of one record file: from its index in the database, else from a new index, else
/// from the full parse.
fn read_unit(db: &Db, file: &Path, key: Option<&FolderKey>) -> Result<UnitRead> {
    use anyhow::Context as _;
    let state = key.and_then(|key| file_state(file, key.1));
    let handle = || {
        std::fs::File::open(file)
            .map(Arc::new)
            .with_context(|| format!("cannot read {}", file.display()))
    };
    // [R96.9-2] The index that this process made when the folder completed, if the file has
    // the same state. The read takes it (the memory of the store keeps the records of the
    // folder), so the index is not in memory for the rest of the command.
    let made = state.and_then(|state| {
        let mut indexed = INDEXED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let (known, _) = indexed.get(file)?;
        (*known == state).then(|| indexed.remove(file)).flatten().map(|(_, index)| index)
    });
    if let Some(index) = made
        && let Some(records) = semilla_normal::index::records(&index, Some(&handle()?))
    {
        return Ok(UnitRead {
            records,
            put: None,
            from_index: true,
            full: false,
        });
    }
    let stored = state.and_then(|state| {
        db.get(Kind::Index, &index_key(db, file), semilla_normal::index::FORMAT, |payload| {
            let (head, rest) = payload.split_at_checked(24)?;
            let known: Vec<u64> = head
                .chunks(8)
                .map(|chunk| u64::from_le_bytes(chunk.try_into().unwrap_or_default()))
                .collect();
            (known == state).then(|| semilla_normal::index::decode(rest)).flatten()
        })
    });
    if let Some(index) = stored
        && let Some(records) = semilla_normal::index::records(&index, Some(&handle()?))
    {
        return Ok(UnitRead {
            records,
            put: None,
            from_index: true,
            full: false,
        });
    }
    let bytes = std::fs::read(file).with_context(|| format!("cannot read {}", file.display()))?;
    if let Some((index, records)) = semilla_normal::index::build(&bytes, Some(&handle()?)) {
        let put = state.map(|state| {
            (
                Kind::Index,
                index_key(db, file),
                semilla_normal::index::FORMAT,
                index_payload(state, &index),
            )
        });
        return Ok(UnitRead {
            records,
            put,
            from_index: false,
            full: false,
        });
    }
    let text = String::from_utf8(bytes).with_context(|| format!("cannot read {}", file.display()))?;
    let unit = semilla_normal::unit_settings(&text);
    let mut records = semilla_normal::parse_records(&text).with_context(|| format!("in {}", file.display()))?;
    for record in &mut records {
        record.unit.clone_from(&unit);
    }
    Ok(UnitRead {
        records,
        put: None,
        from_index: false,
        full: true,
    })
}

/// The phase name of the read of the expansions in the timing lines.
pub(crate) const EXPANSIONS_PHASE: &str = "read the expansions of a cache folder";

/// [R86.3-4] The expansions of a folder, parsed into the typed data with no generic JSON value.
/// A line that the typed parse does not accept (a record of an earlier driver) takes the path
/// of `semilla_normal::read_expansions`: a value that the typed data does not accept is then
/// left out, as before. So the two paths give the same result.
pub(crate) fn read_expansions(folder: &Path) -> Option<Vec<semilla_verify::expand::ExpansionUnit>> {
    use std::io::BufRead as _;
    #[derive(serde::Deserialize)]
    struct Unit {
        #[serde(default)]
        target: String,
        #[serde(default)]
        package: String,
        #[serde(default)]
        root: String,
        #[serde(default)]
        cfg: Vec<String>,
        expansions: Option<Vec<semilla_verify::expand::Expansion>>,
        #[serde(default)]
        names: Option<semilla_core::namerec::Record>,
    }
    #[derive(serde::Deserialize)]
    struct Line {
        unit: Unit,
    }
    let entries = std::fs::read_dir(folder).ok()?;
    let files = semilla_normal::unit_order(
        entries
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .filter(|path| path.extension().is_some_and(|extension| extension == "jsonl"))
            .collect(),
    );
    let mut out = Vec::new();
    for file in files {
        let reader = std::io::BufReader::new(std::fs::File::open(&file).ok()?);
        let line = reader.lines().next()?.ok()?;
        if !line.starts_with(semilla_normal::UNIT_LINE) {
            return None;
        }
        let Ok(line) = serde_json::from_str::<Line>(&line) else {
            semilla_core::timing::count(EXPANSIONS_PHASE, "folders with the generic parse", 1);
            return generic_expansions(folder);
        };
        let unit = line.unit;
        out.push(semilla_verify::expand::ExpansionUnit {
            config: String::new(),
            target: unit.target,
            package: unit.package,
            root: unit.root,
            cfg: unit.cfg,
            list: unit.expansions?,
            names: unit.names.map(Arc::new),
            front: front_record(&file),
            macros: macros_index(&file),
            doc_tests: doc_test_record(&file),
        });
    }
    Some(out)
}

/// [R112.2-1] The front end record of the unit of a record file, or `None`.
pub(crate) fn front_record(file: &Path) -> Option<Arc<semilla_core::front::Record>> {
    let name = file.file_name()?.to_string_lossy();
    let text = std::fs::read_to_string(file.with_file_name(semilla_normal::front_file(&name))).ok()?;
    semilla_core::front::Record::parse(&text).map(Arc::new)
}

/// [R123-12] The doc test record of rustdoc for the unit of a record file, or `None`.
pub(crate) fn doc_test_record(file: &Path) -> Option<Arc<semilla_core::doctests::Record>> {
    let name = file.file_name()?.to_string_lossy();
    let text = std::fs::read_to_string(file.with_file_name(semilla_normal::doctests_file(&name))).ok()?;
    semilla_core::doctests::Record::parse(&text).map(Arc::new)
}

/// [R112.2-9] The name record of the unit of a record file (the first line of the file), or
/// `None`.
pub(crate) fn unit_names(file: &Path) -> Option<Arc<semilla_core::namerec::Record>> {
    use std::io::BufRead as _;
    #[derive(serde::Deserialize)]
    struct Unit {
        names: Option<semilla_core::namerec::Record>,
    }
    #[derive(serde::Deserialize)]
    struct Line {
        unit: Unit,
    }
    let line = std::io::BufReader::new(std::fs::File::open(file).ok()?).lines().next()?.ok()?;
    serde_json::from_str::<Line>(&line).ok()?.unit.names.map(Arc::new)
}

/// [R118-1] The index file of the macro record of the unit of a record file, or `None`.
fn macros_index(file: &Path) -> Option<std::path::PathBuf> {
    let name = file.file_name()?.to_string_lossy();
    Some(file.with_file_name(semilla_normal::macros_file(&name))).filter(|index| index.is_file())
}

/// The expansions of a folder by the generic parse (the path before batch 14d).
fn generic_expansions(folder: &Path) -> Option<Vec<semilla_verify::expand::ExpansionUnit>> {
    let units = semilla_normal::read_expansions(folder)?;
    Some(
        units
            .into_iter()
            .map(|unit| semilla_verify::expand::ExpansionUnit {
                front: front_record(&folder.join(format!("{}.jsonl", unit.target))),
                macros: macros_index(&folder.join(format!("{}.jsonl", unit.target))),
                doc_tests: doc_test_record(&folder.join(format!("{}.jsonl", unit.target))),
                config: String::new(),
                target: unit.target,
                package: unit.package,
                root: unit.root,
                cfg: unit.cfg,
                list: unit.list.into_iter().filter_map(|value| serde_json::from_value(value).ok()).collect(),
                names: unit.names.and_then(|value| serde_json::from_value(value).ok()).map(Arc::new),
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use semilla_repo::db::{FileSyntaxDb, open_database};

    fn indexed_folder(dir: &Path, text: &str) -> PathBuf {
        let folder = dir.join("shared/k/mir/tree/n0-s1");
        let store = FileStore::default();
        store.create(&folder).unwrap();
        std::fs::write(folder.join("k.lib.1.jsonl"), text).unwrap();
        store.complete(&folder).unwrap();
        folder
    }

    const RECORDS: &str = "{\"unit\":{\"target\":\"k.lib.1\",\"cfg\":[\"unix\"],\"files\":[]}}\n{\"name\":\"k::f\",\"level\":\"n0\",\"text\":\"fn f() {}\",\"q\":\"Q\"}\n{\"name\":\"k::g\",\"level\":\"n0\",\"text\":\"fn g() {}\"}\n";

    // [R88.2-2] The build writes the index when it completes, and a read of the folder takes
    // the records from the index: they are the records of the full read.
    // rule+ R88.2-2
    #[test]
    fn a_complete_build_has_its_index_and_the_read_uses_it() {
        let dir = tempfile::tempdir().unwrap();
        let db = open_database(dir.path()).unwrap();
        let folder = indexed_folder(dir.path(), RECORDS);
        let key = FileStore::default().key(&folder).unwrap();
        let file = folder.join("k.lib.1.jsonl");
        let stored = db.get(Kind::Index, &index_key(&db, &file), semilla_normal::index::FORMAT, |payload| {
            Some(payload.len())
        });
        assert!(stored.is_some(), "the index of the build");
        let read = read_unit(&db, &file, Some(&key)).unwrap();
        assert!(read.from_index && read.put.is_none());
        assert_eq!(read.records, semilla_normal::read_records(&folder).unwrap());
        assert!(read.records.iter().all(|record| {
            record
                .known
                .from_index()
                .is_some_and(|facts| facts.text == semilla_host::digest::digest(&record.text))
        }));
        assert_eq!(FileStore::default().records(&folder).unwrap()[1].name, "k::g");
    }

    // rule- R88.2-2
    #[test]
    fn a_folder_that_a_build_makes_again_gets_a_new_index() {
        let dir = tempfile::tempdir().unwrap();
        let db = open_database(dir.path()).unwrap();
        let folder = indexed_folder(dir.path(), RECORDS);
        // A new build of the folder: new records, a new time of `.complete`.
        let file = folder.join("k.lib.1.jsonl");
        std::fs::write(&file, RECORDS.replace("fn g() {}", "fn g() { 1 }")).unwrap();
        std::fs::File::options()
            .write(true)
            .open(folder.join(COMPLETE))
            .unwrap()
            .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(5))
            .unwrap();
        let key = FileStore::default().key(&folder).unwrap();
        let read = read_unit(&db, &file, Some(&key)).unwrap();
        assert!(!read.from_index && read.put.is_some(), "the stored index is of the earlier build");
        assert_eq!(read.records[1].text, "fn g() { 1 }");
        // A folder of BASE has no index: the first read makes it.
        let base = dir.path().join("shared/k/mir/tree/n0-s2");
        std::fs::create_dir_all(&base).unwrap();
        std::fs::write(base.join("k.lib.1.jsonl"), RECORDS).unwrap();
        std::fs::write(base.join(COMPLETE), "").unwrap();
        let key = FileStore::default().key(&base).unwrap();
        let first = read_unit(&db, &base.join("k.lib.1.jsonl"), Some(&key)).unwrap();
        assert!(!first.from_index && first.put.is_some());
    }

    fn folder(unit_line: &str, seconds: u64) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("k.lib.1.jsonl"),
            format!("{unit_line}\n{{\"name\":\"k::f\",\"level\":\"n0\",\"text\":\"t\"}}\n"),
        )
        .unwrap();
        let complete = std::fs::File::create(dir.path().join(COMPLETE)).unwrap();
        complete
            .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(seconds))
            .unwrap();
        dir
    }

    const UNIT: &str = r#"{"unit":{"target":"k.lib.1","package":"k","cfg":["unix"],"files":["src/lib.rs"],"expansions":[{"name":"m","kind":"bang","def":"crate m","form":"expr","text":"1"},{"name":"bad"}]}}"#;

    // [R86.1-1] Each part of a folder is read one time; the second read is the value in memory.
    // rule+ R86.1-1
    #[test]
    fn each_part_of_a_folder_is_read_one_time() {
        let store = FileStore::default();
        let dir = folder(UNIT, 1_000);
        let (records, units, expansions) = (
            store.records(dir.path()).unwrap(),
            store.units(dir.path()).unwrap(),
            store.expansions(dir.path()).unwrap(),
        );
        // The files go away: each value comes from memory, with no copy.
        std::fs::remove_file(dir.path().join("k.lib.1.jsonl")).unwrap();
        assert!(store.records(dir.path()).unwrap().same_list(&records));
        assert!(Arc::ptr_eq(&store.units(dir.path()).unwrap(), &units));
        assert!(Arc::ptr_eq(&store.expansions(dir.path()).unwrap(), &expansions));
    }

    // rule- R86.1-1
    #[test]
    fn a_folder_that_a_build_makes_again_is_read_again() {
        let store = FileStore::default();
        let dir = folder(UNIT, 1_000);
        assert_eq!(store.units(dir.path()).unwrap()[0].cfg.len(), 1);
        assert_eq!(store.records(dir.path()).unwrap()[0].text, "t");
        // A new build: the same size of the files, a new time of `.complete`.
        std::fs::write(
            dir.path().join("k.lib.1.jsonl"),
            format!(
                "{}\n{{\"name\":\"k::f\",\"level\":\"n0\",\"text\":\"u\"}}\n",
                UNIT.replace("unix", "unit")
            ),
        )
        .unwrap();
        std::fs::File::options()
            .write(true)
            .open(dir.path().join(COMPLETE))
            .unwrap()
            .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(2_000))
            .unwrap();
        assert!(store.units(dir.path()).unwrap()[0].cfg.contains("unit"));
        assert_eq!(store.records(dir.path()).unwrap()[0].text, "u");
        // A folder with no `.complete` file is never in memory.
        store.remove(dir.path());
        assert_eq!(store.in_memory(dir.path()), 0);
    }

    // [R86.4-1] A folder that the store writes is the folder that it reads.
    // rule+ R86.4-1
    #[test]
    fn the_store_reads_the_folder_that_it_writes() {
        let store = FileStore::default();
        let dir = tempfile::tempdir().unwrap();
        let build = dir.path().join("build.jsonl");
        std::fs::write(&build, "{\"name\":\"k::f\",\"level\":\"n0\",\"text\":\"t\"}\n").unwrap();
        let folder = dir.path().join("n0");
        store.create(&folder).unwrap();
        store.put_file(&folder, "k.lib.1.jsonl", &build).unwrap();
        store.set_mark(&folder, ".other-files", "x\n").unwrap();
        assert!(!store.is_complete(&folder) && store.key(&folder).is_none());
        store.complete(&folder).unwrap();
        assert!(store.is_complete(&folder) && store.key(&folder).is_some());
        assert_eq!(store.mark(&folder, ".other-files").as_deref(), Some("x\n"));
        assert_eq!(store.records(&folder).unwrap()[0].text, "t");
    }

    // rule- R86.4-1
    #[test]
    fn a_removed_folder_has_no_records_and_no_marks() {
        let store = FileStore::default();
        let dir = folder(UNIT, 1_000);
        assert!(store.records(dir.path()).is_ok());
        store.remove(dir.path());
        assert!(!store.is_complete(dir.path()));
        assert_eq!(store.mark(dir.path(), COMPLETE), None);
        assert!(store.records(dir.path()).is_err());
    }

    // [R86.3-4] The typed parse of the expansions gives the result of the generic parse.
    // rule+ R86.3-4
    #[test]
    fn the_typed_parse_of_the_expansions_is_the_generic_parse() {
        let good = UNIT.replace(r#",{"name":"bad"}"#, "");
        for line in [good.as_str(), UNIT] {
            let dir = folder(line, 1_000);
            let typed = read_expansions(dir.path()).unwrap();
            let generic = generic_expansions(dir.path()).unwrap();
            assert_eq!(typed, generic, "{line}");
            assert_eq!(typed[0].list.len(), 1);
        }
    }

    // rule- R86.3-4
    #[test]
    fn a_unit_with_no_expansion_list_has_no_expansions() {
        let dir = folder(r#"{"unit":{"target":"k.lib.1","cfg":[],"files":[]}}"#, 1_000);
        assert!(read_expansions(dir.path()).is_none());
        assert!(generic_expansions(dir.path()).is_none());
    }

    /// The count of the index entries of the database whose key text starts with a text.
    fn index_entries(db: &Db, start: &str) -> usize {
        db.key_texts(Kind::Index).iter().filter(|text| text.starts_with(start)).count()
    }

    /// [R89.4-1] The remove of a folder removes the index entries of its files in one write
    /// transaction; the entries of a different folder stay.
    // rule+ R89.4-1
    #[test]
    fn a_removed_folder_has_no_entries_in_the_database() {
        let dir = tempfile::tempdir().unwrap();
        let db = open_database(dir.path()).unwrap();
        let folder = indexed_folder(dir.path(), RECORDS);
        let other = dir.path().join("shared/k/mir/tree/n0-s1x");
        let store = FileStore::default();
        store.create(&other).unwrap();
        std::fs::write(other.join("k.lib.1.jsonl"), RECORDS).unwrap();
        store.complete(&other).unwrap();
        assert_eq!(index_entries(&db, "index shared/k/mir/tree/n0-s1/"), 1);
        store.remove(&folder);
        assert_eq!(index_entries(&db, "index shared/k/mir/tree/n0-s1/"), 0);
        assert_eq!(
            index_entries(&db, "index shared/k/mir/tree/n0-s1x/"),
            1,
            "the entry of the other folder stays"
        );
    }

    /// [R89.4-2] `semilla cache --clean` removes the index of a record file that is not there
    /// and the tree entries of another Semilla binary.
    // rule+ R89.4-2
    #[test]
    fn the_clean_removes_each_entry_that_no_folder_can_use() {
        let dir = tempfile::tempdir().unwrap();
        let db = open_database(dir.path()).unwrap();
        let folder = indexed_folder(dir.path(), RECORDS);
        db.put(&[
            (Kind::Opaque, "opaque 00 other-binary".to_string(), OPAQUE_FORMAT, b"x".to_vec()),
            (Kind::Syntax, "syntax t m other-binary".to_string(), "f", b"x".to_vec()),
        ])
        .unwrap();
        // The folder goes with no call of the store (as the clean of the build code cache).
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(clean_database(dir.path(), &Live::default()).unwrap(), 3);
        assert_eq!(index_entries(&db, "index "), 0);
        assert!(db.get(Kind::Opaque, "opaque 00 other-binary", OPAQUE_FORMAT, |_| Some(())).is_none());
    }

    /// [R89.4-2] The negative case: the clean keeps the index of each record file that is there
    /// and each tree entry of this binary.
    // rule- R89.4-2
    #[test]
    fn the_clean_keeps_each_entry_that_a_folder_can_use() {
        let dir = tempfile::tempdir().unwrap();
        let db = open_database(dir.path()).unwrap();
        let _folder = indexed_folder(dir.path(), RECORDS);
        // A construction of this binary for the pair of a stored step, with its slot (the key
        // of R89.1-1; the test of batch 14g had no slot, and the clean of 14g removed each real
        // construction).
        let own = format!("opaque 00 {} a:b 0", semilla_repo::store::binary_identity());
        db.put(&[(Kind::Opaque, own.clone(), OPAQUE_FORMAT, b"x".to_vec())]).unwrap();
        let live = Live {
            pairs: ["a:b".to_string()].into_iter().collect(),
            texts: std::collections::BTreeSet::default(),
            bodies: std::collections::BTreeSet::default(),
        };
        assert_eq!(clean_database(dir.path(), &live).unwrap(), 0);
        assert_eq!(index_entries(&db, "index "), 1);
        assert!(db.get(Kind::Opaque, &own, OPAQUE_FORMAT, |_| Some(())).is_some());
    }

    /// The key text of the stored part of a file with this text (R91.2-1), and a database with
    /// the entry.
    fn file_entry(db: &Db, text: &str) -> String {
        let key = FileSyntaxDb::key("src/lib.rs\ndepot\nfalse\nsrc\nEdition2021\ndepot", text);
        db.put(&[(Kind::Item, key.clone(), semilla_syntax::stored::FILE_FORMAT, b"x".to_vec())])
            .unwrap();
        key
    }

    /// [R91.4-1] `semilla cache --clean` removes each stored result of a pair of trees that no
    /// stored step has (a construction of the opaque inputs), and the stored part of a file
    /// whose content no tree of a stored step has. An entry of another binary goes too.
    // rule+ R91.4-1
    #[test]
    fn the_clean_removes_the_results_of_a_pair_that_no_stored_step_has() {
        let dir = tempfile::tempdir().unwrap();
        let db = open_database(dir.path()).unwrap();
        let identity = semilla_repo::store::binary_identity();
        let gone = format!("opaque 00 {identity} old:new 0");
        let other = "opaque 00 other-binary a:b 0".to_string();
        db.put(&[
            (Kind::Opaque, gone.clone(), OPAQUE_FORMAT, b"x".to_vec()),
            (Kind::Opaque, other.clone(), OPAQUE_FORMAT, b"x".to_vec()),
        ])
        .unwrap();
        let file = file_entry(&db, "pub fn gone() {}\n");
        let live = Live {
            pairs: ["a:b".to_string()].into_iter().collect(),
            texts: [hex_digest(b"pub fn kept() {}\n")].into_iter().collect(),
            bodies: std::collections::BTreeSet::default(),
        };
        assert_eq!(clean_database(dir.path(), &live).unwrap(), 3);
        for (kind, key, format) in [
            (Kind::Opaque, &gone, OPAQUE_FORMAT),
            (Kind::Opaque, &other, OPAQUE_FORMAT),
            (Kind::Item, &file, semilla_syntax::stored::FILE_FORMAT),
        ] {
            assert!(db.get(kind, key, format, |_| Some(())).is_none(), "{key}");
        }
    }

    /// [R91.4-1] The negative case: the clean keeps a construction of the pair of a stored step,
    /// and the stored part of a file whose content a tree of a stored step has.
    // rule- R91.4-1
    #[test]
    fn the_clean_keeps_the_results_that_a_stored_step_can_use() {
        let dir = tempfile::tempdir().unwrap();
        let db = open_database(dir.path()).unwrap();
        let kept = format!("opaque 00 {} a:b 3", semilla_repo::store::binary_identity());
        db.put(&[(Kind::Opaque, kept.clone(), OPAQUE_FORMAT, b"x".to_vec())]).unwrap();
        let file = file_entry(&db, "pub fn kept() {}\n");
        let live = Live {
            pairs: ["a:b".to_string()].into_iter().collect(),
            texts: [hex_digest(b"pub fn kept() {}\n")].into_iter().collect(),
            bodies: std::collections::BTreeSet::default(),
        };
        assert_eq!(clean_database(dir.path(), &live).unwrap(), 0);
        assert!(db.get(Kind::Opaque, &kept, OPAQUE_FORMAT, |_| Some(())).is_some());
        assert!(db.get(Kind::Item, &file, semilla_syntax::stored::FILE_FORMAT, |_| Some(())).is_some());
    }

    /// [R89.1-1] The key of a stored construction has the digest of each input and the
    /// identity of the binary: another input (one byte, or a byte that moves to the next
    /// input) gives another key, and an entry of another format is not read.
    // rule+ R89.1-1
    #[test]
    fn the_key_of_a_phase_result_has_each_input_and_the_binary() {
        use semilla_verify::PhaseStore as _;
        let dir = tempfile::tempdir().unwrap();
        let db = open_database(dir.path()).unwrap();
        let store = PhaseDb {
            db: db.clone(),
            pair: "a:b".to_string(),
        };
        let key = store.key(semilla_verify::PhaseKind::Opaque, &[b"ab", b"c"]);
        assert!(key.starts_with("opaque ") && key.ends_with(&format!(" {} a:b", semilla_repo::store::binary_identity())));
        // [R91.4-1] Another pair of trees gives another key.
        assert_ne!(
            key,
            PhaseDb {
                db: db.clone(),
                pair: "a:c".to_string()
            }
            .key(semilla_verify::PhaseKind::Opaque, &[b"ab", b"c"])
        );
        assert_ne!(key, store.key(semilla_verify::PhaseKind::Opaque, &[b"a", b"bc"]));
        assert_ne!(key, store.key(semilla_verify::PhaseKind::Opaque, &[b"ab", b"d"]));
        store.put(semilla_verify::PhaseKind::Opaque, &key, b"payload".to_vec());
        assert_eq!(store.get(semilla_verify::PhaseKind::Opaque, &key).as_deref(), Some(&b"payload"[..]));
        db.put(&[(Kind::Opaque, key.clone(), "semilla-opaque-0", b"old".to_vec())]).unwrap();
        assert!(store.get(semilla_verify::PhaseKind::Opaque, &key).is_none());
    }

    /// [R99.8-1] The payload of a stored record with no place: the empty item list, then the
    /// record.
    fn stored_payload(record: &str) -> Vec<u8> {
        format!("{{\"a\":[],\"m\":[]}}\n{record}").into_bytes()
    }

    /// A record file of a build with the keys on: the unit line, a pointer line, a new record
    /// with a key, a record with no key, and the keys line.
    fn keyed_file(dir: &Path, pointer: &str) -> PathBuf {
        let file = dir.join("k.lib.1.jsonl");
        let lines = [
            r#"{"unit":{"target":"k.lib.1","cfg":[],"files":[]}}"#.to_string(),
            format!(r#"{{"{POINTER_MEMBER}":"{pointer}"}}"#),
            r#"{"name":"k::new","level":"n0","text":"fn new() {}"}"#.to_string(),
            r#"{"name":"k::plain","level":"n0","text":"fn plain() {}"}"#.to_string(),
            format!(r#"{{"{KEYS_MEMBER}":["{pointer}","00ff",null]}}"#),
        ];
        std::fs::write(&file, lines.join("\n") + "\n").unwrap();
        file
    }

    // [R93.3-1] A pointer line of the driver gets the stored record of its key, the keys line
    // goes, each new record with a key goes into the store, and the keys of the lines are the
    // pointer list of the file.
    // rule+ R93.3-2
    #[test]
    fn a_pointer_line_gets_the_stored_record_of_its_key() {
        let dir = tempfile::tempdir().unwrap();
        let db = open_database(dir.path()).unwrap();
        let stored = r#"{"name":"k::old","level":"n0","text":"fn old() {}"}"#;
        db.put(&[(Kind::Body, format!("{BODY_PHASE} aa11"), BODY_FORMAT, stored_payload(stored))])
            .unwrap();
        let file = keyed_file(dir.path(), "aa11");
        let keys = dir.path().join("keys/k.lib.1.jsonl");
        resolve_bodies(&db, &file, &keys).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 4, "{text}");
        assert_eq!(lines[1], stored);
        assert!(lines[2].contains("k::new") && lines[3].contains("k::plain"), "{text}");
        assert!(
            db.get(Kind::Body, &format!("{BODY_PHASE} 00ff"), BODY_FORMAT, |payload| Some(payload.to_vec()))
                .is_some_and(|payload| payload == stored_payload(lines[2]))
        );
        assert_eq!(std::fs::read_to_string(&keys).unwrap(), "aa11\n00ff\n-\n");
        // A file with no keys line does not change.
        resolve_bodies(&db, &file, &keys).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
    }

    // [R96.2-1] The task of a unit at its message resolves the pointer lines of its file and
    // makes its index; the copy of the file in a cache folder gets that index.
    // rule+ R96.2-1
    #[test]
    fn a_unit_task_resolves_its_file_and_its_index_goes_to_the_copy() {
        let dir = tempfile::tempdir().unwrap();
        let db = open_database(dir.path()).unwrap();
        let stored = r#"{"name":"k::old","level":"n0","text":"fn old() {}"}"#;
        db.put(&[(Kind::Body, format!("{BODY_PHASE} aa11"), BODY_FORMAT, stored_payload(stored))])
            .unwrap();
        let file = keyed_file(dir.path(), "aa11");
        let keys = dir.path().join("keys/k.lib.1.jsonl");
        unit_task(&db, &file, &keys).unwrap();
        assert!(resolved_by_task(&file));
        assert_eq!(std::fs::read_to_string(&file).unwrap().lines().nth(1), Some(stored));
        let copy = dir.path().join("cache/k.lib.1.jsonl");
        std::fs::create_dir_all(copy.parent().unwrap()).unwrap();
        std::fs::copy(&file, &copy).unwrap();
        index_for_copy(&file, &copy);
        let size = std::fs::metadata(&copy).unwrap().len();
        let index = take_copy_index(&copy, size).expect("the index of the task").expect("a plain file");
        let fresh = semilla_normal::index::build(&std::fs::read(&copy).unwrap(), None)
            .map(|(index, _)| index)
            .unwrap();
        assert_eq!(semilla_normal::index::encode(&index), semilla_normal::index::encode(&fresh));
    }

    // [R96.2-1] The negative case: a file that changes after its task is not resolved by the
    // task, and its copy gets no index of the task (the end of the build does the work again).
    // rule- R96.2-1
    #[test]
    fn a_file_that_changes_after_its_unit_task_gets_no_result_of_the_task() {
        let dir = tempfile::tempdir().unwrap();
        let db = open_database(dir.path()).unwrap();
        let stored = r#"{"name":"k::old","level":"n0","text":"fn old() {}"}"#;
        db.put(&[(Kind::Body, format!("{BODY_PHASE} bb22"), BODY_FORMAT, stored_payload(stored))])
            .unwrap();
        let file = keyed_file(dir.path(), "bb22");
        let keys = dir.path().join("keys/k.lib.1.jsonl");
        unit_task(&db, &file, &keys).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        std::fs::write(
            &file,
            format!("{text}{{\"name\":\"k::more\",\"level\":\"n0\",\"text\":\"fn more() {{}}\"}}\n"),
        )
        .unwrap();
        assert!(!resolved_by_task(&file));
        let copy = dir.path().join("cache/k.lib.1.jsonl");
        std::fs::create_dir_all(copy.parent().unwrap()).unwrap();
        std::fs::copy(&file, &copy).unwrap();
        index_for_copy(&file, &copy);
        assert!(take_copy_index(&copy, std::fs::metadata(&copy).unwrap().len()).is_none());
        // A file with no task has no result of a task.
        assert!(!resolved_by_task(&dir.path().join("other.jsonl")));
    }

    /// A complete record folder with one plain record file, and its key.
    fn complete_folder(dir: &Path) -> (PathBuf, PathBuf, FolderKey) {
        let folder = dir.join("mir/tree/n0");
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("k.lib.1.jsonl");
        let lines = [
            r#"{"unit":{"target":"k.lib.1","cfg":[],"files":[]}}"#,
            r#"{"name":"k::a","level":"n0","text":"fn a() {}"}"#,
            r#"{"name":"k::b","level":"n0","text":"fn b() {}"}"#,
        ];
        std::fs::write(&file, lines.join("\n") + "\n").unwrap();
        std::fs::write(folder.join(COMPLETE), "").unwrap();
        let time = std::fs::metadata(folder.join(COMPLETE)).unwrap().modified().unwrap();
        (folder.clone(), file, (folder, time))
    }

    // [R96.9-2] The index of a folder that this process completed comes from memory: the read
    // needs no entry of the database (the write runs in its own thread).
    // rule+ R96.9-2
    #[test]
    fn a_complete_folder_gives_its_index_to_the_reads_of_this_process() {
        let dir = tempfile::tempdir().unwrap();
        let db = open_database(dir.path()).unwrap();
        let (folder, file, key) = complete_folder(dir.path());
        index_folder(&db, &folder, &key);
        // With no entry in the database, the read takes the index from memory.
        db.remove_where(Kind::Index, |_| true).unwrap();
        let read = read_unit(&db, &file, Some(&key)).unwrap();
        assert!(read.from_index && read.put.is_none(), "the read made a new index");
        assert_eq!(
            read.records.iter().map(|record| record.name.as_str()).collect::<Vec<_>>(),
            ["k::a", "k::b"]
        );
    }

    // [R96.9-2] The negative case: a file that changed after the index takes a new index.
    // rule- R96.9-2
    #[test]
    fn a_file_that_changed_after_its_index_is_indexed_again() {
        let dir = tempfile::tempdir().unwrap();
        let db = open_database(dir.path()).unwrap();
        let (folder, file, key) = complete_folder(dir.path());
        index_folder(&db, &folder, &key);
        let text = std::fs::read_to_string(&file).unwrap();
        std::fs::write(&file, format!("{text}{{\"name\":\"k::c\",\"level\":\"n0\",\"text\":\"fn c() {{}}\"}}\n")).unwrap();
        let read = read_unit(&db, &file, Some(&key)).unwrap();
        assert!(!read.from_index, "an index of another state of the file");
        assert_eq!(read.records.len(), 3);
    }

    // [R93.3-1] The negative case: a pointer whose record the store does not have is an error
    // (the build runs again with no keys), and the file does not change.
    // rule- R93.3-2
    #[test]
    fn a_pointer_with_no_stored_record_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let db = open_database(dir.path()).unwrap();
        let file = keyed_file(dir.path(), "bb22");
        let before = std::fs::read_to_string(&file).unwrap();
        let error = resolve_bodies(&db, &file, &dir.path().join("keys/k")).unwrap_err();
        assert!(error.downcast_ref::<MissingBody>().is_some(), "{error:#}");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
    }

    // [R93.4-1] `cache --clean` removes each stored step result of a pair that no stored step
    // has (or of another binary), and each body record that no pointer list of a tree of a
    // stored step has.
    // rule+ R93.4-1
    #[test]
    fn the_clean_removes_the_step_results_and_the_body_records_that_no_stored_step_uses() {
        let dir = tempfile::tempdir().unwrap();
        let db = open_database(dir.path()).unwrap();
        let identity = semilla_repo::store::binary_identity();
        let steps = [format!("{STEP_PHASE} old:new 00 {identity}"), format!("{STEP_PHASE} a:b 00 other-binary")];
        for key in &steps {
            db.put(&[(Kind::Step, key.clone(), STEP_FORMAT, b"{}".to_vec())]).unwrap();
        }
        db.put(&[(Kind::Body, format!("{BODY_PHASE} dead"), BODY_FORMAT, b"{}".to_vec())])
            .unwrap();
        let live = Live {
            pairs: ["a:b".to_string()].into_iter().collect(),
            bodies: ["kept".to_string()].into_iter().collect(),
            ..Live::default()
        };
        assert_eq!(clean_database(dir.path(), &live).unwrap(), 3);
        for key in &steps {
            assert!(db.get(Kind::Step, key, STEP_FORMAT, |_| Some(())).is_none(), "{key}");
        }
        assert!(db.get(Kind::Body, &format!("{BODY_PHASE} dead"), BODY_FORMAT, |_| Some(())).is_none());
    }

    // rule- R93.4-1
    #[test]
    fn the_clean_keeps_the_step_results_and_the_body_records_of_the_stored_steps() {
        let dir = tempfile::tempdir().unwrap();
        let db = open_database(dir.path()).unwrap();
        let step = step_key("a", "b", "inputs");
        db.put(&[
            (Kind::Step, step.clone(), STEP_FORMAT, b"{}".to_vec()),
            (Kind::Body, format!("{BODY_PHASE} kept"), BODY_FORMAT, b"{}".to_vec()),
        ])
        .unwrap();
        let live = Live {
            pairs: ["a:b".to_string()].into_iter().collect(),
            bodies: ["kept".to_string()].into_iter().collect(),
            ..Live::default()
        };
        assert_eq!(clean_database(dir.path(), &live).unwrap(), 0);
        assert!(db.get(Kind::Step, &step, STEP_FORMAT, |_| Some(())).is_some());
        assert!(db.get(Kind::Body, &format!("{BODY_PHASE} kept"), BODY_FORMAT, |_| Some(())).is_some());
    }

    // [R93.1-1] The key text of a stored step result has the pair of trees, the digest of the
    // inputs, and the binary: other inputs give another key text, and a read with another key
    // text gives no result.
    // rule+ R93.1-3
    #[test]
    fn a_stored_step_result_is_read_with_its_key() {
        let dir = tempfile::tempdir().unwrap();
        let db = open_database(dir.path()).unwrap();
        let key = step_key("a", "b", "inputs");
        assert!(
            key.starts_with(&format!("{STEP_PHASE} a:b ")) && key.ends_with(&semilla_repo::store::binary_identity()),
            "{key}"
        );
        db.put(&[(Kind::Step, key.clone(), STEP_FORMAT, b"{}".to_vec())]).unwrap();
        assert!(db.get(Kind::Step, &key, STEP_FORMAT, |_| Some(())).is_some());
    }

    // rule- R93.1-3
    #[test]
    fn another_input_or_format_gives_no_stored_step_result() {
        let dir = tempfile::tempdir().unwrap();
        let db = open_database(dir.path()).unwrap();
        let key = step_key("a", "b", "inputs");
        db.put(&[(Kind::Step, key.clone(), STEP_FORMAT, b"{}".to_vec())]).unwrap();
        for other in [step_key("a", "c", "inputs"), step_key("a", "b", "inputs 2")] {
            assert_ne!(other, key);
            assert!(db.get(Kind::Step, &other, STEP_FORMAT, |_| Some(())).is_none(), "{other}");
        }
        assert!(db.get(Kind::Step, &key, "semilla-step-0", |_| Some(())).is_none());
    }
}
