//! The evaluator's tests of the type expressions and the function conversion rules (ported from the C++
//! test_eval_types, expectations unchanged).

use super::context::StaticContext;
use super::describe::describe_sequence;
use super::sequence_types::{coerce_argument, parse_resolved_sequence_type};
use super::test_helpers::{run, run_on};
use crate::core::decimal::Decimal;
use crate::core::integer::Integer;
use crate::tree::{NodeRef, parse_document};
use crate::xdm::item::{Atomic, Item, Sequence};
use crate::xdm::types::Type;
use crate::xml::ParseOptions;

/// The value coerced to the type written as text, described, or the error's code.
fn coerce(value: Sequence, ty: &str) -> String {
    let sc = StaticContext::default();
    parse_resolved_sequence_type(ty, &sc)
        .and_then(|expected| coerce_argument(value, &expected))
        .map_or_else(|e| e.code, |v| describe_sequence(&v))
}

fn untyped(s: &str) -> Item {
    Item::Atomic(Atomic::from_string(s, Type::UntypedAtomic))
}

fn atom(a: Atomic) -> Item {
    Item::Atomic(a)
}

#[test]
fn types_instance_of() {
    for yes in [
        "1 instance of xs:integer",
        "1 instance of xs:decimal",
        "(1, 2) instance of xs:integer+",
        "() instance of xs:integer?",
        "() instance of xs:integer*",
        "() instance of empty-sequence()",
        "1 instance of item()*",
        "'a' instance of xs:anyAtomicType",
        "1 instance of xs:numeric",
        "1e0 instance of xs:numeric",
        "'a' instance of item()",
    ] {
        assert_eq!(run(yes), "boolean true", "{yes}");
    }
    for no in [
        "1.0 instance of xs:integer",
        "'1' instance of xs:numeric",
        "1 instance of xs:error",
        "1 instance of function(*)",
        "1 instance of map(*)",
        "1 instance of array(*)",
        "() instance of xs:integer",
        "(1, 2) instance of xs:integer?",
        "1 instance of empty-sequence()",
        "1 instance of node()",
    ] {
        assert_eq!(run(no), "boolean false", "{no}");
    }
    assert_eq!(run("1 instance of xs:foo"), "XPST0051");
    assert_eq!(run("1 instance of xs:anyType"), "XPST0051");
    assert_eq!(run("1 instance of xs:NMTOKENS"), "XPST0051");
    assert_eq!(run("1 instance of xs:date"), "boolean false");
    assert_eq!(run("1 instance of xs:hexBinary"), "boolean false");
    assert_eq!(run("1 instance of p:t"), "XPST0081");
    assert_eq!(run_on("<r/>", ". instance of document-node(element(r))"), "boolean true");
    assert_eq!(run_on("<r/>", ". instance of document-node(element(x))"), "boolean false");
    assert_eq!(run_on("<r/>", ". instance of document-node()"), "boolean true");
    assert_eq!(run_on("<r/>", ". instance of node()"), "boolean true");
    assert_eq!(run_on("<r/>", ". instance of element()"), "boolean false");
    assert_eq!(run_on("<r/>", ". instance of xs:anyAtomicType"), "boolean false");
}

#[test]
fn types_treat_as() {
    assert_eq!(run("1 treat as xs:integer"), "integer 1");
    assert_eq!(run("1 treat as xs:string"), "XPDY0050");
    assert_eq!(run("(1, 2) treat as xs:integer"), "XPDY0050");
    assert_eq!(run("() treat as xs:integer?"), "()");
    assert_eq!(run("(1, 2) treat as xs:decimal+"), "integer 1, integer 2");
}

#[test]
fn types_cast() {
    assert_eq!(run("'12' cast as xs:integer"), "integer 12");
    assert_eq!(run("() cast as xs:integer?"), "()");
    assert_eq!(run("() cast as xs:integer"), "XPTY0004");
    assert_eq!(run("(1, 2) cast as xs:string"), "XPTY0004");
    assert_eq!(run("1 cast as xs:NOTATION"), "XPST0080");
    assert_eq!(run("1 cast as xs:anyAtomicType"), "XPST0080");
    assert_eq!(run("1 cast as xs:anySimpleType"), "XPST0080");
    assert_eq!(run("1 cast as xs:anyType"), "XQST0052");
    assert_eq!(run("1 cast as xs:foo"), "XPST0051");
    assert_eq!(run("1 cast as xs:date"), "XPTY0004");
    assert_eq!(run("1 cast as xs:hexBinary"), "XPTY0004");
    assert_eq!(run("'1' cast as xs:numeric"), "double 1");
    assert_eq!(run("1 cast as xs:numeric"), "integer 1");
    assert_eq!(run("'x' cast as xs:numeric"), "FORG0001");
    assert_eq!(run("'x' cast as xs:error"), "FORG0001");
    assert_eq!(run("() cast as xs:error?"), "()");
    assert_eq!(run("'xs:l' cast as xs:QName"), "QName {http://www.w3.org/2001/XMLSchema}xs:l");
    assert_eq!(run("'zz:l' cast as xs:QName"), "FONS0004");
    assert_eq!(run("'1.50' cast as xs:decimal"), "decimal 1.5");
    assert_eq!(run_on("<a>7</a>", ". cast as xs:integer"), "integer 7");
}

#[test]
fn types_castable() {
    assert_eq!(run("'12' castable as xs:integer"), "boolean true");
    assert_eq!(run("'1.5' castable as xs:integer"), "boolean false");
    assert_eq!(run("() castable as xs:integer"), "boolean false");
    assert_eq!(run("() castable as xs:integer?"), "boolean true");
    assert_eq!(run("(1, 2) castable as xs:integer"), "boolean false");
    assert_eq!(run("'x' castable as xs:error"), "boolean false");
    assert_eq!(run("'1' castable as xs:numeric"), "boolean true");
    assert_eq!(run("1 castable as xs:NOTATION"), "XPST0080");
    assert_eq!(run("'zz:l' castable as xs:QName"), "boolean false");
}

#[test]
fn types_coerce_argument() {
    assert_eq!(coerce(vec![untyped("12")], "xs:integer"), "integer 12");
    assert_eq!(coerce(vec![untyped("1")], "xs:numeric"), "double 1");
    assert_eq!(coerce(vec![untyped("x")], "xs:integer"), "FORG0001");
    assert_eq!(coerce(vec![atom(Atomic::integer(Integer::from(1)))], "xs:double"), "double 1");
    assert_eq!(coerce(vec![atom(Atomic::decimal(Decimal::default()))], "xs:float"), "float 0");
    assert_eq!(coerce(vec![atom(Atomic::float(1.5))], "xs:double"), "double 1.5");
    assert_eq!(coerce(vec![atom(Atomic::double(1.5))], "xs:float"), "XPTY0004");
    assert_eq!(coerce(vec![atom(Atomic::from_string("u", Type::AnyUri))], "xs:string"), "string \"u\"");
    assert_eq!(coerce(vec![atom(Atomic::string("1"))], "xs:integer"), "XPTY0004");
    assert_eq!(coerce(vec![atom(Atomic::integer(Integer::from(1))), atom(Atomic::integer(Integer::from(2)))], "xs:integer?"), "XPTY0004");
    assert_eq!(coerce(vec![], "xs:integer"), "XPTY0004");
    assert_eq!(coerce(vec![], "xs:integer?"), "()");
    assert_eq!(coerce(vec![untyped("p:l")], "xs:QName"), "XPTY0117");
    assert_eq!(coerce(vec![untyped("a")], "xs:anyAtomicType"), "untypedAtomic \"a\"");
    assert_eq!(coerce(vec![atom(Atomic::integer(Integer::from(1)))], "xs:anyAtomicType*"), "integer 1");
    assert_eq!(coerce(vec![atom(Atomic::from_integer(Integer::from(1), Type::Byte))], "xs:integer"), "byte 1");
    assert_eq!(coerce(vec![atom(Atomic::integer(Integer::from(1)))], "item()"), "integer 1");
    let doc = parse_document(b"<a>7</a>", &ParseOptions::default()).unwrap();
    let a = || vec![Item::Node(NodeRef::document_element(&doc))];
    assert_eq!(coerce(a(), "xs:string"), "string \"7\"");
    assert_eq!(coerce(a(), "xs:double"), "double 7");
    assert_eq!(coerce(a(), "element()"), "element a");
    assert_eq!(coerce(a(), "attribute()"), "XPTY0004");
    // The operands of "to" are converted to xs:integer? the same way.
    assert_eq!(run("1.5 to 3"), "XPTY0004");
    assert_eq!(run_on("<a>2</a>", "1 to ."), "integer 1, integer 2");
    assert_eq!(run_on("<a>x</a>", "1 to ."), "FORG0001");
}
