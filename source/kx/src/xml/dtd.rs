//! What the parser keeps from a document's DTD (internal and external subsets): entity declarations and
//! attribute-list declarations. Element and notation declarations are read and dropped: a non-validating parser
//! needs nothing from them.

use std::collections::HashMap;
use std::rc::Rc;

#[derive(Clone, Debug, Default)]
pub struct EntityDecl {
    /// The replacement text of an internal entity.
    pub value: Rc<str>,
    pub external: bool,
    /// External with NDATA.
    pub unparsed: bool,
    pub system_id: String,
    pub public_id: String,
    pub notation: String,
    /// The URI of the document or external text it was declared in.
    pub base_uri: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttributeType {
    CData,
    Id,
    IdRef,
    IdRefs,
    /// ENTITY, ENTITIES, NMTOKEN, NMTOKENS, NOTATION or an enumeration.
    Tokenized,
}

#[derive(Clone, Debug)]
pub struct AttributeDecl {
    pub name: String,
    pub kind: AttributeType,
    /// A default value, #FIXED or not.
    pub has_default: bool,
    /// Normalized as CDATA when declared.
    pub default_value: String,
}

#[derive(Debug, Default)]
pub struct DtdModel {
    pub general_entities: HashMap<String, EntityDecl>,
    pub parameter_entities: HashMap<String, EntityDecl>,
    /// By element name.
    pub attribute_lists: HashMap<String, Vec<AttributeDecl>>,
    /// The elements declared, by name: whether the first declaration gives element content (children only - not
    /// EMPTY, ANY or mixed content).
    pub elements: HashMap<String, bool>,
}

impl DtdModel {
    /// The declaration of attribute `attr` on `element`.
    pub fn find_attribute(&self, element: &str, attr: &str) -> Option<&AttributeDecl> {
        self.attribute_lists.get(element)?.iter().find(|d| d.name == attr)
    }
}

/// The extra normalization of a non-CDATA attribute value (XML 1.0 section 3.3.3): leading and trailing spaces
/// dropped, every run of spaces made one space.
pub fn normalize_tokenized(cdata_normalized: &str) -> String {
    let mut out = String::with_capacity(cdata_normalized.len());
    let mut pending_space = false;
    for c in cdata_normalized.chars() {
        if c == ' ' {
            pending_space = !out.is_empty();
            continue;
        }
        if pending_space {
            out.push(' ');
            pending_space = false;
        }
        out.push(c);
    }
    out
}

/// What the document type declaration said, for the parts of XPath that need it (unparsed-entity-uri).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DtdInfo {
    pub has_doctype: bool,
    pub has_external_subset: bool,
    pub root_name: String,
    pub system_id: String,
    pub public_id: String,
    pub unparsed_entities: Vec<UnparsedEntity>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnparsedEntity {
    pub name: String,
    pub system_id: String,
    pub public_id: String,
    pub notation: String,
    /// The system identifier made absolute against the URI of the entity that declares it (XML 1.0 section 4.2.2);
    /// as written when that entity has no absolute URI.
    pub uri: String,
}
