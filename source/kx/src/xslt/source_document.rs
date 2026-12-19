//! xsl:source-document (XSLT 3.0 section 18.1): a document read, and the instruction's content evaluated with its
//! document node as the context item. streamable="yes" reads it whole, with the accumulators a streamed document has
//! (Transformer::read_source), except in two shapes that are read as a stream. Burst: content that is one
//! xsl:for-each over copy-of or snapshot of a plain downward path, each subtree the path selects being cut from the
//! stream as its start is read, its copy processed, and the rest of the stream read on (section 18.4: bursting).
//! StreamApply: content that applies templates, in a mode whose rules can be chosen from what the stream has read,
//! to the document node, its children or elements a plain path of child steps selects, perhaps wrapped in literal
//! result elements (stream_modes). Projection: content whose expressions look at the document only through paths
//! down to elements and within them, evaluated on a tree of those elements alone, kept as the stream is read
//! (stream_project); StreamEach: content that is literal wrappers around one xsl:for-each or xsl:iterate over such
//! a path, whose content stays within each item, run on each item as its element is cut from the stream
//! (stream_project); Fold: content whose only looks at the document are aggregates (count, sum and the like) over
//! such paths, folded as the stream is read with nothing kept (stream_project).

use std::io::Read;
use std::sync::Arc;

use super::accumulators::{Applicable, end_stream, stream_applicable};
use super::compile::Compiler;
use super::eval::{Ctx, StreamedSource, Transformer};
use super::instructions::{Avt, Body, Instr};
use super::out::Out;
use super::stream_modes::{Applied, Unreadable, applied_holes, hole_where};
use super::stream_project::{BranchPlan, Fold, FoldSite, Projection, StreamEach, StreamFork, fork_holds};
use crate::core::error::XPathError;
use crate::core::xmlchars;
use crate::tree::NodeRef;
use crate::tree::stream::{StreamCursor, StreamStep};
use crate::xml::{Opened, ParseOptions, XmlPull};
use crate::xdm::item::Item;
use crate::xpath::ast::{Ast, AstKind, NodeTestKind};
use crate::tree::axis::Axis;
use super::instructions::Expr;
use super::XSLT_NAMESPACE;

#[cfg(test)]
thread_local! {
    /// How many documents this thread has read as a stream (Transformer::burst).
    pub(super) static BURSTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// How many documents this thread has applied templates to as a stream (StreamApply).
    pub(super) static STREAM_APPLIES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// How many documents this thread has read as a stream, an xsl:for-each's content run on each item (stream_project).
    pub(super) static EACHES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// How many documents this thread has read as a stream, folding the content's aggregates (stream_project).
    pub(super) static FOLDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// How many documents this thread has read as a stream, the branches of an xsl:fork run (stream_project).
    pub(super) static FORKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// How many documents this thread has read as a stream into a projection (stream_project).
    pub(super) static PROJECTIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// How many nodes this thread has cut from a stream for templates applied in a streamable mode (stream_modes).
    pub(super) static CUTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The shape of xsl:source-document streamable="yes" read as a stream: its content is one xsl:for-each, at
/// for_each in the body, whose select is copy-of(P) or snapshot(P) for a path P of child and descendant steps from
/// the document node with element name tests and no predicates; and nothing in it can ask for last(). P selects
/// nothing but elements, none of them inside another's ancestors; one that P selects is known once its start tag has
/// been read (P on its spine selects it), and the subtree under it is then cut from the stream with its ancestors
/// (StreamCursor::cut with snapshot): the for-each's select on that small tree gives exactly the items the whole
/// document would have given for that subtree, in the same order. So the for-each is run on each in turn, its
/// position counted over the whole document. Whitespace is stripped from each cut as from the whole document.
pub(crate) struct Burst {
    for_each: usize,
    /// P, compiled where the select is.
    path: Expr,
}
/// The other shape read as a stream: content that is a shell (Compiler::document_shell) around one
/// xsl:apply-templates with no parameters and no sort, to what applied names. Whether its mode can be streamed
/// (Transformer::streamable_mode) is known when it is applied, as the mode may be #current.
pub(crate) struct StreamApply {
    applied: Applied,
}

/// A compiled xsl:source-document.
pub(crate) struct SourceDocumentC {
    /// The package it is in, by its number: the document is read as that package strips whitespace.
    instance: usize,
    href: Avt,
    streamable: bool,
    /// The accumulators use-accumulators makes applicable (none without it).
    accumulators: Applicable,
    /// Its base URI, which a relative href is resolved against.
    base_uri: String,
    plan: StreamPlan,
}

/// Content run with a document node as its focus (a streamable xsl:source-document's, or a template rule's for the
/// document node), and the shapes it may be run in as the document is read as a stream.
pub(crate) struct StreamPlan {
    body: Body,
    /// Some when the document is read as a stream.
    burst: Option<Burst>,
    /// Some when the document may be read as a stream, templates applied to its nodes as it is read.
    stream_apply: Option<StreamApply>,
    /// Some when the document may be read as a stream, an xsl:for-each's content run on each item as it is read.
    each: Option<StreamEach>,
    /// Some when the document may be read as a stream, the content's aggregates folded as it is read.
    fold: Option<Fold>,
    /// Some when the document may be read as a stream, the branches of an xsl:fork run as it is read.
    fork: Option<StreamFork>,
    /// Some when the document may be read as a stream into a projection the content is evaluated on.
    projection: Option<Projection>,
}

/// The shape a StreamPlan is run in (Transformer::plan_shape).
enum Shape<'p> {
    Burst(&'p Burst),
    Apply(&'p StreamApply),
    Each(&'p StreamEach, &'p Instr),
    Fork(&'p StreamFork, &'p Instr),
    Fold(&'p Fold),
    Projection(&'p Projection),
}

impl Compiler {
    /// xsl:source-document (section 18.1): href (XTSE0010 without), streamable, use-accumulators (XTSE3300) and its
    /// content; validation and type are checked as every element's are (XTSE1660: this processor is not
    /// schema-aware).
    pub(super) fn source_document(&mut self, e: u32) -> Result<Instr, XPathError> {
        let href = self.required_avt(e, "href")?;
        let streamable = self.yes_no(e, "streamable", false)?;
        let accumulators = self.applicable(e)?;
        // Whether the accumulators it makes applicable can be streamed is known when it runs (Transformer::all_streamable).
        let candidate = streamable && self.instance == 0;
        let plan = if candidate { self.stream_plan(e)? } else { StreamPlan { body: self.body(e)?, burst: None, stream_apply: None, each: None, fold: None, fork: None, projection: None } };
        Ok(Instr::SourceDocument(Box::new(SourceDocumentC { instance: self.instance, href, streamable, accumulators, base_uri: self.element_base_uri(e), plan })))
    }

    /// The content of e (a streamable xsl:source-document, or a template rule for the document node with no
    /// parameters) compiled, with the shapes it may be streamed in.
    pub(super) fn stream_plan(&mut self, e: u32) -> Result<StreamPlan, XPathError> {
        // The folded instructions are known before the content is compiled, so that their selects' addresses are
        // noted as they are.
        self.learn_stream_calls();
        let sites = self.fold_sites(e);
        // Or the content is a shell around an xsl:fork whose branches are run as the stream is read, its folded
        // branches as Fold's sites are.
        let mut plans = if sites.is_none() { self.fork_plan(e) } else { None };
        let fork_sites: Vec<FoldSite> = match &mut plans {
            Some(plans) => plans
                .iter_mut()
                .filter_map(|p| match std::mem::replace(p, BranchPlan::Spine) {
                    BranchPlan::Fold(site) => Some(site),
                    other => {
                        *p = other;
                        None
                    }
                })
                .collect(),
            None => Vec::new(),
        };
        let watched = self.folds.len();
        for site in sites.iter().flatten().chain(&fork_sites) {
            self.folds.push((site.at(), 0));
        }
        let body = self.body(e);
        let sites = sites.filter(|_| body.is_ok());
        let fold = match sites {
            Some(sites) => self.fold(sites),
            None => None,
        };
        // A folded branch is evaluated once the stream has ended, wherever it stands among the branches.
        let folded = !fork_sites.is_empty();
        let fork_fold = if !folded || body.is_err() { None } else { self.fold(fork_sites) };
        let plans = plans.filter(|_| !folded || fork_fold.is_some());
        self.folds.truncate(watched);
        let body = body?;
        let burst = self.burst(e, &body)?;
        let stream_apply = if burst.is_none() { self.document_shell(e).map(|applied| StreamApply { applied }) } else { None };
        let each = if burst.is_none() && stream_apply.is_none() && hole_where(&body, true, is_for_each).is_some() { self.stream_each(e) } else { None };
        let fold = fold.filter(|_| burst.is_none() && stream_apply.is_none() && each.is_none());
        let fork = match plans {
            Some(plans) if burst.is_none() && stream_apply.is_none() && each.is_none() && fold.is_none() && hole_where(&body, true, is_fork).is_some() => self.stream_fork(plans, fork_fold),
            _ => None,
        };
        let projection = if burst.is_none() && stream_apply.is_none() && each.is_none() && fold.is_none() && fork.is_none() { self.projection(e)? } else { None };
        Ok(StreamPlan { body, burst, stream_apply, each, fold, fork, projection })
    }

    /// The Burst e's content is, if it is one.
    fn burst(&mut self, e: u32, body: &Body) -> Result<Option<Burst>, XPathError> {
        let instructions: Vec<usize> = body.iter().enumerate().filter(|(_, i)| !matches!(i, Instr::At(..))).map(|(n, _)| n).collect();
        let [for_each] = instructions[..] else {
            return Ok(None);
        };
        if !matches!(&body[for_each], Instr::ForEach { sort, .. } if sort.is_empty()) {
            return Ok(None);
        }
        let Some(element) = self.children(e).into_iter().find(|&c| self.doc.kind_of(c) == crate::tree::NodeKind::Element && self.name(c) == (XSLT_NAMESPACE, "for-each")) else {
            return Ok(None);
        };
        if self.may_ask_for_last(element) {
            return Ok(None);
        }
        let Some(select) = self.attribute(element, "select").map(str::to_owned) else {
            return Ok(None);
        };
        let Ok(ast) = crate::xpath::parser::parse_xpath(&select) else {
            return Ok(None);
        };
        let call = ast.kind == AstKind::FunctionCall && ast.children.len() == 1 && matches!(ast.name.prefix.as_str(), "" | "fn") && !ast.name.braced && matches!(ast.name.local.as_str(), "copy-of" | "snapshot");
        if !call || !downward_path(&ast.children[0]) {
            return Ok(None);
        }
        // P's own text: what is inside the call's parentheses.
        let (Some(open), Some(close)) = (select.find('('), select.rfind(')')) else {
            return Ok(None);
        };
        let inner = &select[open + 1..close];
        match crate::xpath::parser::parse_xpath(inner) {
            Ok(p) if downward_path(&p) => {}
            _ => return Ok(None),
        }
        let path = self.xpath(element, inner)?;
        Ok(Some(Burst { for_each, path }))
    }

    /// Whether anything under e (its attributes, text and descendants) could call last() with the for-each's focus:
    /// the name written anywhere, or an instruction that keeps the focus somewhere this cannot see (a named template,
    /// an attribute set).
    pub(super) fn may_ask_for_last(&self, e: u32) -> bool {
        let first = self.doc.first_attribute_of(e);
        let attributes = (first..first + self.doc.attribute_count_of(e)).any(|a| {
            let local = self.doc.names().local(self.doc.attribute_name(a).fp);
            let value = self.doc.attribute_value(a);
            // A set's attributes are evaluated with this focus: one StreamCalls has asks for no last().
            if local == "use-attribute-sets" {
                return !self.sets_stream(e, value, false);
            }
            value.contains("last")
        });
        // A named template that streams (StreamCalls) asks for no last() of its own.
        let calls = self.name(e) == (XSLT_NAMESPACE, "call-template") && !self.called_template(e).is_some_and(|t| t.0);
        if attributes || calls {
            return true;
        }
        self.children(e).into_iter().any(|c| match self.doc.kind_of(c) {
            crate::tree::NodeKind::Element => self.may_ask_for_last(c),
            crate::tree::NodeKind::Text => self.doc.text_of(c).contains("last"),
            _ => false,
        })
    }
}

fn is_fork(instruction: &Instr) -> bool {
    matches!(instruction, Instr::Fork(_))
}

fn is_for_each(instruction: &Instr) -> bool {
    matches!(instruction, Instr::ForEach { .. } | Instr::Iterate(..) | Instr::ForEachGroup(..))
}

/// Whether ast is a path from the document node down: an optional root, then one or more child or descendant steps
/// with an element name test (a name or a wildcard) and no predicate; "//" (descendant-or-self::node()) between.
pub(super) fn downward_path(ast: &Ast) -> bool {
    let steps: Vec<&Ast> = match ast.kind {
        AstKind::Step => vec![ast],
        AstKind::Path => ast.children.iter().map(|c| &**c).collect(),
        _ => return false,
    };
    let steps = match steps.split_first() {
        Some((first, rest)) if first.kind == AstKind::Root => rest,
        _ => &steps[..],
    };
    let named = |s: &Ast| s.kind == AstKind::Step && s.children.is_empty() && matches!(s.axis, Axis::Child | Axis::Descendant) && s.test.as_ref().is_some_and(|t| matches!(t.kind, NodeTestKind::Name | NodeTestKind::Wildcard));
    let gap = |s: &Ast| s.kind == AstKind::Step && s.children.is_empty() && s.axis == Axis::DescendantOrSelf && s.test.as_ref().is_some_and(|t| t.kind == NodeTestKind::AnyKind);
    steps.last().is_some_and(|s| named(s)) && steps.iter().all(|s| named(s) || gap(s))
}

impl Transformer {
    /// xsl:source-document: href resolved against the instruction's base URI and the document read (read_source); a
    /// fragment identifier names the element with that ID (docbook-004; FODC0002 for none), else the node is the
    /// document node. The content is evaluated with that node as a singleton focus and no current template rule
    /// (section 6.8: the focus changes).
    pub(super) fn source_document(&self, sd: &SourceDocumentC, ctx: &mut Ctx<'_>, out: &mut dyn Out) -> Result<(), XPathError> {
        let href = self.avt(&sd.href, ctx)?.trim_matches(xmlchars::is_whitespace).to_owned();
        let (reference, fragment) = match href.split_once('#') {
            Some((r, f)) => (r.to_owned(), Some(f.to_owned())),
            None => (href, None),
        };
        let absolute = if crate::core::uri::is_absolute(&reference) || sd.base_uri.is_empty() {
            reference
        } else {
            crate::core::uri::resolve_reference(&reference, &sd.base_uri).unwrap_or(reference)
        };
        // The accumulators applicable to it streamed (section 18.2.2): each declared streamable, or it is read whole.
        let accumulators = if self.stylesheet.accumulators.is_empty() || !self.all_streamable(&sd.accumulators) { None } else { Some(self.streamed_list(&sd.accumulators)) };
        let accumulated = accumulators.as_ref().is_some_and(|list| !list.is_empty());
        if fragment.is_none()
            && !ctx.dc.resources.documents.contains_key(&absolute)
            && ctx.dc.resources.resolver.is_some()
            && (self.stylesheet.accumulators.is_empty() || accumulators.is_some())
            && self.plan_streams(&sd.plan, ctx, accumulated)
        {
            return self.read_stream(&sd.base_uri, &absolute, ctx, |s, cursor, ctx, unreadable| {
                let stream = cursor.stream_number();
                if let Some(list) = accumulators.as_ref().filter(|list| !list.is_empty()) {
                    stream_applicable(&ctx.state, stream, list);
                }
                let result = match s.stream_step(cursor, ctx, unreadable) {
                    Ok(Some(StreamStep::StartDocument)) => s.run_plan(&sd.plan, cursor, ctx, out, unreadable),
                    Ok(_) => Err(unreadable("the stream does not start with a document".to_owned())),
                    Err(e) => Err(e),
                };
                if accumulated {
                    end_stream(&ctx.state, stream);
                }
                result
            });
        }
        let doc = self.read_source(ctx, &absolute, &sd.base_uri, &sd.accumulators, sd.streamable, sd.instance)?;
        let node = match fragment {
            None => NodeRef::root(&doc),
            Some(id) => match xmlchars::is_ncname(&id).then(|| doc.id_index().element_with_id(&id)).flatten() {
                Some(e) => NodeRef::node(&doc, e),
                None => return Err(XPathError::new("FODC0002", format!("{absolute} has no element with the ID {id}"))),
            },
        };
        let saved = (ctx.item.take(), ctx.position, ctx.size, ctx.rule.take());
        (ctx.item, ctx.position, ctx.size) = (Some(Item::Node(node)), 1, 1);
        let result = self.body(&sd.plan.body, ctx, out);
        (ctx.item, ctx.position, ctx.size, ctx.rule) = saved;
        result
    }
}

impl Transformer {
    /// Whether plan is run on its document read as a stream (run_plan): it has a shape plan_shape finds.
    pub(super) fn plan_streams(&self, plan: &StreamPlan, ctx: &Ctx<'_>, accumulated: bool) -> bool {
        self.plan_shape(plan, ctx, accumulated).is_some()
    }

    /// The first shape of plan that may be streamed in the modes it applies (known when it runs, as a mode may be
    /// #current). With accumulated (accumulators are applicable to the stream), not the shapes that keep elements in
    /// a projection, which reads them past the accumulators.
    fn plan_shape<'p>(&self, plan: &'p StreamPlan, ctx: &Ctx<'_>, accumulated: bool) -> Option<Shape<'p>> {
        if let Some(burst) = &plan.burst {
            return Some(Shape::Burst(burst));
        }
        if let Some(apply) = &plan.stream_apply
            && self.applies_streamable(&plan.body, ctx)
        {
            return Some(Shape::Apply(apply));
        }
        if let Some(each) = &plan.each
            && self.each_streams(each)
            && let Some(hole) = hole_where(&plan.body, true, is_for_each)
        {
            return Some(Shape::Each(each, hole));
        }
        if let Some(fork) = &plan.fork
            && self.fork_streams(fork)
            && let Some(hole) = hole_where(&plan.body, true, is_fork)
            && !(accumulated && fork_holds(hole, fork))
        {
            return Some(Shape::Fork(fork, hole));
        }
        if let Some(fold) = &plan.fold {
            return Some(Shape::Fold(fold));
        }
        match &plan.projection {
            Some(projection) if !accumulated && self.projection_streams(projection) => Some(Shape::Projection(projection)),
            _ => None,
        }
    }

    /// Whether every xsl:apply-templates body may reach, whichever branch of an xsl:choose is taken, applies a
    /// streamable mode: known before the document is read.
    fn applies_streamable(&self, body: &Body, ctx: &Ctx<'_>) -> bool {
        let holes = applied_holes(body);
        let streams = |hole: &&Instr| match hole {
            Instr::ApplyTemplates { mode, sort, .. } if sort.is_empty() => self.streamable_mode(match mode {
                super::instructions::ModeRef::Current => ctx.mode,
                super::instructions::ModeRef::Mode(m) => *m,
            }),
            Instr::CopyOf { children: true, .. } => true,
            _ => false,
        };
        !holes.is_empty() && holes.iter().all(streams)
    }

    fn projection_streams(&self, projection: &Projection) -> bool {
        !projection.applies || (0..self.stylesheet.modes.len()).all(|m| self.streamable_mode(m))
    }

    /// plan run on the stream of its document, whose start has been read, in the first shape plan_streams finds.
    /// Output is written as the stream is read, so an error late in the document comes after output for what is
    /// before it.
    pub(super) fn run_plan(&self, plan: &StreamPlan, cursor: &mut StreamCursor<'_>, ctx: &mut Ctx<'_>, out: &mut dyn Out, unreadable: Unreadable<'_>) -> Result<(), XPathError> {
        let accumulated = self.streamed_accumulators(cursor.stream_number(), ctx).is_some();
        match self.plan_shape(plan, ctx, accumulated) {
            Some(Shape::Burst(burst)) => {
                let Instr::ForEach { select, body, .. } = &plan.body[burst.for_each] else {
                    return Err(XPathError::new("XPST0003", "the content of a streamed xsl:source-document changed after it was compiled"));
                };
                #[cfg(test)]
                BURSTS.with(|n| n.set(n.get() + 1));
                self.bursting(cursor, burst, select, body, ctx, out, unreadable)
            }
            Some(Shape::Apply(apply)) => {
                #[cfg(test)]
                STREAM_APPLIES.with(|n| n.set(n.get() + 1));
                self.stream_document(cursor, &plan.body, apply.applied, ctx, out, unreadable)
            }
            Some(Shape::Each(each, hole)) => {
                #[cfg(test)]
                EACHES.with(|n| n.set(n.get() + 1));
                self.stream_each(cursor, &plan.body, hole, each, ctx, out, unreadable)
            }
            Some(Shape::Fork(fork, hole)) => {
                #[cfg(test)]
                FORKS.with(|n| n.set(n.get() + 1));
                self.stream_fork(cursor, &plan.body, hole, fork, ctx, out, unreadable)
            }
            Some(Shape::Fold(fold)) => {
                #[cfg(test)]
                FOLDS.with(|n| n.set(n.get() + 1));
                let (doc, values) = self.fold_stream(cursor, fold, ctx, unreadable)?;
                (ctx.item, ctx.position, ctx.size) = (Some(Item::Node(NodeRef::root(&doc))), 1, 1);
                let before = ctx.state.set_folds(values);
                let result = self.body(&plan.body, ctx, out);
                ctx.state.set_folds(before);
                result
            }
            Some(Shape::Projection(projection)) => {
                #[cfg(test)]
                PROJECTIONS.with(|n| n.set(n.get() + 1));
                let doc = self.project(cursor, projection, ctx, unreadable)?;
                (ctx.item, ctx.position, ctx.size) = (Some(Item::Node(NodeRef::root(&doc))), 1, 1);
                self.body(&plan.body, ctx, out)
            }
            None => Err(XPathError::new("XPST0003", "a streamed document's content has no shape it can be streamed in")),
        }
    }

    /// The document at absolute (as referred to from base_uri) read as a stream by work, with no focus and no current
    /// template rule; an error reading it is FODC0002.
    fn read_stream(&self, base_uri: &str, absolute: &str, ctx: &mut Ctx<'_>, work: impl FnOnce(&Self, &mut StreamCursor<'_>, &mut Ctx<'_>, Unreadable<'_>) -> Result<(), XPathError>) -> Result<(), XPathError> {
        ctx.dc.check_readable(absolute)?;
        let unreadable = |why: String| XPathError::new("FODC0002", format!("cannot read {absolute}: {why}"));
        let Some(resolver) = ctx.dc.resources.resolver.clone() else {
            return Err(unreadable("no resolver".to_owned()));
        };
        let reader = match resolver.open(absolute, base_uri) {
            Opened::Read { reader, .. } => reader,
            Opened::Refused(why) | Opened::Failed(why) => return Err(unreadable(why)),
        };
        self.stream_from(reader, absolute, ctx, &unreadable, work)
    }

    /// The document reader gives, whose URI is absolute, read as a stream by work as read_stream does.
    fn stream_from(&self, reader: Box<dyn Read + Send>, absolute: &str, ctx: &mut Ctx<'_>, unreadable: Unreadable<'_>, work: impl FnOnce(&Self, &mut StreamCursor<'_>, &mut Ctx<'_>, Unreadable<'_>) -> Result<(), XPathError>) -> Result<(), XPathError> {
        let resources = ctx.dc.resources.clone();
        let options = ParseOptions { base_uri: absolute.to_owned(), decoder: resources.decoder.clone(), resolver: resources.resolver.clone(), stop: ctx.dc.stop_hook(), ..ParseOptions::default() };
        let pull = XmlPull::from_reader(reader, &options).map_err(|e| unreadable(e.describe()))?;
        let mut cursor = StreamCursor::new(pull);
        cursor.set_document_uri(absolute);
        if self.stylesheet.looks_ahead {
            cursor.look_ahead();
            cursor.strip_with(ctx.dc.document_filter());
        }
        let saved = (ctx.item.take(), ctx.position, ctx.size, ctx.rule.take());
        let result = work(self, &mut cursor, ctx, unreadable);
        (ctx.item, ctx.position, ctx.size, ctx.rule) = saved;
        if result.is_err() {
            // A reading the scope stopped (KXLM0002, KXLM0003) is not a document that cannot be read.
            ctx.dc.check_stopped()?;
        }
        result
    }

    /// The initial match selection read as a stream (Transformer::stream_source): templates applied to its document
    /// node in mode as it is read, with the initial parameters.
    pub(super) fn stream_initial(&self, source: &StreamedSource, mode: usize, ctx: &mut Ctx<'_>, out: &mut dyn Out) -> Result<(), XPathError> {
        let absolute = source.uri.as_str();
        ctx.dc.check_readable(absolute)?;
        let unreadable = |why: String| XPathError::new("FODC0002", format!("cannot read {absolute}: {why}"));
        let reader = (source.open)().map_err(&unreadable)?;
        let normal = Arc::new(self.initial_params.clone());
        let tunnel = Arc::new(self.initial_tunnel_params.clone());
        // The initial mode's accumulators are applicable to it (section 18.2.2), those declared streamable.
        let accumulators = (!self.stylesheet.accumulators.is_empty()).then(|| self.streamed_list(&self.stylesheet.modes[mode].accumulators));
        self.stream_from(reader, absolute, ctx, &unreadable, |s, cursor, ctx, unreadable| {
            let stream = cursor.stream_number();
            if let Some(list) = &accumulators {
                stream_applicable(&ctx.state, stream, list);
            }
            let result = match s.stream_step(cursor, ctx, unreadable) {
                Ok(Some(StreamStep::StartDocument)) => {
                    let saved = (std::mem::replace(&mut ctx.passing, normal), std::mem::replace(&mut ctx.tunnel, tunnel), std::mem::replace(&mut ctx.mode, mode));
                    let result = s.stream_node(cursor, mode, 1, ctx, out, unreadable);
                    (ctx.passing, ctx.tunnel, ctx.mode) = saved;
                    result
                }
                Ok(_) => Err(unreadable("the stream does not start with a document".to_owned())),
                Err(e) => Err(e),
            };
            end_stream(&ctx.state, stream);
            result
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn bursting(&self, cursor: &mut StreamCursor<'_>, burst: &Burst, select: &Expr, body: &Body, ctx: &mut Ctx<'_>, out: &mut dyn Out, unreadable: &dyn Fn(String) -> XPathError) -> Result<(), XPathError> {
        let mut position = 0;
        while let Some(step) = self.stream_step(cursor, ctx, unreadable)? {
            if step != StreamStep::StartElement {
                continue;
            }
            let spine = cursor.spine().map_err(|e| unreadable(e.describe()))?;
            (ctx.item, ctx.position, ctx.size) = (Some(Item::Node(NodeRef::root(&spine.doc))), 1, 1);
            if self.eval(&burst.path, ctx)?.is_empty() {
                continue;
            }
            // Whitespace stripping (section 4.4) is decided by the element and its ancestors' xml:space, which the
            // cut holds: the cut stripped is what the whole document stripped holds there.
            let (window, _) = self.stream_cut_of(cursor, true, ctx, unreadable)?;
            (ctx.item, ctx.position, ctx.size) = (Some(Item::Node(NodeRef::root(&window))), 1, 1);
            let items = self.eval(select, ctx)?;
            for item in items {
                position += 1;
                // last() is not asked for (Burst); the size is not known until the end.
                (ctx.item, ctx.position, ctx.size) = (Some(item), position, 0);
                ctx.dc.tick()?;
                self.body(body, ctx, out)?;
            }
        }
        Ok(())
    }
}
