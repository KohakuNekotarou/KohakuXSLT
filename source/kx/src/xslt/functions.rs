//! XSLT's own functions (XSLT 3.0 section 20) in the XPath function library a stylesheet's expressions are
//! compiled with: the core functions and these. They reach the transformation through the dynamic context's
//! extension (XsltState).

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use super::accumulators::AccumulatorState;
use super::eval::{Message, Transformer};
use super::group::Dynamic;
use super::keys::KeyIndex;
use super::number::{NumberTable, NumberTableKey};
use crate::core::error::XPathError;
use crate::xdm::item::{Item, Sequence};
use crate::xpath::context::FN_NAMESPACE;
use crate::xpath::functions::{FunctionDef, FunctionLibrary, core_functions, signature_type};

/// A global variable's state in a transformation.
pub(crate) enum GlobalSlot {
    Unevaluated,
    /// Being evaluated: a use now is a circularity (XTDE0640).
    Evaluating,
    Done(Arc<Sequence>),
}

/// The warnings given, and what each was given for (a mode, and the rule chosen among several or None for no rule):
/// one warning for each, however many items it happens with.
#[derive(Default)]
struct Warnings {
    lines: Vec<String>,
    given: HashSet<(usize, Option<usize>)>,
}

/// The state of one transformation, which XSLT's functions and the stylesheet functions reach through the dynamic
/// context: the transformation itself, the global variables' values, the messages written.
pub(crate) struct XsltState {
    pub(crate) transformer: Transformer,
    /// current(): the context item (if any) of each XPath expression being evaluated, innermost last.
    current: Mutex<Vec<Option<Item>>>,
    globals: Mutex<Vec<GlobalSlot>>,
    messages: Mutex<Vec<Message>>,
    warnings: Mutex<Warnings>,
    selections: Mutex<Selections>,
    /// The attribute sets being evaluated (section 9.11).
    attribute_sets: Mutex<Vec<usize>>,
    /// The XSLT parts of the dynamic context instructions set for what they contain (Dynamic), innermost last.
    dynamic: Mutex<Vec<Dynamic>>,
    key_indexes: Mutex<KeyIndexes>,
    /// The tables of numbers xsl:number made (super::number).
    number_tables: Mutex<HashMap<NumberTableKey, NumberTable>>,
    /// The results of the calls of deterministic stylesheet functions (new-each-time="no", cache="yes"): by the function's index
    /// and the key of its arguments (globals::call_key).
    results: Mutex<HashMap<(usize, Vec<String>), Sequence>>,
    outputs: Mutex<Outputs>,
    accumulators: Mutex<AccumulatorState>,
    /// The xsl:apply-templates (its address) that says Out::hole when evaluated; 0: none (stream_modes).
    hole: std::sync::atomic::AtomicUsize,
    /// The values a streamed xsl:source-document folded, by the address of the select they stand for
    /// (stream_project); folding: whether there are any.
    folds: Mutex<Vec<Folded>>,
    folding: std::sync::atomic::AtomicBool,
    /// The parameters (by name, and tunnel) the hole's xsl:apply-templates passed when the content reached it
    /// (set_hole_params).
    hole_params: Mutex<Option<HoleParams>>,
}

/// The parameters a hole's xsl:apply-templates passed: by name, and tunnel.
pub(super) type HoleParams = (Arc<super::eval::Params>, Arc<super::eval::Params>);

/// A folded select's address (Transformer::selected) and its value, or the error evaluating it raised.
pub(crate) type Folded = (usize, Result<Sequence, XPathError>);

/// The final result trees xsl:result-document made.
#[derive(Default)]
struct Outputs {
    /// In the order they were made, each with whether it is the principal result.
    list: Vec<(super::eval::SecondaryResult, bool)>,
    /// Their URIs (XTDE1490), with those of the results written to the host's ResultSink.
    uris: HashSet<String>,
    /// The URIs of the results written to the host's ResultSink, in the order they were begun.
    written: Vec<String>,
    /// How many xsl:try bodies are being evaluated: a result made in one may be discarded, so it is not written to the
    /// host as it is made.
    trying: usize,
}

/// A node's identity (expr_path::node_key).
pub(crate) type NodeKey = (u64, u64, i64);

/// The key indexes made, by key and the root of the tree (None: being made).
type KeyIndexes = HashMap<(usize, NodeKey), Option<Arc<KeyIndex>>>;

/// The nodes a selection pattern's equivalent expression selects in a tree (patterns::Matching::selected): by the
/// expression (its address in the stylesheet) and the root of the tree.
type Selections = HashMap<(usize, NodeKey), Arc<HashSet<NodeKey>>>;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl XsltState {
    pub(crate) fn new(transformer: Transformer) -> Self {
        let globals = transformer.stylesheet.globals.iter().map(|_| GlobalSlot::Unevaluated).collect();
        Self {
            transformer,
            dynamic: Mutex::new(Vec::new()),
            key_indexes: Mutex::new(HashMap::new()),
            number_tables: Mutex::new(HashMap::new()),
            current: Mutex::default(),
            globals: Mutex::new(globals),
            messages: Mutex::default(),
            warnings: Mutex::default(),
            selections: Mutex::default(),
            attribute_sets: Mutex::default(),
            results: Mutex::default(),
            outputs: Mutex::default(),
            accumulators: Mutex::default(),
            hole: std::sync::atomic::AtomicUsize::new(0),
            folds: Mutex::default(),
            folding: std::sync::atomic::AtomicBool::new(false),
            hole_params: Mutex::default(),
        }
    }

    /// Makes folds the values (or the errors their evaluation raised) that stand for their selects
    /// (Transformer::selected); the ones before are returned.
    pub(crate) fn set_folds(&self, folds: Vec<Folded>) -> Vec<Folded> {
        let mut held = self.folds.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        self.folding.store(!folds.is_empty(), std::sync::atomic::Ordering::Relaxed);
        std::mem::replace(&mut *held, folds)
    }

    /// The value folded for select, if one stands for it.
    pub(crate) fn folded(&self, select: &super::instructions::Expr) -> Option<Result<Sequence, XPathError>> {
        if !self.folding.load(std::sync::atomic::Ordering::Relaxed) {
            return None;
        }
        let address = std::sync::Arc::as_ptr(&select.xpath) as usize;
        let held = self.folds.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        held.iter().find(|(a, _)| *a == address).map(|(_, v)| v.clone())
    }

    /// Makes instruction the one that says Out::hole (None: no instruction); the one before is returned.
    pub(crate) fn set_hole(&self, instruction: Option<&super::instructions::Instr>) -> usize {
        self.hole.swap(instruction.map_or(0, |i| std::ptr::from_ref(i) as usize), std::sync::atomic::Ordering::Relaxed)
    }

    /// Puts back what set_hole returned.
    pub(crate) fn restore_hole(&self, before: usize) {
        self.hole.store(before, std::sync::atomic::Ordering::Relaxed);
    }

    /// Keeps the parameters the hole's xsl:apply-templates passed (None: none kept); the ones before are returned.
    pub(super) fn set_hole_params(&self, params: Option<HoleParams>) -> Option<HoleParams> {
        std::mem::replace(&mut *lock(&self.hole_params), params)
    }

    /// Whether instruction is the one that says Out::hole.
    pub(crate) fn is_hole(&self, instruction: &super::instructions::Instr) -> bool {
        self.hole.load(std::sync::atomic::Ordering::Relaxed) == std::ptr::from_ref(instruction) as usize
    }

    /// The trees accumulators apply to, the copies, the tables of values (super::accumulators).
    pub(crate) fn accumulators(&self) -> MutexGuard<'_, AccumulatorState> {
        lock(&self.accumulators)
    }

    /// A deterministic function's result for the key, if it was called with it.
    pub(crate) fn result_of(&self, key: &(usize, Vec<String>)) -> Option<Sequence> {
        lock(&self.results).get(key).cloned()
    }

    pub(crate) fn keep_result(&self, key: (usize, Vec<String>), value: Sequence) {
        lock(&self.results).insert(key, value);
    }

    /// Marks an attribute set as being evaluated: false when it already is.
    pub(crate) fn enter_attribute_set(&self, set: usize) -> bool {
        let mut sets = lock(&self.attribute_sets);
        if sets.contains(&set) {
            return false;
        }
        sets.push(set);
        true
    }

    pub(crate) fn leave_attribute_set(&self, set: usize) {
        let mut sets = lock(&self.attribute_sets);
        if let Some(i) = sets.iter().rposition(|&s| s == set) {
            sets.remove(i);
        }
    }

    /// The nodes remembered for a selection pattern's expression and a tree (see selections).
    pub(crate) fn selection(&self, key: &(usize, NodeKey)) -> Option<Arc<HashSet<NodeKey>>> {
        lock(&self.selections).get(key).cloned()
    }

    pub(crate) fn remember_selection(&self, key: (usize, NodeKey), nodes: Arc<HashSet<NodeKey>>) {
        lock(&self.selections).insert(key, nodes);
    }

    /// The value of global g if it has one; else it is marked as being evaluated (XTDE0640 when it already is).
    pub(crate) fn begin_global(&self, g: usize) -> Result<Option<Arc<Sequence>>, XPathError> {
        let mut globals = lock(&self.globals);
        match &globals[g] {
            GlobalSlot::Done(v) => Ok(Some(v.clone())),
            GlobalSlot::Evaluating => Err(XPathError::new("XTDE0640", format!("the global variable {} is defined in terms of itself", self.transformer.stylesheet.globals[g].name.local))),
            GlobalSlot::Unevaluated => {
                globals[g] = GlobalSlot::Evaluating;
                Ok(None)
            }
        }
    }

    /// Global g's evaluation has ended with value (None: with an error).
    pub(crate) fn end_global(&self, g: usize, value: Option<Arc<Sequence>>) {
        lock(&self.globals)[g] = value.map_or(GlobalSlot::Unevaluated, GlobalSlot::Done);
    }

    pub(crate) fn add_message(&self, message: Message) {
        lock(&self.messages).push(message);
    }

    pub(crate) fn take_messages(&self) -> Vec<Message> {
        std::mem::take(&mut *lock(&self.messages))
    }

    /// Gives the warning text makes, unless one was given for the same thing already.
    pub(crate) fn warn(&self, about: (usize, Option<usize>), text: impl FnOnce() -> String) {
        let mut warnings = lock(&self.warnings);
        if warnings.given.insert(about) {
            warnings.lines.push(text());
        }
    }

    pub(crate) fn take_warnings(&self) -> Vec<String> {
        std::mem::take(&mut lock(&self.warnings).lines)
    }
    /// An XPath expression's evaluation begins with item as its context item.
    pub(crate) fn push_current(&self, item: Option<Item>) {
        lock(&self.current).push(item);
    }

    /// The evaluation push_current began has ended.
    pub(crate) fn pop_current(&self) {
        lock(&self.current).pop();
    }

    fn current(&self) -> Option<Item> {
        lock(&self.current).last().cloned().flatten()
    }

    /// An instruction sets the XSLT parts of the dynamic context for what it contains, until pop_dynamic.
    pub(crate) fn push_dynamic(&self, d: Dynamic) {
        lock(&self.dynamic).push(d);
    }

    /// What push_dynamic set is over.
    pub(crate) fn pop_dynamic(&self) {
        lock(&self.dynamic).pop();
    }

    /// How deep the stacks instructions push and pop are now: current()'s, Dynamic's, the attribute sets being
    /// evaluated, the final result trees made (for restore_depths).
    pub(crate) fn depths(&self) -> [usize; 4] {
        [lock(&self.current).len(), lock(&self.dynamic).len(), lock(&self.attribute_sets).len(), lock(&self.outputs).list.len()]
    }

    /// The stacks cut back to depths, after an error caught (section 8.3): the final result trees made since are
    /// discarded, and their URIs given back.
    pub(crate) fn restore_depths(&self, [current, dynamic, sets, outputs]: [usize; 4]) -> Vec<String> {
        lock(&self.current).truncate(current);
        lock(&self.dynamic).truncate(dynamic);
        lock(&self.attribute_sets).truncate(sets);
        let mut made = lock(&self.outputs);
        let from = outputs.min(made.list.len());
        let discarded: Vec<String> = made.list.drain(from..).map(|(r, _)| r.uri).collect();
        for uri in &discarded {
            made.uris.remove(uri);
        }
        discarded
    }

    /// A final result tree xsl:result-document made (principal: the one for the base output URI); XTDE1490 for a URI
    /// written before.
    pub(crate) fn add_output(&self, result: super::eval::SecondaryResult, principal: bool) -> Result<(), XPathError> {
        let mut made = lock(&self.outputs);
        if !made.uris.insert(result.uri.clone()) {
            return Err(XPathError::new("XTDE1490", format!("two final result trees are written to {}", result.uri)));
        }
        made.list.push((result, principal));
        Ok(())
    }

    /// A result is written to the host's ResultSink at uri: XTDE1490 for a URI written before.
    pub(crate) fn claim_output(&self, uri: &str) -> Result<(), XPathError> {
        let mut made = lock(&self.outputs);
        if !made.uris.insert(uri.to_owned()) {
            return Err(XPathError::new("XTDE1490", format!("two final result trees are written to {uri}")));
        }
        made.written.push(uri.to_owned());
        Ok(())
    }

    /// Whether a result is written at uri already.
    pub(crate) fn output_claimed(&self, uri: &str) -> bool {
        lock(&self.outputs).uris.contains(uri)
    }

    /// The URIs of the results written to the host's ResultSink.
    pub(crate) fn take_written(&self) -> Vec<String> {
        std::mem::take(&mut lock(&self.outputs).written)
    }

    /// An xsl:try body begins (true) or ends (false) being evaluated.
    pub(crate) fn trying(&self, begins: bool) {
        let mut made = lock(&self.outputs);
        if begins { made.trying += 1 } else { made.trying -= 1 }
    }

    /// Whether an xsl:try body is being evaluated.
    pub(crate) fn in_try(&self) -> bool {
        lock(&self.outputs).trying > 0
    }

    /// The final result trees made, in the order they were made.
    pub(crate) fn take_outputs(&self) -> Vec<(super::eval::SecondaryResult, bool)> {
        let mut made = lock(&self.outputs);
        made.uris.clear();
        std::mem::take(&mut made.list)
    }

    /// The XSLT parts of the dynamic context now: all absent outside the instructions that set them.
    pub(crate) fn dynamic(&self) -> Dynamic {
        lock(&self.dynamic).last().cloned().unwrap_or_default()
    }

    /// The key index id names, if it is made (None: it is to be made now, until end_key); XTDE0640 while it is being
    /// made.
    pub(crate) fn begin_key(&self, id: (usize, NodeKey)) -> Result<Option<Arc<KeyIndex>>, XPathError> {
        let mut indexes = lock(&self.key_indexes);
        match indexes.get(&id) {
            Some(Some(index)) => Ok(Some(index.clone())),
            Some(None) => Err(XPathError::new("XTDE0640", "a key's index is needed in the course of making it (a circularity)")),
            None => {
                indexes.insert(id, None);
                Ok(None)
            }
        }
    }

    /// The table of numbers key names, if it is made.
    pub(crate) fn number_table(&self, key: &NumberTableKey) -> Option<NumberTable> {
        lock(&self.number_tables).get(key).cloned()
    }

    pub(crate) fn keep_number_table(&self, key: NumberTableKey, table: NumberTable) {
        lock(&self.number_tables).insert(key, table);
    }

    /// The key index begin_key began is made (None: it failed).
    pub(crate) fn end_key(&self, id: (usize, NodeKey), index: Option<Arc<KeyIndex>>) {
        let mut indexes = lock(&self.key_indexes);
        match index {
            Some(index) => {
                indexes.insert(id, Some(index));
            }
            None => {
                indexes.remove(&id);
            }
        }
    }
}

/// fn:key (section 20.2.2): the key the first argument names (XTDE1260), in the tree of the context node or of the
/// third argument - whose root is a document node (XTDE1270) - the nodes with the values asked for; with the third
/// argument, those in its subtree.
fn key_function(call: &mut crate::xpath::functions::CallContext<'_>, args: &mut [Sequence], instance: usize) -> Result<Sequence, XPathError> {
    let Some(state) = call.dynamic.extension.clone().and_then(|e| e.downcast::<XsltState>().ok()) else {
        return Err(XPathError::new("XTDE1260", "key() is called outside a transformation"));
    };
    let transformer = &state.transformer;
    let (uri, local) = eqname(&string_argument(args, 0)?, call, "XTDE1260", "")?;
    let Some(k) = transformer.stylesheet.keys.iter().position(|d| d.instance == instance && d.name.uri == uri && d.name.local == local) else {
        return Err(XPathError::new("XTDE1260", format!("no xsl:key declaration is named {local}")));
    };
    let top = match args.get(2).map(|a| a.first()) {
        Some(Some(Item::Node(n))) => n.clone(),
        Some(_) => return Err(XPathError::new("XTDE1270", "the third argument of key() is no node")),
        None => match call.focus.item {
            Some(Item::Node(n)) => n.clone(),
            _ => return Err(XPathError::new("XTDE1270", "key() is called with two arguments where there is no context node")),
        },
    };
    let mut root = top.clone();
    while let Some(parent) = root.parent() {
        root = parent;
    }
    if root.kind() != crate::tree::NodeKind::Document {
        return Err(XPathError::new("XTDE1270", "key() searches a tree whose root is no document node"));
    }
    let values: Vec<crate::xdm::item::Atomic> = args[1]
        .iter()
        .filter_map(|i| match i {
            Item::Atomic(a) if a.ty() == crate::xdm::types::Type::UntypedAtomic => Some(crate::xdm::item::Atomic::string(a.canonical())),
            Item::Atomic(a) => Some(a.clone()),
            _ => None,
        })
        .collect();
    let values = if transformer.stylesheet.keys[k].strings { super::keys::as_strings(values) } else { values };
    let tz = call.dynamic.implicit_timezone;
    let mut ctx = super::eval::Ctx { dc: call.dynamic, frame: Vec::new(), item: None, position: 0, size: 0, mode: transformer.stylesheet.default_mode, rule: None, tunnel: Arc::new(Vec::new()), passing: Arc::new(Vec::new()), state: state.clone(), breaking: false };
    let index = transformer.key_index(k, &root, &mut ctx)?;
    let mut nodes = index.lookup(&values, tz)?;
    if args.len() == 3 && top != root {
        nodes.retain(|n| {
            let mut x = Some(n.clone());
            while let Some(y) = x {
                if y == top {
                    return true;
                }
                x = y.parent();
            }
            false
        });
    }
    Ok(nodes.into_iter().map(Item::Node).collect())
}

/// fn:document (section 20.1): each string resolved against the second argument's base URI, else the static base URI;
/// each node's value against the second argument's, else its own; XTDE1162 without one, XPTY0004 for another kind of
/// value. A fragment identifier selects the element of that ID (XTDE1160 for another kind). The nodes in document
/// order, each once.
fn document_function(call: &mut crate::xpath::functions::CallContext<'_>, args: &mut [Sequence]) -> Result<Sequence, XPathError> {
    use crate::xdm::types::Type;
    let given_base = match args.get(1).and_then(|a| a.first()) {
        Some(Item::Node(n)) => Some(crate::xpath::fn_doc::base_uri_of(call, n)?),
        _ => None,
    };
    let static_base = (!call.site.base_uri.is_empty()).then(|| call.site.base_uri.clone());
    let mut references: Vec<(String, Option<String>)> = Vec::new();
    for item in &args[0] {
        let (atoms, own_base) = match item {
            Item::Node(n) => {
                let mut atoms = Sequence::new();
                crate::xdm::item::atomize(item, &mut atoms)?;
                (atoms, crate::xpath::fn_doc::base_uri_of(call, n)?)
            }
            other => (vec![other.clone()], static_base.clone()),
        };
        let base = given_base.clone().unwrap_or(own_base);
        for atom in atoms {
            match &atom {
                Item::Atomic(a) if [Type::String, Type::AnyUri, Type::UntypedAtomic].iter().any(|t| a.ty().is_subtype_of(*t)) => references.push((a.canonical(), base.clone())),
                _ => return Err(XPathError::new("XPTY0004", "document() takes strings, URIs and untyped values, and nodes whose values are those")),
            }
        }
    }
    let mut nodes = Sequence::new();
    for (text, base) in references {
        call.dynamic.tick()?;
        let (reference, fragment) = match text.split_once('#') {
            Some((r, f)) => (r, Some(f)),
            None => (text.as_str(), None),
        };
        let absolute = if crate::core::uri::is_absolute(reference) {
            reference.to_owned()
        } else {
            let unresolved = || XPathError::new("XTDE1162", format!("\"{text}\" is relative, and there is no base URI to resolve it against"));
            let base = base.as_deref().filter(|b| !b.is_empty()).ok_or_else(unresolved)?;
            crate::core::uri::resolve_reference(reference, base).ok_or_else(unresolved)?
        };
        call.dynamic.check_readable(&absolute)?;
        let doc = call.dynamic.document_read(&absolute, &call.site.base_uri)?;
        match fragment {
            None => nodes.push(Item::Node(crate::tree::NodeRef::root(&doc))),
            Some(id) if crate::core::xmlchars::is_ncname(id) => {
                if let Some(e) = doc.id_index().element_with_id(id) {
                    nodes.push(Item::Node(crate::tree::NodeRef::node(&doc, e)));
                }
            }
            Some(f) => return Err(XPathError::new("XTDE1160", format!("#{f} is not a fragment identifier this processor reads (it reads an ID)"))),
        }
    }
    Ok(crate::xpath::expr_path::into_document_order(nodes))
}

/// The XSLT parts of the dynamic context a call of an XSLT function sees: none by a dynamic function call (an
/// invocation construct, sections 14.2, 15.6), nor outside a transformation.
fn dynamic_of(call: &crate::xpath::functions::CallContext<'_>) -> Dynamic {
    if call.dynamic_call { Dynamic::default() } else { state(call.dynamic).map(XsltState::dynamic).unwrap_or_default() }
}

fn no_merge_group() -> XPathError {
    XPathError::new("XTDE3480", "current-merge-group() is called where there is no current merge group")
}

pub(super) fn state(dc: &crate::xpath::DynamicContext) -> Option<&XsltState> {
    dc.extension.as_deref().and_then(|e| e.downcast_ref::<XsltState>())
}

/// The system properties (section 20.4.4), all in the XSLT namespace: name and value.
pub(super) const SYSTEM_PROPERTIES: &[(&str, &str)] = &[
    ("version", "3.0"),
    ("vendor", "Kohaku"),
    ("vendor-url", "https://github.com/KohakuNekotarou/KohakuXSLT"),
    ("product-name", "Kohaku XSLT"),
    ("product-version", env!("CARGO_PKG_VERSION")),
    ("is-schema-aware", "no"),
    ("supports-serialization", "yes"),
    ("supports-backwards-compatibility", "yes"),
    ("supports-namespace-axis", "yes"),
    ("supports-streaming", "yes"),
    ("supports-dynamic-evaluation", "yes"),
    ("supports-higher-order-functions", "yes"),
    ("xpath-version", "3.1"),
    ("xsd-version", "1.1"),
];

/// An EQName's (namespace URI, local name), a prefix resolved in the call's static context, an unprefixed name in
/// default_uri (code: the error for what is not one, or an unbound prefix).
pub(super) fn eqname(text: &str, call: &crate::xpath::functions::CallContext<'_>, code: &str, default_uri: &str) -> Result<(String, String), XPathError> {
    let text = text.trim();
    let bad = || XPathError::new(code, format!("\"{text}\" is not an EQName in scope"));
    if let Some((uri, local)) = text.strip_prefix("Q{").and_then(|t| t.split_once('}')) {
        return if crate::core::xmlchars::is_ncname(local) { Ok((uri.to_owned(), local.to_owned())) } else { Err(bad()) };
    }
    let (prefix, local) = text.split_once(':').unwrap_or(("", text));
    if !crate::core::xmlchars::is_ncname(local) || (text.contains(':') && !crate::core::xmlchars::is_ncname(prefix)) {
        return Err(bad());
    }
    let uri = if prefix.is_empty() { default_uri.to_owned() } else { call.site.namespaces.resolve(prefix).ok_or_else(bad)? };
    Ok((uri, local.to_owned()))
}

/// The string argument of a call (the empty string for the empty sequence).
pub(super) fn string_argument(args: &[Sequence], i: usize) -> Result<String, XPathError> {
    Ok(args[i].first().map(crate::xdm::item::string_value).transpose()?.unwrap_or_default())
}

fn boolean(value: bool) -> Sequence {
    vec![Item::Atomic(crate::xdm::item::Atomic::boolean(value))]
}

/// The names of XML Schema's built-in types that are not atomic (section 3.14).
const OTHER_BUILT_IN_TYPES: &[&str] = &["anyType", "anySimpleType", "untyped", "NMTOKENS", "IDREFS", "ENTITIES"];

/// fn:function-available (section 20.2.1): whether the call's static context has a function of that name (with that
/// arity); an unprefixed name is in the standard function namespace (XTDE1400).
fn function_available(call: &mut crate::xpath::functions::CallContext<'_>, args: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let (uri, local) = eqname(&string_argument(args, 0)?, call, "XTDE1400", FN_NAMESPACE)?;
    let library = call.site.library.as_deref().unwrap_or_else(|| core_functions());
    let available = match args.get(1).and_then(|a| a.first()) {
        Some(Item::Atomic(arity)) => {
            let arity = arity.as_integer().map(ToString::to_string).unwrap_or_default();
            arity.parse::<usize>().is_ok_and(|n| library.find(&uri, &local, n).is_some())
        }
        _ => library.has_name(&uri, &local),
    };
    Ok(boolean(available))
}

/// The library of the static expressions (section 9.7): the core functions, system-property(),
/// available-system-properties(), function-available(), element-available() and type-available().
pub(crate) fn static_library() -> Arc<FunctionLibrary> {
    static LIBRARY: OnceLock<Arc<FunctionLibrary>> = OnceLock::new();
    LIBRARY
        .get_or_init(|| {
            let mut lib = core_functions().clone();
            add_static_functions(&mut lib);
            Arc::new(lib)
        })
        .clone()
}

fn add_static_functions(lib: &mut FunctionLibrary) {
    let def = |local: &str, params: &[&str], result: &str, implementation: crate::xpath::functions::FunctionImpl| FunctionDef {
        uri: FN_NAMESPACE.to_owned(),
        local: local.to_owned(),
        params: params.iter().map(|p| signature_type(p)).collect(),
        result: signature_type(result),
        variadic: false,
        updating: false,
        implementation,
    };
    lib.add(def(
        "system-property",
        &["xs:string"],
        "xs:string",
        Box::new(|call, args| {
            let (uri, local) = eqname(&string_argument(args, 0)?, call, "XTDE1390", "")?;
            let value = if uri == super::XSLT_NAMESPACE { SYSTEM_PROPERTIES.iter().find(|(n, _)| *n == local).map_or("", |(_, v)| *v) } else { "" };
            Ok(vec![Item::Atomic(crate::xdm::item::Atomic::string(value))])
        }),
    ));
    lib.add(def(
        "available-system-properties",
        &[],
        "xs:QName*",
        Box::new(|_, _| {
            let name = |local: &str| crate::xdm::item::QNameValue { prefix: "xsl".into(), uri: super::XSLT_NAMESPACE.into(), local: local.into() };
            Ok(SYSTEM_PROPERTIES.iter().map(|(n, _)| Item::Atomic(crate::xdm::item::Atomic::qname(name(n)))).collect())
        }),
    ));
    lib.add(def("function-available", &["xs:string"], "xs:boolean", Box::new(function_available)));
    lib.add(def("function-available", &["xs:string", "xs:integer"], "xs:boolean", Box::new(function_available)));
    // element-available (section 20.2.2): an XSLT element this processor implements, or its one extension
    // instruction (exsl:document).
    lib.add(def(
        "element-available",
        &["xs:string"],
        "xs:boolean",
        Box::new(|call, args| {
            // An unprefixed name is in the default namespace in scope, kept under "" (Compiler::static_context).
            let default = call.site.namespaces.bindings.get("").cloned().unwrap_or_default();
            let (uri, local) = eqname(&string_argument(args, 0)?, call, "XTDE1440", &default)?;
            Ok(boolean((uri == super::XSLT_NAMESPACE && super::compile::element_implemented(&local)) || (uri == EXSLT_COMMON_NAMESPACE && local == "document")))
        }),
    ));
    // type-available (section 20.2.3): the built-in types (section 3.14).
    lib.add(def(
        "type-available",
        &["xs:string"],
        "xs:boolean",
        Box::new(|call, args| {
            let (uri, local) = eqname(&string_argument(args, 0)?, call, "XTDE1428", "")?;
            let built_in = crate::xdm::types::Type::named(&local).is_some() || OTHER_BUILT_IN_TYPES.contains(&local.as_str());
            Ok(boolean(uri == crate::xdm::types::XS_NAMESPACE && built_in))
        }),
    ));
}

/// The functions of section G.2 that read what instructions and declarations set up (the current group, the current
/// merge group, the keys), fn:document, and those whose instructions and declarations are still to come. With no
/// xsl:analyze-string or xsl:accumulator to compile, what those would set up is absent - the errors and value the
/// specification gives then; the others are not implemented yet (KXNI0001).
fn add_functions_to_come(lib: &mut FunctionLibrary) {
    let mut add = |local: &str, params: &[&str], result: &str, implementation: crate::xpath::functions::FunctionImpl| {
        lib.add(FunctionDef {
            uri: FN_NAMESPACE.to_owned(),
            local: local.to_owned(),
            params: params.iter().map(|p| signature_type(p)).collect(),
            result: signature_type(result),
            variadic: false,
            updating: false,
            implementation,
        });
    };
    // Sections 14.2, 15.6.
    add(
        "current-group",
        &[],
        "item()*",
        Box::new(|call, _| match dynamic_of(call).group {
            Some(g) => Ok(g.items.clone()),
            None => Err(XPathError::new("XTDE1061", "current-group() is called where there is no current group")),
        }),
    );
    add(
        "current-grouping-key",
        &[],
        "xs:anyAtomicType*",
        Box::new(|call, _| dynamic_of(call).group.and_then(|g| g.key.clone()).ok_or_else(|| XPathError::new("XTDE1071", "current-grouping-key() is called where there is no current grouping key"))),
    );
    add(
        "current-merge-group",
        &[],
        "item()*",
        Box::new(|call, _| match dynamic_of(call).merge {
            Some(m) => Ok(m.items.concat()),
            None => Err(no_merge_group()),
        }),
    );
    add(
        "current-merge-group",
        &["xs:string"],
        "item()*",
        Box::new(|call, args| {
            let m = dynamic_of(call).merge.ok_or_else(no_merge_group)?;
            let name = crate::xdm::item::string_value(&args[0][0])?;
            match m.names.iter().position(|n| n.as_deref() == Some(name.as_str())) {
                Some(i) => Ok(m.items[i].clone()),
                None => Err(XPathError::new("XTDE3490", format!("no xsl:merge-source of the xsl:merge is named \"{name}\""))),
            }
        }),
    );
    add(
        "current-merge-key",
        &[],
        "xs:anyAtomicType*",
        Box::new(|call, _| dynamic_of(call).merge.map(|m| m.key.clone()).ok_or_else(|| XPathError::new("XTDE3510", "current-merge-key() is called where there is no current merge key"))),
    );
    // The keys and the accumulators of the top-level package: library_of gives a library package its own.
    add("key", &["xs:string", "xs:anyAtomicType*"], "node()*", Box::new(|call, args| key_function(call, args, 0)));
    add("key", &["xs:string", "xs:anyAtomicType*", "node()"], "node()*", Box::new(|call, args| key_function(call, args, 0)));
    // Sections 18.2.6, 18.2.7.
    add("accumulator-before", &["xs:string"], "item()*", Box::new(|call, args| super::accumulators::accumulator_function(call, args, false, 0)));
    add("accumulator-after", &["xs:string"], "item()*", Box::new(|call, args| super::accumulators::accumulator_function(call, args, true, 0)));
    // The current captured substrings (section 17.2): "" for a number that has none.
    add(
        "regex-group",
        &["xs:integer"],
        "xs:string",
        Box::new(|call, args| {
            let n = match args[0].first() {
                Some(Item::Atomic(a)) => a.as_integer().and_then(|n| n.to_i128()).and_then(|n| usize::try_from(n).ok()),
                _ => None,
            };
            let captured = match (dynamic_of(call).captures, n) {
                (Some(captures), Some(n)) => captures.get(n).cloned().unwrap_or_default(),
                _ => String::new(),
            };
            Ok(vec![Item::Atomic(crate::xdm::item::Atomic::string(captured))])
        }),
    );
    add("document", &["item()*"], "node()*", Box::new(document_function));
    add("document", &["item()*", "node()"], "node()*", Box::new(document_function));
    // Sections 18.3, 18.4: the forms without an argument take the context item.
    add(
        "copy-of",
        &[],
        "item()",
        Box::new(|call, _| {
            let item = call.focus.context_item()?.clone();
            super::copying::copy_of(call, &[item])
        }),
    );
    add("copy-of", &["item()*"], "item()*", Box::new(|call, args| super::copying::copy_of(call, &args[0])));
    add(
        "snapshot",
        &[],
        "item()",
        Box::new(|call, _| {
            let item = call.focus.context_item()?.clone();
            super::copying::snapshot(call, &[item])
        }),
    );
    add("snapshot", &["item()*"], "item()*", Box::new(|call, args| super::copying::snapshot(call, &args[0])));
    // Section 25.3.1: absent in stylesheet functions, dynamic function calls, global variables and patterns
    // (Dynamic::output), and without a base output URI.
    add(
        "current-output-uri",
        &[],
        "xs:anyURI?",
        Box::new(|call, _| {
            if call.dynamic.in_function_item_call() {
                return Ok(Sequence::new());
            }
            let uri = state(call.dynamic).and_then(|s| s.dynamic().output);
            Ok(uri.map(|u| vec![Item::Atomic(crate::xdm::item::Atomic::from_string(&*u, crate::xdm::types::Type::AnyUri))]).unwrap_or_default())
        }),
    );
    // Sections 20.4.2, 20.4.3: the forms with one argument take the context item.
    for (local, public) in [("unparsed-entity-uri", false), ("unparsed-entity-public-id", true)] {
        let result = if public { "xs:string" } else { "xs:anyURI" };
        add(
            local,
            &["xs:string"],
            result,
            Box::new(move |call, args| {
                let item = call.focus.context_item()?.clone();
                unparsed_entity(&args[0], &item, public)
            }),
        );
        add(local, &["xs:string", "node()"], result, Box::new(move |_, args| unparsed_entity(&args[0], &args[1][0], public)));
    }
    // Section 18.1.3: whether xsl:source-document streamable="yes" can read the document - which this processor
    // reads whole, so whenever fn:doc can.
    add("stream-available", &["xs:string?"], "xs:boolean", Box::new(|call, args| crate::xpath::fn_doc::stream_available(call, args)));
    // EXSLT's exsl:node-set, which XSLT 1.0 stylesheets make a node-set of a result tree fragment with: a temporary
    // tree is nodes already, so its argument as it is.
    lib.add(FunctionDef {
        uri: EXSLT_COMMON_NAMESPACE.to_owned(),
        local: "node-set".to_owned(),
        params: vec![signature_type("item()*")],
        result: signature_type("item()*"),
        variadic: false,
        updating: false,
        implementation: Box::new(|_, args| Ok(args[0].clone())),
    });
}

/// The namespace of EXSLT's common module.
pub(super) const EXSLT_COMMON_NAMESPACE: &str = "http://exslt.org/common";

/// fn:unparsed-entity-uri and fn:unparsed-entity-public-id (sections 20.4.2, 20.4.3): of the unparsed entity named
/// name in the document item is a node of, its URI (public: its public identifier) - zero-length when the document
/// has no such entity, or the entity no public identifier. XPTY0004 for an item that is no node (the context item);
/// XTDE1370, XTDE1380 for a node of a tree whose root is no document node.
fn unparsed_entity(name: &Sequence, item: &Item, public: bool) -> Result<Sequence, XPathError> {
    use crate::xdm::item::Atomic;
    let Item::Node(node) = item else {
        return Err(XPathError::new("XPTY0004", "the context item is no node: unparsed entities are a document's"));
    };
    let mut root = node.clone();
    while let Some(parent) = root.parent() {
        root = parent;
    }
    if root.kind() != crate::tree::NodeKind::Document {
        let code = if public { "XTDE1380" } else { "XTDE1370" };
        return Err(XPathError::new(code, "the node is in a tree whose root is no document node: it has no unparsed entities"));
    }
    let name = string_argument(std::slice::from_ref(name), 0)?;
    let entity = node.doc.unparsed_entity(&name);
    Ok(vec![Item::Atomic(if public {
        Atomic::string(entity.map_or("", |e| e.public_id.as_str()))
    } else {
        Atomic::from_string(entity.map_or("", |e| e.uri.as_str()), crate::xdm::types::Type::AnyUri)
    })])
}

/// The library of the expressions of the package that is instance among the packages of a stylesheet (0: the
/// top-level package, whose library is library()). In a library package, what a name given when the function is
/// called names is that package's (section 3.5.3.6: a function item keeps the package it was made in): fn:key's
/// keys, the accumulator functions' accumulators, and for fn:doc, fn:document and fn:collection the package's own
/// whitespace stripping (section 3.5.5).
pub(crate) fn library_of(instance: usize) -> Arc<FunctionLibrary> {
    if instance == 0 {
        return library();
    }
    let mut lib = (*library()).clone();
    let same = |def: &Arc<FunctionDef>, implementation| FunctionDef { uri: def.uri.clone(), local: def.local.clone(), params: def.params.clone(), result: def.result.clone(), variadic: def.variadic, updating: def.updating, implementation };
    lib.rewrap(FN_NAMESPACE, "key", |def| same(def, Box::new(move |call, args| key_function(call, args, instance))));
    for (local, after) in [("accumulator-before", false), ("accumulator-after", true)] {
        lib.rewrap(FN_NAMESPACE, local, |def| same(def, Box::new(move |call, args| super::accumulators::accumulator_function(call, args, after, instance))));
    }
    for local in ["doc", "document", "collection"] {
        lib.rewrap(FN_NAMESPACE, local, |def| {
            let inner = def.clone();
            same(
                def,
                Box::new(move |call, args| {
                    let filter = state(call.dynamic).and_then(|s| super::strip::library_filter(&s.transformer.stylesheet.libraries, instance));
                    let before = call.dynamic.swap_document_filter(instance, filter);
                    let result = (inner.implementation)(call, args);
                    call.dynamic.swap_document_filter(before.0, before.1);
                    result
                }),
            )
        });
    }
    Arc::new(lib)
}

/// lib as it answers with the dynamic evaluation feature statically disabled (section 10.4.4): xsl:evaluate is not an
/// available element and the property xsl:supports-dynamic-evaluation is "no", wherever the call appears.
pub(crate) fn without_evaluate(lib: &FunctionLibrary) -> Arc<FunctionLibrary> {
    let mut lib = lib.clone();
    // The function, its error for what is no name, the name it is asked about, and its answer then.
    type Answer = (&'static str, &'static str, &'static str, fn() -> crate::xdm::item::Sequence);
    let answers: [Answer; 2] = [
        ("system-property", "XTDE1390", "supports-dynamic-evaluation", || vec![Item::Atomic(crate::xdm::item::Atomic::string("no"))]),
        ("element-available", "XTDE1440", "evaluate", || boolean(false)),
    ];
    for (function, code, name, answer) in answers {
        lib.rewrap(FN_NAMESPACE, function, |def| {
            let inner = def.clone();
            FunctionDef {
                uri: def.uri.clone(),
                local: def.local.clone(),
                params: def.params.clone(),
                result: def.result.clone(),
                variadic: def.variadic,
                updating: def.updating,
                implementation: Box::new(move |call, args| match eqname(&string_argument(args, 0)?, call, code, "") {
                    Ok((uri, local)) if uri == super::XSLT_NAMESPACE && local == name => Ok(answer()),
                    _ => (inner.implementation)(call, args),
                }),
            }
        });
    }
    Arc::new(lib)
}

/// The library of the stylesheet's expressions: the static library, current(), and the functions to come.
pub(crate) fn library() -> Arc<FunctionLibrary> {
    static LIBRARY: OnceLock<Arc<FunctionLibrary>> = OnceLock::new();
    LIBRARY
        .get_or_init(|| {
            let mut lib = (*static_library()).clone();
            lib.add(FunctionDef {
                uri: FN_NAMESPACE.to_owned(),
                local: "current".to_owned(),
                params: Vec::new(),
                result: signature_type("item()"),
                variadic: false,
                updating: false,
                implementation: Box::new(|call, _| {
                    // Section 20.4.1: by a dynamic function call (current#0()), as if the context item were absent.
                    let item = if call.dynamic_call { None } else { state(call.dynamic).and_then(XsltState::current) };
                    item.map(|i| vec![i]).ok_or_else(|| XPathError::new("XTDE1360", "current() is called where there is no current item"))
                }),
            });
            add_functions_to_come(&mut lib);
            Arc::new(lib)
        })
        .clone()
}
