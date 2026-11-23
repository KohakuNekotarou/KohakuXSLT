//! Arrays (XDM 3.1 section 2.8.4): an ordered list of members, each a sequence. Immutable once made; a new array
//! is a new value.

use std::fmt;

use super::item::{Sequence, dismantle};
use crate::core::error::XPathError;
use crate::core::integer::Integer;

#[derive(Clone, Default)]
pub struct ArrayItem {
    members: Vec<Sequence>,
}

impl ArrayItem {
    pub fn new(members: Vec<Sequence>) -> Self {
        Self { members }
    }

    pub fn members(&self) -> &[Sequence] {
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
            .map(|p| &self.members[p - 1])
            .ok_or_else(|| XPathError::new("FOAY0001", format!("there is no member {position} in an array of {} members", self.members.len())))
    }

    /// The members, taken out (the array is left empty).
    pub(crate) fn take_members(&mut self) -> Vec<Sequence> {
        std::mem::take(&mut self.members)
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
