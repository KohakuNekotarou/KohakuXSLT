//! xsl:source-document streamable="yes" read as a stream into a projection (source_document's third shape): content
//! whose expressions look at the document only through paths that go down from the document node, each to the
//! elements its name tests select and then within what is under them. The stream is read once; each element such
//! a path's steps (without their predicates) select is kept with all under it, with its ancestors and their
//! attributes (stream::Projector), and nothing else; the content is then evaluated, as it is, with the projection's
//! document node as the context item.
//!
//! The content gives the same result on the projection as on the whole document when:
//! - every path from the document node starts with steps down to elements (child and descendant steps with name
//!   tests; "//" between), up to the first whose predicates look beyond names and attributes (an element left out
//!   would change what they give), or to the last of them: all the elements that step's name test selects are kept,
//!   in their order, with all under them, so its own predicates give what they would on the whole document;
//! - what follows those steps, and every expression whose focus is an item it gives, stays within the item, its
//!   subtree and its ancestors' names and attributes (stream_modes::within, Reach::Snapshot);
//! - nothing else looks at the document node (".", "/", the functions that default to the context item) and nothing
//!   tells the projection from the document (root, generate-id, path, base-uri and the like: stream_modes::OUTSIDE;
//!   union, intersect, except, is, << and >>, which could meet nodes of other trees, are left out);
//! - the instructions are ones that only evaluate expressions and build results (no template rules, no named
//!   templates, no attribute sets, no keys).
//!
//! The projection's size is that of the subtrees kept: the document's, when the paths select most of it.

use super::XSLT_NAMESPACE;
use super::compile::Compiler;
use super::eval::{Ctx, Transformer};
use super::functions::Folded;
use super::instructions::{Body, Expr, Instr};
use super::out::Out;
use super::overrides::is_original;
use super::stream_modes::{NAMING, OUTSIDE, Reach, Split, avt_parts, motionless_pattern, motionless_predicate, replay, standard, steps_within_calling, within, within_calling};
use crate::core::error::XPathError;
use crate::core::xmlchars;
use crate::tree::stream::{Projector, StreamCursor, StreamStep};
use crate::tree::{Axis, Document, NodeKind, NodeRef};
use crate::core::integer::Integer;
use crate::xdm::array::ArrayItem;
use crate::xdm::item::{Atomic, Item, Sequence};
use std::sync::Arc;
use crate::xpath::ast::{Ast, AstKind, NodeTestKind};
use crate::xpath::parser::parse_xpath;

/// Functions whose form with no argument reads the context item (or, for lang, whose one-argument form does).
const CONTEXT_DEFAULT: &[&str] = &["string", "data", "number", "normalize-space", "string-length", "generate-id", "base-uri", "document-uri", "root", "has-children", "path", "nilled", "current", "copy-of", "snapshot"];

/// XSLT instructions the content may hold: they evaluate expressions and build results, and nothing else.
const PLAIN: &[&str] = &[
    "value-of",
    "copy-of",
    "sequence",
    "text",
    "if",
    "choose",
    "when",
    "otherwise",
    "variable",
    "element",
    "attribute",
    "comment",
    "processing-instruction",
    "namespace",
    "message",
    "where-populated",
    "on-empty",
    "on-non-empty",
    "document",
    "assert",
    "try",
    "catch",
    "for-each",
    "sort",
    "fallback",
    // Its branches are evaluated in turn, as an xsl:sequence's content is (each xsl:sequence or xsl:fallback).
    "fork",
    // Only in a streamed xsl:iterate (each_hole), the one place an xsl:iterate is let in.
    "next-iteration",
    "with-param",
    "break",
];

/// A projection path, as text to compile, and the local name its last step selects, when its test names one.
struct Target {
    text: String,
    local: Option<String>,
}

/// Where an expression's focus is: the document node, or an item of a sequence (for-each, a predicate, "!"); Each:
/// an item of a streamed xsl:for-each, xsl:iterate or xsl:for-each-group (StreamEach), where templates may be
/// applied too (each_applies).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Focus {
    Document,
    Item,
    Each,
}

/// The paths the projection keeps the elements of, compiled where they were written: each from the document node,
/// selecting elements, without predicates.
pub(crate) struct Projection {
    pub(super) paths: Vec<Expr>,
    /// The local names the paths' last steps select, when every one names it: an element with another is not
    /// selected, and the paths need not be evaluated for it.
    locals: Option<Vec<String>>,
}

impl Compiler {
    /// The Projection e's content (an xsl:source-document's) can be evaluated on, if there is one.
    pub(super) fn projection(&mut self, e: u32) -> Result<Option<Projection>, XPathError> {
        let mut found: Vec<(u32, Target)> = Vec::new();
        if !self.children(e).into_iter().all(|c| self.projected_node(c, Focus::Document, &mut found, None)) || found.is_empty() {
            return Ok(None);
        }
        let mut paths = Vec::new();
        let mut seen: Vec<String> = Vec::new();
        let mut locals = Some(Vec::new());
        for (at, Target { text, local }) in found {
            match (&mut locals, local) {
                (Some(list), Some(l)) if !list.contains(&l) => list.push(l),
                (_, Some(_)) => {}
                (_, None) => locals = None,
            }
            if seen.contains(&text) {
                continue;
            }
            match self.xpath(at, &text) {
                Ok(p) => paths.push(p),
                Err(_) => return Ok(None),
            }
            seen.push(text);
        }
        Ok(Some(Projection { paths, locals }))
    }

    /// Whether a node of the content (and all under it) evaluates the same on the projection, the paths it reads
    /// the document by added to found (with the element they are written at).
    fn projected_node(&self, c: u32, focus: Focus, found: &mut Vec<(u32, Target)>, mut sites: Option<&mut Vec<FoldSite>>) -> bool {
        match self.doc.kind_of(c) {
            NodeKind::Element => {}
            NodeKind::Text => {
                let text = self.doc.text_of(c);
                let parent = self.doc.parent_of(c);
                return !text.contains(['{', '}']) || avt_parts(text, &mut |ast| self.projected(ast, focus, parent, found));
            }
            _ => return true,
        }
        let (uri, local) = self.name(c);
        let xslt = uri == XSLT_NAMESPACE;
        if xslt && local == "apply-templates" && focus == Focus::Each {
            return self.each_applies(c);
        }
        // A group of a group's items (current-group(), held whole), as on the document.
        let nested_group = xslt && local == "for-each-group" && focus == Focus::Each;
        if xslt && !nested_group && !PLAIN.contains(&local) {
            return false;
        }
        if focus == Focus::Document
            && let Some(sites) = sites.as_deref_mut()
            && let Some(site) = self.fold_site(c)
        {
            sites.push(site);
            return true;
        }
        let names = self.doc.names();
        let first = self.doc.first_attribute_of(c);
        for a in first..first + self.doc.attribute_count_of(c) {
            let name = self.doc.attribute_name(a);
            let (a_uri, a_local) = (names.uri(name.fp), names.local(name.fp));
            let value = self.doc.attribute_value(a);
            if a_local == "use-attribute-sets" {
                // The sets' attributes are evaluated with this focus: at an item, sets that StreamCalls has; at the
                // document node, none (a set's body may look at its focus, which the projection does not hold).
                let sets = (xslt && a_uri.is_empty()) || (!xslt && a_uri == XSLT_NAMESPACE);
                if !sets || focus == Focus::Document || !self.sets_stream(c, value, false) {
                    return false;
                }
                continue;
            }
            let fine = if xslt && a_uri.is_empty() {
                match a_local {
                    // A sort's other attributes are evaluated where the sorting instruction is: none is taken.
                    _ if local == "sort" && a_local != "select" => !value.contains(['{', '}']),
                    // A sort key's focus is the item sorted.
                    "select" if local == "sort" => parse_xpath(value).is_ok_and(|ast| self.projected(&ast, Focus::Item, c, found)),
                    // A grouping key's focus is the item grouped; a pattern is decided by its spine.
                    "group-by" | "group-adjacent" if nested_group => parse_xpath(value).is_ok_and(|ast| self.projected(&ast, Focus::Item, c, found)),
                    "group-starting-with" | "group-ending-with" if nested_group => motionless_pattern(value),
                    "select" | "test" => parse_xpath(value).is_ok_and(|ast| self.projected(&ast, focus, c, found)),
                    _ => avt_parts(value, &mut |ast| self.projected(ast, focus, c, found)),
                }
            } else if !xslt && a_uri != XSLT_NAMESPACE {
                avt_parts(value, &mut |ast| self.projected(ast, focus, c, found))
            } else {
                true
            };
            if !fine {
                return false;
            }
        }
        let inner = if xslt && local == "for-each" && focus != Focus::Each { Focus::Item } else { focus };
        self.children(c).into_iter().all(|child| self.projected_node(child, inner, found, sites.as_deref_mut()))
    }

    /// Whether an expression written at e evaluates the same on the projection with this focus.
    fn projected(&self, ast: &Ast, focus: Focus, e: u32, found: &mut Vec<(u32, Target)>) -> bool {
        match focus {
            Focus::Item | Focus::Each => within_calling(ast, Reach::Snapshot, false, &|call| self.called(call, e).is_some()),
            Focus::Document => {
                let mut paths = Vec::new();
                let fine = document_within(ast, &mut paths, &|call| self.called(call, e).is_some());
                found.extend(paths.into_iter().map(|p| (e, p)));
                fine
            }
        }
    }
}

/// Whether ast, with the document node as its focus, looks at the document only by covered paths (whose
/// projection paths are added to paths).
fn document_within(ast: &Ast, paths: &mut Vec<Target>, calls: &dyn Fn(&Ast) -> bool) -> bool {
    match ast.kind {
        AstKind::Root
        | AstKind::ContextItem
        | AstKind::DynamicCall
        | AstKind::NamedFunctionRef
        | AstKind::Arguments
        | AstKind::InlineFunction
        | AstKind::Union
        | AstKind::IntersectExcept
        | AstKind::NodeCompare => false,
        AstKind::FunctionCall => {
            // A stylesheet function's body looks no further than a cut from what it is given: the projection holds
            // that of what its arguments select.
            if !standard(ast) {
                return calls(ast) && ast.children.iter().all(|c| document_within(c, paths, calls));
            }
            let local = ast.name.local.as_str();
            let fn_namespace = matches!(ast.name.prefix.as_str(), "" | "fn");
            if fn_namespace && (OUTSIDE.contains(&local) || (ast.children.is_empty() && (CONTEXT_DEFAULT.contains(&local) || NAMING.contains(&local))) || (local == "lang" && ast.children.len() == 1)) {
                return false;
            }
            ast.children.iter().all(|c| document_within(c, paths, calls))
        }
        AstKind::Step | AstKind::Path => covered_path(ast, paths, calls),
        AstKind::Postfix => ast.children.iter().enumerate().all(|(i, c)| match c.kind {
            // A predicate's focus is the item it filters.
            AstKind::Predicate if i > 0 => within_calling(c, Reach::Snapshot, false, calls),
            _ => document_within(c, paths, calls),
        }),
        // Each operand after the first has the items of the one before as its focus.
        AstKind::SimpleMap => ast.children.iter().enumerate().all(|(i, c)| if i == 0 { document_within(c, paths, calls) } else { within_calling(c, Reach::Snapshot, false, calls) }),
        _ => ast.children.iter().all(|c| document_within(c, paths, calls)),
    }
}

/// A step down to elements that a projection path can hold: child or descendant with a name test, or "//".
fn element_step(s: &Ast) -> bool {
    s.kind == AstKind::Step
        && match s.axis {
            Axis::Child | Axis::Descendant => s.test.as_ref().is_some_and(|t| matches!(t.kind, NodeTestKind::Name | NodeTestKind::Wildcard)),
            Axis::DescendantOrSelf => s.children.is_empty() && s.test.as_ref().is_some_and(|t| t.kind == NodeTestKind::AnyKind),
            _ => false,
        }
}

/// Whether a path, from the document node, is covered by a projection path (added to paths): see the module.
fn covered_path(ast: &Ast, paths: &mut Vec<Target>, calls: &dyn Fn(&Ast) -> bool) -> bool {
    let steps: Vec<&Ast> = if ast.kind == AstKind::Step { vec![ast] } else { ast.children.iter().map(|c| &**c).collect() };
    let Some(first) = steps.first() else {
        return false;
    };
    let start = match first.kind {
        AstKind::Root | AstKind::ContextItem => 1,
        AstKind::Step => 0,
        // Another primary: the rest goes from its value.
        _ => return document_within(first, paths, calls) && steps_within_calling(&steps[1..], Reach::Snapshot, false, calls),
    };
    let end = start + steps[start..].iter().take_while(|s| element_step(s)).count();
    // The last step a projection path holds: the first whose predicates look beyond names and attributes (an
    // element left out of the projection would change what they give), else the last element step with a name
    // test ("//" alone selects every node). Its own predicates only look among the elements it selects, all kept.
    let motionless = |s: &Ast| s.children.iter().all(|p| p.children.first().is_some_and(|e| motionless_predicate(e)));
    let Some(last) = (start..end).find(|&i| !motionless(steps[i])).or_else(|| (start..end).rev().find(|&i| steps[i].axis != Axis::DescendantOrSelf)) else {
        return false;
    };
    let end = last + 1;
    if !steps[last].children.iter().all(|p| within_calling(p, Reach::Snapshot, false, calls)) {
        return false;
    }
    if !steps_within_calling(&steps[end..], Reach::Snapshot, false, calls) {
        return false;
    }
    let mut text = String::new();
    for step in &steps[start..end] {
        let axis = match step.axis {
            Axis::Child => "child",
            Axis::Descendant => "descendant",
            _ => "descendant-or-self",
        };
        let test = step.test.as_ref().map(|t| t.to_string()).unwrap_or_default();
        text.push('/');
        text.push_str(axis);
        text.push_str("::");
        text.push_str(&test);
    }
    let local = steps[last].test.as_ref().map(|t| t.name.local.clone()).filter(|l| !l.is_empty() && l != "*");
    paths.push(Target { text, local });
    true
}

impl Transformer {
    /// The projection of the stream the cursor reads (its document's start the last step): every element one of
    /// the paths selects on its spine kept, with all under it. Whitespace is stripped from it as from the whole
    /// document.
    pub(super) fn project(&self, cursor: &mut StreamCursor<'_>, projection: &Projection, ctx: &mut Ctx<'_>, unreadable: &dyn Fn(String) -> XPathError) -> Result<Arc<Document>, XPathError> {
        let mut projector = Projector::new(cursor);
        while let Some(step) = cursor.next_step().map_err(|e| unreadable(e.describe()))? {
            ctx.dc.tick()?;
            match step {
                StreamStep::StartElement => {
                    if let Some(locals) = &projection.locals
                        && !cursor.local_name().is_some_and(|l| locals.iter().any(|x| x == l))
                    {
                        continue;
                    }
                    let spine = cursor.spine().map_err(|e| unreadable(e.describe()))?;
                    (ctx.item, ctx.position, ctx.size) = (Some(Item::Node(NodeRef::root(&spine.doc))), 1, 1);
                    let mut kept = false;
                    for path in &projection.paths {
                        // An ancestor the path selected would have been kept whole: what it selects on the spine is
                        // the element itself.
                        if !self.eval(path, ctx)?.is_empty() {
                            kept = true;
                            break;
                        }
                    }
                    if kept {
                        projector.keep(cursor).map_err(|e| unreadable(e.describe()))?;
                    }
                }
                StreamStep::EndElement => projector.ended(cursor),
                _ => {}
            }
        }
        Ok(ctx.dc.filtered(Arc::new(projector.finish())))
    }
}

// --- Folding (the content's aggregates computed as the stream is read) ---

/// The functions a fold computes, each over a path's items.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FoldKind {
    Count,
    Sum,
    Avg,
    Min,
    Max,
    Exists,
    Empty,
}

/// An xsl:value-of or xsl:sequence (at) whose select is F(P), F a FoldKind and P a path folding_path accepts: the
/// text of P and its matcher.
pub(super) struct FoldSite {
    at: u32,
    kind: FoldKind,
    path: String,
    target: Target,
}

/// Content whose only looks at the document are folded calls (FoldSite): the stream is read once, each element a
/// call's matcher selects (on its spine) cut from it with all under it, every call's path evaluated on the cut and
/// its items folded into the call's value; nothing else is kept. The content is then evaluated, the folded
/// instructions given the values (XsltState::set_folds), on a document node with nothing in it, which nothing in the
/// content looks at.
///
/// Each element a path selects is in one cut (an element a matcher selects is cut whole, and no matcher selects one
/// of its ancestors, or that one would have been cut), so each item is folded once, in document order. The paths go
/// down only, after their element steps: an item made of an ancestor (its attribute) could otherwise come from two
/// cuts, where the whole document gives it once.
pub(crate) struct Fold {
    calls: Vec<FoldCall>,
    locals: Option<Vec<String>>,
}

struct FoldCall {
    /// The address of the folded instruction's select (XsltState::folded).
    select: usize,
    kind: FoldKind,
    matcher: Expr,
    path: Expr,
    /// For Sum, Min, Max and Avg: the function over the value so far and the new items (an array of the two as the
    /// context item), giving the value so far. For Avg also how many items there are so far, the same way, and the
    /// average of a total and a count.
    step: Option<Expr>,
    count: Option<Expr>,
    average: Option<Expr>,
}

impl FoldSite {
    pub(super) fn at(&self) -> u32 {
        self.at
    }
}

const FN: &str = "Q{http://www.w3.org/2005/xpath-functions}";

impl Compiler {
    /// The FoldSites of e's content (an xsl:source-document's), if its looks at the document are folded calls alone.
    pub(super) fn fold_sites(&self, e: u32) -> Option<Vec<FoldSite>> {
        let mut found = Vec::new();
        let mut sites = Vec::new();
        let fine = self.children(e).into_iter().all(|c| self.projected_node(c, Focus::Document, &mut found, Some(&mut sites)));
        (fine && found.is_empty() && !sites.is_empty()).then_some(sites)
    }

    /// The FoldSite c is, if it is one: an xsl:value-of or xsl:sequence with a select F(P), no content, and no other
    /// attribute with an expression.
    fn fold_site(&self, c: u32) -> Option<FoldSite> {
        let (uri, local) = self.name(c);
        if uri != XSLT_NAMESPACE || !matches!(local, "value-of" | "sequence") || self.children(c).into_iter().any(|x| !self.blank(x)) {
            return None;
        }
        let names = self.doc.names();
        let first = self.doc.first_attribute_of(c);
        for a in first..first + self.doc.attribute_count_of(c) {
            let name = self.doc.attribute_name(a);
            if names.local(name.fp) != "select" && self.doc.attribute_value(a).contains(['{', '}']) {
                return None;
            }
        }
        let select = self.attribute(c, "select")?;
        let ast = parse_xpath(select).ok()?;
        if ast.kind != AstKind::FunctionCall || ast.children.len() != 1 || !standard(&ast) || !matches!(ast.name.prefix.as_str(), "" | "fn") || ast.name.braced {
            return None;
        }
        let kind = match ast.name.local.as_str() {
            "count" => FoldKind::Count,
            "sum" => FoldKind::Sum,
            "avg" => FoldKind::Avg,
            "min" => FoldKind::Min,
            "max" => FoldKind::Max,
            "exists" => FoldKind::Exists,
            "empty" => FoldKind::Empty,
            _ => return None,
        };
        // P's own text: what is inside the call's parentheses.
        let (open, close) = (select.find('(')?, select.rfind(')')?);
        let path = select.get(open + 1..close)?.to_owned();
        let target = folding_path(&*parse_xpath(&path).ok()?)?;
        Some(FoldSite { at: c, kind, path, target })
    }

    /// The Fold of sites, once the content is compiled (each site's select compiled where Compiler::folds holds its
    /// address).
    pub(super) fn fold(&mut self, sites: Vec<FoldSite>) -> Option<Fold> {
        let mut calls = Vec::new();
        let mut locals = Some(Vec::new());
        for site in sites {
            let select = self.folds.iter().find(|f| f.0 == site.at).map(|f| f.1).filter(|&a| a != 0)?;
            match (&mut locals, &site.target.local) {
                (Some(list), Some(l)) if !list.contains(l) => list.push(l.clone()),
                (_, Some(_)) => {}
                (_, None) => locals = None,
            }
            let matcher = self.xpath(site.at, &site.target.text).ok()?;
            let path = self.xpath(site.at, &site.path).ok()?;
            let function = match site.kind {
                FoldKind::Sum | FoldKind::Avg => Some("sum"),
                FoldKind::Min => Some("min"),
                FoldKind::Max => Some("max"),
                _ => None,
            };
            let step = match function {
                Some(f) => Some(self.xpath(site.at, &format!("{FN}{f}((.?1, .?2))")).ok()?),
                None => None,
            };
            let (count, average) = if site.kind == FoldKind::Avg {
                (Some(self.xpath(site.at, &format!("{FN}sum(.?1) + {FN}count({FN}data(.?2))")).ok()?), Some(self.xpath(site.at, ".?1 div .?2").ok()?))
            } else {
                (None, None)
            };
            calls.push(FoldCall { select, kind: site.kind, matcher, path, step, count, average });
        }
        Some(Fold { calls, locals })
    }
}

/// A path to fold, from the document node: steps down to elements with name tests (child, descendant, "//"), whose
/// predicates, but the last element step's, look at names and attributes alone, and the last element step's at the
/// element and what is under it with a boolean value (not a position); then steps down (and to attributes) with
/// predicates within the item, or expressions within it. Its matcher: the element steps without predicates.
fn folding_path(ast: &Ast) -> Option<Target> {
    let steps: Vec<&Ast> = match ast.kind {
        AstKind::Step => vec![ast],
        AstKind::Path => ast.children.iter().map(|c| &**c).collect(),
        _ => return None,
    };
    let start = usize::from(matches!(steps.first()?.kind, AstKind::Root | AstKind::ContextItem));
    let end = start + steps[start..].iter().take_while(|s| element_step(s)).count();
    let last = (start..end).rev().find(|&i| steps[i].axis != Axis::DescendantOrSelf)?;
    for (i, step) in steps.iter().enumerate().take(last + 1).skip(start) {
        let fine = if i == last { step.children.iter().all(|p| p.children.first().is_some_and(|e| filter_predicate(e))) } else { step.children.iter().all(|p| p.children.first().is_some_and(|e| motionless_predicate(e))) };
        if !fine {
            return None;
        }
    }
    for step in &steps[last + 1..] {
        let fine = match step.kind {
            AstKind::Step => {
                matches!(step.axis, Axis::Child | Axis::Descendant | Axis::DescendantOrSelf | Axis::Attribute | Axis::SelfAxis)
                    && step.test.as_ref().is_some_and(|t| !matches!(t.kind, NodeTestKind::SchemaElement | NodeTestKind::SchemaAttribute))
                    && step.children.iter().all(|p| within(p, Reach::Snapshot, false))
            }
            _ => within(step, Reach::Snapshot, false),
        };
        if !fine {
            return None;
        }
    }
    let mut text = String::new();
    for step in &steps[start..=last] {
        let axis = match step.axis {
            Axis::Child => "child",
            Axis::Descendant => "descendant",
            _ => "descendant-or-self",
        };
        text.push('/');
        text.push_str(axis);
        text.push_str("::");
        text.push_str(&step.test.as_ref().map(|t| t.to_string()).unwrap_or_default());
    }
    let local = steps[last].test.as_ref().map(|t| t.name.local.clone()).filter(|l| !l.is_empty() && l != "*");
    Some(Target { text, local })
}

/// A predicate that filters by a boolean, by its kind at the top (never a number, which would be a position), and
/// looks no further than the element, what is under it and its ancestors' names and attributes.
fn filter_predicate(ast: &Ast) -> bool {
    let boolean = match ast.kind {
        AstKind::GeneralCompare | AstKind::ValueCompare | AstKind::And | AstKind::Or => true,
        AstKind::FunctionCall => standard(ast) && matches!(ast.name.prefix.as_str(), "" | "fn") && BOOLEAN_TOP.contains(&ast.name.local.as_str()),
        AstKind::Step => true,
        AstKind::Path => ast.children.last().is_some_and(|s| s.kind == AstKind::Step),
        _ => false,
    };
    boolean && within(ast, Reach::Snapshot, false) && !mentions_position(ast)
}

/// Functions a filter predicate may be at its top: they give a boolean.
const BOOLEAN_TOP: &[&str] = &["not", "exists", "empty", "boolean", "starts-with", "ends-with", "contains", "matches", "true", "false"];

fn mentions_position(ast: &Ast) -> bool {
    (ast.kind == AstKind::FunctionCall && ast.name.local == "position") || ast.children.iter().any(|c| mentions_position(c))
}

/// The value folded so far for a call.
struct Folding {
    /// The error the call's evaluation raised, if it did: raised where the instruction is evaluated (if it is), as
    /// the whole document's would be.
    failed: Option<XPathError>,
    /// Count: the items; Exists and Empty: the cuts with some.
    n: usize,
    value: Sequence,
    count: Sequence,
}

impl Transformer {
    /// The values of the Fold's calls over the stream the cursor reads (its document's start the last step), each
    /// with its select's address, and a document node with nothing in it.
    pub(super) fn fold_stream(&self, cursor: &mut StreamCursor<'_>, fold: &Fold, ctx: &mut Ctx<'_>, unreadable: &dyn Fn(String) -> XPathError) -> Result<(Arc<Document>, Vec<Folded>), XPathError> {
        let empty = Projector::new(cursor);
        let mut folding: Vec<Folding> = fold.calls.iter().map(|_| Folding { failed: None, n: 0, value: Vec::new(), count: Vec::new() }).collect();
        while let Some(step) = cursor.next_step().map_err(|e| unreadable(e.describe()))? {
            ctx.dc.tick()?;
            if step != StreamStep::StartElement {
                continue;
            }
            if let Some(locals) = &fold.locals
                && !cursor.local_name().is_some_and(|l| locals.iter().any(|x| x == l))
            {
                continue;
            }
            let spine = cursor.spine().map_err(|e| unreadable(e.describe()))?;
            (ctx.item, ctx.position, ctx.size) = (Some(Item::Node(NodeRef::root(&spine.doc))), 1, 1);
            let mut matched = false;
            for call in &fold.calls {
                if !self.eval(&call.matcher, ctx)?.is_empty() {
                    matched = true;
                    break;
                }
            }
            if !matched {
                continue;
            }
            let (cut, _) = cursor.cut(true).map_err(|e| unreadable(e.describe()))?;
            let window = ctx.dc.filtered(cut.doc);
            for (call, f) in fold.calls.iter().zip(folding.iter_mut()) {
                if f.failed.is_none()
                    && let Err(e) = self.fold_cut(call, f, &window, ctx)
                {
                    if e.from_global {
                        return Err(e);
                    }
                    f.failed = Some(e);
                }
            }
        }
        let mut values = Vec::new();
        for (call, f) in fold.calls.iter().zip(folding) {
            if let Some(e) = f.failed {
                values.push((call.select, Err(e)));
                continue;
            }
            let value = match call.kind {
                FoldKind::Count => vec![Item::Atomic(Atomic::integer(Integer::from(f.n as i64)))],
                FoldKind::Exists => vec![Item::Atomic(Atomic::boolean(f.n > 0))],
                FoldKind::Empty => vec![Item::Atomic(Atomic::boolean(f.n == 0))],
                FoldKind::Sum if f.value.is_empty() => vec![Item::Atomic(Atomic::integer(Integer::from(0)))],
                FoldKind::Avg if !f.value.is_empty() => {
                    let Some(average) = &call.average else {
                        return Err(XPathError::new("FOER0000", "a folded average has no division"));
                    };
                    ctx.item = Some(pair(f.value, f.count));
                    match self.eval(average, ctx) {
                        Ok(value) => value,
                        Err(e) if !e.from_global => {
                            values.push((call.select, Err(e)));
                            continue;
                        }
                        Err(e) => return Err(e),
                    }
                }
                _ => f.value,
            };
            values.push((call.select, Ok(value)));
        }
        Ok((Arc::new(empty.finish()), values))
    }

    /// Folds into f the items call's path selects in window (a cut).
    fn fold_cut(&self, call: &FoldCall, f: &mut Folding, window: &Arc<Document>, ctx: &mut Ctx<'_>) -> Result<(), XPathError> {
        (ctx.item, ctx.position, ctx.size) = (Some(Item::Node(NodeRef::root(window))), 1, 1);
        let items = self.eval(&call.path, ctx)?;
        if items.is_empty() {
            return Ok(());
        }
        match call.kind {
            FoldKind::Count => f.n += items.len(),
            FoldKind::Exists | FoldKind::Empty => f.n += 1,
            FoldKind::Sum | FoldKind::Avg | FoldKind::Min | FoldKind::Max => {
                if let Some(count) = &call.count {
                    ctx.item = Some(pair(std::mem::take(&mut f.count), items.clone()));
                    f.count = self.eval(count, ctx)?;
                }
                if let Some(step) = &call.step {
                    ctx.item = Some(pair(std::mem::take(&mut f.value), items));
                    f.value = self.eval(step, ctx)?;
                }
            }
        }
        Ok(())
    }
}

/// An array of two members, the context item of a fold's step.
fn pair(a: Sequence, b: Sequence) -> Item {
    Item::Array(Arc::new(ArrayItem::new(vec![a, b])))
}

/// Content that is a shell (stream_modes: literal result elements and xsl:element, all else decided by the document
/// node alone) around one xsl:for-each, its select a path folding_path accepts, with no sort, not asking for last(),
/// whose content's every expression stays within the item (stream_modes::within, Reach::Snapshot): the stream is
/// read once, each element the path's matcher selects cut from it with all under it and its ancestors, the select
/// evaluated on the cut and the for-each's content run on each item it gives, as the whole document would give them,
/// in document order (the cuts are disjoint, as for Fold). Nothing of the document is kept past an item.
pub(crate) struct StreamEach {
    matcher: Expr,
    locals: Option<Vec<String>>,
    /// Whether the content applies templates (Focus::Each).
    applies: bool,
}

impl Compiler {
    /// The StreamEach e's content (an xsl:source-document's) is, if it is one.
    pub(super) fn stream_each(&mut self, e: u32) -> Option<StreamEach> {
        let content: Vec<u32> = self.children(e).into_iter().filter(|&c| !self.blank(c)).collect();
        let (at, target) = self.shell_content(&content, true, &|s, c| s.each_hole(c).map(|t| (c, t)))?;
        let matcher = self.xpath(at, &target.text).ok()?;
        Some(StreamEach { matcher, locals: target.local.map(|l| vec![l]), applies: self.applies_under(at) })
    }

    /// The path an xsl:for-each, xsl:iterate or xsl:for-each-group c streams, if it may be the hole. An
    /// xsl:iterate's parameters are evaluated at the document node and must not look at it; they carry values from
    /// one item to the next, so each declares an atomic type (no node of one cut is carried to another);
    /// xsl:on-completion has no focus. An xsl:for-each-group groups adjacent items, or starting or ending with a
    /// motionless pattern (decided on a cut as on the document); its group-adjacent key stays within the item; a group
    /// holds items of several cuts, so nothing in its content goes up from a node (each cut has its own copies of
    /// the ancestors).
    fn each_hole(&self, c: u32) -> Option<Target> {
        let (iterate, group) = match self.name(c) {
            (XSLT_NAMESPACE, "for-each") => (false, false),
            (XSLT_NAMESPACE, "iterate") => (true, false),
            (XSLT_NAMESPACE, "for-each-group") => (false, true),
            _ => return None,
        };
        if group {
            let fine = match (self.attribute(c, "group-adjacent"), self.attribute(c, "group-starting-with"), self.attribute(c, "group-ending-with")) {
                (Some(key), None, None) => parse_xpath(key).is_ok_and(|ast| within(&ast, Reach::Snapshot, false)),
                (None, Some(pattern), None) | (None, None, Some(pattern)) => motionless_pattern(pattern),
                _ => false,
            };
            if !fine || self.climbs_under(c) {
                return None;
            }
        }
        if self.may_ask_for_last(c) {
            return None;
        }
        let names = self.doc.names();
        let first = self.doc.first_attribute_of(c);
        for a in first..first + self.doc.attribute_count_of(c) {
            let name = self.doc.attribute_name(a);
            if names.local(name.fp) != "select" && self.doc.attribute_value(a).contains(['{', '}']) {
                return None;
            }
        }
        let target = folding_path(&*parse_xpath(self.attribute(c, "select")?).ok()?)?;
        let mut found = Vec::new();
        for child in self.children(c) {
            if self.doc.kind_of(child) == NodeKind::Element && self.name(child) == (XSLT_NAMESPACE, "sort") {
                return None;
            }
            if iterate && self.doc.kind_of(child) == NodeKind::Element {
                match self.name(child) {
                    (XSLT_NAMESPACE, "param") => {
                        if !(self.node_within(child, Reach::Spine) && self.attribute(child, "as").is_some_and(atomic_type)) {
                            return None;
                        }
                        continue;
                    }
                    (XSLT_NAMESPACE, "on-completion") => {
                        // Without a focus: what it reads of the document is an error both ways.
                        let fine = self.attribute(child, "select").is_none_or(|v| parse_xpath(v).is_ok_and(|ast| within(&ast, Reach::Snapshot, false)))
                            && self.children(child).into_iter().all(|x| self.projected_node(x, Focus::Item, &mut found, None));
                        if !fine {
                            return None;
                        }
                        continue;
                    }
                    _ => {}
                }
            }
            if !self.projected_node(child, Focus::Each, &mut found, None) {
                return None;
            }
        }
        found.is_empty().then_some(target)
    }

    /// Whether an xsl:apply-templates c in a StreamEach's content gives the same on an item's cut as on the
    /// document: its select stays within the item, it has no parameters and no sort, and its mode is named (not
    /// #current). The templates it may apply are checked when the document is read (Transformer::each_streams).
    fn each_applies(&self, c: u32) -> bool {
        self.attribute(c, "mode").is_none_or(|m| m.trim_matches(xmlchars::is_whitespace) != "#current")
            && self.attribute(c, "select").is_none_or(|v| parse_xpath(v).is_ok_and(|ast| within(&ast, Reach::Snapshot, false)))
            && self.children(c).into_iter().all(|x| self.blank(x))
    }

    /// Whether an element under c is an xsl:apply-templates.
    fn applies_under(&self, c: u32) -> bool {
        self.children(c).into_iter().any(|x| self.doc.kind_of(x) == NodeKind::Element && (self.name(x) == (XSLT_NAMESPACE, "apply-templates") || self.applies_under(x)))
    }

    /// Whether an expression anywhere under c (its descendants' attributes and text, not c's own) has an upward step;
    /// one that cannot be read counts as one.
    fn climbs_under(&self, c: u32) -> bool {
        self.children(c).into_iter().any(|x| match self.doc.kind_of(x) {
            NodeKind::Text => {
                let text = self.doc.text_of(x);
                text.contains(['{', '}']) && !avt_parts(text, &mut |ast| !self.climbs(ast, c))
            }
            NodeKind::Element => {
                let xslt = self.name(x).0 == XSLT_NAMESPACE;
                let names = self.doc.names();
                let first = self.doc.first_attribute_of(x);
                let attributes = (first..first + self.doc.attribute_count_of(x)).any(|a| {
                    let name = self.doc.attribute_name(a);
                    let value = self.doc.attribute_value(a);
                    let (a_uri, a_local) = (names.uri(name.fp), names.local(name.fp));
                    if a_local == "use-attribute-sets" && ((xslt && a_uri.is_empty()) || (!xslt && a_uri == XSLT_NAMESPACE)) {
                        !self.sets_stream(x, value, true)
                    } else if xslt && a_uri.is_empty() && matches!(a_local, "select" | "test") {
                        parse_xpath(value).is_ok_and(|ast| self.climbs(&ast, x)) || parse_xpath(value).is_err()
                    } else {
                        !avt_parts(value, &mut |ast| !self.climbs(ast, x))
                    }
                });
                attributes || self.climbs_under(x)
            }
            _ => false,
        })
    }
}

/// What streamed content may call and use beside the standard functions and its own instructions: the stylesheet
/// functions and attribute sets whose declarations look no further than a cut from what they are given (each
/// declaration's content as projected_node takes it at an item, calling and using only these, and with no union,
/// intersect, except or node comparison, which could meet the nodes of another tree; a set's, which is evaluated
/// with the focus it is used at, with no last() either), and of these the ones without
/// an upward step (in themselves or in what they call or use), which a group's content may call (each_hole).
#[derive(Clone)]
pub(crate) struct StreamCalls {
    /// By function in scope: namespace URI, local name, arity, whether it streams and whether it is without an
    /// upward step.
    functions: Vec<(String, String, usize, bool, bool)>,
    /// By attribute set (its place in Compiler::set_names): whether it streams and whether it is without an upward
    /// step.
    sets: Vec<(bool, bool)>,
}

impl Compiler {
    /// Works StreamCalls out, once: assuming every function and set streams, those whose declarations do not are
    /// taken out until the rest all do (so a function may call itself); then the same for the ones without an upward
    /// step among them.
    pub(super) fn learn_stream_calls(&mut self) {
        if self.stream_calls.is_some() {
            return;
        }
        let back = (self.module, self.doc.clone(), self.module_name.clone(), self.base_uri.clone());
        let functions = self.function_decls.clone();
        let set_decls = self.set_decls.clone();
        let mut calls = StreamCalls {
            functions: functions.iter().map(|(name, arity, _, _)| (name.uri.clone(), name.local.clone(), *arity, true, true)).collect(),
            sets: self.set_names.iter().map(|_| (true, true)).collect(),
        };
        for flat in [false, true] {
            loop {
                self.stream_calls = Some(calls.clone());
                let mut changed = false;
                for (i, &(_, _, module, e)) in functions.iter().enumerate() {
                    let held = if flat { calls.functions[i].4 } else { calls.functions[i].3 };
                    if !held {
                        continue;
                    }
                    self.enter(module);
                    let fine = if flat { !self.climbs_under(e) } else { self.function_streams(e) };
                    if !fine {
                        if !flat {
                            calls.functions[i].3 = false;
                        }
                        calls.functions[i].4 = false;
                        changed = true;
                    }
                }
                for &(set, module, e) in &set_decls {
                    let held = if flat { calls.sets[set].1 } else { calls.sets[set].0 };
                    if !held {
                        continue;
                    }
                    self.enter(module);
                    let own = self.attribute(e, "use-attribute-sets");
                    let fine = if flat {
                        !self.climbs_under(e) && own.is_none_or(|v| self.sets_stream(e, v, true))
                    } else {
                        !self.compares_nodes_under(e)
                            && own.is_none_or(|v| self.sets_stream(e, v, false))
                            && self.children(e).into_iter().all(|c| self.projected_node(c, Focus::Item, &mut Vec::new(), None) && !self.may_ask_for_last(c))
                    };
                    if !fine {
                        if !flat {
                            calls.sets[set].0 = false;
                        }
                        calls.sets[set].1 = false;
                        changed = true;
                    }
                }
                if !changed {
                    break;
                }
            }
        }
        self.stream_calls = Some(calls);
        let (module, doc, module_name, base_uri) = back;
        self.module = module;
        self.doc = doc;
        self.module_name = module_name;
        self.base_uri = base_uri;
    }

    /// Whether an xsl:function's declaration e streams (StreamCalls): its parameters have no default, and its
    /// content is as projected_node takes it at an item, with no comparison of nodes.
    fn function_streams(&self, e: u32) -> bool {
        !self.compares_nodes_under(e)
            && self.children(e).into_iter().all(|c| {
                if self.doc.kind_of(c) == NodeKind::Element && self.name(c) == (XSLT_NAMESPACE, "param") {
                    self.attribute(c, "select").is_none() && self.children(c).into_iter().all(|x| self.blank(x))
                } else {
                    self.projected_node(c, Focus::Item, &mut Vec::new(), None)
                }
            })
    }

    /// The function a call written at e is of, when StreamCalls has it as streaming.
    fn called(&self, call: &Ast, e: u32) -> Option<&(String, String, usize, bool, bool)> {
        let calls = self.stream_calls.as_ref()?;
        let uri = if call.name.braced {
            call.name.uri.clone()
        } else if call.name.prefix.is_empty() {
            return None;
        } else {
            self.bindings(e).into_iter().find(|(p, _)| *p == call.name.prefix)?.1
        };
        calls.functions.iter().find(|f| f.3 && f.0 == uri && f.1 == call.name.local && f.2 == call.children.len())
    }

    /// Whether every attribute set a use-attribute-sets value written at e names streams (StreamCalls); with flat, is
    /// also without an upward step. A set another package gives, or xsl:original, does not.
    pub(super) fn sets_stream(&self, e: u32, value: &str, flat: bool) -> bool {
        let Some(calls) = &self.stream_calls else {
            return false;
        };
        value.split(xmlchars::is_whitespace).filter(|t| !t.is_empty()).all(|token| {
            let Ok(name) = self.qname(e, token) else {
                return false;
            };
            if is_original(&name) {
                return false;
            }
            self.set_names.iter().position(|n| n.uri == name.uri && n.local == name.local).is_some_and(|set| if flat { calls.sets[set].1 } else { calls.sets[set].0 })
        })
    }

    /// Whether an expression has a step to a parent or an ancestor, or calls a function that has one or that
    /// StreamCalls does not have (written at e).
    fn climbs(&self, ast: &Ast, e: u32) -> bool {
        if ast.kind == AstKind::FunctionCall && !standard(ast) && !self.called(ast, e).is_some_and(|f| f.4) {
            return true;
        }
        (ast.kind == AstKind::Step && matches!(ast.axis, Axis::Parent | Axis::Ancestor | Axis::AncestorOrSelf)) || ast.children.iter().any(|c| self.climbs(c, e))
    }

    /// Whether an expression under e (its descendants' attributes and text) compares nodes or puts nodes together
    /// (union, intersect, except, is, << and >>); one that cannot be read counts as one.
    fn compares_nodes_under(&self, e: u32) -> bool {
        fn compares(ast: &Ast) -> bool {
            matches!(ast.kind, AstKind::Union | AstKind::IntersectExcept | AstKind::NodeCompare) || ast.children.iter().any(|c| compares(c))
        }
        self.children(e).into_iter().any(|x| match self.doc.kind_of(x) {
            NodeKind::Text => {
                let text = self.doc.text_of(x);
                text.contains(['{', '}']) && !avt_parts(text, &mut |ast| !compares(ast))
            }
            NodeKind::Element => {
                let xslt = self.name(x).0 == XSLT_NAMESPACE;
                let names = self.doc.names();
                let first = self.doc.first_attribute_of(x);
                let attributes = (first..first + self.doc.attribute_count_of(x)).any(|a| {
                    let name = self.doc.attribute_name(a);
                    let value = self.doc.attribute_value(a);
                    if xslt && names.uri(name.fp).is_empty() && matches!(names.local(name.fp), "select" | "test") {
                        parse_xpath(value).map_or(true, |ast| compares(&ast))
                    } else {
                        !avt_parts(value, &mut |ast| !compares(ast))
                    }
                });
                attributes || self.compares_nodes_under(x)
            }
            _ => false,
        })
    }
}

/// Whether a sequence type, as written, is of atomic items: an xs: type name with an occurrence indicator perhaps.
fn atomic_type(text: &str) -> bool {
    let t = text.trim_matches(xmlchars::is_whitespace);
    let t = t.strip_suffix(['?', '*', '+']).unwrap_or(t).trim_end_matches(xmlchars::is_whitespace);
    t.strip_prefix("xs:").is_some_and(|n| ATOMIC.contains(&n))
}

/// The atomic types a streamed xsl:iterate's parameter may declare.
const ATOMIC: &[&str] = &["string", "boolean", "decimal", "integer", "double", "float", "anyAtomicType", "untypedAtomic", "date", "dateTime", "time", "duration", "dayTimeDuration", "yearMonthDuration", "anyURI", "QName", "long", "int", "nonNegativeInteger", "positiveInteger"];

/// What is done with each item a StreamEach's select gives, at its position: false to stop reading.
type ItemWork<'w> = dyn FnMut(&Transformer, Item, usize, &mut Ctx<'_>) -> Result<bool, XPathError> + 'w;

impl Transformer {
    /// Whether a StreamEach may be run as the document is read: when its content applies templates, every mode can
    /// be streamed (Transformer::streamable_mode: every pattern motionless, every template rule's template within
    /// a cut), so that what any template rule does with an item, or what it applies templates to, gives the same
    /// on the item's cut.
    pub(super) fn each_streams(&self, each: &StreamEach) -> bool {
        !each.applies || (0..self.stylesheet.modes.len()).all(|m| self.streamable_mode(m))
    }

    /// A StreamEach's content (body, a shell around hole, an xsl:for-each) run as the stream the cursor reads is
    /// read (its document's start the last step): what the body writes before the hole written, the for-each's
    /// content run on each item as its element is read, then what the body writes after.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn stream_each(&self, cursor: &mut StreamCursor<'_>, body: &Body, hole: &Instr, each: &StreamEach, ctx: &mut Ctx<'_>, out: &mut dyn Out, unreadable: &dyn Fn(String) -> XPathError) -> Result<(), XPathError> {
        let (select, content, iterate, group) = match hole {
            Instr::ForEach { select, body, .. } => (select, Some(body), None, None),
            Instr::Iterate(it) => (&it.select, Some(&it.body), Some(&**it), None),
            Instr::ForEachGroup(g) => (&g.select, None, None, Some(&**g)),
            _ => return Err(XPathError::new("XPST0003", "the hole of a streamed xsl:source-document is not xsl:for-each, xsl:iterate or xsl:for-each-group")),
        };
        let document = cursor.spine().map_err(|e| unreadable(e.describe()))?;
        (ctx.item, ctx.position, ctx.size) = (Some(Item::Node(document)), 1, 1);
        let mut split = Split::new(&mut *out);
        let before = ctx.state.set_hole(Some(hole));
        let result = self.body(body, ctx, &mut split);
        ctx.state.restore_hole(before);
        result?;
        let Some(tail) = split.into_tail() else {
            return Err(XPathError::new("FOER0000", "a streamed xsl:source-document did not reach its xsl:for-each or xsl:iterate"));
        };
        if let Some(it) = iterate {
            // The parameters' default values, at the document node (where the xsl:iterate is).
            for p in &it.params {
                let v = self.value(&p.value, ctx, "XTTE0600")?;
                ctx.frame[p.slot] = v;
            }
        }
        if let Some(g) = group {
            let mut gs = self.group_stream(g, ctx)?;
            self.streamed_items(cursor, select, each, ctx, unreadable, &mut |s, item, position, ctx| {
                s.group_item(g, &mut gs, item, position, ctx, out)?;
                Ok(true)
            })?;
            self.group_end(g, &mut gs, ctx, out)?;
            return replay(tail, out);
        }
        let content = content.ok_or_else(|| XPathError::new("XPST0003", "a streamed xsl:for-each has no content"))?;
        let breaking = std::mem::replace(&mut ctx.breaking, false);
        let result = self.streamed_items(cursor, select, each, ctx, unreadable, &mut |s, item, position, ctx| {
            // last() is not asked for; the size is not known until the end.
            (ctx.item, ctx.position, ctx.size) = (Some(item), position, 0);
            ctx.dc.tick()?;
            s.body(content, ctx, out)?;
            Ok(!ctx.breaking)
        });
        let broke = ctx.breaking;
        ctx.breaking = breaking;
        result?;
        if broke {
            // The rest of the document is read, unprocessed: it is an error if not well-formed, as read whole.
            while cursor.next_step().map_err(|e| unreadable(e.describe()))?.is_some() {
                ctx.dc.tick()?;
            }
        } else if let Some(ending) = iterate.and_then(|it| it.on_completion.as_ref()) {
            (ctx.item, ctx.position, ctx.size) = (None, 0, 0);
            self.ending(ending, ctx, out)?;
        }
        replay(tail, out)
    }

    /// The items a StreamEach's select gives, each given to work with its position as its element is read, until the
    /// stream ends or work says to stop (an xsl:break).
    fn streamed_items(&self, cursor: &mut StreamCursor<'_>, select: &Expr, each: &StreamEach, ctx: &mut Ctx<'_>, unreadable: &dyn Fn(String) -> XPathError, work: &mut ItemWork<'_>) -> Result<(), XPathError> {
        let mut position = 0;
        while let Some(step) = cursor.next_step().map_err(|e| unreadable(e.describe()))? {
            if step != StreamStep::StartElement {
                continue;
            }
            if let Some(locals) = &each.locals
                && !cursor.local_name().is_some_and(|l| locals.iter().any(|x| x == l))
            {
                continue;
            }
            let spine = cursor.spine().map_err(|e| unreadable(e.describe()))?;
            (ctx.item, ctx.position, ctx.size) = (Some(Item::Node(NodeRef::root(&spine.doc))), 1, 1);
            if self.eval(&each.matcher, ctx)?.is_empty() {
                continue;
            }
            let (cut, _) = cursor.cut(true).map_err(|e| unreadable(e.describe()))?;
            let window = ctx.dc.filtered(cut.doc);
            (ctx.item, ctx.position, ctx.size) = (Some(Item::Node(NodeRef::root(&window))), 1, 1);
            for item in self.eval(select, ctx)? {
                position += 1;
                if !work(self, item, position, ctx)? {
                    return Ok(());
                }
            }
        }
        Ok(())
    }
}
