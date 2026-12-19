//! Running a stylesheet (XSLT 3.0 section 2.3): the transformation's state, and the instructions evaluated against
//! an Out. The evaluations of one transformation share one current dateTime, one deadline and one count of work
//! (DynamicContext::begin_outer).

use std::collections::HashMap;
use std::sync::Arc;

use super::functions::XsltState;
use super::instructions::{Avt, AvtPart, Body, Content, ContextUse, Expr, Instr, ModeRef, OutName, Stylesheet, UnescapedText, Value, VarRef};
use super::out::{Out, SequenceOut, TreeOut};
use super::strip::{Stripped, strip};
use super::templates::Candidates;
use crate::core::error::XPathError;
use crate::serialize::{Method, SerializationParams, serialize_metered};
use crate::tree::{Document, NodeKind, NodeRef};
use crate::core::xmlchars;
use crate::xml::XMLNS_NAMESPACE;
use crate::xdm::item::{Item, QNameValue, Sequence, atomize, effective_boolean_value, string_value};
use crate::xpath::sequence_types::coerce_argument;
use crate::xpath::context::VariableValue;
use crate::xpath::{DynamicContext, Focus, evaluate_with_focus};

const ERR_NAMESPACE: &str = "http://www.w3.org/2005/xqt-errors";

/// Parameters by name, as a call passes them.
pub(super) type Params = Vec<(QNameValue, Sequence)>;

pub(super) fn same_name(a: &QNameValue, b: &QNameValue) -> bool {
    a.uri == b.uri && a.local == b.local
}

/// A type error of the function conversion rules (XPTY0004) as XSLT's code for where it happened.
pub(super) fn retyped(e: XPathError, code: &str) -> XPathError {
    // A value that cannot be converted is the type error, a failed cast of an xs:untypedAtomic (FORG0001) included.
    if e.code == "XPTY0004" || e.code == "FORG0001" { XPathError::new(code, e.message) } else { e }
}

/// How a transformation is entered (section 2.3.3).
#[derive(Clone, Debug, Default)]
pub enum Initial {
    /// xsl:initial-template if the stylesheet has it, else the template rules for the global context item.
    #[default]
    Default,
    /// The named template.
    Template(QNameValue),
    /// Templates applied in a mode (unnamed: the unnamed mode; else None: the default mode) to select (None: the
    /// global context item).
    Mode { unnamed: bool, name: Option<QNameValue>, select: Option<Sequence> },
    /// The stylesheet function of that name and arity called with args.
    Function { name: QNameValue, args: Vec<Sequence> },
}

/// A message xsl:message wrote.
#[derive(Clone, Debug)]
pub struct Message {
    pub content: Sequence,
    pub terminate: bool,
}

/// How a result is delivered (sections 2.3.6, 26): its serialization parameters, whether the method was given (else
/// it follows the result's first element), whether the raw result is made a tree.
#[derive(Clone, Debug)]
pub struct OutputFormat {
    pub params: SerializationParams,
    pub method_given: bool,
    pub build_tree: bool,
}

/// A secondary result (section 25.1): its absolute URI (relative when there is no base output URI), its items (a
/// final result tree's document node when build-tree), its format.
#[derive(Clone, Debug)]
pub struct SecondaryResult {
    pub uri: String,
    pub items: Sequence,
    pub format: OutputFormat,
}

/// What a transformation gave. The processor writes none of it anywhere: the caller does.
pub struct Results {
    /// The principal result: a document node (build-tree).
    pub principal: Sequence,
    /// The format of the principal result when an xsl:result-document made it (for the base output URI); None: the
    /// unnamed output definition's.
    pub principal_format: Option<OutputFormat>,
    /// The secondary results, in the order they were made.
    pub secondary: Vec<SecondaryResult>,
    pub messages: Vec<Message>,
    /// The warnings a mode was asked to give (section 6.6.1, warning-on-no-match and warning-on-multiple-match):
    /// one line each, in English.
    pub warnings: Vec<String>,
    /// The URIs of the results written to the Transformer's sink as they were made, which are not among the others
    /// (the principal result's among them when it was: principal is empty then).
    pub written: Vec<String>,
}

/// One transformation of a compiled stylesheet: what it starts with and how.
#[derive(Clone)]
pub struct Transformer {
    pub(crate) stylesheet: Arc<Stylesheet>,
    /// The global context item, which the initial template has as its context item too.
    pub global_context_item: Option<Item>,
    /// The stylesheet parameters' values.
    pub params: Vec<(QNameValue, Sequence)>,
    pub initial: Initial,
    /// The parameters the initial template, or the template rules of the initial mode, are called with (sections
    /// 2.3.3, 2.3.4): the non-tunnel ones and the tunnel ones.
    pub initial_params: Vec<(QNameValue, Sequence)>,
    pub initial_tunnel_params: Vec<(QNameValue, Sequence)>,
    /// The raw result made a tree (a document node), as build-tree="yes" does; false: the raw result itself. The
    /// stylesheet's unnamed output definition sets it; the host may change it (section 2.3.6).
    pub build_tree: bool,
    /// Whether xsl:assert instructions are evaluated (section 23.2: disabled by default).
    pub assertions: bool,
    /// The base output URI (section 2.3.6): the principal result's URI, against which xsl:result-document's href is
    /// resolved; "" for none.
    pub base_output_uri: String,
    /// Whether the secondary results are made trees, as build_tree says of the principal one; None: as the format
    /// of each xsl:result-document says.
    pub secondary_build_tree: Option<bool>,
    /// Whether xsl:message instructions are evaluated (fn:transform's enable-messages; they are by default). One
    /// that is not evaluated does not end the transformation either.
    pub messages: bool,
    /// Whether the stylesheet may call fn:transform (as CompileOptions::allow_transform said, unless the host
    /// changes it): when it may and the dynamic context has no TransformHost, one with no packages runs the
    /// transformations; when it may not, the function is disabled while the transformation runs (FOXT0004).
    pub allow_transform: bool,
    /// Where results go as they are made (ResultSink); None: they are kept in Results.
    pub sink: Option<Arc<dyn super::flow::ResultSink>>,
    /// The initial match selection read as a stream, not built as a tree: its nodes are given to the initial mode's
    /// template rules as it is read (sections 2.3.4, 6.7.4). Set it only when can_stream_source; there is no global
    /// context item then.
    pub stream_source: Option<StreamedSource>,
}

/// A document read as a stream: its URI (its base URI and document URI), and how its bytes are read from the start.
#[derive(Clone)]
pub struct StreamedSource {
    pub uri: String,
    pub open: Arc<dyn Fn() -> Result<Box<dyn std::io::Read + Send>, String> + Send + Sync>,
}

/// The state of the instruction being evaluated: its focus and the frame of its template's local variables.
pub(super) struct Ctx<'a> {
    pub(super) dc: &'a mut DynamicContext,
    pub(super) frame: Vec<Sequence>,
    pub(super) item: Option<Item>,
    pub(super) position: usize,
    pub(super) size: usize,
    /// The current mode (section 6.6).
    pub(super) mode: usize,
    /// The current template rule (section 6.8): its mode, and its place in that mode's rules.
    pub(super) rule: Option<(usize, usize)>,
    /// The tunnel parameters in effect (section 10.1.3).
    pub(super) tunnel: Arc<Params>,
    /// The parameters passed by name that the nodes a stream applies templates to are given: those of a streamed
    /// xsl:source-document's xsl:apply-templates, passed on by the built-in rules (section 6.8), and none under a
    /// template rule's (stream_modes).
    pub(super) passing: Arc<Params>,
    pub(super) state: Arc<XsltState>,
    /// Whether an xsl:break has ended the iteration of the innermost xsl:iterate (section 7.2).
    pub(super) breaking: bool,
}

/// The place a sequence constructor gives for the instruction being evaluated (Instr::At): the module's URI and the
/// line.
pub(super) type Place<'a> = Option<(&'a Arc<str>, u32)>;

/// e, in the stylesheet at at when it has no place there yet.
pub(super) fn located(e: XPathError, at: Place<'_>) -> XPathError {
    match at {
        Some((module, line)) => e.in_module(module, line),
        None => e,
    }
}

impl Transformer {
    pub fn new(stylesheet: Arc<Stylesheet>) -> Self {
        let (build_tree, allow_transform) = (stylesheet.build_tree, stylesheet.allow_transform);
        Self { stylesheet, global_context_item: None, params: Vec::new(), initial: Initial::Default, initial_params: Vec::new(), initial_tunnel_params: Vec::new(), build_tree, assertions: false, base_output_uri: String::new(), secondary_build_tree: None, messages: true, allow_transform, sink: None, stream_source: None }
    }

    /// Runs the transformation in dc.
    pub fn run(&self, dc: &mut DynamicContext) -> Result<Results, XPathError> {
        self.run_homed(dc, None).map(|(results, _)| results)
    }

    /// run; when it fails, the messages written before it did (the terminating one among them) are put in written.
    pub fn run_telling(&self, dc: &mut DynamicContext, written: &mut Vec<Message>) -> Result<Results, XPathError> {
        self.run_homed(dc, Some(written)).map(|(results, _)| results)
    }

    /// run, and what the transformation had in dc for its functions: a function item among its results is called
    /// with it after the transformation has ended. The messages of a run that fails go to written, when it is given.
    pub(super) fn run_homed(&self, dc: &mut DynamicContext, written: Option<&mut Vec<Message>>) -> Result<(Results, crate::xpath::context::Home), XPathError> {
        let (primed, stripped) = self.primed()?;
        dc.begin_outer()?;
        // The copies of the documents handed over that whitespace stripping made.
        if let Err(e) = dc.charge(stripped) {
            dc.end_outer();
            return Err(e);
        }
        let state = Arc::new(XsltState::new(primed.clone()));
        let extension: Arc<dyn std::any::Any + Send + Sync> = state.clone();
        let saved = dc.extension.replace(extension.clone());
        // The documents fn:doc and fn:collection give are stripped as the stylesheet says (section 4.4).
        let space = primed.stylesheet.space.clone();
        let filter: Option<crate::xpath::context::DocumentFilter> = space.strips_any().then(|| Arc::new(move |d: Arc<Document>| strip(&d, &space).map_or(d, |(s, _)| s)) as _);
        let home = crate::xpath::context::Home { extension: Some(extension), document_filter: filter.clone(), document_filter_id: 0 };
        let saved_filter = dc.set_document_filter(filter);
        // The documents handed over are the documents of their URIs: fn:doc gives them, not copies read again.
        let handed = primed.global_context_item.iter().chain(match &primed.initial {
            Initial::Mode { select: Some(items), .. } => items.as_slice(),
            _ => &[],
        });
        for item in handed {
            if let Item::Node(n) = item {
                dc.adopt_document(&n.doc);
            }
        }
        let saved_host = dc.transform_host.clone();
        if !self.allow_transform {
            dc.transform_host = None;
        } else if saved_host.is_none() {
            dc.transform_host = Some(Arc::new(super::transform_fn::TransformFn { packages: Vec::new(), dynamic_evaluation: primed.stylesheet.dynamic_evaluation, allow_unstreamable: false }));
        }
        let result = primed.start(dc, state.clone()).and_then(|principal| dc.late().map(|()| principal));
        dc.transform_host = saved_host;
        dc.set_document_filter(saved_filter);
        dc.extension = saved;
        dc.end_outer();
        let outputs = state.take_outputs();
        let messages = state.take_messages();
        let streamed = state.take_written();
        match result.and_then(|principal| Self::results(principal, outputs, &streamed, &self.base_output_uri)) {
            Ok(mut results) => {
                results.messages = messages;
                results.warnings = state.take_warnings();
                results.written = streamed;
                Ok((results, home))
            }
            Err(e) => {
                if let Some(written) = written {
                    *written = messages;
                }
                Err(e)
            }
        }
    }

    /// The results: the secondary results, and the principal result - the result document for the base output URI
    /// when there is one and the raw principal result is empty (XTDE1490 when it is not: an initial final result tree
    /// was made implicitly, section 25.2). Its messages and warnings are the caller's to put in.
    fn results(principal: Sequence, outputs: Vec<(SecondaryResult, bool)>, written: &[String], base: &str) -> Result<Results, XPathError> {
        let (messages, warnings) = (Vec::new(), Vec::new());
        let mut secondary = Vec::new();
        let mut instead = None;
        for (result, is_principal) in outputs {
            if is_principal {
                instead = Some(result);
            } else {
                secondary.push(result);
            }
        }
        let empty = principal.iter().all(|i| matches!(i, Item::Node(n) if n.kind() == NodeKind::Document && n.doc.first_child_of(n.index) == Document::NONE));
        if !empty && written.iter().any(|w| w == base) {
            return Err(XPathError::new("XTDE1490", format!("the principal result and a result document are both written to {base}")));
        }
        match instead {
            None => Ok(Results { principal, principal_format: None, secondary, messages, warnings, written: Vec::new() }),
            Some(r) if empty => Ok(Results { principal: r.items, principal_format: Some(r.format), secondary, messages, warnings, written: Vec::new() }),
            Some(r) => Err(XPathError::new("XTDE1490", format!("the principal result and a result document are both written to {}", r.uri))),
        }
    }

    /// The principal result serialized by the unnamed output definition (when it gives no method: html for html in no
    /// namespace as the result's first element, xhtml for html in the XHTML namespace, xml when text other than
    /// whitespace comes first; section 26.1); with U+FEFF first when byte-order-mark asks for
    /// one and the encoding is a Unicode one, which the encoding stage writes as the byte order mark (Serialization
    /// 3.1 section 3; another encoding has none, and the parameter is ignored).
    pub fn serialize(&self, results: &Results, dc: &mut DynamicContext) -> Result<String, XPathError> {
        match &results.principal_format {
            Some(format) => self.serialize_items(&results.principal, format, true, dc),
            None => self.serialize_items(&results.principal, &self.stylesheet.unnamed_format(), false, dc),
        }
    }

    /// The unnamed output definition's format: the principal result's unless an xsl:result-document made it
    /// (Results::principal_format).
    pub fn output_format(&self) -> OutputFormat {
        self.stylesheet.unnamed_format()
    }

    /// A secondary result serialized by its format, as serialize serializes the principal result.
    pub fn serialize_secondary(&self, s: &SecondaryResult, dc: &mut DynamicContext) -> Result<String, XPathError> {
        self.serialize_items(&s.items, &s.format, true, dc)
    }

    /// explicit: an xsl:result-document made the result. For one made implicitly by a stylesheet whose version is
    /// 1.0, html in the XHTML namespace does not make the default method xhtml (section 26.1).
    pub(super) fn serialize_items(&self, items: &[Item], format: &OutputFormat, explicit: bool, dc: &mut DynamicContext) -> Result<String, XPathError> {
        let mut params = format.params.clone();
        if !format.method_given
            && let [Item::Node(root)] = items
            && root.kind() == NodeKind::Document
        {
            let doc = &root.doc;
            let mut c = doc.first_child_of(root.index);
            while c != Document::NONE && doc.kind_of(c) != NodeKind::Element {
                if doc.kind_of(c) == NodeKind::Text && !doc.text_of(c).chars().all(xmlchars::is_whitespace) {
                    c = Document::NONE;
                    break;
                }
                c = doc.next_sibling_of(c);
            }
            if c != Document::NONE {
                let e = NodeRef::node(doc, c);
                if e.namespace_uri().is_empty() && e.local_name().eq_ignore_ascii_case("html") {
                    params.method = Method::Html;
                } else if (explicit || self.stylesheet.xhtml_by_default) && e.namespace_uri() == crate::serialize::html::XHTML_NAMESPACE && e.local_name() == "html" {
                    params.method = Method::Xhtml;
                }
            }
        }
        let meter = dc.meter();
        let out = serialize_metered(items, &params, &mut || dc.tick(), &meter)?;
        if params.byte_order_mark && matches!(crate::serialize::encoding::Encoding::from_name(&params.encoding)?, crate::serialize::encoding::Encoding::Unicode) {
            return Ok(format!("\u{feff}{out}"));
        }
        Ok(out)
    }

    /// The transformation with its global context item as xsl:global-context-item wants it (section 3.5.6): XTDE3086
    /// when one is required and none is supplied; converted to its type (XTTE0590).
    fn primed(&self) -> Result<(Transformer, u64), XPathError> {
        let (context_use, as_type) = &self.stylesheet.global_context;
        let mut primed = self.clone();
        let stripped = primed.strip_inputs();
        match (&primed.global_context_item.clone(), as_type) {
            (None, _) if *context_use == ContextUse::Required => return Err(XPathError::new("XTDE3086", "the stylesheet requires a global context item, and none is supplied")),
            (Some(item), Some(t)) if *context_use != ContextUse::Absent => {
                let converted = coerce_argument(vec![item.clone()], t).map_err(|e| retyped(e, "XTTE0590"))?;
                primed.global_context_item = converted.into_iter().next();
            }
            _ => {}
        }
        Ok((primed, stripped))
    }

    /// The global context item and the initial match selection in their documents stripped of whitespace text nodes
    /// as the stylesheet says (section 4.4: each document once; a node stripped is as if it were not supplied). The
    /// bytes of the copies made.
    fn strip_inputs(&mut self) -> u64 {
        let space = self.stylesheet.space.clone();
        if !space.strips_any() {
            return 0;
        }
        let mut copies: HashMap<u64, Option<Stripped>> = HashMap::new();
        let mut moved = |item: Item| -> Option<Item> {
            let Item::Node(n) = &item else {
                return Some(item);
            };
            match copies.entry(n.doc.document_number()).or_insert_with(|| strip(&n.doc, &space)) {
                None => Some(item),
                Some((doc, place)) => {
                    let index = place[n.index as usize];
                    (index != Document::NONE).then(|| Item::Node(NodeRef { doc: doc.clone(), index, slot: n.slot }))
                }
            }
        };
        self.global_context_item = self.global_context_item.take().and_then(&mut moved);
        if let Initial::Mode { select: Some(items), .. } = &mut self.initial {
            *items = std::mem::take(items).into_iter().filter_map(&mut moved).collect();
        }
        copies.values().flatten().map(|(doc, _)| doc.bytes()).sum()
    }

    /// The focus of the global variables and the initial template: the global context item, unless
    /// xsl:global-context-item use="absent".
    pub(super) fn global_focus(&self) -> Option<&Item> {
        if self.stylesheet.global_context.0 == ContextUse::Absent { None } else { self.global_context_item.as_ref() }
    }

    /// The raw result (section 2.3.6) made a tree when build_tree says so: the principal result.
    fn start(&self, dc: &mut DynamicContext, state: Arc<XsltState>) -> Result<Sequence, XPathError> {
        self.check_required_parameters()?;
        let s = &self.stylesheet;
        let mut ctx = Ctx { dc, frame: Vec::new(), item: None, position: 0, size: 0, mode: s.default_mode, rule: None, tunnel: Arc::new(Vec::new()), passing: Arc::new(Vec::new()), state, breaking: false };
        if let Some(item) = self.global_focus() {
            (ctx.item, ctx.position, ctx.size) = (Some(item.clone()), 1, 1);
        }
        // The principal result's tree has the base output URI as its base URI (section 2.3.6.1).
        let base = if self.base_output_uri.is_empty() { s.base_uri.as_str() } else { self.base_output_uri.as_str() };
        let flow = self.flow(&self.base_output_uri, &s.unnamed_format(), false, &ctx)?;
        self.final_result(base, self.build_tree, s.output.item_separator.as_deref(), flow, &mut ctx, |t, ctx, out| t.initial_in_output_state(ctx, out))
    }

    /// Where a final result goes when the host takes it as it is made (sink): a tree is not built for it, nor kept.
    /// Not for a raw result, one with an item separator, the json and adaptive methods (which need the items), or one
    /// made in an xsl:try body (which may be discarded). explicit: an xsl:result-document makes it (serialize_items).
    pub(super) fn flow(&self, uri: &str, format: &OutputFormat, explicit: bool, ctx: &Ctx<'_>) -> Result<Option<super::flow::Flow>, XPathError> {
        let Some(sink) = &self.sink else { return Ok(None) };
        let params = &format.params;
        if !format.build_tree || params.item_separator.is_some() || matches!(params.method, Method::Json | Method::Adaptive) || ctx.state.in_try() {
            return Ok(None);
        }
        let detect = (!format.method_given).then_some(explicit || self.stylesheet.xhtml_by_default);
        super::flow::Flow::new(uri, sink.clone(), ctx.state.clone(), params.clone(), detect, !explicit).map(Some)
    }

    /// The value of expr in ctx: its external variables given the values of the XSLT variables they are.
    pub(super) fn eval(&self, expr: &Expr, ctx: &mut Ctx<'_>) -> Result<Sequence, XPathError> {
        let current = ctx.item.clone();
        self.eval_with_current(expr, ctx, current)
    }

    /// The value of expr with current as current() (section 20.4.1: the context item where the expression's
    /// evaluation begins, but the item being matched in a pattern).
    pub(super) fn eval_with_current(&self, expr: &Expr, ctx: &mut Ctx<'_>, current: Option<Item>) -> Result<Sequence, XPathError> {
        let used = expr.xpath.used_externals();
        let mut values = Vec::new();
        values.resize_with(expr.vars.len(), VariableValue::default);
        // The global variables first: evaluating one runs code of its own, and may fail.
        for &i in used {
            if let VarRef::Global(g) = expr.vars[i] {
                values[i] = VariableValue::Shared(self.global(g, ctx)?);
            }
        }
        // A local variable's value is lent, not copied: the frame is out of the expression's reach while it is
        // evaluated, and has the value back after. (Two names of one slot: the second gets a copy.)
        let mut lent: Vec<(usize, usize)> = Vec::new();
        for &i in used {
            if let VarRef::Local(slot) = expr.vars[i] {
                values[i] = match lent.iter().find(|(s, _)| *s == slot) {
                    Some(&(_, first)) => values[first].clone(),
                    None => {
                        lent.push((slot, i));
                        VariableValue::Own(std::mem::take(&mut ctx.frame[slot]))
                    }
                };
            }
        }
        let saved = std::mem::replace(&mut ctx.dc.variables, values);
        let focus = match &ctx.item {
            Some(item) => Focus::of(item, ctx.position, ctx.size),
            None => Focus::ABSENT,
        };
        ctx.state.push_current(current);
        let result = evaluate_with_focus(&expr.xpath, ctx.dc, focus);
        ctx.state.pop_current();
        let mut values = std::mem::replace(&mut ctx.dc.variables, saved);
        for (slot, i) in lent {
            ctx.frame[slot] = std::mem::take(&mut values[i]).into_items();
        }
        result
    }

    /// The strings of the atomized value of items.
    fn strings(items: &[Item]) -> Result<Vec<String>, XPathError> {
        let mut atoms = Sequence::new();
        for item in items {
            atomize(item, &mut atoms)?;
        }
        Ok(atoms.iter().map(|a| if let Item::Atomic(a) = a { a.canonical() } else { String::new() }).collect())
    }

    /// The first item of the atomized value of items as a string, nothing when there is none: what XSLT 1.0 behavior
    /// takes of a value (sections 5.6.1, 11.4.3).
    fn first_string(items: &[Item]) -> Result<String, XPathError> {
        let mut atoms = Sequence::new();
        for item in items {
            atomize(item, &mut atoms)?;
            if !atoms.is_empty() {
                break;
            }
        }
        Ok(match atoms.first() {
            Some(Item::Atomic(a)) => a.canonical(),
            _ => String::new(),
        })
    }

    /// A sequence's strings as simple content takes them (section 5.7.2): zero-length text nodes discarded, adjacent
    /// text nodes merged, then atomized and cast to strings.
    fn simple_strings(items: &[Item]) -> Result<Vec<String>, XPathError> {
        let mut out: Vec<String> = Vec::new();
        let mut text: Option<String> = None;
        for item in items {
            match item {
                Item::Node(n) if n.kind() == NodeKind::Text => text.get_or_insert_with(String::new).push_str(&n.string_value()),
                _ => {
                    if let Some(t) = text.take().filter(|t| !t.is_empty()) {
                        out.push(t);
                    }
                    out.extend(Self::strings(std::slice::from_ref(item))?);
                }
            }
        }
        if let Some(t) = text.filter(|t| !t.is_empty()) {
            out.push(t);
        }
        Ok(out)
    }

    /// An attribute value template's value: each expression's value as simple content, joined by spaces (sections
    /// 5.6, 5.7.2).
    pub(super) fn avt(&self, avt: &Avt, ctx: &mut Ctx<'_>) -> Result<String, XPathError> {
        let mut out = String::new();
        for part in &avt.0 {
            match part {
                AvtPart::Text(t) => out.push_str(t),
                AvtPart::Expr(e) => {
                    let value = self.eval(e, ctx)?;
                    out.push_str(&Self::simple_strings(&value)?.join(" "));
                }
                AvtPart::First(e) => {
                    let value = self.eval(e, ctx)?;
                    out.push_str(&Self::first_string(&value)?);
                }
            }
        }
        Ok(out)
    }

    /// Simple content's string (section 5.7.2): its strings joined by the separator (a space for select, nothing for
    /// content, when the instruction gives none).
    fn content(&self, content: &Content, ctx: &mut Ctx<'_>) -> Result<String, XPathError> {
        if let (true, Some(select)) = (content.first, &content.select) {
            let value = self.selected(select, ctx)?;
            return Self::first_string(&value);
        }
        let separator = match &content.separator {
            Some(s) => self.avt(s, ctx)?,
            None if content.select.is_some() || content.spaced => " ".to_owned(),
            None => String::new(),
        };
        let strings = self.value_of_strings(&content.select, &content.body, ctx)?;
        // Counted before it is made: a long separator between many strings is more than both.
        let between = (separator.len() as u64).saturating_mul(strings.len().saturating_sub(1) as u64);
        ctx.dc.charge(strings.iter().map(|s| s.len() as u64).sum::<u64>().saturating_add(between))?;
        Ok(strings.join(&separator))
    }

    /// A variable's value (section 9.3): select's, or the content's - a temporary tree (document node) without as,
    /// the sequence with it; "" with neither (the empty sequence with as); converted to as (XTTE0570).
    pub(super) fn value(&self, value: &Value, ctx: &mut Ctx<'_>, code: &str) -> Result<Sequence, XPathError> {
        let v = match (&value.select, &value.as_type) {
            (Some(select), _) => self.eval(select, ctx)?,
            (None, None) if value.body.is_empty() => vec![Item::Atomic(crate::xdm::item::Atomic::string(""))],
            // The content is evaluated in temporary output state (section 25.2).
            (None, None) => self.temporary(ctx, |s, ctx| {
                let mut tree = TreeOut::document(&value.base_uri, &ctx.dc.meter());
                s.body(&value.body, ctx, &mut tree)?;
                Ok(vec![Item::Node(NodeRef::root(&tree.finish()?))])
            })?,
            (None, Some(_)) => self.temporary(ctx, |s, ctx| {
                let mut items = SequenceOut::new(&ctx.dc.meter());
                s.body(&value.body, ctx, &mut items)?;
                Ok(items.items)
            })?,
        };
        match &value.as_type {
            Some(t) => coerce_argument(v, t).map_err(|e| retyped(e, code)),
            None => Ok(v),
        }
    }

    /// A lexical QName (or URIQualifiedName) made the name of a computed element or attribute (sections 11.2, 11.3):
    /// with namespace given, that URI (and the lexical prefix); else the prefix from bindings - the default namespace
    /// for an unprefixed element name, none for an attribute's. The codes: for what is not a QName, for a prefix not
    /// in scope, for the namespace http://www.w3.org/2000/xmlns/.
    fn computed_name(lexical: &str, namespace: Option<String>, bindings: &[(String, String)], element: bool, [invalid, unbound, xmlns]: [&str; 3]) -> Result<OutName, XPathError> {
        // Any string is an xs:anyURI (XSD 1.1, the types of this processor); the xmlns namespace is no node's.
        if namespace.as_deref() == Some(XMLNS_NAMESPACE) {
            return Err(XPathError::new(xmlns, "a name cannot be in the xmlns namespace"));
        }
        let text = lexical.trim_matches(xmlchars::is_whitespace);
        if let Some(rest) = text.strip_prefix("Q{")
            && let Some((uri, local)) = rest.split_once('}')
            && xmlchars::is_ncname(local)
        {
            return Ok(OutName { prefix: String::new(), uri: namespace.unwrap_or_else(|| uri.to_owned()), local: local.to_owned() });
        }
        let (prefix, local) = text.split_once(':').unwrap_or(("", text));
        if !xmlchars::is_ncname(local) || (text.contains(':') && !xmlchars::is_ncname(prefix)) {
            return Err(XPathError::new(invalid, format!("\"{text}\" is not a QName")));
        }
        let uri = match namespace {
            Some(uri) => uri,
            None if prefix.is_empty() && !element => String::new(),
            None if prefix == "xml" => crate::xml::XML_NAMESPACE.to_owned(),
            None => match bindings.iter().find(|(p, _)| p == prefix) {
                Some((_, u)) => u.clone(),
                None if prefix.is_empty() => String::new(),
                None => return Err(XPathError::new(unbound, format!("the prefix {prefix} of {text} is not in scope"))),
            },
        };
        // A name in no namespace has no prefix (a prefix cannot be bound to no namespace).
        let prefix = if uri.is_empty() { "" } else { prefix };
        Ok(OutName { prefix: prefix.to_owned(), uri, local: local.to_owned() })
    }

    /// The node xsl:copy copies (section 11.9.1): the context item, or select's one item; [copy-namespaces,
    /// inherit-namespaces].
    #[allow(clippy::too_many_arguments)]
    fn copy(&self, select: &Option<Expr>, [copy_namespaces, inherit]: [bool; 2], sets: &[usize], body: &Body, base: &str, ctx: &mut Ctx<'_>, out: &mut dyn Out) -> Result<(), XPathError> {
        let item = match select {
            Some(s) => match self.eval(s, ctx)?.as_slice() {
                [item] => item.clone(),
                [] => return Ok(()),
                _ => return Err(XPathError::new("XTTE3180", "xsl:copy select gives more than one item")),
            },
            None => ctx.item.clone().ok_or_else(|| XPathError::new("XTTE0945", "xsl:copy has no context item"))?,
        };
        // The attribute sets only for an element (section 10.2.1). The content and the sets see the focus as it is,
        // or with select the item selected at position 1 of 1 (section 11.9.1).
        let sets = if matches!(&item, Item::Node(n) if n.kind() == NodeKind::Element) { sets } else { &[] };
        let content = |s: &Self, ctx: &mut Ctx<'_>, out: &mut dyn Out| {
            if !inherit {
                out.no_inherit();
            }
            s.use_attribute_sets(sets, ctx, out)?;
            s.body(body, ctx, out)
        };
        let focus = select.is_some().then(|| item.clone());
        self.copy_item(&item, copy_namespaces, base, ctx, out, |s, ctx, out| match focus {
            Some(focus) => s.with_focus(focus, ctx, |s, ctx| content(s, ctx, out)),
            None => content(s, ctx, out),
        })
    }

    /// The attributes of the attribute sets [xsl:]use-attribute-sets names, in order (section 10.2): each set's
    /// declarations in turn, the sets one uses first, its xsl:attribute instructions in a frame of their own, the
    /// focus as it is (as xsl:call-template). XTDE0640 for a set evaluated in the course of its own evaluation
    /// (section 9.11); the depth is the stylesheet's, as many sets as it declares at the most.
    pub(super) fn use_attribute_sets(&self, sets: &[usize], ctx: &mut Ctx<'_>, out: &mut dyn Out) -> Result<(), XPathError> {
        for &set in sets {
            if !ctx.state.enter_attribute_set(set) {
                return Err(XPathError::new("XTDE0640", "an attribute set is used in the course of its own evaluation"));
            }
            let result = self.invoking(ctx, |s, ctx| s.attribute_set(set, ctx, out));
            ctx.state.leave_attribute_set(set);
            result?;
        }
        Ok(())
    }

    fn attribute_set(&self, set: usize, ctx: &mut Ctx<'_>, out: &mut dyn Out) -> Result<(), XPathError> {
        for part in &self.stylesheet.attribute_sets[set].parts {
            self.use_attribute_sets(&part.uses, ctx, out)?;
            ctx.dc.enter_call()?;
            let frame = std::mem::replace(&mut ctx.frame, vec![Sequence::new(); part.frame_size]);
            let result = self.body(&part.body, ctx, out);
            ctx.frame = frame;
            ctx.dc.leave_call();
            result?;
        }
        Ok(())
    }

    /// A copy of item (section 11.9.1): an element or document node with content as its content, any other node
    /// copied, any other item itself. base: the base URI of the instruction that copies.
    pub(super) fn copy_item(
        &self,
        item: &Item,
        copy_namespaces: bool,
        base: &str,
        ctx: &mut Ctx<'_>,
        out: &mut dyn Out,
        content: impl FnOnce(&Self, &mut Ctx<'_>, &mut dyn Out) -> Result<(), XPathError>,
    ) -> Result<(), XPathError> {
        let Item::Node(node) = item else {
            return out.item(item);
        };
        match node.kind() {
            NodeKind::Element => {
                start_copy(node, copy_namespaces, base, out)?;
                content(self, ctx, out)?;
                out.end_element()
            }
            // At the top of a final result tree the copy would only add its children: they are written as they come.
            NodeKind::Document if out.takes_document_content() => content(self, ctx, out),
            NodeKind::Document => {
                // Its content is in the caller's output state (section 25.2).
                let mut tree = TreeOut::document_copy(&node.doc, &ctx.dc.meter()).marking(out.keeps_marks());
                content(self, ctx, &mut tree)?;
                out.item(&Item::Node(NodeRef::root(&tree.finish()?)))
            }
            _ => {
                say_copy_bases(node, base, out);
                out.copy(node, copy_namespaces)
            }
        }
    }

    /// Runs work with item as the context item (position 1 of 1), the focus restored after.
    pub(super) fn with_focus<T>(&self, item: Item, ctx: &mut Ctx<'_>, work: impl FnOnce(&Self, &mut Ctx<'_>) -> Result<T, XPathError>) -> Result<T, XPathError> {
        let saved = (ctx.item.replace(item), ctx.position, ctx.size);
        ctx.position = 1;
        ctx.size = 1;
        let result = work(self, ctx);
        (ctx.item, ctx.position, ctx.size) = saved;
        result
    }

    /// xsl:message (section 23.1): its content kept, a new document - select's value copied first, as xsl:copy-of
    /// would, then the sequence constructor's result (section 5.7.1); with terminate, the transformation ends with
    /// error-code (XTMM9000 by default, and for a value that is no EQName).
    fn message(&self, value: &Content, terminate: &Option<Avt>, error_code: &Option<Avt>, bindings: &[(String, String)], ctx: &mut Ctx<'_>) -> Result<(), XPathError> {
        if !self.messages {
            return Ok(());
        }
        let content = self.message_content(value, ctx)?;
        let stop = match terminate {
            None => false,
            Some(t) => match self.avt(t, ctx)?.trim() {
                "yes" | "true" | "1" => true,
                "no" | "false" | "0" => false,
                other => return Err(XPathError::new("XTDE0030", format!("terminate=\"{other}\" is not yes or no"))),
            },
        };
        self.send_message(content, stop, error_code, bindings, "XTMM9000", ctx)
    }

    /// The content of the message xsl:message or xsl:assert writes: a new document (section 23.1). A dynamic error in
    /// evaluating select or the content does not fail the transformation; the message then tells of it. What this
    /// processor does not implement, and its limits, still stop it.
    pub(super) fn message_content(&self, value: &Content, ctx: &mut Ctx<'_>) -> Result<Sequence, XPathError> {
        let document = match self.message_document(value, ctx) {
            Ok(document) => document,
            Err(e) if !e.code.starts_with("KX") => {
                let mut tree = TreeOut::document(&self.stylesheet.base_uri, &ctx.dc.meter());
                tree.item(&Item::Atomic(crate::xdm::item::Atomic::string(format!("xsl:message could not be evaluated: {}: {}", e.code, e.message))))?;
                tree.finish()?
            }
            Err(e) => return Err(e),
        };
        Ok(vec![Item::Node(NodeRef::root(&document))])
    }

    /// The message written; with stop, the error that ends the transformation: error-code's (default_code by
    /// default, and for a value that is no EQName), with the message's document as its value (err:value, section
    /// 8.3).
    pub(super) fn send_message(&self, content: Sequence, stop: bool, error_code: &Option<Avt>, bindings: &[(String, String)], default_code: &str, ctx: &mut Ctx<'_>) -> Result<(), XPathError> {
        let text = content.iter().map(string_value).collect::<Result<Vec<_>, _>>()?.join(" ");
        ctx.state.add_message(Message { content: content.clone(), terminate: stop });
        if !stop {
            return Ok(());
        }
        let (code, namespace) = match error_code {
            None => (default_code.to_owned(), None),
            // An EQName: unprefixed, in no namespace.
            Some(c) => match Self::computed_name(&self.avt(c, ctx)?, None, bindings, false, [default_code; 3]) {
                Ok(name) => (name.local, (name.uri != ERR_NAMESPACE).then_some(name.uri)),
                Err(_) => (default_code.to_owned(), None),
            },
        };
        let what = if default_code == "XTMM9001" { "an xsl:assert failed" } else { "xsl:message terminated the transformation" };
        let mut e = XPathError::new(code, format!("{what}: {text}"));
        e.code_namespace = namespace;
        e.detail = Some(crate::core::error::ErrorDetail::new(content, true));
        Err(e)
    }

    /// The document xsl:message makes (section 23.1): select's value copied, then the content.
    fn message_document(&self, value: &Content, ctx: &mut Ctx<'_>) -> Result<std::sync::Arc<Document>, XPathError> {
        let mut tree = TreeOut::document(&self.stylesheet.base_uri, &ctx.dc.meter());
        if let Some(select) = &value.select {
            for item in self.eval(select, ctx)? {
                tree.item(&item)?;
            }
        }
        self.body(&value.body, ctx, &mut tree)?;
        tree.finish()
    }

    /// The strings xsl:value-of joins (section 11.4.2): select's atomized value; or the sequence constructor's
    /// result, its adjacent text nodes merged and zero-length ones removed, each item atomized.
    /// select's value: the one a streamed xsl:source-document folded for it (stream_project), else its own.
    fn selected(&self, select: &Expr, ctx: &mut Ctx<'_>) -> Result<Sequence, XPathError> {
        match ctx.state.folded(select) {
            Some(value) => value,
            None => self.eval(select, ctx),
        }
    }

    fn value_of_strings(&self, select: &Option<Expr>, body: &Body, ctx: &mut Ctx<'_>) -> Result<Vec<String>, XPathError> {
        if let Some(select) = select {
            let value = self.selected(select, ctx)?;
            return Self::simple_strings(&value);
        }
        // The items are gone when their strings are taken (which the caller counts): counted apart.
        let mut items = SequenceOut::new(&ctx.dc.meter().apart());
        self.body(body, ctx, &mut items)?;
        Self::simple_strings(&items.items)
    }

    /// Evaluates the sequence constructor body, writing to out. An error that has no place in the stylesheet yet is
    /// given the place of the instruction that was being evaluated (Instr::At).
    pub(super) fn body(&self, body: &[Instr], ctx: &mut Ctx<'_>, out: &mut dyn Out) -> Result<(), XPathError> {
        let mut at = None;
        match self.instructions(body, ctx, out, &mut at) {
            Err(e) => Err(located(e, at)),
            done => done,
        }
    }

    /// body's instructions one after another; at: the place of the one being evaluated, when the body says it.
    fn instructions<'b>(&self, body: &'b [Instr], ctx: &mut Ctx<'_>, out: &mut dyn Out, at: &mut Place<'b>) -> Result<(), XPathError> {
        for instruction in body {
            if let Instr::At(module, line) = instruction {
                *at = Some((module, *line));
                continue;
            }
            ctx.dc.tick()?;
            match instruction {
                Instr::Text(t) => out.text(t)?,
                Instr::TextTemplate(avt) => {
                    let text = self.avt(avt, ctx)?;
                    out.text(&text)?;
                }
                Instr::Sequence(e) => {
                    for item in self.selected(e, ctx)? {
                        out.item(&item)?;
                    }
                }
                Instr::ValueOf(content) => {
                    let text = self.content(content, ctx)?;
                    out.text(&text)?;
                }
                Instr::Unescaped(text) => match text.as_ref() {
                    UnescapedText::Text(t) => out.text_unescaped(t)?,
                    UnescapedText::Template(avt) => out.text_unescaped(&self.avt(avt, ctx)?)?,
                    UnescapedText::ValueOf(content) => out.text_unescaped(&self.content(content, ctx)?)?,
                },
                Instr::If { test, body } => {
                    if effective_boolean_value(&self.eval(test, ctx)?)? {
                        self.body(body, ctx, out)?;
                    }
                }
                Instr::Choose { whens, otherwise } => {
                    let mut chosen = otherwise.as_ref();
                    for (test, body) in whens {
                        if effective_boolean_value(&self.eval(test, ctx)?)? {
                            chosen = Some(body);
                            break;
                        }
                    }
                    if let Some(body) = chosen {
                        self.body(body, ctx, out)?;
                    }
                }
                Instr::ForEach { select, sort, body } => {
                    if ctx.state.is_hole(instruction) {
                        // A streamed xsl:source-document's: its items are processed as the stream is read.
                        out.hole()?;
                        continue;
                    }
                    let mut items = self.eval(select, ctx)?;
                    if !sort.is_empty() {
                        items = self.sort_items(items, sort, ctx)?;
                    }
                    let size = items.len();
                    // The focus changes: there is no current template rule inside (section 6.8).
                    let saved = (ctx.item.take(), ctx.position, ctx.size, ctx.rule.take());
                    let mut result = Ok(());
                    for (i, item) in items.into_iter().enumerate() {
                        ctx.item = Some(item);
                        ctx.position = i + 1;
                        ctx.size = size;
                        result = ctx.dc.tick().and_then(|()| self.body(body, ctx, out));
                        if result.is_err() {
                            break;
                        }
                    }
                    (ctx.item, ctx.position, ctx.size, ctx.rule) = saved;
                    result?;
                }
                Instr::Variable { slot, value } => {
                    let v = self.value(value, ctx, "XTTE0570")?;
                    ctx.frame[*slot] = v;
                }
                Instr::ApplyTemplates { select, implicit, mode, params, sort } => {
                    if ctx.state.is_hole(instruction) {
                        // A streamed template rule's: its items are processed by the streaming that ran the rule.
                        // The parameters it passes (a streamed xsl:source-document's may) are kept for it.
                        if !params.is_empty() {
                            let (normal, tunnel) = self.passed(params, ctx)?;
                            ctx.state.set_hole_params(Some((Arc::new(normal), tunnel)));
                        }
                        out.hole()?;
                        continue;
                    }
                    if *implicit && !matches!(ctx.item, Some(Item::Node(_))) {
                        return Err(XPathError::new("XTTE0510", "xsl:apply-templates without select needs a node as the context item"));
                    }
                    let mut items = self.eval(select, ctx)?;
                    if !sort.is_empty() {
                        items = self.sort_items(items, sort, ctx)?;
                    }
                    let mode = match mode {
                        ModeRef::Current => ctx.mode,
                        ModeRef::Mode(m) => *m,
                    };
                    let (normal, tunnel) = self.passed(params, ctx)?;
                    self.apply(items, mode, &normal, &tunnel, ctx, out)?;
                }
                Instr::CallTemplate { template, params } => {
                    let (normal, tunnel) = self.passed(params, ctx)?;
                    self.invoke(&self.stylesheet.templates[*template], &normal, tunnel, ctx, out)?;
                }
                Instr::Evaluate(evaluate) => self.evaluate_instruction(evaluate, ctx, out)?,
                Instr::Block(body) => self.body(body, ctx, out)?,
                // A streamed xsl:source-document's: its branches are run as the stream is read.
                Instr::Fork(..) if ctx.state.is_hole(instruction) => out.hole()?,
                Instr::Fork(body) => self.body(body, ctx, out)?,
                Instr::Element { name, namespaces, attributes, sets, inherit, body } => {
                    out.start_element(name, namespaces)?;
                    if !inherit {
                        out.no_inherit();
                    }
                    self.use_attribute_sets(sets, ctx, out)?;
                    for (attribute, value) in attributes {
                        let value = self.avt(value, ctx)?;
                        out.attribute(attribute, &value)?;
                    }
                    self.body(body, ctx, out)?;
                    out.end_element()?;
                }
                // The others in a function of their own: their locals would make this frame, which the stylesheet's
                // nesting takes once for each level, larger.
                other => self.other_instruction(other, ctx, out)?,
            }
        }
        Ok(())
    }

    /// The instructions Transformer::body passes on, kept out of its stack frame (the ones it runs itself go back to
    /// it).
    fn other_instruction(&self, instruction: &Instr, ctx: &mut Ctx<'_>, out: &mut dyn Out) -> Result<(), XPathError> {
        match instruction {
            Instr::CopyOf { .. } if ctx.state.is_hole(instruction) => {
                // A streamed xsl:source-document's: the children are copied as the stream is read.
                out.hole()?;
            }
            Instr::CopyOf { select, copy_namespaces, accumulators, base, .. } => {
                for item in self.eval(select, ctx)? {
                    match &item {
                        // copy-accumulators="yes": the copy a raw sequence would hold, its nodes noted as copies; in a
                        // tree, its nodes become the tree's (section 18.2.10).
                        Item::Node(n) if *accumulators && n.is_tree_node() => {
                            let mut copied = SequenceOut::new(&ctx.dc.meter());
                            say_copy_bases(n, base, &mut copied);
                            copied.copy(n, *copy_namespaces)?;
                            for c in copied.items {
                                if let Item::Node(c) = &c {
                                    super::accumulators::note_copy(ctx.dc, &c.doc, &n.doc, vec![(0, n.index, c.doc.node_count() as u32)]);
                                }
                                out.item(&c)?;
                            }
                        }
                        Item::Node(n) => {
                            say_copy_bases(n, base, out);
                            out.copy(n, *copy_namespaces)?;
                        }
                        _ => out.item(&item)?,
                    }
                }
            }
            Instr::Copy { select, copy_namespaces, inherit, sets, body, base } => {
                // With select, the focus changes: there is no current template rule inside (section 6.8).
                let rule = ctx.rule;
                if select.is_some() {
                    ctx.rule = None;
                }
                let result = self.copy(select, [*copy_namespaces, *inherit], sets, body, base, ctx, out);
                ctx.rule = rule;
                result?;
            }
            Instr::NextMatch { params } => {
                let Some((mode, place)) = ctx.rule else {
                    return Err(XPathError::new("XTDE0560", "xsl:next-match is evaluated where there is no current template rule"));
                };
                let (normal, tunnel) = self.passed(params, ctx)?;
                self.apply_one(mode, Candidates::From(place + 1), &normal, &tunnel, ctx, out)?;
            }
            Instr::ApplyImports { params } => {
                let Some((mode, place)) = ctx.rule else {
                    return Err(XPathError::new("XTDE0560", "xsl:apply-imports is evaluated where there is no current template rule"));
                };
                // The rules of the levels the current rule's level imports (section 6.8).
                let s = &self.stylesheet;
                let rule = &s.rules[s.modes[mode].rules[place]];
                let (normal, tunnel) = self.passed(params, ctx)?;
                self.apply_one(mode, Candidates::Imported(rule.low..rule.precedence), &normal, &tunnel, ctx, out)?;
            }
            Instr::ComputedElement { name, namespace, bindings, sets, inherit, body } => {
                let lexical = self.avt(name, ctx)?;
                let namespace = namespace.as_ref().map(|n| self.avt(n, ctx)).transpose()?;
                let name = Self::computed_name(&lexical, namespace, bindings, true, ["XTDE0820", "XTDE0830", "XTDE0835"])?;
                out.start_element(&name, &[])?;
                if !inherit {
                    out.no_inherit();
                }
                self.use_attribute_sets(sets, ctx, out)?;
                self.body(body, ctx, out)?;
                out.end_element()?;
            }
            Instr::ComputedAttribute { name, namespace, bindings, value } => {
                let lexical = self.avt(name, ctx)?;
                let namespace = namespace.as_ref().map(|n| self.avt(n, ctx)).transpose()?;
                if namespace.is_none() && lexical.trim() == "xmlns" {
                    return Err(XPathError::new("XTDE0855", "an attribute cannot be named xmlns"));
                }
                let name = Self::computed_name(&lexical, namespace, bindings, false, ["XTDE0850", "XTDE0860", "XTDE0865"])?;
                let text = self.content(value, ctx)?;
                out.attribute(&name, &text)?;
            }
            Instr::Comment(value) => {
                let text = self.content(value, ctx)?;
                // A space after each '-' that another '-' follows or that ends the comment (section 11.6).
                let chars: Vec<char> = text.chars().collect();
                let mut fixed = String::with_capacity(text.len());
                for (i, c) in chars.iter().enumerate() {
                    fixed.push(*c);
                    if *c == '-' && chars.get(i + 1).is_none_or(|n| *n == '-') {
                        fixed.push(' ');
                    }
                }
                out.comment(&fixed)?;
            }
            Instr::ProcessingInstruction { name, value } => {
                let target = self.avt(name, ctx)?.trim_matches(xmlchars::is_whitespace).to_owned();
                if !xmlchars::is_ncname(&target) || target.eq_ignore_ascii_case("xml") {
                    return Err(XPathError::new("XTDE0890", format!("\"{target}\" cannot name a processing instruction")));
                }
                let text = self.content(value, ctx)?;
                let data = text.trim_start_matches(xmlchars::is_whitespace).replace("?>", "? >");
                out.processing_instruction(&target, &data)?;
            }
            Instr::Namespace { name, value } => {
                let prefix = self.avt(name, ctx)?.trim_matches(xmlchars::is_whitespace).to_owned();
                let uri = self.content(value, ctx)?;
                if !(prefix.is_empty() || xmlchars::is_ncname(&prefix)) || prefix == "xmlns" {
                    return Err(XPathError::new("XTDE0920", format!("\"{prefix}\" cannot be a namespace prefix")));
                }
                if uri.is_empty() {
                    return Err(XPathError::new("XTDE0930", "a namespace node needs a URI"));
                }
                if (prefix == "xml") != (uri == crate::xml::XML_NAMESPACE) {
                    return Err(XPathError::new("XTDE0925", "the prefix xml and the XML namespace go only together"));
                }
                // Any string is an xs:anyURI (XSD 1.1, the types of this processor); the xmlns namespace is none.
                if uri == XMLNS_NAMESPACE {
                    return Err(XPathError::new("XTDE0905", "a namespace node cannot bind the xmlns namespace"));
                }
                out.namespace(&prefix, &uri)?;
            }
            Instr::ForEachGroup(..) if ctx.state.is_hole(instruction) => out.hole()?,
            Instr::ForEachGroup(g) => self.for_each_group(g, ctx, out)?,
            Instr::Merge(m) => self.merge(m, ctx, out)?,
            Instr::Number(n) => self.number(n, ctx, out)?,
            Instr::AnalyzeString(a) => self.analyze_string(a, ctx, out)?,
            // A streamed xsl:source-document's: its items are processed as the stream is read.
            Instr::Iterate(..) if ctx.state.is_hole(instruction) => out.hole()?,
            Instr::Iterate(it) => self.iterate(it, ctx, out)?,
            Instr::NextIteration(params) => self.next_iteration(params, ctx)?,
            Instr::Break(ending) => {
                self.ending(ending, ctx, out)?;
                ctx.breaking = true;
            }
            Instr::PerformSort { select, sort, body } => {
                let items = match select {
                    Some(select) => self.eval(select, ctx)?,
                    None => {
                        let mut items = SequenceOut::marking(out.keeps_marks(), &ctx.dc.meter());
                        self.body(body, ctx, &mut items)?;
                        items.items
                    }
                };
                for item in self.sort_items(items, sort, ctx)? {
                    out.item(&item)?;
                }
            }
            Instr::Unavailable(name) => return Err(XPathError::new("XTDE1450", format!("the extension instruction {name} is not available and has no xsl:fallback"))),
            Instr::Fail { code, message } => return Err(XPathError::new(*code, message.clone())),
            Instr::Document(body) => {
                // Its content is in the caller's output state (section 25.2).
                let mut tree = TreeOut::document(&self.stylesheet.base_uri, &ctx.dc.meter()).marking(out.keeps_marks());
                self.body(body, ctx, &mut tree)?;
                out.item(&Item::Node(NodeRef::root(&tree.finish()?)))?;
            }
            Instr::Message { value, terminate, error_code, bindings } => self.message(value, terminate, error_code, bindings, ctx)?,
            Instr::ResultDocument(rd) => self.result_document(rd, ctx)?,
            Instr::SourceDocument(sd) => self.source_document(sd, ctx, out)?,
            Instr::Try(t) => self.try_instruction(t, ctx, out)?,
            Instr::Assert(a) => self.assert(a, ctx)?,
            // Transformer::body takes it itself.
            Instr::At(..) => {}
            Instr::Conditional(body) => self.conditional(body, ctx, out)?,
            // Only in an Instr::Conditional, which evaluates them itself.
            Instr::OnEmpty(ending) | Instr::OnNonEmpty(ending) => self.ending(ending, ctx, out)?,
            Instr::WherePopulated(body) => self.where_populated(body, ctx, out)?,
            Instr::Map(body) => self.xsl_map(body, ctx, out)?,
            Instr::MapEntry(m) => self.xsl_map_entry(m, ctx, out)?,
            Instr::Text(_)
            | Instr::TextTemplate(_)
            | Instr::Sequence(_)
            | Instr::ValueOf(_)
            | Instr::Unescaped(_)
            | Instr::If { .. }
            | Instr::Choose { .. }
            | Instr::ForEach { .. }
            | Instr::Variable { .. }
            | Instr::ApplyTemplates { .. }
            | Instr::CallTemplate { .. }
            | Instr::Evaluate(_)
            | Instr::Block(_)
            | Instr::Fork(_)
            | Instr::Element { .. } => self.body(std::slice::from_ref(instruction), ctx, out)?,
        }
        Ok(())
    }
}

/// The start of a copy of the element node (copy_item): its name and, with copy_namespaces, its in-scope namespaces.
pub(super) fn start_copy(node: &NodeRef, copy_namespaces: bool, base: &str, out: &mut dyn Out) -> Result<(), XPathError> {
    let name = OutName { prefix: node.prefix().to_owned(), uri: node.namespace_uri().to_owned(), local: node.local_name().to_owned() };
    let namespaces: Vec<crate::xml::NamespaceDecl> = if copy_namespaces {
        let names = node.doc.names();
        crate::tree::in_scope_bindings(&node.doc, node.index)
            .iter()
            .map(|b| crate::xml::NamespaceDecl { prefix: names.prefix(b.prefix).to_owned(), uri: names.uri_text(b.uri).to_owned() })
            .filter(|d| d.prefix != "xml")
            .collect()
    } else {
        Vec::new()
    };
    say_copy_bases(node, base, out);
    out.start_element(&name, &namespaces)
}

/// Tells out the base URIs of the copy of node it is given next (Out::copy_bases): for a node that has one of its
/// own in a tree without a document node.
pub(super) fn say_copy_bases(node: &NodeRef, instruction: &str, out: &mut dyn Out) {
    if matches!(node.kind(), NodeKind::Element | NodeKind::Text | NodeKind::Comment | NodeKind::ProcessingInstruction) {
        out.copy_bases(&|| crate::xpath::fn_doc::node_base_uri(node, &mut || Ok(())).ok().flatten(), instruction);
    }
}
