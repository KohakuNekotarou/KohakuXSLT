//! Maps (XDM 3.1 section 2.8.2): entries of an atomic key and a sequence, no two keys the same key (F&O 3.1 section
//! 17.1.1, op:same-key). Entries stay in the order their keys were first added. Immutable once made; a new map is a
//! new value - a copy that shares the entries it keeps with the map it was made from, so copying a map costs a
//! reference count per entry, never a copy of a value.

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

use super::item::{Atomic, AtomicValue, Sequence, dismantle};
use super::types::Type;
use crate::core::decimal::Decimal;

/// What op:same-key compares of a key: equal keys are the same key. Its text is shared, so the index of a copied
/// map is copied without copying text.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum MapKey {
    /// xs:string and its subtypes, xs:anyURI, xs:untypedAtomic: by code points.
    Text(Arc<str>),
    /// A number whose exact value is an integer an i64 holds, of any numeric type.
    Int(i64),
    /// Any other number but NaN and the infinities: its exact value as a decimal, in canonical form.
    Number(Arc<str>),
    NaN,
    PositiveInfinity,
    NegativeInfinity,
    Boolean(bool),
    /// xs:QName (false) or xs:NOTATION (true): namespace and local name.
    QName(bool, Arc<str>, Arc<str>),
    /// A date/time value: its primitive type, whether it has a timezone, and its starting instant (a value without
    /// a timezone taken as UTC: two such values compare the same whatever the implicit timezone is).
    DateTime(Type, bool, i128, Arc<str>),
    /// A duration of any of the three types: its months and its seconds (P0M is the same key as PT0S).
    Duration(i64, Arc<str>),
    /// xs:hexBinary (false) or xs:base64Binary (true): the octets (the two types are never the same key).
    Binary(bool, Arc<[u8]>),
}

/// 2^63: the integers an i64 holds are those at least -2^63 and less than this.
const I64_LIMIT: f64 = 9_223_372_036_854_775_808.0;

/// A double's (or a float's) key: its exact binary value - an integer an i64 holds, or written as a decimal.
fn binary_number_key(v: f64) -> MapKey {
    if v.is_nan() {
        MapKey::NaN
    } else if v == f64::INFINITY {
        MapKey::PositiveInfinity
    } else if v == f64::NEG_INFINITY {
        MapKey::NegativeInfinity
    } else if v.fract() == 0.0 && (-I64_LIMIT..I64_LIMIT).contains(&v) {
        MapKey::Int(v as i64) // exact: an integral value in range (-0.0 is 0)
    } else {
        MapKey::Number(Decimal::from_f64(v).map(|d| d.to_string()).unwrap_or_default().into())
    }
}

/// A decimal's key: an integer an i64 holds, or its canonical form.
fn decimal_key(d: &Decimal) -> MapKey {
    if d.is_integer()
        && let Some(v) = d.to_integer().as_i64()
    {
        return MapKey::Int(v);
    }
    MapKey::Number(d.to_string().into())
}

fn map_key(a: &Atomic) -> MapKey {
    match a.value() {
        AtomicValue::String(s) => MapKey::Text(s.as_str().into()),
        AtomicValue::Boolean(b) => MapKey::Boolean(*b),
        AtomicValue::Integer(i) => match i.as_i64() {
            Some(v) => MapKey::Int(v),
            None => MapKey::Number(Decimal::from(i.clone()).to_string().into()),
        },
        AtomicValue::Decimal(d) => decimal_key(d),
        AtomicValue::Double(d) => binary_number_key(*d),
        AtomicValue::Float(f) => binary_number_key(f64::from(*f)),
        AtomicValue::QName(q) => MapKey::QName(a.ty().primitive() == Type::Notation, q.uri.as_str().into(), q.local.as_str().into()),
        AtomicValue::DateTime(v) => {
            let instant = v.instant(0);
            MapKey::DateTime(a.ty().primitive(), v.timezone.is_some(), instant.seconds, instant.fraction.to_string().into())
        }
        AtomicValue::Duration(v) => MapKey::Duration(v.months, v.seconds.to_string().into()),
        AtomicValue::Binary(octets) => MapKey::Binary(a.ty() == Type::Base64Binary, octets.clone()),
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
    /// The entries, each shared with the copies of the map that keep it.
    entries: Vec<Arc<(Atomic, Sequence)>>,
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
        self.entries.iter().map(|entry| (&entry.0, &entry.1))
    }

    /// Adds an entry: when the map has the same key already, that entry takes key and value in its place (true).
    pub fn insert(&mut self, key: Atomic, value: Sequence) -> bool {
        self.insert_shared(Arc::new((key, value)))
    }

    /// The entries as they are shared: an entry insert_shared adds to another map is shared by both.
    pub(crate) fn shared_entries(&self) -> &[Arc<(Atomic, Sequence)>] {
        &self.entries
    }

    /// insert, of an entry shared with another map.
    pub(crate) fn insert_shared(&mut self, entry: Arc<(Atomic, Sequence)>) -> bool {
        let k = map_key(&entry.0);
        if let Some(&i) = self.index.get(&k) {
            self.entries[i] = entry;
            return true;
        }
        self.index.insert(k, self.entries.len());
        self.entries.push(entry);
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

    /// A copy without the entries whose keys are the same keys as any of keys (keys it does not have are ignored),
    /// the others in their order - one pass over the map, however many keys; None when it has none of them.
    pub fn without<'k>(&self, keys: impl IntoIterator<Item = &'k Atomic>) -> Option<MapItem> {
        let mut removed = vec![false; self.entries.len()];
        let mut any = false;
        for key in keys {
            if let Some(&i) = self.index.get(&map_key(key)) {
                removed[i] = true;
                any = true;
            }
        }
        if !any {
            return None;
        }
        let mut position = vec![0; self.entries.len()];
        let mut entries = Vec::with_capacity(self.entries.len());
        for (i, entry) in self.entries.iter().enumerate() {
            if !removed[i] {
                position[i] = entries.len();
                entries.push(entry.clone());
            }
        }
        let index = self.index.iter().filter(|&(_, &i)| !removed[i]).map(|(k, &i)| (k.clone(), position[i])).collect();
        Some(MapItem { entries, index })
    }

    /// The values of the entries no copy of the map shares any more, taken out (the map is left empty; a shared
    /// entry is only released, and its last holder gives its value up).
    pub(crate) fn take_values(&mut self) -> Vec<Sequence> {
        self.index.clear();
        std::mem::take(&mut self.entries).into_iter().filter_map(|entry| Arc::try_unwrap(entry).ok().map(|(_, v)| v)).collect()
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
