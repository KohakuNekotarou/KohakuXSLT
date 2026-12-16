//! Grouping and merging (XSLT 3.0 sections 14, 15), and the parts of the dynamic context XSLT instructions set for
//! what they contain (Dynamic): xsl:for-each-group allocating its population to groups - grouping keys put in
//! buckets (group_bucket), so that a key is compared with the keys of its bucket only - and xsl:merge merging its
//! input sequences by their merge keys with the parts of sorting (super::sort).

use std::cmp::Ordering;
use std::collections::HashMap;
use std::sync::Arc;

use super::XSLT_NAMESPACE;
use super::compile::{Compiler, static_error};
use super::eval::{Ctx, Transformer};
use super::instructions::{Avt, Body, Expr, Instr};
use super::out::Out;
use super::patterns::Pattern;
use super::sort::{KeyOrder, SortKey, SortValues, compare_values, prepare_column, sorted_order};
use crate::collation::Collation;
use crate::core::error::XPathError;
use crate::core::xmlchars;
use crate::tree::{NodeKind, NodeRef};
use crate::xdm::deep_equal::atomic_equal;
use crate::xdm::item::{Atomic, ITEM_BYTES, Item, Sequence, atomize, string_value};
use crate::xdm::types::Type;
use crate::xpath::fn_core::{DistinctKey, distinct_key};
use crate::xpath::fn_hof::stable_order;
use crate::xpath::functions::signature_type;
use crate::xpath::sequence_types::coerce_argument;

/// The group xsl:for-each-group is processing (section 14.2): its items, and its grouping key (None with
/// group-starting-with and group-ending-with: absent).
pub(crate) struct GroupFrame {
    pub(crate) items: Sequence,
    pub(crate) key: Option<Sequence>,
}

/// The group xsl:merge is processing (section 15.6): the names of the merge sources, their items in the group (in the
/// order of the xsl:merge-source elements), and the merge key.
pub(crate) struct MergeFrame {
    pub(crate) names: Arc<Vec<Option<String>>>,
    pub(crate) items: Vec<Sequence>,
    pub(crate) key: Sequence,
}

/// The parts of the dynamic context that XSLT instructions set for what they contain (sections 14.2, 15.6, 17.2):
/// the current group and grouping key, the current merge group and key, the current captured substrings. None:
/// absent (for the captured substrings: the empty sequence).
#[derive(Clone, Default)]
pub(crate) struct Dynamic {
    pub(crate) group: Option<Arc<GroupFrame>>,
    pub(crate) merge: Option<Arc<MergeFrame>>,
    pub(crate) captures: Option<Arc<[String]>>,
    /// The current output URI (section 25.3; None: absent).
    pub(crate) output: Option<Arc<str>>,
    /// Whether instructions are evaluated in final output state (section 25.2; false: temporary output state).
    pub(crate) final_output: bool,
}

/// A grouping key's bucket (section 14.1): keys equal under the rules of deep-equal (fn:distinct-values' equality,
/// the collation's for strings) always share one; keys in one bucket may still differ, and are compared.
pub(crate) type BucketKey = DistinctKey;

/// The bucket of a grouping key value a (date/time values without a timezone placed by the implicit one).
pub(crate) fn group_bucket(a: &Atomic, implicit_timezone: i16, collation: &Collation) -> Result<BucketKey, XPathError> {
    distinct_key(a, implicit_timezone, collation)
}

/// value atomized, xs:untypedAtomic values cast to xs:string: the values of grouping keys (section 14.1) and key
/// values (section 20.2).
/// The bytes a key kept in a table takes, roughly (Limits::max_bytes): its atoms and their strings, its bucket and
/// its entry.
pub(super) fn key_bytes(key: &[Atomic]) -> u64 {
    const ENTRY_BYTES: usize = 96;
    (ENTRY_BYTES + key.iter().map(|a| std::mem::size_of::<Atomic>() + a.as_str().map_or(0, str::len)).sum::<usize>()) as u64
}

pub(super) fn atomized_keys(value: &[Item]) -> Result<Vec<Atomic>, XPathError> {
    let mut atoms = Sequence::new();
    for item in value {
        atomize(item, &mut atoms)?;
    }
    Ok(atoms
        .into_iter()
        .filter_map(|i| match i {
            Item::Atomic(a) if a.ty() == Type::UntypedAtomic => Some(Atomic::string(a.canonical())),
            Item::Atomic(a) => Some(a),
            _ => None,
        })
        .collect())
}

/// Whether two grouping keys (single values, or composite ones) are equal: deep-equal (NaN equal to NaN, values
/// eq cannot compare not equal).
fn same_key(a: &[Atomic], b: &[Atomic], implicit_timezone: i16, collation: &Collation) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| atomic_equal(x, y, true, implicit_timezone, collation))
}

/// How xsl:for-each-group allocates its population to groups (section 14.1).
pub(crate) enum Grouping {
    By(Expr),
    Adjacent(Expr),
    StartingWith(Vec<Pattern>),
    EndingWith(Vec<Pattern>),
}

/// An xsl:for-each-group instruction (section 14.1).
pub(crate) struct ForEachGroup {
    pub(super) select: Expr,
    grouping: Grouping,
    composite: bool,
    collation: Option<Avt>,
    /// The element's base URI (a relative collation URI is resolved against it) and the default collation there.
    base_uri: String,
    default_collation: String,
    sort: Vec<SortKey>,
    body: Body,
}

impl ForEachGroup {
    /// Whether its population is grouped only once it is whole: it groups by key or sorts its groups.
    pub(super) fn needs_population(&self) -> bool {
        matches!(self.grouping, Grouping::By(_)) || !self.sort.is_empty()
    }
}

/// Where a merge source's input sequences come from (section 15.3).
pub(super) enum Anchors {
    /// Neither for-each-item nor for-each-source: one, select in the focus of xsl:merge.
    None,
    /// for-each-item: one for each anchor item.
    Items(Expr),
    /// for-each-source: one for each document the URIs name, its document node the anchor item.
    Sources(Expr),
}

/// An xsl:merge-source (section 15.3).
pub(crate) struct MergeSource {
    /// The package it is in, by its number: for-each-source reads as that package strips whitespace.
    pub(super) instance: usize,
    name: Option<String>,
    pub(super) anchors: Anchors,
    /// With streamable="yes", the select as the argument of fn:snapshot (section 15.4).
    pub(super) select: Expr,
    pub(super) sort_before_merge: bool,
    pub(super) keys: Vec<SortKey>,
    pub(super) base_uri: String,
    /// for-each-source: the accumulators use-accumulators makes applicable to the documents, and streamable.
    pub(super) accumulators: super::accumulators::Applicable,
    pub(super) streamable: bool,
    /// Some when each document may be read as a stream (stream_merge): the select as written, a plain path down
    /// from the document node.
    pub(super) path: Option<Expr>,
    /// Whether the path's steps are all child steps: then no element it selects is inside another, and each cut is
    /// already the snapshot of the element it is cut for (the path is evaluated on it, not the select).
    pub(super) shallow: bool,
}

/// An xsl:merge instruction (section 15.2).
pub(crate) struct Merge {
    pub(super) sources: Vec<MergeSource>,
    /// The sources' names, in order (current-merge-group looks them up).
    pub(super) names: Arc<Vec<Option<String>>>,
    pub(super) action: Body,
}

/// Content xsl:merge or xsl:merge-source does not take (XTSE0010).
fn wrong_content(message: &str) -> XPathError {
    static_error("XTSE0010", message)
}

impl Compiler {
    /// An xsl:for-each-group (section 14.1): select; exactly one of group-by, group-adjacent, group-starting-with
    /// and group-ending-with (XTSE1080); collation and composite only with group-by or group-adjacent (XTSE1090);
    /// then xsl:sort elements and the sequence constructor.
    pub(super) fn for_each_group(&mut self, e: u32) -> Result<Instr, XPathError> {
        let select = self.required_xpath(e, "select")?;
        let ways: Vec<&'static str> = ["group-by", "group-adjacent", "group-starting-with", "group-ending-with"].into_iter().filter(|a| self.attribute(e, a).is_some()).collect();
        let [way] = ways.as_slice() else {
            return Err(static_error("XTSE1080", "xsl:for-each-group needs exactly one of group-by, group-adjacent, group-starting-with and group-ending-with"));
        };
        let way = *way;
        let keyed = matches!(way, "group-by" | "group-adjacent");
        if !keyed && (self.attribute(e, "collation").is_some() || self.attribute(e, "composite").is_some()) {
            return Err(static_error("XTSE1090", "xsl:for-each-group has collation or composite only with group-by or group-adjacent"));
        }
        let text = self.owned(e, way).unwrap_or_default();
        let grouping = match way {
            "group-by" => Grouping::By(self.xpath(e, &text)?),
            "group-adjacent" => Grouping::Adjacent(self.xpath(e, &text)?),
            "group-starting-with" => Grouping::StartingWith(self.pattern(e, &text)?),
            _ => Grouping::EndingWith(self.pattern(e, &text)?),
        };
        let composite = self.yes_no(e, "composite", false)?;
        let collation = self.optional_avt(e, "collation")?;
        let default_collation = self.static_context(e)?.default_collation;
        let (sorts, rest) = self.leading_sorts(e);
        let sort = self.sort_keys(&sorts)?;
        let body = self.body_of_nodes(e, &rest)?;
        Ok(Instr::ForEachGroup(Box::new(ForEachGroup { select, grouping, composite, collation, base_uri: self.element_base_uri(e), default_collation, sort, body })))
    }

    /// An xsl:merge (section 15.2): xsl:merge-source elements, then an xsl:merge-action, then xsl:fallback elements
    /// (XTSE0010 for other content); every source with as many keys as the others (XTSE2200), its name its own
    /// (XTSE3190).
    pub(super) fn merge(&mut self, e: u32) -> Result<Instr, XPathError> {
        const CONTENT: &str = "xsl:merge holds xsl:merge-source elements, then an xsl:merge-action, then xsl:fallback elements";
        let mut source_elements = Vec::new();
        let mut action = None;
        for child in self.children(e) {
            match self.doc.kind_of(child) {
                NodeKind::Element => match self.name(child) {
                    (XSLT_NAMESPACE, "merge-source") if action.is_none() => source_elements.push(child),
                    (XSLT_NAMESPACE, "merge-action") if action.is_none() && !source_elements.is_empty() => action = Some(child),
                    (XSLT_NAMESPACE, "fallback") if action.is_some() => {}
                    _ => return Err(wrong_content(CONTENT)),
                },
                NodeKind::Text if !self.doc.text_of(child).chars().all(xmlchars::is_whitespace) => return Err(wrong_content(CONTENT)),
                _ => {}
            }
        }
        let Some(action) = action else {
            return Err(wrong_content(CONTENT));
        };
        let mut sources = Vec::with_capacity(source_elements.len());
        for s in source_elements {
            sources.push(self.merge_source(s)?);
        }
        if sources.iter().any(|s| s.keys.len() != sources[0].keys.len()) {
            return Err(static_error("XTSE2200", "the xsl:merge-source elements of an xsl:merge have different numbers of xsl:merge-key elements"));
        }
        let names: Vec<Option<String>> = sources.iter().map(|s| s.name.clone()).collect();
        for (i, name) in names.iter().enumerate() {
            if let Some(n) = name
                && names[..i].iter().any(|m| m.as_ref() == Some(n))
            {
                return Err(static_error("XTSE3190", format!("two xsl:merge-source elements of an xsl:merge are named {n}")));
            }
        }
        // A source read as a stream gives its items as it is read, so the number of groups is not known until the
        // end: an action that may ask for last() reads them whole.
        if self.may_ask_for_last(action) {
            for s in &mut sources {
                s.path = None;
            }
        }
        let action = self.body(action)?;
        Ok(Instr::Merge(Box::new(Merge { sources, names: Arc::new(names), action })))
    }

    /// An xsl:merge-source (section 15.3): name an NCName (XTSE0020); for-each-item without for-each-source,
    /// use-accumulators and streamable="yes", use-accumulators only with for-each-source (XTSE3195); select; its
    /// content xsl:merge-key elements, one at least (XTSE0010). streamable="no" beside for-each-item says what
    /// for-each-item means anyway, and the W3C tests merge-073, merge-081, merge-082 and si-merge-004ns use it.
    fn merge_source(&mut self, s: u32) -> Result<MergeSource, XPathError> {
        let name = match self.owned(s, "name") {
            Some(n) => {
                let n = n.trim_matches(xmlchars::is_whitespace).to_owned();
                if !xmlchars::is_ncname(&n) {
                    return Err(static_error("XTSE0020", format!("name=\"{n}\" is not an NCName")));
                }
                Some(n)
            }
            None => None,
        };
        let has = |a: &str| self.attribute(s, a).is_some();
        // streamable="yes": the select's items are snapshots (section 15.4), whether the input is read as a stream
        // (stream_merge) or whole, with the accumulators a streamed one has (Transformer::read_source).
        let streamable = self.yes_no(s, "streamable", false)?;
        let (item, source, accumulators) = (has("for-each-item"), has("for-each-source"), has("use-accumulators"));
        if (item && (source || accumulators || streamable)) || (accumulators && !source) {
            return Err(static_error("XTSE3195", "xsl:merge-source has for-each-item with for-each-source, use-accumulators or streamable=\"yes\", or use-accumulators without for-each-source"));
        }
        let accumulators = self.applicable(s)?;
        let sort_before_merge = self.yes_no(s, "sort-before-merge", false)?;
        let anchors = match (self.optional_xpath(s, "for-each-item")?, self.optional_xpath(s, "for-each-source")?) {
            (Some(items), _) => Anchors::Items(items),
            (None, Some(uris)) => Anchors::Sources(uris),
            (None, None) => Anchors::None,
        };
        let mut select = self.required_xpath(s, "select")?;
        let mut path = None;
        let mut shallow = false;
        if streamable {
            let text = self.attribute(s, "select").unwrap_or_default().to_owned();
            let none = matches!(&accumulators, super::accumulators::Applicable::Only(list) if list.is_empty());
            let ast = crate::xpath::parser::parse_xpath(&text).ok().filter(|a| super::source_document::downward_path(a));
            if let Some(ast) = ast
                && matches!(anchors, Anchors::Sources(_))
                && self.instance == 0
                && none
                && !sort_before_merge
            {
                shallow = match ast.kind {
                    crate::xpath::ast::AstKind::Path => ast.children.iter().all(|c| c.kind == crate::xpath::ast::AstKind::Root || c.axis == crate::tree::axis::Axis::Child),
                    _ => ast.axis == crate::tree::axis::Axis::Child,
                };
                path = Some(select);
            }
            select = self.xpath(s, &format!("Q{{http://www.w3.org/2005/xpath-functions}}snapshot(({text}))"))?;
        }
        const CONTENT: &str = "xsl:merge-source holds xsl:merge-key elements, one at least";
        let mut key_elements = Vec::new();
        for child in self.children(s) {
            match self.doc.kind_of(child) {
                NodeKind::Element if self.name(child) == (XSLT_NAMESPACE, "merge-key") => key_elements.push(child),
                NodeKind::Element => return Err(wrong_content(CONTENT)),
                NodeKind::Text if !self.doc.text_of(child).chars().all(xmlchars::is_whitespace) => return Err(wrong_content(CONTENT)),
                _ => {}
            }
        }
        if key_elements.is_empty() {
            return Err(wrong_content(CONTENT));
        }
        let keys = self.key_specification(&key_elements, "XTSE3200")?;
        Ok(MergeSource { instance: self.instance, name, anchors, select, sort_before_merge, keys, base_uri: self.element_base_uri(s), accumulators, streamable, path, shallow })
    }
}

/// What a group being made takes beside its key, roughly (Limits::max_bytes): a group of one item with one key was
/// measured at about 330 bytes.
const GROUP_BYTES: u64 = 190;

/// What a grouping key's place among the buckets takes, roughly: measured at about 410 bytes.
const BUCKET_BYTES: u64 = 410;

/// What an item appended to a group takes, roughly: the item, and the room its list grows by ahead of it.
const MEMBER_BYTES: u64 = ITEM_BYTES + ITEM_BYTES / 2;

/// A streamed xsl:for-each-group's state between items (Transformer::group_stream): the group being made, the key
/// of the item before (group-adjacent), whether that item matched (group-ending-with), and how many groups have
/// been processed.
pub(crate) struct GroupStream {
    collation: Arc<Collation>,
    current: Option<Group>,
    previous: Option<Vec<Atomic>>,
    after_match: bool,
    groups: usize,
}

/// A group being made: its items, its grouping key (the initial item's), and the position in the population of the
/// item appended last (an item joins a group once).
struct Group {
    items: Sequence,
    key: Option<Vec<Atomic>>,
    last: usize,
}

/// An item of a merge's input sequences: its merge source, and its merge key as current-merge-key gives it.
struct Entry {
    source: usize,
    item: Item,
    key: Sequence,
}

/// The order of two items' merge key values: the components major to minor.
pub(super) fn compare_keys(a: &SortValues, b: &SortValues, orders: &[KeyOrder], implicit_timezone: i16) -> Result<Ordering, XPathError> {
    for (k, order) in orders.iter().enumerate() {
        match compare_values(&a[k], &b[k], order, implicit_timezone).map_err(incomparable)? {
            Ordering::Equal => {}
            other => return Ok(other),
        }
    }
    Ok(Ordering::Equal)
}

/// Merge keys that do not compare (XTTE2230).
pub(super) fn incomparable(e: XPathError) -> XPathError {
    if e.code == "XTDE1030" { XPathError::new("XTTE2230", format!("merge key values cannot be compared: {}", e.message)) } else { e }
}

impl Transformer {
    /// Runs work with d as the XSLT parts of the dynamic context (Dynamic), the ones before restored after - after an
    /// error too.
    pub(super) fn with_dynamic<T>(&self, d: Dynamic, ctx: &mut Ctx<'_>, work: impl FnOnce(&Self, &mut Ctx<'_>) -> Result<T, XPathError>) -> Result<T, XPathError> {
        ctx.state.push_dynamic(d);
        let result = work(self, ctx);
        ctx.state.pop_dynamic();
        result
    }

    /// Runs work as an invocation construct other than a function call runs what it invokes (sections 14.2, 15.6,
    /// 17.2): with the captured substrings, without a current group (and grouping key) or a current merge group.
    /// The W3C tests si-fork-113 to 115 call a template and apply one inside xsl:for-each-group and expect
    /// current-group() and current-grouping-key() to be absent there.
    pub(super) fn invoking<T>(&self, ctx: &mut Ctx<'_>, work: impl FnOnce(&Self, &mut Ctx<'_>) -> Result<T, XPathError>) -> Result<T, XPathError> {
        let d = ctx.state.dynamic();
        if d.merge.is_none() && d.group.is_none() {
            return work(self, ctx);
        }
        self.with_dynamic(Dynamic { merge: None, group: None, ..d }, ctx, work)
    }

    /// Runs work with none of the XSLT parts of the dynamic context (Dynamic): a stylesheet function's body, a global
    /// variable's value, a pattern (sections 14.2, 15.6, 17.2).
    pub(super) fn outside<T>(&self, ctx: &mut Ctx<'_>, work: impl FnOnce(&Self, &mut Ctx<'_>) -> Result<T, XPathError>) -> Result<T, XPathError> {
        let d = ctx.state.dynamic();
        if d.group.is_none() && d.merge.is_none() && d.captures.is_none() && d.output.is_none() && !d.final_output {
            return work(self, ctx);
        }
        self.with_dynamic(Dynamic::default(), ctx, work)
    }

    /// Runs work in temporary output state (section 25.2), the current output URI kept (section 25.3.1): the content
    /// of a variable, a parameter, a sort key or a merge key.
    pub(super) fn temporary<T>(&self, ctx: &mut Ctx<'_>, work: impl FnOnce(&Self, &mut Ctx<'_>) -> Result<T, XPathError>) -> Result<T, XPathError> {
        let d = ctx.state.dynamic();
        if !d.final_output {
            return work(self, ctx);
        }
        self.with_dynamic(Dynamic { final_output: false, ..d }, ctx, work)
    }

    /// Runs work for each item of population as the context item (at its position, the population's size as the
    /// context size), with no current template rule; the focus restored after.
    fn each_in_focus(&self, population: &[Item], ctx: &mut Ctx<'_>, mut work: impl FnMut(&Self, usize, &mut Ctx<'_>) -> Result<(), XPathError>) -> Result<(), XPathError> {
        let size = population.len();
        let saved = (ctx.item.take(), ctx.position, ctx.size, ctx.rule.take());
        let mut result = Ok(());
        for (i, item) in population.iter().enumerate() {
            (ctx.item, ctx.position, ctx.size) = (Some(item.clone()), i + 1, size);
            result = ctx.dc.tick().and_then(|()| work(self, i, ctx));
            if result.is_err() {
                break;
            }
        }
        (ctx.item, ctx.position, ctx.size, ctx.rule) = saved;
        result
    }

    /// The collation a collation attribute names - its value template evaluated, resolved against base_uri - or the
    /// default one without it; code for one this processor does not know.
    fn named_collation(&self, avt: &Option<Avt>, base_uri: &str, default: &str, code: &str, ctx: &mut Ctx<'_>) -> Result<Arc<Collation>, XPathError> {
        let uri = match avt {
            Some(avt) => self.collation_uri(avt, base_uri, ctx)?,
            None => default.to_owned(),
        };
        ctx.dc.collation(&uri).map_err(|e| XPathError::new(code, format!("{uri} is not a collation this processor knows ({})", e.message)))
    }

    /// xsl:for-each-group (section 14.1): the population allocated to groups, the groups in order of first appearance
    /// or as the xsl:sort elements order them (section 14.3), the body evaluated for each with its initial item as the
    /// context item, its place in that order as the position, and the number of groups as the size.
    pub(super) fn for_each_group(&self, g: &ForEachGroup, ctx: &mut Ctx<'_>, out: &mut dyn Out) -> Result<(), XPathError> {
        let population = self.eval(&g.select, ctx)?;
        self.for_each_held_group(g, population, ctx, out)
    }

    /// An xsl:for-each-group whose population was held as a stream was read (stream_project::StreamFork): grouped and
    /// processed as for_each_group does, once the stream has ended.
    pub(super) fn for_each_held_group(&self, g: &ForEachGroup, population: Sequence, ctx: &mut Ctx<'_>, out: &mut dyn Out) -> Result<(), XPathError> {
        let collation = match g.grouping {
            Grouping::By(_) | Grouping::Adjacent(_) => self.named_collation(&g.collation, &g.base_uri, &g.default_collation, "XTDE1110", ctx)?,
            Grouping::StartingWith(_) | Grouping::EndingWith(_) => Collation::codepoint(),
        };
        let groups = match &g.grouping {
            Grouping::By(by) => self.groups_by(&population, by, g.composite, &collation, ctx)?,
            Grouping::Adjacent(adjacent) => self.groups_adjacent(&population, adjacent, g.composite, &collation, ctx)?,
            Grouping::StartingWith(patterns) => self.groups_bounded(&population, patterns, true, ctx)?,
            Grouping::EndingWith(patterns) => self.groups_bounded(&population, patterns, false, ctx)?,
        };
        let frames: Vec<Arc<GroupFrame>> = groups.into_iter().map(|g| Arc::new(GroupFrame { items: g.items, key: g.key.map(|k| k.into_iter().map(Item::Atomic).collect()) })).collect();
        let order = if g.sort.is_empty() { (0..frames.len()).collect() } else { self.group_order(&frames, &g.sort, ctx)? };
        let size = frames.len();
        let saved = (ctx.item.take(), ctx.position, ctx.size, ctx.rule.take());
        let mut result = Ok(());
        for (p, &i) in order.iter().enumerate() {
            let frame = frames[i].clone();
            (ctx.item, ctx.position, ctx.size) = (frame.items.first().cloned(), p + 1, size);
            let d = Dynamic { group: Some(frame), ..ctx.state.dynamic() };
            result = ctx.dc.tick().and_then(|()| self.with_dynamic(d, ctx, |s, ctx| s.body(&g.body, ctx, out)));
            if result.is_err() {
                break;
            }
        }
        (ctx.item, ctx.position, ctx.size, ctx.rule) = saved;
        result
    }

    /// The start of an xsl:for-each-group whose population comes an item at a time, as a stream is read
    /// (stream_project::StreamEach): group-adjacent, group-starting-with or group-ending-with, with no xsl:sort. The
    /// items are given to group_item in population order, then group_end is called.
    pub(super) fn group_stream(&self, g: &ForEachGroup, ctx: &mut Ctx<'_>) -> Result<GroupStream, XPathError> {
        if matches!(g.grouping, Grouping::By(_)) || !g.sort.is_empty() {
            return Err(XPathError::new("XPST0003", "a streamed xsl:for-each-group neither groups by key nor sorts"));
        }
        let collation = match g.grouping {
            Grouping::Adjacent(_) => self.named_collation(&g.collation, &g.base_uri, &g.default_collation, "XTDE1110", ctx)?,
            _ => Collation::codepoint(),
        };
        Ok(GroupStream { collation, current: None, previous: None, after_match: false, groups: 0 })
    }

    /// The next item of a streamed xsl:for-each-group's population, at position (its place in the population; the
    /// population's size is not known): its grouping key or its match found as for_each_group finds them, the group
    /// before it processed when it starts a new one - as for_each_group processes it, the size not known either (the
    /// body does not ask for last()). A group is processed once the item after it, or the end, is read.
    pub(super) fn group_item(&self, g: &ForEachGroup, gs: &mut GroupStream, item: Item, position: usize, ctx: &mut Ctx<'_>, out: &mut dyn Out) -> Result<(), XPathError> {
        let saved = (ctx.item.take(), ctx.position, ctx.size, ctx.rule.take());
        (ctx.item, ctx.position, ctx.size) = (Some(item.clone()), position, 0);
        let decided = ctx.dc.tick().and_then(|()| self.starts_group(g, gs, &item, ctx));
        (ctx.item, ctx.position, ctx.size, ctx.rule) = saved;
        let (new, key) = decided?;
        match gs.current.as_mut() {
            Some(group) if !new => {
                ctx.dc.charge(MEMBER_BYTES)?;
                group.items.push(item);
            }
            _ => {
                ctx.dc.charge(GROUP_BYTES + key.as_deref().map_or(0, key_bytes))?;
                let done = gs.current.replace(Group { items: vec![item], key, last: position });
                if let Some(done) = done {
                    self.stream_group(g, gs, done, ctx, out)?;
                }
            }
        }
        Ok(())
    }

    /// The end of a streamed xsl:for-each-group's population: the last group processed.
    pub(super) fn group_end(&self, g: &ForEachGroup, gs: &mut GroupStream, ctx: &mut Ctx<'_>, out: &mut dyn Out) -> Result<(), XPathError> {
        match gs.current.take() {
            Some(done) => self.stream_group(g, gs, done, ctx, out),
            None => Ok(()),
        }
    }

    /// Whether the context item starts a new group of a streamed population, and its grouping key (group-adjacent).
    fn starts_group(&self, g: &ForEachGroup, gs: &mut GroupStream, item: &Item, ctx: &mut Ctx<'_>) -> Result<(bool, Option<Vec<Atomic>>), XPathError> {
        match &g.grouping {
            Grouping::Adjacent(adjacent) => {
                let key = self.grouping_keys(adjacent, ctx)?;
                if !g.composite && key.len() != 1 {
                    return Err(XPathError::new("XTTE1100", format!("the group-adjacent key of an item is a sequence of {} items", key.len())));
                }
                let tz = ctx.dc.implicit_timezone;
                let new = !gs.previous.as_deref().is_some_and(|p| same_key(p, &key, tz, &gs.collation));
                gs.previous = Some(key.clone());
                Ok((new, Some(key)))
            }
            Grouping::StartingWith(patterns) => Ok((self.patterns_match(patterns, item, ctx)?, None)),
            Grouping::EndingWith(patterns) => {
                let new = gs.after_match;
                gs.after_match = self.patterns_match(patterns, item, ctx)?;
                Ok((new, None))
            }
            Grouping::By(_) => Err(XPathError::new("XPST0003", "a streamed xsl:for-each-group groups by key")),
        }
    }

    /// A group of a streamed population processed: the body evaluated with its initial item as the context item and
    /// its number as the position, as for_each_group evaluates it.
    fn stream_group(&self, g: &ForEachGroup, gs: &mut GroupStream, group: Group, ctx: &mut Ctx<'_>, out: &mut dyn Out) -> Result<(), XPathError> {
        gs.groups += 1;
        let frame = Arc::new(GroupFrame { items: group.items, key: group.key.map(|k| k.into_iter().map(Item::Atomic).collect()) });
        let saved = (ctx.item.take(), ctx.position, ctx.size, ctx.rule.take());
        (ctx.item, ctx.position, ctx.size) = (frame.items.first().cloned(), gs.groups, 0);
        let d = Dynamic { group: Some(frame), ..ctx.state.dynamic() };
        let result = ctx.dc.tick().and_then(|()| self.with_dynamic(d, ctx, |s, ctx| s.body(&g.body, ctx, out)));
        (ctx.item, ctx.position, ctx.size, ctx.rule) = saved;
        result
    }

    /// The grouping keys of the context item (section 14.1): expr's value atomized, xs:untypedAtomic values cast to
    /// xs:string.
    fn grouping_keys(&self, expr: &Expr, ctx: &mut Ctx<'_>) -> Result<Vec<Atomic>, XPathError> {
        atomized_keys(&self.eval(expr, ctx)?)
    }

    /// group-by: each item appended to the group of each of its keys (distinct keys, or with composite the one key
    /// that is the whole sequence), a group made for a key not seen before. A key is compared with the keys of its
    /// bucket only.
    fn groups_by(&self, population: &[Item], by: &Expr, composite: bool, collation: &Collation, ctx: &mut Ctx<'_>) -> Result<Vec<Group>, XPathError> {
        let tz = ctx.dc.implicit_timezone;
        let mut groups: Vec<Group> = Vec::new();
        let mut buckets: HashMap<Vec<BucketKey>, Vec<usize>> = HashMap::new();
        self.each_in_focus(population, ctx, |s, i, ctx| {
            let atoms = s.grouping_keys(by, ctx)?;
            let keys: Vec<Vec<Atomic>> = if composite { vec![atoms] } else { atoms.into_iter().map(|a| vec![a]).collect() };
            for key in keys {
                let bucket = key.iter().map(|a| group_bucket(a, tz, collation)).collect::<Result<Vec<_>, _>>()?;
                let candidates = buckets.entry(bucket).or_default();
                match candidates.iter().copied().find(|&g| groups[g].key.as_deref().is_some_and(|k| same_key(k, &key, tz, collation))) {
                    Some(g) => {
                        ctx.dc.charge(MEMBER_BYTES)?;
                        if groups[g].last != i {
                            groups[g].items.push(population[i].clone());
                            groups[g].last = i;
                        }
                    }
                    None => {
                        ctx.dc.charge(GROUP_BYTES + BUCKET_BYTES + key_bytes(&key))?;
                        candidates.push(groups.len());
                        groups.push(Group { items: vec![population[i].clone()], key: Some(key), last: i });
                    }
                }
            }
            Ok(())
        })?;
        Ok(groups)
    }

    /// group-adjacent: an item appended to the group of the item before it when their keys are equal, else to a new
    /// group. Without composite a key is one value (XTTE1100).
    fn groups_adjacent(&self, population: &[Item], adjacent: &Expr, composite: bool, collation: &Collation, ctx: &mut Ctx<'_>) -> Result<Vec<Group>, XPathError> {
        let tz = ctx.dc.implicit_timezone;
        let mut groups: Vec<Group> = Vec::new();
        let mut previous: Option<Vec<Atomic>> = None;
        self.each_in_focus(population, ctx, |s, i, ctx| {
            let key = s.grouping_keys(adjacent, ctx)?;
            if !composite && key.len() != 1 {
                return Err(XPathError::new("XTTE1100", format!("the group-adjacent key of an item is a sequence of {} items", key.len())));
            }
            let item = population[i].clone();
            match groups.last_mut() {
                Some(g) if previous.as_deref().is_some_and(|p| same_key(p, &key, tz, collation)) => {
                    ctx.dc.charge(MEMBER_BYTES)?;
                    g.items.push(item);
                }
                _ => {
                    ctx.dc.charge(GROUP_BYTES + key_bytes(&key))?;
                    groups.push(Group { items: vec![item], key: Some(key.clone()), last: i });
                }
            }
            previous = Some(key);
            Ok(())
        })?;
        Ok(groups)
    }

    /// group-starting-with (starting) or group-ending-with: a new group at the first item and at each item that
    /// matches the pattern - or that comes after one that matches.
    fn groups_bounded(&self, population: &[Item], patterns: &[Pattern], starting: bool, ctx: &mut Ctx<'_>) -> Result<Vec<Group>, XPathError> {
        let mut groups: Vec<Group> = Vec::new();
        let mut after_match = false;
        self.each_in_focus(population, ctx, |s, i, ctx| {
            let item = population[i].clone();
            let matched = s.patterns_match(patterns, &item, ctx)?;
            let new = if starting { matched } else { after_match };
            after_match = matched;
            match groups.last_mut() {
                Some(g) if !new => {
                    ctx.dc.charge(MEMBER_BYTES)?;
                    g.items.push(item);
                }
                _ => {
                    ctx.dc.charge(GROUP_BYTES)?;
                    groups.push(Group { items: vec![item], key: None, last: i });
                }
            }
            Ok(())
        })?;
        Ok(groups)
    }

    /// The order of the groups the sort key specification keys gives (section 14.3): each group's sort key values
    /// computed with its initial item as the context item, at its position among the initial items, with the group as
    /// the current group.
    fn group_order(&self, frames: &[Arc<GroupFrame>], keys: &[SortKey], ctx: &mut Ctx<'_>) -> Result<Vec<usize>, XPathError> {
        let orders = self.key_orders(keys, ctx)?;
        let initial: Sequence = frames.iter().map(|f| f.items[0].clone()).collect();
        let mut values = Vec::with_capacity(frames.len());
        self.each_in_focus(&initial, ctx, |s, i, ctx| {
            let d = Dynamic { group: Some(frames[i].clone()), ..ctx.state.dynamic() };
            values.push(s.with_dynamic(d, ctx, |s, ctx| s.sort_values(keys, &orders, ctx))?);
            Ok(())
        })?;
        sorted_order(&mut values, &orders, ctx.dc)
    }

    /// The effective values of a merge key's lang, order, collation (resolved), case-order and data-type, in the
    /// focus of xsl:merge (section 15.5; None for one that is absent).
    fn merge_key_attributes(&self, key: &SortKey, ctx: &mut Ctx<'_>) -> Result<Vec<Option<String>>, XPathError> {
        let mut out = Vec::with_capacity(5);
        for avt in [&key.lang, &key.order] {
            out.push(avt.as_ref().map(|a| self.avt(a, ctx).map(|t| t.trim_matches(xmlchars::is_whitespace).to_owned())).transpose()?);
        }
        out.push(key.collation.as_ref().map(|a| self.collation_uri(a, &key.base_uri, ctx)).transpose()?);
        for avt in [&key.case_order, &key.data_type] {
            out.push(avt.as_ref().map(|a| self.avt(a, ctx).map(|t| t.trim_matches(xmlchars::is_whitespace).to_owned())).transpose()?);
        }
        Ok(out)
    }

    /// The input sequences of a merge source (section 15.3).
    pub(super) fn merge_inputs(&self, source: &MergeSource, ctx: &mut Ctx<'_>) -> Result<Vec<Sequence>, XPathError> {
        let anchors = match &source.anchors {
            Anchors::None => return Ok(vec![self.eval(&source.select, ctx)?]),
            Anchors::Items(items) => self.eval(items, ctx)?,
            Anchors::Sources(uris) => {
                // The URIs as xs:string* by the function conversion rules; each document read as fn:doc reads it,
                // with the accumulators use-accumulators names (read_source).
                let uris = coerce_argument(self.eval(uris, ctx)?, &signature_type("xs:string*"))?;
                let mut documents = Vec::with_capacity(uris.len());
                for uri in &uris {
                    let text = string_value(uri)?;
                    let absolute = if crate::core::uri::is_absolute(&text) || source.base_uri.is_empty() { text.clone() } else { crate::core::uri::resolve_reference(&text, &source.base_uri).unwrap_or(text) };
                    let doc = self.read_source(ctx, &absolute, &source.base_uri, &source.accumulators, source.streamable, source.instance)?;
                    documents.push(Item::Node(NodeRef::root(&doc)));
                }
                documents
            }
        };
        let mut inputs = Vec::with_capacity(anchors.len());
        self.each_in_focus(&anchors, ctx, |s, _, ctx| {
            inputs.push(s.eval(&source.select, ctx)?);
            Ok(())
        })?;
        Ok(inputs)
    }

    /// xsl:merge (section 15): the input sequences read whole, each item's merge key values computed with it as a
    /// singleton focus; the corresponding keys of the sources with the same effective attributes (XTDE2210); each
    /// input in order (XTDE2220) or sorted first (sort-before-merge); then all the items in the order of their keys -
    /// a stable order, so that items with equal keys come by source, by input sequence, then as they came - and the
    /// action evaluated for each run of equal keys. There is no current template rule inside.
    pub(super) fn merge(&self, m: &Merge, ctx: &mut Ctx<'_>, out: &mut dyn Out) -> Result<(), XPathError> {
        let rule = ctx.rule.take();
        let result = self.merge_in(m, ctx, out);
        ctx.rule = rule;
        result
    }

    fn merge_in(&self, m: &Merge, ctx: &mut Ctx<'_>, out: &mut dyn Out) -> Result<(), XPathError> {
        let mut orders = Vec::with_capacity(m.sources.len());
        let mut attributes = Vec::with_capacity(m.sources.len());
        for source in &m.sources {
            orders.push(self.key_orders(&source.keys, ctx)?);
            let mut a = Vec::with_capacity(source.keys.len());
            for key in &source.keys {
                a.push(self.merge_key_attributes(key, ctx)?);
            }
            attributes.push(a);
        }
        if attributes.iter().any(|a| *a != attributes[0]) {
            return Err(XPathError::new("XTDE2210", "corresponding xsl:merge-key elements of the merge sources have different lang, order, collation, case-order or data-type"));
        }
        let mut whole = Vec::new();
        if m.sources.iter().any(|s| s.path.is_some()) {
            let fed = self.merge_feeds(m, ctx)?;
            if fed.iter().any(|f| matches!(f, super::stream_merge::Fed::Stream { .. })) {
                return self.merge_streamed(m, &orders, fed, ctx, out);
            }
            for f in fed {
                if let super::stream_merge::Fed::Whole { source, items } = f {
                    whole.push((source, items));
                }
            }
        } else {
            for (k, source) in m.sources.iter().enumerate() {
                for input in self.merge_inputs(source, ctx)? {
                    whole.push((k, input));
                }
            }
        }
        self.merge_whole(m, orders, whole, ctx, out)
    }

    /// xsl:merge of input sequences read whole, each with its merge source.
    fn merge_whole(&self, m: &Merge, orders: Vec<Vec<KeyOrder>>, whole: Vec<(usize, Sequence)>, ctx: &mut Ctx<'_>, out: &mut dyn Out) -> Result<(), XPathError> {
        let tz = ctx.dc.implicit_timezone;
        let mut entries: Vec<Entry> = Vec::new();
        let mut values: Vec<SortValues> = Vec::new();
        let mut inputs = Vec::new();
        for (k, input) in whole {
            let source = &m.sources[k];
            let start = entries.len();
            for item in input {
                let v = self.with_focus(item.clone(), ctx, |s, ctx| s.sort_values(&source.keys, &orders[k], ctx))?;
                entries.push(Entry { source: k, item, key: v.iter().flatten().cloned().map(Item::Atomic).collect() });
                values.push(v);
            }
            inputs.push((start..entries.len(), source.sort_before_merge));
        }
        let orders = orders.into_iter().next().unwrap_or_default();
        for k in 0..orders.len() {
            prepare_column(&mut values, k, tz).map_err(incomparable)?;
            ctx.dc.tick()?;
        }
        // seq: the entries as they come, each input sequence in the order of its keys - sorted first, or checked.
        let mut seq: Vec<usize> = (0..entries.len()).collect();
        for (range, sort) in inputs {
            if sort {
                let part = &values[range.clone()];
                let order = stable_order(part.len(), ctx.dc, |a, b| Ok(compare_keys(&part[a], &part[b], &orders, tz)? == Ordering::Less))?;
                for (place, j) in range.clone().zip(order) {
                    seq[place] = range.start + j;
                }
            } else {
                for i in range.start + 1..range.end {
                    if compare_keys(&values[i - 1], &values[i], &orders, tz)? == Ordering::Greater {
                        return Err(XPathError::new("XTDE2220", "an input sequence of xsl:merge is not in the order of its merge keys"));
                    }
                }
            }
            ctx.dc.tick()?;
        }
        let order = stable_order(seq.len(), ctx.dc, |a, b| Ok(compare_keys(&values[seq[a]], &values[seq[b]], &orders, tz)? == Ordering::Less))?;
        let merged: Vec<usize> = order.into_iter().map(|p| seq[p]).collect();
        // The groups: runs of equal keys.
        let mut groups: Vec<Vec<usize>> = Vec::new();
        for (j, &i) in merged.iter().enumerate() {
            match groups.last_mut() {
                Some(g) if j > 0 && compare_keys(&values[merged[j - 1]], &values[i], &orders, tz)? == Ordering::Equal => g.push(i),
                _ => groups.push(vec![i]),
            }
        }
        let size = groups.len();
        let saved = (ctx.item.take(), ctx.position, ctx.size);
        let mut result = Ok(());
        for (p, group) in groups.iter().enumerate() {
            let mut items = vec![Sequence::new(); m.sources.len()];
            for &i in group {
                items[entries[i].source].push(entries[i].item.clone());
            }
            let first = &entries[group[0]];
            let frame = Arc::new(MergeFrame { names: m.names.clone(), items, key: first.key.clone() });
            (ctx.item, ctx.position, ctx.size) = (Some(first.item.clone()), p + 1, size);
            let d = Dynamic { merge: Some(frame), ..ctx.state.dynamic() };
            result = ctx.dc.tick().and_then(|()| self.with_dynamic(d, ctx, |s, ctx| s.body(&m.action, ctx, out)));
            if result.is_err() {
                break;
            }
        }
        (ctx.item, ctx.position, ctx.size) = saved;
        result
    }
}
