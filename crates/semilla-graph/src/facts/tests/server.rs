//! The protocol of the server and the index program, with a program that plays rust-analyzer.

use std::path::Path;
use std::time::Duration;

use anyhow::Result;
use semilla_tools::setup::Root;

use super::fake::Fake;
use crate::facts::server::{Document, Indexer, Limits, Position, Question, Server, spread};
use crate::facts::sources::{Libraries, Questions, Uri};
use crate::facts::text::Point;
use crate::facts::{Clang, Java, Program, ValueType};

/// Limits that no test reaches.
const LONG: Limits = Limits {
    load: Duration::from_mins(1),
    answer: Duration::from_mins(1),
};

/// Starts the server and asks `count` questions. The answer to a question is a number.
fn ask(fake: &Fake, count: usize, limits: Limits) -> Result<Vec<Option<u32>>> {
    let launch = fake.launch();
    let mut server = Server::<Program>::start(launch.server()?, &[&launch.place.new], limits)?;
    server.load()?;
    let question = Question {
        file: Document {
            uri: Uri::of(Path::new("/a.rs")),
        },
        position: Position::At(Point { line: 0, column: 0 }.into()),
    };
    server.ask("textDocument/hover", &vec![question; count])
}

#[track_caller]
fn fails(server: &str, limits: Limits, wanted: &str) {
    let fake = Fake::new(server, "");
    let error = format!("{:#}", ask(&fake, 1, limits).unwrap_err());
    assert!(error.contains(wanted), "{error}");
}

/// The answers come in a different order. A null answer is no value, and an error of the server
/// about one question is no value.
#[test]
fn each_answer_goes_to_its_question() {
    let answers = r#"start; hear; hear; hear; hear
        say '{"id":3,"result":30}'; say '{"id":1,"result":10}'
        say '{"id":4,"error":{"code":-32603,"message":"a defect"}}'; say '{"id":2,"result":null}'; hear"#;
    assert_eq!(ask(&Fake::new(answers, ""), 4, LONG).unwrap(), [Some(10), None, Some(30), None]);
}

/// The server changes its state after a question. The collector asks the question again.
#[test]
fn a_refused_question_goes_out_again() {
    let refuses = r#"start; hear; say '{"id":1,"error":{"code":-32801,"message":"content modified"}}'
        hear; say '{"id":1,"result":10}'; hear"#;
    assert_eq!(ask(&Fake::new(refuses, ""), 1, LONG).unwrap(), [Some(10)]);
}

/// The server waits for an answer to its own question.
#[test]
fn a_question_of_the_server_gets_an_empty_answer() {
    let asks = r#"start; hear; say '{"id":"a","method":"window/workDoneProgress/create","params":{}}'
        hear; case "$text" in *'"id":"a"'*'"result":null'*) say '{"id":1,"result":10}';; esac; hear"#;
    assert_eq!(ask(&Fake::new(asks, ""), 1, LONG).unwrap(), [Some(10)]);
}

/// The questions about one function are neighbors in the list. Two questions that go out one
/// after the other are far from each other.
#[test]
fn neighbors_do_not_go_out_together() {
    assert_eq!(spread(10).collect::<Vec<_>>(), [0, 4, 8, 1, 5, 9, 2, 6, 3, 7]);
    assert_eq!(spread(0).count(), 0);
}

/// The limits are long, so the end of the program gives the error.
#[test]
fn a_program_that_ends_gives_an_error_with_its_last_words() {
    fails("echo 'no such component' >&2; exit 1", LONG, "no such component");
    fails(
        "start; hear; echo 'a defect' >&2; exit 1",
        LONG,
        "rust-analyzer ended. Its last messages:\na defect",
    );
}

#[test]
fn a_program_with_no_answer_gives_an_error_and_does_not_stay() {
    let fake = Fake::new("start; echo $$ > ../../target/process; sleep 300", "");
    let limits = Limits {
        answer: Duration::from_millis(200),
        ..LONG
    };
    let error = ask(&fake, 1, limits).unwrap_err().to_string();
    assert!(error.starts_with("rust-analyzer gives no answer"), "{error}");
    assert!(fake.process_ends());
}

#[test]
fn a_project_that_never_loads_gives_an_error() {
    let limits = Limits {
        load: Duration::from_millis(500),
        ..LONG
    };
    fails("hear; sleep 300", limits, "rust-analyzer gives no answer");
}

#[test]
fn a_message_with_a_different_form_gives_an_error() {
    fails(r"start; printf 'Content-Type: a\r\n\r\n{}'; sleep 300", LONG, "a message has no size");
    fails("start; say '{'; sleep 300", LONG, "a message is not JSON");
    fails(
        "start; hear; say '{\"id\":7,\"result\":1}'; sleep 300",
        LONG,
        "a question that is not open",
    );
}

/// A server of an old version counts columns in a different unit.
#[test]
fn a_server_that_does_not_count_bytes_gives_an_error() {
    let old = "hear; say '{\"id\":0,\"result\":{\"capabilities\":{}}}'; sleep 300";
    fails(old, LONG, "this version of rust-analyzer counts columns in utf-16, and not in utf-8");
}

/// The load ends at the first status with no work. The problem is the text of that status.
#[test]
fn the_problem_of_the_load_is_a_part_of_the_result() {
    let status = r#"start; say '{"method":"experimental/serverStatus","params":{"quiescent":false,"health":"ok"}}'
        say '{"method":"experimental/serverStatus","params":{"quiescent":true,"health":"warning","message":"no metadata"}}'; hear"#;
    let fake = Fake::new(status, "");
    let launch = fake.launch();
    let mut server = Server::<Program>::start(launch.server().unwrap(), &[&launch.place.new], LONG).unwrap();
    assert_eq!(server.load().unwrap(), None);
    assert_eq!(server.load().unwrap().as_deref(), Some("no metadata"));
}

/// rust-analyzer does not load such a file. The other files get their types.
#[test]
fn a_file_that_is_no_utf_8_text_has_no_values() {
    let answers = r#"start; hear; hear; say '{"id":1,"result":null}'
        say '{"id":2,"result":{"contents":{"value":"```rust\nu8\n```"}}}'; hear"#;
    let fake = Fake::new(answers, "");
    let launch = fake.launch();
    let mut server = Server::<Program>::start(launch.server().unwrap(), &[&launch.place.new], LONG).unwrap();
    server.load().unwrap();
    std::fs::write(launch.place.new.join("a.rs"), [0xff]).unwrap();
    std::fs::write(launch.place.new.join("b.rs"), "fn b() { c.d() }").unwrap();
    let values = server.values(&launch.place.new, &["a.rs".to_string(), "b.rs".to_string()]).unwrap();
    let call = ValueType {
        start: 9,
        end: 14,
        text: "u8".to_string(),
        coerced: None,
        item: None,
    };
    assert_eq!(values, [("b.rs".to_string(), vec![call])].into());
}

/// The server writes a library file when it first needs it. An answer of that moment can be empty.
#[test]
fn a_new_library_file_makes_the_collector_ask_again() {
    let answers = r#"start; hear; echo a > ../../target/a; say '{"id":1,"result":null}'
        place='{"start":{"line":0,"character":3},"end":{"line":0,"character":4}}'
        hear; say '{"id":2,"result":[{"targetUri":"file://'"$PWD"'/b.rs","targetSelectionRange":'"$place"'}]}'; hear"#;
    let fake = Fake::new(answers, "");
    let launch = fake.launch();
    let mut server = Server::<Program>::start(launch.server().unwrap(), &[&launch.place.new], LONG).unwrap();
    server.load().unwrap();
    std::fs::write(launch.place.new.join("b.rs"), "fn b() {}").unwrap();
    let root = Root {
        folder: fake.work().join("target"),
        shown: "/library".to_string(),
        grows: true,
    };
    let place = Point { line: 0, column: 3 }.of("b.rs");
    let mut questions = Questions::new(
        &mut server,
        &launch.place.new,
        Libraries {
            own: vec![root],
            ..Libraries::default()
        },
    );
    let targets = questions.definitions(std::iter::once(&place)).unwrap();
    assert_eq!(targets[0][0].name, "b");
}

/// Two first questions about one library file at the same time can leave it with wrong places. So the
/// first question about each name goes out before the others.
#[test]
fn the_first_question_about_each_name_goes_out_alone() {
    let answers = r#"hear; say '{"id":0,"result":{"capabilities":{}}}'; hear
        say '{"method":"language/status","params":{"type":"ServiceReady"}}'
        while hear; do
            printf '%s\n' "$text" >> ../../target/log
            say '{"id":'"$(printf '%s' "$text" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')"',"result":[]}'
        done"#;
    let fake = Fake::new(answers, "");
    let launch = fake.launch();
    let new = &launch.place.new;
    std::fs::write(new.join("A.java"), "List a;\nList b;\n").unwrap();
    let mut server = Server::<Java>::start(launch.server().unwrap(), &[new], LONG).unwrap();
    let mut questions = Questions::new(&mut server, new, Libraries::default());
    let places = [(0, 0), (0, 5), (1, 0)].map(|(line, column)| Point { line, column }.of("A.java"));
    let mut lines = || {
        questions.definitions(places.iter()).unwrap();
        let log = std::fs::read_to_string(fake.work().join("target/log")).unwrap();
        let places = log.lines().map(|line| {
            let message: serde_json::Value = serde_json::from_str(line).unwrap();
            let place = &message["params"]["position"];
            format!("{}:{}", place["line"], place["character"])
        });
        places.collect::<Vec<_>>()
    };
    let (first, second) = (lines(), lines());
    assert_eq!(first[..2], ["0:0", "0:5"]);
    assert_eq!((first.len(), second.len()), (5, 8));
}

/// clangd keeps the state of the compiler for three files.
#[test]
fn a_server_has_no_more_open_files_than_it_can_keep() {
    let answers = r#"hear; say '{"id":0,"result":{"capabilities":{"positionEncoding":"utf-8"}}}'; hear
        while hear; do
            printf '%s\n' "$text" >> ../../target/log
            id=$(printf '%s' "$text" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
            if [ -n "$id" ]; then say '{"id":'"$id"',"result":{"contents":"text '"$id"'"}}'; fi
        done"#;
    let fake = Fake::new(answers, "");
    let launch = fake.launch();
    let new = &launch.place.new;
    for name in ["a.c", "b.c", "c.c", "d.c"] {
        std::fs::write(new.join(name), "int x;").unwrap();
    }
    let mut server = Server::<Clang>::start(launch.server().unwrap(), &[new], LONG).unwrap();
    let mut questions = Questions::new(&mut server, new, Libraries::default());
    let places = ["d.c", "a.c", "c.c", "b.c", "a.c"].map(|name| Point { line: 0, column: 4 }.of(name));
    let texts = questions.hovers(places.iter()).unwrap();
    let texts: Vec<String> = texts.into_iter().map(|hover| hover.unwrap().text().to_string()).collect();
    assert_eq!(texts, ["text 5", "text 1", "text 4", "text 3", "text 2"]);

    let log = std::fs::read_to_string(fake.work().join("target/log")).unwrap();
    let messages = log.lines().map(|line| {
        let message: serde_json::Value = serde_json::from_str(line).unwrap();
        let method = message["method"].as_str().unwrap().trim_start_matches("textDocument/").to_string();
        let file = message["params"]["textDocument"]["uri"]
            .as_str()
            .unwrap()
            .rsplit('/')
            .next()
            .unwrap()
            .to_string();
        format!("{method} {file}")
    });
    let wanted = [
        "didOpen a.c",
        "didOpen b.c",
        "didOpen c.c",
        "hover a.c",
        "hover c.c",
        "hover a.c",
        "hover b.c",
        "didClose a.c",
        "didOpen d.c",
        "hover d.c",
    ];
    assert_eq!(messages.collect::<Vec<_>>(), wanted);
}

#[test]
fn the_index_program_writes_its_file_or_gives_an_error() {
    let index = |script: &str| {
        let fake = Fake::new("", script);
        let launch = fake.launch();
        let mut indexer = Indexer::start(&launch, &launch.place.new).unwrap();
        indexer.finish().map(|file| std::fs::read_to_string(file).unwrap())
    };
    assert_eq!(index("echo \"$1 $2 $3 $5\" > \"$4\"").unwrap(), "scip . --output --config-path\n");
    assert_eq!(index("mkfifo \"$4\"").unwrap_err().to_string(), "rust-analyzer wrote no index");
    let error = index("echo 'no project' >&2; exit 1").unwrap_err().to_string();
    assert!(
        error.starts_with("rust-analyzer cannot make the index") && error.ends_with("no project"),
        "{error}"
    );
}
