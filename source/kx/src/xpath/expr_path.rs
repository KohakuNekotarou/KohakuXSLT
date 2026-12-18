//! Paths (XPath 3.1 section 3.3): the root of the context node's tree, axis steps with their node tests and
//! predicates, and the path operator "/"; the node set operators union, intersect and except (section 3.4.2); node
//! comparisons (section 3.7.3). A path is one node holding all its steps, and a chain of set operators one node
//! holding all its operands, so however long they are they are evaluated in loops.

use std::cmp::Ordering;
use std::collections::HashSet;
use std::sync::Arc;

use super::context::{DynamicContext, Focus};
use super::expr::{Expr, ExprPtr, Predicate, append_to, filter, placed};
use super::node_test::{NameMode, NodeTestC, NodeTestCKind, matches_node};
use crate::core::error::{Place, XPathError};
use crate::tree::{Axis, Document, Fingerprint, NodeKind, NodeRef, compare_order, iterate_axis, iterate_axis_nearest};
use crate::xdm::item::{Atomic, Item, Sequence, effective_boolean_value};

/// The root of the tree node is in (for an attribute or namespace node, its element's; one without a parent is its
/// own root).
pub fn root_of(node: &NodeRef) -> NodeRef {
    if node.index == Document::NONE {
        return node.clone();
    }
    let doc = &node.doc;
    let mut i = node.index;
    loop {
        let parent = doc.parent_of(i);
        if parent == Document::NONE {
            return NodeRef::node(doc, i);
        }
        i = parent;
    }
}

/// Whether ancestor is an ancestor of node: a node above it in its tree (an element is one of its own attributes and
/// namespace nodes).
pub fn is_ancestor(ancestor: &NodeRef, node: &NodeRef) -> bool {
    if !ancestor.is_tree_node() || !Arc::ptr_eq(&ancestor.doc, &node.doc) {
        return false;
    }
    let doc = &node.doc;
    let mut i = node.index;
    if i == ancestor.index {
        return !node.is_tree_node();
    }
    let depth = doc.depth_of(ancestor.index);
    while doc.depth_of(i) > depth {
        i = doc.parent_of(i);
        if i == Document::NONE {
            return false;
        }
    }
    i == ancestor.index
}

/// items, which are nodes, in document order without duplicates (as they are when they already are).
pub fn into_document_order(mut items: Sequence) -> Sequence {
    let node_order = |x: &Item, y: &Item| match (x, y) {
        (Item::Node(a), Item::Node(b)) => compare_order(a, b),
        _ => Ordering::Equal,
    };
    if items.windows(2).all(|w| node_order(&w[0], &w[1]) == Ordering::Less) {
        return items;
    }
    // A streamed node met as a spine's copy and as a cut's is kept as the cut's: the spine's has no children.
    let spine = |x: &Item| matches!(x, Item::Node(n) if n.doc.is_spine());
    items.sort_by(|x, y| node_order(x, y).then_with(|| spine(x).cmp(&spine(y))));
    items.dedup_by(|x, y| node_order(x, y) == Ordering::Equal);
    items
}

fn is_reverse(axis: Axis) -> bool {
    matches!(axis, Axis::Parent | Axis::Ancestor | Axis::AncestorOrSelf | Axis::PrecedingSibling | Axis::Preceding)
}

// --- The root and axis steps ---

/// A leading "/": (fn:root(self::node()) treat as document-node()).
struct Root;

impl Expr for Root {
    fn evaluate(&self, _: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        let Item::Node(node) = focus.context_item()? else {
            return Err(XPathError::new("XPTY0020", "a path that starts with '/' needs a node as the context item"));
        };
        let root = root_of(node);
        if root.kind() != NodeKind::Document {
            return Err(XPathError::new("XPDY0050", "the root of the context node's tree is not a document node"));
        }
        Ok(vec![Item::Node(root)])
    }
}

struct AxisStep {
    axis: Axis,
    test: NodeTestC,
    /// The kind of node a name test selects on this axis.
    principal: NodeKind,
    /// The position a first predicate that is a whole number written out asks for ("[1]"): the step takes that
    /// node and walks no further. Such a predicate is not among predicates.
    nth: Option<usize>,
    predicates: Vec<Predicate>,
}

impl AxisStep {
    /// For a test of one name (not on the namespace axis, where a name is a prefix): the kind of node it selects and
    /// the name's fingerprint in doc, looked up once - None when no node of doc has that name.
    fn exact_name(&self, doc: &Document) -> Option<(NodeKind, Option<Fingerprint>)> {
        if self.axis == Axis::Namespace || self.test.name.mode != NameMode::Exact || self.test.kind != NodeTestCKind::Principal {
            return None;
        }
        Some((self.principal, doc.find_name(&self.test.name.uri, &self.test.name.local)))
    }

    /// The nodes on the axis from origin that pass the test, in the axis's order - no more than limit of them, the
    /// walk ending at the last. Each node walked past is a step of work (one walk may cross a whole document), and
    /// the sequence is held to the length limit as it grows.
    fn select(&self, origin: &NodeRef, dc: &mut DynamicContext, limit: Option<usize>) -> Result<Sequence, XPathError> {
        let name = self.exact_name(&origin.doc);
        let mut out = Sequence::new();
        if let Some((_, None)) = name {
            return Ok(out);
        }
        let nodes = if limit.is_some() { iterate_axis_nearest(origin, self.axis) } else { iterate_axis(origin, self.axis) };
        for n in nodes {
            let passes = match name {
                Some((kind, Some(fp))) => n.kind() == kind && n.name().fp == fp,
                _ => matches_node(&self.test, &n, self.principal),
            };
            if passes {
                dc.check_length(out.len() + 1)?;
                out.push(Item::Node(n));
                if limit == Some(out.len()) {
                    break;
                }
            }
            dc.tick()?;
        }
        Ok(out)
    }
}

impl Expr for AxisStep {
    /// The predicates see the nodes in the axis's order (a reverse axis: nearest first); the value is in document
    /// order.
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        let Item::Node(origin) = focus.context_item()? else {
            return Err(XPathError::new("XPTY0020", "an axis step needs a node as the context item"));
        };
        let mut nodes = match self.nth {
            // What every node's turn at the predicate would leave: the one at that position, or nothing.
            Some(n) => {
                let mut found = self.select(origin, dc, Some(n))?;
                if found.len() == n {
                    found.drain(..n - 1);
                    found
                } else {
                    Sequence::new()
                }
            }
            None => self.select(origin, dc, None)?,
        };
        for predicate in &self.predicates {
            nodes = filter(nodes, predicate, dc)?;
        }
        if is_reverse(self.axis) {
            nodes.reverse();
        }
        Ok(nodes)
    }

    fn truth(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<bool, XPathError> {
        self.exists(dc, focus)
    }

    fn only_nodes(&self) -> bool {
        true
    }

    /// Without predicates the walk stops at the first node that passes ("a[following::x]" walks no further than
    /// the nearest x, not to the end of the document for every a). With predicates, all of them are asked.
    fn exists(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<bool, XPathError> {
        if !self.predicates.is_empty() {
            return Ok(!self.evaluate(dc, focus)?.is_empty());
        }
        let Item::Node(origin) = focus.context_item()? else {
            return Err(XPathError::new("XPTY0020", "an axis step needs a node as the context item"));
        };
        let n = self.nth.unwrap_or(1);
        Ok(self.select(origin, dc, Some(n))?.len() == n)
    }
}

// --- The path operator ---

/// steps[0] / steps[1] / ..., grouped from the left.
struct Path(Vec<ExprPtr>);

impl Path {
    /// The value of the first steps (one or more of them).
    fn first(&self, steps: usize, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        let mut current = self.0[0].evaluate(dc, focus)?;
        for step in &self.0[1..steps] {
            current = Self::then(current, step.as_ref(), dc)?;
        }
        Ok(current)
    }

    /// current / step.
    fn then(current: Sequence, step: &dyn Expr, dc: &mut DynamicContext) -> Result<Sequence, XPathError> {
        nodes_on_the_left(&current)?;
        let size = current.len();
        let mut out = Sequence::new();
        let (mut nodes, mut others) = (false, false);
        for (i, item) in current.iter().enumerate() {
            let more = step.evaluate(dc, Focus::of(item, i + 1, size))?;
            for x in &more {
                if matches!(x, Item::Node(_)) {
                    nodes = true;
                } else {
                    others = true;
                }
            }
            if nodes && others {
                return Err(XPathError::new("XPTY0018", "the right-hand side of '/' gave both nodes and items that are not nodes"));
            }
            append_to(&mut out, more, dc)?;
            dc.tick()?;
        }
        Ok(if others { out } else { into_document_order(out) })
    }
}

/// XPTY0019 unless current is nodes only.
fn nodes_on_the_left(current: &Sequence) -> Result<(), XPathError> {
    if current.iter().any(|item| !matches!(item, Item::Node(_))) {
        return Err(XPathError::new("XPTY0019", "the left-hand side of '/' is not a sequence of nodes"));
    }
    Ok(())
}

impl Expr for Path {
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        self.first(self.0.len(), dc, focus)
    }

    fn truth(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<bool, XPathError> {
        if self.only_nodes() { self.exists(dc, focus) } else { effective_boolean_value(&self.evaluate(dc, focus)?) }
    }

    fn only_nodes(&self) -> bool {
        self.0.last().is_some_and(|step| step.only_nodes())
    }

    /// The steps before the last are evaluated as ever; the last is asked of their nodes one at a time, until one
    /// has an answer.
    fn exists(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<bool, XPathError> {
        let steps = self.0.len();
        if !self.only_nodes() {
            return Ok(!self.evaluate(dc, focus)?.is_empty());
        }
        let current = self.first(steps - 1, dc, focus)?;
        nodes_on_the_left(&current)?;
        let size = current.len();
        let last = self.0[steps - 1].as_ref();
        for (i, item) in current.iter().enumerate() {
            if last.exists(dc, Focus::of(item, i + 1, size))? {
                return Ok(true);
            }
            dc.tick()?;
        }
        Ok(false)
    }
}

// --- Combining node sequences ---

/// value, which must be nodes only: XPTY0004 (naming the operator) otherwise.
fn nodes_only(value: Sequence, operator: &str) -> Result<Sequence, XPathError> {
    if value.iter().any(|item| !matches!(item, Item::Node(_))) {
        return Err(XPathError::new("XPTY0004", format!("an operand of {operator} holds an item that is not a node")));
    }
    Ok(value)
}

/// a | b | ...
struct Union(Vec<ExprPtr>);

impl Expr for Union {
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        let mut out = Sequence::new();
        for operand in &self.0 {
            let value = nodes_only(operand.evaluate(dc, focus)?, "union")?;
            append_to(&mut out, value, dc)?;
            dc.tick()?;
        }
        Ok(into_document_order(out))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetOp {
    Intersect,
    Except,
}

impl SetOp {
    fn name(self) -> &'static str {
        match self {
            SetOp::Intersect => "intersect",
            SetOp::Except => "except",
        }
    }
}

/// A node's identity, to look it up in a set: its document's number, its index and its slot - for a node of a copy of
/// part of a streamed document, the stream's number, its serial number in the stream and, for an attribute, its place
/// among its element's attributes, for a namespace node its prefix's place among its element's in-scope prefixes in
/// order (both the same in every copy that holds the element).
pub(crate) fn node_key(node: &NodeRef) -> (u64, u64, i64) {
    let doc = &node.doc;
    let Some(serial) = doc.stream_serial(node.index) else {
        return (doc.document_number(), u64::from(node.index), i64::from(node.slot));
    };
    let slot = if node.slot >= 0 {
        i64::from(node.slot as u32 - doc.first_attribute_of(node.index))
    } else if node.slot <= -2 {
        let names = doc.names();
        let mine = names.prefix((-2 - node.slot) as crate::tree::PrefixCode);
        let mut prefixes: Vec<&str> = crate::tree::in_scope_bindings(doc, node.index).iter().map(|b| names.prefix(b.prefix)).collect();
        prefixes.sort_unstable();
        -2 - prefixes.iter().position(|p| *p == mine).unwrap_or(0) as i64
    } else {
        -1
    };
    (doc.order_number(), serial, slot)
}

/// The key of a tree's node for what is kept of that tree (key indexes, selections, xsl:number's counts, a cached
/// function's results): node_key, but a cut's node (tree::stream::Cut) by its own tree. A cut holds other nodes
/// than a spine or another cut of the same stream, though its nodes are the same nodes.
pub(crate) fn tree_node_key(node: &NodeRef) -> (u64, u64, i64) {
    if node.doc.streamed.as_ref().is_some_and(|s| s.cut) {
        return (node.doc.document_number(), u64::from(node.index), i64::from(node.slot));
    }
    node_key(node)
}

/// operands[0] ops[0] operands[1] ops[1] ..., grouped from the left.
struct IntersectExcept {
    operands: Vec<ExprPtr>,
    ops: Vec<SetOp>,
}

impl Expr for IntersectExcept {
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        let first = self.ops.first().copied().unwrap_or(SetOp::Intersect);
        let mut current = into_document_order(nodes_only(self.operands[0].evaluate(dc, focus)?, first.name())?);
        for (operand, op) in self.operands[1..].iter().zip(&self.ops) {
            let right = nodes_only(operand.evaluate(dc, focus)?, op.name())?;
            let keys: HashSet<(u64, u64, i64)> = right
                .iter()
                .filter_map(|item| match item {
                    Item::Node(n) => Some(node_key(n)),
                    _ => None, // nodes_only let nothing else through
                })
                .collect();
            let keep = *op == SetOp::Intersect;
            current.retain(|item| matches!(item, Item::Node(n) if keys.contains(&node_key(n)) == keep));
            dc.tick()?;
        }
        Ok(current)
    }
}

// --- Node comparisons ---

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeOp {
    /// is
    Is,
    /// <<
    Precedes,
    /// >>
    Follows,
}

/// An operand of a node comparison: one node or none; XPTY0004 for anything else.
fn single_node(value: Sequence) -> Result<Option<NodeRef>, XPathError> {
    if value.len() > 1 {
        return Err(XPathError::new("XPTY0004", format!("an operand of a node comparison is a sequence of {} items, not one node", value.len())));
    }
    match value.into_iter().next() {
        None => Ok(None),
        Some(Item::Node(n)) => Ok(Some(n)),
        Some(Item::Atomic(a)) => Err(XPathError::new("XPTY0004", format!("an operand of a node comparison is an xs:{}, not a node", a.ty().local_name()))),
        Some(Item::Map(_) | Item::Array(_) | Item::Function(_)) => Err(XPathError::new("XPTY0004", "an operand of a node comparison is a function, not a node")),
    }
}

struct NodeComparison {
    op: NodeOp,
    left: ExprPtr,
    right: ExprPtr,
}

impl Expr for NodeComparison {
    /// Empty when an operand is (the right one is not evaluated when the left one is).
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        let Some(a) = single_node(self.left.evaluate(dc, focus)?)? else {
            return Ok(Sequence::new());
        };
        let Some(b) = single_node(self.right.evaluate(dc, focus)?)? else {
            return Ok(Sequence::new());
        };
        let order = compare_order(&a, &b);
        let result = match self.op {
            NodeOp::Is => order == Ordering::Equal,
            NodeOp::Precedes => order == Ordering::Less,
            NodeOp::Follows => order == Ordering::Greater,
        };
        Ok(vec![Item::Atomic(Atomic::boolean(result))])
    }
}

pub fn make_root(at: Place) -> ExprPtr {
    placed(at, Root)
}

/// A step along axis: test (resolved for the axis's principal node kind) and the predicates in order. nth stands for
/// a first predicate "[N]", N a whole number of 1 or more written out, which predicates then leaves out.
pub fn make_axis_step(axis: Axis, test: NodeTestC, nth: Option<usize>, predicates: Vec<Predicate>, at: Place) -> ExprPtr {
    let principal = match axis {
        Axis::Attribute | Axis::AttributeTop => NodeKind::Attribute,
        Axis::Namespace | Axis::NamespaceTop => NodeKind::Namespace,
        _ => NodeKind::Element,
    };
    placed(at, AxisStep { axis, test, principal, nth, predicates })
}

/// steps[0] / steps[1] / ... (two or more).
pub fn make_path(steps: Vec<ExprPtr>, at: Place) -> ExprPtr {
    placed(at, Path(steps))
}

pub fn make_union(operands: Vec<ExprPtr>, at: Place) -> ExprPtr {
    placed(at, Union(operands))
}

/// operands[0] ops[0] operands[1] ops[1] ...
pub fn make_intersect_except(operands: Vec<ExprPtr>, ops: Vec<SetOp>, at: Place) -> ExprPtr {
    placed(at, IntersectExcept { operands, ops })
}

pub fn make_node_compare(op: NodeOp, left: ExprPtr, right: ExprPtr, at: Place) -> ExprPtr {
    placed(at, NodeComparison { op, left, right })
}
