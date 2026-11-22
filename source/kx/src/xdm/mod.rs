//! XDM 3.1 values: the built-in atomic types, atomic values, items and sequences, casting, and XPath's operators
//! on atomic values.

pub mod cast;
pub mod item;
pub mod operators;
pub mod types;
#[cfg(test)]
mod tests_cast;
#[cfg(test)]
mod tests_item;
#[cfg(test)]
mod tests_operators;
