//! The XDM tree: documents held in arrays, built from parser events, walked along the XPath axes.

pub mod axis;
pub mod builder;
pub mod document;
pub mod ids;
pub mod stream;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_stream;

pub use axis::{Axis, AxisIter, iterate_axis, iterate_axis_nearest};
pub use builder::{TreeBuilder, parse_document, parse_document_at};
pub use document::{Document, Fingerprint, NameTable, NamespaceBinding, NodeKind, NodeName, NodeRef, PrefixCode, UriCode, compare_order, in_scope_bindings};
