//! The index reader, on messages that the test makes.

use crate::facts::scip::Index;
use crate::facts::{FileNames, Local, Meaning, Name, Symbol};

/// A field with bytes: a text, an inner message, or a list of numbers. All sizes are small.
fn field(number: u8, bytes: &[u8]) -> Vec<u8> {
    let size = u8::try_from(bytes.len()).unwrap();
    assert!(size < 128, "a size of one byte");
    [&[number << 3 | 2, size], bytes].concat()
}

fn occurrence(range: &[u8], symbol: &str, roles: u8) -> Vec<u8> {
    field(2, &[field(1, range), field(2, symbol.as_bytes()), vec![3 << 3, roles]].concat())
}

fn information(symbol: &str, signature: &str) -> Vec<u8> {
    field(3, &[field(1, symbol.as_bytes()), field(7, &field(5, signature.as_bytes()))].concat())
}

fn document(path: &str, parts: &[Vec<u8>]) -> Vec<u8> {
    field(2, &[field(1, path.as_bytes()), parts.concat()].concat())
}

fn symbol(id: &str, signature: &str) -> Symbol {
    Symbol {
        id: id.to_string(),
        signature: signature.to_string(),
        ..Symbol::default()
    }
}

fn name(line: u32, first: u32, last: u32, meaning: Meaning, definition: bool) -> Name {
    Name {
        line,
        first,
        last,
        meaning,
        definition,
    }
}

/// A symbol gets its number at its first name. Its signature can be in a later document.
#[test]
fn the_index_gives_the_names_and_the_symbols() {
    let uses = document("src/a.rs", &[occurrence(&[4, 8, 11], "k f().", 0), occurrence(&[0, 3, 4], "k a().", 1)]);
    let defines = document("src/b.rs", &[occurrence(&[1, 3, 6], "k f().", 1), information("k f().", "fn f()")]);
    let index = Index::parse(&[uses, defines].concat()).unwrap();
    assert_eq!(index.symbols, [symbol("k f().", "fn f()"), symbol("k a().", "")]);
    assert_eq!(index.order, ["src/a.rs", "src/b.rs"]);
    let names = [name(5, 8, 11, Meaning::Item(0), false), name(1, 3, 4, Meaning::Item(1), true)];
    assert_eq!(index.files["src/a.rs"].names, names);
    assert_eq!(index.files["src/b.rs"].names, [name(2, 3, 6, Meaning::Item(0), true)]);
}

/// A variable belongs to its file.
#[test]
fn a_local_symbol_is_a_variable_of_its_file() {
    let parts = [occurrence(&[2, 8, 9], "local 7", 1), information("local 7", "let x: u8")];
    let index = Index::parse(&document("src/a.rs", &parts)).unwrap();
    let local = Local {
        text: "let x: u8".to_string(),
        types: Vec::new(),
    };
    let file = FileNames {
        names: vec![name(3, 8, 9, Meaning::Local(7), true)],
        locals: [(7, local)].into(),
    };
    assert_eq!(index.files["src/a.rs"], file);
    assert_eq!(index.symbols, []);
}

/// A range over two lines has four numbers. The last number is the last column.
#[test]
fn a_range_has_three_or_four_numbers() {
    let parts = [occurrence(&[2, 8, 3, 1], "k a.", 0), occurrence(&[], "k a.", 0)];
    let index = Index::parse(&document("src/a.rs", &parts)).unwrap();
    assert_eq!(index.files["src/a.rs"].names, [name(3, 8, 1, Meaning::Item(0), false)]);
}

/// A number has seven bits in each byte, and the low bits come first.
#[test]
fn a_large_line_number_has_more_than_one_byte() {
    let parts = [occurrence(&[0xac, 0x02, 0, 1], "k a.", 0)];
    let index = Index::parse(&document("src/a.rs", &parts)).unwrap();
    assert_eq!(index.files["src/a.rs"].names[0].line, 301);
}

#[track_caller]
fn refused(bytes: &[u8], cause: &str) {
    assert_eq!(Index::parse(bytes).unwrap_err().root_cause().to_string(), cause);
}

#[test]
fn bytes_with_a_different_form_give_an_error() {
    let document = document("src/a.rs", &[]);
    refused(&document[..document.len() - 1], "a message ends in a field");
    refused(&[2 << 3 | 2], "a message ends in a number");
    refused(&[0xff; 12], "a message ends in a number");
    refused(&[[0xff; 10].as_slice(), &[1]].concat(), "a number has more than 64 bits");
    refused(&[2 << 3 | 3], "a field has the form 3");
    refused(&[2 << 3, 5], "a field with a text or a message has a number");
    refused(&field(2, &field(2, &[])), "a document has no path");
}
