//! fn:id, fn:element-with-id and fn:idref (F&O 3.1 sections 14.5.1-14.5.3) over the target document's IDs and
//! IDREFs (tree::ids: made once per document). Untyped documents have no element that is an ID itself, so
//! fn:element-with-id finds what fn:id finds. FODC0001 when the target node's root is not a document node.

use super::context::FN_NAMESPACE;
use super::expr_path::root_of;
use super::fn_node::{context_node, node_of};
use super::functions::{CallContext, FunctionLibrary, define};
use crate::core::error::XPathError;
use crate::core::xmlchars::is_ncname;
use crate::tree::{NodeKind, NodeRef};
use crate::xdm::item::{Item, Sequence};

fn is_xml_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r')
}

/// The strings of an xs:string* argument.
fn strings(arg: &[Item]) -> impl Iterator<Item = &str> {
    arg.iter().filter_map(|item| match item {
        Item::Atomic(a) => a.as_str(),
        _ => None,
    })
}

/// The node an id function looks in the document of: the argument, or the context item when it is omitted.
fn target(call: &CallContext<'_>, args: &[Sequence], function: &str) -> Result<NodeRef, XPathError> {
    let node = match args.get(1) {
        Some(arg) => node_of(arg).cloned().ok_or_else(|| XPathError::new("XPTY0004", format!("{function} needs a node")))?,
        None => context_node(call, function)?,
    };
    if root_of(&node).kind() != NodeKind::Document {
        return Err(XPathError::new("FODC0001", format!("{function}: the node is not in a tree whose root is a document node")));
    }
    Ok(node)
}

/// The elements whose ID is one of the IDREFs the strings hold (each string's white-space-separated tokens that are
/// NCNames), in document order, each once.
fn id_value(call: &mut CallContext<'_>, args: &[Sequence], function: &str) -> Result<Sequence, XPathError> {
    let node = target(call, args, function)?;
    let index = node.doc.id_index();
    let mut elements = Vec::new();
    for token in strings(&args[0]).flat_map(|s| s.split(is_xml_space)) {
        call.dynamic.tick()?;
        if is_ncname(token)
            && let Some(e) = index.element_with_id(token)
        {
            elements.push(e);
        }
    }
    elements.sort_unstable();
    elements.dedup();
    call.dynamic.check_length(elements.len())?;
    Ok(elements.into_iter().map(|e| Item::Node(NodeRef::node(&node.doc, e))).collect())
}

/// The attributes with an IDREF value equal to one of the strings that are NCNames (white space at either end
/// aside: `. castable as xs:NCName`), in document order, each once.
fn idref_value(call: &mut CallContext<'_>, args: &[Sequence]) -> Result<Sequence, XPathError> {
    let node = target(call, args, "fn:idref")?;
    let index = node.doc.id_index();
    let mut attributes = Vec::new();
    for candidate in strings(&args[0]).map(|s| s.trim_matches(is_xml_space)) {
        if !is_ncname(candidate) {
            continue;
        }
        for &a in index.attributes_referring_to(candidate) {
            call.dynamic.tick()?;
            attributes.push(a);
        }
    }
    attributes.sort_unstable();
    attributes.dedup();
    call.dynamic.check_length(attributes.len())?;
    Ok(attributes.into_iter().map(|a| Item::Node(NodeRef::attribute(&node.doc, a))).collect())
}

pub fn register_id_functions(lib: &mut FunctionLibrary) {
    let fn_ = FN_NAMESPACE;
    define(lib, fn_, "id", &["xs:string*"], |call, a| id_value(call, a, "fn:id"));
    define(lib, fn_, "id", &["xs:string*", "node()"], |call, a| id_value(call, a, "fn:id"));
    define(lib, fn_, "element-with-id", &["xs:string*"], |call, a| id_value(call, a, "fn:element-with-id"));
    define(lib, fn_, "element-with-id", &["xs:string*", "node()"], |call, a| id_value(call, a, "fn:element-with-id"));
    define(lib, fn_, "idref", &["xs:string*"], |call, a| idref_value(call, a));
    define(lib, fn_, "idref", &["xs:string*", "node()"], |call, a| idref_value(call, a));
}
