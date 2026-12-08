//! The tree's tests (ported from the C++ test_tree, test_namepool - onto a document's own name table - and
//! test_axis, expectations unchanged).

use std::cmp::Ordering;
use std::sync::Arc;

use super::*;
use crate::xml::{ParseOptions, XML_NAMESPACE};

fn parse(xml: &str) -> Arc<Document> {
    parse_document(xml.as_bytes(), &ParseOptions::default()).unwrap()
}

fn element(doc: &Arc<Document>) -> NodeRef {
    NodeRef::document_element(doc)
}

// ---- test_tree

#[test]
fn tree_string_value_of_element_concatenates_text() {
    let doc = parse("<a>x<b>y</b>z<!--c--><?p q?></a>");
    assert_eq!(element(&doc).string_value(), "xyz");
    assert_eq!(NodeRef::root(&doc).string_value(), "xyz");
    assert_eq!(NodeRef::root(&doc).kind(), NodeKind::Document);
    assert_eq!(element(&doc).kind(), NodeKind::Element);
}

#[test]
fn tree_adjacent_text_merged() {
    let doc = parse("<a>a&amp;b<![CDATA[c]]>d</a>");
    let a = element(&doc);
    let first = doc.first_child_of(a.index);
    assert_ne!(first, Document::NONE);
    assert_eq!(doc.kind_of(first), NodeKind::Text);
    assert_eq!(doc.text_of(first), "a&bcd");
    assert_eq!(doc.next_sibling_of(first), Document::NONE);
}

#[test]
fn tree_kinds_names_and_text() {
    let doc = parse("<p:a xmlns:p='u'><!--c--><?t d?></p:a>");
    let a = element(&doc);
    assert_eq!(doc.names().uri(a.name().fp), "u");
    assert_eq!(doc.names().local(a.name().fp), "a");
    assert_eq!(doc.names().prefix(a.name().prefix), "p");
    let comment = doc.first_child_of(a.index);
    assert_eq!(doc.kind_of(comment), NodeKind::Comment);
    assert_eq!(doc.text_of(comment), "c");
    let pi = doc.next_sibling_of(comment);
    assert_eq!(doc.kind_of(pi), NodeKind::ProcessingInstruction);
    assert_eq!(doc.names().local(doc.name_of(pi).fp), "t");
    assert_eq!(doc.text_of(pi), "d");
    assert_eq!(doc.namespace_count_of(a.index), 1);
}

#[test]
fn tree_attribute_parent_and_order() {
    let doc = parse("<a x='1' y='2'><b/></a>");
    let a = element(&doc);
    assert_eq!(doc.attribute_count_of(a.index), 2);
    let x = NodeRef::attribute(&doc, doc.first_attribute_of(a.index));
    let y = NodeRef::attribute(&doc, doc.first_attribute_of(a.index) + 1);
    assert_eq!(x.kind(), NodeKind::Attribute);
    assert_eq!(x.string_value(), "1");
    assert_eq!(doc.names().local(y.name().fp), "y");
    assert_eq!(x.parent(), Some(a.clone()));
    let b = NodeRef::node(&doc, doc.first_child_of(a.index));
    assert_eq!(compare_order(&a, &x), Ordering::Less);
    assert_eq!(compare_order(&x, &y), Ordering::Less);
    assert_eq!(compare_order(&y, &b), Ordering::Less);
    assert_eq!(compare_order(&b, &a), Ordering::Greater);
    assert_eq!(compare_order(&b, &b), Ordering::Equal);
    assert_eq!(NodeRef::root(&doc).parent(), None);
}

#[test]
fn tree_order_across_documents() {
    let first = parse("<a/>");
    let second = parse("<a/>");
    assert!(first.document_number() < second.document_number());
    assert_eq!(compare_order(&element(&first), &NodeRef::root(&second)), Ordering::Less);
    assert_eq!(compare_order(&NodeRef::root(&second), &element(&first)), Ordering::Greater);
    assert_ne!(NodeRef::root(&first), NodeRef::root(&second));
}

#[test]
fn tree_100k_deep_nesting_builds_and_walks() {
    let depth = 100_000;
    let xml = "<a>".repeat(depth) + "x" + &"</a>".repeat(depth);
    let doc = parse(&xml);
    let mut i = element(&doc).index;
    let mut down = 1;
    while doc.first_child_of(i) != Document::NONE && doc.kind_of(doc.first_child_of(i)) == NodeKind::Element {
        i = doc.first_child_of(i);
        down += 1;
    }
    assert_eq!(down, depth);
    assert_eq!(doc.text_of(doc.first_child_of(i)), "x");
    let mut up = 0;
    let mut n = Some(NodeRef::node(&doc, i));
    while let Some(node) = n {
        up += 1;
        n = node.parent();
    }
    assert_eq!(up, depth + 1); // the elements and the document node
    assert_eq!(element(&doc).string_value(), "x");
}

#[test]
fn tree_find_name_looks_up_without_adding() {
    let doc = parse("<p:a xmlns:p='u' x='1'/>");
    let a = element(&doc);
    assert_eq!(doc.find_name("u", "a"), Some(a.name().fp));
    assert_eq!(doc.find_name("", "x"), Some(NodeRef::attribute(&doc, doc.first_attribute_of(a.index)).name().fp));
    assert_eq!(doc.find_name("", "a"), None);
    assert_eq!(doc.find_name("u", "x"), None);
    assert_eq!(doc.find_name("never", "a"), None);
}

// ---- test_namepool, onto a document's name table

#[test]
fn namepool_same_name_same_fingerprint() {
    let mut t = NameTable::default();
    let a = t.allocate("u", "a");
    assert_eq!(t.allocate("u", "a"), a);
    assert_ne!(t.allocate("v", "a"), a);
    assert_ne!(t.allocate("", "a"), a);
    assert_eq!(t.uri(a), "u");
    assert_eq!(t.local(a), "a");
    assert_eq!(t.uri_code_of(a), t.allocate_uri("u"));
    assert_eq!(t.find("u", "a"), Some(a));
    assert_eq!(t.find("u", "never"), None);
}

#[test]
fn namepool_prefixes_and_reserved_codes() {
    let mut t = NameTable::default();
    assert_eq!(t.allocate_prefix(""), 0);
    assert_eq!(t.allocate_uri(""), 0);
    let p = t.allocate_prefix("p");
    assert_eq!(t.allocate_prefix("p"), p);
    assert_eq!(t.prefix(p), "p");
    assert_eq!(t.prefix(NameTable::XML_PREFIX), "xml");
    assert_eq!(t.uri_text(NameTable::XML_URI), XML_NAMESPACE);
}

#[test]
fn namepool_grows() {
    let mut t = NameTable::default();
    let first = t.allocate("urn:first", "x");
    for i in 0..10_000 {
        t.allocate(&format!("urn:{i}"), &format!("n{i}"));
    }
    assert_eq!(t.local(first), "x");
    assert_eq!(t.uri(first), "urn:first");
}

// ---- test_axis

/// The nodes on an axis, by name: an element or attribute by local name, a namespace node by its prefix ("#default"
/// for the default namespace), the document "#doc", text "#text".
fn names(origin: &NodeRef, axis: Axis) -> String {
    iterate_axis(origin, axis)
        .map(|n| match n.kind() {
            NodeKind::Document => "#doc".to_owned(),
            NodeKind::Text => "#text".to_owned(),
            NodeKind::Namespace if n.local_name().is_empty() => "#default".to_owned(),
            _ => n.local_name().to_owned(),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The first element named `local` in document order.
fn find(doc: &Arc<Document>, local: &str) -> NodeRef {
    (0..doc.node_count() as u32)
        .find(|&i| doc.kind_of(i) == NodeKind::Element && doc.names().local(doc.name_of(i).fp) == local)
        .map_or_else(|| NodeRef::root(doc), |i| NodeRef::node(doc, i))
}

fn sample() -> Arc<Document> {
    parse("<r><a><b/><c/></a><d xmlns:p=\"u\"><e/></d></r>")
}

#[test]
fn axis_child_and_descendant() {
    let doc = sample();
    assert_eq!(names(&find(&doc, "r"), Axis::Child), "a d");
    assert_eq!(names(&find(&doc, "r"), Axis::Descendant), "a b c d e");
    assert_eq!(names(&find(&doc, "a"), Axis::DescendantOrSelf), "a b c");
    assert_eq!(names(&NodeRef::root(&doc), Axis::Child), "r");
    assert_eq!(names(&find(&doc, "b"), Axis::Child), "");
    assert_eq!(names(&find(&doc, "b"), Axis::SelfAxis), "b");
}

#[test]
fn axis_parent_and_ancestor_reverse_order() {
    let doc = sample();
    assert_eq!(names(&find(&doc, "b"), Axis::Parent), "a");
    assert_eq!(names(&find(&doc, "r"), Axis::Parent), "#doc");
    assert_eq!(names(&NodeRef::root(&doc), Axis::Parent), "");
    assert_eq!(names(&find(&doc, "e"), Axis::Ancestor), "d r #doc");
    assert_eq!(names(&find(&doc, "e"), Axis::AncestorOrSelf), "e d r #doc");
}

#[test]
fn axis_siblings() {
    let doc = sample();
    assert_eq!(names(&find(&doc, "b"), Axis::FollowingSibling), "c");
    assert_eq!(names(&find(&doc, "a"), Axis::FollowingSibling), "d");
    assert_eq!(names(&find(&doc, "c"), Axis::PrecedingSibling), "b");
    assert_eq!(names(&find(&doc, "d"), Axis::PrecedingSibling), "a");
    assert_eq!(names(&find(&doc, "a"), Axis::PrecedingSibling), "");
}

#[test]
fn axis_following_excludes_descendants() {
    let doc = sample();
    assert_eq!(names(&find(&doc, "b"), Axis::Following), "c d e");
    assert_eq!(names(&find(&doc, "a"), Axis::Following), "d e");
    assert_eq!(names(&find(&doc, "e"), Axis::Following), "");
}

#[test]
fn axis_preceding_excludes_ancestors() {
    let doc = sample();
    assert_eq!(names(&find(&doc, "e"), Axis::Preceding), "c b a");
    assert_eq!(names(&find(&doc, "d"), Axis::Preceding), "c b a");
    assert_eq!(names(&find(&doc, "b"), Axis::Preceding), "");
}

#[test]
fn axis_attribute_and_attribute_origins() {
    let doc = parse("<x k=\"1\" j=\"2\"><y/>t</x>");
    let x = find(&doc, "x");
    assert_eq!(names(&x, Axis::Attribute), "k j");
    assert_eq!(names(&NodeRef::node(&doc, doc.first_child_of(x.index) + 1), Axis::Attribute), ""); // the text node
    let k = NodeRef::attribute(&doc, doc.first_attribute_of(x.index));
    assert_eq!(names(&k, Axis::Parent), "x");
    assert_eq!(names(&k, Axis::Ancestor), "x #doc");
    assert_eq!(names(&k, Axis::Following), "y #text");
    assert_eq!(names(&k, Axis::Preceding), "");
    assert_eq!(names(&k, Axis::Child), "");
    assert_eq!(names(&k, Axis::FollowingSibling), "");
    assert_eq!(names(&k, Axis::DescendantOrSelf), "k");
}

#[test]
fn axis_namespace_inherits_and_includes_xml() {
    let doc = sample();
    assert_eq!(names(&find(&doc, "e"), Axis::Namespace), "xml p");
    assert_eq!(names(&find(&doc, "b"), Axis::Namespace), "xml");
    let values: String = iterate_axis(&find(&doc, "e"), Axis::Namespace).map(|n| n.string_value() + ";").collect();
    assert_eq!(values, format!("{XML_NAMESPACE};u;"));
}

#[test]
fn axis_namespace_undeclared_default_is_gone() {
    let doc = parse("<a xmlns=\"u\"><b xmlns=\"\"/></a>");
    assert_eq!(names(&find(&doc, "a"), Axis::Namespace), "#default xml");
    assert_eq!(names(&find(&doc, "b"), Axis::Namespace), "xml");
}

#[test]
fn axis_descendant_on_100k_deep_is_iterative() {
    let depth = 100_000;
    let doc = parse(&("<a>".repeat(depth) + &"</a>".repeat(depth)));
    assert_eq!(iterate_axis(&element(&doc), Axis::Descendant).count(), depth - 1);
    let deepest = NodeRef::node(&doc, depth as u32);
    assert_eq!(iterate_axis(&deepest, Axis::Ancestor).count(), depth); // the other elements and the document node
    assert_eq!(iterate_axis(&deepest, Axis::Preceding).count(), 0);
}

/// The children of the root element: an element's local name, a text node's text in brackets, "!" for a comment.
fn children(xml: &str) -> String {
    let doc = parse(xml);
    iterate_axis(&element(&doc), Axis::Child)
        .map(|n| match n.kind() {
            NodeKind::Text => format!("[{}]", n.string_value()),
            NodeKind::Element => n.local_name().to_owned(),
            _ => "!".to_owned(),
        })
        .collect::<Vec<_>>()
        .join(",")
}

#[test]
fn tree_white_space_in_element_content_makes_no_text_node() {
    // XDM 3.1 section 6.7.3: a text node that would be white space in element content is not made.
    let dtd = "<!DOCTYPE r [<!ELEMENT r (a | m)*><!ELEMENT a EMPTY><!ELEMENT m (#PCDATA | a)*>]>";
    assert_eq!(children(&format!("{dtd}<r>\n  <a/>\n  <m> <a/> </m>\n</r>")), "a,m");
    assert_eq!(children(&format!("{dtd}<r> <!--c--> <a/> </r>")), "!,a");
    // What is not white space in element content joins the white space around it.
    assert_eq!(children(&format!("{dtd}<r> <![CDATA[x]]> <a/> </r>")), "[ x ],a");
    assert_eq!(children(&format!("{dtd}<r> <![CDATA[ ]]> </r>")), "[   ]");
    assert_eq!(children(&format!("{dtd}<r> &#x20; <a/></r>")), "[   ],a");
    assert_eq!(children(&format!("{dtd}<r><m> <a/> </m></r>")), "m");
    assert_eq!(string_value_of(&format!("{dtd}<r><m> <a/> </m></r>")), "  ");
    // Without a declaration read, the white space is text.
    assert_eq!(children("<r> <a/> </r>"), "[ ],a,[ ]");
    assert_eq!(children("<!DOCTYPE r SYSTEM 'not-read.dtd'><r> <a/> </r>"), "[ ],a,[ ]");
    // Kept when asked.
    let kept = parse_document(format!("{dtd}<r> <a/> </r>").as_bytes(), &ParseOptions { keep_element_content_whitespace: true, ..ParseOptions::default() }).unwrap();
    assert_eq!(element(&kept).string_value(), "  ");
}

fn string_value_of(xml: &str) -> String {
    element(&parse(xml)).string_value()
}

#[test]
fn tree_subtree_is_a_document_of_its_own() {
    let doc = parse("<!DOCTYPE r [<!ATTLIST e id ID #IMPLIED>]><r xmlns:p='urn:p' xmlns='urn:d' a='1'><e id='out'/><p:m xml:id='m' xmlns='' b='2'>t<e id='in' c='3'><!--c--></e>u</p:m><e id='after'/></r>");
    let m = doc.id_index().element_with_id("m").expect("the element is there");
    let sub = Arc::new(doc.subtree(m, "http://example.com/base"));
    assert_eq!(sub.base_uri(), "http://example.com/base");
    assert_eq!(sub.document_uri(), None);
    let root = NodeRef::document_element(&sub);
    assert_eq!((root.local_name(), root.namespace_uri(), root.string_value().as_str()), ("m", "urn:p", "tu"));
    assert!(root.parent().is_some_and(|p| p.kind() == NodeKind::Document));
    assert_eq!(sub.next_sibling_of(root.index), Document::NONE);
    // The namespaces in scope at the element are declared on it: p from outside, the default undeclared on it.
    let bound: Vec<(String, String)> = in_scope_bindings(&sub, root.index).iter().map(|b| (sub.names().prefix(b.prefix).to_owned(), sub.names().uri_text(b.uri).to_owned())).collect();
    assert_eq!(bound, [("xml".to_owned(), XML_NAMESPACE.to_owned()), ("p".to_owned(), "urn:p".to_owned())]);
    // Its attributes and IDs are the subtree's alone.
    assert_eq!(sub.attribute_count_of(root.index), 2);
    let inner = sub.id_index().element_with_id("in").expect("the inner element");
    assert_eq!((sub.depth_of(inner), sub.parent_of(inner), sub.attribute_value(sub.first_attribute_of(inner) + 1)), (2, root.index, "3"));
    assert_eq!(sub.id_index().element_with_id("out"), None);
    assert_eq!(sub.id_index().element_with_id("after"), None);
    assert_eq!(sub.node_count(), 6);
}

/// The subtree of an element that has no parent (a tree whose first node is the element) is a document as another:
/// a document node above the element, the depths counted from it.
#[test]
fn tree_subtree_of_a_parentless_element() {
    use crate::xml::{Name, Receiver};
    let mut builder = TreeBuilder::default();
    builder.start_element(Name { prefix: "", uri: "", local: "top" }, &[]);
    builder.attribute(Name { prefix: "", uri: "", local: "a" }, "1", 0);
    builder.end_start_tag();
    builder.start_element(Name { prefix: "", uri: "", local: "in" }, &[]);
    builder.end_start_tag();
    builder.characters("t");
    builder.end_element();
    builder.end_element();
    let doc = builder.take().unwrap();
    assert_eq!(doc.kind_of(0), NodeKind::Element);
    let sub = Arc::new(doc.subtree(0, "http://example.com/base"));
    assert_eq!((sub.kind_of(0), sub.depth_of(0), sub.attribute_count_of(0), sub.node_count()), (NodeKind::Document, 0, 0, 4));
    let root = NodeRef::document_element(&sub);
    assert_eq!((root.local_name(), sub.depth_of(root.index), sub.attribute_count_of(root.index), root.string_value().as_str()), ("top", 1, 1, "t"));
    assert!(root.parent().is_some_and(|p| p.kind() == NodeKind::Document));
    let inner = sub.first_child_of(root.index);
    assert_eq!((sub.depth_of(inner), sub.parent_of(inner)), (2, root.index));
}

// ---- the lines of elements

const LINED: &str = "<!DOCTYPE a [<!ENTITY e \"<f/><g/>\">]>\n<a>\n  <b x='1'\n     y='2'/>\r\n<c/>\r<d>&e;</d>\n</a>";

fn element_lines(doc: &Document) -> Vec<u32> {
    (0..doc.node_count() as u32).filter(|&i| doc.kind_of(i) == NodeKind::Element).map(|i| doc.line_of(i)).collect()
}

#[test]
fn element_lines_are_kept_when_asked() {
    let doc = parse_document(LINED.as_bytes(), &ParseOptions { element_lines: true, ..ParseOptions::default() }).unwrap();
    // a, b (its start tag begins in line 3), c (after a CRLF), d (after a CR), and f and g of the entity: the line of
    // the reference.
    assert_eq!(element_lines(&doc), [2, 3, 5, 6, 6, 6]);
    // No other node has one.
    assert_eq!(doc.line_of(0), 0);
    // A copy keeps them: without the text nodes, and d alone.
    let keep: Vec<bool> = (0..doc.node_count() as u32).map(|i| doc.kind_of(i) != NodeKind::Text).collect();
    assert_eq!(element_lines(&doc.without(&keep).0), [2, 3, 5, 6, 6, 6]);
    let d = (0..doc.node_count() as u32).filter(|&i| doc.kind_of(i) == NodeKind::Element).nth(3).unwrap();
    assert_eq!(element_lines(&doc.subtree(d, "")), [6, 6, 6]);
}

#[test]
fn a_document_read_without_lines_is_no_larger() {
    let plain = parse(LINED);
    assert_eq!(element_lines(&plain), [0; 6]);
    let lined = parse_document(LINED.as_bytes(), &ParseOptions { element_lines: true, ..ParseOptions::default() }).unwrap();
    assert_eq!(lined.bytes() - plain.bytes(), 6 * 8);
}
