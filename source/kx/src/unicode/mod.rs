//! Unicode's algorithms on text the processor needs of its own: normalization (UAX #15).

pub mod normalize;
mod normalization_tables;
#[cfg(test)]
mod tests_normalize;

pub use normalize::{Form, canonical_combining_class, is_composing, normalize};
pub use normalization_tables::UNICODE_VERSION;
