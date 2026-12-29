//! A language server, as a child process.
//!
//! One thread writes the messages to the server, and one thread reads its messages. The thread of
//! the collector waits only for the reader, with a time limit. A server that ends closes its
//! output, so the wait ends at once.

use std::io::{BufRead, BufReader, Read, Write};
use std::marker::PhantomData;
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, ChildStdout, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use semilla_normal::sandbox::{OpenChild, OpenCommand};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::program::{Launch, Log, Program};
use super::sources::Uri;
use super::text::{Columns, Point};
use super::tool::Tool;

/// The count of the questions that wait for an answer at the same time.
const OPEN: usize = 256;

/// The count of the questions that the server can refuse in one round because its state changed.
/// The collector asks such a question again.
const REFUSALS: u32 = 1000;

/// The error codes of a question that the server refuses because its state changed.
const CHANGED: [i64; 2] = [-32801, -32802];

/// The number of the first question. The number 0 is the start message.
const FIRST: u64 = 1;

/// The time limits of the server.
#[derive(Clone, Copy, Debug)]
pub(super) struct Limits {
    /// From the start until the project is loaded. The build of the macros is a part of it.
    pub(super) load: Duration,
    /// From one answer to the next answer.
    pub(super) answer: Duration,
}

impl Limits {
    pub(super) const DEFAULT: Limits = Limits {
        load: Duration::from_mins(15),
        answer: Duration::from_mins(5),
    };
}

/// A question about a place, or about the expression from one place to an other.
#[derive(Clone, Debug, Serialize)]
pub(super) struct Question {
    #[serde(rename = "textDocument")]
    pub(super) file: Document,
    pub(super) position: Position,
}

/// A file in a question.
#[derive(Clone, Debug, Serialize)]
pub(super) struct Document {
    pub(super) uri: Uri,
}

/// A position in the form of the protocol.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub(super) enum Position {
    At(Character),
    Over { start: Character, end: Character },
}

/// A place in the form of the protocol. The two numbers count from 0. The unit of the second one is
/// [`Tool::COLUMNS`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Character {
    line: u32,
    character: u32,
}

impl From<Point> for Character {
    fn from(point: Point) -> Character {
        Character {
            line: point.line,
            character: point.column,
        }
    }
}

impl From<Character> for Point {
    fn from(place: Character) -> Point {
        Point {
            line: place.line,
            column: place.character,
        }
    }
}

/// One message of the server.
#[derive(Debug, Default, Deserialize)]
struct Message {
    id: Option<Value>,
    method: Option<String>,
    #[serde(default)]
    params: Value,
    #[serde(default)]
    result: Value,
    error: Option<Failure>,
}

#[derive(Debug, Deserialize)]
struct Failure {
    code: i64,
    #[serde(default)]
    message: String,
}

/// The state of the server.
#[derive(Debug, Deserialize)]
struct Status {
    /// True when no work on the project runs.
    quiescent: bool,
    health: Health,
    message: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Health {
    Ok,
    Warning,
    Error,
}

impl Message {
    /// Reads one message: header lines, an empty line, and the text. `None`: the stream ended.
    fn read(stream: &mut impl BufRead) -> Result<Option<Message>> {
        let lines = stream.by_ref().lines();
        let headers = lines.take_while(|line| !line.as_ref().is_ok_and(String::is_empty));
        let headers = headers.collect::<std::io::Result<Vec<String>>>()?;
        if headers.is_empty() {
            return Ok(None);
        }
        let size = headers.iter().find_map(|header| Message::size(header)).context("a message has no size")?;
        let mut text = Vec::new();
        stream.take(size).read_to_end(&mut text)?;
        serde_json::from_slice(&text).context("a message is not JSON").map(Some)
    }

    /// The size of the text that a header line gives.
    fn size(header: &str) -> Option<u64> {
        let (name, value) = header.split_once(':')?;
        name.eq_ignore_ascii_case("content-length").then(|| value.trim().parse().ok())?
    }

    /// The status of the server, when the message has one.
    fn status(&self) -> Option<Status> {
        let status = self.method.as_deref() == Some("experimental/serverStatus");
        status.then(|| Status::deserialize(&self.params).ok())?
    }

    /// The number of the question that the message answers.
    fn answered(&self) -> Option<u64> {
        self.id.as_ref().filter(|_| self.method.is_none())?.as_u64()
    }

    /// True when the server refuses the question because its state changed.
    fn is_refused(&self) -> bool {
        self.error.as_ref().is_some_and(|error| CHANGED.contains(&error.code))
    }
}

/// How a server starts.
pub(super) struct Start {
    pub(super) command: OpenCommand,
    pub(super) log: Log,
    /// The settings in the first message to the server.
    pub(super) settings: Value,
}

/// A server that runs. The end of the value stops it.
pub(super) struct Server<T> {
    child: OpenChild,
    log: Log,
    limits: Limits,
    /// The texts for the thread that writes.
    output: Sender<String>,
    /// The messages of the thread that reads.
    input: Receiver<Result<Message>>,
    /// The number of the next question.
    next: u64,
    tool: PhantomData<T>,
}

impl<T: Tool> Server<T> {
    /// Starts the server on `folders`. The server loads the projects after this method.
    pub(super) fn start(start: Start, folders: &[&PathBuf], limits: Limits) -> Result<Server<T>> {
        let Start { mut command, log, settings } = start;
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(log.create()?);
        let mut child = command.start().with_context(|| format!("cannot start {}", T::NAME))?;
        let to = child.input().with_context(|| format!("{} has no standard input", T::NAME))?;
        let from = child.output().with_context(|| format!("{} has no standard output", T::NAME))?;
        let (output, texts) = channel();
        let (messages, input) = channel();
        std::thread::spawn(move || Server::<T>::write(to, &texts));
        std::thread::spawn(move || Server::<T>::read(from, &messages));
        let mut server = Server {
            child,
            log,
            limits,
            output,
            input,
            next: FIRST,
            tool: PhantomData,
        };
        server.greet(folders, &settings)?;
        Ok(server)
    }

    /// Writes each text until the server closes its input or the collector ends.
    fn write(mut to: ChildStdin, texts: &Receiver<String>) {
        let _ = texts.iter().try_for_each(|text| {
            write!(to, "Content-Length: {}\r\n\r\n{text}", text.len())?;
            to.flush()
        });
    }

    /// Reads the messages until one step is the last one.
    fn read(from: ChildStdout, messages: &Sender<Result<Message>>) {
        let mut from = BufReader::new(from);
        while Server::<T>::pass(&mut from, messages) {}
    }

    /// Gives one message to the collector. The result is false at the end of the output, after a
    /// message with a bad form, and when the collector ended.
    fn pass(from: &mut impl BufRead, messages: &Sender<Result<Message>>) -> bool {
        let message = Message::read(from).transpose();
        let good = matches!(message, Some(Ok(_)));
        message.is_some_and(|message| messages.send(message).is_ok()) && good
    }

    /// The start of the protocol. The two sides agree what a column counts.
    fn greet(&mut self, folders: &[&PathBuf], settings: &Value) -> Result<()> {
        let folders: Vec<Value> = folders.iter().map(|folder| json!({ "uri": Uri::of(folder), "name": folder })).collect();
        self.send(json!({
            "id": 0,
            "method": "initialize",
            "params": {
                "processId": null,
                "rootUri": null,
                "workspaceFolders": folders,
                "initializationOptions": settings,
                "capabilities": {
                    "general": { "positionEncodings": [T::COLUMNS.name()] },
                    "workspace": { "configuration": !T::configuration().is_null() },
                    "experimental": { "serverStatusNotification": true, "hoverRange": true },
                    "textDocument": {
                        "definition": { "linkSupport": true },
                        "typeDefinition": { "linkSupport": true },
                        "hover": { "contentFormat": ["markdown"] },
                    },
                },
            },
        }))?;
        let answer = self.answer(self.limits.load)?;
        if let Some(error) = answer.error {
            bail!("{} does not start: {}", T::NAME, error.message);
        }
        // A server that names no unit uses the one that each server knows.
        let columns = answer.result["capabilities"]["positionEncoding"]
            .as_str()
            .unwrap_or(Columns::Units.name());
        if columns != T::COLUMNS.name() {
            bail!(
                "this version of {} counts columns in {columns}, and not in {}",
                T::NAME,
                T::COLUMNS.name()
            );
        }
        self.send(json!({ "method": "initialized", "params": {} }))?;
        T::READY.map_or(Ok(()), |ready| self.wait(ready))
    }

    /// Reads messages until the one that has a method and a type.
    fn wait(&mut self, [method, kind]: [&str; 2]) -> Result<()> {
        let end = Instant::now() + self.limits.load;
        loop {
            let message = self.message(end)?;
            if message.method.as_deref() == Some(method) && message.params["type"] == kind {
                return Ok(());
            }
        }
    }

    /// Gives the text of a file to the server. `language` is the name of the language in the
    /// protocol.
    pub(super) fn open(&self, file: &Uri, language: &str, text: &str) -> Result<()> {
        self.send(json!({
            "method": "textDocument/didOpen",
            "params": { "textDocument": { "uri": file, "languageId": language, "version": 1, "text": text } },
        }))
    }

    /// Lets the server forget a file that is open.
    pub(super) fn close(&self, file: &Uri) -> Result<()> {
        self.send(json!({ "method": "textDocument/didClose", "params": { "textDocument": { "uri": file } } }))
    }

    fn send(&self, mut message: Value) -> Result<()> {
        message["jsonrpc"] = "2.0".into();
        self.output.send(message.to_string()).map_err(|_| self.ended())
    }

    /// The error of a server that ended.
    fn ended(&self) -> anyhow::Error {
        anyhow!("{} ended. Its last messages:\n{}", T::NAME, self.log.end())
    }

    /// The answer to a question of the server: its configuration, or nothing.
    fn reply(message: &Message) -> Value {
        let items = message.params["items"]
            .as_array()
            .filter(|_| message.method.as_deref() == Some("workspace/configuration"));
        let settings = T::configuration();
        items.map_or(Value::Null, |items| {
            let section = |item: &Value| item["section"].as_str().map_or(Value::Null, |section| settings[section].clone());
            items.iter().map(section).collect()
        })
    }

    /// The next message. The server gets an answer to each question that it asks.
    fn message(&mut self, end: Instant) -> Result<Message> {
        let message = match self.input.recv_timeout(end.saturating_duration_since(Instant::now())) {
            Ok(message) => message.with_context(|| format!("cannot read a message of {}", T::NAME))?,
            Err(RecvTimeoutError::Timeout) => bail!("{} gives no answer. Its last messages:\n{}", T::NAME, self.log.end()),
            Err(RecvTimeoutError::Disconnected) => {
                let _ = self.child.wait(Duration::from_secs(1));
                return Err(self.ended());
            }
        };
        if let (Some(id), Some(_)) = (&message.id, &message.method) {
            self.send(json!({ "id": id, "result": Server::<T>::reply(&message) }))?;
        }
        Ok(message)
    }

    /// The next answer.
    fn answer(&mut self, limit: Duration) -> Result<Message> {
        let end = Instant::now() + limit;
        loop {
            let message = self.message(end)?;
            if message.answered().is_some() {
                return Ok(message);
            }
        }
    }

    /// Asks all questions with one method of the server. The answers have the order of the
    /// questions. `None`: the server knows nothing about the place.
    ///
    /// A server infers the types of a function at the first question about it, and each other
    /// question about the function waits for that. So the questions go out in the order of
    /// [`spread`]: the questions that are open at the same time are in different functions.
    pub(super) fn ask<Q: Serialize, A: DeserializeOwned>(&mut self, method: &str, questions: &[Q]) -> Result<Vec<Option<A>>> {
        let mut round = Round {
            method,
            questions,
            first: self.next,
            refusals: REFUSALS,
        };
        self.next = u64::try_from(questions.len())
            .ok()
            .and_then(|count| self.next.checked_add(count))
            .context("too many questions")?;
        let mut order = spread(questions.len());
        order.by_ref().take(OPEN).try_for_each(|place| round.put(self, place))?;
        let mut answers: Vec<Option<A>> = questions.iter().map(|_| None).collect();
        questions.iter().try_for_each(|_| {
            let (place, answer) = round.take(self)?;
            answers[place] = serde_json::from_value(answer).with_context(|| format!("the answer to `{method}` has a new form"))?;
            order.next().map_or(Ok(()), |place| round.put(self, place))
        })?;
        Ok(answers)
    }
}

impl Server<Program> {
    /// Waits until the server has loaded the projects. The result is the problem of the load, if
    /// there is one: the server then knows only a part of the project.
    pub(super) fn load(&mut self) -> Result<Option<String>> {
        let end = Instant::now() + self.limits.load;
        loop {
            let status = self.message(end)?.status().filter(|status| status.quiescent);
            if let Some(status) = status {
                return Ok(status.message.filter(|_| status.health != Health::Ok));
            }
        }
    }
}

/// The questions of one call of [`Server::ask`].
struct Round<'a, Q> {
    method: &'a str,
    questions: &'a [Q],
    /// The number of the question at the place 0.
    first: u64,
    /// The count of the questions that the server can still refuse.
    refusals: u32,
}

impl<Q: Serialize> Round<'_, Q> {
    /// Sends the question at a place of the list.
    fn put<T: Tool>(&self, server: &Server<T>, place: usize) -> Result<()> {
        server.send(json!({
            "id": self.first + u64::try_from(place)?,
            "method": self.method,
            "params": self.questions[place],
        }))
    }

    /// The next answer and its place. The value is null for an error of the server.
    fn take<T: Tool>(&mut self, server: &mut Server<T>) -> Result<(usize, Value)> {
        loop {
            if let Some(answer) = self.step(server)? {
                return Ok(answer);
            }
        }
    }

    /// The next answer, or `None` when the server refused a question. The question is then open
    /// again.
    fn step<T: Tool>(&mut self, server: &mut Server<T>) -> Result<Option<(usize, Value)>> {
        let answer = server.answer(server.limits.answer)?;
        let place = self
            .place(&answer)
            .with_context(|| format!("{} answers a question that is not open", T::NAME))?;
        if !answer.is_refused() {
            return Ok(Some((place, answer.result)));
        }
        let refusals = self.refusals.checked_sub(1);
        self.refusals = refusals.with_context(|| format!("{} refuses the questions: its state changes all the time", T::NAME))?;
        self.put(server, place)?;
        Ok(None)
    }

    fn place(&self, answer: &Message) -> Option<usize> {
        let place = answer.answered().and_then(|number| number.checked_sub(self.first));
        let place = place.and_then(|place| usize::try_from(place).ok());
        place.filter(|place| *place < self.questions.len())
    }
}

/// The places of a list with `count` entries, so that two places one after the other are far from
/// each other in the list: the columns of a table with the same count of rows and columns.
pub(super) fn spread(count: usize) -> impl Iterator<Item = usize> {
    let width = count.isqrt() + 1;
    (0..width).flat_map(move |first| (first..count).step_by(width))
}

/// The process that writes the index of one tree.
pub(super) struct Indexer {
    child: OpenChild,
    log: Log,
    file: PathBuf,
}

impl Indexer {
    /// The time limit of the index.
    const LIMIT: Duration = Duration::from_hours(1);

    /// Starts the index of the copy `tree`.
    pub(super) fn start(launch: &Launch<'_>, tree: &Path) -> Result<Indexer> {
        let name = tree.file_name().context("the copy of a tree has no name")?;
        let settings = launch.settings_file(name)?;
        let file = launch.place.output.join(name).with_extension("scip");
        let log = launch.place.log(name);
        let errors = log.create()?;
        let mut command = launch.command()?;
        command.args(["scip", ".", "--output"]).arg(&file).arg("--config-path").arg(settings);
        command.current_dir(tree).stdin(Stdio::null()).stdout(errors.try_clone()?).stderr(errors);
        let child = command.start().context("cannot start the index program of rust-analyzer")?;
        Ok(Indexer { child, log, file })
    }

    /// Waits for the end of the index. The result is the file of the index.
    pub(super) fn finish(&mut self) -> Result<&Path> {
        let Some(status) = self.child.wait(Indexer::LIMIT)? else {
            bail!("the index of rust-analyzer is not ready after {} minutes", Indexer::LIMIT.as_secs() / 60);
        };
        if !status.success() {
            bail!("rust-analyzer cannot make the index ({status}). Its last messages:\n{}", self.log.end());
        }
        // The program can write the folder, so the file can have each form.
        if !std::fs::symlink_metadata(&self.file).is_ok_and(|file| file.is_file()) {
            bail!("rust-analyzer wrote no index");
        }
        Ok(&self.file)
    }
}
