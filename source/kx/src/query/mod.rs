//! The host's XPath and XQuery: an expression or a query compiled once and evaluated over a tree the host builds, its nodes numbered by
//! the host, so what the expression selects comes back as the host's own numbers.

mod run;
mod running;
mod tree;
mod updates;

pub use run::{EVALUATION_STACK, Hit, Language, Query, QueryError, QueryOptions, RunOptions};
pub use running::Running;
pub use tree::{HostTree, HostTreeBuilder, HostTreeError};
pub use updates::{InsertPlace, Piece, Update, Updating};

#[cfg(test)]
mod tests_hostile;
#[cfg(test)]
mod tests_query;
#[cfg(test)]
mod tests_running;
#[cfg(test)]
mod tests_tree;
