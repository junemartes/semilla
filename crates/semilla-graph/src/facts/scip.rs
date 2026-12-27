//! The index of a tree, in the SCIP format.
//!
//! The index has one document for each file. A document has the occurrences of the names, and the
//! signature of each symbol that it defines.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use anyhow::{Context, Result};

use super::wire::Fields;
use super::{FileNames, Local, Meaning, Name, Symbol};

/// The names of all files, and their symbols.
#[derive(Debug, Default)]
pub(super) struct Index {
    pub(super) symbols: Vec<Symbol>,
    pub(super) files: BTreeMap<String, FileNames>,
    /// The paths of the files in the order of the index.
    pub(super) order: Vec<String>,
    /// The number of each symbol in `symbols`.
    numbers: HashMap<String, u32>,
    /// The signature of each symbol that a document defines.
    signatures: HashMap<String, String>,
}

impl Index {
    pub(super) fn read(path: &Path) -> Result<Index> {
        let bytes = std::fs::read(path).with_context(|| format!("cannot read the index {}", path.display()))?;
        Index::parse(&bytes).context("the index of rust-analyzer does not have the SCIP format")
    }

    /// Reads the message `Index`. Its field 2 is a document.
    pub(super) fn parse(bytes: &[u8]) -> Result<Index> {
        let mut index = Index::default();
        Fields(bytes).try_for_each(|field| match field? {
            (2, document) => index.add_document(document.bytes()?),
            _ => Ok(()),
        })?;
        let Index { symbols, signatures, .. } = &mut index;
        for symbol in symbols {
            symbol.signature = signatures.remove(&symbol.id).unwrap_or_default();
        }
        Ok(index)
    }

    /// Reads the message `Document`: the field 1 is the path, 2 is an occurrence, and 3 is the
    /// information of a symbol.
    fn add_document(&mut self, bytes: &[u8]) -> Result<()> {
        let mut path = None;
        let mut file = FileNames::default();
        Fields(bytes).try_for_each(|field| {
            match field? {
                (1, text) => path = Some(text.text()?.to_string()),
                (2, occurrence) => file.names.extend(self.name(occurrence.bytes()?)?),
                (3, information) => self.add_signature(information.bytes()?, &mut file.locals)?,
                _ => {}
            }
            anyhow::Ok(())
        })?;
        let path = path.context("a document has no path")?;
        // A document with no name gives no fact.
        if file.names.is_empty() {
            return Ok(());
        }
        if !self.files.contains_key(&path) {
            self.order.push(path.clone());
        }
        let known = self.files.entry(path).or_default();
        known.names.append(&mut file.names);
        known.locals.append(&mut file.locals);
        Ok(())
    }

    /// Reads the message `Occurrence`: the field 1 is the range, 2 is the symbol, and 3 has the
    /// roles. The bit 1 of the roles marks a definition. An occurrence with no range is no name.
    fn name(&mut self, bytes: &[u8]) -> Result<Option<Name>> {
        let (mut range, mut symbol, mut roles) = (Vec::new(), "", 0);
        Fields(bytes).try_for_each(|field| {
            match field? {
                (1, list) => range = Fields(list.bytes()?).numbers()?,
                (2, text) => symbol = text.text()?,
                (3, number) => roles = number.number()?,
                _ => {}
            }
            anyhow::Ok(())
        })?;
        // A range is a line, a first column, and a last column. A range over more than one line
        // has the last line before the last column.
        let [line, first, .., last] = range[..] else {
            return Ok(None);
        };
        Ok(Some(Name {
            line: line.checked_add(1).context("a line number is too large")?,
            first,
            last,
            meaning: self.meaning(symbol)?,
            definition: roles & 1 == 1,
        }))
    }

    /// The meaning of a symbol text. A new symbol gets the next number.
    fn meaning(&mut self, symbol: &str) -> Result<Meaning> {
        if let Some(number) = local(symbol) {
            return Ok(Meaning::Local(number));
        }
        let new = |id| Symbol { id, ..Symbol::default() };
        self.number(symbol, new).map(Meaning::Item)
    }

    /// The number of the symbol with the text `id`. `new` makes a symbol that the index does not
    /// have.
    pub(super) fn number(&mut self, id: &str, new: impl FnOnce(String) -> Symbol) -> Result<u32> {
        if let Some(number) = self.numbers.get(id) {
            return Ok(*number);
        }
        let number = u32::try_from(self.symbols.len()).context("the index has too many symbols")?;
        self.numbers.insert(id.to_string(), number);
        self.symbols.push(new(id.to_string()));
        Ok(number)
    }

    /// True when the index has the symbol with the text `id`.
    pub(super) fn has(&self, id: &str) -> bool {
        self.numbers.contains_key(id)
    }

    /// Reads the message `SymbolInformation`: the field 1 is the symbol, and 7 is a document
    /// whose field 5 is the signature.
    fn add_signature(&mut self, bytes: &[u8], locals: &mut BTreeMap<u32, Local>) -> Result<()> {
        let (mut symbol, mut signature) = ("", "");
        Fields(bytes).try_for_each(|field| {
            match field? {
                (1, text) => symbol = text.text()?,
                (7, document) => {
                    let text = Fields(document.bytes()?).find(|field| !matches!(field, Ok((number, _)) if *number != 5));
                    signature = text.transpose()?.map_or(Ok(""), |(_, text)| text.text())?;
                }
                _ => {}
            }
            anyhow::Ok(())
        })?;
        match local(symbol) {
            Some(number) => {
                let text = signature.to_string();
                locals.insert(number, Local { text, types: Vec::new() });
            }
            None => {
                self.signatures.insert(symbol.to_string(), signature.to_string());
            }
        }
        Ok(())
    }
}

/// The number of a local symbol: `local 12`.
fn local(symbol: &str) -> Option<u32> {
    symbol.strip_prefix("local ")?.parse().ok()
}
