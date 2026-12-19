//! What an updating XQuery query asks of the host's tree (XQuery Update Facility 3.0): its update primitives, checked
//! (section 3.2.2) and put in the order they are applied, for the host to apply - the tree is not built again.

use std::sync::Arc;

use super::run::Hit;
use super::tree::HostTree;
use crate::core::error::XPathError;
use crate::serialize::{SerializationParams, serialize_metered};
use crate::tree::NodeRef;
use crate::xdm::item::Item;
use crate::xpath::DynamicContext;
use crate::xpath::fn_serialize::parameters;
use crate::xquery::apply::{apply, check_attributes};
use crate::xquery::update::{self, Content, Primitive, Where};

/// What an updating query gave: its value, and its updates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Updating {
    pub hits: Vec<Hit>,
    pub updates: Vec<Update>,
}

/// Where an insertion puts its content: beside its target, or among its children (Into: after them).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InsertPlace {
    Before,
    After,
    Into,
    First,
    Last,
}

/// A part of what an insertion or a replacement puts in: text, or a node serialized as Hit::Xml is, with the host's
/// number when it is a node of the host's tree (a move is the insertion of a node and its deletion).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Piece {
    Text(String),
    Xml { xml: String, origin: Option<u64> },
}

/// One update, its target by the host's number of the node as it was before the query; or what fn:put puts. A name is
/// its text as written ("p:local" with a prefix): the host's tree has no namespaces.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Update {
    Insert { place: InsertPlace, target: u64, content: Vec<Piece> },
    /// Attributes (name, value) added to the element.
    InsertAttributes { target: u64, attributes: Vec<(String, String)> },
    Delete { target: u64 },
    ReplaceNode { target: u64, content: Vec<Piece> },
    /// An attribute replaced by attributes (name, value), none or more.
    ReplaceAttribute { target: u64, attributes: Vec<(String, String)> },
    /// The value of an attribute or text node.
    ReplaceValue { target: u64, value: String },
    /// An element's children replaced by text (none when it is empty).
    ReplaceContent { target: u64, text: String },
    Rename { target: u64, name: String },
    /// The node serialized by fn:put's parameters (the default XML when it has none), and where it is put.
    Put { uri: String, text: String },
}

/// The step of upd:applyUpdates (section 3.2.2) that applies p: insert into and attributes, replace value and
/// rename; the other insertions; replace node; replace element content; delete; then fn:put.
fn step(p: &Primitive) -> u8 {
    match p {
        Primitive::Insert { place: Where::Into | Where::Attributes, .. } | Primitive::ReplaceValue { .. } | Primitive::Rename { .. } => 0,
        Primitive::Insert { .. } => 1,
        Primitive::ReplaceNode { .. } => 2,
        Primitive::ReplaceElementContent { .. } => 3,
        Primitive::Delete(_) => 4,
        Primitive::Put { .. } => 5,
    }
}

/// A name as text: "p:local" with a prefix.
fn text_of(prefix: &str, local: &str) -> String {
    if prefix.is_empty() { local.to_owned() } else { format!("{prefix}:{local}") }
}

/// node serialized by params, its bytes counted (KXLM0003).
fn serialized(node: NodeRef, params: &SerializationParams, dc: &mut DynamicContext) -> Result<String, XPathError> {
    let meter = dc.meter();
    let text = serialize_metered(&[Item::Node(node)], params, &mut || dc.tick(), &meter)?;
    dc.charge(text.len() as u64)?;
    Ok(text)
}

/// What an insertion or a replacement puts in, for the host.
fn pieces(c: &Content, tree: &HostTree, dc: &mut DynamicContext) -> Result<Vec<Piece>, XPathError> {
    c.pieces
        .iter()
        .map(|p| match p {
            update::Piece::Text(t) => Ok(Piece::Text(t.clone())),
            update::Piece::Node(n) => Ok(Piece::Xml { xml: serialized(n.clone(), &SerializationParams::default(), dc)?, origin: tree.id_of(n) }),
        })
        .collect()
}

/// The attributes an insertion or the replacement of an attribute puts in, (name, value).
fn attributes(c: &Content) -> Vec<(String, String)> {
    c.pieces.iter().filter_map(|p| if let update::Piece::Node(n) = p { Some((text_of(n.prefix(), n.local_name()), n.string_value())) } else { None }).collect()
}

/// The updates of the host's tree a query ended with, in the order they are applied. Updates of a tree the query
/// made are applied for their errors only (XUDY0021); the host's tree is built again only when fn:put puts a node
/// of it, which is put as the updates change it.
pub(crate) fn host_updates(updates: &[Primitive], tree: &HostTree, dc: &mut DynamicContext) -> Result<Vec<Update>, XPathError> {
    let host = tree.document();
    let on_host = |n: &NodeRef| Arc::ptr_eq(&n.doc, host);
    let puts_host = updates.iter().any(|p| matches!(p, Primitive::Put { node, .. } if on_host(node)));
    let (mut mine, made): (Vec<&Primitive>, Vec<&Primitive>) = updates.iter().partition(|p| p.target().is_some_and(on_host));
    let rebuilt = if puts_host { apply(&updates.iter().collect::<Vec<_>>(), dc)? } else { apply(&made, dc)? };
    if !puts_host {
        check_attributes(host, &mine)?;
    }
    mine.extend(made.iter().filter(|p| matches!(p, Primitive::Put { .. })));
    mine.sort_by_key(|p| step(p));
    let id = |n: &NodeRef| tree.id_of(n).expect("an update of the host's tree has a node of it as its target");
    let mut list = Vec::with_capacity(mine.len());
    for p in mine {
        list.push(match p {
            Primitive::Insert { place: Where::Attributes, target, content } => Update::InsertAttributes { target: id(target), attributes: attributes(content) },
            Primitive::Insert { place, target, content } => {
                let place = match place {
                    Where::Before => InsertPlace::Before,
                    Where::After => InsertPlace::After,
                    Where::First => InsertPlace::First,
                    Where::Last => InsertPlace::Last,
                    Where::Into | Where::Attributes => InsertPlace::Into,
                };
                Update::Insert { place, target: id(target), content: pieces(content, tree, dc)? }
            }
            Primitive::Delete(target) => Update::Delete { target: id(target) },
            Primitive::ReplaceNode { target, content } if target.is_attribute() => Update::ReplaceAttribute { target: id(target), attributes: attributes(content) },
            Primitive::ReplaceNode { target, content } => Update::ReplaceNode { target: id(target), content: pieces(content, tree, dc)? },
            Primitive::ReplaceValue { target, text } => Update::ReplaceValue { target: id(target), value: text.clone() },
            Primitive::ReplaceElementContent { target, text } => Update::ReplaceContent { target: id(target), text: text.clone() },
            Primitive::Rename { target, name } => Update::Rename { target: id(target), name: text_of(&name.prefix, &name.local) },
            Primitive::Put { node, uri, params } => {
                let node = rebuilt.iter().find(|r| Arc::ptr_eq(&r.before, &node.doc)).map_or_else(|| node.clone(), |r| r.moved(node));
                Update::Put { uri: uri.clone(), text: serialized(node, &parameters(Some(params))?, dc)? }
            }
        });
    }
    Ok(list)
}
