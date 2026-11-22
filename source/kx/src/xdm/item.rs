//! XDM 3.1 values: atomic values, items and sequences (functions, maps and arrays come later, M1d).

use super::types::Type;
use crate::core::decimal::Decimal;
use crate::core::double::{format_double, format_float};
use crate::core::error::XPathError;
use crate::core::integer::Integer;
use crate::tree::{NodeKind, NodeRef};

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct QNameValue {
    pub prefix: String,
    pub uri: String,
    pub local: String,
}

/// An atomic value in its primitive type's value space.
#[derive(Clone, Debug, PartialEq)]
pub enum AtomicValue {
    /// string and its subtypes, untypedAtomic, anyURI
    String(String),
    Boolean(bool),
    /// integer and its subtypes
    Integer(Integer),
    Decimal(Decimal),
    Double(f64),
    Float(f32),
    /// QName or NOTATION
    QName(QNameValue),
}

/// An atomic value: its type and its value.
#[derive(Clone, Debug, PartialEq)]
pub struct Atomic {
    ty: Type,
    value: AtomicValue,
}

impl Atomic {
    pub fn string(value: impl Into<String>) -> Self {
        Self::from_string(value, Type::String)
    }

    /// A value of string or one of its subtypes, untypedAtomic or anyURI.
    pub fn from_string(value: impl Into<String>, ty: Type) -> Self {
        Self { ty, value: AtomicValue::String(value.into()) }
    }

    pub fn boolean(value: bool) -> Self {
        Self { ty: Type::Boolean, value: AtomicValue::Boolean(value) }
    }

    pub fn integer(value: Integer) -> Self {
        Self::from_integer(value, Type::Integer)
    }

    /// A value of integer or one of its subtypes.
    pub fn from_integer(value: Integer, ty: Type) -> Self {
        Self { ty, value: AtomicValue::Integer(value) }
    }

    pub fn decimal(value: Decimal) -> Self {
        Self { ty: Type::Decimal, value: AtomicValue::Decimal(value) }
    }

    pub fn double(value: f64) -> Self {
        Self { ty: Type::Double, value: AtomicValue::Double(value) }
    }

    pub fn float(value: f32) -> Self {
        Self { ty: Type::Float, value: AtomicValue::Float(value) }
    }

    pub fn qname(value: QNameValue) -> Self {
        Self::from_qname(value, Type::QName)
    }

    /// A value of QName or NOTATION.
    pub fn from_qname(value: QNameValue, ty: Type) -> Self {
        Self { ty, value: AtomicValue::QName(value) }
    }

    pub fn ty(&self) -> Type {
        self.ty
    }

    pub fn value(&self) -> &AtomicValue {
        &self.value
    }

    pub fn as_str(&self) -> Option<&str> {
        match &self.value {
            AtomicValue::String(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self.value {
            AtomicValue::Boolean(b) => Some(b),
            _ => None,
        }
    }

    pub fn as_integer(&self) -> Option<&Integer> {
        match &self.value {
            AtomicValue::Integer(i) => Some(i),
            _ => None,
        }
    }

    pub fn as_decimal(&self) -> Option<&Decimal> {
        match &self.value {
            AtomicValue::Decimal(d) => Some(d),
            _ => None,
        }
    }

    pub fn as_double(&self) -> Option<f64> {
        match self.value {
            AtomicValue::Double(d) => Some(d),
            _ => None,
        }
    }

    pub fn as_float(&self) -> Option<f32> {
        match self.value {
            AtomicValue::Float(f) => Some(f),
            _ => None,
        }
    }

    pub fn as_qname(&self) -> Option<&QNameValue> {
        match &self.value {
            AtomicValue::QName(q) => Some(q),
            _ => None,
        }
    }

    /// The canonical form: fn:string of the value.
    pub fn canonical(&self) -> String {
        match &self.value {
            AtomicValue::String(s) => s.clone(),
            AtomicValue::Boolean(b) => b.to_string(),
            AtomicValue::Integer(i) => i.to_string(),
            AtomicValue::Decimal(d) => d.to_string(),
            AtomicValue::Double(d) => format_double(*d),
            AtomicValue::Float(f) => format_float(*f),
            AtomicValue::QName(q) if q.prefix.is_empty() => q.local.clone(),
            AtomicValue::QName(q) => format!("{}:{}", q.prefix, q.local),
        }
    }
}

#[derive(Clone, Debug)]
pub enum Item {
    Node(NodeRef),
    Atomic(Atomic),
}

pub type Sequence = Vec<Item>;

/// XPath 3.1 section 2.4.3; FORG0006 for a sequence that has none.
pub fn effective_boolean_value(sequence: &[Item]) -> Result<bool, XPathError> {
    let a = match sequence.first() {
        None => return Ok(false),
        Some(Item::Node(_)) => return Ok(true),
        Some(Item::Atomic(a)) => a,
    };
    if sequence.len() > 1 {
        return Err(XPathError::new("FORG0006", "a sequence of two or more atomic values has no effective boolean value"));
    }
    match &a.value {
        AtomicValue::Boolean(b) => Ok(*b),
        AtomicValue::String(s) => Ok(!s.is_empty()),
        AtomicValue::Integer(i) => Ok(i.sign() != 0),
        AtomicValue::Decimal(d) => Ok(d.sign() != 0),
        AtomicValue::Double(d) => Ok(*d != 0.0 && !d.is_nan()),
        AtomicValue::Float(f) => Ok(*f != 0.0 && !f.is_nan()),
        AtomicValue::QName(_) => Err(XPathError::new("FORG0006", format!("xs:{} has no effective boolean value", a.ty.local_name()))),
    }
}

/// The typed value of item, appended to out: a node's (untyped: xs:untypedAtomic for documents, elements, attributes
/// and text, xs:string for comments, processing instructions and namespace nodes), an atomic value itself.
pub fn atomize(item: &Item, out: &mut Sequence) {
    match item {
        Item::Atomic(_) => out.push(item.clone()),
        Item::Node(node) => {
            let ty = match node.kind() {
                NodeKind::Comment | NodeKind::ProcessingInstruction | NodeKind::Namespace => Type::String,
                _ => Type::UntypedAtomic,
            };
            out.push(Item::Atomic(Atomic::from_string(node.string_value(), ty)));
        }
    }
}

/// fn:string's value: a node's string value, an atomic value's canonical form.
pub fn string_value(item: &Item) -> String {
    match item {
        Item::Node(node) => node.string_value(),
        Item::Atomic(a) => a.canonical(),
    }
}
