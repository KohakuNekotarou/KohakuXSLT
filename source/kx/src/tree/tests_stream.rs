//! A stream's steps, spines and cuts against the tree the whole document parses to.

use std::sync::Arc;

use super::document::{Document, NodeKind, NodeRef, compare_order, in_scope_bindings};
use super::stream::{Children, Projector, StreamCursor, StreamStep};
use super::{Axis, iterate_axis, parse_document};
use crate::xml::{ParseOptions, XmlPull};

const DOC: &str = r#"<?xml version="1.0"?>
<!DOCTYPE r [<!ELEMENT list (item*)> <!ELEMENT item ANY> <!ATTLIST item id ID #IMPLIED>]>
<?first pi?>
<r xmlns="urn:d" xmlns:p="urn:p" a="1" xml:base="sub/">
  <!-- c -->
  <list>
    <item id="i1" p:x="y">one <b>two</b> three</item>
    <item id="i2" xmlns:q="urn:q"><q:deep xmlns="">four<e/></q:deep></item>
  </list>
  tail &amp; more<?pi data?>
</r>"#;

fn options() -> ParseOptions {
    ParseOptions { base_uri: "file:///base/doc.xml".to_owned(), element_lines: true, ..ParseOptions::default() }
}

fn whole() -> Arc<Document> {
    parse_document(DOC.as_bytes(), &options()).expect("parses")
}

/// A line for a tree node and what is under it: kind, name, text, attributes, in-scope namespaces; one per node.
fn dump(n: &NodeRef) -> Vec<String> {
    let doc = &n.doc;
    let depth = doc.depth_of(n.index);
    let end = (n.index + 1..doc.node_count() as u32).find(|&i| doc.depth_of(i) <= depth).unwrap_or(doc.node_count() as u32);
    (n.index..end)
        .map(|i| {
            let node = NodeRef::node(doc, i);
            let mut line = format!("{}:{:?} {{{}}}{}", doc.depth_of(i) - depth, node.kind(), node.namespace_uri(), node.local_name());
            match node.kind() {
                NodeKind::Element => {
                    for a in iterate_axis(&node, Axis::Attribute) {
                        line += &format!(" @{{{}}}{}={}", a.namespace_uri(), a.local_name(), a.string_value());
                    }
                    let mut ns: Vec<String> =
                        in_scope_bindings(doc, i).iter().map(|b| format!("{}={}", doc.names().prefix(b.prefix), doc.names().uri_text(b.uri))).collect();
                    ns.sort();
                    line += &format!(" ns[{}] line {}", ns.join(","), doc.line_of(i));
                }
                NodeKind::Document => {}
                _ => line += &format!(" {:?}", node.string_value()),
            }
            line
        })
        .collect()
}

fn names_up(n: &NodeRef) -> Vec<String> {
    iterate_axis(n, Axis::AncestorOrSelf).map(|a| a.local_name().to_owned()).collect()
}

#[test]
fn every_tree_node_is_a_step_with_its_index_as_serial() {
    let tree = whole();
    let options = options();
    for chunk in [1, 3, 64 * 1024] {
        let pull = XmlPull::reading(Box::new(DOC.as_bytes()), &options, 7, 16, chunk).expect("reads");
        let mut cursor = StreamCursor::new(pull);
        let mut seen = Vec::new();
        let mut kinds = Vec::new();
        while let Some(step) = cursor.next_step().expect("steps") {
            let serial = cursor.current_serial().expect("a current node");
            if !matches!(step, StreamStep::EndElement | StreamStep::EndDocument) {
                seen.push(serial);
            }
            let spine = cursor.spine().expect("spine");
            let full = NodeRef::node(&tree, serial as u32);
            assert_eq!(dump(&spine)[0], dump(&full)[0], "the current node at {step:?} {serial}");
            assert_eq!(names_up(&spine), names_up(&full));
            kinds.push(step);
        }
        assert_eq!(seen, (0..tree.node_count() as u64).collect::<Vec<_>>(), "chunk {chunk}");
        assert_eq!(kinds.first(), Some(&StreamStep::StartDocument));
        assert_eq!(kinds.last(), Some(&StreamStep::EndDocument));
        assert!(cursor.next_step().unwrap().is_none());
    }
}

#[test]
fn spines_made_at_different_times_hold_the_same_nodes() {
    let tree = whole();
    let options = options();
    let mut cursor = StreamCursor::new(XmlPull::from_str(DOC, &options));
    let mut spines: Vec<NodeRef> = Vec::new();
    while cursor.next_step().unwrap().is_some() {
        spines.push(cursor.spine().unwrap());
    }
    // The root element in every spine that holds it is the same node: identity, order, generate-id.
    let roots: Vec<NodeRef> = spines.iter().filter_map(|s| iterate_axis(s, Axis::AncestorOrSelf).find(|a| a.local_name() == "r")).collect();
    assert!(roots.len() > 10);
    for r in &roots {
        assert!(*r == roots[0]);
        assert_eq!(compare_order(r, &roots[0]), std::cmp::Ordering::Equal);
        let a: Vec<NodeRef> = iterate_axis(r, Axis::Attribute).collect();
        let b: Vec<NodeRef> = iterate_axis(&roots[0], Axis::Attribute).collect();
        assert_eq!(a, b);
    }
    // Document order across spines is the whole tree's order.
    for x in &spines {
        for y in &spines {
            let (i, j) = (x.doc.stream_serial(x.index).unwrap(), y.doc.stream_serial(y.index).unwrap());
            assert_eq!(compare_order(x, y), i.cmp(&j));
            assert_eq!(*x == *y, i == j);
        }
    }
    // Different streams of the same text are different documents.
    let mut other = StreamCursor::new(XmlPull::from_str(DOC, &options));
    other.next_step().unwrap();
    let root = other.spine().unwrap();
    assert!(root != *iterate_axis(&spines[3], Axis::AncestorOrSelf).last().as_ref().unwrap());
    // One step for each node, one more for each element's end and one for the document's end.
    let elements = (0..tree.node_count() as u32).filter(|&i| tree.kind_of(i) == NodeKind::Element).count();
    assert_eq!(spines.len(), tree.node_count() + elements + 1);
}

#[test]
fn a_node_the_stream_has_gone_past_is_an_error() {
    let options = options();
    let mut cursor = StreamCursor::new(XmlPull::from_str(DOC, &options));
    let mut first_item = None;
    while let Some(step) = cursor.next_step().unwrap() {
        let spine = cursor.spine().unwrap();
        if step == StreamStep::StartElement && spine.local_name() == "item" {
            match &first_item {
                None => first_item = Some(spine.clone()),
                Some(old) => {
                    // The parent is still open; the first item is not.
                    assert!(cursor.holds(&spine.parent().unwrap()));
                    assert!(!cursor.holds(old));
                    assert_eq!(cursor.check(old).unwrap_err().code, "KXNI0001");
                    return;
                }
            }
            assert!(cursor.holds(&spine));
        }
    }
    panic!("no second item");
}

#[test]
fn cuts_are_the_subtrees_of_the_whole_tree() {
    let tree = whole();
    let options = options();
    for snapshot in [false, true] {
        let mut cursor = StreamCursor::new(XmlPull::from_str(DOC, &options));
        let mut cuts = 0;
        while let Some(step) = cursor.next_step().unwrap() {
            let spine = cursor.spine().unwrap();
            let wanted = matches!(step, StreamStep::StartElement) && matches!(spine.local_name(), "item" | "deep")
                || matches!(step, StreamStep::Text | StreamStep::Comment | StreamStep::ProcessingInstruction);
            if !wanted {
                continue;
            }
            let serial = cursor.current_serial().unwrap();
            let full = NodeRef::node(&tree, serial as u32);
            let (cut, at) = cursor.cut(snapshot).unwrap();
            let copy = NodeRef::node(&cut.doc, at);
            cuts += 1;
            // The node and what is under it, with its in-scope namespaces, as in the whole tree.
            assert_eq!(dump(&copy), dump(&full), "{snapshot} {serial}");
            // Each node of the cut names the node of the stream it copies.
            for (i, s) in cut.serials().iter().enumerate() {
                let c = NodeRef::node(&cut.doc, i as u32);
                let f = NodeRef::node(&tree, *s as u32);
                assert_eq!(dump(&c)[0].split(" ns[").next(), dump(&f)[0].split(" ns[").next());
            }
            // A cut stands in for the streamed nodes: its node is the spine's node, in identity and document order,
            // and the cut is no spine.
            assert_eq!(cut.doc.stream_serial(at), Some(serial));
            assert!(copy == spine, "{snapshot} {serial}");
            assert_eq!(crate::tree::compare_order(&copy, &spine), std::cmp::Ordering::Equal);
            assert!(!cut.doc.is_spine() && spine.doc.is_spine());
            if snapshot {
                // The ancestors, each with no other child.
                assert_eq!(names_up(&copy), names_up(&full));
                for a in iterate_axis(&copy, Axis::Ancestor) {
                    assert!(iterate_axis(&a, Axis::Child).count() <= 1);
                }
                assert_eq!(cut.doc.kind_of(0), NodeKind::Document);
            } else {
                assert!(copy.parent().is_none());
                assert_eq!(at, 0);
            }
            if step == StreamStep::StartElement {
                // The cursor is at the element's end.
                assert_eq!(cursor.last_step(), Some(&StreamStep::EndElement));
                assert_eq!(cursor.current_serial(), Some(serial));
            }
        }
        // item i1, b's "two" is inside: cut with i1; the second item, and the leaves outside them.
        assert!(cuts >= 6, "{cuts}");
    }
}

#[test]
fn cuts_one_after_another_of_other_shapes_are_whole() {
    // Each cut starts from what the one before left (its buffers, room for its size), and the strings of the events
    // read are used again: items of ever other sizes, attributes and texts must still come out whole.
    let mut text = String::from("<r>");
    for i in 0..40 {
        let attributes: String = (0..i % 5).map(|a| format!(" a{a}=\"{}\"", "v".repeat(i * a))).collect();
        let children: String = (0..(i * 7) % 4).map(|c| format!("<c n=\"{c}\">{}</c>t{c}", "x".repeat(i + c))).collect();
        text.push_str(&format!("<item{attributes}>{}{children}</item>\n", "y".repeat(40 - i)));
    }
    text.push_str("</r>");
    let options = ParseOptions::default();
    let tree = parse_document(text.as_bytes(), &options).expect("parses");
    for snapshot in [false, true] {
        let mut cursor = StreamCursor::new(XmlPull::from_str(&text, &options));
        let mut cuts = 0;
        while let Some(step) = cursor.next_step().unwrap() {
            if step != StreamStep::StartElement || cursor.local_name() != Some("item") {
                continue;
            }
            let serial = cursor.current_serial().unwrap();
            let (cut, at) = cursor.cut(snapshot).unwrap();
            assert_eq!(dump(&NodeRef::node(&cut.doc, at)), dump(&NodeRef::node(&tree, serial as u32)), "{snapshot} {serial}");
            cuts += 1;
        }
        assert_eq!(cuts, 40);
    }
}

#[test]
fn spines_let_go_lend_their_buffers_and_spines_kept_stay_whole() {
    // A spine nothing holds at the next step, or given back, lends its buffers to the next spines; one still held is
    // left as it is. Each spine, whether kept to the end, given back or let go, has its ancestors and attributes.
    let mut text = String::from("<r a=\"1\">");
    for i in 0..30 {
        let attributes: String = (0..i % 4).map(|a| format!(" b{a}=\"{}\"", "w".repeat(i + a))).collect();
        text.push_str(&format!("<item{attributes}><c>{}</c><d e=\"{i}\"/>t{i}</item>", "z".repeat(i)));
    }
    text.push_str("</r>");
    let options = ParseOptions::default();
    let tree = parse_document(text.as_bytes(), &options).expect("parses");
    let ancestors_of = |n: &NodeRef| -> Vec<Vec<String>> {
        let mut out = Vec::new();
        let mut at = Some(n.clone());
        while let Some(node) = at {
            out.push(dump(&node).into_iter().take(1).collect());
            at = node.parent();
        }
        out
    };
    let mut cursor = StreamCursor::new(XmlPull::from_str(&text, &options));
    let mut kept = Vec::new();
    let mut steps = 0;
    while let Some(step) = cursor.next_step().unwrap() {
        if step == StreamStep::EndElement || step == StreamStep::EndDocument {
            continue;
        }
        let spine = cursor.spine().unwrap();
        let serial = cursor.current_serial().unwrap();
        let expected = ancestors_of(&NodeRef::node(&tree, serial as u32));
        assert_eq!(ancestors_of(&spine), expected, "{serial}");
        match steps % 3 {
            0 => kept.push((spine, expected)),
            1 => cursor.recycle(spine),
            _ => drop(spine),
        }
        steps += 1;
    }
    assert!(steps > 100);
    for (spine, expected) in &kept {
        assert_eq!(&ancestors_of(spine), expected);
    }
}

#[test]
fn a_parentless_copy_keeps_the_base_uri_its_parent_gave() {
    let options = options();
    let mut cursor = StreamCursor::new(XmlPull::from_str(DOC, &options));
    while let Some(step) = cursor.next_step().unwrap() {
        if step == StreamStep::StartElement && cursor.spine().unwrap().local_name() == "list" {
            let (cut, _) = cursor.cut(false).unwrap();
            assert_eq!(cut.doc.base_uri(), "file:///base/sub/");
            return;
        }
    }
    panic!("no list");
}

#[test]
fn the_whole_document_can_be_cut() {
    let tree = whole();
    let options = options();
    let mut cursor = StreamCursor::new(XmlPull::from_str(DOC, &options));
    assert_eq!(cursor.next_step().unwrap(), Some(StreamStep::StartDocument));
    let (cut, at) = cursor.cut(false).unwrap();
    assert_eq!(at, 0);
    assert_eq!(dump(&NodeRef::root(&cut.doc)), dump(&NodeRef::root(&tree)));
    assert_eq!(cut.serials(), (0..tree.node_count() as u64).collect::<Vec<_>>());
    assert_eq!(cursor.last_step(), Some(&StreamStep::EndDocument));
    assert!(cursor.next_step().unwrap().is_none());
}

#[test]
fn a_deep_document_streams_without_recursion() {
    let depth = 100_000;
    let text = format!("{}x{}", "<a>".repeat(depth), "</a>".repeat(depth));
    let options = ParseOptions::default();
    let mut cursor = StreamCursor::new(XmlPull::from_str(&text, &options));
    let mut max = 0;
    let mut steps = 0;
    while let Some(step) = cursor.next_step().unwrap() {
        max = max.max(cursor.depth());
        steps += 1;
        if step == StreamStep::Text {
            let spine = cursor.spine().unwrap();
            assert_eq!(iterate_axis(&spine, Axis::Ancestor).count(), depth + 1);
        }
    }
    assert_eq!(max, depth);
    assert_eq!(steps, 2 * depth + 3);
}

#[test]
fn a_node_has_the_same_key_in_every_spine() {
    use crate::xpath::expr_path::node_key;
    let options = options();
    let mut cursor = StreamCursor::new(XmlPull::from_str(DOC, &options));
    let mut keys: Vec<Vec<(u64, u64, i64)>> = Vec::new();
    while cursor.next_step().unwrap().is_some() {
        let spine = cursor.spine().unwrap();
        // The root element's own key, its attributes' and its namespace nodes'.
        let Some(r) = iterate_axis(&spine, Axis::AncestorOrSelf).find(|a| a.local_name() == "r") else {
            continue;
        };
        let mut k = vec![node_key(&r)];
        k.extend(iterate_axis(&r, Axis::Attribute).map(|a| node_key(&a)));
        let mut ns: Vec<(String, (u64, u64, i64))> = iterate_axis(&r, Axis::Namespace).map(|n| (n.local_name().to_owned(), node_key(&n))).collect();
        ns.sort();
        k.extend(ns.into_iter().map(|(_, key)| key));
        keys.push(k);
    }
    assert!(keys.len() > 10);
    assert!(keys.iter().all(|k| *k == keys[0]));
    let mut distinct = keys[0].clone();
    distinct.sort();
    distinct.dedup();
    assert_eq!(distinct.len(), keys[0].len(), "{:?}", keys[0]);
}

#[test]
fn trees_of_one_stream_share_their_names_and_a_stream_of_ever_new_names_still_reads_right() {
    let options = options();
    let doc = "<r><a x='1'/><a x='2'/><a x='3'/></r>";
    let mut cursor = StreamCursor::new(XmlPull::from_str(doc, &options));
    let mut tables = Vec::new();
    while let Some(step) = cursor.next_step().unwrap() {
        if step == StreamStep::StartElement && cursor.local_name() == Some("a") {
            let (cut, _) = cursor.cut(false).unwrap();
            tables.push(cut.doc.clone());
        }
    }
    assert_eq!(tables.len(), 3);
    // The first cut enters a and x; the next ones find them and share its table.
    assert!(Arc::ptr_eq(&tables[1].names, &tables[2].names));
    // Thousands of names, past what the cursor keeps: each cut still names its element and attribute.
    let mut many = String::from("<r>");
    for i in 0..3000 {
        many.push_str(&format!("<e{i} a{i}='{i}'/>"));
    }
    many.push_str("</r>");
    let mut cursor = StreamCursor::new(XmlPull::from_str(&many, &options));
    let mut seen = 0;
    while let Some(step) = cursor.next_step().unwrap() {
        if step == StreamStep::StartElement && cursor.depth() == 2 {
            let (cut, at) = cursor.cut(seen % 2 == 0).unwrap();
            let e = NodeRef::node(&cut.doc, at);
            assert_eq!(e.local_name(), format!("e{seen}"));
            let a = iterate_axis(&e, Axis::Attribute).next().unwrap();
            assert_eq!(a.local_name(), format!("a{seen}"));
            assert!(cut.doc.names.bytes() <= 64 * 1024, "{}", cut.doc.names.bytes());
            seen += 1;
        }
    }
    assert_eq!(seen, 3000);
}

/// Whether a node of a whole tree has children, as StreamCursor::children says it.
fn children_in(n: &NodeRef) -> Children {
    let mut seen = Children::None;
    for c in iterate_axis(n, Axis::Child) {
        let white = c.kind() == NodeKind::Text && c.string_value().bytes().all(|b| matches!(b, b' ' | b'\t' | b'\r' | b'\n'));
        seen = seen.max(if white { Children::Whitespace } else { Children::Some });
    }
    seen
}

const LOOKS: &[&str] = &[
    "<a/>",
    "<a></a>",
    "<a> </a>",
    "<a>\n\t \r\n</a>",
    "<a> <!--c--> </a>",
    "<a> <?p d?></a>",
    "<a> x </a>",
    "<a>   <b/>  </a>",
    "<a><![CDATA[ ]]></a>",
    "<a><![CDATA[ ]]>  <![CDATA[x]]></a>",
    "<a><![CDATA[]]></a>",
    "<!DOCTYPE a [<!ENTITY s \" \"><!ENTITY e \"\">]><a>&s;&s; </a>",
    "<!DOCTYPE a [<!ENTITY e \"\">]><a>&e;</a>",
    "<!DOCTYPE a [<!ENTITY t \"<b/>\">]><a> &t; </a>",
    "<!DOCTYPE r [<!ELEMENT r (x*)><!ELEMENT x EMPTY>]><r> <x/> \n <x/></r>",
    "<!DOCTYPE r [<!ELEMENT r (x*)>]><r>   \n  </r>",
    "<?top?><a><b><c/></b><b> </b><b>t</b></a><!--after-->",
];

#[test]
fn a_cursor_that_looks_ahead_says_which_nodes_have_children() {
    let mut texts: Vec<String> = LOOKS.iter().map(|t| (*t).to_owned()).collect();
    texts.push(DOC.to_owned());
    // A long run of white space, and one with a letter at its end: read in small chunks, as many events.
    texts.push(format!("<a><b>{}</b><b>{}x</b></a>", " ".repeat(5000), "\n".repeat(5000)));
    let options = options();
    for text in &texts {
        let tree = parse_document(text.as_bytes(), &options).expect("parses");
        for chunk in [1, 3, 64 * 1024] {
            for ask_at_start in [true, false] {
                let pull = XmlPull::reading(Box::new(std::io::Cursor::new(text.clone().into_bytes())), &options, 7, 16, chunk).expect("reads");
                let mut cursor = StreamCursor::new(pull);
                cursor.look_ahead();
                while let Some(step) = cursor.next_step().expect("steps") {
                    let serial = cursor.current_serial().expect("a current node");
                    let full = NodeRef::node(&tree, serial as u32);
                    let asked = matches!(step, StreamStep::StartElement | StreamStep::StartDocument) == ask_at_start;
                    if asked || matches!(step, StreamStep::EndElement | StreamStep::EndDocument) {
                        assert_eq!(cursor.children().unwrap(), children_in(&full), "{text:?} chunk {chunk} {step:?} {serial}");
                        // Asked again at the same step, the same.
                        assert_eq!(cursor.children().unwrap(), children_in(&full));
                    }
                    let spine = cursor.spine().expect("spine");
                    assert_eq!(dump(&spine)[0], dump(&full)[0], "{text:?} {step:?} {serial}");
                }
            }
        }
    }
}

#[test]
fn reading_ahead_moves_no_serial_line_or_cut() {
    // The same steps, spines and cuts with and without looking ahead, the look taken at every start.
    let options = options();
    let mut texts: Vec<String> = LOOKS.iter().map(|t| (*t).to_owned()).collect();
    texts.push(DOC.to_owned());
    for text in &texts {
        for snapshot in [false, true] {
            let run = |looking: bool| {
                let mut cursor = StreamCursor::new(XmlPull::from_str(text, &options));
                if looking {
                    cursor.look_ahead();
                }
                let mut out = Vec::new();
                let mut cut_next = false;
                while let Some(step) = cursor.next_step().unwrap() {
                    if looking && matches!(step, StreamStep::StartElement | StreamStep::StartDocument) {
                        cursor.children().unwrap();
                    }
                    out.push(format!("{step:?} {:?}", cursor.current_serial()));
                    out.extend(dump(&cursor.spine().unwrap()));
                    // Every other element is cut after the look.
                    if step == StreamStep::StartElement {
                        cut_next = !cut_next;
                        if cut_next {
                            let (cut, at) = cursor.cut(snapshot).unwrap();
                            out.extend(dump(&NodeRef::node(&cut.doc, at)));
                            out.push(format!("{:?}", cut.serials()));
                        }
                    }
                }
                out
            };
            assert_eq!(run(true), run(false), "{text:?} {snapshot}");
        }
    }
}

#[test]
fn a_cursor_that_does_not_look_ahead_says_so_and_reads_nothing_more() {
    let options = options();
    let mut cursor = StreamCursor::new(XmlPull::from_str("<a> <b/></a>", &options));
    cursor.next_step().unwrap();
    cursor.next_step().unwrap();
    let error = cursor.children().unwrap_err();
    assert_eq!(error.code, "KXNI0001");
}

#[test]
fn an_error_read_ahead_is_the_look_s_error() {
    // Ill-formed after a start tag: the look meets it, one step early.
    let options = options();
    let mut cursor = StreamCursor::new(XmlPull::from_str("<a><b>  </c></a>", &options));
    cursor.look_ahead();
    cursor.next_step().unwrap();
    cursor.next_step().unwrap();
    assert_eq!(cursor.children().unwrap(), Children::Some);
    cursor.next_step().unwrap();
    assert!(cursor.children().is_err());
}

#[test]
fn a_cut_stripped_and_a_spine_meeting_it_keep_the_streamed_nodes() {
    let options = options();
    let mut cursor = StreamCursor::new(XmlPull::from_str("<r><a> <b>x</b> </a></r>", &options));
    while cursor.next_step().unwrap() != Some(StreamStep::StartElement) || cursor.local_name() != Some("a") {}
    let spine = cursor.spine().unwrap();
    let (cut, at) = cursor.cut(true).unwrap();
    // Without the white space: the nodes kept are the same streamed nodes, still a cut.
    let keep: Vec<bool> = (0..cut.doc.node_count() as u32).map(|i| cut.doc.kind_of(i) != NodeKind::Text || cut.doc.text_of(i) != " ").collect();
    let (stripped, place) = cut.doc.without(&keep);
    let stripped = Arc::new(stripped);
    assert_eq!(stripped.node_count(), cut.doc.node_count() - 2);
    for i in 0..cut.doc.node_count() as u32 {
        if place[i as usize] != Document::NONE {
            assert_eq!(stripped.stream_serial(place[i as usize]), cut.doc.stream_serial(i));
        }
    }
    let a = NodeRef::node(&stripped, place[at as usize]);
    assert!(a == spine && !stripped.is_spine());
    // A spine's copy and a cut's of one node, in either order, come out once: as the cut's, which has the children.
    for items in [vec![a.clone(), spine.clone()], vec![spine.clone(), a.clone()]] {
        let out = crate::xpath::expr_path::into_document_order(items.into_iter().map(crate::xdm::item::Item::Node).collect());
        assert_eq!(out.len(), 1);
        assert!(matches!(&out[0], crate::xdm::item::Item::Node(n) if Arc::ptr_eq(&n.doc, &stripped)));
    }
    // Ordered against the spine's ancestor and the cut's descendants.
    let r = NodeRef::node(&spine.doc, 1);
    let b = iterate_axis(&a, Axis::Child).next().unwrap();
    assert_eq!(compare_order(&r, &a), std::cmp::Ordering::Less);
    assert_eq!(compare_order(&spine, &b), std::cmp::Ordering::Less);
    assert_eq!(compare_order(&b, &spine), std::cmp::Ordering::Greater);
}

#[test]
fn two_cuts_hold_the_same_root_but_are_kept_apart() {
    use crate::xpath::expr_path::{node_key, tree_node_key};
    let options = options();
    let mut cursor = StreamCursor::new(XmlPull::from_str("<r><e><f/></e><e><f/><f/></e></r>", &options));
    let mut roots = Vec::new();
    cursor.next_step().unwrap();
    let spine_root = NodeRef::root(&cursor.spine().unwrap().doc);
    while let Some(step) = cursor.next_step().unwrap() {
        if step == StreamStep::StartElement && cursor.local_name() == Some("e") {
            roots.push(NodeRef::root(&cursor.cut(true).unwrap().0.doc));
        }
    }
    // The same node: the stream's document node.
    assert!(roots[0] == roots[1] && roots[0] == spine_root);
    assert_eq!(node_key(&roots[0]), node_key(&roots[1]));
    // What is made of one cut's tree (a key's index, a selection) is not the other's, nor a spine's.
    assert_ne!(tree_node_key(&roots[0]), tree_node_key(&roots[1]));
    assert_ne!(tree_node_key(&roots[0]), tree_node_key(&spine_root));
    assert_eq!(tree_node_key(&spine_root), node_key(&spine_root));
}

#[test]
fn a_projection_s_nodes_stand_in_for_the_streamed_nodes() {
    let tree = whole();
    let options = options();
    // Kept three ways: the first item by keep, r's first text by keep_leaf (as the first text() is kept), deep by
    // cut_kept.
    let mut cursor = StreamCursor::new(XmlPull::from_str(DOC, &options));
    cursor.next_step().unwrap();
    let mut projector = Projector::new(&cursor);
    let (mut first_item, mut kept_text) = (true, false);
    while let Some(step) = cursor.next_step().unwrap() {
        let name = cursor.local_name().map(str::to_owned);
        match (step, name.as_deref()) {
            (StreamStep::StartElement, Some("item")) if first_item => {
                first_item = false;
                projector.keep(&mut cursor).unwrap();
            }
            (StreamStep::StartElement, Some("deep")) => {
                cursor.cut_kept(&mut projector).unwrap();
            }
            (StreamStep::Text, _) if !kept_text && cursor.spine().unwrap().parent().is_some_and(|p| p.local_name() == "r") => {
                kept_text = true;
                projector.keep_leaf(&cursor).unwrap();
            }
            _ => {}
        }
        if matches!(cursor.last_step(), Some(StreamStep::EndElement)) {
            projector.ended(&cursor);
        }
    }
    let projection = Arc::new(projector.finish(&mut cursor));
    let serials = projection.streamed.as_ref().unwrap().serials.clone();
    assert_eq!(serials.len(), projection.node_count());
    for (i, s) in serials.iter().enumerate() {
        let p = NodeRef::node(&projection, i as u32);
        let f = NodeRef::node(&tree, *s as u32);
        assert_eq!(dump(&p)[0].split(" ns[").next(), dump(&f)[0].split(" ns[").next(), "{i}");
    }
    assert!(!projection.is_spine());
}
