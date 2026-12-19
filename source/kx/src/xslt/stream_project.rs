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
//!   tells the projection from the document (root, path, base-uri and the like: stream_modes::OUTSIDE; generate-id
//!   does not, as the projection's nodes carry the streamed nodes' identities;
//!   is, << and >> are left out; union, intersect and except are not, as each operand selects within the
//!   projection, which keeps the nodes of the document it holds in their order, or does not look at the document);
//! - the instructions are ones that only evaluate expressions and build results (no named templates, no attribute
//!   sets, no keys), or apply templates to nodes such paths select, in modes whose every rule looks no further than
//!   a snapshot of its node (as when template rules are streamed).
//!
//! The projection's size is that of the subtrees kept: the document's, when the paths select most of it.

use super::XSLT_NAMESPACE;
use super::compile::{Compiler, same_name};
use super::eval::{Ctx, Transformer};
use super::functions::Folded;
use super::instructions::{Body, Expr, Instr};
use super::out::Out;
use super::overrides::is_original;
use super::stream_modes::{Called, NAMES, NAMING, OUTSIDE, Reach, Split, avt_parts, literal_arguments, map_within, motionless_pattern, named_next, motionless_predicate, names_kind, passes_items, reads_current, reference_within, replay, standard, steps_within_calling, within, within_calling};
use crate::core::error::XPathError;
use crate::core::xmlchars;
use crate::tree::stream::{Projector, StreamCursor, StreamStep};
use crate::tree::{Axis, Document, NodeKind, NodeRef};
use crate::core::integer::Integer;
use crate::xdm::array::ArrayItem;
use crate::xdm::item::{Atomic, Item, QNameValue, Sequence};
use std::sync::Arc;
use crate::xpath::ast::{Ast, AstKind, NodeTestKind};
use crate::xpath::parser::parse_xpath;
use crate::core::error::Place;
use crate::xml::OwnedName;
use crate::xpath::node_test::{NameMatcher, NameMode, NodeTestCKind, resolve_node_test};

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
    // A copy of its context item (at the document node, of the document node), or of the item its select gives,
    // whose content has that item as its focus.
    "copy",
    "attribute",
    "comment",
    "processing-instruction",
    "namespace",
    "message",
    "where-populated",
    "on-empty",
    "on-non-empty",
    "document",
    // A secondary result built as the principal one is (its content has the same focus).
    "result-document",
    "assert",
    "try",
    "catch",
    "for-each",
    "sort",
    "fallback",
    // Its branches are evaluated in turn, as an xsl:sequence's content is (each xsl:sequence or xsl:fallback).
    "fork",
    // A map built of the entries its content gives; an entry's key and value are evaluated with its focus.
    "map",
    "map-entry",
    // Only in a streamed xsl:iterate (each_hole), the one place an xsl:iterate is let in.
    "next-iteration",
    "with-param",
    "break",
];

/// A projection path, as text to compile, and the local name its last step selects, when its test names one.
pub(super) struct Target {
    text: String,
    local: Option<String>,
    /// For a StreamEach whose items are leaves (leaf_path): the step that reads one, and whether every such leaf is
    /// selected (the select need not be evaluated); text is then the select itself.
    leaf: Option<(StreamStep, bool)>,
    /// For a StreamEach whose items are given as their spines (spine_path, node_path).
    spines: Option<Spines>,
}

/// How a StreamEach's items are given as their spines, not cut: elements whose path has no predicate (its names
/// decide), elements chosen by evaluating the select on each one's spine, or any node a step of the stream reads
/// (an element at its start, a text node, comment or processing instruction), chosen the same way, or every such
/// node (//node(), /descendant::node()).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Spines {
    Plain,
    Filtered,
    Nodes,
    Every,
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
    pub(super) paths: Vec<Matcher>,
    /// The local names the paths' last steps select, when every one names it: an element with another is not
    /// selected, and the paths need not be evaluated for it.
    locals: Option<Vec<String>>,
    /// Whether the content applies templates: the nodes it applies them to are the projection's, so every template
    /// rule must look no further than a snapshot of its node (Transformer::streamable_mode, for every mode).
    pub(super) applies: bool,
    /// The kinds of leaf of which the first in the document is kept (head(//text()) and the like), with its
    /// ancestors: one of each kind, so that no two kept text nodes are siblings with nothing kept between them.
    first_leaves: Vec<StreamStep>,
}

impl Compiler {
    /// The Projection e's content (an xsl:source-document's) can be evaluated on, if there is one.
    pub(super) fn projection(&mut self, e: u32) -> Result<Option<Projection>, XPathError> {
        let mut found: Vec<(u32, Target)> = Vec::new();
        // Content that reads no path keeps none: the projection is the document node alone.
        if !self.children(e).into_iter().all(|c| self.projected_node(c, Focus::Document, &mut found, None)) {
            return Ok(None);
        }
        let mut paths = Vec::new();
        let mut seen: Vec<String> = Vec::new();
        let mut locals = Some(Vec::new());
        let mut first_leaves = Vec::new();
        for (at, Target { text, local, leaf, .. }) in found {
            if let Some((leaf, _)) = leaf {
                if !first_leaves.contains(&leaf) {
                    first_leaves.push(leaf);
                }
                continue;
            }
            match (&mut locals, local) {
                (Some(list), Some(l)) if !list.contains(&l) => list.push(l),
                (_, Some(_)) => {}
                (_, None) => locals = None,
            }
            if seen.contains(&text) {
                continue;
            }
            match self.xpath(at, &text) {
                Ok(expr) => paths.push(Matcher { expr, names: self.element_names(at, &text) }),
                Err(_) => return Ok(None),
            }
            seen.push(text);
        }
        Ok(Some(Projection { paths, locals, applies: self.applies_under(e), first_leaves }))
    }

    /// Whether a node of the content (and all under it) evaluates the same on the projection, the paths it reads
    /// the document by added to found (with the element they are written at).
    fn projected_node(&self, c: u32, focus: Focus, found: &mut Vec<(u32, Target)>, mut sites: Option<&mut Vec<FoldSite>>) -> bool {
        match self.doc.kind_of(c) {
            NodeKind::Element => {}
            NodeKind::Text => {
                let text = self.doc.text_of(c);
                let parent = self.doc.parent_of(c);
                return !text.contains(['{', '}']) || !self.expands_text(parent) || avt_parts(text, &mut |ast| self.projected(ast, focus, parent, found));
            }
            _ => return true,
        }
        let (uri, local) = self.name(c);
        let xslt = uri == XSLT_NAMESPACE;
        if xslt && local == "apply-templates" {
            return if focus == Focus::Each { self.each_applies(c) } else { self.projected_applies(c, focus, found) };
        }
        if xslt && local == "call-template" {
            return self.projected_call(c, focus, found);
        }
        // At a streamed item, an xsl:for-each or xsl:iterate over the item's ancestors (or itself): a cut keeps the ancestors' names,
        // namespaces and attributes, so content that looks no further than its node's spine gives the same.
        if xslt && matches!(local, "for-each" | "iterate") && focus == Focus::Each && self.attribute(c, "select").and_then(|v| parse_xpath(v).ok()).is_some_and(|ast| upward(&ast)) {
            return self.children(c).into_iter().all(|x| self.element_spine_node(x));
        }
        // An xsl:for-each-group over them: the ancestors are all there, so they are grouped as on the document; its
        // content looks no further than an ancestor's spine, and at a group's ancestors no further than their
        // attributes (spine_group).
        if xslt && local == "for-each-group" && focus == Focus::Each && self.attribute(c, "select").and_then(|v| parse_xpath(v).ok()).is_some_and(|ast| upward(&ast)) {
            return self.spine_group(c);
        }
        // Groups of the items selected, or (at a streamed item) of a group's items (current-group(), held whole), as
        // on the document.
        let group = xslt && local == "for-each-group";
        if xslt && !group && !PLAIN.contains(&local) {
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
                if !sets || self.content_focus(c, focus) == Focus::Document || !self.sets_stream(c, value, false) {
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
                    // A grouping key's focus is the item grouped (at the document node, current() is not it); a
                    // pattern is decided by its spine.
                    "group-by" | "group-adjacent" if group => parse_xpath(value).is_ok_and(|ast| (focus != Focus::Document || !reads_current(&ast)) && self.projected(&ast, Focus::Item, c, found)),
                    "group-starting-with" | "group-ending-with" if group => motionless_pattern(value),
                    "key" if local == "map-entry" => parse_xpath(value).is_ok_and(|ast| self.projected(&ast, focus, c, found)),
                    "select" => parse_xpath(value).is_ok_and(|ast| self.projected(&ast, focus, c, found)),
                    // Taken by its effective boolean value: an item or ancestor it gives is there or not.
                    "test" if focus != Focus::Document => parse_xpath(value).is_ok_and(|ast| within_calling(&ast, Reach::Snapshot, true, &|call| self.call_kind(call, c))),
                    "test" => parse_xpath(value).is_ok_and(|ast| self.projected(&ast, focus, c, found)),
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
        let inner = self.content_focus(c, focus);
        self.children(c).into_iter().all(|child| self.projected_node(child, inner, found, sites.as_deref_mut()))
    }

    /// Whether a node of content whose focus is an element (and all under it) looks no further than the element's
    /// spine: as node_within at spine reach, where an xsl:copy with no select copies the element (its name and
    /// namespaces) and runs its content, which must do the same; an xsl:sort is not taken.
    fn element_spine_node(&self, x: u32) -> bool {
        if self.doc.kind_of(x) != NodeKind::Element {
            return self.node_within(x, Reach::Spine);
        }
        match self.name(x) {
            (XSLT_NAMESPACE, "sort") => false,
            (XSLT_NAMESPACE, "copy") if self.attribute(x, "select").is_none() => {
                let names = self.doc.names();
                let first = self.doc.first_attribute_of(x);
                let plain = (first..first + self.doc.attribute_count_of(x)).all(|a| {
                    let name = self.doc.attribute_name(a);
                    let (a_uri, a_local) = (names.uri(name.fp), names.local(name.fp));
                    a_uri == XSLT_NAMESPACE || (a_uri.is_empty() && matches!(a_local, "copy-namespaces" | "inherit-namespaces" | "use-when") && !self.doc.attribute_value(a).contains(['{', '}']))
                });
                plain && self.children(x).into_iter().all(|child| self.element_spine_node(child))
            }
            _ => self.node_within(x, Reach::Spine),
        }
    }

    /// Whether an xsl:for-each-group c over the item's ancestors gives the same on a cut: it groups by a key (or
    /// adjacent keys) that looks no further than an ancestor's spine, or by position(), or starting or ending with
    /// a motionless pattern; its other attributes are not evaluated; its content is element_spine_node, and uses
    /// current-group() only as group_use lets it (the ancestors' attributes, or whether there are any and how many).
    fn spine_group(&self, c: u32) -> bool {
        let names = self.doc.names();
        let first = self.doc.first_attribute_of(c);
        let mut grouped = 0;
        for a in first..first + self.doc.attribute_count_of(c) {
            let name = self.doc.attribute_name(a);
            let (a_uri, a_local) = (names.uri(name.fp), names.local(name.fp));
            let value = self.doc.attribute_value(a);
            let fine = match a_local {
                _ if !a_uri.is_empty() => !value.contains(['{', '}']),
                "select" => true,
                "group-by" | "group-adjacent" => {
                    grouped += 1;
                    parse_xpath(value).is_ok_and(|ast| within(&ast, Reach::Spine, false) || (ast.kind == AstKind::FunctionCall && ast.children.is_empty() && standard(&ast) && matches!(ast.name.prefix.as_str(), "" | "fn") && ast.name.local == "position"))
                }
                "group-starting-with" | "group-ending-with" => {
                    grouped += 1;
                    motionless_pattern(value)
                }
                _ => !value.contains(['{', '}']),
            };
            if !fine {
                return false;
            }
        }
        grouped == 1 && self.children(c).into_iter().all(|x| self.element_spine_node(x)) && self.exprs_under(c, &mut |ast| group_use(ast))
    }

    /// Whether check says yes to every expression under e (its descendants' attributes and text, not e's own); one
    /// that cannot be read counts as a no.
    fn exprs_under(&self, e: u32, check: &mut dyn FnMut(&Ast) -> bool) -> bool {
        self.children(e).into_iter().all(|x| match self.doc.kind_of(x) {
            NodeKind::Text => {
                let text = self.doc.text_of(x);
                !text.contains(['{', '}']) || !self.expands_text(e) || avt_parts(text, check)
            }
            NodeKind::Element => {
                let xslt = self.name(x).0 == XSLT_NAMESPACE;
                let names = self.doc.names();
                let first = self.doc.first_attribute_of(x);
                let attributes = (first..first + self.doc.attribute_count_of(x)).all(|a| {
                    let name = self.doc.attribute_name(a);
                    let value = self.doc.attribute_value(a);
                    if xslt && names.uri(name.fp).is_empty() && matches!(names.local(name.fp), "select" | "test") {
                        parse_xpath(value).is_ok_and(|ast| check(&ast))
                    } else {
                        avt_parts(value, check)
                    }
                });
                attributes && self.exprs_under(x, check)
            }
            _ => true,
        })
    }

    /// The focus of an instruction's content (and of the attribute sets it uses), the instruction's own being focus:
    /// a for-each's content, a for-each-group's and a copy's with a select have the items selected (a group's first)
    /// as their focus.
    fn content_focus(&self, c: u32, focus: Focus) -> Focus {
        match self.name(c) {
            (XSLT_NAMESPACE, "for-each" | "for-each-group") if focus != Focus::Each => Focus::Item,
            (XSLT_NAMESPACE, "copy") if self.attribute(c, "select").is_some() => Focus::Item,
            _ => focus,
        }
    }

    /// Whether an xsl:apply-templates c gives the same on the projection: it has a select (at the document node; at
    /// an item the children are all kept) that reads the document by covered paths or stays within the item, only
    /// grounded parameters (applied_params) and no sort, and its mode is named (not #current). The rules it may apply must each look no
    /// further than a snapshot of the node, which is checked when the document is read (Projection::applies).
    fn projected_applies(&self, c: u32, focus: Focus, found: &mut Vec<(u32, Target)>) -> bool {
        self.attribute(c, "mode").is_none_or(|m| m.trim_matches(xmlchars::is_whitespace) != "#current")
            && self.applied_params(c, focus, found)
            && match self.attribute(c, "select") {
                None => focus != Focus::Document,
                Some(v) => parse_xpath(v).is_ok_and(|ast| self.projected(&ast, focus, c, found)),
            }
    }

    /// Whether an expression written at e evaluates the same on the projection with this focus.
    fn projected(&self, ast: &Ast, focus: Focus, e: u32, found: &mut Vec<(u32, Target)>) -> bool {
        match focus {
            Focus::Item | Focus::Each => within_calling(ast, Reach::Snapshot, false, &|call| self.call_kind(call, e)),
            Focus::Document => {
                // current() is the document node wherever it is, in a predicate too.
                let mut paths = Vec::new();
                let fine = !reads_current(ast) && document_within(ast, &mut paths, &|call| self.call_kind(call, e));
                found.extend(paths.into_iter().map(|p| (e, p)));
                fine
            }
        }
    }
}

/// Whether ast uses current-group() (in the content of a group of a cut's ancestors) only for its items'
/// attributes (current-group()/@x), or to ask whether it has any items or how many (count(current-group())): what a
/// spine holds of them.
fn group_use(ast: &Ast) -> bool {
    fn group(a: &Ast) -> bool {
        matches!(a.kind, AstKind::FunctionCall | AstKind::NamedFunctionRef) && standard(a) && matches!(a.name.prefix.as_str(), "" | "fn") && a.name.local == "current-group"
    }
    if group(ast) {
        return false;
    }
    if ast.kind == AstKind::Path && ast.children.first().is_some_and(|f| group(f) && f.children.is_empty()) && ast.children.len() > 1 && ast.children[1..].iter().all(|s| s.kind == AstKind::Step && s.axis == Axis::Attribute) {
        return ast.children[1..].iter().all(|s| s.children.iter().all(|p| group_use(p)));
    }
    if ast.kind == AstKind::FunctionCall && standard(ast) && matches!(ast.name.prefix.as_str(), "" | "fn") && NAMING.contains(&ast.name.local.as_str()) && ast.children.len() == 1 && group(&ast.children[0]) && ast.children[0].children.is_empty() {
        return true;
    }
    ast.children.iter().all(|c| group_use(c))
}

/// Whether ast is a path of ancestor, ancestor-or-self or parent steps with an element name test (a name or a
/// wildcard) and no predicate, from the context item: the elements it selects are on the context item's spine.
fn upward(ast: &Ast) -> bool {
    let steps: Vec<&Ast> = match ast.kind {
        AstKind::Step => vec![ast],
        AstKind::Path => ast.children.iter().map(|c| &**c).collect(),
        _ => return false,
    };
    let steps = match steps.split_first() {
        Some((first, rest)) if first.kind == AstKind::ContextItem => rest,
        _ => &steps[..],
    };
    // Only elements are given (a parent step that may give the document node, "..", is taken before another step).
    !steps.is_empty()
        && steps.iter().enumerate().all(|(i, s)| {
            s.kind == AstKind::Step
                && s.children.is_empty()
                && matches!(s.axis, Axis::Ancestor | Axis::AncestorOrSelf | Axis::Parent)
                && s.test.as_ref().is_some_and(|t| matches!(t.kind, NodeTestKind::Name | NodeTestKind::Wildcard) || (t.kind == NodeTestKind::AnyKind && s.axis == Axis::Parent && i + 1 < steps.len()))
        })
}

/// Whether ast, with the document node as its focus, looks at the document only by covered paths (whose
/// projection paths are added to paths).
fn document_within(ast: &Ast, paths: &mut Vec<Target>, calls: &dyn Fn(&Ast) -> Called) -> bool {
    document_within_up(ast, paths, calls, false)
}

/// document_within, where with bare_up a covered path may end in an upward step (its items are only named: the
/// projection keeps every kept element's ancestors, with their names).
fn document_within_up(ast: &Ast, paths: &mut Vec<Target>, calls: &dyn Fn(&Ast) -> Called, bare_up: bool) -> bool {
    match ast.kind {
        AstKind::Root | AstKind::DynamicCall | AstKind::InlineFunction | AstKind::NodeCompare => false,
        // The document node itself, where only its kind or name is asked (. instance of document-node(), name(.)).
        AstKind::ContextItem => bare_up,
        // union, intersect and except of what the operands select: the projection holds the nodes each selects, in
        // the document's order, so the result has the same nodes in the same order (the default arm).
        AstKind::Arguments => literal_arguments(ast),
        AstKind::NamedFunctionRef => reference_within(ast, calls),
        AstKind::FunctionCall => {
            // A stylesheet function's body looks no further than a cut from what it is given: the projection holds
            // that of what its arguments select. A Spine one's looks no further than their spines (which the
            // projection keeps), and its value may be an ancestor, used where a step up's may be.
            if !standard(ast) {
                let called = calls(ast);
                let cut = matches!(called, Called::Cut | Called::Both { .. }) && ast.children.iter().all(|c| document_within(c, paths, calls));
                return cut
                    || match called {
                        Called::Spine { node, params } | Called::Both { node, params } => (!node || bare_up) && ast.children.iter().enumerate().all(|(i, c)| document_within_up(c, paths, calls, i < 64 && params >> i & 1 == 1)),
                        _ => false,
                    };
            }
            let local = ast.name.local.as_str();
            let fn_namespace = matches!(ast.name.prefix.as_str(), "" | "fn");
            // The document node's own document-uri and base URI: every tree made from the stream has them.
            if fn_namespace && matches!(local, "document-uri" | "base-uri") && ast.children.iter().all(|c| matches!(c.kind, AstKind::ContextItem | AstKind::Root)) {
                return true;
            }
            // The first text node, comment or processing instruction of the document: kept, with its ancestors.
            if fn_namespace
                && local == "head"
                && let [path] = &ast.children[..]
                && let Some(Target { leaf: Some((leaf, true)), .. }) = leaf_path("", path)
            {
                paths.push(Target { text: String::new(), local: None, leaf: Some((leaf, true)), spines: None });
                return true;
            }
            // xsl:source-document (or a rule for the document node, applied to it alone) makes it the only item of
            // the focus: position() and last() are 1. A zero-argument naming function names it.
            if fn_namespace && ast.children.is_empty() && (matches!(local, "position" | "last") || NAMES.contains(&local)) {
                return true;
            }
            if fn_namespace && (OUTSIDE.contains(&local) || (ast.children.is_empty() && CONTEXT_DEFAULT.contains(&local)) || (local == "lang" && ast.children.len() == 1)) {
                return false;
            }
            // The argument of a naming function, or one whose items are the value when that is only named, may end
            // in an upward step.
            let naming = fn_namespace && (NAMING.contains(&local) || local == "generate-id");
            ast.children.iter().enumerate().all(|(i, c)| document_within_up(c, paths, calls, naming || (bare_up && fn_namespace && passes_items(local, i))))
        }
        AstKind::Step | AstKind::Path => covered_path(ast, paths, calls, bare_up),
        AstKind::If => ast.children.iter().enumerate().all(|(i, c)| document_within_up(c, paths, calls, i == 0 || bare_up)),
        // As within has them: instance of asks only kinds and names, treat as gives its operand.
        AstKind::InstanceOf if names_kind(ast) => ast.children.iter().all(|c| document_within_up(c, paths, calls, true)),
        AstKind::TreatAs if names_kind(ast) => ast.children.iter().all(|c| document_within_up(c, paths, calls, bare_up)),
        AstKind::Sequence | AstKind::Union | AstKind::IntersectExcept => ast.children.iter().all(|c| document_within_up(c, paths, calls, bare_up)),
        AstKind::Postfix => ast.children.iter().enumerate().all(|(i, c)| match c.kind {
            // A predicate's focus is the item it filters.
            AstKind::Predicate if i > 0 => within_calling(c, Reach::Snapshot, false, calls),
            _ => document_within(c, paths, calls),
        }),
        // Each operand after the first has the items of the one before as its focus.
        AstKind::SimpleMap => document_within_up(&ast.children[0], paths, calls, named_next(ast, 0, bare_up)) && map_within(ast, 1, Reach::Snapshot, bare_up, calls),
        _ => ast.children.iter().all(|c| document_within(c, paths, calls)),
    }
}

/// A step down to elements that a projection path can hold: child or descendant with a name test, or "//". An
/// element test with no type (element(), element(*), element(n)) selects what * or n does: a stream's elements are
/// untyped.
fn element_step(s: &Ast) -> bool {
    s.kind == AstKind::Step
        && match s.axis {
            Axis::Child | Axis::Descendant => s.test.as_ref().is_some_and(|t| matches!(t.kind, NodeTestKind::Name | NodeTestKind::Wildcard) || (t.kind == NodeTestKind::Element && !t.has_type)),
            Axis::DescendantOrSelf => s.children.is_empty() && s.test.as_ref().is_some_and(|t| t.kind == NodeTestKind::AnyKind),
            _ => false,
        }
}

/// Whether a path, from the document node, is covered by a projection path (added to paths): see the module.
fn covered_path(ast: &Ast, paths: &mut Vec<Target>, calls: &dyn Fn(&Ast) -> Called, bare_up: bool) -> bool {
    let steps: Vec<&Ast> = if ast.kind == AstKind::Step { vec![ast] } else { ast.children.iter().map(|c| &**c).collect() };
    let Some(first) = steps.first() else {
        return false;
    };
    let start = match first.kind {
        AstKind::Root | AstKind::ContextItem => 1,
        AstKind::Step => 0,
        // Another primary: the rest goes from its value.
        _ => return document_within(first, paths, calls) && steps_within_calling(&steps[1..], Reach::Snapshot, bare_up, calls),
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
    if !steps_within_calling(&steps[end..], Reach::Snapshot, bare_up, calls) {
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
    paths.push(Target { text, local, leaf: None, spines: None });
    true
}

impl Transformer {
    /// The projection of the stream the cursor reads (its document's start the last step): every element one of
    /// the paths selects on its spine kept, with all under it. Whitespace is stripped from it as from the whole
    /// document.
    pub(super) fn project(&self, cursor: &mut StreamCursor<'_>, projection: &Projection, ctx: &mut Ctx<'_>, unreadable: &dyn Fn(String) -> XPathError) -> Result<Arc<Document>, XPathError> {
        let mut projector = Projector::new(cursor);
        let mut first = projection.first_leaves.clone();
        while let Some(step) = cursor.next_step().map_err(|e| unreadable(e.describe()))? {
            ctx.dc.tick()?;
            match step {
                StreamStep::StartElement => {
                    if let Some(locals) = &projection.locals
                        && !cursor.local_name().is_some_and(|l| locals.iter().any(|x| x == l))
                    {
                        continue;
                    }
                    let mut kept = false;
                    for path in &projection.paths {
                        // An ancestor the path selected would have been kept whole: what it selects on the spine is
                        // the element itself.
                        if self.selects(path, cursor, ctx, unreadable)? {
                            kept = true;
                            break;
                        }
                    }
                    if kept {
                        projector.keep(cursor).map_err(|e| unreadable(e.describe()))?;
                    }
                }
                StreamStep::EndElement => projector.ended(cursor),
                StreamStep::Text | StreamStep::Comment | StreamStep::ProcessingInstruction if !first.is_empty() => {
                    let Some(i) = first.iter().position(|l| *l == step) else {
                        continue;
                    };
                    // A text node that whitespace stripping removes is not there: the next one is the first.
                    if step == StreamStep::Text && cursor.leaf_text().is_some_and(|t| t.chars().all(xmlchars::is_whitespace)) {
                        let spine = cursor.spine().map_err(|e| unreadable(e.describe()))?;
                        let count = spine.doc.node_count();
                        let kept = ctx.dc.filtered(spine.doc.clone()).node_count() == count;
                        cursor.recycle(spine);
                        if !kept {
                            continue;
                        }
                    }
                    projector.keep_leaf(cursor).map_err(|e| unreadable(e.describe()))?;
                    first.swap_remove(i);
                }
                _ => {}
            }
        }
        Ok(ctx.dc.filtered(Arc::new(projector.finish(cursor))))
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
    /// P instance of T: whether every item is a T, and there are as many as the occurrence lets.
    Instance(Occurs),
}

/// An occurrence indicator: none, ?, * or +.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Occurs {
    One,
    Optional,
    Any,
    More,
}

/// An xsl:value-of or xsl:sequence (at) whose select is F(P), F a FoldKind and P a path folding_path accepts: the
/// text of P and its matcher.
pub(super) struct FoldSite {
    at: u32,
    kind: FoldKind,
    path: String,
    target: Target,
    /// For Instance: the item type T, asked of each item ". instance of T".
    test: Option<String>,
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
    /// When every call's path selects leaves (leaf_path), the step that reads one: no element is cut, each call's
    /// path evaluated on each such leaf's spine instead.
    leaf: Option<StreamStep>,
}

/// A path from the document node that a spine is asked whether it selects a node of (a matcher). Where the path is
/// element steps alone, with names and no predicates, that is decided on the names of the stream's open elements,
/// with no spine made.
pub(super) struct Matcher {
    expr: Expr,
    names: Option<Vec<(Axis, Option<NameMatcher>)>>,
}

impl Matcher {
    /// Whether the path selects a node of the spine of the element whose start the cursor has just read, from the
    /// open elements' names: None where they do not decide it (the path has other steps, or the elements are too
    /// deep for the bits kept).
    fn on_names(&self, cursor: &StreamCursor<'_>) -> Option<bool> {
        self.reached(cursor).map(|at| at & !1 != 0)
    }

    /// Whether the path selects the element whose start the cursor has just read (not one of its ancestors), from the
    /// open elements' names: None where they do not decide it.
    fn on_names_here(&self, cursor: &StreamCursor<'_>) -> Option<bool> {
        let depth = cursor.depth();
        self.reached(cursor).map(|at| at & (1u128 << depth) != 0)
    }

    /// The depths of the spine's nodes the path reaches (bit i: the node at depth i), from the open elements' names.
    fn reached(&self, cursor: &StreamCursor<'_>) -> Option<u128> {
        let steps = self.names.as_ref()?;
        let depth = cursor.depth();
        if depth >= 127 {
            return None;
        }
        // Bit i of at: the steps so far reach the node at depth i (0: the document node; i: the ith open element).
        let all: u128 = (1u128 << (depth + 1)) - 1;
        let mut at: u128 = 1;
        for (axis, name) in steps {
            if at == 0 {
                return Some(0);
            }
            let low = at.trailing_zeros();
            at = match (axis, name) {
                (Axis::DescendantOrSelf, _) => (!0u128 << low) & all,
                (Axis::Child, Some(name)) => (at << 1) & passing(name, cursor.open_names()),
                (Axis::Descendant, Some(name)) => (!0u128 << (low + 1)) & passing(name, cursor.open_names()),
                _ => return None,
            };
        }
        Some(at)
    }
}

/// The bits of the open elements' depths (1 for the first) whose names pass.
fn passing<'n>(name: &NameMatcher, open: impl Iterator<Item = &'n OwnedName>) -> u128 {
    let mut bits = 0u128;
    for (i, e) in open.enumerate() {
        let passes = match name.mode {
            NameMode::Any => true,
            NameMode::Exact => *e.local == *name.local && *e.uri == *name.uri,
            NameMode::AnyLocal => *e.uri == *name.uri,
            NameMode::AnyUri => *e.local == *name.local,
        };
        if passes {
            bits |= 1u128 << (i + 1);
        }
    }
    bits
}

struct FoldCall {
    /// The address of the folded instruction's select (XsltState::folded).
    select: usize,
    kind: FoldKind,
    matcher: Matcher,
    path: Expr,
    /// For Sum, Min, Max and Avg: the function over the value so far and the new items (an array of the two as the
    /// context item), giving the value so far. For Avg also how many items there are so far, the same way, and the
    /// average of a total and a count.
    step: Option<Expr>,
    count: Option<Expr>,
    average: Option<Expr>,
    /// For Instance: ". instance of T", with an item as the context item.
    test: Option<Expr>,
}

impl FoldSite {
    pub(super) fn at(&self) -> u32 {
        self.at
    }
}

impl Fold {
    /// Each call's value before any item is folded.
    fn start(&self) -> Vec<Folding> {
        self.calls.iter().map(|_| Folding { failed: None, n: 0, value: Vec::new(), count: Vec::new(), mismatch: false }).collect()
    }

    /// Whether every call's value is known whatever the rest of the stream holds: an Exists or Empty that has found an
    /// item, or a call that has failed. The rest of the document then need not be read (chapter 2, streamed
    /// validation), as exists() and empty() may stop at their first item (XPath 3.1 section 2.3.4).
    fn settled(&self, folding: &[Folding]) -> bool {
        self.calls.iter().zip(folding).all(|(call, f)| f.failed.is_some() || (matches!(call.kind, FoldKind::Exists | FoldKind::Empty) && f.n > 0) || (matches!(call.kind, FoldKind::Instance(_)) && f.mismatch))
    }

    /// Whether the element whose start the cursor has just read is one a call's path selects in.
    fn matches(&self, s: &Transformer, cursor: &mut StreamCursor<'_>, ctx: &mut Ctx<'_>, unreadable: &dyn Fn(String) -> XPathError) -> Result<bool, XPathError> {
        for call in &self.calls {
            if s.selects(&call.matcher, cursor, ctx, unreadable)? {
                return Ok(true);
            }
        }
        Ok(false)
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
        if let Some((path, test, occurs)) = instance_parts(select, &ast) {
            let ast = parse_xpath(&path).ok()?;
            let target = folding_path(&ast).or_else(|| leaf_path(&path, &ast)).or_else(|| nodes_path(&path, &ast))?;
            return Some(FoldSite { at: c, kind: FoldKind::Instance(occurs), path, target, test: Some(test) });
        }
        if ast.kind != AstKind::FunctionCall || ast.children.len() != 1 || !standard(&ast) || !matches!(ast.name.prefix.as_str(), "" | "fn") || ast.name.braced {
            return None;
        }
        // boolean() and not() of nodes ask whether there are any.
        let nodes = selects_nodes(&ast.children[0]);
        let kind = match ast.name.local.as_str() {
            "count" => FoldKind::Count,
            "sum" => FoldKind::Sum,
            "avg" => FoldKind::Avg,
            "min" => FoldKind::Min,
            "max" => FoldKind::Max,
            "exists" => FoldKind::Exists,
            "empty" => FoldKind::Empty,
            "boolean" if nodes => FoldKind::Exists,
            "not" if nodes => FoldKind::Empty,
            _ => return None,
        };
        // P's own text: what is inside the call's parentheses.
        let (open, close) = (select.find('(')?, select.rfind(')')?);
        let path = select.get(open + 1..close)?.to_owned();
        let ast = parse_xpath(&path).ok()?;
        let target = folding_path(&ast).or_else(|| leaf_path(&path, &ast)).or_else(|| nodes_path(&path, &ast))?;
        Some(FoldSite { at: c, kind, path, target, test: None })
    }

    /// The Fold of sites, once the content is compiled (each site's select compiled where Compiler::folds holds its
    /// address).
    pub(super) fn fold(&mut self, sites: Vec<FoldSite>) -> Option<Fold> {
        let mut calls = Vec::new();
        let mut locals = Some(Vec::new());
        // Leaves and elements are not folded together: a cut element's leaves would not be read as steps.
        let leaf = sites.first()?.target.leaf.as_ref().map(|l| l.0.clone());
        if sites.iter().any(|s| s.target.leaf.as_ref().map(|l| &l.0) != leaf.as_ref()) {
            return None;
        }
        for site in sites {
            let select = self.folds.iter().find(|f| f.0 == site.at).map(|f| f.1).filter(|&a| a != 0)?;
            match (&mut locals, &site.target.local) {
                (Some(list), Some(l)) if !list.contains(l) => list.push(l.clone()),
                (_, Some(_)) => {}
                (_, None) => locals = None,
            }
            let matcher = self.matcher(site.at, &site.target.text)?;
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
            let test = match &site.test {
                Some(t) => Some(self.xpath(site.at, &format!(". instance of {t}")).ok()?),
                None => None,
            };
            calls.push(FoldCall { select, kind: site.kind, matcher, path, step, count, average, test });
        }
        Some(Fold { calls, locals: locals.filter(|_| leaf.is_none()), leaf })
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
    Some(Target { text, local, leaf: None, spines: None })
}

/// A predicate that filters by a boolean or a string, by its kind at the top (never a number, which would be a position), and
/// looks no further than the element, what is under it and its ancestors' names and attributes.
fn filter_predicate(ast: &Ast) -> bool {
    let boolean = match ast.kind {
        AstKind::GeneralCompare | AstKind::ValueCompare | AstKind::And | AstKind::Or => true,
        AstKind::FunctionCall => standard(ast) && matches!(ast.name.prefix.as_str(), "" | "fn") && (BOOLEAN_TOP.contains(&ast.name.local.as_str()) || STRING_TOP.contains(&ast.name.local.as_str())),
        AstKind::Step => true,
        AstKind::Path => ast.children.last().is_some_and(|s| s.kind == AstKind::Step),
        _ => false,
    };
    boolean && within(ast, Reach::Snapshot, false) && !mentions_position(ast) && !reads_current(ast)
}

/// Functions a filter predicate may be at its top: they give a boolean.
const BOOLEAN_TOP: &[&str] = &["not", "exists", "empty", "boolean", "starts-with", "ends-with", "contains", "matches", "true", "false"];

/// Functions a filter predicate may be at its top too: they give one string, which filters by whether it is empty.
const STRING_TOP: &[&str] = &["string", "normalize-space", "name", "local-name", "namespace-uri", "lower-case", "upper-case", "concat", "substring", "substring-before", "substring-after", "translate", "string-join", "normalize-unicode", "replace"];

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
    /// Instance: an item that is not a T has been met.
    mismatch: bool,
}

impl Transformer {
    /// Whether matcher selects a node of the spine of the element whose start the cursor has just read: on the open
    /// elements' names where they decide it, else on the spine (made once a step), the context item then its
    /// document node.
    fn selects(&self, matcher: &Matcher, cursor: &mut StreamCursor<'_>, ctx: &mut Ctx<'_>, unreadable: &dyn Fn(String) -> XPathError) -> Result<bool, XPathError> {
        if let Some(selected) = matcher.on_names(cursor) {
            ctx.dc.tick()?;
            return Ok(selected);
        }
        let spine = cursor.spine().map_err(|e| unreadable(e.describe()))?;
        (ctx.item, ctx.position, ctx.size) = (Some(Item::Node(NodeRef::root(&spine.doc))), 1, 1);
        Ok(!self.eval(&matcher.expr, ctx)?.is_empty())
    }

    /// The values of the Fold's calls over the stream the cursor reads (its document's start the last step), each
    /// with its select's address, and a document node with nothing in it.
    pub(super) fn fold_stream(&self, cursor: &mut StreamCursor<'_>, fold: &Fold, ctx: &mut Ctx<'_>, unreadable: &dyn Fn(String) -> XPathError) -> Result<(Arc<Document>, Vec<Folded>), XPathError> {
        let empty = Projector::new(cursor);
        let mut folding = fold.start();
        if let Some(leaf) = &fold.leaf {
            self.fold_leaves(cursor, fold, leaf, &mut folding, ctx, unreadable)?;
            let values = self.fold_values(fold, folding, ctx)?;
            return Ok((Arc::new(empty.finish(cursor)), values));
        }
        while let Some(step) = self.stream_step(cursor, ctx, unreadable)? {
            ctx.dc.tick()?;
            if step != StreamStep::StartElement {
                continue;
            }
            if let Some(locals) = &fold.locals
                && !cursor.local_name().is_some_and(|l| locals.iter().any(|x| x == l))
            {
                continue;
            }
            if !fold.matches(self, cursor, ctx, unreadable)? {
                continue;
            }
            let (window, _) = self.stream_cut_of(cursor, true, ctx, unreadable)?;
            self.fold_window(fold, &mut folding, &window, None, ctx)?;
            if fold.settled(&folding) {
                break;
            }
        }
        let values = self.fold_values(fold, folding, ctx)?;
        Ok((Arc::new(empty.finish(cursor)), values))
    }

    /// Folds into folding the items fold's calls' paths select on each leaf's spine (each leaf a step of the stream
    /// reads, of kind leaf), as for a cut. A text node that whitespace stripping removes is not there.
    fn fold_leaves(&self, cursor: &mut StreamCursor<'_>, fold: &Fold, leaf: &StreamStep, folding: &mut [Folding], ctx: &mut Ctx<'_>, unreadable: &dyn Fn(String) -> XPathError) -> Result<(), XPathError> {
        loop {
            // The last leaf's spine is let go before the step, so that the cursor can reuse it.
            ctx.item = None;
            let Some(step) = self.stream_step(cursor, ctx, unreadable)? else {
                return Ok(());
            };
            ctx.dc.tick()?;
            // StartElement: every node (nodes_path), an element as its start is read.
            let nodes = *leaf == StreamStep::StartElement;
            if !(step == *leaf || (nodes && matches!(step, StreamStep::Text | StreamStep::Comment | StreamStep::ProcessingInstruction))) {
                continue;
            }
            let spine = cursor.spine().map_err(|e| unreadable(e.describe()))?;
            let window = if step == StreamStep::Text && cursor.leaf_text().is_some_and(|t| t.chars().all(xmlchars::is_whitespace)) {
                let count = spine.doc.node_count();
                let doc = ctx.dc.filtered(spine.doc.clone());
                if doc.node_count() < count {
                    cursor.recycle(spine);
                    continue;
                }
                doc
            } else {
                spine.doc.clone()
            };
            let newest = nodes.then_some(spine.index);
            self.fold_window(fold, folding, &window, newest, ctx)?;
            ctx.item = None;
            drop(window);
            cursor.recycle(spine);
            if fold.settled(folding) {
                return Ok(());
            }
        }
    }

    /// Folds into folding the items fold's calls' paths select in window (a cut); an error a call raises is kept, to
    /// be raised where its instruction is evaluated.
    fn fold_window(&self, fold: &Fold, folding: &mut [Folding], window: &Arc<Document>, newest: Option<u32>, ctx: &mut Ctx<'_>) -> Result<(), XPathError> {
        for (call, f) in fold.calls.iter().zip(folding.iter_mut()) {
            if f.failed.is_none()
                && let Err(e) = self.fold_cut(call, f, window, newest, ctx)
            {
                if e.from_global {
                    return Err(e);
                }
                f.failed = Some(e);
            }
        }
        Ok(())
    }

    /// The values of fold's calls once the stream has ended, each with its select's address.
    fn fold_values(&self, fold: &Fold, folding: Vec<Folding>, ctx: &mut Ctx<'_>) -> Result<Vec<Folded>, XPathError> {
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
                FoldKind::Instance(occurs) => {
                    let many = match occurs {
                        Occurs::One => f.n == 1,
                        Occurs::Optional => f.n <= 1,
                        Occurs::Any => true,
                        Occurs::More => f.n >= 1,
                    };
                    vec![Item::Atomic(Atomic::boolean(many && !f.mismatch))]
                }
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
        Ok(values)
    }

    /// Folds into f the items call's path selects in window (a cut).
    fn fold_cut(&self, call: &FoldCall, f: &mut Folding, window: &Arc<Document>, newest: Option<u32>, ctx: &mut Ctx<'_>) -> Result<(), XPathError> {
        (ctx.item, ctx.position, ctx.size) = (Some(Item::Node(NodeRef::root(window))), 1, 1);
        let mut items = self.eval(&call.path, ctx)?;
        // On a node's spine, the path's items are its ancestors too: only the node is new.
        if let Some(newest) = newest {
            items.retain(|i| matches!(i, Item::Node(n) if n.index == newest));
        }
        if items.is_empty() {
            return Ok(());
        }
        match call.kind {
            FoldKind::Count => f.n += items.len(),
            FoldKind::Instance(_) => {
                f.n += items.len();
                if let Some(test) = &call.test {
                    for item in items {
                        if f.mismatch {
                            break;
                        }
                        (ctx.item, ctx.position, ctx.size) = (Some(item), 1, 1);
                        f.mismatch = !crate::xdm::item::effective_boolean_value(&self.eval(test, ctx)?)?;
                    }
                }
            }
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
    matcher: Matcher,
    locals: Option<Vec<String>>,
    /// Whether the content applies templates (Focus::Each).
    applies: bool,
    /// When the select takes a range of a path's items (Ranged): the path, evaluated on each cut in its place, and
    /// the first and last positions taken (in the whole document's order, or among each parent's, Ranged::per_parent).
    range: Option<(Expr, usize, Option<usize>)>,
    /// The depth of the elements selected when the positions are counted per parent.
    per_parent: Option<usize>,
    /// When the items are leaves (leaf_path): the step that reads one, and whether every such leaf is selected.
    leaf: Option<(StreamStep, bool)>,
    /// When the items are given as their spines, not cut (spine_path, node_path).
    spines: Option<Spines>,
}

/// A select that takes a range of the items of a path folding_path accepts, by positions written as integers:
/// head(P), subsequence(P, s) or subsequence(P, s, n), and (P)[N] or (P)[position() op N] or (P)[position() = a to b].
/// P may also be data(Q), Q such a path: data() atomizes item by item, so its items are Q's cuts' in turn too. The
/// items are counted across the cuts (P's items in document order are the cuts' in turn), so the range is taken as
/// the stream is read; P's own text is kept to compile in the select's place, and the target is the path's (Q's).
struct Ranged {
    text: String,
    target: Option<Target>,
    first: usize,
    last: Option<usize>,
    /// For a parent_ranged select: the depth of the elements it selects (the document element's 1).
    per_parent: Option<usize>,
}

/// A whole number written as an integer literal.
fn integer(a: &Ast) -> Option<usize> {
    (a.kind == AstKind::Integer).then(|| a.text.parse::<usize>().ok()).flatten()
}

/// The first and last positions a predicate p takes, when it is N, position() op N or position() = a to b (op one
/// of the comparisons) with integer literals.
fn positions(p: &Ast) -> Option<(usize, Option<usize>)> {
    let position = |a: &Ast| a.kind == AstKind::FunctionCall && standard(a) && matches!(a.name.prefix.as_str(), "" | "fn") && a.name.local == "position" && a.children.is_empty();
    if let Some(n) = integer(p) {
        return Some((n, Some(n)));
    }
    if !(matches!(p.kind, AstKind::GeneralCompare | AstKind::ValueCompare) && p.children.len() == 2 && position(&p.children[0])) {
        return None;
    }
    let b = &p.children[1];
    Some(match (p.text.as_str(), integer(b)) {
        ("lt" | "<", Some(n)) => (1, Some(n.checked_sub(1)?)),
        ("le" | "<=", Some(n)) => (1, Some(n)),
        ("eq" | "=", Some(n)) => (n, Some(n)),
        ("gt" | ">", Some(n)) => (n.checked_add(1)?, None),
        ("ge" | ">=", Some(n)) => (n, None),
        ("=", None) if b.kind == AstKind::Range && b.children.len() == 2 => (integer(&b.children[0])?, Some(integer(&b.children[1])?)),
        _ => return None,
    })
}

/// A select that is a path of child steps from the document node with name tests, the last with one predicate that
/// takes positions as positions() reads them and the others with none: a/b[position() lt 5]. The positions are
/// among each parent's children the step selects, so they are counted per parent as the stream is read (the
/// elements the path selects are all at one depth, each in a cut of its own). The path without the predicate, its
/// target, and the positions.
fn parent_ranged(ast: &Ast) -> Option<Ranged> {
    let steps: Vec<&Ast> = match ast.kind {
        AstKind::Step => vec![ast],
        AstKind::Path => ast.children.iter().map(|c| &**c).collect(),
        _ => return None,
    };
    let start = usize::from(matches!(steps.first()?.kind, AstKind::Root | AstKind::ContextItem));
    let (last_step, before) = steps[start..].split_last()?;
    let child = |s: &Ast| s.kind == AstKind::Step && s.axis == Axis::Child && s.test.as_ref().is_some_and(|t| matches!(t.kind, NodeTestKind::Name | NodeTestKind::Wildcard));
    if !child(last_step) || !before.iter().all(|s| child(s) && s.children.is_empty()) || last_step.children.len() != 1 {
        return None;
    }
    let (first, last) = positions(last_step.children[0].children.first()?)?;
    if first < 1 || last.is_some_and(|l| l < first) {
        return None;
    }
    let mut text = String::new();
    for step in &steps[start..] {
        text.push_str("/child::");
        text.push_str(&step.test.as_ref()?.to_string());
    }
    let target = folding_path(&*parse_xpath(&text).ok()?)?;
    Some(Ranged { text, target: Some(target), first, last, per_parent: Some(steps.len() - start) })
}

/// The path of outermost(P) or innermost(P), P a folding_path: the elements P selects are cut as for P, and the
/// call evaluated on each cut gives what it gives on the document, as a cut holds all under its element and no
/// node one cut gives is an ancestor or a descendant of one another gives.
fn outermost_path(ast: &Ast) -> Option<Target> {
    let call = ast.kind == AstKind::FunctionCall && ast.children.len() == 1 && matches!(ast.name.prefix.as_str(), "" | "fn") && !ast.name.braced && matches!(ast.name.local.as_str(), "outermost" | "innermost");
    if !call {
        return None;
    }
    folding_path(&ast.children[0])
}

/// Whether a select is a path of element steps alone (folding_path's, with nothing after its last element step) whose
/// predicates filter by what an element's spine holds (its name, attributes and ancestors'): evaluated on the spine of
/// an element, it selects the element or not, as on the whole document.
fn spine_path(ast: &Ast) -> Option<Spines> {
    let steps: Vec<&Ast> = match ast.kind {
        AstKind::Step => vec![ast],
        AstKind::Path => ast.children.iter().map(|c| &**c).collect(),
        _ => return None,
    };
    let steps = match steps.split_first() {
        Some((first, rest)) if matches!(first.kind, AstKind::Root | AstKind::ContextItem) => rest,
        _ => &steps[..],
    };
    let last = steps.last()?;
    if last.axis == Axis::DescendantOrSelf || !steps.iter().all(|s| element_step(s)) {
        return None;
    }
    let fine = steps.iter().all(|s| s.children.iter().all(|p| p.children.first().is_some_and(|e| filter_predicate(e) && within(e, Reach::Spine, false))));
    fine.then(|| if steps.iter().all(|s| s.children.is_empty()) { Spines::Plain } else { Spines::Filtered })
}

/// The target of a select whose items are any nodes under the document node a step of the stream reads: element
/// steps down (as spine_path's), then a last child or descendant step with the test node(), every predicate
/// filtering by what a node's spine holds. Evaluated on the spine of an element at its start, or of a text node,
/// comment or processing instruction, it selects that node or not, as on the whole document.
fn node_path(text: &str, ast: &Ast) -> Option<Target> {
    let steps: Vec<&Ast> = match ast.kind {
        AstKind::Step => vec![ast],
        AstKind::Path => ast.children.iter().map(|c| &**c).collect(),
        _ => return None,
    };
    let steps = match steps.split_first() {
        Some((first, rest)) if matches!(first.kind, AstKind::Root | AstKind::ContextItem) => rest,
        _ => &steps[..],
    };
    let (last, before) = steps.split_last()?;
    let any = last.kind == AstKind::Step && matches!(last.axis, Axis::Child | Axis::Descendant) && last.test.as_ref().is_some_and(|t| t.kind == NodeTestKind::AnyKind);
    if !any || !before.iter().all(|s| element_step(s)) {
        return None;
    }
    let fine = steps.iter().all(|s| s.children.iter().all(|p| p.children.first().is_some_and(|e| filter_predicate(e) && within(e, Reach::Spine, false))));
    let every = steps.iter().all(|s| s.children.is_empty()) && (before.is_empty() && last.axis == Axis::Descendant || before.len() == 1 && before[0].axis == Axis::DescendantOrSelf && last.axis == Axis::Child);
    fine.then(|| Target { text: text.to_owned(), local: None, leaf: None, spines: Some(if every { Spines::Every } else { Spines::Nodes }) })
}

/// The target of a select whose items are leaves, each known whole once its step is read: a text node, comment or
/// processing instruction anywhere under the document node (//text(), .//comment(), /descendant::processing-instruction(n)),
/// with predicates that filter by what the leaf and its ancestors hold. Evaluated on the leaf's spine (its ancestors
/// with their attributes, and the leaf), the select gives the leaf or nothing.
fn leaf_path(text: &str, ast: &Ast) -> Option<Target> {
    let steps: Vec<&Ast> = match ast.kind {
        AstKind::Step => vec![ast],
        AstKind::Path => ast.children.iter().map(|c| &**c).collect(),
        _ => return None,
    };
    let steps = match steps.split_first() {
        Some((first, rest)) if matches!(first.kind, AstKind::Root | AstKind::ContextItem) => rest,
        _ => &steps[..],
    };
    let last = match steps {
        [all, last] if all.kind == AstKind::Step && all.axis == Axis::DescendantOrSelf && all.children.is_empty() && all.test.as_ref().is_some_and(|t| t.kind == NodeTestKind::AnyKind) && last.axis == Axis::Child => last,
        [last] if last.axis == Axis::Descendant => last,
        _ => return None,
    };
    let leaf = match last.test.as_ref()?.kind {
        NodeTestKind::Text => StreamStep::Text,
        NodeTestKind::Comment => StreamStep::Comment,
        NodeTestKind::Pi => StreamStep::ProcessingInstruction,
        _ => return None,
    };
    let fine = last.kind == AstKind::Step && last.children.iter().all(|p| p.children.first().is_some_and(|e| filter_predicate(e)));
    let every = last.children.is_empty() && last.test.as_ref().is_some_and(|t| t.pi_target.is_empty());
    fine.then(|| Target { text: text.to_owned(), local: None, leaf: Some((leaf, every)), spines: None })
}

/// A path to fold over every node a step of the stream reads (an element at its start, a text node, comment or
/// processing instruction): a union of paths each going down from the document node to one kind of node with no
/// predicate (.//*, .//text(), //node(), descendant::comment()), or one such path that leaf_path does not take.
/// Each node's spine is asked whether the path selects it.
fn nodes_path(text: &str, ast: &Ast) -> Option<Target> {
    fn operands<'a>(ast: &'a Ast, out: &mut Vec<&'a Ast>) {
        match ast.kind {
            AstKind::Union => ast.children.iter().for_each(|c| operands(c, out)),
            AstKind::Sequence if ast.children.len() == 1 => operands(&ast.children[0], out),
            _ => out.push(ast),
        }
    }
    let crawls = |op: &Ast| {
        let steps: Vec<&Ast> = match op.kind {
            AstKind::Step => vec![op],
            AstKind::Path => op.children.iter().map(|c| &**c).collect(),
            _ => return false,
        };
        let steps = match steps.split_first() {
            Some((first, rest)) if matches!(first.kind, AstKind::Root | AstKind::ContextItem) => rest,
            _ => &steps[..],
        };
        let last = match steps {
            [all, last] if all.kind == AstKind::Step && all.axis == Axis::DescendantOrSelf && all.children.is_empty() && all.test.as_ref().is_some_and(|t| t.kind == NodeTestKind::AnyKind) && last.axis == Axis::Child => last,
            [last] if last.axis == Axis::Descendant => last,
            _ => return false,
        };
        last.kind == AstKind::Step && last.children.is_empty() && last.test.as_ref().is_some_and(|t| matches!(t.kind, NodeTestKind::Name | NodeTestKind::Wildcard | NodeTestKind::AnyKind | NodeTestKind::Text | NodeTestKind::Comment | NodeTestKind::Pi))
    };
    let mut all = Vec::new();
    operands(ast, &mut all);
    all.iter().all(|op| crawls(op)).then(|| Target { text: text.to_owned(), local: None, leaf: Some((StreamStep::StartElement, false)), spines: None })
}

/// Whether ast gives nodes alone: a step, a path ending in a step, or a union.
fn selects_nodes(ast: &Ast) -> bool {
    match ast.kind {
        AstKind::Step | AstKind::Union => true,
        AstKind::Path => ast.children.last().is_some_and(|s| s.kind == AstKind::Step),
        AstKind::Sequence if ast.children.len() == 1 => selects_nodes(&ast.children[0]),
        _ => false,
    }
}

/// A select P instance of T (ast its tree): P's text, T's item type's text and its occurrence.
fn instance_parts(select: &str, ast: &Ast) -> Option<(String, String, Occurs)> {
    if ast.kind != AstKind::InstanceOf || ast.children.len() != 1 {
        return None;
    }
    let at = select.rfind("instance")?;
    let rest = select[at + "instance".len()..].trim_start_matches(xmlchars::is_whitespace);
    let ty = rest.strip_prefix("of")?.trim_matches(xmlchars::is_whitespace);
    let (item, occurs) = match ty.as_bytes().last()? {
        b'?' => (&ty[..ty.len() - 1], Occurs::Optional),
        b'*' => (&ty[..ty.len() - 1], Occurs::Any),
        b'+' => (&ty[..ty.len() - 1], Occurs::More),
        _ => (ty, Occurs::One),
    };
    let item = item.trim_matches(xmlchars::is_whitespace);
    // The item type and the operand must each read alone as they did in the whole select.
    if item.is_empty() || item.contains("instance") || parse_xpath(&format!(". instance of {item}")).is_err() {
        return None;
    }
    let path = select[..at].to_owned();
    parse_xpath(&path).ok()?;
    Some((path, item.to_owned(), occurs))
}

/// Whether an attribute's value is a yes (a tunnel parameter's).
fn yes(value: &str) -> bool {
    matches!(value.trim(), "yes" | "true" | "1")
}

/// The path a ranged select counts the items of: Q of data(Q), else the expression itself.
fn atomized_path(ast: &Ast) -> &Ast {
    match ast.kind {
        AstKind::FunctionCall if standard(ast) && matches!(ast.name.prefix.as_str(), "" | "fn") && ast.name.local == "data" && ast.children.len() == 1 => &ast.children[0],
        _ => ast,
    }
}

/// The Ranged select is, if it is one (text is its source, ast its tree).
fn ranged(text: &str, ast: &Ast) -> Option<Ranged> {
    let (path, end, closing, first, last) = match ast.kind {
        AstKind::FunctionCall if standard(ast) && matches!(ast.name.prefix.as_str(), "" | "fn") => match (ast.name.local.as_str(), ast.children.len()) {
            ("head", 1) => (&ast.children[0], text.len(), ')', 1, Some(1)),
            ("subsequence", 2 | 3) => {
                let start = integer(&ast.children[1]).filter(|&s| s >= 1)?;
                let last = match ast.children.get(2) {
                    Some(n) => Some(start.checked_add(integer(n).filter(|&n| n >= 1)? - 1)?),
                    None => None,
                };
                (&ast.children[0], offset(text, &ast.children[1])?, ',', start, last)
            }
            _ => return None,
        },
        AstKind::Postfix if ast.children.len() == 2 && ast.children[0].parenthesized && ast.children[1].kind == AstKind::Predicate => {
            let (first, last) = positions(ast.children[1].children.first()?)?;
            (&ast.children[0], offset(text, &ast.children[1])?, ')', first, last)
        }
        _ => return None,
    };
    if first < 1 || last.is_some_and(|l| l < first) {
        return None;
    }
    let before = text.get(offset(text, path)?..end)?.trim_end();
    let inner = before.strip_suffix(closing)?.trim_end();
    // The text kept must be the path itself (no comment or other text between it and what closes it), with data()
    // around it where the select has it.
    let path: &Ast = path;
    let core = atomized_path(path);
    let atomized = !std::ptr::eq(core, path);
    let same = |a: &Ast| folding_path(a).map(|t| (t.text, t.local));
    let parsed = parse_xpath(inner).ok()?;
    let parsed_core = atomized_path(&parsed);
    if atomized == std::ptr::eq(parsed_core, &*parsed) || same(core).is_none() || same(parsed_core) != same(core) {
        return None;
    }
    Some(Ranged { text: inner.to_owned(), target: folding_path(core), first, last, per_parent: None })
}

/// The byte offset in text of ast's first token (its line and column, counting code points from 1).
fn offset(text: &str, ast: &Ast) -> Option<usize> {
    let (mut line, mut column) = (1, 1);
    for (i, ch) in text.char_indices() {
        if (line, column) == (ast.line, ast.column) {
            return Some(i);
        }
        if ch == '\n' {
            (line, column) = (line + 1, 1);
        } else {
            column += 1;
        }
    }
    None
}

impl Compiler {
    /// The Matcher of a target's path (Target::text) written at at.
    fn matcher(&mut self, at: u32, text: &str) -> Option<Matcher> {
        let expr = self.xpath(at, text).ok()?;
        Some(Matcher { expr, names: self.element_names(at, text) })
    }

    /// A path from the document node of element steps with names (or "//") and no predicates, as its axes and
    /// names resolved at at; None for any other.
    fn element_names(&self, at: u32, text: &str) -> Option<Vec<(Axis, Option<NameMatcher>)>> {
        let ast = parse_xpath(text).ok()?;
        if ast.kind != AstKind::Path || ast.children.first()?.kind != AstKind::Root {
            return None;
        }
        let sc = self.static_context(at).ok()?;
        let mut out = Vec::new();
        for step in &ast.children[1..] {
            if !element_step(step) || !step.children.is_empty() {
                return None;
            }
            let name = match step.axis {
                Axis::DescendantOrSelf => None,
                _ => {
                    let test = resolve_node_test(step.test.as_ref()?, &sc, true, Place::default()).ok()?;
                    if test.kind != NodeTestCKind::Principal {
                        return None;
                    }
                    Some(test.name)
                }
            };
            out.push((step.axis, name));
        }
        (!out.is_empty()).then_some(out)
    }

    /// The StreamEach e's content (an xsl:source-document's) is, if it is one.
    pub(super) fn stream_each(&mut self, e: u32) -> Option<StreamEach> {
        let content: Vec<u32> = self.children(e).into_iter().filter(|&c| !self.blank(c)).collect();
        let (at, (target, ranged)) = self.shell_content(&content, true, &|s, c| s.each_hole_ranged(c, false).map(|t| (c, t)), None)?;
        let matcher = self.matcher(at, &target.text)?;
        let (range, per_parent) = match ranged {
            Some(r) => (Some((self.xpath(at, &r.text).ok()?, r.first, r.last)), r.per_parent),
            None => (None, None),
        };
        Some(StreamEach { matcher, locals: target.local.map(|l| vec![l]), applies: self.applies_under(at), range, per_parent, leaf: target.leaf, spines: target.spines })
    }

    /// The path an xsl:for-each, xsl:iterate or xsl:for-each-group c streams, if it may be the hole. An
    /// xsl:iterate's parameters are evaluated at the document node and must not look at it; they carry values from
    /// one item to the next, so each declares an atomic type or is only given copies (grounded_params: no node of
    /// one cut is carried to another);
    /// xsl:on-completion has no focus. An xsl:for-each-group groups adjacent items, or starting or ending with a
    /// motionless pattern (decided on a cut as on the document); its group-adjacent key stays within the item; a group
    /// holds items of several cuts, so nothing in its content goes up from a node (each cut has its own copies of
    /// the ancestors).
    ///
    /// In an xsl:fork (in_fork), an xsl:for-each-group may also group by a key that stays within the item, and sort
    /// its groups: its population is then held, an item's cut each, and grouped once the stream has ended.
    fn each_hole(&self, c: u32, in_fork: bool) -> Option<Target> {
        self.each_hole_ranged(c, in_fork).filter(|(t, r)| r.is_none() && t.leaf.is_none() && t.spines.is_none()).map(|(t, _)| t)
    }

    /// Compiler::each_hole, and outside an xsl:fork, for an xsl:for-each or xsl:iterate, a select that is Ranged.
    fn each_hole_ranged(&self, c: u32, in_fork: bool) -> Option<(Target, Option<Ranged>)> {
        let (iterate, group) = match self.name(c) {
            (XSLT_NAMESPACE, "for-each") => (false, false),
            (XSLT_NAMESPACE, "iterate") => (true, false),
            (XSLT_NAMESPACE, "for-each-group") => (false, true),
            _ => return None,
        };
        if group {
            let by = self.attribute(c, "group-by").filter(|_| in_fork);
            let fine = match (self.attribute(c, "group-adjacent").or(by), self.attribute(c, "group-starting-with"), self.attribute(c, "group-ending-with")) {
                (Some(key), None, None) => parse_xpath(key).is_ok_and(|ast| within(&ast, Reach::Snapshot, false)),
                (None, Some(pattern), None) | (None, None, Some(pattern)) => motionless_pattern(pattern),
                _ => false,
            };
            if !fine || self.group_climbs(c) {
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
        let select = self.attribute(c, "select")?;
        let ast = parse_xpath(select).ok()?;
        let (target, ranged) = match folding_path(&ast).or_else(|| outermost_path(&ast)).or_else(|| leaf_path(select, &ast).filter(|_| !in_fork)).or_else(|| node_path(select, &ast).filter(|_| !in_fork && !group)) {
            Some(t) => (t, None),
            None if !in_fork && !group => {
                let mut r = ranged(select, &ast).or_else(|| parent_ranged(&ast))?;
                (r.target.take()?, Some(r))
            }
            None => return None,
        };
        let mut found = Vec::new();
        let grounded = if iterate { self.grounded_params(c) } else { Vec::new() };
        for child in self.children(c) {
            if self.doc.kind_of(child) == NodeKind::Element && self.name(child) == (XSLT_NAMESPACE, "sort") && !(group && in_fork) {
                return None;
            }
            if iterate && self.doc.kind_of(child) == NodeKind::Element {
                match self.name(child) {
                    (XSLT_NAMESPACE, "param") => {
                        if !(self.node_within(child, Reach::Spine) && (self.attribute(child, "as").is_some_and(atomic_type) || grounded.contains(&child))) {
                            return None;
                        }
                        continue;
                    }
                    (XSLT_NAMESPACE, "on-completion") => {
                        // Without a focus: what it reads of the document is an error both ways.
                        let fine = self.attribute(child, "select").is_none_or(|v| parse_xpath(v).is_ok_and(|ast| within(&ast, Reach::Snapshot, false)))
                            && !self.applies_under(child)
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
        if !found.is_empty() {
            return None;
        }
        // Content that looks no further than the item's spine (its name, attributes and ancestors') is given the
        // spine alone: the element is not cut, and the elements under it are read as they come.
        // Any node (node_path) is given its spine alone, or not taken.
        let mut target = target;
        let spines = if target.spines.is_some() { target.spines } else if ranged.is_none() && !group && !in_fork { spine_path(&ast) } else { None };
        if let Some(spines) = spines {
            let within = !self.applies_under(c)
                && self.children(c).into_iter().all(|x| {
                    (iterate && self.doc.kind_of(x) == NodeKind::Element && matches!(self.name(x), (XSLT_NAMESPACE, "param" | "on-completion"))) || self.element_spine_node(x)
                });
            if within {
                target.spines = Some(spines);
            } else if matches!(spines, Spines::Nodes | Spines::Every) {
                return None;
            }
        }
        Some((target, ranged))
    }

    /// The parameters of an xsl:iterate c whose values hold no node of the streamed document, whatever their type:
    /// each value it is given (its default, and every xsl:with-param of an xsl:next-iteration in c) is grounded
    /// (grounded_expr), as is every local variable such a value refers to. A node such a parameter carries from one
    /// item to the next is a copy, the same on an item's cut as on the document.
    fn grounded_params(&self, c: u32) -> Vec<u32> {
        let mut decls: Vec<Grounding> = Vec::new();
        let mut passed: Passed = Vec::new();
        let mut scope: Scope = Vec::new();
        for child in self.children(c) {
            if self.doc.kind_of(child) != NodeKind::Element {
                continue;
            }
            if self.name(child) == (XSLT_NAMESPACE, "param") {
                let Some(name) = self.attribute(child, "name").filter(|n| !n.contains(':')).map(str::to_owned) else {
                    continue;
                };
                decls.push(Grounding { element: child, param: true, scope: scope.clone() });
                scope.push((name, decls.len() - 1));
            } else if self.name(child) != (XSLT_NAMESPACE, "on-completion") {
                self.ground_walk(child, &mut scope, &mut decls, &mut passed);
            }
        }
        let mut fine = vec![true; decls.len()];
        loop {
            let mut changed = false;
            for i in 0..decls.len() {
                if !fine[i] {
                    continue;
                }
                let d = &decls[i];
                let mut ok = self.grounded_value(d.element, &d.scope, &fine);
                if ok && d.param {
                    let name = self.attribute(d.element, "name").unwrap_or_default();
                    ok = passed.iter().filter(|(n, _, _)| n == name).all(|(_, w, scope)| self.grounded_value(*w, scope, &fine));
                }
                if !ok {
                    fine[i] = false;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        // A parameter passed under a prefixed name is not known.
        if passed.iter().any(|(n, _, _)| n.contains(':')) {
            return Vec::new();
        }
        decls.iter().zip(fine).filter(|(d, f)| d.param && *f).map(|(d, _)| d.element).collect()
    }

    /// Under grounded_params: e and what follows it see scope; an xsl:variable joins it for its following siblings,
    /// the xsl:with-param of an xsl:next-iteration are noted. A nested xsl:iterate is left alone.
    fn ground_walk(&self, e: u32, scope: &mut Scope, decls: &mut Vec<Grounding>, passed: &mut Passed) {
        match self.name(e) {
            (XSLT_NAMESPACE, "iterate") => {}
            (XSLT_NAMESPACE, "variable") => {
                if let Some(name) = self.attribute(e, "name") {
                    decls.push(Grounding { element: e, param: false, scope: scope.clone() });
                    scope.push((name.to_owned(), decls.len() - 1));
                }
            }
            (XSLT_NAMESPACE, "next-iteration") => {
                for w in self.children(e) {
                    if self.doc.kind_of(w) == NodeKind::Element && self.name(w) == (XSLT_NAMESPACE, "with-param") {
                        passed.push((self.attribute(w, "name").unwrap_or_default().to_owned(), w, scope.clone()));
                    }
                }
            }
            _ => {
                let mut inner = scope.clone();
                for x in self.children(e) {
                    if self.doc.kind_of(x) == NodeKind::Element {
                        self.ground_walk(x, &mut inner, decls, passed);
                    }
                }
            }
        }
    }

    /// Whether the value an xsl:param, xsl:variable or xsl:with-param e gives holds no node of the streamed
    /// document: it is atomic by its type, or its select is grounded_expr, or it has no select and either no content
    /// (the empty sequence, or a string) or no type (its content builds a new tree).
    fn grounded_value(&self, e: u32, scope: &[(String, usize)], fine: &[bool]) -> bool {
        let declared = self.attribute(e, "as");
        if declared.is_some_and(atomic_type) {
            return true;
        }
        match self.attribute(e, "select") {
            Some(select) => self.children(e).into_iter().all(|x| self.blank(x)) && parse_xpath(select).is_ok_and(|ast| grounded_expr(&ast, scope, fine)),
            None => declared.is_none() || self.children(e).into_iter().all(|x| self.blank(x)),
        }
    }

    /// Whether an xsl:with-param x inside an xsl:source-document gives no node of the streamed document
    /// (grounded_value), its variable references taken as grounded when they name a variable or parameter declared
    /// outside every xsl:source-document around x: the document is opened inside, so none of those holds its nodes.
    fn grounded_param(&self, x: u32) -> bool {
        let Some(inside) = self.declared_inside(x) else {
            return self.grounded_value(x, &[], &[]);
        };
        let mut outside: Vec<(String, usize)> = Vec::new();
        if let Some(ast) = self.attribute(x, "select").and_then(|v| parse_xpath(v).ok()) {
            var_names(&ast, &mut |name| {
                if !inside.iter().any(|n| n == name) && !outside.iter().any(|(n, _)| n == name) {
                    outside.push((name.to_owned(), 0));
                }
            });
        }
        self.grounded_value(x, &outside, &[true])
    }

    /// The names of the xsl:variable and xsl:param elements in scope at e that are declared inside an
    /// xsl:source-document around e (preceding siblings of e or of its ancestors, below such an element); None when
    /// no xsl:source-document is around e.
    fn declared_inside(&self, e: u32) -> Option<Vec<String>> {
        let opened = |mut p: u32| {
            while p != Document::NONE && self.doc.kind_of(p) == NodeKind::Element {
                if self.name(p) == (XSLT_NAMESPACE, "source-document") {
                    return true;
                }
                p = self.doc.parent_of(p);
            }
            false
        };
        let mut names = Vec::new();
        let mut n = e;
        let mut any = false;
        loop {
            let p = self.doc.parent_of(n);
            if p == Document::NONE || self.doc.kind_of(p) != NodeKind::Element || !opened(p) {
                break;
            }
            any = true;
            for y in self.children(p) {
                if y == n {
                    break;
                }
                if self.doc.kind_of(y) == NodeKind::Element && matches!(self.name(y), (XSLT_NAMESPACE, "variable" | "param")) {
                    names.push(self.attribute(y, "name").unwrap_or("").trim_matches(xmlchars::is_whitespace).to_owned());
                }
            }
            n = p;
        }
        any.then_some(names)
    }

    /// Whether an xsl:apply-templates c in a StreamEach's content gives the same on an item's cut as on the
    /// document: its select stays within the item, it has no sort and only grounded parameters (applied_params),
    /// and its mode is named (not #current). The templates it may apply are checked when the document is read
    /// (Transformer::each_streams).
    fn each_applies(&self, c: u32) -> bool {
        self.attribute(c, "mode").is_none_or(|m| m.trim_matches(xmlchars::is_whitespace) != "#current")
            && self.attribute(c, "select").is_none_or(|v| parse_xpath(v).is_ok_and(|ast| within(&ast, Reach::Snapshot, false)))
            && self.applied_params(c, Focus::Each, &mut Vec::new())
    }

    /// Whether what is under an xsl:apply-templates c is only xsl:with-param whose values hold no node of the
    /// streamed document (grounded_value: a template given one cannot look from it beyond what it is applied to),
    /// each evaluated the same on the projection with this focus.
    fn applied_params(&self, c: u32, focus: Focus, found: &mut Vec<(u32, Target)>) -> bool {
        self.children(c).into_iter().all(|x| {
            if self.doc.kind_of(x) != NodeKind::Element {
                return self.blank(x);
            }
            if self.name(x) != (XSLT_NAMESPACE, "with-param") || !self.grounded_param(x) {
                return false;
            }
            self.attribute(x, "select").is_none_or(|v| parse_xpath(v).is_ok_and(|ast| self.projected(&ast, focus, x, found))) && self.children(x).into_iter().all(|y| self.projected_node(y, focus, found, None))
        })
    }

    /// Whether what is under an xsl:apply-templates c that a streamed xsl:source-document's shell holds is only
    /// xsl:with-param whose values hold no node of the streamed document (grounded_value) and look no further than
    /// the document node. The tunnel parameters reach every template the streamed mode applies; one passed by name
    /// reaches the templates applied to what c applies to, and through the built-in rules to their children
    /// (Ctx::passing).
    pub(super) fn document_params(&self, c: u32) -> bool {
        self.children(c).into_iter().all(|x| {
            if self.doc.kind_of(x) != NodeKind::Element {
                return self.blank(x);
            }
            self.name(x) == (XSLT_NAMESPACE, "with-param")
                && self.grounded_param(x)
                && self.node_within(x, Reach::Spine)
        })
    }

    /// Whether an element under c is an xsl:apply-templates.
    fn applies_under(&self, c: u32) -> bool {
        self.children(c).into_iter().any(|x| self.doc.kind_of(x) == NodeKind::Element && (self.name(x) == (XSLT_NAMESPACE, "apply-templates") || self.applies_under(x)))
    }

    /// Whether an expression anywhere under c (its descendants' attributes and text, not c's own) has an upward step;
    /// one that cannot be read counts as one.
    fn climbs_under(&self, c: u32) -> bool {
        self.climbs_under_at(c, false)
    }

    /// climbs_under for a group's content (item: its focus is the group's first item, from one cut): there, an
    /// xsl:for-each, xsl:for-each-group or xsl:iterate may go up to that item's ancestors (upward), whose content
    /// is then checked as climbs_under checks it. The focus stays the group's item under a literal result element,
    /// xsl:element, xsl:if, xsl:choose and an xsl:copy with no select.
    fn group_climbs(&self, c: u32) -> bool {
        self.climbs_under_at(c, true)
    }

    fn climbs_under_at(&self, c: u32, item: bool) -> bool {
        self.children(c).into_iter().any(|x| match self.doc.kind_of(x) {
            NodeKind::Text => {
                let text = self.doc.text_of(x);
                text.contains(['{', '}']) && self.expands_text(c) && !avt_parts(text, &mut |ast| !self.climbs(ast, c))
            }
            NodeKind::Element => {
                let xslt = self.name(x).0 == XSLT_NAMESPACE;
                if xslt && self.name(x).1 == "call-template" && !self.called_template(x).is_some_and(|t| t.1) {
                    return true;
                }
                let up = item && xslt && matches!(self.name(x).1, "for-each" | "for-each-group" | "iterate") && self.attribute(x, "select").and_then(|v| parse_xpath(v).ok()).is_some_and(|ast| upward(&ast));
                let keeps = item && (!xslt || matches!(self.name(x).1, "element" | "if" | "choose" | "when" | "otherwise") || (self.name(x).1 == "copy" && self.attribute(x, "select").is_none()));
                let names = self.doc.names();
                let first = self.doc.first_attribute_of(x);
                let attributes = (first..first + self.doc.attribute_count_of(x)).any(|a| {
                    let name = self.doc.attribute_name(a);
                    let value = self.doc.attribute_value(a);
                    let (a_uri, a_local) = (names.uri(name.fp), names.local(name.fp));
                    if a_local == "use-attribute-sets" && ((xslt && a_uri.is_empty()) || (!xslt && a_uri == XSLT_NAMESPACE)) {
                        !self.sets_stream(x, value, true)
                    } else if up && a_uri.is_empty() && a_local == "select" {
                        false
                    } else if xslt && a_uri.is_empty() && matches!(a_local, "select" | "test") {
                        parse_xpath(value).is_ok_and(|ast| self.climbs(&ast, x)) || parse_xpath(value).is_err()
                    } else {
                        !avt_parts(value, &mut |ast| !self.climbs(ast, x))
                    }
                });
                attributes || self.climbs_under_at(x, keeps)
            }
            _ => false,
        })
    }
}

/// What streamed content may call and use beside the standard functions and its own instructions: the stylesheet
/// functions, named templates and attribute sets whose declarations look no further than a cut from what they are
/// given or the focus they are called with (each
/// declaration's content as projected_node takes it at an item, calling and using only these, and with no union,
/// intersect, except or node comparison, which could meet the nodes of another tree; a set's, which is evaluated
/// with the focus it is used at, with no last() either), and of these the ones without
/// an upward step (in themselves or in what they call or use), which a group's content may call (each_hole).
#[derive(Clone)]
pub(crate) struct StreamCalls {
    /// By function in scope: namespace URI, local name, arity, whether it streams and whether it is without an
    /// upward step.
    functions: Vec<(String, String, usize, bool, bool)>,
    /// By function, as functions: when it is a Spine one (stream_modes::Called), whether its value may be a node
    /// and which parameters take nodes.
    spines: Vec<Option<(bool, u64)>>,
    /// By attribute set (its place in Compiler::set_names): whether it streams and whether it is without an upward
    /// step.
    sets: Vec<(bool, bool)>,
    /// By named template (its index): whether it streams and whether it is without an upward step.
    templates: Vec<(usize, bool, bool)>,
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
        let template_decls = self.template_decls.clone();
        let mut calls = StreamCalls {
            functions: functions.iter().map(|(name, arity, _, _)| (name.uri.clone(), name.local.clone(), *arity, true, true)).collect(),
            spines: vec![None; functions.len()],
            sets: self.set_names.iter().map(|_| (true, true)).collect(),
            templates: template_decls.iter().map(|&(index, _, _)| (index, true, true)).collect(),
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
                for (i, &(_, module, e)) in template_decls.iter().enumerate() {
                    let held = if flat { calls.templates[i].2 } else { calls.templates[i].1 };
                    if !held {
                        continue;
                    }
                    self.enter(module);
                    let fine = if flat { !self.climbs_under(e) } else { self.template_streams(e) };
                    if !fine {
                        if !flat {
                            calls.templates[i].1 = false;
                        }
                        calls.templates[i].2 = false;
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
                            && !self.applies_under(e)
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
        // The Spine ones: assuming every function of that shape is one, those whose body is not are taken out until
        // the rest all are.
        let mut shapes = Vec::new();
        for &(_, _, module, e) in &functions {
            self.enter(module);
            let shape = self.spine_shape(e);
            shapes.push(shape);
        }
        for (i, shape) in shapes.iter().enumerate() {
            calls.spines[i] = shape.as_ref().map(|(node, params, _, _, _)| (*node, *params));
        }
        loop {
            self.stream_calls = Some(calls.clone());
            let mut changed = false;
            for (i, &(_, _, module, _)) in functions.iter().enumerate() {
                let Some((node, _, names, select, at)) = &shapes[i] else { continue };
                if calls.spines[i].is_none() {
                    continue;
                }
                self.enter(module);
                let kind = |ast: &Ast| {
                    if ast.kind == AstKind::VarRef {
                        let uri = if ast.name.braced {
                            Some(ast.name.uri.clone())
                        } else if ast.name.prefix.is_empty() {
                            Some(String::new())
                        } else {
                            self.bindings(*at).into_iter().find(|(p, _)| *p == ast.name.prefix).map(|b| b.1)
                        };
                        return if uri.is_some_and(|u| names.iter().any(|n| n.uri == u && n.local == ast.name.local)) { Called::SpineParam } else { Called::No };
                    }
                    self.call_kind(ast, *at)
                };
                if !within_calling(select, Reach::Spine, *node, &kind) {
                    calls.spines[i] = None;
                    changed = true;
                }
            }
            if !changed {
                break;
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
    /// content is as projected_node takes it at an item, with no comparison of nodes and no xsl:apply-templates.
    fn function_streams(&self, e: u32) -> bool {
        !self.compares_nodes_under(e)
            && !self.applies_under(e)
            && self.children(e).into_iter().all(|c| {
                if self.doc.kind_of(c) == NodeKind::Element && self.name(c) == (XSLT_NAMESPACE, "param") {
                    self.attribute(c, "select").is_none() && self.children(c).into_iter().all(|x| self.blank(x))
                } else {
                    self.projected_node(c, Focus::Item, &mut Vec::new(), None)
                }
            })
    }

    /// An xsl:function e of the shape a Spine one has (StreamCalls): parameters with no default, then one
    /// xsl:sequence whose select binds no variable (no parameter is hidden) and compares no nodes. Gives whether its
    /// value may be a node, which parameters may be nodes (by bit) and their names, the select and its element.
    #[allow(clippy::type_complexity)]
    fn spine_shape(&self, e: u32) -> Option<(bool, u64, Vec<QNameValue>, Ast, u32)> {
        if self.compares_nodes_under(e) {
            return None;
        }
        let node = |at: u32| !self.attribute(at, "as").is_some_and(atomic_type);
        let mut params = 0u64;
        let mut names = Vec::new();
        let mut body = None;
        for (i, c) in self.children(e).into_iter().filter(|&c| !self.blank(c)).enumerate() {
            if self.doc.kind_of(c) != NodeKind::Element || body.is_some() || !self.children(c).into_iter().all(|x| self.blank(x)) {
                return None;
            }
            match self.name(c) {
                (XSLT_NAMESPACE, "param") if self.attribute(c, "select").is_none() => {
                    if node(c) {
                        if i >= 64 {
                            return None;
                        }
                        params |= 1 << i;
                        names.push(self.qname(c, self.attribute(c, "name")?).ok()?);
                    }
                }
                (XSLT_NAMESPACE, "sequence") => {
                    let select = parse_xpath(self.attribute(c, "select")?).ok()?;
                    if binds(&select) {
                        return None;
                    }
                    body = Some((select, c));
                }
                _ => return None,
            }
        }
        let (select, at) = body?;
        Some((node(e), params, names, *select, at))
    }

    /// Whether a named template's declaration e streams (StreamCalls): its parameters have no default and are not
    /// tunnel parameters, and its content is as projected_node takes it at an item, with no comparison of nodes, no
    /// xsl:apply-templates and no last() (the caller's).
    fn template_streams(&self, e: u32) -> bool {
        !self.compares_nodes_under(e)
            && !self.applies_under(e)
            && self.children(e).into_iter().all(|c| {
                if self.doc.kind_of(c) == NodeKind::Element && self.name(c).0 == XSLT_NAMESPACE {
                    match self.name(c).1 {
                        "param" => return self.attribute(c, "select").is_none() && !self.attribute(c, "tunnel").is_some_and(yes) && self.children(c).into_iter().all(|x| self.blank(x)),
                        "context-item" => return true,
                        _ => {}
                    }
                }
                self.projected_node(c, Focus::Item, &mut Vec::new(), None) && !self.may_ask_for_last(c)
            })
    }

    /// The named template an xsl:call-template c calls, when StreamCalls has it: whether it streams and whether it is
    /// without an upward step.
    pub(super) fn called_template(&self, c: u32) -> Option<(bool, bool)> {
        let calls = self.stream_calls.as_ref()?;
        let name = self.qname(c, self.attribute(c, "name")?).ok()?;
        let index = self.template_names.iter().find(|(n, _)| same_name(n, &name))?.1;
        calls.templates.iter().find(|t| t.0 == index).map(|t| (t.1, t.2))
    }

    /// Whether an xsl:call-template c, at a streamed item (focus), gives the same on the projection: the template
    /// streams (StreamCalls), and each parameter it passes is not a tunnel parameter and is as projected_node takes it.
    fn projected_call(&self, c: u32, focus: Focus, found: &mut Vec<(u32, Target)>) -> bool {
        if focus == Focus::Document || !self.called_template(c).is_some_and(|t| t.0) {
            return false;
        }
        self.children(c).into_iter().all(|x| {
            if self.doc.kind_of(x) != NodeKind::Element {
                return self.blank(x);
            }
            if self.name(x) != (XSLT_NAMESPACE, "with-param") || self.attribute(x, "tunnel").is_some_and(yes) {
                return false;
            }
            let select = self.attribute(x, "select");
            select.is_none_or(|v| parse_xpath(v).is_ok_and(|ast| self.projected(&ast, focus, x, found))) && self.children(x).into_iter().all(|y| self.projected_node(y, focus, found, None))
        })
    }

    /// What a call (or named reference) of a stylesheet function written at e is to within_calling, by StreamCalls.
    pub(super) fn call_kind(&self, call: &Ast, e: u32) -> Called {
        let (Some(calls), Some(i)) = (&self.stream_calls, self.function_index(call, e)) else {
            return Called::No;
        };
        match (calls.functions[i].3, calls.spines[i]) {
            (true, Some((node, params))) => Called::Both { node, params },
            (true, None) => Called::Cut,
            (false, Some((node, params))) => Called::Spine { node, params },
            (false, None) => Called::No,
        }
    }

    /// The function a call written at e is of, when StreamCalls has it as streaming.
    pub(super) fn called(&self, call: &Ast, e: u32) -> Option<&(String, String, usize, bool, bool)> {
        let calls = self.stream_calls.as_ref()?;
        self.function_index(call, e).map(|i| &calls.functions[i]).filter(|f| f.3)
    }

    /// Where in StreamCalls the function a call (or named reference) written at e is of.
    fn function_index(&self, call: &Ast, e: u32) -> Option<usize> {
        if !matches!(call.kind, AstKind::FunctionCall | AstKind::NamedFunctionRef) {
            return None;
        }
        let calls = self.stream_calls.as_ref()?;
        let uri = if call.name.braced {
            call.name.uri.clone()
        } else if call.name.prefix.is_empty() {
            return None;
        } else {
            self.bindings(e).into_iter().find(|(p, _)| *p == call.name.prefix)?.1
        };
        // A reference's arity is written after its "#".
        let arity = if call.kind == AstKind::NamedFunctionRef { call.text.parse().ok()? } else { call.children.len() };
        calls.functions.iter().position(|f| f.0 == uri && f.1 == call.name.local && f.2 == arity)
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
        if matches!(ast.kind, AstKind::FunctionCall | AstKind::NamedFunctionRef) && !standard(ast) && !self.called(ast, e).is_some_and(|f| f.4) {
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
                text.contains(['{', '}']) && self.expands_text(e) && !avt_parts(text, &mut |ast| !compares(ast))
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

/// Whether a sequence type, as written, is of items holding no node: an xs: type name, or a map whose keys and
/// values are of such types, or an array whose members are, with an occurrence indicator perhaps.
fn atomic_type(text: &str) -> bool {
    let t = text.trim_matches(xmlchars::is_whitespace);
    let t = t.strip_suffix(['?', '*', '+']).unwrap_or(t).trim_end_matches(xmlchars::is_whitespace);
    if let Some(inner) = t.strip_prefix("map(").and_then(|r| r.strip_suffix(')')) {
        // The comma between the key type and the value type: the first outside parentheses.
        let mut depth = 0usize;
        let comma = inner.char_indices().find(|&(_, ch)| {
            match ch {
                '(' => depth += 1,
                ')' => depth = depth.saturating_sub(1),
                _ => {}
            }
            ch == ',' && depth == 0
        });
        return comma.is_some_and(|(i, _)| atomic_type(&inner[..i]) && atomic_type(&inner[i + 1..]));
    }
    if let Some(inner) = t.strip_prefix("array(").and_then(|r| r.strip_suffix(')')) {
        return atomic_type(inner);
    }
    t.strip_prefix("xs:").is_some_and(|n| ATOMIC.contains(&n))
}

/// The declarations in scope under Compiler::grounded_params: each name and its Grounding's index.
type Scope = Vec<(String, usize)>;

/// The xsl:with-param of xsl:next-iteration under Compiler::grounded_params: the name, the element and its Scope.
type Passed = Vec<(String, u32, Scope)>;

/// A variable or parameter under Compiler::grounded_params, and the declarations in scope where its value is given.
struct Grounding {
    element: u32,
    param: bool,
    scope: Scope,
}

/// Whether ast gives no node of the streamed document: copies (copy-of), atomic values (literals, arithmetic,
/// comparisons), variables in scope that are grounded (fine, by the last declaration of the name), and what is
/// selected from or filtered out of such values.
fn grounded_expr(ast: &Ast, scope: &[(String, usize)], fine: &[bool]) -> bool {
    let all = |children: &[Box<Ast>]| children.iter().all(|c| grounded_expr(c, scope, fine));
    match ast.kind {
        AstKind::Integer | AstKind::Decimal | AstKind::Double | AstKind::String | AstKind::Empty => true,
        AstKind::Or | AstKind::And | AstKind::GeneralCompare | AstKind::ValueCompare | AstKind::NodeCompare | AstKind::Concat | AstKind::Range | AstKind::Additive | AstKind::Multiplicative | AstKind::Unary | AstKind::InstanceOf | AstKind::CastableAs | AstKind::CastAs => true,
        AstKind::VarRef => ast.name.prefix.is_empty() && scope.iter().rev().find(|(n, _)| *n == ast.name.local).is_some_and(|(_, i)| fine[*i]),
        AstKind::FunctionCall => !ast.name.braced && matches!(ast.name.prefix.as_str(), "" | "fn") && ((ast.name.local == "copy-of" && ast.children.len() <= 1) || ATOMIC_FUNCTIONS.contains(&ast.name.local.as_str())),
        AstKind::Sequence | AstKind::Union => all(&ast.children),
        AstKind::IntersectExcept => ast.children.first().is_some_and(|c| grounded_expr(c, scope, fine)),
        AstKind::If => all(&ast.children[1..]),
        AstKind::TreatAs => all(&ast.children),
        AstKind::Postfix => grounded_expr(&ast.children[0], scope, fine) && ast.children[1..].iter().all(|c| c.kind == AstKind::Predicate),
        // Steps from a grounded value stay in its trees.
        AstKind::Path => grounded_expr(&ast.children[0], scope, fine) && ast.children[1..].iter().all(|c| c.kind == AstKind::Step || (c.kind == AstKind::Postfix && c.children[0].kind == AstKind::Step)),
        _ => false,
    }
}

/// Calls f with the name of each variable reference without a prefix in ast.
fn var_names(ast: &Ast, f: &mut dyn FnMut(&str)) {
    if ast.kind == AstKind::VarRef && ast.name.prefix.is_empty() && !ast.name.braced {
        f(&ast.name.local);
    }
    for c in &ast.children {
        var_names(c, f);
    }
}

/// Standard functions whose result is atomic, whatever they are given.
const ATOMIC_FUNCTIONS: &[&str] = &[
    "string", "data", "number", "boolean", "not", "true", "false", "exists", "empty", "count", "sum", "avg", "min", "max", "position", "name", "local-name", "namespace-uri", "node-name", "concat",
    "string-join", "normalize-space", "upper-case", "lower-case", "substring", "substring-before", "substring-after", "string-length", "contains", "starts-with", "ends-with", "translate", "replace", "tokenize",
    "matches", "round", "floor", "ceiling", "abs", "format-number", "format-integer", "compare", "codepoints-to-string", "string-to-codepoints",
];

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
        // After an xsl:break the rest of the document is not read: chapter 2 (streamed validation) lets a streamed
        // transformation stop once it has what it needs, a well-formedness error in the part not read going unreported.
        if !broke && let Some(ending) = iterate.and_then(|it| it.on_completion.as_ref()) {
            (ctx.item, ctx.position, ctx.size) = (None, 0, 0);
            self.ending(ending, ctx, out)?;
        }
        replay(tail, out)
    }

    /// The items a StreamEach's select gives, each given to work with its position as its element is read, until the
    /// stream ends, the range's last item is given or work says to stop (an xsl:break). The rest of the document is
    /// then not read (chapter 2, streamed validation).
    fn streamed_items(&self, cursor: &mut StreamCursor<'_>, select: &Expr, each: &StreamEach, ctx: &mut Ctx<'_>, unreadable: &dyn Fn(String) -> XPathError, work: &mut ItemWork<'_>) -> Result<(), XPathError> {
        let mut position = 0;
        let (select, first, last) = match &each.range {
            Some((path, first, last)) => (path, *first, *last),
            None => (select, 1, None),
        };
        // Positions counted per parent (StreamEach::per_parent): how many elements have started at each depth, so
        // that the count at the parent's depth names the parent; the parent counted for, and its children so far;
        // how many items have been given.
        let mut started: Vec<u64> = Vec::new();
        let (mut parent, mut among, mut given) = (u64::MAX, 0, 0);
        if let Some((leaf, every)) = &each.leaf {
            return self.streamed_leaves(cursor, (!*every).then_some(select), leaf, ctx, unreadable, work);
        }
        if let Some(spines) = each.spines {
            return self.streamed_spines(cursor, select, each, spines, ctx, unreadable, work);
        }
        while let Some(step) = self.stream_step(cursor, ctx, unreadable)? {
            if step != StreamStep::StartElement {
                continue;
            }
            // The element's depth, taken before the cut reads past it.
            let at = cursor.depth();
            if each.per_parent.is_some() {
                if started.len() <= at {
                    started.resize(at + 1, 0);
                }
                started[at] += 1;
            }
            if let Some(locals) = &each.locals
                && !cursor.local_name().is_some_and(|l| locals.iter().any(|x| x == l))
            {
                continue;
            }
            if !self.selects(&each.matcher, cursor, ctx, unreadable)? {
                continue;
            }
            let (window, _) = self.stream_cut_of(cursor, true, ctx, unreadable)?;
            (ctx.item, ctx.position, ctx.size) = (Some(Item::Node(NodeRef::root(&window))), 1, 1);
            if let Some(depth) = each.per_parent {
                let of = started[at - 1];
                if of != parent {
                    (parent, among) = (of, 0);
                }
                for item in self.eval(select, ctx)? {
                    among += 1;
                    if among < first || last.is_some_and(|l| among > l) {
                        continue;
                    }
                    given += 1;
                    // Under the document node or the document element, a parent that does not come again.
                    if !work(self, item, given, ctx)? || (depth <= 2 && last == Some(among)) {
                        return Ok(());
                    }
                }
                continue;
            }
            for item in self.eval(select, ctx)? {
                position += 1;
                if position < first {
                    continue;
                }
                if last.is_some_and(|l| position > l) || !work(self, item, position - first + 1, ctx)? || last == Some(position) {
                    return Ok(());
                }
            }
        }
        Ok(())
    }
}

impl Transformer {
    /// The items of a StreamEach whose items are given as their spines (StreamEach::spines), each given to work with
    /// its position as its step is read: the select (unless every node is, or plain, when the path's names decide) evaluated on the
    /// node's spine selects the node or not. An element is not cut: the nodes under it come next. A text node that
    /// whitespace stripping removes is not there.
    #[allow(clippy::too_many_arguments)]
    fn streamed_spines(&self, cursor: &mut StreamCursor<'_>, select: &Expr, each: &StreamEach, spines: Spines, ctx: &mut Ctx<'_>, unreadable: &dyn Fn(String) -> XPathError, work: &mut ItemWork<'_>) -> Result<(), XPathError> {
        let mut position = 0;
        loop {
            // The last element's spine is let go before the step, so that the cursor can reuse it.
            ctx.item = None;
            let Some(step) = self.stream_step(cursor, ctx, unreadable)? else {
                return Ok(());
            };
            let leaf = matches!(step, StreamStep::Text | StreamStep::Comment | StreamStep::ProcessingInstruction);
            if !(step == StreamStep::StartElement || leaf && matches!(spines, Spines::Nodes | Spines::Every)) {
                continue;
            }
            if let Some(locals) = &each.locals
                && !cursor.local_name().is_some_and(|l| locals.iter().any(|x| x == l))
            {
                continue;
            }
            ctx.dc.tick()?;
            let named = if leaf { None } else { each.matcher.on_names_here(cursor) };
            if named == Some(false) {
                continue;
            }
            let spine = cursor.spine().map_err(|e| unreadable(e.describe()))?;
            let node = if step == StreamStep::Text && cursor.leaf_text().is_some_and(|t| t.chars().all(xmlchars::is_whitespace)) {
                let count = spine.doc.node_count();
                let doc = ctx.dc.filtered(spine.doc.clone());
                if doc.node_count() < count {
                    continue;
                }
                NodeRef::node(&doc, spine.index)
            } else {
                spine
            };
            let selected = if spines == Spines::Every || spines == Spines::Plain && named == Some(true) {
                true
            } else {
                (ctx.item, ctx.position, ctx.size) = (Some(Item::Node(NodeRef::root(&node.doc))), 1, 1);
                self.eval(select, ctx)?.iter().any(|i| matches!(i, Item::Node(n) if Arc::ptr_eq(&n.doc, &node.doc) && n.index == node.index))
            };
            if selected {
                position += 1;
                if !work(self, Item::Node(node.clone()), position, ctx)? {
                    return Ok(());
                }
            }
            ctx.item = None;
            cursor.recycle(node);
        }
    }

    /// The items of a StreamEach whose items are leaves (leaf_path), each given to work with its position as its step
    /// is read: the select (None when it selects every such leaf) evaluated on the leaf's spine gives the leaf or
    /// nothing. A text node that whitespace stripping removes is not there.
    fn streamed_leaves(&self, cursor: &mut StreamCursor<'_>, select: Option<&Expr>, leaf: &StreamStep, ctx: &mut Ctx<'_>, unreadable: &dyn Fn(String) -> XPathError, work: &mut ItemWork<'_>) -> Result<(), XPathError> {
        let mut position = 0;
        loop {
            // The last leaf's spine is let go before the step, so that the cursor can reuse it.
            ctx.item = None;
            let Some(step) = self.stream_step(cursor, ctx, unreadable)? else {
                return Ok(());
            };
            if step != *leaf {
                continue;
            }
            let spine = cursor.spine().map_err(|e| unreadable(e.describe()))?;
            let node = if step == StreamStep::Text && cursor.leaf_text().is_some_and(|t| t.chars().all(xmlchars::is_whitespace)) {
                let count = spine.doc.node_count();
                let doc = ctx.dc.filtered(spine.doc.clone());
                if doc.node_count() < count {
                    continue;
                }
                NodeRef::node(&doc, spine.index)
            } else {
                spine
            };
            let items = match select {
                None => vec![Item::Node(node)],
                Some(select) => {
                    (ctx.item, ctx.position, ctx.size) = (Some(Item::Node(NodeRef::root(&node.doc))), 1, 1);
                    self.eval(select, ctx)?.into_iter().collect()
                }
            };
            let held = match &items[..] {
                [Item::Node(n)] => Some(n.clone()),
                _ => None,
            };
            for item in items {
                position += 1;
                if !work(self, item, position, ctx)? {
                    return Ok(());
                }
            }
            // Done with the leaf: its spine goes back to the cursor for the next one's buffers.
            ctx.item = None;
            if let Some(n) = held {
                cursor.recycle(n);
            }
        }
    }
}

// --- Fork (an xsl:fork's branches run on one reading of the stream) ---

/// A branch of the xsl:fork a StreamFork's content is a shell around, as found before the content is compiled: run
/// as the stream is read (an xsl:for-each, xsl:iterate or xsl:for-each-group each_hole takes, written at, its select
/// that path), its value folded (an xsl:sequence whose select is a FoldSite), or decided by the document node alone.
pub(super) enum BranchPlan {
    Run { at: u32, target: Target },
    Fold(FoldSite),
    Spine,
}

/// Content that is a shell around one xsl:fork whose branches are each an xsl:for-each-group, an xsl:sequence holding
/// one xsl:for-each, xsl:iterate or xsl:for-each-group, as a StreamEach's hole may be (each_hole, in an xsl:fork), an
/// xsl:sequence whose select is a folded call (FoldSite), or one decided by the document node alone; one at least is
/// run. The stream is read once; each element a run branch's matcher or a folded call's matcher selects is cut from
/// it with all under it and its ancestors, and every run branch's select evaluated on the cut (as StreamEach's), its
/// items given to it in document order, and every folded call's path likewise (as Fold's). A for-each-group that
/// groups by key or sorts has its population held: every element cut is kept in one projection too (as a
/// Projection's are), and its select evaluated on that once the stream has ended.
///
/// The branches' results are written in their order: the first branch's as it is made when it is run, the others'
/// held until the branches before them are done (section 16.1: the result is as if the branches were evaluated in
/// turn). The branches not run are evaluated once the stream has ended, the folded ones given their values.
pub(crate) struct StreamFork {
    /// Whether each branch, in its order, is run as the stream is read.
    runs: Vec<bool>,
    /// The run branches' matchers, in their order.
    matchers: Vec<Matcher>,
    locals: Option<Vec<String>>,
    fold: Option<Fold>,
    /// Whether a run branch's content applies templates (Focus::Each).
    applies: bool,
}

impl Compiler {
    /// The branches of the xsl:fork e's content (an xsl:source-document's) is a shell around, if StreamFork may run it.
    pub(super) fn fork_plan(&self, e: u32) -> Option<Vec<BranchPlan>> {
        let content: Vec<u32> = self.children(e).into_iter().filter(|&c| !self.blank(c)).collect();
        self.shell_content(&content, true, &|s, c| s.fork_branches(c), None)
    }

    fn fork_branches(&self, c: u32) -> Option<Vec<BranchPlan>> {
        if self.name(c) != (XSLT_NAMESPACE, "fork") {
            return None;
        }
        let mut plans = Vec::new();
        for x in self.children(c) {
            if self.blank(x) {
                continue;
            }
            if self.doc.kind_of(x) != NodeKind::Element {
                return None;
            }
            match self.name(x) {
                (XSLT_NAMESPACE, "fallback") => {}
                (XSLT_NAMESPACE, "for-each-group") => plans.push(BranchPlan::Run { at: x, target: self.each_hole(x, true)? }),
                (XSLT_NAMESPACE, "sequence") => {
                    let inner: Vec<u32> = self.children(x).into_iter().filter(|&y| !self.blank(y) && !(self.doc.kind_of(y) == NodeKind::Element && self.name(y) == (XSLT_NAMESPACE, "fallback"))).collect();
                    let held = match inner[..] {
                        [one] if self.attribute(x, "select").is_none() && self.doc.kind_of(one) == NodeKind::Element && matches!(self.name(one), (XSLT_NAMESPACE, "for-each" | "iterate" | "for-each-group")) => Some(one),
                        _ => None,
                    };
                    if let Some(one) = held {
                        plans.push(BranchPlan::Run { at: one, target: self.each_hole(one, true)? });
                    } else if let Some(site) = self.fold_site(x).filter(|s| s.target.leaf.is_none()) {
                        plans.push(BranchPlan::Fold(site));
                    } else if self.node_within(x, Reach::Spine) {
                        plans.push(BranchPlan::Spine);
                    } else {
                        return None;
                    }
                }
                _ => return None,
            }
        }
        plans.iter().any(|p| matches!(p, BranchPlan::Run { .. })).then_some(plans)
    }

    /// The StreamFork of a fork_plan, once the content is compiled (fold, the Fold of its folded branches, if it has
    /// any).
    pub(super) fn stream_fork(&mut self, plans: Vec<BranchPlan>, fold: Option<Fold>) -> Option<StreamFork> {
        let mut runs = Vec::new();
        let mut matchers = Vec::new();
        let mut locals = Some(Vec::new());
        let mut applies = false;
        let add = |locals: &mut Option<Vec<String>>, local: Option<&String>| match (locals.as_mut(), local) {
            (Some(list), Some(l)) if !list.contains(l) => list.push(l.clone()),
            (_, Some(_)) => {}
            (_, None) => *locals = None,
        };
        for plan in plans {
            match plan {
                BranchPlan::Run { at, target } => {
                    runs.push(true);
                    matchers.push(self.matcher(at, &target.text)?);
                    add(&mut locals, target.local.as_ref());
                    applies |= self.applies_under(at);
                }
                BranchPlan::Fold(_) | BranchPlan::Spine => runs.push(false),
            }
        }
        if let Some(fold) = &fold {
            match (&fold.locals, &mut locals) {
                (Some(more), Some(_)) => more.iter().for_each(|l| add(&mut locals, Some(l))),
                _ => locals = None,
            }
        }
        Some(StreamFork { runs, matchers, locals, fold, applies })
    }
}

/// A run branch as the stream is read.
enum Running<'b> {
    /// An xsl:for-each's or xsl:iterate's content, run on each item; done once an xsl:break has been evaluated.
    Each { select: &'b Expr, content: &'b Body, iterate: Option<&'b super::iterate::IterateC>, position: usize, done: bool },
    /// An xsl:for-each-group whose groups are made as the items come.
    Group { g: &'b super::group::ForEachGroup, gs: super::group::GroupStream, position: usize },
    /// An xsl:for-each-group whose population is held until the stream has ended: its select is evaluated then, on
    /// the projection of the elements cut (StreamCursor::cut_kept).
    Held { g: &'b super::group::ForEachGroup },
}

impl Running<'_> {
    fn select(&self) -> &Expr {
        match self {
            Running::Each { select, .. } => select,
            Running::Group { g, .. } | Running::Held { g, .. } => &g.select,
        }
    }

    fn done(&self) -> bool {
        matches!(self, Running::Each { done: true, .. })
    }
}

/// The instruction a run branch runs: the xsl:for-each-group it is, or the one instruction of its xsl:sequence's content.
fn run_hole(branch: &Instr) -> Option<&Instr> {
    let is = |i: &Instr| matches!(i, Instr::ForEach { .. } | Instr::Iterate(..) | Instr::ForEachGroup(..));
    match branch {
        Instr::ForEachGroup(..) => Some(branch),
        Instr::Block(body) => match body.iter().filter(|i| !matches!(i, Instr::At(..))).collect::<Vec<_>>()[..] {
            [one] if is(one) => Some(one),
            _ => None,
        },
        _ => None,
    }
}

/// Whether a run branch of the xsl:fork hole holds its population (Running::Held): its elements are then kept in a
/// projection, which takes no accumulator values.
pub(super) fn fork_holds(hole: &Instr, fork: &StreamFork) -> bool {
    let Instr::Fork(branches) = hole else {
        return false;
    };
    branches.iter().filter(|i| !matches!(i, Instr::At(..))).zip(&fork.runs).any(|(branch, run)| *run && matches!(run_hole(branch), Some(Instr::ForEachGroup(g)) if g.needs_population()))
}

impl Transformer {
    /// Whether a StreamFork may be run as the document is read (as each_streams).
    pub(super) fn fork_streams(&self, fork: &StreamFork) -> bool {
        !fork.applies || (0..self.stylesheet.modes.len()).all(|m| self.streamable_mode(m))
    }

    /// A StreamFork's content (body, a shell around hole, an xsl:fork) run as the stream the cursor reads is read
    /// (its document's start the last step).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn stream_fork(&self, cursor: &mut StreamCursor<'_>, body: &Body, hole: &Instr, fork: &StreamFork, ctx: &mut Ctx<'_>, out: &mut dyn Out, unreadable: &dyn Fn(String) -> XPathError) -> Result<(), XPathError> {
        let Instr::Fork(branches) = hole else {
            return Err(XPathError::new("XPST0003", "the hole of a streamed xsl:source-document is not xsl:fork"));
        };
        let branches: Vec<&Instr> = branches.iter().filter(|i| !matches!(i, Instr::At(..))).collect();
        if branches.len() != fork.runs.len() {
            return Err(XPathError::new("FOER0000", "a streamed xsl:fork has other branches than were found"));
        }
        let document = cursor.spine().map_err(|e| unreadable(e.describe()))?;
        (ctx.item, ctx.position, ctx.size) = (Some(Item::Node(document.clone())), 1, 1);
        let mut split = Split::new(&mut *out);
        let before = ctx.state.set_hole(Some(hole));
        let result = self.body(body, ctx, &mut split);
        ctx.state.restore_hole(before);
        result?;
        let Some(tail) = split.into_tail() else {
            return Err(XPathError::new("FOER0000", "a streamed xsl:source-document did not reach its xsl:fork"));
        };
        // The run branches, each with its place among the branches.
        let mut running: Vec<(usize, Running<'_>)> = Vec::new();
        for (k, branch) in branches.iter().enumerate() {
            if !fork.runs[k] {
                continue;
            }
            let run = match run_hole(branch) {
                Some(Instr::ForEach { select, body, .. }) => Running::Each { select, content: body, iterate: None, position: 0, done: false },
                Some(Instr::Iterate(it)) => {
                    // The parameters' default values, at the document node (where the xsl:iterate is).
                    for p in &it.params {
                        let v = self.value(&p.value, ctx, "XTTE0600")?;
                        ctx.frame[p.slot] = v;
                    }
                    Running::Each { select: &it.select, content: &it.body, iterate: Some(&**it), position: 0, done: false }
                }
                Some(Instr::ForEachGroup(g)) if g.needs_population() => Running::Held { g },
                Some(Instr::ForEachGroup(g)) => Running::Group { g, gs: self.group_stream(g, ctx)?, position: 0 },
                _ => return Err(XPathError::new("FOER0000", "a streamed xsl:fork branch is not the instruction that was found")),
            };
            running.push((k, run));
        }
        // The first branch's result is written as it is made when it is run; the others' are held.
        let direct = fork.runs.first() == Some(&true);
        let marks = out.keeps_marks();
        let mut held: Vec<Split<'static>> = branches.iter().map(|_| Split::held(marks)).collect();
        let mut folding = fork.fold.as_ref().map(|f| f.start());
        // Every element cut is kept in one projection too when a branch's population is held.
        let mut projector = running.iter().any(|(_, r)| matches!(r, Running::Held { .. })).then(|| Projector::new(cursor));
        let breaking = std::mem::replace(&mut ctx.breaking, false);
        let read = self.fork_read(cursor, fork, &mut running, &mut folding, &mut projector, direct, out, &mut held, ctx, unreadable);
        ctx.breaking = breaking;
        read?;
        let projection = projector.map(|p| ctx.dc.filtered(Arc::new(p.finish(cursor))));
        for (k, run) in &mut running {
            let o: &mut dyn Out = if direct && *k == 0 { &mut *out } else { &mut held[*k] };
            match run {
                Running::Each { iterate: Some(it), done: false, .. } => {
                    if let Some(ending) = &it.on_completion {
                        (ctx.item, ctx.position, ctx.size) = (None, 0, 0);
                        self.ending(ending, ctx, o)?;
                    }
                }
                Running::Each { .. } => {}
                Running::Group { g, gs, .. } => self.group_end(g, gs, ctx, o)?,
                Running::Held { g } => {
                    let Some(projection) = &projection else {
                        return Err(XPathError::new("FOER0000", "a streamed xsl:fork held a population without a projection"));
                    };
                    // The elements its select's steps select are kept, each with all under it and its ancestors,
                    // as a Projection's are: the select gives on it the items it gives on the document.
                    (ctx.item, ctx.position, ctx.size) = (Some(Item::Node(NodeRef::root(projection))), 1, 1);
                    let population = self.eval(&g.select, ctx)?;
                    (ctx.item, ctx.position, ctx.size) = (Some(Item::Node(document.clone())), 1, 1);
                    self.for_each_held_group(g, population, ctx, o)?;
                }
            }
        }
        let values = match (&fork.fold, folding) {
            (Some(fold), Some(folding)) => self.fold_values(fold, folding, ctx)?,
            _ => Vec::new(),
        };
        let before = ctx.state.set_folds(values);
        let mut rest = Ok(());
        for (k, branch) in branches.iter().enumerate() {
            if fork.runs[k] {
                continue;
            }
            (ctx.item, ctx.position, ctx.size) = (Some(Item::Node(document.clone())), 1, 1);
            rest = self.body(std::slice::from_ref(*branch), ctx, &mut held[k]);
            if rest.is_err() {
                break;
            }
        }
        ctx.state.set_folds(before);
        rest?;
        for (k, h) in held.into_iter().enumerate() {
            if direct && k == 0 {
                continue;
            }
            replay(h.into_tail().unwrap_or_default(), out)?;
        }
        replay(tail, out)
    }

    /// The stream read to its end, each run branch given the items its select gives, as StreamEach's are, and the
    /// folded calls their items.
    #[allow(clippy::too_many_arguments)]
    fn fork_read(&self, cursor: &mut StreamCursor<'_>, fork: &StreamFork, running: &mut [(usize, Running<'_>)], folding: &mut Option<Vec<Folding>>, projector: &mut Option<Projector>, direct: bool, out: &mut dyn Out, held: &mut [Split<'static>], ctx: &mut Ctx<'_>, unreadable: &dyn Fn(String) -> XPathError) -> Result<(), XPathError> {
        while let Some(step) = self.stream_step(cursor, ctx, unreadable)? {
            ctx.dc.tick()?;
            if step == StreamStep::EndElement
                && let Some(p) = projector.as_mut()
            {
                p.ended(cursor);
            }
            if step != StreamStep::StartElement {
                continue;
            }
            if let Some(locals) = &fork.locals
                && !cursor.local_name().is_some_and(|l| locals.iter().any(|x| x == l))
            {
                continue;
            }
            if folding.is_none() && running.iter().all(|(_, r)| r.done()) {
                // Every branch has broken off: the rest of the document is read, unprocessed (an error if not
                // well-formed, as read whole).
                continue;
            }
            let mut matched = false;
            for ((_, run), matcher) in running.iter().zip(&fork.matchers) {
                if !run.done() && self.selects(matcher, cursor, ctx, unreadable)? {
                    matched = true;
                    break;
                }
            }
            if !matched
                && let (Some(fold), Some(_)) = (&fork.fold, &folding)
            {
                matched = fold.matches(self, cursor, ctx, unreadable)?;
            }
            if !matched {
                continue;
            }
            // A projector is only made where no accumulators apply (Transformer::plan_streams).
            let window = match projector.as_mut() {
                Some(p) => ctx.dc.filtered(cursor.cut_kept(p).map_err(|e| unreadable(e.describe()))?.0.doc),
                None => self.stream_cut_of(cursor, true, ctx, unreadable)?.0,
            };
            for (k, run) in running.iter_mut() {
                if run.done() || matches!(run, Running::Held { .. }) {
                    continue;
                }
                (ctx.item, ctx.position, ctx.size) = (Some(Item::Node(NodeRef::root(&window))), 1, 1);
                let items = self.eval(run.select(), ctx)?;
                let o: &mut dyn Out = if direct && *k == 0 { &mut *out } else { &mut held[*k] };
                for item in items {
                    match run {
                        Running::Each { content, position, done, .. } => {
                            *position += 1;
                            // last() is not asked for; the size is not known until the end.
                            (ctx.item, ctx.position, ctx.size) = (Some(item), *position, 0);
                            ctx.dc.tick()?;
                            ctx.breaking = false;
                            self.body(content, ctx, o)?;
                            if ctx.breaking {
                                ctx.breaking = false;
                                *done = true;
                                break;
                            }
                        }
                        Running::Group { g, gs, position } => {
                            *position += 1;
                            self.group_item(g, gs, item, *position, ctx, o)?;
                        }
                        Running::Held { .. } => {}
                    }
                }
            }
            if let (Some(fold), Some(folding)) = (&fork.fold, folding.as_mut()) {
                self.fold_window(fold, folding, &window, None, ctx)?;
            }
        }
        Ok(())
    }
}

/// Whether an expression binds a variable (for, let, some, every, or an inline function's parameters).
fn binds(ast: &Ast) -> bool {
    matches!(ast.kind, AstKind::For | AstKind::Let | AstKind::Some | AstKind::Every | AstKind::InlineFunction) || ast.children.iter().any(|c| binds(c))
}
