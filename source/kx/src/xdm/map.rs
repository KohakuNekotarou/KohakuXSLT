//! Maps (XDM 3.1 section 2.8.2): entries of an atomic key and a sequence, no two keys the same key (F&O 3.1 section
//! 17.1.1, op:same-key). Entries stay in the order their keys were first added. Immutable once made; a new map is a
//! new value.

use std::collections::HashMap;
use std::fmt;

use super::item::{Atomic, AtomicValue, Sequence, dismantle};
use super::types::Type;
use crate::core::decimal::Decimal;

/// What op:same-key compares of a key: equal keys are the same key.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum MapKey {
    /// xs:string and its subtypes, xs:anyURI, xs:untypedAtomic: by code points.
    Text(String),
    /// A number other than NaN and the infinities: its exact value as a decimal, in canonical form.
    Number(String),
    NaN,
    PositiveInfinity,
    NegativeInfinity,
    Boolean(bool),
    /// xs:QName (false) or xs:NOTATION (true): namespace and local name.
    QName(bool, String, String),
}

/// A double's (or a float's) key: its exact binary value written as a decimal.
fn binary_number_key(v: f64) -> MapKey {
    if v.is_nan() {
        MapKey::NaN
    } else if v == f64::INFINITY {
        MapKey::PositiveInfinity
    } else if v == f64::NEG_INFINITY {
        MapKey::NegativeInfinity
    } else {
        MapKey::Number(Decimal::from_f64(v).map(|d| d.to_string()).unwrap_or_default())
    }
}

fn map_key(a: &Atomic) -> MapKey {
    match a.value() {
        AtomicValue::String(s) => MapKey::Text(s.clone()),
        AtomicValue::Boolean(b) => MapKey::Boolean(*b),
        AtomicValue::Integer(i) => MapKey::Number(Decimal::from(i.clone()).to_string()),
        AtomicValue::Decimal(d) => MapKey::Number(d.to_string()),
        AtomicValue::Double(d) => binary_number_key(*d),
        AtomicValue::Float(f) => binary_number_key(f64::from(*f)),
        AtomicValue::QName(q) => MapKey::QName(a.ty().primitive() == Type::Notation, q.uri.clone(), q.local.clone()),
    }
}

/// op:same-key (F&O 3.1 section 17.1.1): strings, URIs and untyped values by code points; numbers by their exact
/// values (NaN the same key as NaN, positive and negative zero the same key); booleans, QNames and NOTATIONs by
/// deep-equal; values of different kinds never.
pub fn same_key(a: &Atomic, b: &Atomic) -> bool {
    map_key(a) == map_key(b)
}

#[derive(Clone, Default)]
pub struct MapItem {
    entries: Vec<(Atomic, Sequence)>,
    /// Each key's position in entries.
    index: HashMap<MapKey, usize>,
}

impl MapItem {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn size(&self) -> usize {
        self.entries.len()
    }

    /// The value of the entry whose key is the same key as key.
    pub fn get(&self, key: &Atomic) -> Option<&Sequence> {
        self.index.get(&map_key(key)).map(|&i| &self.entries[i].1)
    }

    pub fn contains(&self, key: &Atomic) -> bool {
        self.index.contains_key(&map_key(key))
    }

    /// The entries, in the order their keys were first added.
    pub fn entries(&self) -> impl Iterator<Item = (&Atomic, &Sequence)> {
        self.entries.iter().map(|(k, v)| (k, v))
    }

    /// Adds an entry: when the map has the same key already, that entry takes key and value in its place (true).
    pub fn insert(&mut self, key: Atomic, value: Sequence) -> bool {
        let k = map_key(&key);
        if let Some(&i) = self.index.get(&k) {
            self.entries[i] = (key, value);
            return true;
        }
        self.index.insert(k, self.entries.len());
        self.entries.push((key, value));
        false
    }

    /// Removes the entry whose key is the same key as key (false when there is none); the others keep their order.
    pub fn remove(&mut self, key: &Atomic) -> bool {
        let Some(i) = self.index.remove(&map_key(key)) else {
            return false;
        };
        self.entries.remove(i);
        for position in self.index.values_mut() {
            if *position > i {
                *position -= 1;
            }
        }
        true
    }

    /// The values, taken out (the map is left empty).
    pub(crate) fn take_values(&mut self) -> Vec<Sequence> {
        self.index.clear();
        std::mem::take(&mut self.entries).into_iter().map(|(_, v)| v).collect()
    }
}

impl Drop for MapItem {
    fn drop(&mut self) {
        if !self.entries.is_empty() {
            dismantle(self.take_values());
        }
    }
}

/// The size only: a map may hold maps nested any number of levels deep.
impl fmt::Debug for MapItem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "MapItem({} entries)", self.entries.len())
    }
}
