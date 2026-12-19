//! Accumulators (XSLT 3.0 section 18.2): the xsl:accumulator declarations compiled, the trees each one is applicable
//! to, and for each accumulator and document a table of every node's pre-descent and post-descent values. A table is
//! filled as values are asked for: the traversal of section 18.2.4 is advanced one event at a time, without recursion,
//! as far as the value asked for, so a value asked for while its own traversal is under way and not yet there is a
//! cycle (XTDE3400). The nodes of a copy made by fn:copy-of, fn:snapshot or xsl:copy-of copy-accumulators="yes" have
//! the values of the nodes they were copied from (section 18.2.10). A document xsl:source-document or xsl:merge-source
//! reads with other accumulators applicable than fn:doc's is a tree of its own (Transformer::read_source).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use super::compile::{Compiler, Local, same_name, static_error};
use super::eval::{Ctx, Transformer};
use super::functions::{XsltState, eqname, string_argument};
use super::instructions::{Body, Expr};
use super::out::SequenceOut;
use super::patterns::Pattern;
use crate::core::error::XPathError;
use crate::core::xmlchars;
use crate::tree::stream::{StreamCursor, StreamStep};
use crate::tree::{Document, NodeKind, NodeRef};
use crate::xdm::item::{Item, QNameValue, Sequence};
use crate::xpath::DynamicContext;
use crate::xpath::functions::CallContext;
use crate::xpath::sequence_types::{SeqTypeC, coerce_argument, parse_resolved_sequence_type};

/// An accumulator (section 18.2.1): the xsl:accumulator declaration of its name with the highest import precedence.
pub(crate) struct Accumulator {
    /// The package it is declared in, by its number among the packages of the stylesheet: an accumulator is local
    /// to its package (section 3.5.5).
    pub instance: usize,
    pub name: QNameValue,
    /// initial-value, which sees the global variables (and a frame of initial_frame slots).
    pub initial: Expr,
    pub initial_frame: usize,
    /// as: the type the values are converted to (none: item()*).
    pub as_type: Option<SeqTypeC>,
    pub rules: Vec<AccumulatorRule>,
    /// streamable="yes": applicable to a streamed document (section 18.2.2).
    pub streamable: bool,
    /// The local names of the accumulators its initial value and rules ask the value of by a literal name: on a stream
    /// their events come first (Transformer::streamed_list).
    pub refers: Vec<String>,
}

/// An xsl:accumulator-rule: its match pattern and phase, and select or its content, which see $value in slot 0 of a
/// frame of frame_size slots.
pub(crate) struct AccumulatorRule {
    pub patterns: Vec<Pattern>,
    /// phase="end".
    pub end: bool,
    pub select: Option<Expr>,
    pub body: Body,
    pub frame_size: usize,
    /// Whether select or the content refers to $value: the value a rule computes from an error is that error
    /// (section 18.2.5), and a rule that does not refer to it computes a value of its own.
    pub uses_value: bool,
}

/// The accumulators applicable to a tree (section 18.2.2): all, or those of these indexes in Stylesheet::accumulators.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Applicable {
    All,
    Only(Vec<usize>),
}

impl Default for Applicable {
    /// An xsl:mode without use-accumulators, and a mode no xsl:mode declares: none.
    fn default() -> Self {
        Self::Only(Vec::new())
    }
}

impl Applicable {
    fn includes(&self, a: usize) -> bool {
        match self {
            Self::All => true,
            Self::Only(list) => list.contains(&a),
        }
    }

    /// A value Compiler::use_accumulators gave (none: the attribute is absent).
    pub(crate) fn of(value: Option<&str>) -> Self {
        match value {
            Some("#all") => Self::All,
            Some(list) => Self::Only(list.split(' ').filter_map(|t| t.parse().ok()).collect()),
            None => Self::default(),
        }
    }
}

impl Compiler {
    /// An xsl:accumulator declaration (section 18.2.1): its name, initial-value (XTSE0010 without), as, streamable
    /// (yes or no: whether it is applicable to a document read for streaming), and one or more xsl:accumulator-rule
    /// children (XTSE0010 for none; check_content has made sure there is nothing else).
    pub(super) fn accumulator_declaration(&mut self, e: u32) -> Result<Accumulator, XPathError> {
        let name = self.required_name(e)?;
        let streamable = self.yes_no(e, "streamable", false)?;
        self.scope.clear();
        self.frame_size = 0;
        let initial = self.required_xpath(e, "initial-value")?;
        let initial_frame = self.frame_size;
        let as_type = match self.owned(e, "as") {
            Some(text) => Some(parse_resolved_sequence_type(&text, &self.static_context(e)?)?),
            None => None,
        };
        let mut rules = Vec::new();
        for c in self.children(e) {
            if self.doc.kind_of(c) == NodeKind::Element {
                rules.push(self.accumulator_rule(c)?);
            }
        }
        if rules.is_empty() {
            return Err(static_error("XTSE0010", format!("xsl:accumulator {} has no xsl:accumulator-rule", name.local)));
        }
        Ok(Accumulator { instance: self.instance, name, initial, initial_frame, as_type, rules, streamable, refers: self.accumulators_referred(e) })
    }

    /// The local names in the accumulator-before and accumulator-after calls with a literal name in the attributes
    /// of e and the elements under it.
    fn accumulators_referred(&self, e: u32) -> Vec<String> {
        let mut names = Vec::new();
        let mut stack = vec![e];
        while let Some(n) = stack.pop() {
            let first = self.doc.first_attribute_of(n);
            for a in first..first + self.doc.attribute_count_of(n) {
                let text = self.doc.attribute_value(a);
                for call in ["accumulator-before(", "accumulator-after("] {
                    for (at, _) in text.match_indices(call) {
                        let rest = text[at + call.len()..].trim_start_matches(xmlchars::is_whitespace);
                        let Some(quote) = rest.chars().next().filter(|q| matches!(q, '\'' | '"')) else { continue };
                        if let Some(end) = rest[1..].find(quote) {
                            let name = rest[1..1 + end].trim_matches(xmlchars::is_whitespace);
                            names.push(name.rsplit([':', '}']).next().unwrap_or(name).to_owned());
                        }
                    }
                }
            }
            stack.extend(self.children(n).into_iter().filter(|&c| self.doc.kind_of(c) == NodeKind::Element));
        }
        names
    }

    /// An xsl:accumulator-rule: match (XTSE0010 without; $value is not in scope there), phase start or end
    /// (XTSE0020), and select or content - not both (XTSE0010) - in whose scope $value is.
    fn accumulator_rule(&mut self, r: u32) -> Result<AccumulatorRule, XPathError> {
        self.scope.clear();
        self.frame_size = 0;
        let Some(text) = self.owned(r, "match") else {
            return Err(static_error("XTSE0010", "xsl:accumulator-rule needs a match attribute"));
        };
        let patterns = self.pattern(r, &text)?;
        let end = match self.attribute(r, "phase").map(|p| p.trim_matches(xmlchars::is_whitespace)) {
            None | Some("start") => false,
            Some("end") => true,
            Some(other) => return Err(static_error("XTSE0020", format!("phase=\"{other}\" is not start or end"))),
        };
        let value = QNameValue { prefix: String::new(), uri: String::new(), local: "value".to_owned() };
        self.scope.push(Local { name: value, slot: 0, used: false });
        self.frame_size = 1;
        let select = self.optional_xpath(r, "select")?;
        if select.is_some() && self.has_content(r) {
            return Err(static_error("XTSE0010", "an xsl:accumulator-rule with a select attribute has no content"));
        }
        let body = self.body(r)?;
        let uses_value = self.scope.first().is_some_and(|l| l.used);
        Ok(AccumulatorRule { patterns, end, select, body, frame_size: self.frame_size, uses_value })
    }

    /// use-accumulators at e (section 18.2.2): #all, or the names of declared accumulators, each once; XTSE3300 for a
    /// token that is no EQName, #all with another token, a name twice, a name no accumulator has. A name need not be
    /// of an accumulator declared streamable="yes" (xslt30-test's accumulator-001 names one with streamable="no"): a
    /// streamed document has only those (Transformer::streamed_list). The value, as the attributes of xsl:mode compare it
    /// (XTSE0545): "#all", or the accumulators' places in Stylesheet::accumulators ascending, between spaces.
    pub(super) fn use_accumulators(&self, e: u32, list: &str) -> Result<String, XPathError> {
        let bad = |why: String| static_error("XTSE3300", format!("use-accumulators=\"{list}\" {why}"));
        let tokens: Vec<&str> = list.split(xmlchars::is_whitespace).filter(|t| !t.is_empty()).collect();
        let places = |own: &mut dyn Iterator<Item = usize>| own.map(|a| (self.accumulator_base + a).to_string()).collect::<Vec<_>>().join(" ");
        if tokens.contains(&"#all") {
            if tokens.len() != 1 {
                return Err(bad("has #all with another token".to_owned()));
            }
            // All the accumulators of this package (section 3.5.5): where the stylesheet has other packages, by
            // their places.
            return Ok(if self.build.instances == 1 { "#all".to_owned() } else { places(&mut (0..self.accumulator_names.len())) });
        }
        let mut found: Vec<usize> = Vec::new();
        for t in tokens {
            let name = self.qname(e, t).map_err(|_| bad(format!("has {t}, which is no EQName")))?;
            let Some(a) = self.accumulator_names.iter().position(|(n, _)| same_name(n, &name)) else {
                return Err(bad(format!("names {t}, which is no declared accumulator")));
            };
            if found.contains(&a) {
                return Err(bad(format!("names {t} twice")));
            }
            found.push(a);
        }
        found.sort_unstable();
        Ok(places(&mut found.into_iter()))
    }

    /// The accumulators use-accumulators at e makes applicable to the documents xsl:source-document or
    /// xsl:merge-source reads (section 18.2.2): none without it.
    pub(super) fn applicable(&self, e: u32) -> Result<Applicable, XPathError> {
        let value = self.owned(e, "use-accumulators").map(|list| self.use_accumulators(e, &list)).transpose()?;
        Ok(Applicable::of(value.as_deref()))
    }
}

/// What a transformation knows of accumulators.
#[derive(Default)]
pub(crate) struct AccumulatorState {
    /// By document number: the accumulators applicable to the trees of a document where not all are.
    applicable: HashMap<u64, Applicable>,
    /// By the number of the document fn:doc gives and the accumulators applicable: the tree of its own
    /// xsl:source-document and xsl:merge-source read for them (Transformer::read_source).
    read: HashMap<(u64, Applicable), Arc<Document>>,
    /// By document number: what a copy's nodes are copies of.
    copies: HashMap<u64, Copied>,
    /// By accumulator and document number.
    tables: HashMap<(usize, u64), Arc<Mutex<Table>>>,
    /// By accumulator and stream number: the values on a document being read as a stream (tree::stream).
    streams: HashMap<(usize, u64), StreamValues>,
}

/// One accumulator's values on a stream, as far as it has been read (section 18.2.4's traversal, one event at a time
/// as the stream's steps come): the pre-descent value of each node started and not ended, by its serial number,
/// innermost last; the accumulator variable; and the values of the node whose end event was the last.
#[derive(Default)]
struct StreamValues {
    open: Vec<(u64, Arc<Value>)>,
    current: Option<Arc<Value>>,
    ended: Option<(u64, Arc<Value>, Arc<Value>)>,
    /// The error of the initial value: the error of every value of the stream (section 18.2.5).
    failed: Option<XPathError>,
}

/// The nodes of a copy: runs (first in the copy, first in source, how many), each the same nodes in both.
struct Copied {
    source: Arc<Document>,
    runs: Vec<(u32, u32, u32)>,
}

/// A value of an accumulator, or the error computing it gave (section 18.2.5).
type Value = Result<Sequence, XPathError>;

const NONE: u32 = u32::MAX;

/// The content of initial-value, which has none.
const NO_BODY: Body = Vec::new();

/// One accumulator's values for the trees of one document: the traversal so far.
struct Table {
    /// Each node's pre-descent and post-descent value: an index in values (NONE: not computed yet).
    before: Vec<u32>,
    after: Vec<u32>,
    values: Vec<Arc<Value>>,
    /// The accumulator variable: an index in values.
    current: u32,
    /// The next node whose first visit is to come, and the nodes visited once, innermost last.
    next: u32,
    open: Vec<u32>,
    /// Whether an event is being computed.
    busy: bool,
    /// The error of the initial value: the error of every value of the tree (section 18.2.5).
    failed: Option<XPathError>,
    /// A copy of part of a streamed document (Transformer::stream_cut_accumulators): its values are the ones the
    /// stream gave, and a value not given is not computed.
    frozen: bool,
}

impl Table {
    fn new(nodes: usize) -> Self {
        Self { before: vec![NONE; nodes], after: vec![NONE; nodes], values: Vec::new(), current: NONE, next: 0, open: Vec::new(), busy: false, failed: None, frozen: false }
    }

    /// The next event of the traversal of doc's trees (section 18.2.4): (node, whether it is the end event). A node's
    /// end event comes before the start event of the next node that is not one of its descendants.
    fn next_event(&self, doc: &Document) -> Option<(u32, bool)> {
        let count = doc.node_count() as u32;
        if let Some(&top) = self.open.last()
            && (self.next >= count || doc.depth_of(self.next) <= doc.depth_of(top))
        {
            return Some((top, true));
        }
        (self.next < count).then_some((self.next, false))
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Notes that the documents of the initial match selection's nodes have the initial mode's accumulators (section
/// 18.2.2).
pub(super) fn set_applicable(state: &XsltState, items: &[Item], applicable: &Applicable) {
    if state.transformer.stylesheet.accumulators.is_empty() {
        return;
    }
    let mut known = state.accumulators();
    for item in items {
        if let Item::Node(n) = item {
            known.applicable.insert(n.doc.document_number(), applicable.clone());
        }
    }
}

impl Transformer {
    /// The document at absolute that xsl:source-document or xsl:merge-source reads (section 18.2.2): as fn:doc reads
    /// it (XTDE1500 for one written, FODC0002 for none), the accumulators use-accumulators gave applicable - streamed,
    /// only those declared streamable, as on a streamed document. Where those are the ones applicable to the document
    /// fn:doc gives, it is that document; else a tree of its own, the same one each time for the same document and
    /// accumulators, so that what is applicable to one tree does not change for the other. instance: the package the
    /// instruction is in.
    pub(super) fn read_source(&self, ctx: &mut Ctx<'_>, absolute: &str, base: &str, applicable: &Applicable, streamed: bool, instance: usize) -> Result<Arc<Document>, XPathError> {
        ctx.dc.check_readable(absolute)?;
        // A library package reads it with its own whitespace stripping (section 4.4).
        let doc = if instance == 0 {
            ctx.dc.document(absolute, base)
        } else {
            let before = ctx.dc.swap_document_filter(instance, super::strip::library_filter(&self.stylesheet.libraries, instance));
            let doc = ctx.dc.document(absolute, base);
            ctx.dc.swap_document_filter(before.0, before.1);
            doc
        };
        let doc = doc.map_err(|why| XPathError::new("FODC0002", format!("cannot read {absolute}: {why}")))?;
        let declared = &self.stylesheet.accumulators;
        if declared.is_empty() {
            return Ok(doc);
        }
        let wanted = match applicable {
            Applicable::All if !streamed => Applicable::All,
            _ if streamed => Applicable::Only(self.streamed_list(applicable)),
            a => a.clone(),
        };
        let wanted = match wanted {
            Applicable::Only(list) if list.len() == declared.len() => Applicable::All,
            w => w,
        };
        let mut known = ctx.state.accumulators();
        if *known.applicable.get(&doc.document_number()).unwrap_or(&Applicable::All) == wanted {
            return Ok(doc);
        }
        let key = (doc.document_number(), wanted);
        if let Some(tree) = known.read.get(&key) {
            return Ok(tree.clone());
        }
        let tree = Arc::new(doc.without(&vec![true; doc.node_count()]).0);
        known.applicable.insert(tree.document_number(), key.1.clone());
        known.read.insert(key, tree.clone());
        Ok(tree)
    }

    /// Whether every accumulator of applicable is declared streamable: a streamed document has them all.
    pub(super) fn all_streamable(&self, applicable: &Applicable) -> bool {
        self.stylesheet.accumulators.iter().enumerate().all(|(a, d)| d.streamable || !applicable.includes(a))
    }

    /// The accumulators of applicable that a streamed document has: those declared streamable (section 18.2.2). One
    /// that another asks the value of comes before it, so that at each event of the stream its value is there to
    /// be asked for (but in a cycle).
    pub(super) fn streamed_list(&self, applicable: &Applicable) -> Vec<usize> {
        let declared = &self.stylesheet.accumulators;
        let mut left: Vec<usize> = (0..declared.len()).filter(|&a| declared[a].streamable && applicable.includes(a)).collect();
        let mut list = Vec::with_capacity(left.len());
        while !left.is_empty() {
            let waits = |a: usize| declared[a].refers.iter().any(|r| left.iter().any(|&b| b != a && declared[b].name.local == *r && declared[b].instance == declared[a].instance));
            let next = left.iter().position(|&a| !waits(a)).unwrap_or(0);
            list.push(left.remove(next));
        }
        list
    }
}

/// Notes, in a transformation of a stylesheet with accumulators, that the nodes of copy (a tree just made) are copies
/// of nodes of source: runs as Copied has them, which must give each node of copy and the same tree structure (else
/// nothing is noted, and copy's values are its own).
pub(crate) fn note_copy(dc: &DynamicContext, copy: &Arc<Document>, source: &Arc<Document>, runs: Vec<(u32, u32, u32)>) {
    let Some(state) = dc.extension.clone().and_then(|e| e.downcast::<XsltState>().ok()) else {
        return;
    };
    if state.transformer.stylesheet.accumulators.is_empty() {
        return;
    }
    let covered: u64 = runs.iter().map(|r| u64::from(r.2)).sum();
    let same = |(c, s, n): (u32, u32, u32)| {
        let (c, s, n) = (c as usize, s as usize, n as usize);
        if c + n > copy.node_count() || s + n > source.node_count() {
            return false;
        }
        let depth = |d: &Document, i: usize, first: usize| i64::from(d.depth_of(i as u32)) - i64::from(d.depth_of(first as u32));
        (0..n).all(|k| copy.kind_of((c + k) as u32) == source.kind_of((s + k) as u32) && depth(copy, c + k, c) == depth(source, s + k, s))
    };
    if covered != copy.node_count() as u64 || !runs.iter().all(|&r| same(r)) {
        return;
    }
    state.accumulators().copies.insert(copy.document_number(), Copied { source: source.clone(), runs });
}

/// fn:accumulator-before and fn:accumulator-after (sections 18.2.6, 18.2.7): the value the accumulator the argument
/// names (XTDE3340) has before or after the context node - absent: XTDE3350; no node, or an attribute or namespace
/// node: XTTE3360 - in a tree it is applicable to (XTDE3362). A copy's node has the values of the node it was copied
/// from.
pub(super) fn accumulator_function(call: &mut CallContext<'_>, args: &mut [Sequence], after: bool, instance: usize) -> Result<Sequence, XPathError> {
    let Some(state) = call.dynamic.extension.clone().and_then(|e| e.downcast::<XsltState>().ok()) else {
        return Err(XPathError::new("XTDE3340", "an accumulator function is called outside a transformation"));
    };
    let transformer = &state.transformer;
    let (uri, local) = eqname(&string_argument(args, 0)?, call, "XTDE3340", "")?;
    let Some(a) = transformer.stylesheet.accumulators.iter().position(|d| d.instance == instance && d.name.uri == uri && d.name.local == local) else {
        return Err(XPathError::new("XTDE3340", format!("no xsl:accumulator declaration is named {local}")));
    };
    let node = match call.focus.item {
        None => return Err(XPathError::new("XTDE3350", "an accumulator function is called where there is no context item")),
        Some(Item::Node(n)) if n.is_tree_node() => n.clone(),
        Some(_) => return Err(XPathError::new("XTTE3360", "an accumulator function is called where the context item is no node, or an attribute or namespace node")),
    };
    let (doc, index, applicable) = {
        let known = state.accumulators();
        let (mut doc, mut index) = (node.doc.clone(), node.index);
        while let Some(copied) = known.copies.get(&doc.document_number()) {
            let Some(&(c, s, _)) = copied.runs.iter().find(|&&(c, _, n)| index >= c && index - c < n) else {
                break;
            };
            index = s + (index - c);
            doc = copied.source.clone();
        }
        // A copy of part of a stream that no one gave accumulators has none (xsl:source-document without
        // use-accumulators): its values are not the stream's.
        let applicable = known.applicable.get(&doc.values_number()).map_or(doc.stream_serial(0).is_none(), |ap| ap.includes(a));
        (doc, index, applicable)
    };
    if !applicable {
        return Err(XPathError::new("XTDE3362", format!("accumulator {local} is not applicable to the tree of the context node")));
    }
    let mut ctx = Ctx { dc: call.dynamic, frame: Vec::new(), item: None, position: 0, size: 0, mode: transformer.stylesheet.default_mode, rule: None, tunnel: Arc::new(Vec::new()), passing: Arc::new(Vec::new()), state: state.clone(), breaking: false };
    transformer.accumulator_value(a, &doc, index, after, &mut ctx)
}

/// What an event changed: the initial value it started a tree with (a root's start event), and the value of the
/// rule that matched (none: the value is as it was).
type Changes = (Option<Arc<Value>>, Option<Value>);

impl Transformer {
    /// Accumulator a's value before (or after) node index of doc: the traversal of its table advanced to it first.
    pub(super) fn accumulator_value(&self, a: usize, doc: &Arc<Document>, index: u32, after: bool, ctx: &mut Ctx<'_>) -> Result<Sequence, XPathError> {
        let acc = &self.stylesheet.accumulators[a];
        if doc.is_spine()
            && let Some(serial) = doc.stream_serial(index)
        {
            return streamed_value(&ctx.state, a, acc, doc.order_number(), serial, after);
        }
        let table = ctx.state.accumulators().tables.entry((a, doc.document_number())).or_insert_with(|| Arc::new(Mutex::new(Table::new(doc.node_count())))).clone();
        loop {
            ctx.dc.tick()?;
            let (node, end, old) = {
                let mut t = lock(&table);
                if let Some(e) = &t.failed {
                    return Err(e.clone());
                }
                let v = if after { t.after[index as usize] } else { t.before[index as usize] };
                if v != NONE {
                    return (*t.values[v as usize]).clone();
                }
                if t.frozen {
                    return Err(not_known(acc, after));
                }
                if t.busy {
                    return Err(XPathError::new("XTDE3400", format!("the value of accumulator {} is needed in the course of computing it", acc.name.local)));
                }
                let Some((node, end)) = t.next_event(doc) else {
                    return Err(XPathError::new("KXNI0001", "the traversal of a tree ended before the node an accumulator's value is asked for"));
                };
                t.busy = true;
                // A root's start event begins the traversal of its tree with the initial value.
                let old = (end || doc.depth_of(node) != 0).then(|| t.values[t.current as usize].clone());
                (node, end, old)
            };
            let changes = self.accumulator_event(acc, doc, node, end, old, ctx);
            let mut t = lock(&table);
            t.busy = false;
            let (initial, new) = changes?;
            if let Some(initial) = initial {
                if let Err(e) = &*initial {
                    t.failed = Some(e.clone());
                    return Err(e.clone());
                }
                t.values.push(initial);
                t.current = (t.values.len() - 1) as u32;
            }
            if let Some(new) = new {
                t.values.push(Arc::new(new));
                t.current = (t.values.len() - 1) as u32;
            }
            let current = t.current;
            if end {
                t.after[node as usize] = current;
                t.open.pop();
            } else {
                t.before[node as usize] = current;
                t.open.push(node);
                t.next += 1;
            }
        }
    }

    /// Section 18.2.4's delta function for the event (node, end) with the value old (none: node is a root, and the
    /// initial value is evaluated with it as the focus): the last rule of the phase whose pattern matches node (an
    /// error in a pattern is no match), with node as a singleton focus and old as $value - an error when old is one
    /// and the rule refers to $value. The default mode, no current template rule, group, merge or captured substrings,
    /// temporary output state.
    fn accumulator_event(&self, acc: &Accumulator, doc: &Arc<Document>, node: u32, end: bool, old: Option<Arc<Value>>, ctx: &mut Ctx<'_>) -> Result<Changes, XPathError> {
        let saved = (ctx.item.take(), ctx.position, ctx.size, ctx.rule.take(), ctx.mode, std::mem::replace(&mut ctx.tunnel, Arc::new(Vec::new())));
        ctx.mode = self.stylesheet.default_mode;
        let result = self.outside(ctx, |s, ctx| {
            let item = Item::Node(NodeRef::node(doc, node));
            let (initial, old) = match old {
                Some(old) => (None, old),
                None => {
                    let z = Arc::new(s.accumulator_eval(acc, Some(&acc.initial), &NO_BODY, vec![Sequence::new(); acc.initial_frame], item.clone(), ctx)?);
                    (Some(z.clone()), z)
                }
            };
            let mut chosen = None;
            for rule in acc.rules.iter().rev().filter(|r| r.end == end) {
                if s.patterns_match(&rule.patterns, &item, ctx)? {
                    chosen = Some(rule);
                    break;
                }
            }
            let Some(rule) = chosen else {
                return Ok((initial, None));
            };
            let mut frame = vec![Sequence::new(); rule.frame_size.max(1)];
            match &*old {
                Err(e) if rule.uses_value => return Ok((initial, Some(Err(e.clone())))),
                Err(_) => {}
                Ok(v) => frame[0] = v.clone(),
            }
            Ok((initial, Some(s.accumulator_eval(acc, rule.select.as_ref(), &rule.body, frame, item, ctx)?)))
        });
        (ctx.item, ctx.position, ctx.size, ctx.rule, ctx.mode, ctx.tunnel) = saved;
        result
    }

    /// The value of select - without it, of body - with item as a singleton focus and frame as the frame, converted to
    /// the accumulator's type: an error is the value (section 18.2.5), but for the limits' (KXLM), which end the
    /// transformation.
    fn accumulator_eval(&self, acc: &Accumulator, select: Option<&Expr>, body: &Body, frame: Vec<Sequence>, item: Item, ctx: &mut Ctx<'_>) -> Result<Value, XPathError> {
        let saved = std::mem::replace(&mut ctx.frame, frame);
        let value = self.with_focus(item, ctx, |s, ctx| match select {
            Some(e) => s.eval(e, ctx),
            None => {
                let mut items = SequenceOut::new(&ctx.dc.meter());
                s.body(body, ctx, &mut items)?;
                Ok(items.items)
            }
        });
        ctx.frame = saved;
        let value = value.and_then(|v| match &acc.as_type {
            Some(t) => coerce_argument(v, t),
            None => Ok(v),
        });
        match value {
            Err(e) if e.code.starts_with("KXLM") => Err(e),
            value => Ok(value),
        }
    }
}

/// The error for a value a stream has not given (yet, or any more): the value after a node whose end has not been
/// read, or the values of a node the stream has gone past.
fn not_known(acc: &Accumulator, after: bool) -> XPathError {
    let which = if after { "after" } else { "before" };
    XPathError::new("KXNI0001", format!("the value of accumulator {} {which} this node is not known where the stream is", acc.name.local))
}

/// Accumulator a's value before (or after) the node of the stream with that serial number: known for a node started
/// and not ended (before only) and for the node whose end was read last.
fn streamed_value(state: &XsltState, a: usize, acc: &Accumulator, stream: u64, serial: u64, after: bool) -> Result<Sequence, XPathError> {
    let known = state.accumulators();
    let Some(v) = known.streams.get(&(a, stream)) else {
        return Err(not_known(acc, after));
    };
    if let Some(e) = &v.failed {
        return Err(e.clone());
    }
    let value = match &v.ended {
        Some((s, before, end)) if *s == serial => Some(if after { end } else { before }),
        _ if after => None,
        _ => v.open.iter().rev().find(|(s, _)| *s == serial).map(|(_, before)| before),
    };
    match value {
        Some(value) => (**value).clone(),
        None => Err(not_known(acc, after)),
    }
}

/// Notes that the accumulators applicable to the document read as stream number stream are those of these indexes
/// (streamable ones: section 18.2.2).
pub(super) fn stream_applicable(state: &XsltState, stream: u64, applicable: &[usize]) {
    state.accumulators().applicable.insert(stream, Applicable::Only(applicable.to_vec()));
}

/// Forgets a stream's values, when it has been read.
pub(super) fn end_stream(state: &XsltState, stream: u64) {
    let mut known = state.accumulators();
    known.streams.retain(|(_, s), _| *s != stream);
    known.applicable.remove(&stream);
}

impl Transformer {
    /// The accumulators applicable to the document read as stream number stream (stream_applicable), none or some.
    pub(super) fn streamed_accumulators(&self, stream: u64, ctx: &Ctx<'_>) -> Option<Vec<usize>> {
        if self.stylesheet.accumulators.is_empty() {
            return None;
        }
        match ctx.state.accumulators().applicable.get(&stream) {
            Some(Applicable::Only(list)) if !list.is_empty() => Some(list.clone()),
            _ => None,
        }
    }

    /// The cursor's next step, the accumulators applicable to its stream advanced by it (section 18.2.4); a text
    /// node white space stripping removes is no event.
    pub(super) fn stream_step(&self, cursor: &mut StreamCursor<'_>, ctx: &mut Ctx<'_>, unreadable: &dyn Fn(String) -> XPathError) -> Result<Option<StreamStep>, XPathError> {
        let step = cursor.next_step().map_err(|e| unreadable(e.describe()))?;
        if let Some(step) = &step
            && let Some(list) = self.streamed_accumulators(cursor.stream_number(), ctx)
        {
            let node = cursor.spine().map_err(|e| unreadable(e.describe()))?;
            let stripped = *step == StreamStep::Text && cursor.leaf_text().is_some_and(|t| t.chars().all(xmlchars::is_whitespace)) && ctx.dc.filtered(node.doc.clone()).node_count() < node.doc.node_count();
            if !stripped {
                self.stream_accumulators(ctx, cursor.stream_number(), step, cursor.current_serial().unwrap_or(0), &node, &list)?;
            }
        }
        Ok(step)
    }

    /// The node the cursor's last step started cut from the stream (StreamCursor::cut) and stripped of white space,
    /// its nodes given the values of the accumulators applicable to the stream (stream_cut_accumulators); the node's
    /// index in it.
    pub(super) fn stream_cut_of(&self, cursor: &mut StreamCursor<'_>, snapshot: bool, ctx: &mut Ctx<'_>, unreadable: &dyn Fn(String) -> XPathError) -> Result<(Arc<Document>, u32), XPathError> {
        let step = cursor.last_step().cloned();
        let (cut, at) = cursor.cut(snapshot).map_err(|e| unreadable(e.describe()))?;
        let doc = ctx.dc.filtered(cut.doc);
        if let Some(step) = step
            && let Some(list) = self.streamed_accumulators(cursor.stream_number(), ctx)
        {
            self.stream_cut_accumulators(ctx, cursor.stream_number(), &step, &doc, at, &list)?;
        }
        Ok((doc, at))
    }

    /// Advances the accumulators of these indexes on stream number stream by the step just read (section 18.2.4): a
    /// start event for a node started, an end event for an element or the document ended, both for a text, comment or
    /// processing instruction. node is the step's node in a copy of the open part of the stream (StreamCursor::spine),
    /// serial its serial number; it is the focus of the patterns and rules.
    pub(super) fn stream_accumulators(&self, ctx: &mut Ctx<'_>, stream: u64, step: &StreamStep, serial: u64, node: &NodeRef, applicable: &[usize]) -> Result<(), XPathError> {
        let events: &[bool] = match step {
            StreamStep::StartDocument | StreamStep::StartElement => &[false],
            StreamStep::EndElement | StreamStep::EndDocument => &[true],
            StreamStep::Text | StreamStep::Comment | StreamStep::ProcessingInstruction => &[false, true],
        };
        for &a in applicable {
            for &end in events {
                self.stream_event(a, stream, serial, &node.doc, node.index, end, ctx)?;
            }
        }
        Ok(())
    }

    /// One event of the traversal of stream number stream for accumulator a, at node index of doc (serial: its number
    /// in the stream): the value after it (for a start event the node's pre-descent value, for an end event its
    /// post-descent value); None when the stream's initial value was an error.
    #[allow(clippy::too_many_arguments)]
    fn stream_event(&self, a: usize, stream: u64, serial: u64, doc: &Arc<Document>, index: u32, end: bool, ctx: &mut Ctx<'_>) -> Result<Option<Arc<Value>>, XPathError> {
        ctx.dc.tick()?;
        let acc = &self.stylesheet.accumulators[a];
        let old = {
            let mut known = ctx.state.accumulators();
            let v = known.streams.entry((a, stream)).or_default();
            if v.failed.is_some() {
                return Ok(None);
            }
            v.current.clone()
        };
        let (initial, new) = self.accumulator_event(acc, doc, index, end, old, ctx)?;
        let mut known = ctx.state.accumulators();
        let v = known.streams.entry((a, stream)).or_default();
        if let Some(initial) = initial {
            if let Err(e) = &*initial {
                v.failed = Some(e.clone());
                return Ok(None);
            }
            v.current = Some(initial);
        }
        if let Some(new) = new {
            v.current = Some(Arc::new(new));
        }
        let Some(current) = v.current.clone() else {
            return Ok(None);
        };
        if end {
            // The node's own entry; a leaf's start pushed one just before.
            let before = match v.open.last() {
                Some((s, _)) if *s == serial => v.open.pop().map(|(_, b)| b),
                _ => None,
            };
            v.ended = Some((serial, before.unwrap_or_else(|| current.clone()), current.clone()));
        } else {
            // The stream has gone past the node ended last.
            v.ended = None;
            v.open.push((serial, current.clone()));
        }
        Ok(Some(current))
    }

    /// Gives the nodes of doc, a cut of stream number stream (StreamCursor::cut, stripped of white space or not; its
    /// node at), the values of the nodes they are copies of (section 18.2.10), for the accumulators of these indexes,
    /// which become the ones applicable to it. The cut read the node's descendants from the stream: their events, and the end event of the node, are applied
    /// to the stream here, with the cut's nodes as the focus. The node's start event was applied with the step that
    /// started it; for a node whose end was read already (a leaf, or a cut made at an end) everything was. The
    /// ancestors a snapshot holds have their pre-descent values only.
    pub(super) fn stream_cut_accumulators(&self, ctx: &mut Ctx<'_>, stream: u64, step: &StreamStep, doc: &Arc<Document>, at: u32, applicable: &[usize]) -> Result<(), XPathError> {
        let serial = |i: u32| doc.stream_serial(i).unwrap_or(0);
        let count = doc.node_count() as u32;
        let depth = doc.depth_of(at);
        let below = (at + 1..count).find(|&i| doc.depth_of(i) <= depth).unwrap_or(count);
        let read_here = matches!(step, StreamStep::StartElement | StreamStep::StartDocument);
        ctx.state.accumulators().applicable.insert(doc.document_number(), Applicable::Only(applicable.to_vec()));
        for &a in applicable {
            let mut table = Table::new(doc.node_count());
            table.frozen = true;
            let put = |t: &mut Table, i: u32, end: bool, value: Option<Arc<Value>>| {
                if let Some(value) = value {
                    t.values.push(value);
                    let v = (t.values.len() - 1) as u32;
                    if end { t.after[i as usize] = v } else { t.before[i as usize] = v }
                }
            };
            // The values the stream has for the ancestors and the node.
            {
                let known = ctx.state.accumulators();
                if let Some(v) = known.streams.get(&(a, stream)) {
                    table.failed = v.failed.clone();
                    for i in (0..at).chain([at]) {
                        let serial = serial(i);
                        match &v.ended {
                            Some((s, before, after)) if *s == serial && !read_here => {
                                put(&mut table, i, false, Some(before.clone()));
                                put(&mut table, i, true, Some(after.clone()));
                            }
                            _ => put(&mut table, i, false, v.open.iter().rev().find(|(s, _)| *s == serial).map(|(_, b)| b.clone())),
                        }
                    }
                }
            }
            if read_here {
                let mut open: Vec<u32> = Vec::new();
                for i in at + 1..below {
                    while let Some(&top) = open.last()
                        && doc.depth_of(top) >= doc.depth_of(i)
                    {
                        open.pop();
                        let value = self.stream_event(a, stream, serial(top), doc, top, true, ctx)?;
                        put(&mut table, top, true, value);
                    }
                    let value = self.stream_event(a, stream, serial(i), doc, i, false, ctx)?;
                    put(&mut table, i, false, value);
                    if doc.kind_of(i) == NodeKind::Element {
                        open.push(i);
                    } else {
                        let value = self.stream_event(a, stream, serial(i), doc, i, true, ctx)?;
                        put(&mut table, i, true, value);
                    }
                }
                for top in open.into_iter().rev().chain([at]) {
                    let value = self.stream_event(a, stream, serial(top), doc, top, true, ctx)?;
                    put(&mut table, top, true, value);
                }
            }
            ctx.state.accumulators().tables.insert((a, doc.document_number()), Arc::new(Mutex::new(table)));
        }
        Ok(())
    }
}
