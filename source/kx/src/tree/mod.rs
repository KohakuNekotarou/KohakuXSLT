//! The XDM tree: documents held in arrays, built from parser events, walked along the XPath axes.

pub mod axis;
pub mod builder;
pub mod document;
pub mod ids;
#[cfg(test)]
mod tests;

pub use axis::{Axis, AxisIter, iterate_axis, iterate_axis_nearest};
pub use builder::{TreeBuilder, parse_document, parse_document_at};
pub use document::{Document, Fingerprint, NameTable, NamespaceBinding, NodeKind, NodeName, NodeRef, PrefixCode, UriCode, compare_order, in_scope_bindings};
