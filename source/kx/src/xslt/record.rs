//! A sequence constructor's result held back (XSLT 3.0 sections 8.3, 8.4): the calls it makes on an Out, recorded to
//! be made again on another - all of them, or only those of some of the items at the top level - or dropped. A
//! recording that builds also builds each element it is given at the top level as the element comes, so that what
//! fails in building it fails where it is written (inside an xsl:try), and so that whether it has children is known
//! (xsl:where-populated).

use super::instructions::OutName;
use super::out::{CopyBases, Out, TreeOut};
use crate::core::error::XPathError;
use crate::tree::{Document, NodeKind, NodeRef};
use crate::xdm::item::Item;
use crate::xml::NamespaceDecl;

type R = Result<(), XPathError>;

/// One call on an Out.
enum Call {
    /// With the Out::copy_bases said before it.
    StartElement(OutName, Vec<NamespaceDecl>, Option<Box<CopyBases>>),
    Attribute(OutName, String),
    EndElement,
    Text(String),
    TextUnescaped(String),
    Comment(String),
    ProcessingInstruction(String, String),
    Namespace(String, String),
    NoInherit,
    Item(Item),
    /// With the Out::copy_bases said before it.
    Copy(NodeRef, bool, Option<Box<CopyBases>>),
}

/// An item at the top level of a recording: where its calls begin, and for an element built whether it has
/// children.
struct Top {
    begin: usize,
    children: bool,
}

#[derive(Default)]
pub(crate) struct RecordingOut {
    calls: Vec<Call>,
    tops: Vec<Top>,
    /// How deep inside elements the calls are now.
    depth: usize,
    building: bool,
    /// The element at the top level being built.
    tree: Option<TreeOut>,
    /// Whether it is written where disabled output escaping keeps its mark (Out::keeps_marks).
    marks: bool,
    /// Out::copy_bases, for the call that comes next at the top level.
    bases: Option<Box<CopyBases>>,
}

impl RecordingOut {
    /// A recording to be made again where disabled output escaping keeps its mark when marks.
    pub(crate) fn marking(marks: bool) -> Self {
        Self { marks, ..Self::default() }
    }

    /// A recording that builds the elements at its top level as well.
    pub(crate) fn building(marks: bool) -> Self {
        Self { building: true, marks, ..Self::default() }
    }

    /// A call at the top level begins an item there.
    fn begin_top(&mut self) {
        if self.depth == 0 {
            self.tops.push(Top { begin: self.calls.len(), children: false });
        }
    }

    /// The element being built, when a call goes inside it.
    fn inside(&mut self) -> Option<&mut TreeOut> {
        if self.depth == 0 { None } else { self.tree.as_mut() }
    }

    /// Makes the calls recorded, in order, on out.
    pub(crate) fn replay(&self, out: &mut dyn Out) -> R {
        replay_calls(&self.calls, out)
    }

    /// Each item at the top level: its Top and its calls.
    fn items(&self) -> impl Iterator<Item = (&Top, &[Call])> {
        self.tops.iter().enumerate().map(|(i, top)| (top, &self.calls[top.begin..self.tops.get(i + 1).map_or(self.calls.len(), |t| t.begin)]))
    }

    /// Whether an item at the top level is not vacuous (section 8.4.2).
    pub(crate) fn has_content(&self) -> bool {
        self.items().any(|(_, calls)| calls.first().is_some_and(|c| !vacuous(c)))
    }

    /// Makes on out the calls of the items at the top level that are not deemed empty (section 8.4.1). Whether an
    /// element has children is known in a recording that builds.
    pub(crate) fn replay_populated(&self, out: &mut dyn Out) -> R {
        for (top, calls) in self.items() {
            if calls.first().is_some_and(|c| !deemed_empty(top, c)) {
                replay_calls(calls, out)?;
            }
        }
        Ok(())
    }
}

fn replay_calls(calls: &[Call], out: &mut dyn Out) -> R {
    let say = |bases: &Option<Box<CopyBases>>, out: &mut dyn Out| {
        if let Some(bases) = bases {
            out.copy_bases(&|| Some(bases.0.clone()), &bases.1);
        }
    };
    for call in calls {
        match call {
            Call::StartElement(name, namespaces, bases) => {
                say(bases, out);
                out.start_element(name, namespaces)?;
            }
            Call::Attribute(name, value) => out.attribute(name, value)?,
            Call::EndElement => out.end_element()?,
            Call::Text(text) => out.text(text)?,
            Call::TextUnescaped(text) => out.text_unescaped(text)?,
            Call::Comment(text) => out.comment(text)?,
            Call::ProcessingInstruction(target, data) => out.processing_instruction(target, data)?,
            Call::Namespace(prefix, uri) => out.namespace(prefix, uri)?,
            Call::NoInherit => out.no_inherit(),
            Call::Item(item) => out.item(item)?,
            Call::Copy(node, copy_namespaces, bases) => {
                say(bases, out);
                out.copy(node, *copy_namespaces)?;
            }
        }
    }
    Ok(())
}

fn has_children(n: &NodeRef) -> bool {
    n.doc.first_child_of(n.index) != Document::NONE
}

/// Whether test holds for each item of item flattened: an array's members in their turn, taken apart from a list
/// of our own (true for an array with none).
fn all_flattened(item: &Item, test: impl Fn(&Item) -> bool) -> bool {
    let mut pending = vec![item];
    while let Some(next) = pending.pop() {
        match next {
            Item::Array(a) => pending.extend(a.members().iter().flat_map(|m| m.iter())),
            other if !test(other) => return false,
            _ => {}
        }
    }
    true
}

/// Section 8.4.2: a zero-length text node, a document node without children, an atomic value whose string is
/// zero-length, an array of such (flattened).
fn vacuous(call: &Call) -> bool {
    let node = |n: &NodeRef| match n.kind() {
        NodeKind::Document => !has_children(n),
        NodeKind::Text => n.string_value().is_empty(),
        _ => false,
    };
    match call {
        Call::Text(text) | Call::TextUnescaped(text) => text.is_empty(),
        Call::Item(item) => all_flattened(item, |i| match i {
            Item::Atomic(a) => a.canonical().is_empty(),
            Item::Node(n) => node(n),
            _ => false,
        }),
        Call::Copy(n, ..) => node(n),
        _ => false,
    }
}

/// Section 8.4.1: a document or element node without children; another node whose string value is zero-length; an
/// atomic value whose string is; an empty map; an array of such (flattened).
fn deemed_empty(top: &Top, call: &Call) -> bool {
    let node = |n: &NodeRef| match n.kind() {
        NodeKind::Document | NodeKind::Element => !has_children(n),
        _ => n.string_value().is_empty(),
    };
    match call {
        Call::StartElement(..) => !top.children,
        Call::Attribute(_, value) => value.is_empty(),
        Call::Namespace(_, uri) => uri.is_empty(),
        Call::Text(text) | Call::TextUnescaped(text) | Call::Comment(text) => text.is_empty(),
        Call::ProcessingInstruction(_, data) => data.is_empty(),
        Call::Item(item) => all_flattened(item, |i| match i {
            Item::Atomic(a) => a.canonical().is_empty(),
            Item::Node(n) => node(n),
            Item::Map(m) => m.size() == 0,
            _ => false,
        }),
        Call::Copy(n, ..) => node(n),
        Call::EndElement | Call::NoInherit => false,
    }
}

impl Out for RecordingOut {
    fn start_element(&mut self, name: &OutName, namespaces: &[NamespaceDecl]) -> R {
        self.begin_top();
        if self.depth == 0 && self.building {
            self.tree = Some(TreeOut::parentless());
        }
        if let Some(t) = self.tree.as_mut() {
            t.start_element(name, namespaces)?;
        }
        self.depth += 1;
        let bases = self.bases.take();
        self.calls.push(Call::StartElement(name.clone(), namespaces.to_vec(), bases));
        Ok(())
    }

    fn attribute(&mut self, name: &OutName, value: &str) -> R {
        self.begin_top();
        if let Some(t) = self.inside() {
            t.attribute(name, value)?;
        }
        self.calls.push(Call::Attribute(name.clone(), value.to_owned()));
        Ok(())
    }

    fn end_element(&mut self) -> R {
        if let Some(t) = self.inside() {
            t.end_element()?;
        }
        self.depth = self.depth.saturating_sub(1);
        self.calls.push(Call::EndElement);
        if self.depth == 0
            && let Some(t) = self.tree.take()
        {
            let doc = t.finish()?;
            let children = doc.node_count() > 0 && doc.first_child_of(0) != Document::NONE;
            if let Some(top) = self.tops.last_mut() {
                top.children = children;
            }
        }
        Ok(())
    }

    fn text(&mut self, text: &str) -> R {
        self.begin_top();
        if let Some(t) = self.inside() {
            t.text(text)?;
        }
        self.calls.push(Call::Text(text.to_owned()));
        Ok(())
    }

    fn text_unescaped(&mut self, text: &str) -> R {
        self.begin_top();
        if let Some(t) = self.inside() {
            t.text_unescaped(text)?;
        }
        self.calls.push(Call::TextUnescaped(text.to_owned()));
        Ok(())
    }

    fn keeps_marks(&self) -> bool {
        self.marks
    }

    fn comment(&mut self, text: &str) -> R {
        self.begin_top();
        if let Some(t) = self.inside() {
            t.comment(text)?;
        }
        self.calls.push(Call::Comment(text.to_owned()));
        Ok(())
    }

    fn processing_instruction(&mut self, target: &str, data: &str) -> R {
        self.begin_top();
        if let Some(t) = self.inside() {
            t.processing_instruction(target, data)?;
        }
        self.calls.push(Call::ProcessingInstruction(target.to_owned(), data.to_owned()));
        Ok(())
    }

    fn namespace(&mut self, prefix: &str, uri: &str) -> R {
        self.begin_top();
        if let Some(t) = self.inside() {
            t.namespace(prefix, uri)?;
        }
        self.calls.push(Call::Namespace(prefix.to_owned(), uri.to_owned()));
        Ok(())
    }

    fn no_inherit(&mut self) {
        if let Some(t) = self.inside() {
            t.no_inherit();
        }
        self.calls.push(Call::NoInherit);
    }

    fn item(&mut self, item: &Item) -> R {
        self.begin_top();
        if let Some(t) = self.inside() {
            t.item(item)?;
        }
        self.calls.push(Call::Item(item.clone()));
        Ok(())
    }

    fn copy(&mut self, node: &NodeRef, copy_namespaces: bool) -> R {
        self.begin_top();
        if let Some(t) = self.inside() {
            t.copy(node, copy_namespaces)?;
        }
        let bases = self.bases.take();
        self.calls.push(Call::Copy(node.clone(), copy_namespaces, bases));
        Ok(())
    }

    fn copy_bases(&mut self, of: &dyn Fn() -> Option<String>, instruction: &str) {
        if self.depth == 0 {
            self.bases = Some(Box::new((of().unwrap_or_default(), instruction.to_owned())));
        }
    }
}
