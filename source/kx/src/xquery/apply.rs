//! Applying updates (XQuery Update Facility 3.0 section 3.2.2, upd:applyUpdates) and the expressions that apply
//! them to copies: copy ... modify ... return (section 5.6) and transform with (section 5.7).
//!
//! A tree cannot change, so each document the updates touch is built again, in one pass in document order. The five
//! steps of upd:applyUpdates fold into one rule for an element's (or document's) children: its replace element
//! content alone, else the as-first insertions, each child with its before and after insertions and in its place
//! its replacement, nothing (deleted) or itself, then the into insertions - after the children, which section 3.1.1
//! leaves to the implementation - and the as-last ones. An error leaves the half-built tree behind and nothing else.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use super::update::{Content, Piece, Primitive, Where, check_compatible};
use crate::core::error::{Place, XPathError};
use crate::tree::{Document, NodeKind, NodeRef, in_scope_bindings};
use crate::xdm::item::{Item, Sequence};
use crate::xml::NamespaceDecl;
use crate::xpath::DynamicContext;
use crate::xpath::context::Focus;
use crate::xpath::expr::{Expr, ExprPtr, placed};
use crate::xslt::{Out, OutName, Rules, SequenceOut, TreeOut};

type R = Result<(), XPathError>;

/// What the updates do to one node: the steps of upd:applyUpdates that change it, each kept in the order made.
#[derive(Default)]
struct Edits<'a> {
    first: Vec<&'a Content>,
    into: Vec<&'a Content>,
    last: Vec<&'a Content>,
    before: Vec<&'a Content>,
    after: Vec<&'a Content>,
    attributes: Vec<&'a Content>,
    replace: Option<&'a Content>,
    deleted: bool,
    rename: Option<&'a OutName>,
    value: Option<&'a str>,
    content: Option<&'a str>,
}

/// The edits on one document, by node (its index and slot); the tree nodes whose subtree holds one (they are built
/// again; any other is copied as it is); the nodes fn:put puts, whose index in the tree built again is wanted.
struct Plan<'a> {
    edits: HashMap<(u32, i32), Edits<'a>>,
    dirty: HashSet<u32>,
    wanted: HashSet<u32>,
}

impl<'a> Plan<'a> {
    fn of(doc: &Document, updates: &[&'a Primitive]) -> Self {
        let mut plan = Plan { edits: HashMap::new(), dirty: HashSet::new(), wanted: HashSet::new() };
        for p in updates {
            let Some(target) = p.target() else {
                if let Primitive::Put { node, .. } = p {
                    plan.wanted.insert(node.index);
                    plan.mark(doc, node.index);
                }
                continue;
            };
            let e = plan.edits.entry((target.index, target.slot)).or_default();
            // An insertion beside a node, its replacement or deletion, is made by its parent.
            let mut inside = target.index;
            match p {
                Primitive::Insert { place, content, .. } => match place {
                    Where::First => e.first.push(content),
                    Where::Into => e.into.push(content),
                    Where::Last => e.last.push(content),
                    Where::Attributes => e.attributes.push(content),
                    Where::Before | Where::After => {
                        if *place == Where::Before { e.before.push(content) } else { e.after.push(content) }
                        inside = doc.parent_of(target.index);
                    }
                },
                Primitive::Delete(_) => {
                    e.deleted = true;
                    inside = if target.is_tree_node() { doc.parent_of(target.index) } else { target.index };
                }
                Primitive::ReplaceNode { content, .. } => {
                    e.replace = Some(content);
                    inside = if target.is_tree_node() { doc.parent_of(target.index) } else { target.index };
                }
                Primitive::ReplaceValue { text, .. } => e.value = Some(text),
                Primitive::ReplaceElementContent { text, .. } => e.content = Some(text),
                Primitive::Rename { name, .. } => e.rename = Some(name),
                Primitive::Put { .. } => {}
            }
            plan.mark(doc, inside);
        }
        plan
    }

    /// Node x and its ancestors are built again.
    fn mark(&mut self, doc: &Document, mut x: u32) {
        while x != Document::NONE && self.dirty.insert(x) {
            x = doc.parent_of(x);
        }
    }

    fn get(&self, index: u32, slot: i32) -> Option<&Edits<'a>> {
        self.edits.get(&(index, slot))
    }
}

/// A tree the updates change: before, and built again with them applied; where the nodes fn:put puts are in it.
pub(crate) struct Rebuilt {
    pub before: Arc<Document>,
    pub after: Arc<Document>,
    moved: HashMap<u32, u32>,
}

impl Rebuilt {
    /// node, a node of before, in after.
    pub(crate) fn moved(&self, node: &NodeRef) -> NodeRef {
        NodeRef { doc: self.after.clone(), index: self.moved.get(&node.index).copied().unwrap_or(node.index), slot: node.slot }
    }
}

/// The trees the updates change, in the order first changed. fn:put's primitives change nothing; the nodes they put
/// are found in the trees built again.
pub(crate) fn apply<'a>(updates: &[&'a Primitive], dc: &mut DynamicContext) -> Result<Vec<Rebuilt>, XPathError> {
    let mut docs: Vec<(Arc<Document>, Vec<&'a Primitive>)> = Vec::new();
    for &p in updates {
        let Some(target) = p.target() else { continue };
        match docs.iter_mut().find(|(d, _)| Arc::ptr_eq(d, &target.doc)) {
            Some((_, list)) => list.push(p),
            None => docs.push((target.doc.clone(), vec![p])),
        }
    }
    for &p in updates {
        if let Primitive::Put { node, .. } = p
            && let Some((_, list)) = docs.iter_mut().find(|(d, _)| Arc::ptr_eq(d, &node.doc))
        {
            list.push(p);
        }
    }
    docs.into_iter()
        .map(|(doc, list)| {
            let builder = Builder { doc: &doc, plan: &Plan::of(&doc, &list), moved: RefCell::default() };
            let after = builder.rebuild(dc)?;
            Ok(Rebuilt { before: doc.clone(), after, moved: builder.moved.into_inner() })
        })
        .collect()
}

/// XUDY0021 for updates that give an element of doc two attributes of one name; the tree is not built again.
pub(crate) fn check_attributes(doc: &Arc<Document>, updates: &[&Primitive]) -> R {
    let plan = Plan::of(doc, updates);
    let builder = Builder { doc, plan: &plan, moved: RefCell::default() };
    let none = Edits::default();
    let elements: HashSet<u32> = plan.edits.iter().filter(|((_, slot), e)| *slot >= 0 || !e.attributes.is_empty()).map(|((j, _), _)| *j).collect();
    elements.into_iter().try_for_each(|j| builder.attributes(j, plan.get(j, -1).unwrap_or(&none)).map(drop))
}

fn name_of(n: &NodeRef) -> OutName {
    OutName { prefix: n.prefix().to_owned(), uri: n.namespace_uri().to_owned(), local: n.local_name().to_owned() }
}

struct Builder<'a> {
    doc: &'a Arc<Document>,
    plan: &'a Plan<'a>,
    moved: RefCell<HashMap<u32, u32>>,
}

impl Builder<'_> {
    /// doc built again by plan.
    fn rebuild(&self, dc: &mut DynamicContext) -> Result<Arc<Document>, XPathError> {
        let (doc, plan) = (self.doc, self.plan);
        let meter = dc.meter();
        if doc.node_count() == 0 {
            // An attribute without a parent: renamed, or its value replaced.
            let node = NodeRef::attribute(doc, 0);
            let e = plan.get(node.index, 0);
            let name = e.and_then(|e| e.rename).cloned().unwrap_or_else(|| name_of(&node));
            let value = e.and_then(|e| e.value).map_or_else(|| node.string_value(), str::to_owned);
            return Ok(TreeOut::parentless_attribute(&name, &value, &meter)?.doc);
        }
        let rules = Rules::XQuery { preserve: true };
        let mut out = if doc.kind_of(0) == NodeKind::Document {
            TreeOut::document_copy(doc, &meter).with_rules(rules)
        } else {
            TreeOut::parentless_with_base(doc.base_uri(), &meter).with_rules(rules)
        };
        self.tree(dc, &mut out, 0)?;
        out.finish()
    }

    /// Tree node j0, its edits applied, and its subtree: walked with a stack of the nodes open, not by recursion, so
    /// that a deep tree needs no deep stack. A node's children come after its as-first insertions, each with its
    /// before and after insertions and in its place its replacement, nothing (deleted) or itself; then its into and
    /// as-last insertions.
    fn tree(&self, dc: &mut DynamicContext, out: &mut TreeOut, j0: u32) -> R {
        let doc = self.doc;
        let none = Edits::default();
        let edits = |j: u32| self.plan.get(j, -1).unwrap_or(&none);
        // Each node open, with the next of its children to build.
        let mut open: Vec<(u32, u32)> = Vec::new();
        if let Some(first) = self.start(out, j0, true)? {
            open.push((j0, first));
        }
        while let Some(&(j, child)) = open.last() {
            if child == Document::NONE {
                open.pop();
                let e = edits(j);
                e.into.iter().chain(&e.last).try_for_each(|c| self.content(out, c))?;
                if doc.kind_of(j) == NodeKind::Element {
                    out.end_element()?;
                }
                if !open.is_empty() {
                    e.after.iter().try_for_each(|c| self.content(out, c))?;
                }
                continue;
            }
            let top = open.len() - 1;
            open[top].1 = doc.next_sibling_of(child);
            dc.tick()?;
            let e = edits(child);
            e.before.iter().try_for_each(|c| self.content(out, c))?;
            match e.replace {
                Some(c) => self.content(out, c)?,
                None if e.deleted => {}
                None if self.plan.dirty.contains(&child) => {
                    if let Some(first) = self.start(out, child, false)? {
                        open.push((child, first));
                        continue;
                    }
                }
                None => out.copy(&NodeRef::node(doc, child), true)?,
            }
            e.after.iter().try_for_each(|c| self.content(out, c))?;
        }
        Ok(())
    }

    /// The start of tree node j, its edits applied: with its as-first insertions, and the first of its children when
    /// they are to be built (Document::NONE for none); None for a node made whole here.
    fn start(&self, out: &mut TreeOut, j: u32, root: bool) -> Result<Option<u32>, XPathError> {
        let doc = self.doc;
        let none = Edits::default();
        let e = self.plan.get(j, -1).unwrap_or(&none);
        let name = |j: u32| name_of(&NodeRef::node(doc, j));
        if self.plan.wanted.contains(&j) {
            self.moved.borrow_mut().insert(j, if j == 0 { 0 } else { out.next_index()? });
        }
        match doc.kind_of(j) {
            NodeKind::Document => {}
            NodeKind::Element => {
                let names = doc.names();
                // The root keeps what it inherits.
                let bindings = if root {
                    in_scope_bindings(doc, j)
                } else {
                    let first = doc.first_namespace_of(j);
                    (first..first + doc.namespace_count_of(j)).map(|n| doc.namespace_declaration(n)).collect()
                };
                let declared: Vec<NamespaceDecl> = bindings.iter().map(|b| NamespaceDecl { prefix: names.prefix(b.prefix).to_owned(), uri: names.uri_text(b.uri).to_owned() }).collect();
                out.start_element(&e.rename.cloned().unwrap_or_else(|| name(j)), &declared)?;
                for (name, value) in self.attributes(j, e)? {
                    out.attribute(&name, &value)?;
                }
                if let Some(text) = e.content {
                    out.text(text)?;
                    out.end_element()?;
                    return Ok(None);
                }
            }
            NodeKind::Text => {
                out.text(e.value.unwrap_or_else(|| doc.text_of(j)))?;
                return Ok(None);
            }
            NodeKind::Comment => {
                out.comment(e.value.unwrap_or_else(|| doc.text_of(j)))?;
                return Ok(None);
            }
            NodeKind::ProcessingInstruction => {
                let target = e.rename.map_or_else(|| name(j).local, |n| n.local.clone());
                out.processing_instruction(&target, e.value.unwrap_or_else(|| doc.text_of(j)))?;
                return Ok(None);
            }
            _ => return Ok(None),
        }
        e.first.iter().try_for_each(|c| self.content(out, c))?;
        Ok(Some(doc.first_child_of(j)))
    }

    /// Element j's attributes: its own, less those deleted or replaced, renamed and their values replaced, with the
    /// replacements and the attributes inserted. Two of one name are XUDY0021 (section 3.2.2).
    fn attributes(&self, j: u32, e: &Edits<'_>) -> Result<Vec<(OutName, String)>, XPathError> {
        let doc = self.doc;
        let mut attributes = Vec::new();
        let put = |c: &Content, attributes: &mut Vec<(OutName, String)>| {
            for p in &c.pieces {
                if let Piece::Node(n) = p {
                    attributes.push((name_of(n), n.string_value()));
                }
            }
        };
        let a0 = doc.first_attribute_of(j);
        for a in a0..a0 + doc.attribute_count_of(j) {
            let node = NodeRef::attribute(doc, a);
            match self.plan.get(j, a as i32) {
                Some(ae) if ae.replace.is_some() => put(ae.replace.expect("a replacement"), &mut attributes),
                Some(ae) if ae.deleted => {}
                ae => attributes.push((
                    ae.and_then(|ae| ae.rename).cloned().unwrap_or_else(|| name_of(&node)),
                    ae.and_then(|ae| ae.value).map_or_else(|| node.string_value(), str::to_owned),
                )),
            }
        }
        for c in &e.attributes {
            put(c, &mut attributes);
        }
        let mut seen = HashSet::new();
        for (name, _) in &attributes {
            if !seen.insert((name.uri.as_str(), name.local.as_str())) {
                return Err(XPathError::new("XUDY0021", format!("the updates give an element two attributes named {}", name.local)));
            }
        }
        Ok(attributes)
    }

    /// What an insertion or a replacement puts in, copied by its copy-namespaces mode.
    fn content(&self, out: &mut TreeOut, c: &Content) -> R {
        for p in &c.pieces {
            match p {
                Piece::Node(n) => out.copy(n, c.preserve)?,
                Piece::Text(t) => out.text(t)?,
            }
        }
        Ok(())
    }
}

/// A copy of the one node value holds (section 5.6: XUTY0013 for any other value), without a parent.
fn copied(value: Sequence, preserve: bool, dc: &DynamicContext) -> Result<NodeRef, XPathError> {
    let [Item::Node(node)] = value.as_slice() else {
        return Err(XPathError::new("XUTY0013", "what copy copies is one node"));
    };
    let mut out = SequenceOut::new(&dc.meter());
    out.copy(node, preserve)?;
    match out.items.pop() {
        Some(Item::Node(n)) => Ok(n),
        _ => Err(XPathError::new("XUTY0013", "what copy copies is one node")),
    }
}

/// Evaluates modify with the updates of the expression around set aside, checks the updates it makes - none is
/// fn:put's (XUDY0037), each changes one of the copies (XUDY0014), they hold together - and applies them: copies
/// becomes the roots of the trees built again.
fn modified(dc: &mut DynamicContext, copies: &mut [NodeRef], modify: impl FnOnce(&mut DynamicContext) -> Result<Sequence, XPathError>) -> R {
    let outer = std::mem::take(&mut dc.updates);
    let made = modify(dc);
    let updates = std::mem::replace(&mut dc.updates, outer);
    made?;
    for p in &updates {
        let Some(target) = p.target() else {
            return Err(XPathError::new("XUDY0037", "modify cannot call fn:put"));
        };
        if !copies.iter().any(|c| Arc::ptr_eq(&c.doc, &target.doc)) {
            return Err(XPathError::new("XUDY0014", "modify can change only the copies copy made"));
        }
    }
    check_compatible(&updates)?;
    for rebuilt in apply(&updates.iter().collect::<Vec<_>>(), dc)? {
        for c in copies.iter_mut().filter(|c| Arc::ptr_eq(&c.doc, &rebuilt.before)) {
            c.doc = rebuilt.after.clone();
        }
    }
    Ok(())
}

/// copy $v := E, ... modify U return R.
struct CopyModify {
    copies: Vec<(u32, ExprPtr)>,
    modify: ExprPtr,
    ret: ExprPtr,
    preserve: bool,
}

impl Expr for CopyModify {
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        let mut roots = Vec::with_capacity(self.copies.len());
        for (slot, source) in &self.copies {
            let value = source.evaluate(dc, focus)?;
            let root = copied(value, self.preserve, dc)?;
            *dc.slot(*slot) = vec![Item::Node(root.clone())];
            roots.push(root);
        }
        modified(dc, &mut roots, |dc| self.modify.evaluate(dc, focus))?;
        for ((slot, _), root) in self.copies.iter().zip(roots) {
            *dc.slot(*slot) = vec![Item::Node(root)];
        }
        self.ret.evaluate(dc, focus)
    }
}

pub(crate) fn make_copy_modify(copies: Vec<(u32, ExprPtr)>, modify: ExprPtr, ret: ExprPtr, preserve: bool, at: Place) -> ExprPtr {
    placed(at, CopyModify { copies, modify, ret, preserve })
}

/// E transform with { U }: copy $v := E modify ($v ! U) return $v (section 5.7).
struct TransformWith {
    source: ExprPtr,
    update: Option<ExprPtr>,
    preserve: bool,
}

impl Expr for TransformWith {
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        let value = self.source.evaluate(dc, focus)?;
        let mut root = [copied(value, self.preserve, dc)?];
        if let Some(update) = &self.update {
            let item = Item::Node(root[0].clone());
            modified(dc, &mut root, |dc| update.evaluate(dc, Focus::of(&item, 1, 1)))?;
        }
        let [root] = root;
        Ok(vec![Item::Node(root)])
    }
}

pub(crate) fn make_transform_with(source: ExprPtr, update: Option<ExprPtr>, preserve: bool, at: Place) -> ExprPtr {
    placed(at, TransformWith { source, update, preserve })
}
