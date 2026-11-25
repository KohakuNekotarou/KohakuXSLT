//! A document's IDs and IDREFs, for fn:id, fn:element-with-id and fn:idref: which element has an ID, and which
//! attributes refer to one. Untyped documents have them from the DTD (attributes declared ID, IDREF or IDREFS) and
//! from xml:id; no element is ever an ID itself. Built once, on first use, in one pass over the attributes - no more
//! work than reading the document was - so each call afterwards looks its tokens up.

use std::collections::HashMap;

use super::document::Document;
use crate::xml::{ATTR_IS_ID, ATTR_IS_IDREFS};

#[derive(Debug, Default)]
pub struct IdIndex {
    /// An ID value: the first element, in document order, with an ID attribute of that value.
    ids: HashMap<Box<str>, u32>,
    /// An IDREF token: the IDREF and IDREFS attributes whose value holds it, in document order.
    idrefs: HashMap<Box<str>, Vec<u32>>,
}

fn is_xml_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r')
}

impl IdIndex {
    pub(crate) fn build(doc: &Document) -> Self {
        let mut index = Self::default();
        // The attributes are held in document order: an element's run after its predecessors'.
        for (a, entry) in doc.attributes.iter().enumerate() {
            let a = a as u32;
            let value = doc.attribute_value(a);
            if entry.flags & ATTR_IS_ID != 0 {
                index.ids.entry(value.into()).or_insert(entry.element);
            }
            if entry.flags & ATTR_IS_IDREFS != 0 {
                for token in value.split(is_xml_space).filter(|t| !t.is_empty()) {
                    let attributes = index.idrefs.entry(token.into()).or_default();
                    if attributes.last() != Some(&a) {
                        attributes.push(a);
                    }
                }
            }
        }
        index
    }

    /// The element whose ID is id (the first, when several are).
    pub fn element_with_id(&self, id: &str) -> Option<u32> {
        self.ids.get(id).copied()
    }

    /// The attributes whose IDREF or IDREFS value holds id, in document order.
    pub fn attributes_referring_to(&self, id: &str) -> &[u32] {
        self.idrefs.get(id).map_or(&[], Vec::as_slice)
    }
}
