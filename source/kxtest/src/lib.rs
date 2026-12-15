//! The W3C test-suite tools of Kohaku XSLT (the kxtest commands): reading w3c/qt3tests and w3c/xslt30-test, and
//! running and judging qt3tests, xslt30-test and the XML Schema test suite (w3c/xsdtests).
#![forbid(unsafe_code)]

pub mod catalog;
pub mod normtest;
pub mod qt3;
pub mod qt3run;
pub mod suite_xml;
pub mod x30run;
pub mod xsdrun;
#[cfg(test)]
mod xpath_icu_tests;
