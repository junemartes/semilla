use std::collections::BTreeSet;

use super::super::super::sources::{Libraries, Sources};
use super::super::super::tests::trees::tree;
use super::super::super::{Home, Place, Symbol};
use super::Asked;

const FILES: [(&str, &str); 4] = [
    ("A.java", "class A { }\n"),
    ("B.java", "class B { Changed first; }\n"),
    ("C.java", "class C { int a; int b; }\n"),
    ("Changed.java", "class Changed { }\n"),
];

/// The changed file is the first one, then the file with its name, and then the others.
#[test]
fn a_slow_server_gets_questions_about_the_files_of_the_change_first() {
    let folder = tree(&FILES);
    let sources = Sources::new(folder.path(), Libraries::default());
    let changed = BTreeSet::from(["Changed.java".to_string()]);
    let choose = |words: usize| {
        let mut asked = Asked::new(words);
        let files = FILES.map(|(path, _)| path.to_string()).to_vec();
        let files = asked.choose(&sources, files, &changed).unwrap();
        (files, asked.gaps.files)
    };
    let names = |names: &[&str]| names.iter().map(|name| (*name).to_string()).collect::<Vec<_>>();
    assert_eq!(choose(usize::MAX), (names(&["A.java", "B.java", "C.java", "Changed.java"]), 0));
    assert_eq!(choose(100), (names(&["Changed.java", "B.java", "A.java", "C.java"]), 0));
    assert_eq!(choose(4), (names(&["Changed.java", "B.java"]), 2));
}

/// A name of a file with a question can lead to a file with none. That file then has the
/// definition, so the page can show it.
#[test]
fn a_file_with_no_question_has_the_definitions_that_others_use() {
    let folder = tree(&FILES);
    let sources = Sources::new(folder.path(), Libraries::default());
    let mut asked = Asked::new(0);
    let place = Place {
        path: "C.java".to_string(),
        line: 1,
        column: 6,
    };
    asked.read(&sources, ["C.java"].into_iter()).unwrap();
    asked.by_place.insert(place.clone(), 0);
    asked.index.symbols.push(Symbol {
        home: Home::At {
            place,
            name: "C".to_string(),
        },
        ..Symbol::default()
    });
    asked.add_skipped();
    let names = &asked.index.files["C.java"].names;
    let found: Vec<_> = names.iter().map(|name| (name.line, name.first, name.last, name.definition)).collect();
    assert_eq!((found, asked.index.order), (vec![(1, 6, 7, true)], vec!["C.java".to_string()]));
}
