//! The repository of a Semilla session: the git commands ([`git`]), the cache folder of the
//! repository ([`store`]), and the database of the store in that folder ([`db`]). The crate
//! depends on no crate that reads the records of a compiler.

pub mod db;
pub mod git;
pub mod store;
