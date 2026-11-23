//! Arrays (XDM 3.1 section 2.8.4): an ordered list of members, each a sequence. Immutable once made; a new array
//! is a new value - one that shares the members it keeps with the array it was made from, so copying an array
//! costs a reference count per member, never a copy of a value.

use std::fmt;
use std::sync::Arc;

use super::item::{Sequence, dismantle};
use crate::core::error::XPathError;
use crate::core::integer::Integer;

#[derive(Clone, Default)]
pub struct ArrayItem {
    /// The members, each shared with the copies of the array that keep it.
    members: Vec<Arc<Sequence>>,
}

impl ArrayItem {
    pub fn new(members: Vec<Sequence>) -> Self {
        Self { members: members.into_iter().map(Arc::new).collect() }
    }

    /// An array of members shared with other arrays.
    pub fn of_shared(members: Vec<Arc<Sequence>>) -> Self {
        Self { members }
    }

    /// The members, as shared: an array made from them (of_shared) shares them in turn.
    pub fn members(&self) -> &[Arc<Sequence>] {
        &self.members
    }

    pub fn size(&self) -> usize {
        self.members.len()
    }

    /// The member at position (from 1); FOAY0001 when there is none.
    pub fn get(&self, position: &Integer) -> Result<&Sequence, XPathError> {
        position
            .as_i64()
            .and_then(|p| usize::try_from(p).ok())
            .filter(|&p| p >= 1 && p <= self.members.len())
            .map(|p| &*self.members[p - 1])
            .ok_or_else(|| XPathError::new("FOAY0001", format!("there is no member {position} in an array of {} members", self.members.len())))
    }

    /// The members no copy of the array shares any more, taken out (the array is left empty; a shared member is
    /// only released, and its last holder gives it up).
    pub(crate) fn take_members(&mut self) -> Vec<Sequence> {
        std::mem::take(&mut self.members).into_iter().filter_map(|member| Arc::try_unwrap(member).ok()).collect()
    }
}

impl Drop for ArrayItem {
    fn drop(&mut self) {
        if !self.members.is_empty() {
            dismantle(self.take_members());
        }
    }
}

/// The size only: an array may hold arrays nested any number of levels deep.
impl fmt::Debug for ArrayItem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ArrayItem({} members)", self.members.len())
    }
}
