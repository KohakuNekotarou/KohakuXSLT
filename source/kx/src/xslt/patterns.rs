//! Patterns (XSLT 3.0 section 5.5): a match attribute parsed by the XPath parser and taken apart into its
//! alternatives, each with its default priority (section 6.5). A path pattern is matched from its last step back:
//! each step's node test, its predicates (the step evaluated from the node's parent, so that positions count as
//! the step counts them), then the parent - or any ancestor after a '//'. The first step of a relative path also
//! matches a parentless node (child-or-top, section 5.5.3: its predicates evaluated on the node itself), and
//! document-node() there is a self step. Predicates that are surely boolean and do not read the focus's position
//! (position(), last()) are evaluated on the node itself (self::test[...]): the same answer as from the parent,
//! without selecting every sibling. A predicate pattern (.[...]) is evaluated with the item as its context.
//! Patterns that begin with a function call (id, key, doc, root) or a variable, and the axes but child, attribute,
//! namespace and descendant, come later (KXNI0001).

use super::instructions::{Expr, VarRef};
use crate::core::error::{Place, XPathError};
use crate::tree::{Axis, NodeKind, NodeRef};
use crate::xdm::item::{Item, Sequence};
use crate::xpath::StaticContext;
use crate::xpath::ast::{Ast, AstKind, NodeTest, NodeTestKind};
use crate::xpath::compiler::compile_ast;
use crate::xpath::node_test::{NodeTestC, matches_node, resolve_node_test};
use crate::xpath::parser::parse_xpath;

/// One alternative of a pattern.
pub(crate) enum Pattern {
    /// "/": a document node.
    Root,
    Path(PathPattern),
    /// .[...] (or "."): the expression's value is not empty for the item.
    Predicate(Expr),
}

pub(crate) struct PathPattern {
    steps: Vec<PatternStep>,
    /// The path begins with '/' (its first step's node a child, or with '//' a descendant, of a document node).
    rooted: bool,
}

struct PatternStep {
    /// The kind a name test matches: the principal node kind of the step's axis.
    principal: NodeKind,
    test: NodeTestC,
    /// The step with its predicates, to evaluate from the node's parent.
    filter: Option<Expr>,
    /// The step on the self axis with its predicates, to evaluate on the node itself: always when there is no
    /// filter, else only for a node without a parent (the first step of a relative path).
    self_filter: Option<Expr>,
    /// document-node() as the first step of a relative path: it matches the document node itself.
    document_self: bool,
    /// A '//' comes before the step (or its axis is descendant): any ancestor, not only the parent, matches the step
    /// before.
    descendant_before: bool,
}

fn not_a_pattern(text: &str) -> XPathError {
    XPathError::new("XTSE0340", format!("\"{text}\" is not a pattern"))
}

fn later(text: &str) -> XPathError {
    XPathError::new("KXNI0001", format!("the pattern \"{text}\" (a function call or a variable, or an axis other than child, attribute, namespace and descendant) is not implemented yet"))
}

/// The default priority of a single step's node test (section 6.5's table).
fn test_priority(t: &NodeTest) -> f64 {
    match t.kind {
        NodeTestKind::Name => 0.0,
        // p:*, *:l, and Q{uri}* (p:* written another way, W3C bug 30375).
        NodeTestKind::Wildcard if t.name.braced || !t.name.prefix.is_empty() || !t.name.local.is_empty() => -0.25,
        NodeTestKind::Pi if !t.pi_target.is_empty() => 0.0,
        NodeTestKind::Element | NodeTestKind::Attribute => {
            if !t.has_name || (t.wildcard_name && !t.has_type) {
                -0.5
            } else if t.has_type && !t.wildcard_name {
                0.25
            } else {
                0.0
            }
        }
        NodeTestKind::SchemaElement | NodeTestKind::SchemaAttribute => 0.25,
        NodeTestKind::Document => t.document_element.as_deref().map_or(-0.5, test_priority),
        _ => -0.5,
    }
}

/// The alternatives of the pattern text, in order, each with its default priority; sc and vars as the expressions
/// of the element that holds the pattern have them.
pub(crate) fn compile_pattern(text: &str, sc: &StaticContext, vars: &[VarRef]) -> Result<Vec<(Pattern, f64)>, XPathError> {
    let ast = parse_xpath(text)?;
    let mut alternatives: Vec<Box<Ast>> = Vec::new();
    let mut pending = vec![ast];
    while let Some(mut a) = pending.pop() {
        if a.kind == AstKind::Union {
            pending.extend(std::mem::take(&mut a.children).into_iter().rev());
        } else {
            alternatives.push(a);
        }
    }
    alternatives.iter_mut().map(|a| alternative(a, text, sc, vars)).collect()
}

/// Functions that return xs:boolean (fn namespace, written unprefixed or fn:).
const BOOLEAN_FUNCTIONS: &[&str] = &[
    "boolean", "contains", "contains-token", "deep-equal", "doc-available", "element-available", "empty", "ends-with", "exists", "false", "function-available",
    "has-children", "lang", "matches", "not", "starts-with", "true", "type-available", "unparsed-text-available",
];

fn is_fn(name: &crate::xpath::ast::QName) -> bool {
    if name.braced { name.uri == crate::xpath::context::FN_NAMESPACE } else { name.prefix.is_empty() || name.prefix == "fn" }
}

/// Whether the value of a is surely a boolean or nodes (so a predicate of it is a test, not a position).
fn surely_boolean(a: &Ast) -> bool {
    match a.kind {
        AstKind::GeneralCompare | AstKind::ValueCompare | AstKind::NodeCompare | AstKind::InstanceOf | AstKind::CastableAs | AstKind::And | AstKind::Or => true,
        AstKind::Some | AstKind::Every | AstKind::Step | AstKind::Root => true,
        AstKind::Path => a.children.last().is_some_and(|c| c.kind == AstKind::Step),
        AstKind::Union | AstKind::IntersectExcept => a.children.iter().all(|c| surely_boolean(c) && matches!(c.kind, AstKind::Path | AstKind::Step | AstKind::Root)),
        AstKind::If => a.children.len() == 3 && surely_boolean(&a.children[1]) && surely_boolean(&a.children[2]),
        AstKind::FunctionCall => is_fn(&a.name) && BOOLEAN_FUNCTIONS.contains(&a.name.local.as_str()),
        _ => false,
    }
}

/// Whether a calls (or names) position() or last() anywhere in it.
fn reads_position(a: &Ast) -> bool {
    let mut pending = vec![a];
    while let Some(x) = pending.pop() {
        if matches!(x.kind, AstKind::FunctionCall | AstKind::NamedFunctionRef) && is_fn(&x.name) && (x.name.local == "position" || x.name.local == "last") {
            return true;
        }
        pending.extend(x.children.iter().map(|c| c.as_ref()));
    }
    false
}

fn expr(ast: &Ast, sc: &StaticContext, vars: &[VarRef]) -> Result<Expr, XPathError> {
    Ok(Expr { xpath: compile_ast(ast, sc)?, vars: vars.to_vec() })
}

fn alternative(ast: &mut Ast, text: &str, sc: &StaticContext, vars: &[VarRef]) -> Result<(Pattern, f64), XPathError> {
    match ast.kind {
        AstKind::ContextItem => Ok((Pattern::Predicate(expr(ast, sc, vars)?), -1.0)),
        AstKind::Postfix if ast.children.first().is_some_and(|c| c.kind == AstKind::ContextItem) => {
            if !ast.children[1..].iter().all(|c| c.kind == AstKind::Predicate) {
                return Err(not_a_pattern(text));
            }
            let priority = if ast.children.len() > 1 { 1.0 } else { -1.0 };
            Ok((Pattern::Predicate(expr(ast, sc, vars)?), priority))
        }
        AstKind::Root => Ok((Pattern::Root, -0.5)),
        AstKind::Step => path(vec![ast], text, sc, vars),
        AstKind::Path => path(ast.children.iter_mut().map(|c| c.as_mut()).collect(), text, sc, vars),
        AstKind::FunctionCall | AstKind::VarRef | AstKind::Postfix | AstKind::IntersectExcept => Err(later(text)),
        _ => Err(not_a_pattern(text)),
    }
}

fn path(parts: Vec<&mut Ast>, text: &str, sc: &StaticContext, vars: &[VarRef]) -> Result<(Pattern, f64), XPathError> {
    let mut rooted = false;
    let mut steps: Vec<PatternStep> = Vec::new();
    let mut descendant = false;
    let mut slashes = false;
    let mut last_test = None;
    for (i, part) in parts.into_iter().enumerate() {
        match part.kind {
            AstKind::Root if i == 0 => rooted = true,
            AstKind::Step => {
                let test = part.test.as_deref().cloned().ok_or_else(|| not_a_pattern(text))?;
                if part.axis == Axis::DescendantOrSelf && test.kind == NodeTestKind::AnyKind && part.children.is_empty() {
                    descendant = true;
                    slashes = true;
                    continue;
                }
                let principal = match part.axis {
                    Axis::Child | Axis::Descendant => NodeKind::Element,
                    Axis::Attribute => NodeKind::Attribute,
                    Axis::Namespace => NodeKind::Namespace,
                    _ => return Err(later(text)),
                };
                if part.axis == Axis::Descendant && !part.children.is_empty() {
                    return Err(later(text));
                }
                let first = steps.is_empty() && !rooted && !descendant;
                let compiled = resolve_node_test(&test, sc, principal == NodeKind::Element, Place { line: part.line, column: part.column })?;
                let document_self = first && part.axis == Axis::Child && test.kind == NodeTestKind::Document;
                let has_predicates = !part.children.is_empty();
                let tests = part.children.iter().all(|p| p.children.first().is_some_and(|e| surely_boolean(e) && !reads_position(e)));
                let on_self = has_predicates && (tests || document_self);
                let filter = if has_predicates && !on_self { Some(expr(part, sc, vars)?) } else { None };
                let self_filter = if on_self || (has_predicates && first) {
                    let axis = std::mem::replace(&mut part.axis, Axis::SelfAxis);
                    let f = expr(part, sc, vars);
                    part.axis = axis;
                    Some(f?)
                } else {
                    None
                };
                steps.push(PatternStep { principal, test: compiled, filter, self_filter, document_self, descendant_before: descendant || part.axis == Axis::Descendant });
                descendant = false;
                last_test = Some(test);
            }
            AstKind::FunctionCall | AstKind::VarRef | AstKind::Postfix => return Err(later(text)),
            _ => return Err(not_a_pattern(text)),
        }
    }
    if descendant {
        return Err(not_a_pattern(text));
    }
    if steps.is_empty() {
        return if rooted { Ok((Pattern::Root, -0.5)) } else { Err(not_a_pattern(text)) };
    }
    let only = !rooted && !slashes && steps.len() == 1 && steps[0].filter.is_none() && steps[0].self_filter.is_none();
    let priority = match (only, &last_test) {
        (true, Some(t)) => test_priority(t),
        _ => 0.5,
    };
    Ok((Pattern::Path(PathPattern { steps, rooted }), priority))
}

/// Evaluates a pattern's expression with an item as its context item (and as current()).
pub(crate) type Evaluate<'a> = dyn FnMut(&Expr, &Item) -> Result<Sequence, XPathError> + 'a;

fn selects(selected: &[Item], node: &NodeRef) -> bool {
    selected.iter().any(|s| matches!(s, Item::Node(m) if m == node))
}

impl Pattern {
    /// Whether the item matches; an error evaluating a predicate is the evaluator's to report.
    pub(crate) fn matches(&self, item: &Item, eval: &mut Evaluate<'_>) -> Result<bool, XPathError> {
        match (self, item) {
            (Pattern::Root, Item::Node(n)) => Ok(n.kind() == NodeKind::Document),
            (Pattern::Predicate(e), _) => Ok(!eval(e, item)?.is_empty()),
            (Pattern::Path(p), Item::Node(n)) => p.matches(p.steps.len() - 1, n, eval),
            _ => Ok(false),
        }
    }
}

impl PathPattern {
    fn matches(&self, i: usize, node: &NodeRef, eval: &mut Evaluate<'_>) -> Result<bool, XPathError> {
        let step = &self.steps[i];
        let kind = node.kind();
        if step.document_self {
            if kind != NodeKind::Document || !matches_node(&step.test, node, NodeKind::Document) {
                return Ok(false);
            }
            return match &step.self_filter {
                Some(f) => Ok(selects(&eval(f, &Item::Node(node.clone()))?, node)),
                None => Ok(true),
            };
        }
        let on_axis = match step.principal {
            NodeKind::Attribute => kind == NodeKind::Attribute,
            NodeKind::Namespace => kind == NodeKind::Namespace,
            _ => !matches!(kind, NodeKind::Attribute | NodeKind::Namespace | NodeKind::Document),
        };
        if !on_axis || !matches_node(&step.test, node, step.principal) {
            return Ok(false);
        }
        let parent = node.parent();
        if step.filter.is_some() || step.self_filter.is_some() {
            let selected = match (&parent, &step.filter, &step.self_filter) {
                (_, None, Some(f)) | (None, Some(_), Some(f)) => eval(f, &Item::Node(node.clone()))?,
                (Some(p), Some(f), _) => eval(f, &Item::Node(p.clone()))?,
                _ => return Ok(false),
            };
            if !selects(&selected, node) {
                return Ok(false);
            }
        }
        if i == 0 {
            if !self.rooted {
                return Ok(true);
            }
            if step.descendant_before {
                let mut root = node.clone();
                while let Some(p) = root.parent() {
                    root = p;
                }
                return Ok(root.kind() == NodeKind::Document && root != *node);
            }
            return Ok(parent.is_some_and(|p| p.kind() == NodeKind::Document));
        }
        if step.descendant_before {
            let mut ancestor = parent;
            while let Some(a) = ancestor {
                if self.matches(i - 1, &a, eval)? {
                    return Ok(true);
                }
                ancestor = a.parent();
            }
            return Ok(false);
        }
        match parent {
            Some(p) => self.matches(i - 1, &p, eval),
            None => Ok(false),
        }
    }
}
