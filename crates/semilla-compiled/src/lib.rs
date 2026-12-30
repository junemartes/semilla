//! The compiled level of a check in the program: the oracle of the records of the driver
//! ([`oracle`]), the record store ([`recstore`]), the live records of a running build ([`live`]),
//! and the step results that the store keeps ([`stepmemo`]). The crate also holds the oracle of a
//! check that does not build each step ([`guard`]) and the note of the build configurations of a
//! report ([`confignote`]). Two modules serve only this crate: the one place of the builds of the
//! records (`place`), and the move of a stored body record to the places of a new tree
//! (`relocate`).

// Each line that this crate prints goes through the escape of `semilla_core::text`, as each line
// of the program does: a control character of the repository never gets to the terminal.
macro_rules! eprintln {
    ($($arg:tt)*) => { std::eprintln!("{}", semilla_core::text::block(&format!($($arg)*))) };
}

pub mod confignote;
pub mod guard;
pub mod level;
pub mod live;
pub mod oracle;
mod place;
pub mod recstore;
mod relocate;
pub mod stepmemo;
