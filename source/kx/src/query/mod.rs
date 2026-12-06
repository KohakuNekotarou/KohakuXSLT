//! The host's XPath: an expression compiled once and evaluated over a tree the host builds, its nodes numbered by
//! the host, so what the expression selects comes back as the host's own numbers.

mod tree;

pub use tree::{HostTree, HostTreeBuilder, HostTreeError};

#[cfg(test)]
mod tests_tree;
