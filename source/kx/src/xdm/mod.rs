//! XDM 3.1 values: the built-in atomic types, atomic values, items and sequences (maps, arrays and function items
//! among them), casting, XPath's operators on atomic values, and deep equality.

pub mod array;
pub mod binary;
pub mod cast;
pub mod datetime;
pub mod deep_equal;
pub mod duration;
pub mod function;
pub mod item;
pub mod map;
pub mod operators;
pub mod types;
#[cfg(test)]
mod tests_binary;
#[cfg(test)]
mod tests_cast;
#[cfg(test)]
mod tests_containers;
#[cfg(test)]
mod tests_deep_equal;
#[cfg(test)]
mod tests_item;
#[cfg(test)]
mod tests_operators;
