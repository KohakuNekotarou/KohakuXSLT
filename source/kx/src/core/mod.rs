//! What every part of the library uses: its errors, UTF-8, the character classes of XML, the numbers of XSD
//! (integers and decimals of any size, and the formats of doubles and floats), and URI references.

pub mod decimal;
pub mod double;
pub mod error;
pub mod integer;
pub mod meter;
pub mod uri;
pub mod utf8;
pub mod xmlchars;
#[cfg(test)]
mod tests_decimal;
#[cfg(test)]
mod tests_double;
#[cfg(test)]
mod tests_integer;
