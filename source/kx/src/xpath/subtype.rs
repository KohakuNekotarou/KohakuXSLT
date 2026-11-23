//! Whether one sequence type is a subtype of another (XPath 3.1 section 2.5.6): the table of occurrences
//! (2.5.6.1) and the rules for item types (2.5.6.2) - atomic types by derivation, xs:numeric and xs:error, kind
//! tests, and function, map and array tests, a function's parameters compared contravariantly and its result
//! covariantly.

use super::node_test::{NameMode, NodeTestC, NodeTestCKind, TypeMatch};
use super::sequence_types::{ItemTypeC, ItemTypeCKind, SeqTypeC};
use crate::xdm::types::Type;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Occurs {
    One,
    Optional,
    Many,
    Plus,
}

enum Shape<'a> {
    Empty,
    /// xs:error or xs:error+: no values.
    Error,
    Items(&'a ItemTypeC, Occurs),
}

fn shape(t: &SeqTypeC) -> Shape<'_> {
    if t.empty_sequence {
        return Shape::Empty;
    }
    let occurs = match t.occurrence {
        None => Occurs::One,
        Some('?') => Occurs::Optional,
        Some('+') => Occurs::Plus,
        _ => Occurs::Many,
    };
    if t.item.kind == ItemTypeCKind::Error {
        // xs:error? and xs:error* are treated as empty-sequence() (section 2.5.6.1).
        return if matches!(occurs, Occurs::One | Occurs::Plus) { Shape::Error } else { Shape::Empty };
    }
    Shape::Items(&t.item, occurs)
}

/// subtype(A, B) (section 2.5.6.1).
pub fn subtype(a: &SeqTypeC, b: &SeqTypeC) -> bool {
    match (shape(a), shape(b)) {
        (Shape::Error, _) => true,
        (_, Shape::Error) => false,
        (Shape::Empty, Shape::Empty) => true,
        (Shape::Empty, Shape::Items(_, o)) => matches!(o, Occurs::Optional | Occurs::Many),
        (Shape::Items(..), Shape::Empty) => false,
        (Shape::Items(ai, oa), Shape::Items(bi, ob)) => {
            let occurrence = match oa {
                Occurs::One => true,
                Occurs::Optional => matches!(ob, Occurs::Optional | Occurs::Many),
                Occurs::Many => ob == Occurs::Many,
                Occurs::Plus => matches!(ob, Occurs::Many | Occurs::Plus),
            };
            occurrence && subtype_item(ai, bi)
        }
    }
}

/// t with its occurrence made to allow the empty sequence (V?).
fn optional(t: &SeqTypeC) -> SeqTypeC {
    let mut v = t.clone();
    v.occurrence = match t.occurrence {
        None => Some('?'),
        Some('+') => Some('*'),
        other => other,
    };
    v
}

fn any_sequence() -> SeqTypeC {
    super::function_item::any_sequence()
}

/// The function signature a map or array type stands for: function(key) as value (section 2.5.6.2: a map of
/// map(K, V) is function(xs:anyAtomicType) as V?, an array of array(X) function(xs:integer) as X), against a typed
/// function test.
fn container_as_function(param: Type, result: SeqTypeC, b: &ItemTypeC) -> bool {
    let expected_result = b.result.as_deref().cloned().unwrap_or_else(any_sequence);
    b.params.len() == 1 && subtype(&b.params[0], &SeqTypeC::atomic(param, false)) && subtype(&result, &expected_result)
}

/// subtype-itemtype(A, B) (section 2.5.6.2).
pub fn subtype_item(a: &ItemTypeC, b: &ItemTypeC) -> bool {
    use ItemTypeCKind as K;
    match (a.kind, b.kind) {
        (_, K::AnyItem) => true,
        (K::Atomic, K::Atomic) => a.atomic.is_subtype_of(b.atomic),
        (K::Atomic, K::Numeric) => a.atomic.is_numeric(),
        (K::Numeric, K::Numeric) => true,
        // xs:numeric's members (double, float, decimal) all derive from xs:anyAtomicType, and only from it.
        (K::Numeric, K::Atomic) => b.atomic == Type::AnyAtomic,
        (K::Error, K::Atomic | K::Numeric | K::Error) => true,
        (K::Node, K::Node) => subtype_node(&a.node, &b.node),
        (K::AnyFunction | K::Function | K::AnyMap | K::Map | K::AnyArray | K::Array, K::AnyFunction) => true,
        (K::Function, K::Function) => {
            let (ar, br) = (a.result.as_deref().cloned().unwrap_or_else(any_sequence), b.result.as_deref().cloned().unwrap_or_else(any_sequence));
            a.params.len() == b.params.len() && subtype(&ar, &br) && a.params.iter().zip(&b.params).all(|(ap, bp)| subtype(bp, ap))
        }
        (K::AnyMap | K::Map, K::AnyMap) => true,
        (K::Map, K::Map) => {
            let keys = match (&a.key, &b.key) {
                (Some(ak), Some(bk)) => subtype_item(ak, bk),
                (_, None) => true,
                (None, Some(_)) => false,
            };
            keys && match (&a.member, &b.member) {
                (Some(av), Some(bv)) => subtype(av, bv),
                (_, None) => true,
                (None, Some(bv)) => subtype(&any_sequence(), bv),
            }
        }
        (K::AnyMap, K::Function) => container_as_function(Type::AnyAtomic, any_sequence(), b),
        (K::Map, K::Function) => container_as_function(Type::AnyAtomic, a.member.as_deref().map(optional).unwrap_or_else(any_sequence), b),
        (K::AnyArray | K::Array, K::AnyArray) => true,
        (K::Array, K::Array) => match (&a.member, &b.member) {
            (Some(ax), Some(bx)) => subtype(ax, bx),
            (_, None) => true,
            (None, Some(bx)) => subtype(&any_sequence(), bx),
        },
        (K::AnyArray, K::Function) => container_as_function(Type::Integer, any_sequence(), b),
        (K::Array, K::Function) => container_as_function(Type::Integer, a.member.as_deref().cloned().unwrap_or_else(any_sequence), b),
        _ => false,
    }
}

/// The same name test: both any name, or the same name (namespace and local name).
fn same_name(a: &NodeTestC, b: &NodeTestC) -> bool {
    match (a.name.mode, b.name.mode) {
        (_, NameMode::Any) => true,
        (NameMode::Exact, NameMode::Exact) => a.name.uri == b.name.uri && a.name.local == b.name.local,
        _ => false,
    }
}

/// Kind tests (section 2.5.6.2): node() takes every kind; text(), comment() and namespace-node() themselves;
/// processing-instruction() any target; document-node() any document test, document-node(E) by E; element() and
/// attribute() any of their tests, a named test the same name, a type the same or an untyped one.
fn subtype_node(a: &NodeTestC, b: &NodeTestC) -> bool {
    use NodeTestCKind as K;
    if b.kind == K::AnyKind {
        return true;
    }
    if a.kind != b.kind {
        return false;
    }
    match b.kind {
        K::Text | K::Comment | K::NamespaceNode => true,
        K::Pi => b.pi_target.is_none() || a.pi_target == b.pi_target,
        K::Document => match (&a.document_element, &b.document_element) {
            (_, None) => true,
            (Some(ae), Some(be)) => subtype_node(ae, be),
            (None, Some(_)) => false,
        },
        K::Element | K::Attribute => {
            let types = match b.type_match {
                TypeMatch::Any => true,
                TypeMatch::Untyped => a.type_match == TypeMatch::Untyped,
                TypeMatch::Never => a.type_match == TypeMatch::Never,
            };
            same_name(a, b) && types
        }
        K::Principal | K::AnyKind => true,
    }
}
