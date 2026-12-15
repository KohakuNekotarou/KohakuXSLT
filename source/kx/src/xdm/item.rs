//! XDM 3.1 values: atomic values, items and sequences. An item is a node, an atomic value, a map, an array or a
//! function.

use std::sync::Arc;

use super::array::ArrayItem;
use super::binary::{format_base64_binary, format_hex_binary};
use super::datetime::{DateTimeValue, format_date_time};
use super::duration::{DurationValue, format_duration};
use super::function::FunctionValue;
use super::map::MapItem;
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
    /// dateTime, dateTimeStamp, date, time and the g types
    DateTime(DateTimeValue),
    /// duration and its subtypes
    Duration(DurationValue),
    /// hexBinary or base64Binary: the octets, shared by the copies of the value
    Binary(Arc<[u8]>),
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

    /// A value of one of the date/time types.
    pub fn date_time(value: DateTimeValue, ty: Type) -> Self {
        Self { ty, value: AtomicValue::DateTime(value) }
    }

    /// A value of duration or one of its subtypes.
    pub fn duration(value: DurationValue, ty: Type) -> Self {
        Self { ty, value: AtomicValue::Duration(value) }
    }

    /// A value of xs:hexBinary or xs:base64Binary.
    pub fn binary(octets: impl Into<Arc<[u8]>>, ty: Type) -> Self {
        Self { ty, value: AtomicValue::Binary(octets.into()) }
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

    pub fn as_date_time(&self) -> Option<&DateTimeValue> {
        match &self.value {
            AtomicValue::DateTime(v) => Some(v),
            _ => None,
        }
    }

    pub fn as_duration(&self) -> Option<&DurationValue> {
        match &self.value {
            AtomicValue::Duration(v) => Some(v),
            _ => None,
        }
    }

    pub fn as_binary(&self) -> Option<&[u8]> {
        match &self.value {
            AtomicValue::Binary(octets) => Some(octets),
            _ => None,
        }
    }

    /// The canonical string, given away: a string's own characters, not a copy.
    pub fn into_canonical(self) -> String {
        match self.value {
            AtomicValue::String(s) => s,
            _ => self.canonical(),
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
            AtomicValue::DateTime(v) => format_date_time(v, self.ty),
            AtomicValue::Duration(v) => format_duration(v, self.ty),
            AtomicValue::Binary(octets) if self.ty == Type::Base64Binary => format_base64_binary(octets),
            AtomicValue::Binary(octets) => format_hex_binary(octets),
        }
    }
}

#[derive(Clone, Debug)]
pub enum Item {
    Node(NodeRef),
    Atomic(Atomic),
    Map(Arc<MapItem>),
    Array(Arc<ArrayItem>),
    Function(Arc<dyn FunctionValue>),
}

pub type Sequence = Vec<Item>;

/// The bytes one item takes in a sequence.
pub const ITEM_BYTES: u64 = std::mem::size_of::<Item>() as u64;

/// The bytes a sequence made holds, roughly: each item, and the characters of each string value (a string, an
/// untypedAtomic, an anyURI ...); a node, map, array or function only its item - what it holds was counted when it
/// was made.
pub fn sequence_bytes(items: &[Item]) -> u64 {
    items
        .iter()
        .map(|item| {
            ITEM_BYTES
                + match item {
                    Item::Atomic(a) => a.as_str().map(str::len).or_else(|| a.as_binary().map(<[u8]>::len)).unwrap_or(0) as u64,
                    _ => 0,
                }
        })
        .sum()
}

/// XPath 3.1 section 2.4.3; FORG0006 for a sequence that has none.
pub fn effective_boolean_value(sequence: &[Item]) -> Result<bool, XPathError> {
    let a = match sequence.first() {
        None => return Ok(false),
        Some(Item::Node(_)) => return Ok(true),
        Some(Item::Atomic(a)) => a,
        Some(Item::Map(_) | Item::Array(_) | Item::Function(_)) => {
            return Err(XPathError::new("FORG0006", "a sequence that starts with a function, map or array has no effective boolean value"));
        }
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
        AtomicValue::QName(_) | AtomicValue::DateTime(_) | AtomicValue::Duration(_) | AtomicValue::Binary(_) => {
            Err(XPathError::new("FORG0006", format!("xs:{} has no effective boolean value", a.ty.local_name())))
        }
    }
}

/// The typed value of item, appended to out (XPath 3.1 section 2.4.2): a node's (untyped: xs:untypedAtomic for
/// documents, elements, attributes and text, xs:string for comments, processing instructions and namespace nodes),
/// an atomic value itself, an array's members atomized in order; FOTY0013 for a map or another function.
pub fn atomize(item: &Item, out: &mut Sequence) -> Result<(), XPathError> {
    match item {
        Item::Atomic(_) => out.push(item.clone()),
        Item::Node(node) => {
            let ty = match node.kind() {
                NodeKind::Comment | NodeKind::ProcessingInstruction | NodeKind::Namespace => Type::String,
                _ => Type::UntypedAtomic,
            };
            out.push(Item::Atomic(Atomic::from_string(node.string_value(), ty)));
        }
        Item::Array(array) => return atomize_array(array, out),
        Item::Map(_) => return Err(XPathError::new("FOTY0013", "a map cannot be atomized")),
        Item::Function(_) => return Err(XPathError::new("FOTY0013", "a function cannot be atomized")),
    }
    Ok(())
}

/// The items of an array's members, in order.
fn member_items(array: &ArrayItem) -> impl Iterator<Item = &Item> {
    array.members().iter().flat_map(|member| member.iter())
}

/// An array's members atomized in order, arrays among them in their turn - a list of our own, not recursion.
fn atomize_array(array: &ArrayItem, out: &mut Sequence) -> Result<(), XPathError> {
    let mut stack = vec![member_items(array)];
    while let Some(top) = stack.last_mut() {
        match top.next() {
            None => {
                stack.pop();
            }
            Some(Item::Array(inner)) => stack.push(member_items(inner)),
            Some(item) => atomize(item, out)?,
        }
    }
    Ok(())
}

/// fn:string's value: a node's string value, an atomic value's canonical form; FOTY0014 for a map, an array or
/// another function.
pub fn string_value(item: &Item) -> Result<String, XPathError> {
    match item {
        Item::Node(node) => Ok(node.string_value()),
        Item::Atomic(a) => Ok(a.canonical()),
        Item::Map(_) => Err(XPathError::new("FOTY0014", "a map has no string value")),
        Item::Array(_) => Err(XPathError::new("FOTY0014", "an array has no string value")),
        Item::Function(_) => Err(XPathError::new("FOTY0014", "a function has no string value")),
    }
}

/// Frees sequences without recursion: an array, a map or a function value that nothing else holds gives what it
/// holds to this loop before it is dropped, so a structure nested any number of levels deep is freed one level at a
/// time. (What another value still holds is only released.)
pub(crate) fn dismantle(mut pending: Vec<Sequence>) {
    while let Some(sequence) = pending.pop() {
        for item in sequence {
            match item {
                Item::Array(mut a) => {
                    if let Some(inner) = Arc::get_mut(&mut a) {
                        pending.extend(inner.take_members());
                    }
                }
                Item::Map(mut m) => {
                    if let Some(inner) = Arc::get_mut(&mut m) {
                        pending.extend(inner.take_values());
                    }
                }
                Item::Function(mut f) => {
                    if let Some(inner) = Arc::get_mut(&mut f) {
                        pending.extend(inner.take_contents());
                    }
                }
                Item::Node(_) | Item::Atomic(_) => {}
            }
        }
    }
}
