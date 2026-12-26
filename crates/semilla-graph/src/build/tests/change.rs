//! A small change with a checked intent file, and the facts of its project.

use semilla_transform::{Files, Mapping, ReviewOptions};
use semilla_view::{IntentView, StoredReview};
use serde_json::Value;

use crate::build::{Flows, GraphSource};
use crate::facts::{Facts, FileNames, Home, LibraryFile, LibraryItem, Local, Meaning, Name, Place, Symbol, TypeHome};
use crate::flow::{Span, Spot};

pub(super) const LIB: &str = "pub mod cart;
use crate::cart::Cart;

pub fn total(cart: &Cart) -> u32 {
    cart.sum()
}

impl Cart {
    pub fn double(&self) -> u32 {
        self.sum() * 2
    }
}
";
pub(super) const CART: &str = "pub struct Cart {
    pub prices: Vec<u32>,
}

impl Cart {
    pub fn sum(&self) -> u32 {
        self.prices.iter().sum()
    }
}
";
const VEC: &str = "/home/user-a/.rustup/toolchains/x/lib/rustlib/src/rust/library/alloc/src/vec/mod.rs";

pub(super) struct Change {
    pub(super) old: Files,
    pub(super) new: Files,
    pub(super) view: IntentView,
    pub(super) facts: Facts,
    pub(super) flows: Flows,
}

impl Change {
    pub(super) fn of(old: &[(&str, &str)], new: &[(&str, &str)], intent: &str) -> Self {
        let files = |texts: &[(&str, &str)]| {
            let manifest = ("Cargo.toml", "[package]\nname = \"shop\"\n");
            let texts = texts
                .iter()
                .chain([&manifest])
                .map(|(path, text)| ((*path).to_string(), (*text).to_string()));
            Files::from_texts(texts.collect())
        };
        let (old, new) = (files(old), files(new));
        let mapping = Mapping {
            old: &old,
            new: &new,
            text: intent,
        };
        let verdict = mapping.check();
        assert!(verdict.accepted(), "{}", verdict.report());
        let view = StoredReview { verdict: &verdict }.offline(ReviewOptions::default()).unwrap().view;
        Change {
            old,
            new,
            view,
            facts: Facts::default(),
            flows: Flows::default(),
        }
    }

    /// The function `total` adds one to the sum of the prices.
    pub(super) fn total() -> Self {
        let new = LIB.replacen("cart.sum()", "cart.sum() + 1", 1);
        let intent = "step \"Add one.\" { file \"src/lib.rs\" { in fn total { rewrite { cart.sum() } => { cart.sum() + 1 } } } }";
        Change::of(
            &[("src/lib.rs", LIB), ("src/cart.rs", CART)],
            &[("src/lib.rs", &new), ("src/cart.rs", CART)],
            intent,
        )
    }

    /// The names of the project of [`Change::total`], and one item of a library.
    pub(super) fn with_facts(mut self) -> Self {
        let [total, cart, sum, prices, vec] = [0, 1, 2, 3, 4].map(Meaning::Item);
        self.facts.symbols = vec![
            Change::symbol("shop total().", "pub fn total(cart: &Cart) -> u32"),
            Change::symbol("shop cart/Cart#", "pub struct Cart"),
            Change::symbol("shop cart/impl#[Cart]sum().", "pub fn sum(&self) -> u32"),
            Change::symbol("shop cart/Cart#prices.", "pub prices: Vec<u32>"),
            Symbol {
                home: Home::At {
                    place: Change::place(VEC, 2, 11),
                    name: "Vec".to_string(),
                },
                ..Change::symbol("alloc vec/Vec#", "pub struct Vec<T>")
            },
        ];
        let argument = Local {
            text: "cart: &Cart".to_string(),
            types: vec![TypeHome {
                name: "Cart".to_string(),
                place: Change::place("src/cart.rs", 1, 11),
            }],
        };
        let local = Meaning::Local(0);
        let lib = self.names(
            "src/lib.rs",
            &[
                (4, "total", total, true),
                (4, "cart", local, true),
                (4, "Cart", cart, false),
                (5, "cart", local, false),
                (5, "sum", sum, false),
            ],
        );
        let types = self.names(
            "src/cart.rs",
            &[
                (1, "Cart", cart, true),
                (2, "prices", prices, true),
                (2, "Vec", vec, false),
                (6, "sum", sum, true),
                (7, "prices", prices, false),
            ],
        );
        let lib = FileNames {
            names: lib,
            locals: [(0, argument)].into(),
        };
        let types = FileNames {
            names: types,
            ..FileNames::default()
        };
        self.facts.files = [("src/lib.rs".to_string(), lib), ("src/cart.rs".to_string(), types)].into();
        self.add_library_item();
        self
    }

    fn add_library_item(&mut self) {
        let text = "/// A list.\npub struct Vec<T> {\n    items: [T; 0],\n}\n";
        let file = LibraryFile {
            text: text.to_string(),
            names: FileNames::default(),
        };
        self.facts.library.files.insert(VEC.to_string(), file);
        self.facts.library.items.push(LibraryItem {
            path: VEC.to_string(),
            kind: "STRUCT".to_string(),
            name: "Vec".to_string(),
            lines: [1, 2, 4],
            bytes: [0, u32::try_from(text.len()).unwrap()],
            owner: None,
        });
    }

    fn symbol(id: &str, signature: &str) -> Symbol {
        Symbol {
            id: id.to_string(),
            signature: signature.to_string(),
            ..Symbol::default()
        }
    }

    fn place(path: &str, line: u32, column: u32) -> Place {
        Place {
            path: path.to_string(),
            line,
            column,
        }
    }

    /// The names at the first place of each word on its line of the new tree.
    fn names(&self, path: &str, names: &[(u32, &str, Meaning, bool)]) -> Vec<Name> {
        let lines: Vec<&str> = self.new.text(path).unwrap().lines().collect();
        let names = names.iter().map(|&(line, word, meaning, definition)| {
            let first = lines[line as usize - 1].find(word).unwrap();
            let [first, last] = [first, first + word.len()].map(|byte| u32::try_from(byte).unwrap());
            Name {
                line,
                first,
                last,
                meaning,
                definition,
            }
        });
        names.collect()
    }

    pub(super) fn source(&self) -> GraphSource<'_> {
        GraphSource {
            title: "A change",
            step: 1,
            view: &self.view,
            old: &self.old,
            new: &self.new,
            facts: &self.facts,
            flows: &self.flows,
        }
    }

    /// A file of the page.
    pub(super) fn json(&self, name: &str) -> Value {
        serde_json::from_str(&self.source().page().unwrap().files[name]).unwrap()
    }

    /// The card of a member.
    pub(super) fn member(&self, number: usize) -> Value {
        self.json("index.json")["members"][number].clone()
    }

    /// The name, the path, and the rows of each card.
    pub(super) fn cards(&self) -> Vec<(String, String, Value)> {
        let index = self.json("index.json");
        let text = |value: &Value| value.as_str().unwrap().to_string();
        let members = index["members"].as_array().unwrap().iter().filter(|member| !member[10].is_null());
        members
            .map(|member| {
                let file = usize::try_from(member[3].as_u64().unwrap()).unwrap();
                (text(&member[2]), text(&index["files"][file]["p"]), member[10].clone())
            })
            .collect()
    }

    /// The name, the file, and the line of each member, in the order of the numbers.
    pub(super) fn members(&self) -> Vec<(String, u64, u64)> {
        let index = self.json("index.json");
        let members = index["members"].as_array().unwrap().iter();
        members
            .map(|member| {
                (
                    member[2].as_str().unwrap().to_string(),
                    member[3].as_u64().unwrap(),
                    member[4].as_u64().unwrap(),
                )
            })
            .collect()
    }

    /// The text between two places. A place is a line and a count of characters with no white
    /// space.
    pub(super) fn span(first: (u32, u32), last: (u32, u32)) -> Span {
        let [first, last] = [first, last].map(|(line, at)| Spot { line, at });
        Span(first, last)
    }
}
