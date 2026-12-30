//! The repository of a Semilla session: the git commands ([`git`]), the cache folder of the
//! repository ([`store`]), and the database of the store in that folder ([`db`]). The crate
//! depends on no crate that reads the records of a compiler.

// Each line that this crate prints goes through the escape of `semilla_core::text`, as each line
// of the program does: a control character of the repository never gets to the terminal.
macro_rules! eprintln {
    ($($arg:tt)*) => { std::eprintln!("{}", semilla_core::text::block(&format!($($arg)*))) };
}

pub mod db;
pub mod git;
pub mod store;
