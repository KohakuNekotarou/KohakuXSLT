//! Writing XML out: the xml output method of XSLT and XQuery Serialization, so far as the library needs it yet.

pub mod xml;
#[cfg(test)]
mod tests;

pub use xml::{SerializeOptions, XmlSerializer, emit_subtree, serialize_node};
