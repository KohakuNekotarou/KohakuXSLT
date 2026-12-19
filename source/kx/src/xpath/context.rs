//! The static context an XPath expression is compiled in and the dynamic context it is evaluated in (XPath 3.1
//! section 2.1), and the focus an expression is evaluated with.

use std::any::Any;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use super::functions::FunctionLibrary;
use crate::collation::{Collation, Collations};
use super::resources::{Resources, TextResource};
use crate::core::decimal::Decimal;
use crate::core::error::XPathError;
use crate::format::number::DecimalFormat;
use crate::regex::Regex;
use crate::tree::{Document, NodeKind, NodeRef};
use crate::xdm::datetime::{DateTimeValue, REFERENCE_YEAR, civil_from_days};
use crate::xdm::item::{Item, QNameValue, Sequence, sequence_bytes};
use crate::xdm::map::MapItem;
use crate::xdm::types::XS_NAMESPACE;
use crate::xml::XML_NAMESPACE;

pub const FN_NAMESPACE: &str = "http://www.w3.org/2005/xpath-functions";
pub const MATH_NAMESPACE: &str = "http://www.w3.org/2005/xpath-functions/math";
pub const MAP_NAMESPACE: &str = "http://www.w3.org/2005/xpath-functions/map";
pub const ARRAY_NAMESPACE: &str = "http://www.w3.org/2005/xpath-functions/array";
pub const ERR_NAMESPACE: &str = "http://www.w3.org/2005/xqt-errors";
pub const XSI_NAMESPACE: &str = "http://www.w3.org/2001/XMLSchema-instance";
pub const CODEPOINT_COLLATION: &str = crate::collation::CODEPOINT;

#[derive(Clone, Debug)]
pub struct StaticContext {
    /// prefix -> namespace URI
    pub namespaces: BTreeMap<String, String>,
    /// "" is none.
    pub default_element_namespace: String,
    pub default_function_namespace: String,
    pub base_uri: String,
    /// The variables the host supplies, in the order DynamicContext::variables holds their values.
    pub variables: Vec<QNameValue>,
    /// The functions an expression may call by name; None: the core functions.
    pub functions: Option<Arc<FunctionLibrary>>,
    /// The statically known decimal formats; None: only the unnamed one, with XPath 3.1's default properties.
    pub decimal_formats: Option<Arc<DecimalFormats>>,
    /// The default collation (an absolute URI): what comparisons of strings and the functions called without a
    /// collation use. Whether it is supported is found when it is used (F&O 3.1 section 5.3.5).
    pub default_collation: String,
    /// XPath 1.0 compatibility mode (section 2.1.1): the conversions of XPath 1.0 for the arguments of static
    /// function calls, the operands of arithmetic and general comparisons (xpath::compat).
    pub compatibility: bool,
    /// The code of the error a call of a function that is not there raises when it is evaluated, where the host
    /// has it so for a function outside the fn namespace (XSLT 3.0 section 3.9.1); None: XPST0017 when the
    /// expression is compiled.
    pub missing_function: Option<&'static str>,
    /// The collations the host adds by name (DynamicContext::collations), which an XQuery default collation
    /// declaration may name besides the code point, HTML ASCII case-insensitive and UCA ones (XQST0038).
    pub collations: Option<Arc<crate::collation::Collations>>,
}

/// The statically known decimal formats (XPath 3.1 section 2.1.1): the unnamed one, and the named ones by
/// (namespace URI, local name). Whoever makes them checks each (DecimalFormat::check).
#[derive(Clone, Debug, Default)]
pub struct DecimalFormats {
    pub unnamed: DecimalFormat,
    pub named: BTreeMap<(String, String), DecimalFormat>,
}

/// xml, xs, xsi, fn, math, map, array and err bound; fn the default function namespace; no default element
/// namespace.
impl Default for StaticContext {
    fn default() -> Self {
        let namespaces = [
            ("xml", XML_NAMESPACE),
            ("xs", XS_NAMESPACE),
            ("xsi", XSI_NAMESPACE),
            ("fn", FN_NAMESPACE),
            ("math", MATH_NAMESPACE),
            ("map", MAP_NAMESPACE),
            ("array", ARRAY_NAMESPACE),
            ("err", ERR_NAMESPACE),
        ];
        Self {
            namespaces: namespaces.iter().map(|(p, u)| ((*p).to_owned(), (*u).to_owned())).collect(),
            default_element_namespace: String::new(),
            default_function_namespace: FN_NAMESPACE.to_owned(),
            base_uri: String::new(),
            variables: Vec::new(),
            functions: None,
            decimal_formats: None,
            default_collation: CODEPOINT_COLLATION.to_owned(),
            compatibility: false,
            missing_function: None,
            collations: None,
        }
    }
}

impl StaticContext {
    /// The URI bound to prefix ("" gives the default element namespace, which may be ""); None when it is not bound.
    pub fn resolve_prefix(&self, prefix: &str) -> Option<String> {
        if prefix.is_empty() {
            return Some(self.default_element_namespace.clone());
        }
        if prefix == "xml" {
            return Some(XML_NAMESPACE.to_owned());
        }
        self.namespaces.get(prefix).filter(|uri| !uri.is_empty()).cloned()
    }
}

#[derive(Clone, Debug)]
pub struct Limits {
    /// The most items one sequence (or map, or array) may hold (KXLM0001 beyond it).
    pub max_sequence_length: usize,
    /// How long one evaluation may run; 0 is no limit (KXLM0002 once it has passed).
    pub time_limit_ms: u32,
    /// When it is or becomes true, the evaluation stops (KXLM0002).
    pub cancel: Option<Arc<AtomicBool>>,
    /// The most calls of function items that may be under way at once, one inside another (KXLM0004 beyond it).
    /// Each level takes stack: the thread an evaluation runs on needs room for this many.
    pub max_call_depth: u32,
    /// The most bytes one evaluation may make - its sequences, maps, arrays and strings, roughly - counted from the
    /// start of its execution scope (KXLM0003 beyond it); 0 counts nothing.
    pub max_bytes: u64,
    /// The program's count of the bytes the calling thread holds, when it keeps one: with it, an evaluation that
    /// comes to hold HELD_TIMES times max_bytes more than its thread held when its execution scope began stops
    /// (KXLM0003) - whatever holds them (copies of values in variables and arguments, a tree being built, work in
    /// progress) and whether or not they were counted as made. The scope must stay on the thread it began on.
    pub held: Option<HeldBytes>,
    /// The most frames a regular expression's search may hold to come back to (KXLM0005 beyond it): a few tens
    /// of bytes each. A repetition of one character holds one; a repetition of a group, a few an iteration.
    pub max_regex_states: usize,
}

impl Limits {
    /// The program's count of what the calling thread holds, and the reading of it past which the thread holds too
    /// much, from what it holds now; None when nothing is counted.
    fn held_most(&self) -> Option<(HeldBytes, i64)> {
        let held = self.held.filter(|_| self.max_bytes != 0)?;
        let room = i64::try_from(self.max_bytes.saturating_mul(HELD_TIMES)).unwrap_or(i64::MAX);
        Some((held, held().saturating_add(room)))
    }
}

impl Default for Limits {
    fn default() -> Self {
        Self { max_sequence_length: 2_000_000, time_limit_ms: 0, cancel: None, max_call_depth: 1_000, max_regex_states: 2_000_000, max_bytes: 0, held: None }
    }
}

/// The context item, position and size an expression is evaluated with (XPath 3.1 section 2.1.2); no item: absent.
#[derive(Clone, Copy, Debug)]
pub struct Focus<'a> {
    pub item: Option<&'a Item>,
    pub position: usize,
    pub size: usize,
}

impl<'a> Focus<'a> {
    pub const ABSENT: Focus<'static> = Focus { item: None, position: 0, size: 0 };

    pub fn of(item: &'a Item, position: usize, size: usize) -> Self {
        Self { item: Some(item), position, size }
    }

    /// XPDY0002 when the context item is absent.
    pub fn context_item(&self) -> Result<&'a Item, XPathError> {
        self.item.ok_or_else(|| XPathError::new("XPDY0002", "the context item is absent"))
    }

    pub fn position(&self) -> Result<usize, XPathError> {
        self.item.map(|_| self.position).ok_or_else(|| XPathError::new("XPDY0002", "the context position is absent"))
    }

    pub fn size(&self) -> Result<usize, XPathError> {
        self.item.map(|_| self.size).ok_or_else(|| XPathError::new("XPDY0002", "the context size is absent"))
    }
}

/// What fn:trace writes its lines to.
pub type TraceSink = Box<dyn FnMut(&str) + Send>;

/// Steps of work between looks at the clock and the cancel flag.
const TICKS_PER_CHECK: u32 = 1024;

pub use crate::core::meter::{HELD_TIMES, HeldBytes, Meter};
pub(crate) use crate::core::meter::{bytes_limit_error, held_limit_error};

/// The value of an external variable: the evaluation's own, or one it shares with whoever keeps it (a stylesheet's
/// global variable, which every expression that names it would else take a copy of).
#[derive(Clone)]
pub enum VariableValue {
    Own(Sequence),
    Shared(Arc<Sequence>),
}

impl VariableValue {
    pub fn items(&self) -> &Sequence {
        match self {
            Self::Own(items) => items,
            Self::Shared(items) => items,
        }
    }

    /// The items, taken out where they are its own.
    pub fn into_items(self) -> Sequence {
        match self {
            Self::Own(items) => items,
            Self::Shared(items) => Arc::unwrap_or_clone(items),
        }
    }
}

impl Default for VariableValue {
    fn default() -> Self {
        Self::Own(Sequence::new())
    }
}

impl From<Sequence> for VariableValue {
    fn from(items: Sequence) -> Self {
        Self::Own(items)
    }
}

#[derive(Default)]
pub struct DynamicContext {
    /// The initial context item, at position 1 of 1; without it the context item is absent.
    initial: Option<Item>,
    /// The values of StaticContext::variables, in the same order.
    pub variables: Vec<VariableValue>,
    pub limits: Limits,
    /// Where fn:trace writes; nothing is written without it.
    pub trace: Option<TraceSink>,
    /// The implicit timezone in minutes east of UTC (F&O 3.1 section 15.6): what a date/time value without a
    /// timezone is compared and subtracted in. 0 (UTC) unless the host sets it.
    pub implicit_timezone: i16,
    /// The version of XML whose characters a string may hold (XML 1.0's unless the host says otherwise).
    pub xml_version: crate::core::xmlchars::XmlVersion,
    /// The local variables (for, let, some and every bind them), one evaluation's.
    slots: Vec<Sequence>,
    ticks: u32,
    /// The bytes the evaluation has made so far (Limits::max_bytes); its meters count into it.
    made: Arc<AtomicU64>,
    /// The count of what the scope's thread holds, and the reading of it past which the scope holds too much
    /// (Limits::held), from when the scope began; None when nothing is counted.
    held_most: Option<(HeldBytes, i64)>,
    /// Set by a reader of documents that stop_hook stopped for what the thread held.
    held_stopped: Arc<AtomicBool>,
    /// A limit passed where no error could be returned (charge_late): what the next tick returns.
    over: Option<XPathError>,
    deadline: Option<Instant>,
    /// Evaluations under way (one may start another).
    evaluations: u32,
    /// Calls of function items under way, one inside another.
    call_depth: u32,
    /// Calls of function items (call_function) under way: a host language's function may answer otherwise inside
    /// them (XSLT's current output URI is absent).
    item_calls: u32,
    /// Whether the call about to be made is invoke updating's (XQuery Update Facility 3.0 section 5.5): only that
    /// one may call an updating function item (XUDY0038); call_function takes it.
    pub(crate) invoke_updating: bool,
    /// The pending update list (XQuery Update Facility 3.0 section 3.1), in the order its primitives were made.
    pub(crate) updates: Vec<crate::xquery::update::Primitive>,
    /// Whether whoever runs the query applies the updates it ends with (job::xquery); else they are an error.
    pub(crate) applies_updates: bool,
    /// The seed fn:random-number-generator takes when it is given none, chosen once an evaluation.
    implicit_seed: Option<u64>,
    /// The current dateTime, read from the clock once an evaluation.
    current: Option<DateTimeValue>,
    /// The regular expressions compiled so far, by (pattern, flags): a few, emptied when full.
    regexes: HashMap<(String, String), Arc<Regex>>,
    /// What axis steps asked again and again whether a node is down them learned, by the step's number: a few,
    /// emptied when full.
    reaches: HashMap<u64, Reach>,
    /// The values of an XQuery prolog's global variables computed so far, by prolog and variable (None while one is
    /// being computed): one evaluation's.
    pub(crate) query_globals: HashMap<(u64, u32), Option<Sequence>>,
    /// What fn:doc and the other functions that read may read (files only, unless the host says otherwise).
    pub resources: Arc<Resources>,
    /// What fn:doc has read (or failed to), by absolute URI: the same URI is the same answer from then on.
    loaded_documents: HashMap<String, Result<Arc<Document>, String>>,
    /// What a host language makes of each document fn:doc and fn:collection give (XSLT strips whitespace text
    /// nodes), and what it made of them while it has been in effect: the same nodes each time.
    /// Each filter is known by a number, and what it made is kept under that number.
    document_filter: Option<DocumentFilter>,
    document_filter_id: usize,
    filtered_documents: HashMap<usize, HashMap<String, Arc<Document>>>,
    filtered_collections: HashMap<usize, HashMap<String, Sequence>>,
    /// What fn:unparsed-text and fn:json-doc have read (or failed to), by absolute URI, the same way.
    loaded_texts: HashMap<String, Result<Arc<TextResource>, String>>,
    /// The collations the evaluation can name (the host lends the UCA's implementation).
    pub collations: Arc<Collations>,
    /// The collations named so far, by absolute URI: a few, emptied when full.
    named_collations: HashMap<String, Arc<Collation>>,
    /// The resources a host language has written, by absolute URI, with the error reading one is: its code (XSLT's
    /// XTDE1500) and message.
    unreadable: HashMap<String, (&'static str, String)>,
    /// What a host language keeps for its own functions to reach (XSLT's transformation: current(), the global
    /// variables, the stylesheet functions' bodies).
    pub extension: Option<Arc<dyn Any + Send + Sync>>,
    /// What runs the transformations fn:transform asks for; without it the function is disabled (FOXT0004).
    pub transform_host: Option<Arc<dyn TransformHost>>,
    /// Transformations fn:transform runs under way, one inside another.
    transform_depth: u32,
}

/// What runs fn:transform's transformations (F&O 3.1 section 16.3.2): a host that has an XSLT processor.
pub trait TransformHost: Send + Sync {
    /// The map fn:transform returns for options. static_base is the static base URI of the call ("" when absent):
    /// the relative URIs among the options are resolved against it. The transformation runs in dc, inside the
    /// evaluation that called the function: its limits go on counting.
    fn transform(&self, options: &MapItem, static_base: &str, dc: &mut DynamicContext) -> Result<Sequence, XPathError>;
}

/// How deeply the transformations fn:transform runs may stand inside one another (KXLM0004 beyond it): each one
/// reads a stylesheet and runs it inside the call that asked for it.
pub const MAX_TRANSFORM_DEPTH: u32 = 16;

/// What one run of a host language keeps in the dynamic context for itself (DynamicContext::set_aside_scope).
pub(crate) struct OuterScope {
    unreadable: HashMap<String, (&'static str, String)>,
    document_filter: Option<DocumentFilter>,
    document_filter_id: usize,
    filtered_documents: HashMap<usize, HashMap<String, Arc<Document>>>,
    filtered_collections: HashMap<usize, HashMap<String, Sequence>>,
    item_calls: u32,
}

/// What a run of a host language (an XSLT transformation) has in the dynamic context for its functions to reach it
/// by. A function item that leaves the run for another - through fn:transform, either way - is called with it
/// (FunctionKind::Homed).
#[derive(Clone, Default)]
pub struct Home {
    pub extension: Option<Arc<dyn Any + Send + Sync>>,
    pub document_filter: Option<DocumentFilter>,
    pub document_filter_id: usize,
}

/// A document as a host language wants the documents fn:doc and fn:collection give (DynamicContext::document_filter).
pub type DocumentFilter = Arc<dyn Fn(Arc<Document>) -> Arc<Document> + Send + Sync>;

/// The most compiled regular expressions a dynamic context keeps.
const REGEXES_KEPT: usize = 64;
/// The most axis steps' reaches a dynamic context keeps.
const REACHES_KEPT: usize = 64;

/// What one axis step on following or preceding, asked whether a node is down it, has learned of one document
/// (expr_path's AxisStep::reach): how many nodes its walks have passed there, and, once that is as many as the
/// document holds, the bounds of the nodes it is after, found in one pass.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Reach {
    /// The document's number (Document::document_number); another's starts a new reach.
    pub document: u64,
    pub walked: u64,
    /// The last of those nodes' indexes (0 for none: the root is on neither axis) and the least of the indexes
    /// just past their subtrees (u32::MAX for none).
    pub bounds: Option<(u32, u32)>,
}
/// The most collations a dynamic context keeps.
const COLLATIONS_KEPT: usize = 64;

impl DynamicContext {
    /// The document at absolute_uri (XPath 3.1's available documents): one read before, one the host prepared, or
    /// one read through the resources' resolver and parsed (its external DTD and entities through the same
    /// resolver) - its base URI and document URI absolute_uri. static_base goes to the resolver (the rule about
    /// other machines). Why not, when there is none; the answer, either way, is kept.
    pub fn document(&mut self, absolute_uri: &str, static_base: &str) -> Result<Arc<Document>, String> {
        if let Some(doc) = self.filtered_documents.get(&self.document_filter_id).and_then(|made| made.get(absolute_uri)) {
            return Ok(doc.clone());
        }
        let answer = match self.loaded_documents.get(absolute_uri) {
            Some(answer) => answer.clone(),
            None => {
                let stop = self.stop_hook();
                let answer = self.resources.load_document_within(absolute_uri, static_base, stop.clone());
                if let Ok(doc) = &answer {
                    self.charge_late(doc.bytes());
                }
                // A reading that was stopped is no answer about the document.
                let stopped = self.held_stop_noted() || stop.is_some_and(|stop| stop());
                if answer.is_ok() || !stopped {
                    self.loaded_documents.insert(absolute_uri.to_owned(), answer.clone());
                }
                answer
            }
        };
        let (Ok(doc), Some(filter)) = (&answer, &self.document_filter) else {
            return answer;
        };
        let filtered = filter(doc.clone());
        // A filter that changes a document makes another.
        if !Arc::ptr_eq(&filtered, doc) {
            self.charge_late(filtered.bytes());
        }
        let doc = filtered;
        self.filtered_documents.entry(self.document_filter_id).or_default().insert(absolute_uri.to_owned(), doc.clone());
        Ok(doc)
    }

    /// Makes doc - a document the host read itself and handed over, as it is now - the document of its document URI
    /// while the document filter in effect stays: fn:doc then gives this very document (XDM 3.1 section 6.1.2),
    /// unless one of that URI is there already.
    pub fn adopt_document(&mut self, doc: &Arc<Document>) {
        if let Some(uri) = doc.document_uri() {
            self.filtered_documents.entry(self.document_filter_id).or_default().entry(uri.to_owned()).or_insert_with(|| doc.clone());
        }
    }

    /// Whether doc is a document read: one fn:doc or fn:collection gave, or the host handed over (XQuery Update
    /// applies its updates to such a document and hands it back; a tree the query made it drops).
    pub(crate) fn read_document(&self, doc: &Arc<Document>) -> bool {
        let read = |d: &Arc<Document>| Arc::ptr_eq(d, doc);
        let in_items = |items: &Sequence| items.iter().any(|i| matches!(i, Item::Node(n) if read(&n.doc)));
        self.loaded_documents.values().flatten().any(read)
            || self.filtered_documents.values().flat_map(HashMap::values).any(read)
            || self.filtered_collections.values().flat_map(HashMap::values).any(in_items)
            || self.resources.collections.values().any(in_items)
    }

    /// The items the host made the collection uri (None: there is none), its document nodes as document_filter
    /// makes them - the same ones each time.
    pub fn collection(&mut self, uri: &str) -> Option<Sequence> {
        if let Some(items) = self.filtered_collections.get(&self.document_filter_id).and_then(|made| made.get(uri)) {
            return Some(items.clone());
        }
        let items = self.resources.collections.get(uri)?.clone();
        let Some(filter) = &self.document_filter else {
            return Some(items);
        };
        let items: Sequence = items
            .into_iter()
            .map(|item| match &item {
                Item::Node(n) if n.index == 0 && n.kind() == NodeKind::Document => Item::Node(NodeRef::root(&filter(n.doc.clone()))),
                _ => item,
            })
            .collect();
        self.filtered_collections.entry(self.document_filter_id).or_default().insert(uri.to_owned(), items.clone());
        Some(items)
    }

    /// Puts filter in effect for the documents fn:doc and fn:collection give (forgetting what the one before made),
    /// and gives back the one before.
    pub fn set_document_filter(&mut self, filter: Option<DocumentFilter>) -> Option<DocumentFilter> {
        self.filtered_documents.clear();
        self.filtered_collections.clear();
        self.document_filter_id = 0;
        std::mem::replace(&mut self.document_filter, filter)
    }

    /// Puts in effect the filter known by the number id - the same filter each time the number is given - and gives
    /// back the one that was in effect, with its number. What each filter made is kept for it: a document is the
    /// same nodes each time under one number, and other nodes under another.
    /// doc as the document filter in effect makes it (XSLT strips whitespace), for a document read without
    /// DynamicContext::document (a part of a streamed one): doc itself when there is none.
    /// The filter in effect (set_document_filter), if any.
    pub fn document_filter(&self) -> Option<DocumentFilter> {
        self.document_filter.clone()
    }

    pub fn filtered(&self, doc: Arc<Document>) -> Arc<Document> {
        match &self.document_filter {
            Some(filter) => filter(doc),
            None => doc,
        }
    }

    pub fn swap_document_filter(&mut self, id: usize, filter: Option<DocumentFilter>) -> (usize, Option<DocumentFilter>) {
        (std::mem::replace(&mut self.document_filter_id, id), std::mem::replace(&mut self.document_filter, filter))
    }

    /// The text resource at absolute_uri (XPath 3.1's available text resources), its octets as they were the first
    /// time it was asked for in this context; why not, likewise.
    pub fn text_resource(&mut self, absolute_uri: &str, static_base: &str) -> Result<Arc<TextResource>, String> {
        if let Some(answer) = self.loaded_texts.get(absolute_uri) {
            return answer.clone();
        }
        let answer = self.resources.load_text(absolute_uri, static_base).map(Arc::new);
        if let Ok(text) = &answer {
            self.charge_late(text.bytes.len() as u64);
        }
        self.loaded_texts.insert(absolute_uri.to_owned(), answer.clone());
        answer
    }

    /// The initial focus: item, at position 1 of 1.
    pub fn set_context_item(&mut self, item: Item) {
        self.initial = Some(item);
    }

    pub(crate) fn initial_item(&self) -> Option<&Item> {
        self.initial.as_ref()
    }

    /// Puts item in place of the initial context item, and gives that back.
    pub(crate) fn replace_initial(&mut self, item: Option<Item>) -> Option<Item> {
        std::mem::replace(&mut self.initial, item)
    }

    /// The local variable in slot.
    pub(crate) fn slot(&mut self, slot: u32) -> &mut Sequence {
        &mut self.slots[slot as usize]
    }

    pub(crate) fn slot_value(&self, slot: u32) -> &Sequence {
        &self.slots[slot as usize]
    }

    /// Puts frame in place of the slots of the function being evaluated, and gives those back (a call of an inline
    /// function evaluates its body in a frame of its own).
    pub(crate) fn swap_slots(&mut self, frame: Vec<Sequence>) -> Vec<Sequence> {
        std::mem::replace(&mut self.slots, frame)
    }

    /// Counts a call of a function item beginning: KXLM0004 past Limits::max_call_depth. A call is a step of work:
    /// calls that call each other with no loop among them are stopped as a loop is.
    pub(crate) fn enter_call(&mut self) -> Result<(), XPathError> {
        if self.call_depth >= self.limits.max_call_depth {
            return Err(XPathError::new("KXLM0004", format!("function calls nest deeper than the limit of {}", self.limits.max_call_depth)));
        }
        self.tick()?;
        self.call_depth += 1;
        Ok(())
    }

    /// Counts a call of a function item ending.
    pub(crate) fn leave_call(&mut self) {
        self.call_depth = self.call_depth.saturating_sub(1);
    }

    /// Makes this context part of outer's execution scope, for evaluations that happen inside one of outer's (the
    /// static expressions of a stylesheet that fn:transform compiles): outer's limits and deadline, and its counts
    /// of transformations and calls under way, to go on from; the bytes made are counted in outer's one count.
    pub(crate) fn within(&mut self, outer: &DynamicContext) {
        self.limits = outer.limits.clone();
        self.deadline = outer.deadline;
        self.transform_depth = outer.transform_depth;
        self.call_depth = outer.call_depth;
        self.made = outer.made.clone();
        self.held_most = outer.held_most;
        self.held_stopped = outer.held_stopped.clone();
    }

    /// Counts a transformation fn:transform runs beginning: KXLM0004 past MAX_TRANSFORM_DEPTH.
    pub(crate) fn enter_transform(&mut self) -> Result<(), XPathError> {
        if self.transform_depth >= MAX_TRANSFORM_DEPTH {
            return Err(XPathError::new("KXLM0004", format!("fn:transform runs transformations inside one another deeper than the limit of {MAX_TRANSFORM_DEPTH}")));
        }
        self.transform_depth += 1;
        Ok(())
    }

    /// Counts a transformation fn:transform runs ending.
    pub(crate) fn leave_transform(&mut self) {
        self.transform_depth = self.transform_depth.saturating_sub(1);
    }

    /// Takes out what the host language's run under way keeps here for itself - the resources it has written, its
    /// document filter and the documents that made, the function item calls it is inside - so that another run (a
    /// transformation fn:transform asks for) starts without them; restore_scope puts them back. The current
    /// dateTime stays, and the limits go on counting: it is one execution scope.
    pub(crate) fn set_aside_scope(&mut self) -> OuterScope {
        OuterScope {
            unreadable: std::mem::take(&mut self.unreadable),
            document_filter: self.document_filter.take(),
            document_filter_id: std::mem::take(&mut self.document_filter_id),
            filtered_documents: std::mem::take(&mut self.filtered_documents),
            filtered_collections: std::mem::take(&mut self.filtered_collections),
            item_calls: std::mem::take(&mut self.item_calls),
        }
    }

    pub(crate) fn restore_scope(&mut self, scope: OuterScope) {
        self.unreadable = scope.unreadable;
        self.document_filter = scope.document_filter;
        self.document_filter_id = scope.document_filter_id;
        self.filtered_documents = scope.filtered_documents;
        self.filtered_collections = scope.filtered_collections;
        self.item_calls = scope.item_calls;
    }

    /// The home of the run under way.
    pub fn home(&self) -> Home {
        Home { extension: self.extension.clone(), document_filter: self.document_filter.clone(), document_filter_id: self.document_filter_id }
    }

    /// Puts home in the place of the run under way, for a call of one of its functions (a function item call);
    /// leave_home, given what this returns, puts the run back.
    pub(crate) fn enter_home(&mut self, home: &Home) -> (OuterScope, Option<Arc<dyn Any + Send + Sync>>) {
        let scope = self.set_aside_scope();
        self.document_filter = home.document_filter.clone();
        self.document_filter_id = home.document_filter_id;
        self.item_calls = 1;
        (scope, std::mem::replace(&mut self.extension, home.extension.clone()))
    }

    pub(crate) fn leave_home(&mut self, saved: (OuterScope, Option<Arc<dyn Any + Send + Sync>>)) {
        self.extension = saved.1;
        self.restore_scope(saved.0);
    }

    pub(crate) fn enter_item_call(&mut self) {
        self.item_calls += 1;
    }

    pub(crate) fn leave_item_call(&mut self) {
        self.item_calls = self.item_calls.saturating_sub(1);
    }

    /// Whether a call of a function item (a dynamic function call, a higher-order function's call) is under way.
    pub fn in_function_item_call(&self) -> bool {
        self.item_calls > 0
    }

    /// Whether the document or text resource at absolute_uri has been read in this context.
    pub fn has_read(&self, absolute_uri: &str) -> bool {
        self.loaded_documents.get(absolute_uri).is_some_and(Result::is_ok) || self.loaded_texts.get(absolute_uri).is_some_and(Result::is_ok)
    }

    /// Reading the resource at absolute_uri is the error code with message from now on (until allow_reading): the
    /// functions that read ask unreadable or check_readable first.
    pub fn forbid_reading(&mut self, absolute_uri: String, code: &'static str, message: String) {
        self.unreadable.insert(absolute_uri, (code, message));
    }

    /// Takes back what forbid_reading said of absolute_uri.
    pub fn allow_reading(&mut self, absolute_uri: &str) {
        self.unreadable.remove(absolute_uri);
    }

    /// The error code and message reading the resource at absolute_uri is, if forbid_reading made it one.
    pub fn unreadable(&self, absolute_uri: &str) -> Option<(&'static str, &str)> {
        self.unreadable.get(absolute_uri).map(|(code, message)| (*code, message.as_str()))
    }

    /// unreadable as an error.
    pub fn check_readable(&self, absolute_uri: &str) -> Result<(), XPathError> {
        match self.unreadable(absolute_uri) {
            Some((code, message)) => Err(XPathError::new(code, message)),
            None => Ok(()),
        }
    }

    /// The current dateTime (F&O 3.1 section 15.3): the clock read once for the whole evaluation (its execution scope),
    /// to the millisecond, in the implicit timezone and with it as its timezone.
    pub(crate) fn current_date_time(&mut self) -> DateTimeValue {
        if let Some(v) = &self.current {
            return v.clone();
        }
        let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        let local = i128::from(since.as_secs()) + i128::from(self.implicit_timezone) * 60;
        let (days, second_of_day) = (local.div_euclid(86_400), local.rem_euclid(86_400));
        let (year, month, day) = civil_from_days(days);
        let second = Decimal::parse(&format!("{}.{:03}", second_of_day % 60, since.subsec_millis())).unwrap_or_default();
        let v = DateTimeValue {
            year: i64::try_from(year).unwrap_or(REFERENCE_YEAR),
            month,
            day,
            hour: (second_of_day / 3600) as u8,
            minute: (second_of_day % 3600 / 60) as u8,
            second,
            timezone: Some(self.implicit_timezone),
        };
        self.current = Some(v.clone());
        v
    }

    /// The seed of fn:random-number-generator called without one: the same for the whole evaluation (its execution
    /// scope, F&O 3.1 section 1.7.4), chosen from the clock and a count of the seeds chosen so far, so that two
    /// evaluations seldom share it.
    pub(crate) fn implicit_seed(&mut self) -> u64 {
        *self.implicit_seed.get_or_insert_with(|| {
            static CHOSEN: AtomicU64 = AtomicU64::new(0);
            let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
            nanos ^ CHOSEN.fetch_add(0x9E37_79B9_7F4A_7C15, Ordering::Relaxed)
        })
    }

    /// Counts a step of work: every so often looks at the clock and the cancel flag (KXLM0002).
    pub fn tick(&mut self) -> Result<(), XPathError> {
        if let Some(e) = &self.over {
            return Err(e.clone());
        }
        self.check_held()?;
        self.ticks += 1;
        if self.ticks >= TICKS_PER_CHECK { self.check_time() } else { Ok(()) }
    }

    /// The regular expression pattern under flags, compiled (FORX0001, FORX0002), from the ones kept when it is
    /// there: a call in a loop or a predicate compiles its expression once.
    pub fn regex(&mut self, pattern: &str, flags: &str) -> Result<Arc<Regex>, XPathError> {
        let key = (pattern.to_owned(), flags.to_owned());
        if let Some(regex) = self.regexes.get(&key) {
            return Ok(regex.clone());
        }
        let regex = Arc::new(Regex::new(pattern, flags)?);
        if self.regexes.len() >= REGEXES_KEPT {
            self.regexes.clear();
        }
        self.regexes.insert(key, regex.clone());
        Ok(regex)
    }

    /// What the axis step numbered step has learned of document (by its number); a new reach when nothing.
    pub(crate) fn reach(&self, step: u64, document: u64) -> Reach {
        match self.reaches.get(&step) {
            Some(reach) if reach.document == document => *reach,
            _ => Reach { document, ..Reach::default() },
        }
    }

    pub(crate) fn set_reach(&mut self, step: u64, reach: Reach) {
        if self.reaches.len() >= REACHES_KEPT && !self.reaches.contains_key(&step) {
            self.reaches.clear();
        }
        self.reaches.insert(step, reach);
    }

    /// The collation absolute_uri names (FOCH0002 when there is none), from the ones kept when it is there.
    pub fn collation(&mut self, absolute_uri: &str) -> Result<Arc<Collation>, XPathError> {
        if absolute_uri == CODEPOINT_COLLATION {
            return Ok(Collation::codepoint());
        }
        if let Some(collation) = self.named_collations.get(absolute_uri) {
            return Ok(collation.clone());
        }
        let collation = self.collations.resolve(absolute_uri)?;
        if self.named_collations.len() >= COLLATIONS_KEPT {
            self.named_collations.clear();
        }
        self.named_collations.insert(absolute_uri.to_owned(), collation.clone());
        Ok(collation)
    }

    /// Counts bytes the evaluation makes: KXLM0003, counting nothing, when they would take it past
    /// Limits::max_bytes (0: nothing is counted).
    pub fn charge(&self, bytes: u64) -> Result<(), XPathError> {
        if self.limits.max_bytes == 0 {
            return Ok(());
        }
        self.meter().charge(bytes)
    }

    /// Counts bytes that are made already, where no error can be returned (a resource read and kept): past the limit
    /// the evaluation ends at its next tick.
    fn charge_late(&mut self, bytes: u64) {
        if let Err(e) = self.charge(bytes)
            && self.over.is_none()
        {
            self.over = Some(e);
        }
    }

    /// The limit passed where no error could be returned (charge_late), if one was: an evaluation that ends without
    /// another tick ends with it all the same.
    pub(crate) fn late(&self) -> Result<(), XPathError> {
        self.over.clone().map_or(Ok(()), Err)
    }

    /// A handle on this count, as the limit is now.
    pub fn meter(&self) -> Meter {
        Meter::new(self.made.clone(), self.limits.max_bytes)
    }

    /// Counts the bytes of items made (sequence_bytes); when nothing is counted, not even what they come to.
    pub fn charge_items(&self, items: &[Item]) -> Result<(), XPathError> {
        if self.limits.max_bytes == 0 {
            return Ok(());
        }
        self.charge(sequence_bytes(items))
    }

    /// The bytes the evaluation has made so far, as charge counted them.
    pub fn bytes_made(&self) -> u64 {
        self.made.load(Ordering::Relaxed)
    }

    /// How many more bytes the evaluation may make (u64::MAX when it counts none).
    pub(crate) fn bytes_left(&self) -> u64 {
        if self.limits.max_bytes == 0 { u64::MAX } else { self.limits.max_bytes.saturating_sub(self.bytes_made()) }
    }

    /// KXLM0001 when a sequence of length items would be too long.
    pub fn check_length(&self, length: usize) -> Result<(), XPathError> {
        if length > self.limits.max_sequence_length {
            return Err(self.too_long(&length.to_string()));
        }
        Ok(())
    }

    /// The KXLM0001 error for a sequence of `length` (written out) items.
    pub(crate) fn too_long(&self, length: &str) -> XPathError {
        XPathError::new("KXLM0001", format!("a sequence of {length} items is longer than the limit of {}", self.limits.max_sequence_length))
    }

    fn cancelled(&self) -> bool {
        self.limits.cancel.as_ref().is_some_and(|c| c.load(Ordering::Relaxed))
    }

    /// document for fn:doc and its kin: FODC0002 for one that cannot be read - KXLM0002 when what stopped the
    /// reading was the scope's cancel flag or its deadline, KXLM0003 when it was what the thread held.
    pub fn document_read(&mut self, absolute_uri: &str, static_base: &str) -> Result<Arc<Document>, XPathError> {
        match self.document(absolute_uri, static_base) {
            Ok(doc) => Ok(doc),
            Err(why) => {
                self.check_stopped()?;
                Err(XPathError::new("FODC0002", format!("cannot read {absolute_uri}: {why}")))
            }
        }
    }

    /// KXLM0003 when the scope's thread holds more than it may (Limits::held; nothing when the program keeps no
    /// count). One call: looked at with every step of work and every call, and wherever a value is read from
    /// where it is kept - the copy is what nothing counts as made.
    #[inline]
    pub fn check_held(&self) -> Result<(), XPathError> {
        match self.held_most {
            Some((held, most)) if held() > most => Err(held_limit_error(self.limits.max_bytes)),
            _ => Ok(()),
        }
    }

    /// What a reader of documents asks while it reads (ParseOptions::stop): whether the scope's cancel flag is set,
    /// its deadline has passed, or its thread holds more than it may - which a reader on that thread finds, and
    /// check_stopped says afterwards. None for a scope with none of the three.
    pub fn stop_hook(&self) -> Option<crate::xml::StopHook> {
        let (cancel, deadline, held, held_stopped) = (self.limits.cancel.clone(), self.deadline, self.held_most, self.held_stopped.clone());
        if cancel.is_none() && deadline.is_none() && held.is_none() {
            return None;
        }
        Some(Arc::new(move || {
            if held.is_some_and(|(held, most)| held() > most) {
                held_stopped.store(true, Ordering::Relaxed);
                return true;
            }
            cancel.as_ref().is_some_and(|c| c.load(Ordering::Relaxed)) || deadline.is_some_and(|d| Instant::now() > d)
        }))
    }

    /// Whether a reader was stopped for what the thread held: the evaluation ends with that at its next step, also
    /// where the failed reading is no error to its caller.
    fn held_stop_noted(&mut self) -> bool {
        let stopped = self.held_stopped.swap(false, Ordering::Relaxed);
        if stopped && self.over.is_none() {
            self.over = Some(held_limit_error(self.limits.max_bytes));
        }
        stopped
    }

    /// After a reading that asked stop_hook failed: why the scope stopped it, when it did - KXLM0003 for what its
    /// thread held, KXLM0002 for the cancel flag or the deadline.
    pub fn check_stopped(&mut self) -> Result<(), XPathError> {
        self.held_stop_noted();
        self.late()?;
        self.check_time()
    }

    /// Looks at the clock and the cancel flag now.
    pub fn check_time(&mut self) -> Result<(), XPathError> {
        self.ticks = 0;
        if self.cancelled() {
            return Err(XPathError::new("KXLM0002", "the evaluation was cancelled"));
        }
        if self.deadline.is_some_and(|d| Instant::now() > d) {
            return Err(XPathError::new("KXLM0002", format!("the evaluation ran past its time limit of {} ms", self.limits.time_limit_ms)));
        }
        Ok(())
    }

    /// Begins an evaluation with slot_count local slots: the slots of an evaluation under way, to give back to
    /// end_evaluation. The first evaluation starts the clock.
    pub(crate) fn begin_evaluation(&mut self, slot_count: u32) -> Result<Vec<Sequence>, XPathError> {
        if self.cancelled() {
            return Err(XPathError::new("KXLM0002", "the evaluation was cancelled"));
        }
        if self.evaluations == 0 {
            self.ticks = 0;
            self.made.store(0, Ordering::Relaxed);
            self.held_most = self.limits.held_most();
            self.held_stopped.store(false, Ordering::Relaxed);
            self.over = None;
            self.call_depth = 0;
            self.item_calls = 0;
            self.invoke_updating = false;
            self.updates.clear();
            self.transform_depth = 0;
            self.query_globals.clear();
            self.implicit_seed = None;
            self.current = None;
            self.deadline = (self.limits.time_limit_ms > 0).then(|| Instant::now() + Duration::from_millis(u64::from(self.limits.time_limit_ms)));
        }
        self.evaluations += 1;
        Ok(std::mem::replace(&mut self.slots, vec![Sequence::new(); slot_count as usize]))
    }

    /// Begins a host's run of many evaluations (an XSLT transformation): the evaluations inside it share one
    /// current dateTime, one implicit seed, one deadline and one count of work, as one execution scope.
    pub fn begin_outer(&mut self) -> Result<(), XPathError> {
        let saved = self.begin_evaluation(0)?;
        self.slots = saved;
        self.unreadable.clear();
        Ok(())
    }

    /// Ends what begin_outer began.
    pub fn end_outer(&mut self) {
        self.evaluations = self.evaluations.saturating_sub(1);
    }

    pub(crate) fn end_evaluation(&mut self, saved_slots: Vec<Sequence>) {
        self.slots = saved_slots;
        self.evaluations -= 1;
    }
}
