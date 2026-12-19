//! Query: an XPath expression or an XQuery query compiled once and evaluated over a HostTree as often as the host
//! likes. What it selects comes back as Hits: the host's own number for a node of the tree, a string for anything
//! else.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use super::tree::HostTree;
use super::updates::{Updating, host_updates};
use crate::collation::Collations;
use crate::core::error::XPathError;
use crate::xdm::item::{Item, string_value};
use crate::xpath::resources::Resources;
use crate::serialize::{SerializationParams, serialize_metered};
use crate::xpath::{CompiledXPath, DynamicContext, Limits, StaticContext, compile_xpath, compile_xquery, describe_sequence, evaluate};

/// The stack an evaluation runs on: room for RunOptions::max_call_depth calls of function items one inside another,
/// and for the depth of the expression itself.
pub const EVALUATION_STACK: usize = 16 * 1024 * 1024;

/// The language of a query's text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Language {
    #[default]
    XPath,
    /// An XQuery 3.1 main module, which imports no modules (nothing is read from outside).
    XQuery,
}

/// What an expression is compiled with.
#[derive(Clone, Debug, Default)]
pub struct QueryOptions {
    /// The URI of the default collation (None: the Unicode codepoint collation); RunOptions::collations is where it is
    /// found when the expression is evaluated.
    pub default_collation: Option<String>,
    pub language: Language,
}

/// What an expression is evaluated with: the collations it can name, and its limits (0 for no time limit).
#[derive(Clone)]
pub struct RunOptions {
    pub collations: Arc<Collations>,
    /// The implicit timezone, in minutes east of UTC.
    pub implicit_timezone_minutes: i16,
    pub time_limit_ms: u32,
    pub max_sequence_length: usize,
    pub max_call_depth: u32,
    pub max_bytes: u64,
    /// The program's count of the bytes the calling thread holds (xpath::Limits::held), when it keeps one.
    pub held: Option<crate::xpath::HeldBytes>,
}

impl Default for RunOptions {
    fn default() -> Self {
        Self {
            collations: Arc::new(Collations::default()),
            implicit_timezone_minutes: 0,
            time_limit_ms: 0,
            max_sequence_length: 2_000_000,
            max_call_depth: 1_000,
            max_bytes: 1 << 30,
            held: None,
        }
    }
}

/// One item an expression gave: a node of the host's tree, by the host's number; anything else, as a string (a node
/// of another tree or an atomic value, its string value; a map, array or function, described). In XQuery a node of
/// another tree - one the query made - is Xml instead: the node serialized as XML, with no XML declaration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Hit {
    Node(u64),
    Value(String),
    Xml(String),
}

/// What compiling or evaluating an expression raised: its code (XPST0003, FOAR0001 ... or the library's own:
/// KXLM0001 to KXLM0005 its limits, KXIE0001 and KXIE0002 its own failure) and its place in the expression (from 1,
/// the column in characters; 0 when it has none).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueryError {
    pub code: String,
    pub message: String,
    pub line: u32,
    pub column: u32,
}

impl QueryError {
    pub(crate) fn new(code: &str, message: impl Into<String>) -> Self {
        Self { code: code.to_owned(), message: message.into(), line: 0, column: 0 }
    }
}

impl From<XPathError> for QueryError {
    fn from(e: XPathError) -> Self {
        Self { code: e.code, message: e.message, line: e.line, column: e.column }
    }
}

/// An XPath 3.1 expression or an XQuery 3.1 query, compiled. Its static context is the default one: the standard
/// functions and namespaces, no variables, no base URI.
#[derive(Clone)]
pub struct Query {
    compiled: Arc<CompiledXPath>,
    language: Language,
}

impl Query {
    /// Compiles text on the calling thread.
    pub fn compile(text: &str, options: &QueryOptions) -> Result<Self, QueryError> {
        let mut sc = StaticContext::default();
        if let Some(collation) = &options.default_collation {
            sc.default_collation.clone_from(collation);
        }
        let compiled = match options.language {
            Language::XPath => compile_xpath(text, &sc)?,
            Language::XQuery => compile_xquery(text, &sc, &Resources::none())?,
        };
        Ok(Self { compiled, language: options.language })
    }

    /// Whether the query's body is an updating expression (XQuery Update Facility 3.0): Query::evaluate refuses
    /// it (KXNI0001), Query::evaluate_updating gives its updates.
    pub fn is_updating(&self) -> bool {
        self.compiled.is_updating()
    }
}

/// The expression evaluated on the calling thread: nothing is read from outside (no files, no network, no
/// environment variables), and the evaluation stops when cancel becomes true.
pub(crate) fn run_here(query: &Query, tree: &HostTree, options: &RunOptions, cancel: Arc<AtomicBool>) -> Result<Vec<Hit>, QueryError> {
    Ok(run(query, tree, options, cancel, false)?.hits)
}

/// The same, with the updates it ends with checked and listed for the host (query::updates).
pub(crate) fn run_updating_here(query: &Query, tree: &HostTree, options: &RunOptions, cancel: Arc<AtomicBool>) -> Result<Updating, QueryError> {
    run(query, tree, options, cancel, true)
}

fn run(query: &Query, tree: &HostTree, options: &RunOptions, cancel: Arc<AtomicBool>, updating: bool) -> Result<Updating, QueryError> {
    let mut dc = DynamicContext::default();
    dc.resources = Arc::new(Resources::none());
    dc.collations = options.collations.clone();
    dc.implicit_timezone = options.implicit_timezone_minutes;
    dc.limits = Limits {
        max_sequence_length: options.max_sequence_length,
        time_limit_ms: options.time_limit_ms,
        cancel: Some(cancel),
        max_call_depth: options.max_call_depth,
        max_bytes: options.max_bytes,
        held: options.held,
        ..Limits::default()
    };
    dc.set_context_item(Item::Node(tree.root()));
    dc.applies_updates = updating;
    let items = evaluate(&query.compiled, &mut dc)?;
    let mut hits = Vec::with_capacity(items.len());
    for item in items {
        let hit = match &item {
            Item::Node(node) => match tree.id_of(node) {
                Some(id) => Hit::Node(id),
                None if query.language == Language::XQuery => {
                    let meter = dc.meter();
                    Hit::Xml(serialize_metered(std::slice::from_ref(&item), &SerializationParams::default(), &mut || dc.tick(), &meter)?)
                }
                None => Hit::Value(node.string_value()),
            },
            Item::Atomic(_) => Hit::Value(string_value(&item)?),
            Item::Map(_) | Item::Array(_) | Item::Function(_) => Hit::Value(describe_sequence(std::slice::from_ref(&item))),
        };
        // The strings made here are counted too (KXLM0003): many references to one large node are many strings.
        if let Hit::Value(s) | Hit::Xml(s) = &hit {
            dc.charge(s.len() as u64)?;
        }
        hits.push(hit);
    }
    let updates = std::mem::take(&mut dc.updates);
    Ok(Updating { hits, updates: host_updates(&updates, tree, &mut dc)? })
}
