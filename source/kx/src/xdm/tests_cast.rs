//! The cast tests (ported from the C++ test_cast, expectations unchanged).

use super::cast::{PrefixResolver, cast, castable, is_cast_allowed};
use super::item::{Atomic, Item, QNameValue, string_value};
use super::types::Type;
use crate::core::decimal::Decimal;
use crate::core::integer::Integer;

/// "<type> <canonical value>" of the cast's result, or the error's code.
fn c_with(value: &Atomic, target: Type, resolver: Option<PrefixResolver<'_>>) -> String {
    match cast(value, target, resolver) {
        Ok(a) => format!("{} {}", a.ty().local_name(), string_value(&Item::Atomic(a)).unwrap_or_default()),
        Err(e) => e.code,
    }
}

fn c(value: &Atomic, target: Type) -> String {
    c_with(value, target, None)
}

fn s(v: &str) -> Atomic {
    Atomic::string(v)
}

fn u(v: &str) -> Atomic {
    Atomic::from_string(v, Type::UntypedAtomic)
}

fn i(lexical: &str) -> Atomic {
    Atomic::integer(Integer::parse(lexical).unwrap())
}

fn i_as(lexical: &str, ty: Type) -> Atomic {
    Atomic::from_integer(Integer::parse(lexical).unwrap(), ty)
}

fn dec(lexical: &str) -> Atomic {
    Atomic::decimal(Decimal::parse(lexical).unwrap())
}

fn d(v: f64) -> Atomic {
    Atomic::double(v)
}

fn f(v: f32) -> Atomic {
    Atomic::float(v)
}

fn b(v: bool) -> Atomic {
    Atomic::boolean(v)
}

fn qname(prefix: &str, uri: &str, local: &str) -> Atomic {
    Atomic::qname(QNameValue { prefix: prefix.into(), uri: uri.into(), local: local.into() })
}

fn resolver(prefix: &str) -> Option<String> {
    match prefix {
        "p" => Some("urn:p".into()),
        "" => Some(String::new()),
        _ => None,
    }
}

#[test]
fn cast_from_string() {
    assert_eq!(c(&s(" 12 "), Type::Integer), "integer 12");
    assert_eq!(c(&s("\u{FF11}\u{FF12}"), Type::Integer), "FORG0001"); // full-width digits
    assert_eq!(c(&s(""), Type::Integer), "FORG0001");
    assert_eq!(c(&s("1.0"), Type::Integer), "FORG0001");
    assert_eq!(c(&s("1.50"), Type::Decimal), "decimal 1.5");
    assert_eq!(c(&s("+INF"), Type::Double), "double INF");
    assert_eq!(c(&s("inf"), Type::Double), "FORG0001");
    assert_eq!(c(&s(" 1e1 "), Type::Float), "float 10");
    assert_eq!(c(&s(" true "), Type::Boolean), "boolean true");
    assert_eq!(c(&s("1"), Type::Boolean), "boolean true");
    assert_eq!(c(&s("0"), Type::Boolean), "boolean false");
    assert_eq!(c(&s("yes"), Type::Boolean), "FORG0001");
    assert_eq!(c(&s("TRUE"), Type::Boolean), "FORG0001");
    assert_eq!(c(&s("a\tb\nc"), Type::NormalizedString), "normalizedString a b c");
    assert_eq!(c(&s("  a   b "), Type::Token), "token a b");
    assert_eq!(c(&s("en-US"), Type::Language), "language en-US");
    assert_eq!(c(&s("en_US"), Type::Language), "FORG0001");
    assert_eq!(c(&s("toolonglang"), Type::Language), "FORG0001");
    assert_eq!(c(&s("1a"), Type::NcName), "FORG0001");
    assert_eq!(c(&s("a:b"), Type::NcName), "FORG0001");
    assert_eq!(c(&s("a:b"), Type::Name), "Name a:b");
    assert_eq!(c(&s("-1"), Type::NmToken), "NMTOKEN -1");
    assert_eq!(c(&s(""), Type::NmToken), "FORG0001");
    assert_eq!(c(&s(" x "), Type::Id), "ID x");
    assert_eq!(c(&s("\u{65E5}\u{672C}"), Type::NcName), "NCName \u{65E5}\u{672C}");
    assert_eq!(c(&u(" 7 "), Type::Short), "short 7");
    assert_eq!(c(&s(""), Type::String), "string ");
    assert_eq!(c(&s(" x "), Type::UntypedAtomic), "untypedAtomic  x ");
    assert_eq!(c(&s(" http://a   b "), Type::AnyUri), "anyURI http://a b");
    // QName: the prefix through the resolver; none bound is FONS0004.
    let q = cast(&s(" p:l "), Type::QName, Some(&resolver)).unwrap();
    let qv = q.as_qname().unwrap();
    assert_eq!(qv.prefix, "p");
    assert_eq!(qv.uri, "urn:p");
    assert_eq!(qv.local, "l");
    assert_eq!(c_with(&s("q:l"), Type::QName, Some(&resolver)), "FONS0004");
    assert_eq!(c(&s("p:l"), Type::QName), "FONS0004"); // no resolver at all
    assert_eq!(c_with(&s("l"), Type::QName, Some(&resolver)), "QName l");
    assert_eq!(c_with(&s("1l"), Type::QName, Some(&resolver)), "FORG0001");
    assert_eq!(c_with(&s("p:"), Type::QName, Some(&resolver)), "FORG0001");
    assert_eq!(c_with(&s("p:a:b"), Type::QName, Some(&resolver)), "FORG0001");
}

#[test]
fn cast_to_string() {
    assert_eq!(c(&i("-5"), Type::String), "string -5");
    assert_eq!(c(&dec("2.50"), Type::String), "string 2.5");
    assert_eq!(c(&d(1e6), Type::String), "string 1.0E6");
    assert_eq!(c(&f(0.1), Type::UntypedAtomic), "untypedAtomic 0.1");
    assert_eq!(c(&b(false), Type::String), "string false");
    assert_eq!(c(&Atomic::from_string("u", Type::AnyUri), Type::String), "string u");
    assert_eq!(c(&qname("p", "urn:p", "l"), Type::String), "string p:l");
    assert_eq!(c(&Atomic::from_string("tok", Type::Token), Type::String), "string tok");
    assert_eq!(c(&i("5"), Type::Token), "token 5"); // integer -> string -> token
    assert_eq!(c(&d(1.5), Type::NcName), "FORG0001");
}

#[test]
fn cast_numeric() {
    assert_eq!(c(&d(3.9), Type::Integer), "integer 3");
    assert_eq!(c(&d(-3.9), Type::Integer), "integer -3");
    assert_eq!(c(&d(f64::NAN), Type::Integer), "FOCA0002");
    assert_eq!(c(&d(f64::INFINITY), Type::Decimal), "FOCA0002");
    assert_eq!(c(&f(f32::NAN), Type::Integer), "FOCA0002");
    assert_eq!(c(&d(1e300), Type::Integer), format!("integer {}", Integer::from_f64(1e300)));
    assert_eq!(c(&dec("0.1"), Type::Double), "double 0.1");
    assert_eq!(c(&i("18446744073709551616"), Type::Float), "float 1.8446744E19");
    assert_eq!(c(&d(1e40), Type::Float), "float INF");
    assert_eq!(c(&d(-1e40), Type::Float), "float -INF");
    assert_eq!(c(&d(3.402_823_5e38), Type::Float), "float 3.4028235E38");
    assert_eq!(c(&i("300"), Type::Byte), "FORG0001");
    assert_eq!(c(&i("-1"), Type::UnsignedInt), "FORG0001");
    assert_eq!(c(&i("255"), Type::UnsignedByte), "unsignedByte 255");
    assert_eq!(c(&i("0"), Type::PositiveInteger), "FORG0001");
    assert_eq!(c(&i("0"), Type::NonPositiveInteger), "nonPositiveInteger 0");
    assert_eq!(c(&i("0"), Type::NegativeInteger), "FORG0001");
    assert_eq!(c(&i("18446744073709551615"), Type::UnsignedLong), "unsignedLong 18446744073709551615");
    assert_eq!(c(&i("18446744073709551616"), Type::UnsignedLong), "FORG0001");
    assert_eq!(c(&i("-9223372036854775808"), Type::Long), "long -9223372036854775808");
    assert_eq!(c(&i("-9223372036854775809"), Type::Long), "FORG0001");
    assert_eq!(c(&i("2147483648"), Type::Int), "FORG0001");
    assert_eq!(c(&d(127.9), Type::Byte), "byte 127");
    assert_eq!(c(&d(128.0), Type::Byte), "FORG0001");
    assert_eq!(c(&dec("-128.99"), Type::Byte), "byte -128");
    assert_eq!(c(&i_as("5", Type::Byte), Type::Integer), "integer 5");
    assert_eq!(c(&i_as("5", Type::Byte), Type::UnsignedByte), "unsignedByte 5");
    assert_eq!(c(&i("1"), Type::Decimal), "decimal 1");
    assert_eq!(c(&dec("2.5"), Type::Integer), "integer 2");
    assert_eq!(c(&d(0.5), Type::Decimal), "decimal 0.5");
    assert_eq!(c(&f(0.1), Type::Decimal), "decimal 0.100000001490116119384765625");
    assert_eq!(c(&f(0.1), Type::Double), "double 0.10000000149011612");
}

#[test]
fn cast_boolean_and_numbers() {
    assert_eq!(c(&b(true), Type::Double), "double 1");
    assert_eq!(c(&b(false), Type::Integer), "integer 0");
    assert_eq!(c(&b(true), Type::Decimal), "decimal 1");
    assert_eq!(c(&b(true), Type::Float), "float 1");
    assert_eq!(c(&b(true), Type::Byte), "byte 1");
    assert_eq!(c(&dec("0.0"), Type::Boolean), "boolean false");
    assert_eq!(c(&d(f64::NAN), Type::Boolean), "boolean false");
    assert_eq!(c(&d(-0.0), Type::Boolean), "boolean false");
    assert_eq!(c(&i("-3"), Type::Boolean), "boolean true");
    assert_eq!(c(&f(0.5), Type::Boolean), "boolean true");
    assert_eq!(c(&b(true), Type::Boolean), "boolean true");
}

#[test]
fn cast_not_allowed() {
    assert_eq!(c(&b(true), Type::AnyUri), "XPTY0004");
    assert_eq!(c(&d(1.0), Type::QName), "XPTY0004");
    assert_eq!(c(&Atomic::from_string("x", Type::AnyUri), Type::Integer), "XPTY0004");
    assert_eq!(c(&qname("", "", "a"), Type::Boolean), "XPTY0004");
    assert_eq!(c(&qname("", "", "a"), Type::AnyUri), "XPTY0004");
    assert_eq!(c(&i("1"), Type::AnyAtomic), "XPST0080");
    assert_eq!(c(&s("x"), Type::Notation), "XPST0080");
    assert!(!is_cast_allowed(Type::Boolean, Type::AnyUri));
    assert!(!is_cast_allowed(Type::AnyUri, Type::Boolean));
    assert!(is_cast_allowed(Type::Integer, Type::String));
    assert!(is_cast_allowed(Type::String, Type::Integer));
    assert!(is_cast_allowed(Type::Double, Type::Boolean));
    assert!(is_cast_allowed(Type::Byte, Type::Token));
    assert!(is_cast_allowed(Type::QName, Type::QName));
    assert!(is_cast_allowed(Type::Notation, Type::QName));
    assert!(is_cast_allowed(Type::UntypedAtomic, Type::QName));
    assert!(!is_cast_allowed(Type::Integer, Type::QName));
    assert!(!is_cast_allowed(Type::Integer, Type::AnyAtomic));
    assert!(!is_cast_allowed(Type::String, Type::Notation));
}

#[test]
fn castable_matches_cast() {
    let pairs = [
        (s(" 12 "), Type::Integer),
        (s("x"), Type::Integer),
        (s("en_US"), Type::Language),
        (d(f64::NAN), Type::Integer),
        (i("300"), Type::Byte),
        (i("255"), Type::UnsignedByte),
        (b(true), Type::AnyUri),
        (s("q:l"), Type::QName),
        (s("p:l"), Type::QName),
        (d(1e40), Type::Float),
        (dec("2.5"), Type::Integer),
        (d(1.5), Type::NcName),
        (u("true"), Type::Boolean),
        (u("maybe"), Type::Boolean),
        (s("1e"), Type::Double),
    ];
    for (value, target) in &pairs {
        let succeeded = cast(value, *target, Some(&resolver)).is_ok();
        assert_eq!(castable(value, *target, Some(&resolver)), Ok(succeeded), "{value:?} {target:?}");
    }
    // A target no value can be cast to is a static error, not "false".
    assert_eq!(castable(&s("x"), Type::Notation, Some(&resolver)).map_err(|e| e.code), Err("XPST0080".to_owned()));
}
