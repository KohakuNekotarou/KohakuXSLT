//! Kohaku XSLT: an XSLT 3.0 and XPath 3.1 processor, written without unsafe code and without other crates, so
//! that what it reads - XML and stylesheets from anywhere - cannot corrupt the memory of the program it runs in.
#![forbid(unsafe_code)]

pub mod api;
pub mod collation;
pub mod core;
pub mod format;
pub mod host;
pub mod job;
pub mod json;
pub mod query;
pub mod regex;
pub mod schematron;
pub mod serialize;
pub mod tree;
pub mod unicode;
pub mod xdm;
pub mod xml;
pub mod xpath;
pub mod xslt;

/// The library's name and version: "Kohaku XSLT <major>.<minor>.<patch>".
pub fn version() -> &'static str {
    concat!("Kohaku XSLT ", env!("CARGO_PKG_VERSION"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn version_is_named() {
        assert_eq!(super::version(), "Kohaku XSLT 0.1.0");
    }
}
