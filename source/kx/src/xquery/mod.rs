//! XQuery 3.1: a module's syntax - its prolog, and its query body or library, the body's expressions read by the
//! XPath parser with XQuery's grammar (XQuery 3.1 Appendix A.1). What a query is made into and how it runs come later.

use crate::core::error::XPathError;
use crate::xpath::ast::{Ast, QName, SequenceType};

/// A main module or a library module as written.
#[derive(Debug, Default)]
pub struct Module {
    /// The version declared ("1.0", "3.0" or "3.1"), "" when none is.
    pub version: String,
    /// The encoding declared, "" when none is.
    pub encoding: String,
    /// A library module's prefix and target namespace; None for a main module.
    pub library: Option<(String, String)>,
    pub prolog: Vec<Decl>,
    /// A main module's query body.
    pub body: Option<Box<Ast>>,
}

/// One declaration or import of the prolog, where it starts (1-based, the column counting code points).
#[derive(Debug)]
pub struct Decl {
    pub kind: DeclKind,
    pub line: u32,
    pub column: u32,
}

#[derive(Debug)]
pub enum DeclKind {
    /// declare default element namespace, or (function) default function namespace
    DefaultNamespace { function: bool, uri: String },
    BoundarySpace { preserve: bool },
    DefaultCollation(String),
    BaseUri(String),
    Construction { preserve: bool },
    Ordering { ordered: bool },
    /// declare default order empty greatest / least
    EmptyOrder { greatest: bool },
    CopyNamespaces { preserve: bool, inherit: bool },
    /// declare decimal-format name, or (None) default decimal-format: its properties as written
    DecimalFormat { name: Option<QName>, properties: Vec<(String, String)> },
    Namespace { prefix: String, uri: String },
    /// prefix: "namespace p ="; default_element: "default element namespace"
    ImportSchema { prefix: Option<String>, default_element: bool, uri: String, locations: Vec<String> },
    ImportModule { prefix: Option<String>, uri: String, locations: Vec<String> },
    /// value: the value, or an external one's default value
    ContextItem { item_type: Option<SequenceType>, value: Option<Box<Ast>>, external: bool },
    /// annotations: Annotation nodes; value as ContextItem's
    Variable { annotations: Vec<Box<Ast>>, name: QName, seq_type: Option<SequenceType>, value: Option<Box<Ast>>, external: bool },
    /// function: an InlineFunction node (its Param children, then the body unless it is external)
    Function { annotations: Vec<Box<Ast>>, name: QName, function: Box<Ast>, external: bool },
    DeclareOption { name: QName, value: String },
    /// declare revalidation strict / lax / skip (XQuery Update Facility 3.0 section 4.1)
    Revalidation(String),
}

/// The syntax of an XQuery 3.1 main or library module; XPST0003 when text is not one (XQST0031 for a version
/// this processor does not have, XQST0087 for a malformed encoding name, XQST0090 for a character reference to
/// no XML character, XQST0118 for an end tag that does not match, XQST0022 for a namespace declaration attribute
/// with an enclosed expression). Line ends are normalized first (XQuery 3.1 A.2.3).
pub fn parse_xquery(text: &str) -> Result<Module, XPathError> {
    let text = if text.contains('\r') { text.replace("\r\n", "\n").replace('\r', "\n") } else { text.to_owned() };
    crate::xpath::parser::parse_xquery_module(&text)
}

pub(crate) mod apply;
pub(crate) mod constructors;
pub(crate) mod expressions;
pub(crate) mod flwor;
pub(crate) mod load;
pub(crate) mod output;
pub(crate) mod prolog;
pub(crate) mod update;

#[cfg(test)]
mod tests_constructors;
#[cfg(test)]
mod tests_eval;
#[cfg(test)]
mod tests_parser;
#[cfg(test)]
mod tests_prolog;
#[cfg(test)]
mod tests_modules;
#[cfg(test)]
mod tests_output;
#[cfg(test)]
mod tests_limits;
#[cfg(test)]
mod tests_update;
