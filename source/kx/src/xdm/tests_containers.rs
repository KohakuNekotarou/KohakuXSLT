//! The tests of maps, arrays and function items as values (M1d Task 1): atomization, string values, effective
//! boolean values, the same-key rule of maps, deep equality, their descriptions, and deep nesting.

use std::any::Any;
use std::sync::Arc;

use super::array::ArrayItem;
use super::function::FunctionValue;
use super::item::{Atomic, Item, QNameValue, Sequence, atomize, dismantle, effective_boolean_value, string_value};
use super::map::{MapItem, same_key};
use super::types::Type;
use crate::core::decimal::Decimal;
use crate::core::error::XPathError;
use crate::core::integer::Integer;
use crate::host::run_with_stack;
use crate::tree::{NodeRef, parse_document};
use crate::xml::ParseOptions;
use crate::xpath::context::FN_NAMESPACE;
use crate::xpath::describe::{describe_sequence, describe_sequence_within};

/// fn:deep-equal, the implicit timezone UTC.
fn deep_equal(a: &[Item], b: &[Item]) -> Result<bool, XPathError> {
    super::deep_equal::deep_equal(a, b, 0, &crate::collation::Collation::codepoint())
}

/// A function value for these tests: an arity, perhaps a name, and sequences it holds.
#[derive(Debug)]
struct TestFunction {
    arity: usize,
    name: Option<QNameValue>,
    held: Vec<Sequence>,
}

impl FunctionValue for TestFunction {
    fn arity(&self) -> usize {
        self.arity
    }
    fn name(&self) -> Option<&QNameValue> {
        self.name.as_ref()
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn take_contents(&mut self) -> Vec<Sequence> {
        std::mem::take(&mut self.held)
    }
}

/// What every function value that holds sequences does: frees them through dismantle.
impl Drop for TestFunction {
    fn drop(&mut self) {
        dismantle(std::mem::take(&mut self.held));
    }
}

fn int(v: i64) -> Item {
    Item::Atomic(Atomic::integer(Integer::from(v)))
}

fn s(v: &str) -> Atomic {
    Atomic::string(v)
}

fn array(members: Vec<Sequence>) -> Item {
    Item::Array(Arc::new(ArrayItem::new(members)))
}

fn map_of(entries: Vec<(Atomic, Sequence)>) -> Item {
    let mut m = MapItem::new();
    for (k, v) in entries {
        m.insert(k, v);
    }
    Item::Map(Arc::new(m))
}

fn function(arity: usize) -> Item {
    Item::Function(Arc::new(TestFunction { arity, name: None, held: Vec::new() }))
}

fn code<T>(r: Result<T, XPathError>) -> String {
    match r {
        Ok(_) => "ok".into(),
        Err(e) => e.code,
    }
}

fn atomized(item: &Item) -> Result<String, XPathError> {
    let mut out = Sequence::new();
    atomize(item, &mut out)?;
    Ok(describe_sequence(&out))
}

#[test]
fn containers_atomize() {
    let inner = |a: i64| array(vec![vec![int(a)], vec![int(a + 1)], vec![int(a + 2)]]);
    let outer = array(vec![vec![inner(1)], vec![inner(4)]]);
    assert_eq!(atomized(&outer).as_deref(), Ok("integer 1, integer 2, integer 3, integer 4, integer 5, integer 6"));
    assert_eq!(atomized(&array(vec![])).as_deref(), Ok("()"));
    assert_eq!(atomized(&array(vec![vec![int(1), int(2)], vec![]])).as_deref(), Ok("integer 1, integer 2"));
    let doc = parse_document(b"<a>7</a>", &ParseOptions::default()).unwrap();
    let node = Item::Node(NodeRef::document_element(&doc));
    assert_eq!(atomized(&array(vec![vec![node]])).as_deref(), Ok("untypedAtomic \"7\""));
    assert_eq!(code(atomized(&map_of(vec![]))), "FOTY0013");
    assert_eq!(code(atomized(&function(1))), "FOTY0013");
    assert_eq!(code(atomized(&array(vec![vec![function(0)]]))), "FOTY0013");
}

#[test]
fn containers_string_and_boolean() {
    assert_eq!(code(string_value(&array(vec![]))), "FOTY0014");
    assert_eq!(code(string_value(&map_of(vec![]))), "FOTY0014");
    assert_eq!(code(string_value(&function(0))), "FOTY0014");
    assert_eq!(string_value(&int(5)).as_deref(), Ok("5"));
    let doc = parse_document(b"<a>7</a>", &ParseOptions::default()).unwrap();
    let node = Item::Node(NodeRef::document_element(&doc));
    assert_eq!(code(effective_boolean_value(&[array(vec![])])), "FORG0006");
    assert_eq!(effective_boolean_value(&[node, array(vec![])]), Ok(true));
    assert_eq!(code(effective_boolean_value(&[map_of(vec![])])), "FORG0006");
    assert_eq!(code(effective_boolean_value(&[function(0)])), "FORG0006");
}

#[test]
fn containers_same_key() {
    let one = Atomic::integer(Integer::from(1));
    let decimal = |t: &str| Atomic::decimal(Decimal::parse(t).unwrap());
    assert!(same_key(&one, &decimal("1.0")));
    assert!(same_key(&one, &Atomic::double(1.0)));
    assert!(same_key(&Atomic::double(f64::NAN), &Atomic::float(f32::NAN)));
    assert!(same_key(&Atomic::double(f64::INFINITY), &Atomic::float(f32::INFINITY)));
    assert!(same_key(&Atomic::double(-0.0), &Atomic::integer(Integer::from(0))));
    assert!(same_key(&Atomic::float(0.5), &Atomic::double(0.5)));
    assert!(same_key(&decimal("0.5"), &Atomic::double(0.5)));
    assert!(same_key(&decimal("-0.0"), &Atomic::double(0.0)));
    assert!(same_key(&s("a"), &Atomic::from_string("a", Type::UntypedAtomic)));
    assert!(same_key(&s("a"), &Atomic::from_string("a", Type::AnyUri)));
    assert!(same_key(&s("a"), &Atomic::from_string("a", Type::NcName)));
    assert!(same_key(&Atomic::boolean(false), &Atomic::boolean(false)));
    let q = |p: &str| Atomic::qname(QNameValue { prefix: p.into(), uri: "u".into(), local: "a".into() });
    assert!(same_key(&q(""), &q("p"))); // prefixes are not part of the key
    // Either side of what an i64 holds, a number is the same key as every other of its value.
    let big = |t: &str| Atomic::integer(Integer::parse(t).unwrap());
    assert!(same_key(&big("9223372036854775807"), &decimal("9223372036854775807.0")));
    assert!(same_key(&big("9223372036854775808"), &decimal("9223372036854775808")));
    assert!(same_key(&big("9223372036854775808"), &Atomic::double(9_223_372_036_854_775_808.0)));
    assert!(same_key(&big("-9223372036854775808"), &Atomic::double(-9_223_372_036_854_775_808.0)));
    assert!(same_key(&big("4611686018427387904"), &Atomic::float(4_611_686_018_427_387_904.0)));
    assert!(same_key(&big("1180591620717411303424"), &Atomic::double(1_180_591_620_717_411_303_424.0)));
    assert!(!same_key(&big("9223372036854775807"), &big("9223372036854775808")));
    assert!(!same_key(&decimal("1.5"), &Atomic::integer(Integer::from(1))));
    // The exact values differ: the double nearest 0.1 is not one tenth.
    assert!(!same_key(&decimal("0.1"), &Atomic::double(0.1)));
    assert!(!same_key(&Atomic::float(0.1), &Atomic::double(0.1)));
    assert!(!same_key(&one, &s("1")));
    assert!(!same_key(&Atomic::boolean(true), &one));
    assert!(!same_key(&Atomic::double(f64::INFINITY), &Atomic::double(f64::NEG_INFINITY)));
    assert!(!same_key(&Atomic::double(f64::NAN), &Atomic::double(1.0)));
}

#[test]
fn containers_map_order() {
    let mut m = MapItem::new();
    assert!(!m.insert(s("a"), vec![int(1)]));
    assert!(!m.insert(s("b"), vec![int(2)]));
    assert!(!m.insert(s("c"), vec![int(3)]));
    assert!(m.insert(s("b"), vec![int(20)]));
    assert_eq!(describe_sequence(&[Item::Map(Arc::new(m.clone()))]), "map {string \"a\": integer 1, string \"b\": integer 20, string \"c\": integer 3}");
    assert!(m.remove(&s("a")));
    assert!(!m.remove(&s("zz")));
    assert_eq!(m.size(), 2);
    assert!(!m.contains(&s("a")));
    assert_eq!(m.get(&s("b")).map(|v| describe_sequence(v)).as_deref(), Some("integer 20"));
    assert_eq!(describe_sequence(&[Item::Map(Arc::new(m))]), "map {string \"b\": integer 20, string \"c\": integer 3}");
    // Putting a key that is the same key as one there replaces the key as well as the value, in its place.
    let mut n = MapItem::new();
    n.insert(Atomic::integer(Integer::from(1)), vec![int(1)]);
    n.insert(s("z"), vec![]);
    n.insert(Atomic::decimal(Decimal::parse("1.0").unwrap()), vec![int(2)]);
    assert_eq!(describe_sequence(&[Item::Map(Arc::new(n))]), "map {decimal 1: integer 2, string \"z\": ()}");
}

#[test]
fn containers_deep_equal() {
    let m1 = map_of(vec![(s("a"), vec![int(1)]), (s("b"), vec![int(2)])]);
    let m2 = map_of(vec![(s("b"), vec![int(2)]), (s("a"), vec![int(1)])]);
    let m3 = map_of(vec![(s("a"), vec![int(1)]), (s("b"), vec![int(3)])]);
    assert_eq!(deep_equal(std::slice::from_ref(&m1), &[m2]), Ok(true));
    assert_eq!(deep_equal(std::slice::from_ref(&m1), &[m3]), Ok(false));
    let one_key = map_of(vec![(Atomic::integer(Integer::from(1)), vec![int(9)])]);
    let one_key_decimal = map_of(vec![(Atomic::decimal(Decimal::parse("1.0").unwrap()), vec![int(9)])]);
    assert_eq!(deep_equal(&[one_key], &[one_key_decimal]), Ok(true));
    let a1 = array(vec![vec![int(1)], vec![int(2), int(3)]]);
    let a2 = array(vec![vec![int(1)], vec![int(2), int(3)]]);
    let a3 = array(vec![vec![int(1)], vec![int(2)], vec![int(3)]]);
    assert_eq!(deep_equal(std::slice::from_ref(&a1), &[a2]), Ok(true));
    assert_eq!(deep_equal(std::slice::from_ref(&a1), &[a3]), Ok(false));
    assert_eq!(deep_equal(&[m1], &[a1]), Ok(false));
    let nan = || map_of(vec![(s("n"), vec![Item::Atomic(Atomic::double(f64::NAN))])]);
    assert_eq!(deep_equal(&[nan()], &[nan()]), Ok(true));
    assert_eq!(code(deep_equal(&[function(1)], &[int(1)])), "FOTY0015");
    assert_eq!(code(deep_equal(&[int(1)], &[function(1)])), "FOTY0015");
    assert_eq!(code(deep_equal(&[array(vec![vec![function(1)]])], &[array(vec![vec![function(1)]])])), "FOTY0015");
}

#[test]
fn containers_describe() {
    assert_eq!(describe_sequence(&[array(vec![vec![int(1)], vec![int(2), int(3)], vec![]])]), "[integer 1, (integer 2, integer 3), ()]");
    assert_eq!(describe_sequence(&[array(vec![])]), "[]");
    assert_eq!(describe_sequence(&[map_of(vec![(s("a"), vec![int(1)]), (Atomic::integer(Integer::from(2)), vec![])])]), "map {string \"a\": integer 1, integer 2: ()}");
    assert_eq!(describe_sequence(&[map_of(vec![])]), "map {}");
    assert_eq!(describe_sequence(&[function(2)]), "function (anonymous)#2");
    let named = |uri: &str, local: &str, arity| {
        let name = QNameValue { prefix: String::new(), uri: uri.into(), local: local.into() };
        Item::Function(Arc::new(TestFunction { arity, name: Some(name), held: Vec::new() }))
    };
    assert_eq!(describe_sequence(&[named(FN_NAMESPACE, "abs", 1)]), "function fn:abs#1");
    assert_eq!(describe_sequence(&[named("urn:x", "f", 0)]), "function Q{urn:x}f#0");
}

#[test]
fn containers_deep_nesting_is_never_recursive() {
    // Arrays, maps and function values nested 200,000 deep: freed, atomized, compared and described on half a
    // megabyte of stack.
    let result = run_with_stack(512 * 1024, || {
        let nested = || {
            let mut a = array(vec![]);
            for _ in 0..200_000 {
                a = array(vec![vec![a]]);
            }
            a
        };
        let (a, b) = (nested(), nested());
        let mut out = Sequence::new();
        atomize(&a, &mut out).unwrap();
        assert!(out.is_empty());
        assert_eq!(deep_equal(std::slice::from_ref(&a), std::slice::from_ref(&b)), Ok(true));
        let text = describe_sequence(std::slice::from_ref(&a));
        assert!(text.starts_with("[[[[") && text.ends_with("..."), "{text}");
        // With room for all of it: every level written, none of them by recursion.
        let whole = describe_sequence_within(std::slice::from_ref(&a), 1_000_000);
        assert!(whole.len() == 400_002 && whole.starts_with("[[[[") && whole.ends_with("]]]]"), "{} bytes", whole.len());
        drop(a);
        drop(b);
        let mut m = map_of(vec![]);
        for _ in 0..200_000 {
            m = map_of(vec![(s("m"), vec![m])]);
        }
        drop(m);
        let mut f = function(0);
        for _ in 0..200_000 {
            f = Item::Function(Arc::new(TestFunction { arity: 0, name: None, held: vec![vec![f]] }));
        }
        drop(f);
        true
    });
    assert_eq!(result, Ok(true));
}
