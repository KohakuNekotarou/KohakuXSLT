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
use super::instructions::Expr;
use super::stream_modes::{NAMING, OUTSIDE, Reach, avt_parts, motionless_predicate, standard, steps_within, within};
use crate::core::error::XPathError;
use crate::tree::stream::{Projector, StreamCursor, StreamStep};
use crate::tree::{Axis, Document, NodeKind, NodeRef};
use crate::xdm::item::Item;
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
];

/// A projection path, as text to compile, and the local name its last step selects, when its test names one.
struct Target {
    text: String,
    local: Option<String>,
}

/// Where an expression's focus is: the document node, or an item of a sequence (for-each, a predicate, "!").
#[derive(Clone, Copy, PartialEq, Eq)]
enum Focus {
    Document,
    Item,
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
        if !self.children(e).into_iter().all(|c| self.projected_node(c, Focus::Document, &mut found)) || found.is_empty() {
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
    fn projected_node(&self, c: u32, focus: Focus, found: &mut Vec<(u32, Target)>) -> bool {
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
        if xslt && !PLAIN.contains(&local) {
            return false;
        }
        let names = self.doc.names();
        let first = self.doc.first_attribute_of(c);
        for a in first..first + self.doc.attribute_count_of(c) {
            let name = self.doc.attribute_name(a);
            let (a_uri, a_local) = (names.uri(name.fp), names.local(name.fp));
            let value = self.doc.attribute_value(a);
            if a_local == "use-attribute-sets" {
                return false;
            }
            let fine = if xslt && a_uri.is_empty() {
                match a_local {
                    // A sort's other attributes are evaluated where the sorting instruction is: none is taken.
                    _ if local == "sort" && a_local != "select" => !value.contains(['{', '}']),
                    // A sort key's focus is the item sorted.
                    "select" if local == "sort" => parse_xpath(value).is_ok_and(|ast| self.projected(&ast, Focus::Item, c, found)),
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
        let inner = if xslt && local == "for-each" { Focus::Item } else { focus };
        self.children(c).into_iter().all(|child| self.projected_node(child, inner, found))
    }

    /// Whether an expression written at e evaluates the same on the projection with this focus.
    fn projected(&self, ast: &Ast, focus: Focus, e: u32, found: &mut Vec<(u32, Target)>) -> bool {
        match focus {
            Focus::Item => within(ast, Reach::Snapshot, false),
            Focus::Document => {
                let mut paths = Vec::new();
                let fine = document_within(ast, &mut paths);
                found.extend(paths.into_iter().map(|p| (e, p)));
                fine
            }
        }
    }
}

/// Whether ast, with the document node as its focus, looks at the document only by covered paths (whose
/// projection paths are added to paths).
fn document_within(ast: &Ast, paths: &mut Vec<Target>) -> bool {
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
            if !standard(ast) {
                return false;
            }
            let local = ast.name.local.as_str();
            let fn_namespace = matches!(ast.name.prefix.as_str(), "" | "fn");
            if fn_namespace && (OUTSIDE.contains(&local) || (ast.children.is_empty() && (CONTEXT_DEFAULT.contains(&local) || NAMING.contains(&local))) || (local == "lang" && ast.children.len() == 1)) {
                return false;
            }
            ast.children.iter().all(|c| document_within(c, paths))
        }
        AstKind::Step | AstKind::Path => covered_path(ast, paths),
        AstKind::Postfix => ast.children.iter().enumerate().all(|(i, c)| match c.kind {
            // A predicate's focus is the item it filters.
            AstKind::Predicate if i > 0 => within(c, Reach::Snapshot, false),
            _ => document_within(c, paths),
        }),
        // Each operand after the first has the items of the one before as its focus.
        AstKind::SimpleMap => ast.children.iter().enumerate().all(|(i, c)| if i == 0 { document_within(c, paths) } else { within(c, Reach::Snapshot, false) }),
        _ => ast.children.iter().all(|c| document_within(c, paths)),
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
fn covered_path(ast: &Ast, paths: &mut Vec<Target>) -> bool {
    let steps: Vec<&Ast> = if ast.kind == AstKind::Step { vec![ast] } else { ast.children.iter().map(|c| &**c).collect() };
    let Some(first) = steps.first() else {
        return false;
    };
    let start = match first.kind {
        AstKind::Root | AstKind::ContextItem => 1,
        AstKind::Step => 0,
        // Another primary: the rest goes from its value.
        _ => return document_within(first, paths) && steps_within(&steps[1..], Reach::Snapshot, false),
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
    if !steps[last].children.iter().all(|p| within(p, Reach::Snapshot, false)) {
        return false;
    }
    if !steps_within(&steps[end..], Reach::Snapshot, false) {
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
    pub(super) fn project(&self, cursor: &mut StreamCursor<'_>, projection: &Projection, ctx: &mut Ctx<'_>, unreadable: &dyn Fn(String) -> XPathError) -> Result<std::sync::Arc<Document>, XPathError> {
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
        Ok(ctx.dc.filtered(std::sync::Arc::new(projector.finish())))
    }
}
