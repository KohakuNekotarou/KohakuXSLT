//! Patterns (XSLT 3.0 section 5.5): a match attribute parsed by the XPath parser and taken apart into its
//! alternatives, each with its default priority (section 6.5). A path pattern is matched from its last step back:
//! each step's node test, its predicates (the step evaluated from the node's parent, so that positions count as
//! the step counts them), then the parent - or any ancestor after a '//'. The first step of a relative path also
//! matches a parentless node (child-or-top, section 5.5.3: its predicates evaluated on the node itself), and
//! document-node() there is a self step. Predicates that are surely boolean and do not read the focus's position
//! (position(), last()) are evaluated on the node itself (self::test[...]): the same answer as from the parent,
//! without selecting every sibling. A predicate pattern (.[...]) is evaluated with the item as its context.
//! Any other selection pattern - one that begins with a variable or a call of doc, id, element-with-id or root, a
//! step on the self or descendant-or-self axis, a parenthesized one, intersect and except - is matched through its
//! equivalent expression root(.)//(EE) (section 5.5.3): evaluated once for each tree, the nodes it selects
//! remembered (Matching::selected), unless it calls current(). key() comes with xsl:key (KXNI0001).

use super::instructions::{Expr, VarRef};
use crate::core::error::{Place, XPathError};
use crate::tree::{Axis, NodeKind, NodeRef};
use crate::xdm::item::{Item, Sequence};
use crate::xpath::expr_path::root_of;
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
    Selection(Selection),
}

pub(crate) struct PathPattern {
    steps: Vec<PatternStep>,
    /// The path begins with '/' (its first step's node a child, or with '//' a descendant, of a document node).
    rooted: bool,
    /// Its first step names an element (typed="strict" looks at it, section 6.6.3).
    names_element_first: bool,
}

/// A selection pattern matched through its equivalent expression root(.)//(EE) (section 5.5.3): the nodes it
/// matches are the ones that selects.
pub(crate) struct Selection {
    expr: Expr,
    /// It calls current(), or refers to a local variable (Compiler::pattern), so it is evaluated with each item as its
    /// focus; else once for each tree.
    per_item: bool,
    names_element_first: bool,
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

/// The axes a step of a pattern may use (section 5.5.2: ForwardAxisP).
const PATTERN_AXES: &[Axis] = &[Axis::Child, Axis::Descendant, Axis::Attribute, Axis::SelfAxis, Axis::DescendantOrSelf, Axis::Namespace];

/// The functions a pattern may begin with (section 5.5.2: FunctionCallP), in the standard function namespace.
const PATTERN_FUNCTIONS: &[&str] = &["doc", "id", "element-with-id", "key", "root"];

/// Checks that a (an alternative of a pattern, its parentheses gone as the parser drops them) is a selection pattern
/// of section 5.5.2's grammar (XTSE0340): unions, intersections and differences of paths, whose steps are steps on
/// the forward axes of PATTERN_AXES or parenthesized patterns, a path beginning with '/', a variable or a call of
/// PATTERN_FUNCTIONS whose arguments are variables and literals. A variable or call begins a path (RootedPath);
/// later in one it is a pattern only in parentheses (ParenthesizedExprP).
fn check_selection(ast: &Ast, text: &str) -> Result<(), XPathError> {
    // With each part, whether a path begins there.
    let mut pending = vec![(ast, true)];
    while let Some((a, begins)) = pending.pop() {
        let begins = begins || a.parenthesized;
        match a.kind {
            AstKind::Union | AstKind::IntersectExcept => pending.extend(a.children.iter().map(|c| (c.as_ref(), true))),
            AstKind::Path => pending.extend(a.children.iter().enumerate().map(|(i, c)| (c.as_ref(), i == 0))),
            AstKind::Root => {}
            AstKind::VarRef if begins => {}
            AstKind::Step if PATTERN_AXES.contains(&a.axis) => {}
            AstKind::FunctionCall if begins && is_fn(&a.name) && PATTERN_FUNCTIONS.contains(&a.name.local.as_str()) => {
                let literal = |c: &Ast| matches!(c.kind, AstKind::VarRef | AstKind::String | AstKind::Integer | AstKind::Decimal | AstKind::Double);
                if !a.children.iter().all(|c| literal(c)) || (a.name.local == "root" && !a.children.is_empty()) {
                    return Err(not_a_pattern(text));
                }
            }
            AstKind::Postfix if a.children.len() > 1 && a.children[1..].iter().all(|c| c.kind == AstKind::Predicate) => pending.push((&a.children[0], begins)),
            _ => return Err(not_a_pattern(text)),
        }
    }
    Ok(())
}

/// Makes the first step of each relative path in a (a selection pattern) match a parentless node as well (section
/// 5.5.3): a step on the child axis becomes child-or-top, one on the attribute or namespace axis attribute-or-top or
/// namespace-or-top, and document-node() with no axis written is a self step. Whether one of those steps names an
/// element.
fn adjust_relative_paths(ast: &mut Ast) -> bool {
    let mut names_element = false;
    let mut pending = vec![ast];
    while let Some(a) = pending.pop() {
        match a.kind {
            AstKind::Union | AstKind::IntersectExcept => pending.extend(a.children.iter_mut().map(|c| c.as_mut())),
            AstKind::Step => names_element |= adjust_first_step(a),
            AstKind::Path => {
                // The first part begins the path; a later one holds relative paths of its own only when it is a
                // parenthesized pattern.
                for (i, part) in a.children.iter_mut().enumerate() {
                    match part.kind {
                        AstKind::Step if i == 0 => names_element |= adjust_first_step(part),
                        AstKind::Step => {}
                        _ => pending.push(part.as_mut()),
                    }
                }
            }
            AstKind::Postfix => {
                if let Some(first) = a.children.first_mut() {
                    pending.push(first.as_mut());
                }
            }
            _ => {}
        }
    }
    names_element
}

/// The step child::T[P] made child-or-top::T[P] as top::T[P] | child::T[P] (attribute::T[P] and namespace::T[P] the
/// same way, with attribute-top and namespace-top): the context node when it is parentless,
/// or its children, its predicates applied to each on its own. The section defines child-or-top to select a parentless
/// node instead of its children, which would leave the children of a parentless element unmatched by the pattern T
/// that its example says matches every T, and count a parentless T and its children together in T[1]; the section's
/// note asks that T[1] go on counting a node among its parent's children, and the path patterns match them so.
fn adjust_first_step(step: &mut Ast) -> bool {
    let kind = step.test.as_ref().map(|t| t.kind);
    let names_element = kind == Some(NodeTestKind::Name) && !matches!(step.axis, Axis::Attribute | Axis::Namespace);
    let top_axis = match step.axis {
        Axis::Child if kind == Some(NodeTestKind::Document) && !step.explicit_axis => {
            step.axis = Axis::SelfAxis;
            return names_element;
        }
        Axis::Child => Axis::Top,
        Axis::Attribute => Axis::AttributeTop,
        Axis::Namespace => Axis::NamespaceTop,
        _ => return names_element,
    };
    let mut top = copy_ast(step);
    top.axis = top_axis;
    let (line, column) = (step.line, step.column);
    let original = std::mem::replace(step, Ast::new(AstKind::Union));
    step.children = vec![Box::new(top), Box::new(original)];
    (step.line, step.column) = (line, column);
    names_element
}

/// A copy of a, made without recursion (a predicate may nest deeper than the stack would take).
fn copy_ast(a: &Ast) -> Ast {
    // The nodes breadth first, each with the place of its parent: the children of a node stand together, after it.
    let mut nodes: Vec<(&Ast, usize)> = vec![(a, 0)];
    let mut i = 0;
    while i < nodes.len() {
        let node = nodes[i].0;
        nodes.extend(node.children.iter().map(|c| (c.as_ref(), i)));
        i += 1;
    }
    // Built from the last, so that the children of each node are built before it (and gathered last first).
    let mut built: Vec<Vec<Box<Ast>>> = nodes.iter().map(|_| Vec::new()).collect();
    for j in (0..nodes.len()).rev() {
        let (node, parent) = nodes[j];
        let mut copy = Ast::new(node.kind);
        copy.text.clone_from(&node.text);
        copy.name.clone_from(&node.name);
        copy.children = std::mem::take(&mut built[j]);
        copy.children.reverse();
        copy.ops.clone_from(&node.ops);
        copy.axis = node.axis;
        copy.explicit_axis = node.explicit_axis;
        copy.parenthesized = node.parenthesized;
        copy.test.clone_from(&node.test);
        copy.seq_type.clone_from(&node.seq_type);
        (copy.line, copy.column) = (node.line, node.column);
        if j == 0 {
            return copy;
        }
        built[parent].push(Box::new(copy));
    }
    Ast::new(AstKind::Empty)
}

/// The functions that are static errors within a pattern (sections 19.2.1, 19.2.2, 15.5.1, 15.5.2), with their codes.
const NOT_IN_PATTERNS: &[(&str, &str)] =
    &[("current-group", "XTSE1060"), ("current-grouping-key", "XTSE1070"), ("current-merge-group", "XTSE3470"), ("current-merge-key", "XTSE3500")];

/// The first function of NOT_IN_PATTERNS that a calls or names, with its code.
fn not_in_patterns(a: &Ast) -> Option<(&'static str, &'static str)> {
    let mut pending = vec![a];
    while let Some(x) = pending.pop() {
        if matches!(x.kind, AstKind::FunctionCall | AstKind::NamedFunctionRef)
            && is_fn(&x.name)
            && let Some(&(name, code)) = NOT_IN_PATTERNS.iter().find(|(n, _)| *n == x.name.local)
        {
            return Some((name, code));
        }
        pending.extend(x.children.iter().map(|c| c.as_ref()));
    }
    None
}

/// Whether a calls current() (or names it).
fn reads_current(a: &Ast) -> bool {
    let mut pending = vec![a];
    while let Some(x) = pending.pop() {
        if matches!(x.kind, AstKind::FunctionCall | AstKind::NamedFunctionRef) && is_fn(&x.name) && x.name.local == "current" {
            return true;
        }
        pending.extend(x.children.iter().map(|c| c.as_ref()));
    }
    false
}

/// The default priority of an alternative of a pattern (section 6.5) the path patterns do not cover: an
/// intersection's or difference's is its first operand's; a step on a forward axis without predicates has its node
/// test's; '/' -0.5; anything else 0.5.
fn default_priority(ast: &Ast) -> f64 {
    let mut a = ast;
    while a.kind == AstKind::IntersectExcept && !a.children.is_empty() {
        a = &a.children[0];
    }
    match a.kind {
        AstKind::Root => -0.5,
        AstKind::Step if a.children.is_empty() && PATTERN_AXES.contains(&a.axis) => a.test.as_deref().map_or(0.5, test_priority),
        _ => 0.5,
    }
}

/// Whether every path in a (a selection pattern) begins with '/', a variable or a function call: its value is then
/// the same with any node of a tree as its context node.
fn context_free(ast: &Ast) -> bool {
    let mut pending = vec![ast];
    while let Some(a) = pending.pop() {
        match a.kind {
            AstKind::Union | AstKind::IntersectExcept => pending.extend(a.children.iter().map(|c| c.as_ref())),
            AstKind::Path | AstKind::Postfix => match a.children.first() {
                Some(first) => pending.push(first),
                None => return false,
            },
            AstKind::Root | AstKind::VarRef | AstKind::FunctionCall => {}
            _ => return false,
        }
    }
    true
}

/// The alternative ast as a selection pattern: its equivalent expression root(.)//(EE) compiled. When EE's value
/// does not depend on the context node (context_free), root(.)//(EE) selects what EE alone does with the root as
/// its context: that is evaluated, once rather than for every node of the tree.
fn selection(ast: &mut Ast, sc: &StaticContext, vars: &[VarRef]) -> Result<(Pattern, f64), XPathError> {
    let priority = default_priority(ast);
    let per_item = reads_current(ast);
    let mut ee = std::mem::replace(ast, Ast::new(AstKind::Empty));
    let names_element_first = adjust_relative_paths(&mut ee);
    let equivalent = if context_free(&ee) {
        ee
    } else {
        let mut wrapper = parse_xpath("root(.)//(.)")?;
        if let Some(last) = wrapper.children.last_mut() {
            **last = ee;
        }
        *wrapper
    };
    Ok((Pattern::Selection(Selection { expr: expr(&equivalent, sc, vars)?, per_item, names_element_first }), priority))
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
    // A pattern is not an expression: text the parser does not take is no pattern (XTSE0340, not XPST0003).
    let ast = parse_xpath(text).map_err(|e| if e.code == "XPST0003" { XPathError::new("XTSE0340", format!("\"{text}\" is not a pattern: {}", e.message)) } else { e })?;
    if let Some((name, code)) = not_in_patterns(&ast) {
        return Err(XPathError::new(code, format!("the pattern \"{text}\" uses {name}, which no pattern may")));
    }
    let mut alternatives: Vec<Box<Ast>> = Vec::new();
    let mut pending = vec![ast];
    while let Some(mut a) = pending.pop() {
        if a.kind == AstKind::Union {
            pending.extend(std::mem::take(&mut a.children).into_iter().rev());
        } else {
            alternatives.push(a);
        }
    }
    let whole = alternatives.len() == 1 && begins_with_dot(text);
    alternatives.iter_mut().map(|a| alternative(a, text, whole, sc, vars)).collect()
}

/// Whether text, past whitespace and comments, begins with '.': a predicate pattern is written so, as a whole pattern
/// (section 5.5.2), and the parser keeps no trace of parentheses around one.
fn begins_with_dot(text: &str) -> bool {
    let b = text.as_bytes();
    let mut i = 0;
    loop {
        while i < b.len() && matches!(b[i], b' ' | b'\t' | b'\n' | b'\r') {
            i += 1;
        }
        if !b[i..].starts_with(b"(:") {
            return b.get(i) == Some(&b'.');
        }
        // A comment, comments nested in it.
        let mut depth = 0usize;
        while i < b.len() {
            if b[i..].starts_with(b"(:") {
                depth += 1;
                i += 2;
            } else if b[i..].starts_with(b":)") {
                depth -= 1;
                i += 2;
                if depth == 0 {
                    break;
                }
            } else {
                i += 1;
            }
        }
    }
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

/// One alternative of a pattern; whole when the pattern is this alternative alone, not in parentheses (a predicate
/// pattern is that or XTSE0340).
fn alternative(ast: &mut Ast, text: &str, whole: bool, sc: &StaticContext, vars: &[VarRef]) -> Result<(Pattern, f64), XPathError> {
    match ast.kind {
        AstKind::ContextItem if whole => return Ok((Pattern::Predicate(expr(ast, sc, vars)?), -1.0)),
        AstKind::Postfix if whole && ast.children.first().is_some_and(|c| c.kind == AstKind::ContextItem) => {
            if !ast.children[1..].iter().all(|c| c.kind == AstKind::Predicate) {
                return Err(not_a_pattern(text));
            }
            let priority = if ast.children.len() > 1 { 1.0 } else { -1.0 };
            return Ok((Pattern::Predicate(expr(ast, sc, vars)?), priority));
        }
        _ => {}
    }
    check_selection(ast, text)?;
    let fast = match ast.kind {
        AstKind::Root => Some((Pattern::Root, -0.5)),
        AstKind::Step => path(vec![ast], text, sc, vars)?,
        AstKind::Path => path(ast.children.iter_mut().map(|c| c.as_mut()).collect(), text, sc, vars)?,
        _ => None,
    };
    match fast {
        Some(p) => Ok(p),
        None => selection(ast, sc, vars),
    }
}

/// A path pattern matched step by step from its last (see the module's description); None for one that is not
/// that simple (a selection pattern).
fn path(parts: Vec<&mut Ast>, text: &str, sc: &StaticContext, vars: &[VarRef]) -> Result<Option<(Pattern, f64)>, XPathError> {
    let mut rooted = false;
    let mut steps: Vec<PatternStep> = Vec::new();
    let mut descendant = false;
    let mut slashes = false;
    let mut last_test = None;
    let mut names_element_first = false;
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
                    _ => return Ok(None),
                };
                if part.axis == Axis::Descendant && !part.children.is_empty() {
                    return Ok(None);
                }
                let first = steps.is_empty() && !rooted && !descendant;
                let compiled = resolve_node_test(&test, sc, principal == NodeKind::Element, Place { line: part.line, column: part.column })?;
                let document_self = first && part.axis == Axis::Child && !part.explicit_axis && test.kind == NodeTestKind::Document;
                let has_predicates = !part.children.is_empty();
                let tests = part.children.iter().all(|p| p.children.first().is_some_and(|e| surely_boolean(e) && !reads_position(e)));
                let on_self = has_predicates && (tests || document_self);
                let filter = if has_predicates && !on_self { Some(expr(part, sc, vars)?) } else { None };
                let self_filter = if on_self || (has_predicates && first) {
                    // On the self axis a name test selects elements only, so an attribute or namespace step's
                    // filter tests node() there: the step's test is matched before the filter.
                    let axis = std::mem::replace(&mut part.axis, Axis::SelfAxis);
                    let kept = (principal != NodeKind::Element)
                        .then(|| part.test.replace(Box::new(NodeTest { kind: NodeTestKind::AnyKind, ..Default::default() })));
                    let f = expr(part, sc, vars);
                    part.axis = axis;
                    if let Some(test) = kept { part.test = test; }
                    Some(f?)
                } else {
                    None
                };
                if first {
                    names_element_first = test.kind == NodeTestKind::Name && principal == NodeKind::Element;
                }
                steps.push(PatternStep { principal, test: compiled, filter, self_filter, document_self, descendant_before: descendant || part.axis == Axis::Descendant });
                descendant = false;
                last_test = Some(test);
            }
            _ => return Ok(None),
        }
    }
    if descendant {
        return Err(not_a_pattern(text));
    }
    if steps.is_empty() {
        return if rooted { Ok(Some((Pattern::Root, -0.5))) } else { Err(not_a_pattern(text)) };
    }
    let only = !rooted && !slashes && steps.len() == 1 && steps[0].filter.is_none() && steps[0].self_filter.is_none();
    let priority = match (only, &last_test) {
        (true, Some(t)) => test_priority(t),
        _ => 0.5,
    };
    Ok(Some((Pattern::Path(PathPattern { steps, rooted, names_element_first }), priority)))
}

/// What matching a pattern asks of the transformation.
pub(crate) trait Matching {
    /// The value of e with item as its context item and current as current() - the item being matched (section
    /// 5.5.3).
    fn evaluate(&mut self, e: &Expr, item: &Item, current: &Item) -> Result<Sequence, XPathError>;
    /// Whether node is among the nodes e selects with root as its context item - e evaluated once for each root in
    /// a transformation.
    fn selected(&mut self, e: &Expr, root: &NodeRef, node: &NodeRef) -> Result<bool, XPathError>;
}

fn selects(selected: &[Item], node: &NodeRef) -> bool {
    selected.iter().any(|s| matches!(s, Item::Node(m) if m == node))
}

impl Pattern {
    /// Whether the item matches; an error evaluating a predicate is the evaluator's to report.
    pub(crate) fn matches(&self, item: &Item, m: &mut dyn Matching) -> Result<bool, XPathError> {
        match (self, item) {
            (Pattern::Root, Item::Node(n)) => Ok(n.kind() == NodeKind::Document),
            (Pattern::Predicate(e), _) => Ok(!m.evaluate(e, item, item)?.is_empty()),
            (Pattern::Path(p), Item::Node(n)) => p.matches(p.steps.len() - 1, n, item, m),
            (Pattern::Selection(s), Item::Node(n)) if s.per_item => Ok(selects(&m.evaluate(&s.expr, item, item)?, n)),
            (Pattern::Selection(s), Item::Node(n)) => m.selected(&s.expr, &root_of(n), n),
            _ => Ok(false),
        }
    }

    /// The expressions in it: its steps' predicates, a predicate pattern's, a selection pattern's equivalent expression.
    pub(crate) fn exprs(&self) -> Vec<&Expr> {
        match self {
            Pattern::Root => Vec::new(),
            Pattern::Predicate(e) => vec![e],
            Pattern::Path(p) => p.steps.iter().flat_map(|s| s.filter.iter().chain(&s.self_filter)).collect(),
            Pattern::Selection(s) => vec![&s.expr],
        }
    }

    /// Has a selection pattern evaluated with each item as its focus, rather than once for each tree.
    pub(crate) fn evaluate_per_item(&mut self) {
        if let Pattern::Selection(s) = self {
            s.per_item = true;
        }
    }

    /// Whether it can match a namespace node: a path whose last step is on the namespace axis, or a pattern that
    /// can match any item (a predicate pattern, a selection pattern).
    pub(crate) fn may_match_namespace(&self) -> bool {
        match self {
            Pattern::Root => false,
            Pattern::Path(p) => p.steps.last().is_some_and(|s| s.principal == NodeKind::Namespace && !s.document_self),
            Pattern::Predicate(_) | Pattern::Selection(_) => true,
        }
    }

    /// Whether the first step of a relative path in it names an element (section 6.6.3, typed="strict").
    pub(crate) fn names_element_first(&self) -> bool {
        match self {
            Pattern::Path(p) => p.names_element_first,
            Pattern::Selection(s) => s.names_element_first,
            Pattern::Root | Pattern::Predicate(_) => false,
        }
    }
}

impl PathPattern {
    /// Whether node matches steps 0..=i; matched is the item the whole pattern is matched against (current()).
    fn matches(&self, i: usize, node: &NodeRef, matched: &Item, m: &mut dyn Matching) -> Result<bool, XPathError> {
        let step = &self.steps[i];
        let kind = node.kind();
        if step.document_self {
            if kind != NodeKind::Document || !matches_node(&step.test, node, NodeKind::Document) {
                return Ok(false);
            }
            return match &step.self_filter {
                Some(f) => Ok(selects(&m.evaluate(f, &Item::Node(node.clone()), matched)?, node)),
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
                (_, None, Some(f)) | (None, Some(_), Some(f)) => m.evaluate(f, &Item::Node(node.clone()), matched)?,
                (Some(p), Some(f), _) => m.evaluate(f, &Item::Node(p.clone()), matched)?,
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
                if self.matches(i - 1, &a, matched, m)? {
                    return Ok(true);
                }
                ancestor = a.parent();
            }
            return Ok(false);
        }
        match parent {
            Some(p) => self.matches(i - 1, &p, matched, m),
            None => Ok(false),
        }
    }
}
