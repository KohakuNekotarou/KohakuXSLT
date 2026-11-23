//! The types' and items' tests (ported from the C++ test_xdm_item, expectations unchanged).

use std::sync::Arc;

use super::item::{Atomic, Item, QNameValue, atomize, effective_boolean_value, string_value};
use super::types::{Type, XS_NAMESPACE};
use crate::core::decimal::Decimal;
use crate::core::integer::Integer;
use crate::tree::{Axis, Document, NodeRef, iterate_axis, parse_document};
use crate::xml::ParseOptions;

fn doc(xml: &str) -> Arc<Document> {
    parse_document(xml.as_bytes(), &ParseOptions::default()).unwrap()
}

fn dec(lexical: &str) -> Decimal {
    Decimal::parse(lexical).unwrap()
}

fn qname(prefix: &str, uri: &str, local: &str) -> QNameValue {
    QNameValue { prefix: prefix.into(), uri: uri.into(), local: local.into() }
}

fn atomic(item: &Item) -> &Atomic {
    match item {
        Item::Atomic(a) => a,
        other => panic!("not an atomic value: {other:?}"),
    }
}

fn ebv(items: Vec<Item>) -> Result<bool, String> {
    effective_boolean_value(&items).map_err(|e| e.code)
}

#[test]
fn xdm_type_hierarchy() {
    assert!(Type::Byte.is_subtype_of(Type::Integer));
    assert!(Type::Integer.is_subtype_of(Type::Decimal));
    assert!(!Type::Decimal.is_subtype_of(Type::Integer));
    assert!(Type::UnsignedByte.is_subtype_of(Type::NonNegativeInteger));
    assert!(!Type::UnsignedByte.is_subtype_of(Type::Long));
    assert!(Type::NegativeInteger.is_subtype_of(Type::NonPositiveInteger));
    assert!(Type::Byte.is_subtype_of(Type::AnyAtomic));
    assert!(Type::Integer.is_subtype_of(Type::Integer));
    assert_eq!(Type::Short.primitive(), Type::Decimal);
    assert_eq!(Type::NcName.primitive(), Type::String);
    assert_eq!(Type::UntypedAtomic.primitive(), Type::UntypedAtomic);
    assert_eq!(Type::Id.base(), Type::NcName);
    assert!(Type::Id.is_subtype_of(Type::NcName));
    assert!(!Type::String.is_subtype_of(Type::UntypedAtomic));
    assert!(!Type::Float.is_subtype_of(Type::Double));
    assert!(Type::Float.is_numeric());
    assert!(Type::UnsignedInt.is_numeric());
    assert!(!Type::Boolean.is_numeric());
    assert!(!Type::UntypedAtomic.is_numeric());
    assert_eq!(Type::named("unsignedShort"), Some(Type::UnsignedShort));
    assert_eq!(Type::named("int64"), None);
    assert_eq!(Type::named(""), None);
    assert_eq!(Type::named("String"), None);
    for each in Type::ALL {
        assert_eq!(Type::named(each.local_name()), Some(each));
    }
    assert_eq!(Type::AnyAtomic.local_name(), "anyAtomicType");
    assert_eq!(XS_NAMESPACE, "http://www.w3.org/2001/XMLSchema");
}

#[test]
fn xdm_effective_boolean_value() {
    let a = |atomic: Atomic| Item::Atomic(atomic);
    assert_eq!(ebv(vec![]), Ok(false));
    assert_eq!(ebv(vec![a(Atomic::string(""))]), Ok(false));
    assert_eq!(ebv(vec![a(Atomic::string("0"))]), Ok(true));
    assert_eq!(ebv(vec![a(Atomic::from_string("", Type::UntypedAtomic))]), Ok(false));
    assert_eq!(ebv(vec![a(Atomic::from_string("x", Type::AnyUri))]), Ok(true));
    assert_eq!(ebv(vec![a(Atomic::integer(Integer::from(0)))]), Ok(false));
    assert_eq!(ebv(vec![a(Atomic::integer(Integer::from(-1)))]), Ok(true));
    assert_eq!(ebv(vec![a(Atomic::decimal(Decimal::default()))]), Ok(false));
    assert_eq!(ebv(vec![a(Atomic::double(f64::NAN))]), Ok(false));
    assert_eq!(ebv(vec![a(Atomic::double(-0.0))]), Ok(false));
    assert_eq!(ebv(vec![a(Atomic::float(0.5))]), Ok(true));
    assert_eq!(ebv(vec![a(Atomic::boolean(true))]), Ok(true));
    assert_eq!(ebv(vec![a(Atomic::boolean(false))]), Ok(false));
    let d = doc("<a/>");
    assert_eq!(ebv(vec![Item::Node(NodeRef::root(&d)), a(Atomic::boolean(false))]), Ok(true)); // a node first: true
    assert_eq!(ebv(vec![a(Atomic::integer(Integer::from(1))), a(Atomic::integer(Integer::from(2)))]), Err("FORG0006".into()));
    assert_eq!(ebv(vec![a(Atomic::qname(qname("", "", "a")))]), Err("FORG0006".into()));
}

#[test]
fn xdm_atomize_nodes() {
    let d = doc("<a x='1'>t<!--c--><?p d?><b>u</b></a>");
    let a = NodeRef::document_element(&d);
    let mut out = Vec::new();
    atomize(&Item::Node(a.clone()), &mut out).unwrap();
    assert_eq!(out.len(), 1);
    assert_eq!(atomic(&out[0]).ty(), Type::UntypedAtomic);
    assert_eq!(atomic(&out[0]).as_str(), Some("tu"));
    let children: Vec<NodeRef> = iterate_axis(&a, Axis::Child).collect();
    assert_eq!(children.len(), 4);
    out.clear();
    for child in &children {
        atomize(&Item::Node(child.clone()), &mut out).unwrap();
    }
    assert_eq!(atomic(&out[0]).ty(), Type::UntypedAtomic); // text
    assert_eq!(atomic(&out[1]).ty(), Type::String); // comment
    assert_eq!(atomic(&out[1]).as_str(), Some("c"));
    assert_eq!(atomic(&out[2]).ty(), Type::String); // processing instruction
    assert_eq!(atomic(&out[2]).as_str(), Some("d"));
    assert_eq!(atomic(&out[3]).ty(), Type::UntypedAtomic); // element
    out.clear();
    let attribute = iterate_axis(&a, Axis::Attribute).next().unwrap();
    atomize(&Item::Node(attribute), &mut out).unwrap();
    assert_eq!(atomic(&out[0]).ty(), Type::UntypedAtomic);
    assert_eq!(atomic(&out[0]).as_str(), Some("1"));
    out.clear();
    atomize(&Item::Node(NodeRef::root(&d)), &mut out).unwrap();
    assert_eq!(atomic(&out[0]).as_str(), Some("tu"));
    out.clear();
    atomize(&Item::Atomic(Atomic::integer(Integer::from(7))), &mut out).unwrap(); // an atomic value is itself
    assert_eq!(atomic(&out[0]).as_integer(), Some(&Integer::from(7)));
}

#[test]
fn xdm_string_value() {
    let s = |atomic: Atomic| string_value(&Item::Atomic(atomic)).unwrap();
    assert_eq!(s(Atomic::integer(Integer::from(-0))), "0");
    assert_eq!(s(Atomic::from_integer(Integer::from(255), Type::UnsignedByte)), "255");
    assert_eq!(s(Atomic::decimal(dec("1.50"))), "1.5");
    assert_eq!(s(Atomic::double(1e6)), "1.0E6");
    assert_eq!(s(Atomic::float(0.1)), "0.1");
    assert_eq!(s(Atomic::boolean(true)), "true");
    assert_eq!(s(Atomic::qname(qname("p", "u", "l"))), "p:l");
    assert_eq!(s(Atomic::qname(qname("", "u", "l"))), "l");
    assert_eq!(s(Atomic::from_string("x y", Type::AnyUri)), "x y");
    let d = doc("<a>t<b>u</b></a>");
    assert_eq!(string_value(&Item::Node(NodeRef::document_element(&d))).as_deref(), Ok("tu"));
}
