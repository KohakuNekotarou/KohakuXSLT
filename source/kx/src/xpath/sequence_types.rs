//! Sequence types resolved against a static context, matching values against them (XPath 3.1 section 2.5.5), and
//! the function conversion rules (section 3.1.5.2).

use super::ast::{QName, SequenceType, SequenceTypeKind};
use super::context::StaticContext;
use super::function_item::{coerce_function, matches_function_type};
use super::node_test::{NodeTestC, NodeTestCKind, matches_node, resolve_node_test, resolve_uri};
use super::parser::parse_sequence_type;
use crate::core::error::{Place, XPathError};
use crate::tree::NodeKind;
use crate::xdm::cast::cast;
use crate::xdm::item::{Atomic, Item, Sequence, atomize};
use crate::xdm::types::{Type, XS_NAMESPACE};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ItemTypeCKind {
    /// item()
    #[default]
    AnyItem,
    /// an atomic type (xs:anyAtomicType included)
    Atomic,
    /// xs:numeric: xs:double, xs:float, xs:decimal and the types derived from them
    Numeric,
    /// xs:error: no values
    Error,
    /// a kind test
    Node,
    // Function, map and array tests. No item of this version is one (they come in M1d), so they match nothing.
    AnyFunction,
    Function,
    AnyMap,
    Map,
    AnyArray,
    Array,
}

#[derive(Clone, Debug)]
pub struct ItemTypeC {
    pub kind: ItemTypeCKind,
    /// Atomic.
    pub atomic: Type,
    /// Node.
    pub node: NodeTestC,
    /// Map: the type of the keys (atomic, xs:numeric or xs:error).
    pub key: Option<Box<ItemTypeC>>,
    /// Map: the type of the values; Array: the type of the members.
    pub member: Option<Box<SeqTypeC>>,
    /// Function (a typed function test): the parameters' types.
    pub params: Vec<SeqTypeC>,
    /// Function: the result's type.
    pub result: Option<Box<SeqTypeC>>,
}

impl Default for ItemTypeC {
    fn default() -> Self {
        Self { kind: ItemTypeCKind::AnyItem, atomic: Type::AnyAtomic, node: NodeTestC::default(), key: None, member: None, params: Vec::new(), result: None }
    }
}

#[derive(Clone, Debug, Default)]
pub struct SeqTypeC {
    /// empty-sequence()
    pub empty_sequence: bool,
    pub item: ItemTypeC,
    /// None (exactly one), '?', '*' or '+'.
    pub occurrence: Option<char>,
}

impl SeqTypeC {
    /// One item of an atomic type, or none when optional ("xs:integer" or "xs:integer?").
    pub fn atomic(ty: Type, optional: bool) -> Self {
        Self { empty_sequence: false, item: ItemTypeC { kind: ItemTypeCKind::Atomic, atomic: ty, ..ItemTypeC::default() }, occurrence: optional.then_some('?') }
    }
}

/// The item type of the list type xs:local - xs:NMTOKENS, xs:IDREFS or xs:ENTITIES; None for any other name.
pub fn list_item_type(local: &str) -> Option<Type> {
    match local {
        "NMTOKENS" => Some(Type::NmToken),
        "IDREFS" => Some(Type::IdRef),
        "ENTITIES" => Some(Type::Entity),
        _ => None,
    }
}

/// The list types xs:NMTOKENS, xs:IDREFS and xs:ENTITIES: a cast may target one, a sequence type may not (XPST0051).
pub fn is_list_type(local: &str) -> bool {
    list_item_type(local).is_some()
}

/// Whether XSD 1.1 or XPath 3.1 defines a type of this name in the xs namespace.
pub fn is_known_xs_type_name(local: &str) -> bool {
    Type::named(local).is_some()
        || is_list_type(local)
        || matches!(local, "anyType" | "untyped" | "anySimpleType" | "numeric" | "error")
}

fn error(code: &str, message: impl Into<String>, at: Place) -> XPathError {
    XPathError::at(code, message, at)
}

/// The item type an atomic or union type name gives (XPath 3.1 section 2.5.4: a generalized atomic type).
fn atomic_item_type(name: &QName, sc: &StaticContext, at: Place) -> Result<ItemTypeC, XPathError> {
    let uri = resolve_uri(name, sc, &sc.default_element_namespace, at)?;
    if uri == XS_NAMESPACE {
        if let Some(atomic) = Type::named(&name.local) {
            return Ok(ItemTypeC { kind: ItemTypeCKind::Atomic, atomic, ..ItemTypeC::default() });
        }
        match name.local.as_str() {
            "numeric" => return Ok(ItemTypeC { kind: ItemTypeCKind::Numeric, ..ItemTypeC::default() }),
            "error" => return Ok(ItemTypeC { kind: ItemTypeCKind::Error, ..ItemTypeC::default() }),
            _ => {}
        }
    }
    Err(error("XPST0051", format!("the type {name} is not an atomic type"), at))
}

/// A map test's value type or an array test's member type (its first parameter).
fn member_type(ast: &SequenceType, sc: &StaticContext, at: Place) -> Result<Option<Box<SeqTypeC>>, XPathError> {
    match ast.params.first() {
        Some(p) => Ok(Some(Box::new(resolve_sequence_type(p, sc, at)?))),
        None => Ok(None),
    }
}

/// The type ast writes, resolved in sc. Errors at at: XPST0051 (a name that is not a generalized atomic type:
/// unknown, a list type, xs:anyType ...), XPST0081, XPST0008, XQST0070.
/// An XQuery function test with annotations: they assert nothing, but none may be in a reserved namespace but
/// XQuery's own (XQST0045), and %updating and %simple are one of a kind (XUST0034; XQuery Update Facility 3.0).
#[inline(never)]
fn annotated_function_type(ast: &SequenceType, sc: &StaticContext, at: Place) -> Result<SeqTypeC, XPathError> {
    let mut updating = 0;
    for name in &ast.annotations {
        if let Some("updating" | "simple") = crate::xquery::prolog::known_annotation(name, sc, at)? {
            updating += 1;
        }
    }
    if updating > 1 {
        return Err(error("XUST0034", "a function test has more than one of %updating and %simple", at));
    }
    resolve_sequence_type(&SequenceType { annotations: Vec::new(), ..ast.clone() }, sc, at)
}

pub fn resolve_sequence_type(ast: &SequenceType, sc: &StaticContext, at: Place) -> Result<SeqTypeC, XPathError> {
    use SequenceTypeKind as K;
    let kind = |kind| ItemTypeC { kind, ..ItemTypeC::default() };
    let item = match ast.kind {
        K::EmptySequence => return Ok(SeqTypeC { empty_sequence: true, ..SeqTypeC::default() }),
        K::Item => kind(ItemTypeCKind::AnyItem),
        K::KindTest => {
            let node = match &ast.kind_test {
                Some(test) => resolve_node_test(test, sc, true, at)?,
                None => NodeTestC::default(),
            };
            ItemTypeC { kind: ItemTypeCKind::Node, node, ..ItemTypeC::default() }
        }
        K::Atomic => atomic_item_type(&ast.atomic, sc, at)?,
        K::AnyFunction | K::TypedFunction if !ast.annotations.is_empty() => return annotated_function_type(ast, sc, at),
        K::AnyFunction => kind(ItemTypeCKind::AnyFunction),
        K::TypedFunction => {
            let params = ast.params.iter().map(|p| resolve_sequence_type(p, sc, at)).collect::<Result<Vec<_>, _>>()?;
            let result = match &ast.result {
                Some(r) => Some(Box::new(resolve_sequence_type(r, sc, at)?)),
                None => None,
            };
            ItemTypeC { kind: ItemTypeCKind::Function, params, result, ..ItemTypeC::default() }
        }
        K::AnyMap => kind(ItemTypeCKind::AnyMap),
        K::TypedMap => {
            let key = atomic_item_type(&ast.atomic, sc, at)?;
            let member = member_type(ast, sc, at)?;
            ItemTypeC { kind: ItemTypeCKind::Map, key: Some(Box::new(key)), member, ..ItemTypeC::default() }
        }
        K::AnyArray => kind(ItemTypeCKind::AnyArray),
        K::TypedArray => ItemTypeC { kind: ItemTypeCKind::Array, member: member_type(ast, sc, at)?, ..ItemTypeC::default() },
    };
    Ok(SeqTypeC { empty_sequence: false, item, occurrence: ast.occurrence })
}

/// A sequence type written as text ("xs:integer?", "element()*"), resolved in sc.
pub fn parse_resolved_sequence_type(text: &str, sc: &StaticContext) -> Result<SeqTypeC, XPathError> {
    resolve_sequence_type(&parse_sequence_type(text)?, sc, Place::default())
}

pub fn matches_item(item: &Item, ty: &ItemTypeC) -> bool {
    match (ty.kind, item) {
        (ItemTypeCKind::AnyItem, _) => true,
        (ItemTypeCKind::Atomic, Item::Atomic(a)) => a.ty().is_subtype_of(ty.atomic),
        (ItemTypeCKind::Numeric, Item::Atomic(a)) => a.ty().is_numeric(),
        (ItemTypeCKind::Node, Item::Node(node)) => matches_node(&ty.node, node, NodeKind::Element),
        // Maps and arrays are functions (XPath 3.1 section 2.5.5.7).
        (ItemTypeCKind::AnyFunction, Item::Function(_) | Item::Map(_) | Item::Array(_)) => true,
        (ItemTypeCKind::AnyMap, Item::Map(_)) => true,
        (ItemTypeCKind::AnyArray, Item::Array(_)) => true,
        // map(K, V): every key an instance of K, every value of V (XPath 3.1 section 2.5.5.8).
        (ItemTypeCKind::Map, Item::Map(map)) => map.entries().all(|(key, value)| {
            ty.key.as_ref().is_none_or(|k| matches_atomic(key, k)) && ty.member.as_ref().is_none_or(|v| matches_sequence(value, v))
        }),
        // array(T): every member of T (section 2.5.5.9).
        (ItemTypeCKind::Array, Item::Array(array)) => array.members().iter().all(|member| ty.member.as_ref().is_none_or(|t| matches_sequence(member, t))),
        // function(...) as R: by the function's signature (section 2.5.5.7).
        (ItemTypeCKind::Function, _) => matches_function_type(item, ty),
        _ => false, // xs:error
    }
}

/// Whether an atomic value is an instance of an atomic item type (an atomic type, xs:numeric or xs:error).
fn matches_atomic(a: &Atomic, ty: &ItemTypeC) -> bool {
    match ty.kind {
        ItemTypeCKind::Atomic => a.ty().is_subtype_of(ty.atomic),
        ItemTypeCKind::Numeric => a.ty().is_numeric(),
        ItemTypeCKind::AnyItem => true,
        _ => false,
    }
}

/// Whether the number of items n is what the occurrence indicator allows.
fn count_allowed(occurrence: Option<char>, n: usize) -> bool {
    match occurrence {
        None => n == 1,
        Some('?') => n <= 1,
        Some('+') => n >= 1,
        _ => true,
    }
}

pub fn matches_sequence(value: &[Item], ty: &SeqTypeC) -> bool {
    if ty.empty_sequence {
        return value.is_empty();
    }
    count_allowed(ty.occurrence, value.len()) && value.iter().all(|item| matches_item(item, &ty.item))
}

/// One atomized item under the function conversion rules: an untyped value cast, numbers and URIs promoted.
fn convert(a: &mut Atomic, expected: &ItemTypeC) -> Result<(), XPathError> {
    let ty = a.ty();
    if ty == Type::UntypedAtomic {
        match expected.kind {
            ItemTypeCKind::Numeric => *a = cast(a, Type::Double, None)?,
            ItemTypeCKind::Error => return Err(XPathError::new("FORG0001", "no value can be cast to xs:error")),
            ItemTypeCKind::Atomic => {
                if expected.atomic == Type::AnyAtomic || expected.atomic == Type::UntypedAtomic {
                    return Ok(());
                }
                if expected.atomic.is_subtype_of(Type::QName) || expected.atomic.is_subtype_of(Type::Notation) {
                    return Err(XPathError::new(
                        "XPTY0117",
                        format!("an untyped value cannot be converted to the namespace-sensitive xs:{}", expected.atomic.local_name()),
                    ));
                }
                *a = cast(a, expected.atomic, None)?;
            }
            _ => {}
        }
        return Ok(());
    }
    if expected.kind != ItemTypeCKind::Atomic || ty.is_subtype_of(expected.atomic) {
        return Ok(());
    }
    // Numeric promotion (B.1): decimal (and its subtypes) to float or double, float to double.
    if expected.atomic == Type::Double && (ty.is_subtype_of(Type::Decimal) || ty.is_subtype_of(Type::Float)) {
        *a = cast(a, Type::Double, None)?;
    } else if expected.atomic == Type::Float && ty.is_subtype_of(Type::Decimal) {
        *a = cast(a, Type::Float, None)?;
    } else if expected.atomic == Type::String && ty.is_subtype_of(Type::AnyUri) {
        // URI promotion: anyURI to string.
        *a = cast(a, Type::String, None)?;
    }
    Ok(())
}

fn type_of_item(item: &Item) -> String {
    match item {
        Item::Atomic(a) => format!("an xs:{}", a.ty().local_name()),
        Item::Node(_) => "a node".into(),
        Item::Map(_) => "a map".into(),
        Item::Array(_) => "an array".into(),
        Item::Function(_) => "a function".into(),
    }
}

/// Why value does not match ty, for XPTY0004.
fn mismatch(value: &[Item], ty: &SeqTypeC) -> String {
    let required = describe_type(ty);
    let n = value.len();
    if ty.empty_sequence || !count_allowed(ty.occurrence, n) {
        return format!("a sequence of {n} items where {required} is required");
    }
    match value.iter().find(|item| !matches_item(item, &ty.item)) {
        Some(item) => format!("{} where {required} is required", type_of_item(item)),
        None => format!("the value does not match {required}"),
    }
}

/// value converted to expected by the function conversion rules (no XPath 1.0 compatibility): for an atomic expected
/// type it is atomized, an untyped value cast to the expected type (to xs:double for xs:numeric; XPTY0117 for a
/// namespace-sensitive type), numbers promoted (integer and decimal to float and double, float to double) and URIs
/// to strings. XPTY0004 when the result does not match; a failed cast's own error (FORG0001).
pub fn coerce_argument(mut value: Sequence, expected: &SeqTypeC) -> Result<Sequence, XPathError> {
    if !expected.empty_sequence && matches!(expected.item.kind, ItemTypeCKind::Atomic | ItemTypeCKind::Numeric | ItemTypeCKind::Error) {
        if !value.iter().all(|item| matches!(item, Item::Atomic(_))) {
            let mut atoms = Vec::with_capacity(value.len());
            for item in &value {
                atomize(item, &mut atoms)?;
            }
            value = atoms;
        }
        for item in &mut value {
            if let Item::Atomic(a) = item {
                convert(a, &expected.item)?;
            }
        }
    }
    // Function coercion (section 3.1.5.3) of each function, map and array to a typed function test.
    if !expected.empty_sequence && expected.item.kind == ItemTypeCKind::Function {
        value = value.into_iter().map(|item| coerce_function(item, &expected.item)).collect::<Result<Sequence, _>>()?;
    }
    if !matches_sequence(&value, expected) {
        return Err(XPathError::new("XPTY0004", mismatch(&value, expected)));
    }
    Ok(value)
}

/// The type as XPath writes it, near enough for messages: "xs:integer?", "element()*", "item()".
pub fn describe_type(ty: &SeqTypeC) -> String {
    if ty.empty_sequence {
        return "empty-sequence()".into();
    }
    let mut s = match ty.item.kind {
        ItemTypeCKind::AnyItem => "item()".to_owned(),
        ItemTypeCKind::Atomic => format!("xs:{}", ty.item.atomic.local_name()),
        ItemTypeCKind::Numeric => "xs:numeric".into(),
        ItemTypeCKind::Error => "xs:error".into(),
        ItemTypeCKind::Node => match ty.item.node.kind {
            NodeTestCKind::Document => "document-node()",
            NodeTestCKind::Element => "element()",
            NodeTestCKind::Attribute => "attribute()",
            NodeTestCKind::Pi => "processing-instruction()",
            NodeTestCKind::Comment => "comment()",
            NodeTestCKind::Text => "text()",
            NodeTestCKind::NamespaceNode => "namespace-node()",
            NodeTestCKind::Principal | NodeTestCKind::AnyKind => "node()",
        }
        .to_owned(),
        ItemTypeCKind::AnyFunction | ItemTypeCKind::Function => "function(*)".into(),
        ItemTypeCKind::AnyMap | ItemTypeCKind::Map => "map(*)".into(),
        ItemTypeCKind::AnyArray | ItemTypeCKind::Array => "array(*)".into(),
    };
    if let Some(o) = ty.occurrence {
        s.push(o);
    }
    s
}
