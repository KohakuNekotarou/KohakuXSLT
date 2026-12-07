//! The thirteen XPath axes over a Document. Forward axes come in document order, reverse axes (parent, ancestor,
//! ancestor-or-self, preceding-sibling, preceding) nearest first, as XPath's steps deliver them before sorting.

use std::sync::Arc;

use super::document::{Document, NodeKind, NodeRef, in_scope_bindings};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    Child,
    Descendant,
    DescendantOrSelf,
    Parent,
    Ancestor,
    AncestorOrSelf,
    FollowingSibling,
    PrecedingSibling,
    Following,
    Preceding,
    Attribute,
    Namespace,
    SelfAxis,
    /// The "top" half of XSLT 3.0's child-or-top (section 5.5.3, for the meaning of a pattern; no expression names
    /// it): the context node itself when it is a parentless element, text, comment or processing instruction, else
    /// nothing. Its principal node kind is element.
    Top,
    /// The "top" half of attribute-or-top (section 5.5.3): the context node itself when it is an attribute without a
    /// parent, else nothing. Its principal node kind is attribute.
    AttributeTop,
    /// The "top" half of namespace-or-top: the context node itself when it is a namespace node without a parent.
    NamespaceTop,
}

enum Mode {
    Empty,
    /// One node.
    Single(NodeRef),
    /// Tree nodes along next-sibling links.
    Siblings,
    /// Tree nodes after cursor while deeper than depth.
    Descendants,
    /// Every tree node from cursor to the end.
    Forward,
    /// Tree nodes along parent links.
    Parents,
    /// Tree nodes before back, nearest first, skipping ancestors.
    Preceding,
    /// Tree nodes before back at depth, nearest first, as far as the parent at end: the preceding siblings, found one
    /// at a time.
    NearSiblings,
    /// Attribute entries cursor .. end.
    Attributes,
    /// Nodes worked out in advance.
    List(std::vec::IntoIter<NodeRef>),
}

pub struct AxisIter {
    doc: Arc<Document>,
    mode: Mode,
    /// The origin comes first (the -or-self axes).
    pending_self: Option<NodeRef>,
    cursor: u32,
    end: u32,
    depth: u32,
    next_ancestor: u32,
    /// Preceding's cursor (it runs below 0).
    back: i64,
}

fn is_container(kind: NodeKind) -> bool {
    kind == NodeKind::Document || kind == NodeKind::Element
}

/// The nodes on `axis` from `origin`.
pub fn iterate_axis(origin: &NodeRef, axis: Axis) -> AxisIter {
    let doc = origin.doc.clone();
    let mut it = AxisIter { doc: doc.clone(), mode: Mode::Empty, pending_self: None, cursor: 0, end: 0, depth: 0, next_ancestor: 0, back: 0 };
    let tree = origin.is_tree_node();
    let kind = origin.kind();
    if !tree && origin.index == Document::NONE {
        // An attribute or namespace node without a parent: its tree holds nothing else.
        let alone = match axis {
            Axis::SelfAxis | Axis::DescendantOrSelf | Axis::AncestorOrSelf => true,
            Axis::AttributeTop => kind == NodeKind::Attribute,
            Axis::NamespaceTop => kind == NodeKind::Namespace,
            _ => false,
        };
        if alone {
            it.mode = Mode::Single(origin.clone());
        }
        return it;
    }
    match axis {
        Axis::SelfAxis => it.mode = Mode::Single(origin.clone()),
        Axis::Parent => {
            if let Some(parent) = origin.parent() {
                it.mode = Mode::Single(parent);
            }
        }
        Axis::Top => {
            if tree && origin.parent().is_none() && matches!(kind, NodeKind::Element | NodeKind::Text | NodeKind::Comment | NodeKind::ProcessingInstruction) {
                it.mode = Mode::Single(origin.clone());
            }
        }
        Axis::Child => {
            if tree && is_container(kind) {
                it.mode = Mode::Siblings;
                it.cursor = doc.first_child_of(origin.index);
            }
        }
        Axis::Descendant | Axis::DescendantOrSelf => {
            if axis == Axis::DescendantOrSelf {
                it.pending_self = Some(origin.clone());
            }
            if tree && is_container(kind) {
                it.mode = Mode::Descendants;
                it.cursor = origin.index + 1;
                it.depth = doc.depth_of(origin.index);
            }
        }
        Axis::Ancestor | Axis::AncestorOrSelf => {
            if axis == Axis::AncestorOrSelf {
                it.pending_self = Some(origin.clone());
            }
            it.mode = Mode::Parents;
            it.cursor = if tree { doc.parent_of(origin.index) } else { origin.index };
        }
        Axis::FollowingSibling => {
            if tree && origin.index != 0 {
                it.mode = Mode::Siblings;
                it.cursor = doc.next_sibling_of(origin.index);
            }
        }
        Axis::PrecedingSibling => {
            if tree && doc.parent_of(origin.index) != Document::NONE {
                let mut list = Vec::new();
                let mut c = doc.first_child_of(doc.parent_of(origin.index));
                while c != origin.index {
                    list.push(NodeRef::node(&doc, c));
                    c = doc.next_sibling_of(c);
                }
                list.reverse();
                it.mode = Mode::List(list.into_iter());
            }
        }
        Axis::Following => {
            if tree {
                let mut k = origin.index + 1;
                let depth = doc.depth_of(origin.index);
                while (k as usize) < doc.node_count() && doc.depth_of(k) > depth {
                    k += 1;
                }
                it.cursor = k;
            } else {
                it.cursor = origin.index + 1; // an attribute's or namespace node's element's descendants follow it
            }
            it.mode = Mode::Forward;
        }
        Axis::Preceding => {
            // For an attribute or namespace node, its element is its parent: the same as the element's preceding.
            it.back = i64::from(origin.index) - 1;
            it.next_ancestor = doc.parent_of(origin.index);
            it.mode = Mode::Preceding;
        }
        Axis::Attribute => {
            if tree && kind == NodeKind::Element {
                it.mode = Mode::Attributes;
                it.cursor = doc.first_attribute_of(origin.index);
                it.end = it.cursor + doc.attribute_count_of(origin.index);
            }
        }
        // Only a node without a parent is on these, and it was dealt with above.
        Axis::AttributeTop | Axis::NamespaceTop => {}
        Axis::Namespace => {
            if tree && kind == NodeKind::Element {
                let list: Vec<NodeRef> = in_scope_bindings(&doc, origin.index)
                    .into_iter()
                    .map(|b| NodeRef { doc: doc.clone(), index: origin.index, slot: -2 - b.prefix as i32 })
                    .collect();
                it.mode = Mode::List(list.into_iter());
            }
        }
    }
    it
}

/// The nodes on `axis` from `origin`, for a walk that may end early: the same nodes in the same order as
/// iterate_axis gives. The preceding siblings are found one at a time, each by passing over the one before's
/// subtree, where iterate_axis lists them all first (from the parent's first child - less work when all are wanted).
pub fn iterate_axis_nearest(origin: &NodeRef, axis: Axis) -> AxisIter {
    if axis != Axis::PrecedingSibling || !origin.is_tree_node() || origin.index == Document::NONE {
        return iterate_axis(origin, axis);
    }
    let doc = origin.doc.clone();
    let parent = doc.parent_of(origin.index);
    let mut it = AxisIter { doc: doc.clone(), mode: Mode::Empty, pending_self: None, cursor: 0, end: parent, depth: doc.depth_of(origin.index), next_ancestor: 0, back: i64::from(origin.index) - 1 };
    if parent != Document::NONE {
        it.mode = Mode::NearSiblings;
    }
    it
}

impl Iterator for AxisIter {
    type Item = NodeRef;

    fn next(&mut self) -> Option<NodeRef> {
        if let Some(origin) = self.pending_self.take() {
            return Some(origin);
        }
        let doc = &self.doc;
        match &mut self.mode {
            Mode::Empty => None,
            Mode::Single(_) => match std::mem::replace(&mut self.mode, Mode::Empty) {
                Mode::Single(n) => Some(n),
                _ => None,
            },
            Mode::Siblings => {
                if self.cursor == Document::NONE {
                    return None;
                }
                let n = NodeRef::node(doc, self.cursor);
                self.cursor = doc.next_sibling_of(self.cursor);
                Some(n)
            }
            Mode::Descendants => {
                if self.cursor as usize >= doc.node_count() || doc.depth_of(self.cursor) <= self.depth {
                    return None;
                }
                self.cursor += 1;
                Some(NodeRef::node(doc, self.cursor - 1))
            }
            Mode::Forward => {
                if self.cursor as usize >= doc.node_count() {
                    return None;
                }
                self.cursor += 1;
                Some(NodeRef::node(doc, self.cursor - 1))
            }
            Mode::Parents => {
                if self.cursor == Document::NONE {
                    return None;
                }
                let n = NodeRef::node(doc, self.cursor);
                self.cursor = doc.parent_of(self.cursor);
                Some(n)
            }
            Mode::Preceding => {
                while self.back >= 0 {
                    let i = self.back as u32;
                    self.back -= 1;
                    if i == self.next_ancestor {
                        self.next_ancestor = doc.parent_of(i);
                        continue;
                    }
                    return Some(NodeRef::node(doc, i));
                }
                None
            }
            Mode::NearSiblings => {
                // Between the parent and the origin stand the parent's descendants alone: those at the origin's depth
                // are its siblings.
                while self.back > i64::from(self.end) {
                    let i = self.back as u32;
                    self.back -= 1;
                    if doc.depth_of(i) == self.depth {
                        return Some(NodeRef::node(doc, i));
                    }
                }
                None
            }
            Mode::Attributes => {
                if self.cursor >= self.end {
                    return None;
                }
                self.cursor += 1;
                Some(NodeRef::attribute(doc, self.cursor - 1))
            }
            Mode::List(list) => list.next(),
        }
    }
}
