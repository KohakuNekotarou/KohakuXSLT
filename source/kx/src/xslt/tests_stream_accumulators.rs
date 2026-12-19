//! Accumulators on a document read as a stream (tree::stream): the values the stream gives each node, as the same
//! accumulators give on the tree the whole document parses to, and the values a cut's nodes keep.

use std::sync::Arc;

use super::accumulators::{end_stream, stream_applicable};
use super::eval::{Ctx, Transformer};
use super::functions::XsltState;
use super::test_helpers::XSL;
use super::{CompileOptions, compile};
use crate::tree::stream::{StreamCursor, StreamStep};
use crate::tree::{NodeKind, NodeRef, parse_document};
use crate::xdm::item::{Sequence, string_value};
use crate::xml::{ParseOptions, XmlPull};
use crate::xpath::DynamicContext;

/// Nodes in document order: the document node, doc, sec 1, item 1, item 2, sec 2, item 3, and a text in item 3.
const DOC: &str = "<doc id='d'><sec><item/><item/></sec><sec><item>t</item></sec></doc>";

/// c counts the items; e adds 10 at the end of a sec and 1 at each item.
const DECLARATIONS: &str = "<xsl:accumulator name='c' initial-value='0' streamable='yes'><xsl:accumulator-rule match='item' select='$value + 1'/></xsl:accumulator>\
    <xsl:accumulator name='e' initial-value='0' streamable='yes'><xsl:accumulator-rule match='sec' phase='end' select='$value + 10'/><xsl:accumulator-rule match='item' select='$value + 1'/></xsl:accumulator>";

fn transformer() -> Transformer {
    let xsl = format!("<xsl:stylesheet version='3.0' xmlns:xsl='{XSL}'>{DECLARATIONS}</xsl:stylesheet>");
    let doc = parse_document(xsl.as_bytes(), &ParseOptions { element_lines: true, ..ParseOptions::default() }).expect("parses");
    Transformer::new(compile(&doc, &CompileOptions::default()).expect("compiles"))
}

/// Runs work with a context of a transformation of the stylesheet, and the indexes of c and e.
fn with_ctx<T>(work: impl FnOnce(&Transformer, &mut Ctx<'_>, [usize; 2]) -> T) -> T {
    let t = transformer();
    let state = Arc::new(XsltState::new(t.clone()));
    let mut dc = DynamicContext::default();
    dc.extension = Some(state.clone());
    let index = |n: &str| t.stylesheet.accumulators.iter().position(|a| a.name.local == n).expect("declared");
    let both = [index("c"), index("e")];
    let mut ctx = Ctx { dc: &mut dc, frame: Vec::new(), item: None, position: 0, size: 0, mode: t.stylesheet.default_mode, rule: None, tunnel: Arc::new(Vec::new()), passing: Arc::new(Vec::new()), state, breaking: false };
    work(&t, &mut ctx, both)
}

fn shown(value: Result<Sequence, crate::core::error::XPathError>) -> String {
    match value {
        Ok(v) => v.iter().map(|i| string_value(i).unwrap_or_default()).collect::<Vec<_>>().join(" "),
        Err(e) => e.code,
    }
}

/// "name before|after" for each node with its value of the accumulator a, in the order of the events.
fn on_tree(a: usize, t: &Transformer, ctx: &mut Ctx<'_>) -> Vec<String> {
    let tree = parse_document(DOC.as_bytes(), &ParseOptions::default()).expect("parses");
    let mut out = Vec::new();
    let mut open: Vec<u32> = Vec::new();
    let count = tree.node_count() as u32;
    let label = |i: u32| if tree.kind_of(i) == NodeKind::Text { "#text".to_owned() } else { NodeRef::node(&tree, i).local_name().to_owned() };
    for i in 0..=count {
        while let Some(&top) = open.last()
            && (i == count || tree.depth_of(i) <= tree.depth_of(top))
        {
            open.pop();
            out.push(format!("{} after {}", label(top), shown(t.accumulator_value(a, &tree, top, true, ctx))));
        }
        if i < count {
            out.push(format!("{} before {}", label(i), shown(t.accumulator_value(a, &tree, i, false, ctx))));
            open.push(i);
        }
    }
    out
}

#[test]
fn a_stream_gives_the_values_the_tree_has() {
    with_ctx(|t, ctx, both| {
        let options = ParseOptions::default();
        let mut cursor = StreamCursor::new(XmlPull::from_str(DOC, &options));
        let stream = cursor.stream_number();
        stream_applicable(&ctx.state, stream, &both);
        let mut got = [Vec::new(), Vec::new()];
        while let Some(step) = cursor.next_step().expect("steps") {
            let node = cursor.spine().expect("spine");
            let serial = cursor.current_serial().expect("serial");
            t.stream_accumulators(ctx, stream, &step, serial, &node, &both).expect("advances");
            let label = if node.kind() == NodeKind::Text { "#text".to_owned() } else { node.local_name().to_owned() };
            for (k, &a) in both.iter().enumerate() {
                let start = !matches!(step, StreamStep::EndElement | StreamStep::EndDocument);
                if start {
                    got[k].push(format!("{label} before {}", shown(t.accumulator_value(a, &node.doc, node.index, false, ctx))));
                    // Not known until the node's end; for a leaf, the end came with the step.
                    let after = shown(t.accumulator_value(a, &node.doc, node.index, true, ctx));
                    if matches!(step, StreamStep::StartDocument | StreamStep::StartElement) {
                        assert_eq!(after, "KXNI0001");
                    }
                }
                if !matches!(step, StreamStep::StartDocument | StreamStep::StartElement) {
                    got[k].push(format!("{label} after {}", shown(t.accumulator_value(a, &node.doc, node.index, true, ctx))));
                }
            }
        }
        for (k, &a) in both.iter().enumerate() {
            assert_eq!(got[k], on_tree(a, t, ctx), "accumulator {k}");
        }
        assert_eq!(got[1].iter().filter(|l| l.starts_with("sec after")).cloned().collect::<Vec<_>>(), ["sec after 12", "sec after 23"]);
        end_stream(&ctx.state, stream);
    });
}

#[test]
fn a_node_the_stream_has_gone_past_has_no_value() {
    with_ctx(|t, ctx, both| {
        let options = ParseOptions::default();
        let mut cursor = StreamCursor::new(XmlPull::from_str(DOC, &options));
        let stream = cursor.stream_number();
        stream_applicable(&ctx.state, stream, &both);
        let mut first_item: Option<NodeRef> = None;
        while let Some(step) = cursor.next_step().expect("steps") {
            let node = cursor.spine().expect("spine");
            t.stream_accumulators(ctx, stream, &step, cursor.current_serial().unwrap(), &node, &both).expect("advances");
            if step == StreamStep::StartElement && node.local_name() == "item" {
                match &first_item {
                    None => first_item = Some(node.clone()),
                    Some(old) => {
                        assert_eq!(shown(t.accumulator_value(both[0], &old.doc, old.index, false, ctx)), "KXNI0001");
                        // The open ancestors still have theirs.
                        let parent = node.parent().unwrap();
                        assert_eq!(shown(t.accumulator_value(both[0], &parent.doc, parent.index, false, ctx)), "0");
                        return;
                    }
                }
            }
        }
        panic!("no second item");
    });
}

#[test]
fn a_cut_keeps_the_values_of_the_nodes_it_copies() {
    for snapshot in [false, true] {
        with_ctx(|t, ctx, both| {
            let options = ParseOptions::default();
            let mut cursor = StreamCursor::new(XmlPull::from_str(DOC, &options));
            let stream = cursor.stream_number();
            stream_applicable(&ctx.state, stream, &both);
            let mut cuts = 0;
            let mut at_end = String::new();
            while let Some(step) = cursor.next_step().expect("steps") {
                let node = cursor.spine().expect("spine");
                t.stream_accumulators(ctx, stream, &step, cursor.current_serial().unwrap(), &node, &both).expect("advances");
                if step == StreamStep::EndDocument {
                    at_end = shown(t.accumulator_value(both[1], &node.doc, node.index, true, ctx));
                }
                let wanted = step == StreamStep::StartElement && node.local_name() == "sec" || step == StreamStep::Text;
                if !wanted {
                    continue;
                }
                let (cut, at) = cursor.cut(snapshot).expect("cuts");
                t.stream_cut_accumulators(ctx, stream, &step, &cut.doc, at, &both).expect("cut values");
                cuts += 1;
                let value = |ctx: &mut Ctx<'_>, a: usize, i: u32, after: bool| shown(t.accumulator_value(a, &cut.doc, i, after, ctx));
                let doc = &cut.doc;
                let items: Vec<u32> = (0..doc.node_count() as u32).filter(|&i| NodeRef::node(doc, i).local_name() == "item").collect();
                let befores: Vec<String> = items.iter().map(|&i| value(ctx, both[1], i, false)).collect();
                let afters: Vec<String> = items.iter().map(|&i| value(ctx, both[1], i, true)).collect();
                match (cuts, step) {
                    (1, StreamStep::StartElement) => {
                        assert_eq!((befores, afters), (vec!["1".to_owned(), "2".to_owned()], vec!["1".to_owned(), "2".to_owned()]));
                        assert_eq!(value(ctx, both[1], at, true), "12");
                        assert_eq!(value(ctx, both[0], at, true), "2");
                    }
                    (2, StreamStep::StartElement) => {
                        assert_eq!((befores, afters), (vec!["13".to_owned()], vec!["13".to_owned()]));
                        assert_eq!(value(ctx, both[1], at, false), "12");
                        assert_eq!(value(ctx, both[1], at, true), "23");
                    }
                    _ => panic!("the text is inside the second sec's cut"),
                }
                if snapshot {
                    // The ancestors: the value before them, and none after.
                    assert_eq!(value(ctx, both[0], 0, false), "0");
                    assert_eq!(value(ctx, both[0], 0, true), "KXNI0001");
                }
            }
            assert_eq!(cuts, 2);
            // The stream went on past the cuts with their events applied.
            assert_eq!(at_end, "23");
        });
    }
}

#[test]
fn a_leaf_cut_has_both_values() {
    with_ctx(|t, ctx, both| {
        let options = ParseOptions::default();
        let mut cursor = StreamCursor::new(XmlPull::from_str(DOC, &options));
        let stream = cursor.stream_number();
        stream_applicable(&ctx.state, stream, &both);
        while let Some(step) = cursor.next_step().expect("steps") {
            let node = cursor.spine().expect("spine");
            t.stream_accumulators(ctx, stream, &step, cursor.current_serial().unwrap(), &node, &both).expect("advances");
            if step == StreamStep::Text {
                let (cut, at) = cursor.cut(false).expect("cuts");
                t.stream_cut_accumulators(ctx, stream, &step, &cut.doc, at, &both).expect("cut values");
                assert_eq!(shown(t.accumulator_value(both[1], &cut.doc, at, false, ctx)), "13");
                assert_eq!(shown(t.accumulator_value(both[1], &cut.doc, at, true, ctx)), "13");
                return;
            }
        }
        panic!("no text");
    });
}
