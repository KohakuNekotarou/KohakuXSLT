//! The XQuery Update Facility 3.0 at evaluation: what keeps an updating expression from shortcuts, invoke updating,
//! the update expressions and fn:put, which add to the pending update list, and the list's compatibility.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use super::constructors::{NameSpec, check_attribute_name, check_element_name, pi_target};
use crate::core::error::{Place, XPathError};
use crate::core::uri::resolve_reference;
use crate::tree::{Document, NodeKind, NodeRef, in_scope_bindings};
use crate::xdm::item::{Item, Sequence};
use crate::xpath::DynamicContext;
use crate::xpath::context::{FN_NAMESPACE, Focus};
use crate::xpath::expr::{Expr, ExprPtr, atomize_into, placed};
use crate::xpath::function_item::{call_function, single_function};
use crate::xpath::functions::{CallContext, FunctionDef, FunctionLibrary, signature_type};
use crate::xslt::{Out, OutName};

/// An updating expression (section 2.2): evaluated whole, once, however its value is asked for - the other ways of
/// asking (truth, exists, kept ...) keep the trait's own, which evaluate it - so that every update it makes is made.
struct Updating(ExprPtr);

impl Expr for Updating {
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        self.0.evaluate(dc, focus)
    }

    #[allow(private_interfaces)]
    fn write(&self, dc: &mut DynamicContext, focus: Focus<'_>, out: &mut dyn Out) -> Result<(), XPathError> {
        self.0.write(dc, focus, out)
    }
}

pub(crate) fn make_updating(expr: ExprPtr) -> ExprPtr {
    Box::new(Updating(expr))
}

/// invoke updating F(args) (section 5.5): a dynamic call that may call an updating function, or a simple one.
struct InvokeUpdating {
    function: ExprPtr,
    args: Vec<ExprPtr>,
}

impl Expr for InvokeUpdating {
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        let function = single_function(self.function.evaluate(dc, focus)?)?;
        let args = self.args.iter().map(|a| a.evaluate(dc, focus)).collect::<Result<Vec<_>, _>>()?;
        dc.invoke_updating = true;
        call_function(&function, args, dc)
    }
}

pub(crate) fn make_invoke_updating(function: ExprPtr, args: Vec<ExprPtr>, at: Place) -> ExprPtr {
    placed(at, InvokeUpdating { function, args })
}

/// Where insert puts its content (section 5.1); Attributes for the attributes it adds to an element.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Where {
    Into,
    First,
    Last,
    Before,
    After,
    Attributes,
}

/// A part of what insert or replace node puts in (section 5.1): a node, held as it is - the tree it is in cannot
/// change, so a copy made when the update is applied is the copy made now - or text.
#[derive(Clone, Debug)]
pub(crate) enum Piece {
    Node(NodeRef),
    Text(String),
}

/// What insert or replace node puts in, with the copy-namespaces modes it is copied by.
#[derive(Clone, Debug)]
pub(crate) struct Content {
    pub pieces: Vec<Piece>,
    pub preserve: bool,
    pub inherit: bool,
}

/// An update primitive (section 3.1): what an update expression adds to the pending update list.
#[derive(Clone, Debug)]
pub(crate) enum Primitive {
    Insert { place: Where, target: NodeRef, content: Content },
    Delete(NodeRef),
    ReplaceNode { target: NodeRef, content: Content },
    ReplaceValue { target: NodeRef, text: String },
    ReplaceElementContent { target: NodeRef, text: String },
    Rename { target: NodeRef, name: OutName },
    Put { node: NodeRef, uri: String, params: Sequence },
}

impl Primitive {
    /// The node it changes; None for fn:put.
    pub(crate) fn target(&self) -> Option<&NodeRef> {
        match self {
            Primitive::Insert { target, .. }
            | Primitive::Delete(target)
            | Primitive::ReplaceNode { target, .. }
            | Primitive::ReplaceValue { target, .. }
            | Primitive::ReplaceElementContent { target, .. }
            | Primitive::Rename { target, .. } => Some(target),
            Primitive::Put { .. } => None,
        }
    }
}

/// Adds p to the pending update list: a step of work, and what it holds counted.
fn add(dc: &mut DynamicContext, p: Primitive) -> Result<(), XPathError> {
    dc.tick()?;
    let text = match &p {
        Primitive::ReplaceValue { text, .. } | Primitive::ReplaceElementContent { text, .. } => text.len(),
        Primitive::Insert { content, .. } | Primitive::ReplaceNode { content, .. } => content.pieces.iter().map(|p| if let Piece::Text(t) = p { t.len() } else { 0 }).sum::<usize>() + 16 * content.pieces.len(),
        _ => 0,
    };
    dc.charge(64 + text as u64)?;
    dc.updates.push(p);
    Ok(())
}

/// The content a value makes (section 5.1, as an element constructor's: XQuery 3.1 section 3.9.1.3): each run of
/// atomic values one text joined by spaces, a document node its children, a node itself; an empty text node none.
/// XQTY0105 for a function.
fn pieces_of(value: Sequence) -> Result<Vec<Piece>, XPathError> {
    let mut pieces = Vec::with_capacity(value.len());
    let mut run: Option<String> = None;
    for item in value {
        let node = match item {
            Item::Atomic(a) => {
                let text = a.canonical();
                match &mut run {
                    Some(t) => {
                        t.push(' ');
                        t.push_str(&text);
                    }
                    None => run = Some(text),
                }
                continue;
            }
            Item::Node(n) => n,
            _ => return Err(XPathError::new("XQTY0105", "a function is not content an update can put in")),
        };
        pieces.extend(run.take().filter(|t| !t.is_empty()).map(Piece::Text));
        match node.kind() {
            NodeKind::Document => {
                let mut c = node.doc.first_child_of(node.index);
                while c != Document::NONE {
                    pieces.push(Piece::Node(NodeRef::node(&node.doc, c)));
                    c = node.doc.next_sibling_of(c);
                }
            }
            NodeKind::Text if node.doc.text_of(node.index).is_empty() => {}
            _ => pieces.push(Piece::Node(node)),
        }
    }
    pieces.extend(run.filter(|t| !t.is_empty()).map(Piece::Text));
    Ok(pieces)
}

fn is_attribute(piece: &Piece) -> bool {
    matches!(piece, Piece::Node(n) if n.is_attribute())
}

/// The one node a target expression gives: XUDY0027 for none, wrong (XUTY...) for more, or an item that is not a
/// node or not of the kinds.
fn single_target(value: Sequence, kinds: &[NodeKind], wrong: &str) -> Result<NodeRef, XPathError> {
    let mut items = value.into_iter();
    match (items.next(), items.next()) {
        (None, _) => Err(XPathError::new("XUDY0027", "the target of an update is an empty sequence")),
        (Some(Item::Node(n)), None) if kinds.contains(&n.kind()) => Ok(n),
        _ => Err(XPathError::new(wrong, "the target of an update is not one node of the kinds it may be")),
    }
}

/// The namespace binding a name implies (section 2.4.4 of 1.0, kept by 3.0): prefix and URI, for a prefixed name or
/// an unprefixed element name in a namespace; none for the xml prefix or an unprefixed name in no namespace.
fn implied(prefix: &str, uri: &str) -> Option<(String, String)> {
    (prefix != "xml" && (!prefix.is_empty() || !uri.is_empty())).then(|| (prefix.to_owned(), uri.to_owned()))
}

/// XUDY0023 when binding conflicts with one in scope at element (the prefix bound to another URI).
fn fits_element(element: &NodeRef, binding: Option<(String, String)>) -> Result<(), XPathError> {
    let Some((prefix, uri)) = binding else {
        return Ok(());
    };
    let names = &element.doc.names;
    let clash = in_scope_bindings(&element.doc, element.index).iter().any(|b| names.prefix(b.prefix) == prefix && names.uri_text(b.uri) != uri);
    if clash {
        return Err(XPathError::new("XUDY0023", format!("the prefix \"{prefix}\" is bound to another namespace where the update is made")));
    }
    Ok(())
}

/// The attributes added to element, checked: XUDY0023 for a binding that conflicts with one in scope there, XUDY0024
/// for two that conflict with each other.
fn fits_attributes(element: Option<&NodeRef>, attributes: &[Piece]) -> Result<(), XPathError> {
    let mut seen: Vec<(String, String)> = Vec::new();
    for a in attributes {
        let Piece::Node(n) = a else { continue };
        let Some(binding) = implied(n.prefix(), n.namespace_uri()).filter(|(p, _)| !p.is_empty()) else {
            continue;
        };
        if seen.iter().any(|(p, u)| *p == binding.0 && *u != binding.1) {
            return Err(XPathError::new("XUDY0024", format!("two attributes bind the prefix \"{}\" to different namespaces", binding.0)));
        }
        if let Some(e) = element {
            fits_element(e, Some(binding.clone()))?;
        }
        seen.push(binding);
    }
    Ok(())
}

/// insert node(s) source (into | as first into | as last into | before | after) target (section 5.1).
struct Insert {
    place: Where,
    source: ExprPtr,
    target: ExprPtr,
    preserve: bool,
    inherit: bool,
}

impl Expr for Insert {
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        let pieces = pieces_of(self.source.evaluate(dc, focus)?)?;
        let split = pieces.iter().position(|p| !is_attribute(p)).unwrap_or(pieces.len());
        if pieces[split..].iter().any(is_attribute) {
            return Err(XPathError::new("XUTY0004", "an attribute comes after other content in what insert puts in"));
        }
        let into = matches!(self.place, Where::Into | Where::First | Where::Last);
        let value = self.target.evaluate(dc, focus)?;
        let target = if into {
            single_target(value, &[NodeKind::Element, NodeKind::Document], "XUTY0005")?
        } else {
            single_target(value, &[NodeKind::Element, NodeKind::Text, NodeKind::Comment, NodeKind::ProcessingInstruction], "XUTY0006")?
        };
        let element = if into {
            target.clone()
        } else {
            target.parent().ok_or_else(|| XPathError::new("XUDY0029", "insert before or after a node that has no parent"))?
        };
        let mut pieces = pieces;
        let rest = pieces.split_off(split);
        let content = |pieces| Content { pieces, preserve: self.preserve, inherit: self.inherit };
        if !pieces.is_empty() {
            if element.kind() == NodeKind::Document {
                return Err(if into { XPathError::new("XUTY0022", "insert puts an attribute into a document node") } else { XPathError::new("XUDY0030", "insert puts an attribute beside a child of a document node") });
            }
            fits_attributes(Some(&element), &pieces)?;
            add(dc, Primitive::Insert { place: Where::Attributes, target: element, content: content(pieces) })?;
        }
        if !rest.is_empty() {
            add(dc, Primitive::Insert { place: self.place, target, content: content(rest) })?;
        }
        Ok(Sequence::new())
    }
}

pub(crate) fn make_insert(place: Where, source: ExprPtr, target: ExprPtr, (preserve, inherit): (bool, bool), at: Place) -> ExprPtr {
    placed(at, Insert { place, source, target, preserve, inherit })
}

/// delete node(s) target (section 5.2): each node that has a parent.
struct Delete(ExprPtr);

impl Expr for Delete {
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        let value = self.0.evaluate(dc, focus)?;
        if !value.iter().all(|i| matches!(i, Item::Node(_))) {
            return Err(XPathError::new("XUTY0007", "the target of delete is not a sequence of nodes"));
        }
        for item in value {
            if let Item::Node(n) = item
                && n.parent().is_some()
            {
                add(dc, Primitive::Delete(n))?;
            }
        }
        Ok(Sequence::new())
    }
}

pub(crate) fn make_delete(target: ExprPtr, at: Place) -> ExprPtr {
    placed(at, Delete(target))
}

const REPLACED: [NodeKind; 5] = [NodeKind::Element, NodeKind::Attribute, NodeKind::Text, NodeKind::Comment, NodeKind::ProcessingInstruction];

/// replace node target with source (section 5.3.1), or replace value of node target with source (section 5.3.2).
struct Replace {
    value: bool,
    target: ExprPtr,
    source: ExprPtr,
    preserve: bool,
    inherit: bool,
}

impl Expr for Replace {
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        let target = single_target(self.target.evaluate(dc, focus)?, &REPLACED, "XUTY0008")?;
        if self.value {
            let mut atoms = Vec::new();
            atomize_into(&self.source.evaluate(dc, focus)?, &mut atoms)?;
            let text = atoms.iter().filter_map(|a| if let Item::Atomic(a) = a { Some(a.canonical()) } else { None }).collect::<Vec<_>>().join(" ");
            let p = match target.kind() {
                NodeKind::Element => Primitive::ReplaceElementContent { target, text },
                NodeKind::Comment if text.contains("--") || text.ends_with('-') => return Err(XPathError::new("XQDY0072", "a comment cannot hold '--' or end with '-'")),
                NodeKind::ProcessingInstruction if text.contains("?>") => return Err(XPathError::new("XQDY0026", "a processing instruction cannot hold '?>'")),
                _ => Primitive::ReplaceValue { target, text },
            };
            add(dc, p)?;
            return Ok(Sequence::new());
        }
        let parent = target.parent().ok_or_else(|| XPathError::new("XUDY0009", "replace node of a node that has no parent"))?;
        let pieces = pieces_of(self.source.evaluate(dc, focus)?)?;
        if target.is_attribute() {
            if !pieces.iter().all(is_attribute) {
                return Err(XPathError::new("XUTY0011", "an attribute is replaced by something that is not attributes"));
            }
            fits_attributes(Some(&parent), &pieces)?;
        } else if pieces.iter().any(is_attribute) {
            return Err(XPathError::new("XUTY0010", "a node that is not an attribute is replaced by attributes"));
        }
        add(dc, Primitive::ReplaceNode { target, content: Content { pieces, preserve: self.preserve, inherit: self.inherit } })?;
        Ok(Sequence::new())
    }
}

pub(crate) fn make_replace(value: bool, target: ExprPtr, source: ExprPtr, (preserve, inherit): (bool, bool), at: Place) -> ExprPtr {
    placed(at, Replace { value, target, source, preserve, inherit })
}

/// rename node target as name (section 5.4): the name by a computed constructor's rules for the target's kind.
struct Rename {
    target: ExprPtr,
    name: NameSpec,
}

impl Expr for Rename {
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        let kinds = [NodeKind::Element, NodeKind::Attribute, NodeKind::ProcessingInstruction];
        let target = single_target(self.target.evaluate(dc, focus)?, &kinds, "XUTY0012")?;
        let name = match target.kind() {
            NodeKind::Element => {
                let name = self.name.name(true, dc, focus)?;
                check_element_name(&name)?;
                fits_element(&target, implied(&name.prefix, &name.uri))?;
                name
            }
            NodeKind::Attribute => {
                let name = self.name.name(false, dc, focus)?;
                check_attribute_name(&name)?;
                if let Some(e) = target.parent() {
                    fits_element(&e, implied(&name.prefix, &name.uri).filter(|(p, _)| !p.is_empty()))?;
                }
                name
            }
            _ => OutName { prefix: String::new(), uri: String::new(), local: pi_target(Some(&self.name), dc, focus)? },
        };
        add(dc, Primitive::Rename { target, name })?;
        Ok(Sequence::new())
    }
}

pub(crate) fn make_rename(target: ExprPtr, name: NameSpec, at: Place) -> ExprPtr {
    placed(at, Rename { target, name })
}

/// fn:put($node, $uri, $params?) (section 6.1): the node to be put at the URI once the query's updates are made.
/// FOUP0001 for a node that is not a document or an element, FOUP0002 for a URI that is not one.
fn put(call: &mut CallContext<'_>, args: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let Some(Item::Node(node)) = args[0].first().cloned() else {
        return Err(XPathError::new("FOUP0001", "fn:put is given no node"));
    };
    if !matches!(node.kind(), NodeKind::Document | NodeKind::Element) {
        return Err(XPathError::new("FOUP0001", "fn:put puts a document or an element, not another kind of node"));
    }
    let written = match args[1].first() {
        Some(Item::Atomic(uri)) => uri.canonical(),
        Some(_) => return Err(XPathError::new("XPTY0004", "the URI fn:put is given is not a string")),
        None => node.doc.document_uri().filter(|_| node.kind() == NodeKind::Document).map(str::to_owned).ok_or_else(|| XPathError::new("FOUP0002", "fn:put is given no URI and the node has none"))?,
    };
    let uri = resolve_reference(&written, &call.site.base_uri).ok_or_else(|| XPathError::new("FOUP0002", format!("\"{written}\" is not a URI fn:put can put a node at")))?;
    let params = args.get_mut(2).map(std::mem::take).unwrap_or_default();
    add(call.dynamic, Primitive::Put { node, uri, params })?;
    Ok(Sequence::new())
}

/// fn:put#2 and #3, updating functions; for XQuery only (the compiler finds them nowhere else).
pub(crate) fn register_put(library: &mut FunctionLibrary) {
    for params in [&["node()", "xs:string?"][..], &["node()", "xs:string?", "item()?"]] {
        let params = params.iter().map(|p| signature_type(p)).collect();
        library.add(FunctionDef { uri: FN_NAMESPACE.into(), local: "put".into(), params, result: signature_type("empty-sequence()"), variadic: false, updating: true, implementation: Box::new(put) });
    }
}

/// Node identity, for the tables that check a list.
fn key(n: &NodeRef) -> (usize, u32, i32) {
    (Arc::as_ptr(&n.doc) as usize, n.index, n.slot)
}

/// The compatibility of updates (section 3.2.2 of 1.0, kept by 3.0): XUDY0015 for two renames of one node, XUDY0016
/// for two replace nodes, XUDY0017 for two replace values (or two replace element contents), XUDY0031 for two puts at
/// one URI, XUDY0024 for attributes of one element whose names bind a prefix to different namespaces.
pub(crate) fn check_compatible(updates: &[Primitive]) -> Result<(), XPathError> {
    let mut once: HashSet<(u8, (usize, u32, i32))> = HashSet::new();
    let mut uris: HashSet<&str> = HashSet::new();
    let mut bindings: HashMap<(usize, u32, i32), Vec<(String, String)>> = HashMap::new();
    for p in updates {
        let (which, code) = match p {
            Primitive::Rename { .. } => (0, "XUDY0015"),
            Primitive::ReplaceNode { .. } => (1, "XUDY0016"),
            Primitive::ReplaceValue { .. } => (2, "XUDY0017"),
            Primitive::ReplaceElementContent { .. } => (3, "XUDY0017"),
            Primitive::Put { uri, .. } => {
                if !uris.insert(uri) {
                    return Err(XPathError::new("XUDY0031", format!("two calls of fn:put put a node at {uri}")));
                }
                continue;
            }
            _ => (4, ""),
        };
        let target = p.target().expect("a primitive that is not a put has a target");
        if which < 4 && !once.insert((which, key(target))) {
            return Err(XPathError::new(code, "two updates of the same kind change one node"));
        }
        // The names the attributes of an element take.
        let (element, names): (Option<NodeRef>, Vec<(String, String)>) = match p {
            Primitive::Insert { place: Where::Attributes, content, .. } => (Some(target.clone()), attribute_names(&content.pieces)),
            Primitive::ReplaceNode { content, .. } if target.is_attribute() => (target.parent(), attribute_names(&content.pieces)),
            Primitive::Rename { name, .. } if target.is_attribute() => (target.parent(), vec![(name.prefix.clone(), name.uri.clone())]),
            _ => (None, Vec::new()),
        };
        let Some(element) = element else { continue };
        let seen = bindings.entry(key(&element)).or_default();
        for (prefix, uri) in names.into_iter().filter(|(p, _)| !p.is_empty() && p != "xml") {
            if seen.iter().any(|(p, u)| *p == prefix && *u != uri) {
                return Err(XPathError::new("XUDY0024", format!("updates of one element bind the prefix \"{prefix}\" to different namespaces")));
            }
            seen.push((prefix, uri));
        }
    }
    Ok(())
}

fn attribute_names(pieces: &[Piece]) -> Vec<(String, String)> {
    pieces.iter().filter_map(|p| if let Piece::Node(n) = p { Some((n.prefix().to_owned(), n.namespace_uri().to_owned())) } else { None }).collect()
}

/// The pending update list in a line: the primitives in order, each with its target and what it puts in. Until the
/// updates are applied (U5), the error a query that makes updates raises says what they are.
pub(crate) fn summary(updates: &[Primitive]) -> String {
    let node = |n: &NodeRef| crate::xpath::describe::describe_sequence(&[Item::Node(n.clone())]);
    let content = |c: &Content| {
        let pieces: Vec<String> = c.pieces.iter().map(|p| match p { Piece::Node(n) => node(n), Piece::Text(t) => format!("{t:?}") }).collect();
        format!("[{}]{}{}", pieces.join(", "), if c.preserve { "" } else { " no-preserve" }, if c.inherit { "" } else { " no-inherit" })
    };
    let lines: Vec<String> = updates
        .iter()
        .map(|p| match p {
            Primitive::Insert { place, target, content: c } => format!("insert {place:?} {} {}", node(target), content(c)),
            Primitive::Delete(target) => format!("delete {}", node(target)),
            Primitive::ReplaceNode { target, content: c } => format!("replace {} {}", node(target), content(c)),
            Primitive::ReplaceValue { target, text } => format!("replace value {} {text:?}", node(target)),
            Primitive::ReplaceElementContent { target, text } => format!("replace content {} {text:?}", node(target)),
            Primitive::Rename { target, name } => format!("rename {} {{{}}}{}:{}", node(target), name.uri, name.prefix, name.local),
            Primitive::Put { node: n, uri, params } => format!("put {} {uri:?} {}", node(n), params.len()),
        })
        .collect();
    lines.join("; ")
}
