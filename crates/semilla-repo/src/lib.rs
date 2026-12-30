//! The repository of a Semilla session: the git commands ([`git`]), the cache folder of the
//! repository ([`store`]), and the database of the store in that folder ([`db`]). The crate also
//! holds the items that the program shares with its compiled level: the list of the build
//! configurations of a step ([`configs`]), the test of the changed build code ([`buildcode`]),
//! the cargo metadata of a tree ([`metadata`]), the timing lines of a command ([`timing`]), and
//! the number conversions of the output ([`num`]). The crate depends on no crate that reads the
//! records of a compiler.

// Each line that this crate prints goes through the escape of `semilla_core::text`, as each line
// of the program does: a control character of the repository never gets to the terminal.
macro_rules! eprintln {
    ($($arg:tt)*) => { std::eprintln!("{}", semilla_core::text::block(&format!($($arg)*))) };
}

pub mod buildcode;
pub mod configs;
pub mod db;
pub mod git;
pub mod metadata;
pub mod num;
pub mod store;
pub mod timing;
