//! What the collector needs to know about one language server.

use serde_json::Value;

use super::hover::Hover;
use super::program::Program;

/// A language server.
pub(super) trait Tool {
    /// The name of the program in a message.
    const NAME: &'static str;

    /// The settings by the name of their section, for a server that asks for them.
    fn configuration() -> Value {
        Value::Null
    }

    /// The signature of the item or of the variable `name`, from the text about it.
    fn signature(hover: &Hover, name: &str) -> String;

    /// The documentation in the text about a name.
    fn documentation(hover: &Hover) -> Option<&str>;
}

impl Tool for Program {
    const NAME: &'static str = "rust-analyzer";

    fn signature(hover: &Hover, _: &str) -> String {
        hover.signature()
    }

    fn documentation(hover: &Hover) -> Option<&str> {
        hover.documentation()
    }
}
