//! Template rules applied to a document read as a stream (XSLT 3.0 section 6.7.4, streamable modes): what
//! xsl:source-document streamable="yes" is read this way for (source_document::StreamApply), and the driver.
//!
//! The nodes of the document are processed in document order as the stream is read, each by the rule apply_one would
//! choose for it. Which rule matches a node is known from its spine (the node, its attributes, its ancestors and
//! theirs) when every pattern of the stylesheet is motionless (motionless_pattern). Then, for an element or the
//! document node:
//! - a rule whose template is a shell (Shell: wrappers such as xsl:copy around one xsl:apply-templates to the node's
//!   children in the same mode, with nothing else that looks below the node) is run on the spine with that
//!   xsl:apply-templates left out (the hole, XsltState::hole), what it writes after the hole held back (Split); the
//!   children are then processed in turn as the stream is read, and what was held back written;
//! - the built-in rules that only apply templates to the children (text-only-copy, shallow-skip, shallow-copy) do
//!   the same;
//! - any other rule gets the node with all it holds: the subtree is cut from the stream with its ancestors
//!   (StreamCursor::cut with snapshot) and the rule run on that small tree, which gives the same result when the
//!   template only looks at the node, what is under it, and its ancestors' names and attributes (snapshot_safe).
//!
//! A text node, comment or processing instruction is given with its spine, which holds all it has. Position is counted among the children as
//! xsl:apply-templates would; the size is not known while the stream is read, so nothing may ask for last().

use std::sync::Arc;

use super::XSLT_NAMESPACE;
use super::compile::Compiler;
use super::eval::{Ctx, Params, Transformer};
use super::instructions::{Body, Expr, Instr, ModeRef, OnNoMatch, OutName};
use super::out::Out;
use super::templates::Candidates;
use crate::core::error::XPathError;
use crate::core::xmlchars;
use crate::tree::stream::{StreamCursor, StreamStep};
use crate::tree::{Axis, Document, NodeKind, NodeRef, iterate_axis};
use crate::xdm::item::{Item, Sequence, effective_boolean_value};
use crate::xml::NamespaceDecl;
use crate::xpath::ast::{Ast, AstKind, NodeTestKind};
use crate::xpath::parser::parse_xpath;

type R = Result<(), XPathError>;

/// A template whose body only wraps the processing of the node's children: its xsl:apply-templates, inside
/// literal result elements, xsl:copy and xsl:element, selects the children (with attributes: the attributes,
/// then the children), and all else it holds is decided by the node's spine. With copy, an xsl:copy-of that copies
/// the children (Compiler::copies_children) is there in place of the xsl:apply-templates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Shell {
    pub attributes: bool,
    pub copy: bool,
}

/// Functions that give nothing but what their node arguments' names, kinds and existence decide: a path ending in
/// an upward step may be their argument.
pub(super) const NAMING: &[&str] = &["name", "local-name", "namespace-uri", "node-name", "exists", "empty", "count", "boolean", "not"];

/// Whether a standard function's value is made of the items its argument i gives, unchanged (some of them, in
/// some order): when that value is only named or tested, so may the argument's items be.
pub(super) fn passes_items(local: &str, i: usize) -> bool {
    match local {
        "head" | "tail" | "reverse" | "unordered" | "one-or-more" | "zero-or-one" | "exactly-one" | "remove" | "subsequence" | "outermost" | "innermost" | "trace" => i == 0,
        "insert-before" => i == 0 || i == 2,
        _ => false,
    }
}

/// Functions whose value is atomic (no node of what they are given is in it).
const ATOMIC: &[&str] = &["data", "string", "name", "local-name", "namespace-uri", "node-name", "number", "string-length", "normalize-space", "boolean", "not", "count", "exists", "empty"];

/// Functions whose zero-argument form gives only the context node's name.
pub(super) const NAMES: &[&str] = &["name", "local-name", "namespace-uri", "node-name"];

/// Functions that look outside a node's subtree and ancestors, or tell trees apart.
pub(super) const OUTSIDE: &[&str] = &[
    "last",
    "root",
    "path",
    "id",
    "idref",
    "element-with-id",
    "key",
    "accumulator-before",
    "accumulator-after",
    "function-lookup",
    "document-uri",
    "base-uri",
    "unparsed-entity-uri",
    "unparsed-entity-public-id",
    "transform",
    "load-xquery-module",
];

/// Functions whose zero-argument form reads the context item's value.
const VALUE_OF_CONTEXT: &[&str] = &["string", "data", "number", "normalize-space", "string-length"];

/// Functions a pattern's predicate may be at its top: they give a boolean.
const BOOLEAN: &[&str] = &["not", "exists", "empty", "boolean", "has-children", "starts-with", "ends-with", "contains", "matches", "lang", "true", "false"];

/// What a stylesheet function call (or a variable reference) is to within_calling: stream_project::StreamCalls.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Called {
    /// Not one that is known to stream.
    No,
    /// A function whose body looks no further than a cut from what it is given: it may be called on a snapshot.
    Cut,
    /// A function whose body looks at what it is given only as a spine holds it (names, attributes, ancestors): an
    /// argument for one of the parameters set in params may end in an upward step, and with node its value may be
    /// an ancestor of what it was given (a node only its spine holds).
    Spine { node: bool, params: u64 },
    /// Both a Cut one and a Spine one.
    Both { node: bool, params: u64 },
    /// A variable reference to a parameter of the function being checked as a Spine one: a node only its spine
    /// holds.
    SpineParam,
}

/// Whether an expression's value is a node only its spine holds (as a step up gives): a reference to a parameter
/// of a Spine function being checked, or a call of a Spine function that may give an ancestor.
fn spine_value(ast: &Ast, calls: &dyn Fn(&Ast) -> Called) -> bool {
    match ast.kind {
        AstKind::VarRef => calls(ast) == Called::SpineParam,
        AstKind::FunctionCall if !standard(ast) => matches!(calls(ast), Called::Spine { node: true, .. } | Called::Both { node: true, .. }),
        AstKind::Postfix => spine_filter(ast, calls),
        _ => false,
    }
}

/// Whether ast filters a value only its spine holds with predicates alone ($n[parent::x]): its value is such a value.
fn spine_filter(ast: &Ast, calls: &dyn Fn(&Ast) -> Called) -> bool {
    ast.children.first().is_some_and(|c| spine_value(c, calls)) && ast.children[1..].iter().all(|c| c.kind == AstKind::Predicate)
}

/// How far an expression may look from the context item.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Reach {
    /// The node, all under it, its ancestors' names and attributes (a snapshot).
    Snapshot,
    /// The node's name, kind and attributes, its ancestors' (a spine): nothing under it.
    Spine,
}

/// Whether a function call is one this module knows the reach of: one in the standard namespaces, by name.
pub(super) fn standard(ast: &Ast) -> bool {
    !ast.name.braced && matches!(ast.name.prefix.as_str(), "" | "fn" | "xs" | "math" | "map" | "array")
}

/// Whether ast looks no further than reach from the context item. bare_up: a path ending in an upward step may be
/// its whole value (it is the argument of a NAMING function, or what a simple map's next operand only names).
pub(super) fn within(ast: &Ast, reach: Reach, bare_up: bool) -> bool {
    within_calling(ast, reach, bare_up, &|_| Called::No)
}

/// within, where a call of a stylesheet function for which calls says yes (one whose body looks no further than a
/// cut from what it is given: stream_project::StreamCalls) may be made on a cut, its arguments within reach.
pub(super) fn within_calling(ast: &Ast, reach: Reach, bare_up: bool, calls: &dyn Fn(&Ast) -> Called) -> bool {
    match ast.kind {
        AstKind::Root | AstKind::DynamicCall => false,
        AstKind::Arguments => literal_arguments(ast),
        AstKind::NamedFunctionRef => reach == Reach::Snapshot && reference_within(ast, calls),
        AstKind::ContextItem => reach == Reach::Snapshot || bare_up,
        AstKind::FunctionCall => {
            if !standard(ast) {
                let called = calls(ast);
                let cut = matches!(called, Called::Cut | Called::Both { .. }) && reach == Reach::Snapshot && ast.children.iter().all(|c| within_calling(c, reach, false, calls));
                return cut
                    || match called {
                        // Its value, when it may be an ancestor, is as a step up's: used where that is.
                        Called::Spine { node, params } | Called::Both { node, params } => (!node || bare_up) && ast.children.iter().enumerate().all(|(i, c)| within_calling(c, reach, i < 64 && params >> i & 1 == 1, calls)),
                        _ => false,
                    };
            }
            let local = ast.name.local.as_str();
            let fn_namespace = matches!(ast.name.prefix.as_str(), "" | "fn");
            // The value an accumulator has before the context node is known from its start, the one after it once all
            // under it is read, in a snapshot (Transformer::stream_step, stream_cut_of), when its name is given.
            if fn_namespace && (local == "accumulator-before" || (local == "accumulator-after" && reach == Reach::Snapshot)) {
                return matches!(&ast.children[..], [name] if name.kind == AstKind::String);
            }
            if fn_namespace && OUTSIDE.contains(&local) {
                return false;
            }
            if fn_namespace && reach == Reach::Spine && (matches!(local, "current" | "position") || (ast.children.is_empty() && VALUE_OF_CONTEXT.contains(&local))) {
                return false;
            }
            // fn:has-children of a node a spine holds: an ancestor has (the next node of the spine), and the spine's
            // last node was looked ahead of in the stream (Stylesheet::looks_ahead). fn:generate-id of one: spines,
            // cuts and projections carry the streamed nodes' identities (StreamIdentity), so every copy gives the
            // node's own.
            let naming = fn_namespace && (NAMING.contains(&local) || matches!(local, "has-children" | "generate-id"));
            ast.children.iter().enumerate().all(|(i, c)| within_calling(c, reach, naming || (bare_up && fn_namespace && passes_items(local, i)), calls))
        }
        AstKind::Step | AstKind::Path => path_within(ast, reach, bare_up, calls),
        // Filtered, its predicates see a node only its spine holds; what it gives is such nodes.
        // (A Cut function's value is filtered as any other: its predicates may look below it.)
        AstKind::Postfix if spine_filter(ast, calls) => {
            (bare_up && ast.children[1..].iter().all(|c| within_calling(c, Reach::Spine, false, calls))) || ast.children.iter().all(|c| within_calling(c, reach, false, calls))
        }
        // A node only its spine holds, standing alone: as a path ending in a step up.
        AstKind::VarRef if calls(ast) == Called::SpineParam => bare_up,
        // What the expression gives is what a branch or an operand gives; of the condition, only whether it is empty
        // (an upward path gives nodes) is asked.
        AstKind::If => ast.children.iter().enumerate().all(|(i, c)| within_calling(c, reach, i == 0 || bare_up, calls)),
        AstKind::Sequence | AstKind::Union | AstKind::IntersectExcept => ast.children.iter().all(|c| within_calling(c, reach, bare_up, calls)),
        // is, << and >> ask only which node each operand is and where it stands, which a spine holds of an ancestor:
        // an operand may end in an upward step.
        AstKind::NodeCompare => ast.children.iter().all(|c| within_calling(c, reach, true, calls)),
        // An operand whose items the next one only names may end in an upward step.
        AstKind::SimpleMap => map_within(ast, 0, reach, bare_up, calls),
        // instance of asks only an item's kind and name, which a spine holds of an ancestor, and treat as gives its
        // operand: either may end in an upward step (unless the type looks into a document node's content).
        AstKind::InstanceOf if names_kind(ast) => ast.children.iter().all(|c| within_calling(c, reach, true, calls)),
        AstKind::TreatAs if names_kind(ast) => ast.children.iter().all(|c| within_calling(c, reach, bare_up, calls)),
        // A predicate that is a path of steps asks only whether it selects a node: it may end in an upward step
        // ([parent::x], [..]); a spine holds the ancestors' names.
        AstKind::Predicate => match &ast.children[..] {
            [e] if e.kind == AstKind::Step || (e.kind == AstKind::Path && e.children.iter().all(|s| s.kind == AstKind::Step)) => within_calling(e, reach, true, calls),
            _ => ast.children.iter().all(|c| within_calling(c, reach, false, calls)),
        },
        _ => ast.children.iter().all(|c| within_calling(c, reach, false, calls)),
    }
}

/// Whether an instance of or treat as asks of its operand's nodes only their kind and name: its type does not
/// test what is in a document node (document-node(element(x))), which a spine does not hold whole.
pub(super) fn names_kind(ast: &Ast) -> bool {
    ast.seq_type.as_ref().is_some_and(|t| {
        let text: String = t.to_string().chars().filter(|c| !c.is_whitespace()).collect();
        text.split("document-node(").skip(1).all(|rest| rest.starts_with(')'))
    })
}

/// Whether a simple map's operands from the one at from on look no further than reach from the items the operand
/// before them gives (the context item, for the first): each on its own, or all as the steps of one path, so that an
/// operand going up gives ancestors that the ones after it read as a spine holds them (A ! ancestor::* ! @* as
/// A/ancestor::*/@*).
pub(super) fn map_within(map: &Ast, from: usize, reach: Reach, bare_up: bool, calls: &dyn Fn(&Ast) -> Called) -> bool {
    let each = map.children.iter().enumerate().skip(from).all(|(i, c)| within_calling(c, reach, named_next(map, i, bare_up), calls));
    each || {
        let mut steps: Vec<&Ast> = Vec::new();
        for c in &map.children[from..] {
            match c.kind {
                AstKind::ContextItem => {}
                AstKind::Path if c.children.first().is_some_and(|f| f.kind != AstKind::Root) => steps.extend(c.children.iter().map(|x| &**x).filter(|x| x.kind != AstKind::ContextItem)),
                _ => steps.push(c),
            }
        }
        steps_within_calling(&steps, reach, bare_up, calls)
    }
}

/// Whether the items operand i of a simple map gives are only named: the next operand is a call of a NAMES function
/// with no argument (or, for the last, the map's own value may end in an upward step).
pub(super) fn named_next(map: &Ast, i: usize, bare_up: bool) -> bool {
    match map.children.get(i + 1) {
        Some(next) => next.kind == AstKind::FunctionCall && next.children.is_empty() && standard(next) && matches!(next.name.prefix.as_str(), "" | "fn") && NAMES.contains(&next.name.local.as_str()),
        None => bare_up,
    }
}

/// Whether a call's arguments (a Postfix's Arguments) are all literals, as a map's or an array's keys usually are:
/// whatever the function item called is, it is given nothing of the document, and what it holds of it was made
/// where its own expression was checked (an inline function's body, a reference, a map's or an array's members), or
/// outside the content, where the document is not seen.
pub(super) fn literal_arguments(ast: &Ast) -> bool {
    ast.children.iter().all(|c| matches!(c.kind, AstKind::String | AstKind::Integer | AstKind::Decimal | AstKind::Double))
}

/// Whether an expression calls fn:current (or refers to it): in a predicate, the instruction's context item, not the
/// item filtered.
pub(super) fn reads_current(ast: &Ast) -> bool {
    (matches!(ast.kind, AstKind::FunctionCall | AstKind::NamedFunctionRef) && standard(ast) && matches!(ast.name.prefix.as_str(), "" | "fn") && ast.name.local == "current") || ast.children.iter().any(|c| reads_current(c))
}

/// Whether a named function reference, called on what it is given, looks no further than that: a standard function
/// of one argument or more that does not read the focus it is made with (lang) or look outside (OUTSIDE), or a
/// stylesheet function calls says yes to.
pub(super) fn reference_within(ast: &Ast, calls: &dyn Fn(&Ast) -> Called) -> bool {
    if !standard(ast) {
        return matches!(calls(ast), Called::Cut | Called::Both { .. });
    }
    let local = ast.name.local.as_str();
    let fn_namespace = matches!(ast.name.prefix.as_str(), "" | "fn");
    ast.text.parse::<usize>().is_ok_and(|arity| arity > 0) && !(fn_namespace && (OUTSIDE.contains(&local) || local == "lang"))
}

/// A path's steps: from the context item they stay inside reach; an upward step is followed by attribute steps
/// alone (or ends a path that bare_up allows); no step goes sideways.
fn path_within(ast: &Ast, reach: Reach, bare_up: bool, calls: &dyn Fn(&Ast) -> Called) -> bool {
    let steps: Vec<&Ast> = if ast.kind == AstKind::Step { vec![ast] } else { ast.children.iter().map(|c| &**c).collect() };
    steps_within_calling(&steps, reach, bare_up, calls)
}

/// path_within for the steps of a path (or the steps after some of them), from the context item, with calls as
/// within_calling has them.
pub(super) fn steps_within_calling(steps: &[&Ast], reach: Reach, bare_up: bool, calls: &dyn Fn(&Ast) -> Called) -> bool {
    // At the context item or its ancestors: a step down from there looks below the node (a spine has nothing there).
    let mut at_context = true;
    let mut went_up = false;
    for (i, step) in steps.iter().enumerate() {
        if step.kind != AstKind::Step {
            if i == 0 && step.kind == AstKind::ContextItem {
                continue;
            }
            // A last step that names the node it is on (an ancestor, or on a spine the node itself) reads only what
            // its spine holds.
            if i > 0 && i + 1 == steps.len() && step.kind == AstKind::FunctionCall && step.children.is_empty() && standard(step) && matches!(step.name.prefix.as_str(), "" | "fn") && NAMES.contains(&step.name.local.as_str()) {
                return true;
            }
            // Another primary: what follows starts from its value. Its focus is an ancestor (or, on a spine, the
            // node itself) after a step up: it may read only what a spine holds. A value that is not made of nodes is
            // no longer one that went up.
            let here = if went_up { Reach::Spine } else { reach };
            // A value only its spine holds (a parameter of a Spine function, or such a function's call, unless it
            // is also a Cut one that may be called here): what follows reads it as it would an ancestor.
            let up = spine_value(step, calls) && !within_calling(step, here, false, calls);
            if !within_calling(step, here, up, calls) {
                return false;
            }
            if up {
                went_up = true;
                at_context = false;
                continue;
            }
            if here == Reach::Spine && step.kind == AstKind::FunctionCall && standard(step) && matches!(step.name.prefix.as_str(), "" | "fn") && ATOMIC.contains(&step.name.local.as_str()) {
                went_up = false;
            }
            at_context = false;
            continue;
        }
        if step.test.as_ref().is_some_and(|t| matches!(t.kind, NodeTestKind::SchemaElement | NodeTestKind::SchemaAttribute)) {
            return false;
        }
        match step.axis {
            Axis::Child | Axis::Descendant | Axis::DescendantOrSelf => {
                if went_up || (reach == Reach::Spine && at_context) {
                    return false;
                }
                at_context = false;
                if !step.children.iter().all(|p| within_calling(p, reach, false, calls)) {
                    return false;
                }
            }
            Axis::Parent | Axis::Ancestor | Axis::AncestorOrSelf => {
                went_up = true;
                // An ancestor holds its attributes alone.
                if !step.children.iter().all(|p| within_calling(p, Reach::Spine, false, calls)) {
                    return false;
                }
            }
            Axis::Attribute | Axis::Namespace => {
                // The attribute (or namespace node) a predicate filters is all there, with its element's names and
                // attributes and its ancestors', as on a snapshot; current() is still the node the path is from.
                let after = if went_up || at_context { Reach::Spine } else { reach };
                if !step.children.iter().all(|p| within_calling(p, Reach::Snapshot, false, calls) && (after == Reach::Snapshot || !reads_current(p))) {
                    return false;
                }
                at_context = false;
                went_up = false;
            }
            Axis::SelfAxis => {
                let after = if went_up || at_context { Reach::Spine } else { reach };
                if !step.children.iter().all(|p| within_calling(p, after, false, calls)) {
                    return false;
                }
            }
            _ => return false,
        }
    }
    // A path whose value is an ancestor (or, on a spine, the node itself): what it is used for may be all it holds.
    bare_up || !(went_up || (reach == Reach::Spine && at_context))
}

/// Whether an attribute value template's expressions (the parts in braces) are within reach; one that cannot be
/// taken apart is not.
pub(super) fn avt_within(text: &str, reach: Reach) -> bool {
    avt_parts(text, &mut |ast| within(ast, reach, false))
}

/// Whether check holds for each expression of an attribute value template (the parts in braces); one that cannot
/// be taken apart fails.
pub(super) fn avt_parts(text: &str, check: &mut dyn FnMut(&Ast) -> bool) -> bool {
    let mut rest = text;
    loop {
        let Some(open) = rest.find(['{', '}']) else {
            return true;
        };
        let brace = rest.as_bytes()[open];
        if rest[open + 1..].starts_with(brace as char) {
            rest = &rest[open + 2..];
            continue;
        }
        if brace == b'}' {
            return false;
        }
        // The expression runs to the first closing brace outside a string literal.
        let body = &rest[open + 1..];
        let mut quote = None;
        let mut end = None;
        for (i, c) in body.char_indices() {
            match (quote, c) {
                (Some(q), c) if c == q => quote = None,
                (Some(_), _) => {}
                (None, '"' | '\'') => quote = Some(c),
                (None, '}') => {
                    end = Some(i);
                    break;
                }
                _ => {}
            }
        }
        let Some(end) = end else {
            return false;
        };
        match parse_xpath(&body[..end]) {
            Ok(ast) if check(&ast) => {}
            _ => return false,
        }
        rest = &body[end + 1..];
    }
}

/// Whether a pattern (its text) is decided by what a streamed node's spine holds: alternatives of "." (with such
/// predicates) or of paths whose steps go down from the root or are attribute and self steps, with predicates that
/// are boolean tests of attributes and names (no position).
pub(crate) fn motionless_pattern(text: &str) -> bool {
    let Ok(mut ast) = parse_xpath(text) else {
        return false;
    };
    // In a pattern, fn:current is the node matched, which a spine holds as it holds the context item of a top-level
    // predicate (and as an ancestor a nested predicate's): read as ".", it is as far within reach.
    fn current_as_context(ast: &mut Ast) {
        if ast.kind == AstKind::FunctionCall && ast.children.is_empty() && standard(ast) && matches!(ast.name.prefix.as_str(), "" | "fn") && ast.name.local == "current" {
            ast.kind = AstKind::ContextItem;
            return;
        }
        for c in &mut ast.children {
            current_as_context(c);
        }
    }
    current_as_context(&mut ast);
    let alternatives: Vec<&Ast> = if ast.kind == AstKind::Union { ast.children.iter().map(|c| &**c).collect() } else { vec![&ast] };
    alternatives.iter().all(|a| motionless_alternative(a))
}

fn motionless_alternative(ast: &Ast) -> bool {
    let steps: Vec<&Ast> = match ast.kind {
        // "." matches every item, whatever it holds.
        AstKind::Root | AstKind::ContextItem => return true,
        AstKind::Step => vec![ast],
        AstKind::Path => ast.children.iter().map(|c| &**c).collect(),
        // ".[p]": the item itself, filtered by predicates such as an instance-of test of its kind.
        AstKind::Postfix => {
            return ast.children.first().is_some_and(|c| c.kind == AstKind::ContextItem)
                && ast.children[1..].iter().all(|p| p.kind == AstKind::Predicate && p.children.first().is_some_and(|e| motionless_predicate(e)));
        }
        _ => return false,
    };
    steps.iter().enumerate().all(|(i, s)| {
        if s.kind == AstKind::Root {
            return i == 0;
        }
        s.kind == AstKind::Step
            && matches!(s.axis, Axis::Child | Axis::Descendant | Axis::DescendantOrSelf | Axis::Attribute | Axis::SelfAxis)
            && s.test.as_ref().is_some_and(|t| !matches!(t.kind, NodeTestKind::SchemaElement | NodeTestKind::SchemaAttribute))
            && s.children.iter().all(|p| p.children.first().is_some_and(|e| motionless_predicate(e)))
    })
}

/// Whether an expression gives attributes alone: a path or step whose last step is on the attribute axis.
fn attributes_selected(ast: &Ast) -> bool {
    match ast.kind {
        AstKind::Step => ast.axis == Axis::Attribute,
        AstKind::Path => ast.children.last().is_some_and(|s| s.kind == AstKind::Step && s.axis == Axis::Attribute),
        _ => false,
    }
}

/// A predicate of a motionless pattern: a boolean, by its kind at the top, that looks at the node's attributes and
/// name (and its ancestors'); or nodes, of which only whether there are any is asked (a path whose last step is
/// one, or such a path or step filtered), which may then be the node's ancestors.
pub(super) fn motionless_predicate(ast: &Ast) -> bool {
    fn nodes(ast: &Ast) -> bool {
        match ast.kind {
            AstKind::Step => true,
            AstKind::Path => ast.children.last().is_some_and(|s| s.kind == AstKind::Step),
            AstKind::Postfix => ast.children.first().is_some_and(|c| nodes(c)) && ast.children[1..].iter().all(|p| p.kind == AstKind::Predicate),
            _ => false,
        }
    }
    if nodes(ast) && within(ast, Reach::Spine, true) {
        return true;
    }
    let boolean = match ast.kind {
        AstKind::GeneralCompare | AstKind::ValueCompare | AstKind::And | AstKind::Or | AstKind::String => true,
        AstKind::InstanceOf => names_kind(ast),
        AstKind::FunctionCall => standard(ast) && matches!(ast.name.prefix.as_str(), "" | "fn") && BOOLEAN.contains(&ast.name.local.as_str()),
        AstKind::Step => ast.axis == Axis::Attribute,
        AstKind::Path => ast.children.last().is_some_and(|s| s.kind == AstKind::Step && s.axis == Axis::Attribute),
        _ => false,
    };
    boolean && within(ast, Reach::Spine, false)
}

impl Compiler {
    /// Whether the template e (an xsl:template) gives the same result with a snapshot of a node as its context item
    /// as with the node: nothing in it looks beside the node, above it but at names and attributes, or at what
    /// tells trees apart; nothing it calls is out of sight (named templates, stylesheet functions, attribute sets).
    /// With calling, the functions and attribute sets StreamCalls has may be called and used (learn_stream_calls
    /// first).
    pub(super) fn snapshot_safe(&self, e: u32, calling: bool) -> bool {
        self.children(e).into_iter().all(|c| self.node_within_calling(c, Reach::Snapshot, calling))
    }

    /// Whether a node of a template's body (and all under it) stays within reach.
    pub(super) fn node_within(&self, c: u32, reach: Reach) -> bool {
        self.node_within_calling(c, reach, false)
    }

    /// Whether something under e uses the current template rule (xsl:next-match, xsl:apply-imports).
    pub(super) fn reaches_rule(&self, e: u32) -> bool {
        let mut stack = vec![e];
        while let Some(n) = stack.pop() {
            for c in self.children(n) {
                if self.doc.kind_of(c) == NodeKind::Element {
                    if matches!(self.name(c), (XSLT_NAMESPACE, "next-match" | "apply-imports")) {
                        return true;
                    }
                    stack.push(c);
                }
            }
        }
        false
    }

    /// The modes the xsl:apply-templates under e name, as their places in the tables (ModeRef::Mode), or None when
    /// one cannot be told. #current is the mode the template is applied in, so it names none.
    pub(super) fn applied_modes(&mut self, e: u32) -> Option<Vec<usize>> {
        let mut modes = Vec::new();
        let mut stack = vec![e];
        while let Some(n) = stack.pop() {
            for c in self.children(n) {
                if self.doc.kind_of(c) != NodeKind::Element {
                    continue;
                }
                stack.push(c);
                if self.name(c) != (XSLT_NAMESPACE, "apply-templates") {
                    continue;
                }
                let text = self.attribute(c, "mode").map(|v| v.trim_matches(xmlchars::is_whitespace).to_owned());
                let named = match text.as_deref() {
                    None | Some("#default") => self.default_mode(c).ok()?,
                    Some("#current") => continue,
                    Some("#unnamed") => 0,
                    Some(q) => {
                        let name = self.qname(c, q).ok()?;
                        self.mode_index(name)
                    }
                };
                modes.push(*self.mode_ids.get(named)?);
            }
        }
        Some(modes)
    }

    /// node_within, where the functions and attribute sets StreamCalls has may be called and used when calling says
    /// so (the ones that stream at snapshot reach, the Spine ones at any).
    fn node_within_calling(&self, c: u32, reach: Reach, calling: bool) -> bool {
        let calling = calling && self.stream_calls.is_some();
        let at = match self.doc.kind_of(c) {
            NodeKind::Element => c,
            NodeKind::Text => self.doc.parent_of(c),
            _ => return true,
        };
        let calls = |call: &Ast| if calling { self.call_kind(call, at) } else { Called::No };
        let avt = |text: &str| avt_parts(text, &mut |ast| within_calling(ast, reach, false, &calls));
        if self.doc.kind_of(c) == NodeKind::Text {
            let text = self.doc.text_of(c);
            return !text.contains(['{', '}']) || !self.expands_text(at) || avt(text);
        }
        let (uri, local) = self.name(c);
        let xslt = uri == XSLT_NAMESPACE;
        if xslt && matches!(local, "call-template" | "number" | "evaluate" | "merge" | "fork") {
            return false;
        }
        // xsl:next-match and xsl:apply-imports apply rules of the current rule's mode to the same node: on a cut, the
        // cut (streamable_mode checks them all); at the spine, they look below the node.
        if xslt && reach == Reach::Spine && matches!(local, "apply-imports" | "next-match" | "apply-templates" | "value-of" | "copy-of" | "for-each" | "for-each-group" | "iterate" | "copy" | "perform-sort" | "analyze-string" | "source-document") {
            // What these do with no select, or in a spine's place, looks below the node; the ones a shell has are
            // taken apart by shell_content.
            if self.attribute(c, "select").is_none() {
                return false;
            }
        }
        if xslt && local == "for-each"
            && let Some(select) = self.attribute(c, "select")
        {
            // Its content's focus is each item selected: ancestors it climbs to are seen as a spine has them, and
            // attributes whole.
            let Ok(ast) = parse_xpath(select) else { return false };
            let inner = if within_calling(&ast, reach, false, &calls) {
                reach
            } else if within_calling(&ast, reach, true, &calls) {
                Reach::Spine
            } else {
                return false;
            };
            let inner = if inner == Reach::Spine && attributes_selected(&ast) { Reach::Snapshot } else { inner };
            return self.children(c).into_iter().all(|child| self.node_within_calling(child, inner, calling));
        }
        let names = self.doc.names();
        let first = self.doc.first_attribute_of(c);
        for a in first..first + self.doc.attribute_count_of(c) {
            let name = self.doc.attribute_name(a);
            let (a_uri, a_local) = (names.uri(name.fp), names.local(name.fp));
            let value = self.doc.attribute_value(a);
            if a_local == "use-attribute-sets" {
                // The sets' attributes are evaluated with this focus: with calling, sets that StreamCalls has.
                let sets = (xslt && a_uri.is_empty()) || (!xslt && a_uri == XSLT_NAMESPACE);
                if !(calling && reach == Reach::Snapshot && sets && self.sets_stream(c, value, false)) {
                    return false;
                }
                continue;
            }
            let fine = if xslt && a_uri.is_empty() {
                match a_local {
                    "select" | "group-by" | "group-adjacent" | "group-starting-with" | "group-ending-with" | "context-item" | "with-params" => {
                        parse_xpath(value).is_ok_and(|ast| within_calling(&ast, reach, false, &calls))
                    }
                    // Taken by its effective boolean value: a node it gives (the item itself, an ancestor) is there or
                    // not, and nothing in it is read.
                    "test" => parse_xpath(value).is_ok_and(|ast| within_calling(&ast, reach, true, &calls)),
                    // An attribute value template, or plain text that holds no braces.
                    _ => avt(value),
                }
            } else if !xslt && a_uri != XSLT_NAMESPACE {
                avt(value)
            } else {
                true
            };
            if !fine {
                return false;
            }
        }
        self.children(c).into_iter().all(|child| self.node_within_calling(child, reach, calling))
    }

    /// The Shell the template e is, if it is one.
    pub(super) fn shell(&self, e: u32) -> Option<Shell> {
        let content: Vec<u32> = self.children(e).into_iter().filter(|&c| !self.blank(c)).collect();
        if content.iter().any(|&c| self.doc.kind_of(c) == NodeKind::Element && self.name(c) == (XSLT_NAMESPACE, "param")) {
            return None;
        }
        self.shell_content(&content, false, &|s, c| s.template_hole(c), None)
    }

    /// What the content of e (an xsl:source-document) applies templates to, if it is a shell run on the document
    /// node: wrappers (literal result elements, xsl:element) around one xsl:apply-templates with no sort, to the
    /// document node's children (no select, or node()), the document node itself (".", "/" or self::node()) or the
    /// elements a child_path selects, and all else decided by the document node alone. The xsl:apply-templates may be inside
    /// an xsl:choose or xsl:if whose tests the document node alone decides (chosen_shell), one in each branch that
    /// has one, all applying to the same.
    pub(super) fn document_shell(&self, e: u32) -> Option<Applied> {
        let content: Vec<u32> = self.children(e).into_iter().filter(|&c| !self.blank(c)).collect();
        let same = |a: &Applied, b: &Applied| a == b;
        self.shell_content(&content, true, &|s, c| {
            if s.name(c).1 == "copy-of" {
                return (s.copies_children(c) || s.flat_document(c)).then_some(Applied::Copied);
            }
            if s.name(c).1 != "apply-templates" || !s.document_params(c) {
                return None;
            }
            let Some(select) = s.attribute(c, "select") else {
                return Some(Applied::Children);
            };
            match select.chars().filter(|c| !xmlchars::is_whitespace(*c)).collect::<String>().as_str() {
                "node()" | "child::node()" => Some(Applied::Children),
                "." | "/" | "self::node()" => Some(Applied::Itself),
                _ => child_path(&*parse_xpath(select).ok()?).map(Applied::Path),
            }
        }, Some(&same))
    }

    /// Whether c (an xsl:copy-of) copies the context node's children: its select is child::node() or node(), and it
    /// has no attribute but select, copy-namespaces="yes" and copy-accumulators="no" (compiled into Instr::CopyOf's
    /// children with those two checked there).
    pub(super) fn copies_children(&self, c: u32) -> bool {
        let select = self.attribute(c, "select").map(|v| v.chars().filter(|c| !xmlchars::is_whitespace(*c)).collect::<String>());
        self.copies(c) && matches!(select.as_deref(), Some("node()" | "child::node()"))
    }

    /// Whether c (an xsl:copy-of) has no attribute but select, copy-namespaces="yes" and copy-accumulators="no".
    fn copies(&self, c: u32) -> bool {
        let names = self.doc.names();
        let first = self.doc.first_attribute_of(c);
        (first..first + self.doc.attribute_count_of(c)).all(|a| {
            let name = self.doc.attribute_name(a);
            let value = self.doc.attribute_value(a).trim_matches(xmlchars::is_whitespace);
            match (names.uri(name.fp), names.local(name.fp)) {
                ("", "select") => true,
                ("", "copy-namespaces") => matches!(value, "yes" | "true" | "1"),
                ("", "copy-accumulators") => matches!(value, "no" | "false" | "0"),
                (u, _) => !u.is_empty() && u != XSLT_NAMESPACE,
            }
        })
    }

    /// Whether c, a child of an xsl:source-document whose parent is a literal result element or xsl:element, copies
    /// the document node into that element's content, where a document node is replaced by its children (section
    /// 5.7.1): so that c is no more than its children's copy. c is an xsl:copy-of select="." (with the attributes
    /// copies_children allows), or an xsl:copy with no select or an xsl:document, with no attribute that validates or
    /// adds attributes, around one xsl:copy-of that copies the children (so that nothing written there could be an
    /// attribute of the document node, XTDE0420).
    pub(super) fn flat_document(&self, c: u32) -> bool {
        let sd = self.doc.parent_of(c);
        if sd == Document::NONE || self.doc.kind_of(sd) != NodeKind::Element {
            return false;
        }
        let holder = self.doc.parent_of(sd);
        if holder == Document::NONE || self.name(sd) != (XSLT_NAMESPACE, "source-document") || self.doc.kind_of(holder) != NodeKind::Element {
            return false;
        }
        let (uri, local) = self.name(holder);
        if uri == XSLT_NAMESPACE && local != "element" {
            return false;
        }
        let only = |allowed: &[&str]| {
            let names = self.doc.names();
            let first = self.doc.first_attribute_of(c);
            (first..first + self.doc.attribute_count_of(c)).all(|a| {
                let name = self.doc.attribute_name(a);
                match names.uri(name.fp) {
                    "" => allowed.contains(&names.local(name.fp)),
                    u => u != XSLT_NAMESPACE,
                }
            })
        };
        let copied = || {
            let content: Vec<u32> = self.children(c).into_iter().filter(|&x| !self.blank(x)).collect();
            matches!(content[..], [x] if self.name(x) == (XSLT_NAMESPACE, "copy-of") && self.copies_children(x))
        };
        match self.name(c) {
            (XSLT_NAMESPACE, "copy-of") => {
                let select = self.attribute(c, "select").map(|v| v.chars().filter(|c| !xmlchars::is_whitespace(*c)).collect::<String>());
                matches!(select.as_deref(), Some("." | "self::node()")) && self.copies(c)
            }
            (XSLT_NAMESPACE, "copy") => only(&["copy-namespaces", "inherit-namespaces", "use-when"]) && copied(),
            (XSLT_NAMESPACE, "document") => only(&["use-when"]) && copied(),
            _ => false,
        }
    }

    pub(super) fn blank(&self, c: u32) -> bool {
        match self.doc.kind_of(c) {
            NodeKind::Text => self.doc.text_of(c).chars().all(xmlchars::is_whitespace),
            NodeKind::Element => false,
            _ => true,
        }
    }

    /// Content of which one node holds the hole and the rest is decided by the spine. hole: what an
    /// xsl:apply-templates in the hole's place gives, if it may be one. With document, the shell is run on a
    /// document node: xsl:copy is no wrapper (hole_of). With same, the hole may be inside an xsl:choose or xsl:if
    /// (chosen_shell), same telling whether two branches' holes give the same.
    pub(super) fn shell_content<T>(&self, content: &[u32], document: bool, hole: &dyn Fn(&Self, u32) -> Option<T>, same: Option<Same<'_, T>>) -> Option<T> {
        let mut found = None;
        for &c in content {
            if self.node_within(c, Reach::Spine) {
                continue;
            }
            if found.is_some() || self.doc.kind_of(c) != NodeKind::Element {
                return None;
            }
            found = Some(self.shell_node(c, document, hole, same)?);
        }
        found
    }

    fn shell_node<T>(&self, c: u32, document: bool, hole: &dyn Fn(&Self, u32) -> Option<T>, same: Option<Same<'_, T>>) -> Option<T> {
        let (uri, local) = self.name(c);
        let inner = || {
            let content: Vec<u32> = self.children(c).into_iter().filter(|&x| !self.blank(x)).collect();
            self.shell_content(&content, document, hole, same)
        };
        let attributes_within = |skip: &[&str]| {
            let names = self.doc.names();
            let first = self.doc.first_attribute_of(c);
            (first..first + self.doc.attribute_count_of(c)).all(|a| {
                let name = self.doc.attribute_name(a);
                let (a_uri, a_local) = (names.uri(name.fp), names.local(name.fp));
                a_local != "use-attribute-sets" && (a_uri == XSLT_NAMESPACE || skip.contains(&a_local) || avt_within(self.doc.attribute_value(a), Reach::Spine))
            })
        };
        if uri != XSLT_NAMESPACE {
            return if attributes_within(&[]) { inner() } else { None };
        }
        match local {
            "copy" | "document" if document && self.flat_document(c) => inner(),
            "copy" if !document && self.attribute(c, "select").is_none() && attributes_within(&["copy-namespaces", "inherit-namespaces", "validation", "type", "use-when"]) => inner(),
            "element" if attributes_within(&["inherit-namespaces", "validation", "type", "use-when"]) => inner(),
            "apply-templates" | "for-each" | "iterate" | "for-each-group" | "fork" | "copy-of" => hole(self, c),
            "choose" | "if" => self.chosen_shell(c, document, hole, same?),
            _ => None,
        }
    }

    /// An xsl:choose or xsl:if c in a shell whose tests look no further than the spine (on a document node, the
    /// document node alone), so that which branch is run is known before the document is read (chosen_hole): each
    /// branch is decided by the spine or is a shell around a hole, and the holes give the same.
    fn chosen_shell<T>(&self, c: u32, document: bool, hole: &dyn Fn(&Self, u32) -> Option<T>, same: Same<'_, T>) -> Option<T> {
        let branches: Vec<u32> = if self.name(c).1 == "if" { vec![c] } else { self.children(c).into_iter().filter(|&x| !self.blank(x)).collect() };
        let mut found: Option<T> = None;
        for branch in branches {
            let (uri, local) = self.name(branch);
            if uri != XSLT_NAMESPACE || self.doc.kind_of(branch) != NodeKind::Element || !matches!(local, "if" | "when" | "otherwise") {
                return None;
            }
            let names = self.doc.names();
            let first = self.doc.first_attribute_of(branch);
            let tests_within = (first..first + self.doc.attribute_count_of(branch)).all(|a| {
                let name = self.doc.attribute_name(a);
                match (names.uri(name.fp), names.local(name.fp)) {
                    ("", "test") => parse_xpath(self.doc.attribute_value(a)).is_ok_and(|ast| within(&ast, Reach::Spine, true)),
                    (u, _) => u == XSLT_NAMESPACE,
                }
            });
            if !tests_within {
                return None;
            }
            let content: Vec<u32> = self.children(branch).into_iter().filter(|&x| !self.blank(x)).collect();
            if content.iter().all(|&x| self.node_within(x, Reach::Spine)) {
                continue;
            }
            let given = self.shell_content(&content, document, hole, Some(same))?;
            match &found {
                Some(f) if !same(f, &given) => return None,
                Some(_) => {}
                None => found = Some(given),
            }
        }
        found
    }

    /// A template shell's hole: an xsl:apply-templates with no parameters and no sort, to the children, or to the
    /// attributes and the children; or an xsl:copy-of that copies the children.
    fn template_hole(&self, c: u32) -> Option<Shell> {
        if self.name(c).1 == "copy-of" {
            return self.copies_children(c).then_some(Shell { attributes: false, copy: true });
        }
        if self.name(c).1 != "apply-templates" || self.children(c).into_iter().any(|x| !self.blank(x)) {
            return None;
        }
        let attributes = match self.attribute(c, "select").map(|s| s.chars().filter(|c| !xmlchars::is_whitespace(*c)).collect::<String>()) {
            None => false,
            Some(s) => match s.as_str() {
                "node()" | "child::node()" => false,
                "@*|node()" | "node()|@*" | "@*|child::node()" | "attribute::*|child::node()" | "attribute::*|node()" => true,
                _ => return None,
            },
        };
        Some(Shell { attributes, copy: false })
    }
}

/// Whether two branches' holes give the same (Compiler::chosen_shell).
pub(super) type Same<'s, T> = &'s dyn Fn(&T, &T) -> bool;

/// What a streamed xsl:source-document applies templates to (Compiler::document_shell).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Applied {
    /// The document node's children.
    Children,
    /// The document node.
    Itself,
    /// The elements a child_path of this many steps selects.
    Path(usize),
    /// No templates: the document node's children copied, by an xsl:copy-of (Compiler::copies_children).
    Copied,
}

/// How many steps ast has if it is a path of child steps from the document node: an optional root ("/") or context
/// item ("."), then one or more steps on the child axis with an element name test (a name or a wildcard) and no
/// predicate. All it selects are elements at that depth, in document order, none inside another.
fn child_path(ast: &Ast) -> Option<usize> {
    let steps: Vec<&Ast> = match ast.kind {
        AstKind::Step => vec![ast],
        AstKind::Path => ast.children.iter().map(|c| &**c).collect(),
        _ => return None,
    };
    let steps = match steps.split_first() {
        Some((first, rest)) if matches!(first.kind, AstKind::Root | AstKind::ContextItem) => rest,
        _ => &steps[..],
    };
    let named = |s: &&Ast| s.kind == AstKind::Step && s.children.is_empty() && s.axis == Axis::Child && s.test.as_ref().is_some_and(|t| matches!(t.kind, NodeTestKind::Name | NodeTestKind::Wildcard));
    (!steps.is_empty() && steps.iter().all(named)).then_some(steps.len())
}

/// The xsl:apply-templates a shell's body holds: inside its literal result elements, xsl:copy and xsl:element.
/// With document, the shell is run on a document node, which xsl:copy copies into a tree of its own (the hole
/// would be in that tree): none then.
pub(super) fn hole_of(body: &Body, document: bool) -> Option<&Instr> {
    hole_where(body, document, |i| matches!(i, Instr::ApplyTemplates { .. }))
}

/// As hole_of, for the instruction that is says is the hole (an xsl:apply-templates, or an xsl:for-each).
pub(super) fn hole_where(body: &Body, document: bool, is: fn(&Instr) -> bool) -> Option<&Instr> {
    let mut found = None;
    for instruction in body {
        let inner = match instruction {
            _ if is(instruction) => Some(instruction),
            Instr::Copy { .. } if document => return None,
            Instr::Element { body, .. } | Instr::ComputedElement { body, .. } | Instr::Copy { body, .. } => hole_where(body, document, is),
            _ => None,
        };
        if let Some(i) = inner {
            if found.is_some() {
                return None;
            }
            found = Some(i);
        }
    }
    found
}

/// Every xsl:apply-templates a document shell's body may reach (as hole_of), in each branch of an xsl:choose or
/// xsl:if (Compiler::chosen_shell): all must be streamable before the document is read.
pub(super) fn applied_holes(body: &Body) -> Vec<&Instr> {
    let mut holes = Vec::new();
    for instruction in body {
        match instruction {
            Instr::ApplyTemplates { .. } | Instr::CopyOf { children: true, .. } => holes.push(instruction),
            Instr::Copy { .. } => return Vec::new(),
            Instr::Element { body, .. } | Instr::ComputedElement { body, .. } | Instr::If { body, .. } | Instr::Block(body) => holes.extend(applied_holes(body)),
            Instr::Choose { whens, otherwise } => {
                for body in whens.iter().map(|(_, b)| b).chain(otherwise) {
                    holes.extend(applied_holes(body));
                }
            }
            _ => {}
        }
    }
    holes
}

/// What a shell writes, as Out takes it: until the hole, written on; after it, held back (the events after the
/// children's output).
pub(super) enum Event {
    Start(OutName, Vec<NamespaceDecl>),
    Attribute(OutName, String),
    End,
    Text(String),
    Unescaped(String),
    Comment(String),
    Pi(String, String),
    Namespace(String, String),
    NoInherit,
    Item(Item),
    Copy(NodeRef, bool),
    Bases(Option<String>, String),
}

pub(super) struct Split<'o> {
    /// None for one that holds back all it is given (Split::held).
    out: Option<&'o mut dyn Out>,
    /// Whether the output marks results (Out::keeps_marks), for one with no out.
    marks: bool,
    /// Some once the hole has been reached.
    tail: Option<Vec<Event>>,
}

impl<'o> Split<'o> {
    pub(super) fn new(out: &'o mut dyn Out) -> Self {
        Split { out: Some(out), marks: false, tail: None }
    }

    /// One that holds back all it is given (an xsl:fork branch's result, written once the branches before it have
    /// been), for an output that marks results or not.
    pub(super) fn held(marks: bool) -> Split<'static> {
        Split { out: None, marks, tail: Some(Vec::new()) }
    }

    /// What was held back after the hole, if it was reached.
    pub(super) fn into_tail(self) -> Option<Vec<Event>> {
        self.tail
    }

    fn hold(&mut self, event: Event, write: impl FnOnce(&mut dyn Out) -> R) -> R {
        match (&mut self.tail, &mut self.out) {
            (Some(tail), _) => {
                tail.push(event);
                Ok(())
            }
            (None, Some(out)) => write(&mut **out),
            (None, None) => Ok(()),
        }
    }
}

pub(super) fn replay(events: Vec<Event>, out: &mut dyn Out) -> R {
    for event in events {
        match event {
            Event::Start(name, namespaces) => out.start_element(&name, &namespaces)?,
            Event::Attribute(name, value) => out.attribute(&name, &value)?,
            Event::End => out.end_element()?,
            Event::Text(t) => out.text(&t)?,
            Event::Unescaped(t) => out.text_unescaped(&t)?,
            Event::Comment(t) => out.comment(&t)?,
            Event::Pi(target, data) => out.processing_instruction(&target, &data)?,
            Event::Namespace(prefix, uri) => out.namespace(&prefix, &uri)?,
            Event::NoInherit => out.no_inherit(),
            Event::Item(item) => out.item(&item)?,
            Event::Copy(node, namespaces) => out.copy(&node, namespaces)?,
            Event::Bases(base, instruction) => out.copy_bases(&|| base.clone(), &instruction),
        }
    }
    Ok(())
}

impl Out for Split<'_> {
    fn start_element(&mut self, name: &OutName, namespaces: &[NamespaceDecl]) -> R {
        self.hold(Event::Start(name.clone(), namespaces.to_vec()), |o| o.start_element(name, namespaces))
    }
    fn attribute(&mut self, name: &OutName, value: &str) -> R {
        self.hold(Event::Attribute(name.clone(), value.to_owned()), |o| o.attribute(name, value))
    }
    fn end_element(&mut self) -> R {
        self.hold(Event::End, |o| o.end_element())
    }
    fn text(&mut self, text: &str) -> R {
        self.hold(Event::Text(text.to_owned()), |o| o.text(text))
    }
    fn text_unescaped(&mut self, text: &str) -> R {
        self.hold(Event::Unescaped(text.to_owned()), |o| o.text_unescaped(text))
    }
    fn keeps_marks(&self) -> bool {
        self.out.as_ref().map_or(self.marks, |o| o.keeps_marks())
    }
    fn comment(&mut self, text: &str) -> R {
        self.hold(Event::Comment(text.to_owned()), |o| o.comment(text))
    }
    fn processing_instruction(&mut self, target: &str, data: &str) -> R {
        self.hold(Event::Pi(target.to_owned(), data.to_owned()), |o| o.processing_instruction(target, data))
    }
    fn namespace(&mut self, prefix: &str, uri: &str) -> R {
        self.hold(Event::Namespace(prefix.to_owned(), uri.to_owned()), |o| o.namespace(prefix, uri))
    }
    fn no_inherit(&mut self) {
        match (&mut self.tail, &mut self.out) {
            (Some(tail), _) => tail.push(Event::NoInherit),
            (None, Some(out)) => out.no_inherit(),
            (None, None) => {}
        }
    }
    fn item(&mut self, item: &Item) -> R {
        self.hold(Event::Item(item.clone()), |o| o.item(item))
    }
    fn copy(&mut self, node: &NodeRef, copy_namespaces: bool) -> R {
        self.hold(Event::Copy(node.clone(), copy_namespaces), |o| o.copy(node, copy_namespaces))
    }
    fn copy_bases(&mut self, of: &dyn Fn() -> Option<String>, instruction: &str) {
        match (&mut self.tail, &mut self.out) {
            (Some(tail), _) => tail.push(Event::Bases(of(), instruction.to_owned())),
            (None, Some(out)) => out.copy_bases(of, instruction),
            (None, None) => {}
        }
    }
    fn hole(&mut self) -> R {
        if self.tail.is_some() {
            return Err(XPathError::new("XPST0003", "a streamed template rule reached its xsl:apply-templates twice"));
        }
        self.tail = Some(Vec::new());
        Ok(())
    }
}

/// The attributes of node, as xsl:apply-templates select="@*" gives them.
fn attributes(node: &NodeRef) -> Sequence {
    iterate_axis(node, Axis::Attribute).map(Item::Node).collect()
}

/// The stream read on, as StreamCursor reports what it cannot read.
pub(super) type Unreadable<'a> = &'a dyn Fn(String) -> XPathError;

impl Transformer {
    /// The element whose start the cursor's last step read passed over: the cursor is left at its end.
    fn pass_over(&self, cursor: &mut StreamCursor<'_>, ctx: &mut Ctx<'_>, unreadable: Unreadable<'_>) -> R {
        let depth = cursor.depth();
        loop {
            match self.stream_step(cursor, ctx, unreadable)? {
                None => return Err(unreadable("the document ends inside an element".to_owned())),
                Some(StreamStep::EndElement) if cursor.depth() < depth => return Ok(()),
                Some(_) => {}
            }
        }
    }

    /// Whether templates applied in mode can be applied as the stream is read: every pattern of the mode, and of the
    /// modes its rules apply in turn (Template::applies, again and again), is motionless and every such rule's
    /// template snapshot_safe (a rule applied to a cut, in this mode or another, sees the cut alone), and none of
    /// these modes checks for rules that clash or validates.
    pub(super) fn streamable_mode(&self, mode: usize) -> bool {
        let s = &self.stylesheet;
        let mut modes = vec![mode];
        let mut next = 0;
        while let Some(&m) = modes.get(next) {
            next += 1;
            let m = &s.modes[m];
            if m.typed || m.fail_on_multiple || m.warn_on_multiple || m.warn_on_no_match {
                return false;
            }
            for &r in &m.rules {
                let rule = &s.rules[r];
                let template = &s.templates[rule.template];
                if !rule.motionless || !(template.snapshot_safe || template.document_only) {
                    return false;
                }
                for &a in &template.applies {
                    if !modes.contains(&a) {
                        modes.push(a);
                    }
                }
            }
        }
        true
    }

    /// Templates applied in mode to the node the cursor's last step started (the document node or an element),
    /// at position among its siblings, as the stream is read; the cursor is left at its end.
    pub(super) fn stream_node(&self, cursor: &mut StreamCursor<'_>, mode: usize, position: usize, ctx: &mut Ctx<'_>, out: &mut dyn Out, unreadable: Unreadable<'_>) -> Result<(), XPathError> {
        let spine = cursor.spine().map_err(|e| unreadable(e.describe()))?;
        let result = self.stream_spine(cursor, spine.clone(), mode, position, ctx, out, unreadable);
        // Done with the node: its spine goes back to the cursor for the next one's buffers.
        if matches!(&ctx.item, Some(Item::Node(n)) if Arc::ptr_eq(&n.doc, &spine.doc)) {
            ctx.item = None;
        }
        cursor.recycle(spine);
        result
    }

    #[allow(clippy::too_many_arguments)]
    fn stream_spine(&self, cursor: &mut StreamCursor<'_>, spine: NodeRef, mode: usize, position: usize, ctx: &mut Ctx<'_>, out: &mut dyn Out, unreadable: Unreadable<'_>) -> Result<(), XPathError> {
        let item = Item::Node(spine.clone());
        (ctx.item, ctx.position, ctx.size) = (Some(item.clone()), position, 0);
        let s = &self.stylesheet;
        let mut chosen = None;
        for (place, &r) in s.modes[mode].rules.iter().enumerate() {
            if self.rule_matches(&s.rules[r], &item, ctx)? {
                chosen = Some((place, r));
                break;
            }
        }
        let tunnel = ctx.tunnel.clone();
        match chosen {
            Some((place, r)) => {
                let template = &s.templates[s.rules[r].template];
                let document = spine.kind() == NodeKind::Document;
                // A plan reads the document as it needs it, not each node as the accumulators' traversal needs.
                if document
                    && let Some(plan) = template.document_plan.as_deref()
                    && self.streamed_accumulators(cursor.stream_number(), ctx).is_none()
                {
                    let saved = (ctx.mode, ctx.rule);
                    (ctx.mode, ctx.rule) = (mode, Some((mode, place)));
                    if self.plan_streams(plan, ctx) {
                        // The rule has no parameters: what is passed to the node is set aside.
                        let passing = std::mem::take(&mut ctx.passing);
                        let result = self.run_rule_plan(template, plan, tunnel, cursor, ctx, out, unreadable);
                        ctx.passing = passing;
                        (ctx.mode, ctx.rule) = saved;
                        return result;
                    }
                    (ctx.mode, ctx.rule) = saved;
                }
                let hole = template.shell.filter(|_| template.as_type.is_none()).and_then(|shell| {
                    let hole = if shell.copy { hole_where(&template.body, document, |i| matches!(i, Instr::CopyOf { children: true, .. })) } else { hole_of(&template.body, document) };
                    hole.map(|h| (shell, h))
                });
                let fits = hole.filter(|(shell, h)| shell.copy || matches!(h, Instr::ApplyTemplates { mode: m, params, sort, .. } if params.is_empty() && sort.is_empty() && match m { ModeRef::Current => true, ModeRef::Mode(m) => *m == mode }));
                let Some((shell, hole)) = fits else {
                    return self.stream_cut(cursor, mode, position, ctx, out, unreadable);
                };
                let saved = (ctx.mode, ctx.rule);
                (ctx.mode, ctx.rule) = (mode, Some((mode, place)));
                // The rule is given the parameters passed to the node; its hole passes none to the children.
                let passing = std::mem::take(&mut ctx.passing);
                let result = 'rule: {
                    let before = ctx.state.set_hole(Some(hole));
                    let mut split = Split::new(&mut *out);
                    let result = self.invoke(template, &passing, tunnel.clone(), ctx, &mut split);
                    ctx.state.restore_hole(before);
                    (ctx.mode, ctx.rule) = saved;
                    if let Err(e) = result {
                        break 'rule Err(e);
                    }
                    let Some(tail) = split.tail else {
                        // Shell and hole_of make sure the body reaches its xsl:apply-templates and writes to this Out.
                        break 'rule Err(XPathError::new("FOER0000", "a streamed template rule did not reach its xsl:apply-templates"));
                    };
                    if let Instr::CopyOf { base, .. } = hole {
                        // The children copied as they are read.
                        break 'rule self.stream_copy(cursor, None, base, ctx, out, unreadable).and_then(|()| replay(tail, out));
                    }
                    let offset = match shell.attributes {
                        true => match self.apply_attributes(&spine, mode, &tunnel, ctx, out) {
                            Ok(n) => n,
                            Err(e) => break 'rule Err(e),
                        },
                        false => 0,
                    };
                    self.stream_children(cursor, mode, offset, ctx, out, unreadable).and_then(|()| replay(tail, out))
                };
                ctx.passing = passing;
                result
            }
            None => {
                let document = spine.kind() == NodeKind::Document;
                let (ctx_mode, ctx_rule) = (ctx.mode, ctx.rule);
                (ctx.mode, ctx.rule) = (mode, None);
                let result = match s.modes[mode].on_no_match {
                    OnNoMatch::TextOnlyCopy => self.stream_children(cursor, mode, 0, ctx, out, unreadable),
                    // The built-in rules apply templates to the attributes and to the children apart: positions
                    // start again.
                    OnNoMatch::ShallowSkip => self.apply_attributes(&spine, mode, &tunnel, ctx, out).and_then(|_| self.stream_children(cursor, mode, 0, ctx, out, unreadable)),
                    OnNoMatch::DeepSkip if document => self.stream_children(cursor, mode, 0, ctx, out, unreadable),
                    OnNoMatch::DeepSkip => self.stream_cut_of(cursor, true, ctx, unreadable).map(|_| ()),
                    OnNoMatch::ShallowCopy => self.copy_item(&item, true, &self.stylesheet.base_uri, ctx, out, |s, ctx, out| {
                        s.apply_attributes(&spine, mode, &tunnel, ctx, out)?;
                        s.stream_children(cursor, mode, 0, ctx, out, unreadable)
                    }),
                    OnNoMatch::DeepCopy if !document => self.stream_copy(cursor, Some(&spine), &self.stylesheet.base_uri, ctx, out, unreadable),
                    OnNoMatch::DeepCopy | OnNoMatch::Fail => {
                        (ctx.mode, ctx.rule) = (ctx_mode, ctx_rule);
                        return self.stream_cut(cursor, mode, position, ctx, out, unreadable);
                    }
                };
                (ctx.mode, ctx.rule) = (ctx_mode, ctx_rule);
                result
            }
        }
    }

    /// The template rule for a streamed document node run as its plan says, as the stream is read: as invoke runs a
    /// template, with no focus (the plan gives its own, as a streamable xsl:source-document's content has).
    #[allow(clippy::too_many_arguments)]
    fn run_rule_plan(&self, template: &super::instructions::Template, plan: &super::source_document::StreamPlan, tunnel: Arc<Params>, cursor: &mut StreamCursor<'_>, ctx: &mut Ctx<'_>, out: &mut dyn Out, unreadable: Unreadable<'_>) -> Result<(), XPathError> {
        ctx.dc.enter_call()?;
        let frame = std::mem::replace(&mut ctx.frame, vec![Sequence::new(); template.frame_size]);
        let tunnel = std::mem::replace(&mut ctx.tunnel, tunnel);
        let focus = (ctx.item.take(), ctx.position, ctx.size);
        let result = ctx.dc.tick().and_then(|()| self.invoking(ctx, |s, ctx| s.run_plan(plan, cursor, ctx, out, unreadable)));
        (ctx.item, ctx.position, ctx.size) = focus;
        ctx.frame = frame;
        ctx.tunnel = tunnel;
        ctx.dc.leave_call();
        result
    }

    /// A streamed xsl:source-document's content (body, a document shell around hole) run as the stream is read,
    /// the cursor at the document's start: what the body writes before the hole written, templates applied in mode
    /// to what applied names, then what it writes after.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn stream_document(&self, cursor: &mut StreamCursor<'_>, body: &Body, applied: Applied, ctx: &mut Ctx<'_>, out: &mut dyn Out, unreadable: Unreadable<'_>) -> Result<(), XPathError> {
        let document = cursor.spine().map_err(|e| unreadable(e.describe()))?;
        (ctx.item, ctx.position, ctx.size) = (Some(Item::Node(document)), 1, 1);
        let Some(hole) = self.chosen_hole(body, ctx)? else {
            // The branches chosen hold no xsl:apply-templates: the content is decided by the document node alone, and
            // the rest of the document is not read (chapter 2, streamed validation).
            return self.body(body, ctx, out);
        };
        let before = ctx.state.set_hole(Some(hole));
        let kept = ctx.state.set_hole_params(None);
        let mut split = Split::new(&mut *out);
        let result = self.body(body, ctx, &mut split);
        ctx.state.restore_hole(before);
        let passed = ctx.state.set_hole_params(kept);
        result?;
        let Some(tail) = split.tail else {
            return Err(XPathError::new("FOER0000", "a streamed xsl:source-document did not reach its xsl:apply-templates"));
        };
        let (mode, select) = match hole {
            Instr::ApplyTemplates { mode: ModeRef::Current, select, .. } => (ctx.mode, select),
            Instr::ApplyTemplates { mode: ModeRef::Mode(m), select, .. } => (*m, select),
            Instr::CopyOf { base, .. } => {
                // Applied::Copied: the children copied as they are read.
                self.stream_copy(cursor, None, base, ctx, out, unreadable)?;
                return replay(tail, out);
            }
            _ => return Err(XPathError::new("FOER0000", "a streamed xsl:source-document's hole is no xsl:apply-templates")),
        };
        // The parameters the hole passed (Compiler::document_params) reach the templates applied: the tunnel ones
        // all of them, the others those applied to what the hole applies to (and, through the built-in rules, to
        // their children).
        let (normal, tunnel) = passed.unwrap_or_else(|| (Arc::default(), ctx.tunnel.clone()));
        let tunnel = std::mem::replace(&mut ctx.tunnel, tunnel);
        let passing = std::mem::replace(&mut ctx.passing, normal);
        let result = self.stream_applied(cursor, mode, applied, select, ctx, out, unreadable);
        (ctx.tunnel, ctx.passing) = (tunnel, passing);
        result?;
        replay(tail, out)
    }

    /// Templates applied in mode to what applied names, as stream_document reaches its hole.
    #[allow(clippy::too_many_arguments)]
    fn stream_applied(&self, cursor: &mut StreamCursor<'_>, mode: usize, applied: Applied, select: &Expr, ctx: &mut Ctx<'_>, out: &mut dyn Out, unreadable: Unreadable<'_>) -> Result<(), XPathError> {
        match applied {
            Applied::Children => self.stream_children(cursor, mode, 0, ctx, out, unreadable)?,
            Applied::Itself => self.stream_node(cursor, mode, 1, ctx, out, unreadable)?,
            // stream_document copies the children itself.
            Applied::Copied => return Err(XPathError::new("FOER0000", "a streamed xsl:source-document copies with no xsl:apply-templates")),
            Applied::Path(depth) => {
                ctx.dc.enter_call()?;
                let saved = (ctx.item.take(), ctx.position, ctx.size);
                let result = self.stream_selected(cursor, mode, depth, select, ctx, out, unreadable);
                (ctx.item, ctx.position, ctx.size) = saved;
                ctx.dc.leave_call();
                result?;
            }
        }
        Ok(())
    }

    /// The xsl:apply-templates a document shell's body reaches when run with ctx's focus (hole_of): an xsl:choose or
    /// xsl:if (Compiler::chosen_shell) is decided as it will be when the body is run, its tests looking at the
    /// document node alone.
    fn chosen_hole<'b>(&self, body: &'b Body, ctx: &mut Ctx<'_>) -> Result<Option<&'b Instr>, XPathError> {
        let mut found = None;
        for instruction in body {
            let inner = match instruction {
                Instr::ApplyTemplates { .. } | Instr::CopyOf { children: true, .. } => Some(instruction),
                Instr::Copy { .. } => return Ok(None),
                Instr::Element { body, .. } | Instr::ComputedElement { body, .. } | Instr::Block(body) => self.chosen_hole(body, ctx)?,
                Instr::If { test, body } => match effective_boolean_value(&self.eval(test, ctx)?)? {
                    true => self.chosen_hole(body, ctx)?,
                    false => None,
                },
                Instr::Choose { whens, otherwise } => {
                    let mut chosen = otherwise.as_ref();
                    for (test, body) in whens {
                        if effective_boolean_value(&self.eval(test, ctx)?)? {
                            chosen = Some(body);
                            break;
                        }
                    }
                    match chosen {
                        Some(body) => self.chosen_hole(body, ctx)?,
                        None => None,
                    }
                }
                _ => None,
            };
            if let Some(i) = inner {
                if found.is_some() {
                    return Ok(None);
                }
                found = Some(i);
            }
        }
        Ok(found)
    }

    /// Templates applied in mode to the elements select (a child_path of depth steps) selects, each as its start is
    /// read: the path run on its spine selects it or not. Those it does not select are passed over unread.
    #[allow(clippy::too_many_arguments)]
    fn stream_selected(&self, cursor: &mut StreamCursor<'_>, mode: usize, depth: usize, select: &Expr, ctx: &mut Ctx<'_>, out: &mut dyn Out, unreadable: Unreadable<'_>) -> Result<(), XPathError> {
        let mut position = 0;
        loop {
            // The last node's spine is let go before the step, so that the cursor can reuse it.
            ctx.item = None;
            let Some(step) = self.stream_step(cursor, ctx, unreadable)? else {
                break;
            };
            ctx.dc.tick()?;
            if step != StreamStep::StartElement || cursor.depth() != depth {
                continue;
            }
            let root = NodeRef::root(&cursor.spine().map_err(|e| unreadable(e.describe()))?.doc);
            (ctx.item, ctx.position, ctx.size) = (Some(Item::Node(root)), 1, 1);
            if self.eval(select, ctx)?.is_empty() {
                self.pass_over(cursor, ctx, unreadable)?;
                continue;
            }
            position += 1;
            self.stream_node(cursor, mode, position, ctx, out, unreadable)?;
        }
        Ok(())
    }

    /// Templates applied to node's attributes, as the built-in rules and a shell selecting "@*|node()" do; how many
    /// there were (the children's positions come after).
    fn apply_attributes(&self, node: &NodeRef, mode: usize, tunnel: &Arc<Params>, ctx: &mut Ctx<'_>, out: &mut dyn Out) -> Result<usize, XPathError> {
        let items = attributes(node);
        let n = items.len();
        if n > 0 {
            ctx.dc.enter_call()?;
            let passing = ctx.passing.clone();
            let result = self.apply(items, mode, &passing, tunnel, ctx, out);
            ctx.dc.leave_call();
            result?;
        }
        Ok(n)
    }

    /// A deep copy of the element whose start the cursor's last step read (spine: the built-in deep-copy rule), or with
    /// None of the children of the node the cursor is at (an xsl:copy-of, Applied::Copied or Shell::copy), written as the
    /// stream is read rather than from a cut: each element started, with its in-scope namespaces and attributes, as
    /// its start tag is read, each leaf copied as it comes and each element ended at its end tag. Whitespace stripping
    /// drops text as it would from a cut. base: the base URI of the instruction copying. The cursor is left at the
    /// end of the element copied, or of the node whose children are.
    #[allow(clippy::too_many_arguments)]
    fn stream_copy(&self, cursor: &mut StreamCursor<'_>, spine: Option<&NodeRef>, base: &str, ctx: &mut Ctx<'_>, out: &mut dyn Out, unreadable: Unreadable<'_>) -> Result<(), XPathError> {
        let start = |node: &NodeRef, out: &mut dyn Out| -> Result<(), XPathError> {
            super::eval::start_copy(node, true, base, out)?;
            for attribute in attributes(node) {
                if let Item::Node(a) = attribute {
                    out.copy(&a, true)?;
                }
            }
            Ok(())
        };
        let mut depth = 0usize;
        if let Some(spine) = spine {
            start(spine, out)?;
            depth = 1;
        }
        loop {
            let Some(step) = self.stream_step(cursor, ctx, unreadable)? else {
                return Err(unreadable("the document ends inside an element".to_owned()));
            };
            ctx.dc.tick()?;
            match step {
                StreamStep::EndElement if depth > 0 => {
                    out.end_element()?;
                    depth -= 1;
                    if depth == 0 && spine.is_some() {
                        return Ok(());
                    }
                }
                // With no spine, the end of the node whose children are copied.
                StreamStep::EndElement | StreamStep::EndDocument if depth == 0 && spine.is_none() => return Ok(()),
                StreamStep::EndElement => return Err(unreadable("an element ends outside any element".to_owned())),
                StreamStep::EndDocument => return Err(unreadable("the document ends inside an element".to_owned())),
                StreamStep::StartDocument => return Err(unreadable("a document starts inside a document".to_owned())),
                StreamStep::StartElement => {
                    let element = cursor.spine().map_err(|e| unreadable(e.describe()))?;
                    let result = start(&element, out);
                    cursor.recycle(element);
                    result?;
                    depth += 1;
                }
                StreamStep::Text | StreamStep::Comment | StreamStep::ProcessingInstruction => {
                    let leaf = cursor.spine().map_err(|e| unreadable(e.describe()))?;
                    if step == StreamStep::Text && cursor.leaf_text().is_some_and(|t| t.chars().all(xmlchars::is_whitespace)) {
                        let count = leaf.doc.node_count();
                        if ctx.dc.filtered(leaf.doc.clone()).node_count() < count {
                            continue;
                        }
                    }
                    out.copy(&leaf, true)?;
                }
            }
        }
    }

    /// The current node (of a start step) cut from the stream with its ancestors and all under it, and templates
    /// applied to it in mode. Whitespace stripping removes text under the node alone: the node keeps its place.
    fn stream_cut(&self, cursor: &mut StreamCursor<'_>, mode: usize, position: usize, ctx: &mut Ctx<'_>, out: &mut dyn Out, unreadable: Unreadable<'_>) -> Result<(), XPathError> {
        #[cfg(test)]
        super::source_document::CUTS.with(|n| n.set(n.get() + 1));
        let (doc, at) = self.stream_cut_of(cursor, true, ctx, unreadable)?;
        let (tunnel, passing) = (ctx.tunnel.clone(), ctx.passing.clone());
        (ctx.item, ctx.position, ctx.size) = (Some(Item::Node(NodeRef::node(&doc, at))), position, 0);
        self.apply_one(mode, Candidates::From(0), &passing, &tunnel, ctx, out)
    }

    /// Templates applied in mode to the children of the node whose start the cursor's last step read, each as its
    /// step is read, their positions after offset; the cursor is left at the node's end.
    pub(super) fn stream_children(&self, cursor: &mut StreamCursor<'_>, mode: usize, offset: usize, ctx: &mut Ctx<'_>, out: &mut dyn Out, unreadable: Unreadable<'_>) -> Result<(), XPathError> {
        ctx.dc.enter_call()?;
        let saved = (ctx.item.take(), ctx.position, ctx.size);
        let result = self.streaming_children(cursor, mode, offset, ctx, out, unreadable);
        (ctx.item, ctx.position, ctx.size) = saved;
        ctx.dc.leave_call();
        result
    }

    fn streaming_children(&self, cursor: &mut StreamCursor<'_>, mode: usize, offset: usize, ctx: &mut Ctx<'_>, out: &mut dyn Out, unreadable: Unreadable<'_>) -> Result<(), XPathError> {
        let mut position = offset;
        loop {
            // The last child's spine is let go before the step, so that the cursor can reuse it.
            ctx.item = None;
            let Some(step) = self.stream_step(cursor, ctx, unreadable)? else {
                return Err(unreadable("the document ends inside an element".to_owned()));
            };
            ctx.dc.tick()?;
            match step {
                StreamStep::EndElement | StreamStep::EndDocument => return Ok(()),
                StreamStep::StartDocument => return Err(unreadable("a document starts inside a document".to_owned())),
                StreamStep::StartElement => {
                    position += 1;
                    self.stream_node(cursor, mode, position, ctx, out, unreadable)?;
                }
                StreamStep::Text | StreamStep::Comment | StreamStep::ProcessingInstruction => {
                    // The leaf's spine is its snapshot: its ancestors with their attributes, and the leaf.
                    let spine = cursor.spine().map_err(|e| unreadable(e.describe()))?;
                    let node = if step == StreamStep::Text && cursor.leaf_text().is_some_and(|t| t.chars().all(xmlchars::is_whitespace)) {
                        let count = spine.doc.node_count();
                        let doc = ctx.dc.filtered(spine.doc.clone());
                        if doc.node_count() < count {
                            // A text node stripping removes is no child: it takes no position.
                            continue;
                        }
                        NodeRef::node(&doc, spine.index)
                    } else {
                        spine
                    };
                    position += 1;
                    let (tunnel, passing) = (ctx.tunnel.clone(), ctx.passing.clone());
                    (ctx.item, ctx.position, ctx.size) = (Some(Item::Node(node)), position, 0);
                    self.apply_one(mode, Candidates::From(0), &passing, &tunnel, ctx, out)?;
                }
            }
        }
    }
}
