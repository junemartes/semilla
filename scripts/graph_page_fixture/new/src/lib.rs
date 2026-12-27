//! A small shelf for notes.
//!
//! ```
//! use shelf::{Render, Shelf};
//! let shelf = Shelf::parse("- [ ] 3 Water the <plants>");
//! assert_eq!(shelf.lines(), 1);
//! ```

mod note;
mod report;
mod shelf;
mod text;

pub use note::{Kind, Note};
pub use report::{summary, Summary};
pub use shelf::{Shelf, ShelfError};
pub use text::collapse;

/// A thing that has a text.
pub trait Render {
    /// The text of the thing.
    fn render(&self) -> String;

    /// The count of the lines. A thing can have a *faster* way.
    fn lines(&self) -> usize {
        self.render().lines().count()
    }
}

impl Render for Note {
    fn render(&self) -> String {
        self.to_string()
    }

    fn lines(&self) -> usize {
        1
    }
}

impl Render for Shelf {
    fn render(&self) -> String {
        self.iter().map(Render::render).collect::<Vec<_>>().join("\n")
    }
}
