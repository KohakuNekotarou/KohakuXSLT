//! xsl:output (XSLT 3.0 section 26): the output definitions, the unnamed one read into SerializationParams (over
//! XSLT's defaults); XTSE0020 for a value an attribute does not take (XTSE1570 for method), XTSE0090 for an attribute
//! xsl:output does not have, XTSE1560 for declarations of one definition that disagree.

use super::compile::{Compiler, static_error, xslt_output_defaults};
use crate::core::error::XPathError;
use crate::serialize::SerializationParams;
use crate::serialize::params::PARAMETER_NAMES;
use crate::tree::Document;
use crate::xdm::item::QNameValue;

/// One xsl:output declaration: its import precedence, its module and element, and its attributes in no namespace (as
/// its shadow attributes make them).
pub(super) struct OutputDecl {
    pub(super) precedence: u32,
    pub(super) module: usize,
    pub(super) element: u32,
    pub(super) attributes: Vec<(String, String)>,
}

/// The attributes whose values the declarations of a definition put together instead of agreeing on (section 26).
const GATHERED: &[&str] = &["cdata-section-elements", "suppress-indentation", "use-character-maps"];

/// The attributes of xsl:output that are not serialization parameters.
const NOT_PARAMETERS: &[&str] =
    &["name", "default-collation", "default-mode", "default-validation", "exclude-result-prefixes", "expand-text", "extension-element-prefixes", "use-when", "xpath-default-namespace"];

/// A value as the declarations are compared by: past its whitespace, a boolean's spellings as one.
fn compared(value: &str) -> &str {
    match value.trim() {
        "yes" | "true" | "1" => "yes",
        "no" | "false" | "0" => "no",
        v => v,
    }
}

impl Compiler {
    /// The output definitions (section 26): the declarations of each name, and the unnamed ones. Each declaration is
    /// checked; within a definition an attribute takes the value of the declarations of the highest import
    /// precedence that give it (XTSE1560 when they give different values), and cdata-section-elements and
    /// suppress-indentation take the names of all of them. The unnamed definition is read into params (method_given:
    /// whether it gives a method); a named one waits for xsl:result-document.
    pub(super) fn output_definitions(&mut self, decls: &[OutputDecl], params: &mut SerializationParams, method_given: &mut bool) -> Result<(), XPathError> {
        let mut definitions: Vec<(Option<QNameValue>, Vec<&OutputDecl>)> = Vec::new();
        for d in decls {
            self.enter(d.module);
            read_output(&self.doc, d.element, &d.attributes, &mut xslt_output_defaults(), &mut false)?;
            let name = d.attributes.iter().find(|(n, _)| n == "name").map(|(_, v)| self.qname(d.element, v)).transpose()?;
            let same = |n: &Option<QNameValue>| match (n, &name) {
                (Some(a), Some(b)) => a.uri == b.uri && a.local == b.local,
                (None, None) => true,
                _ => false,
            };
            match definitions.iter_mut().find(|(n, _)| same(n)) {
                Some((_, members)) => members.push(d),
                None => definitions.push((name, vec![d])),
            }
        }
        for (name, members) in &definitions {
            // Each attribute's value: (attribute, declaration, precedence, whether another of that precedence differs).
            let mut chosen: Vec<(&str, &OutputDecl, &str, bool)> = Vec::new();
            for d in members {
                for (attribute, value) in &d.attributes {
                    if GATHERED.contains(&attribute.as_str()) || NOT_PARAMETERS.contains(&attribute.as_str()) {
                        continue;
                    }
                    match chosen.iter_mut().find(|c| c.0 == attribute) {
                        None => chosen.push((attribute, d, value, false)),
                        Some(c) if d.precedence > c.1.precedence => *c = (attribute, d, value, false),
                        Some(c) if d.precedence == c.1.precedence && compared(c.2) != compared(value) => c.3 = true,
                        Some(_) => {}
                    }
                }
            }
            if let Some(c) = chosen.iter().find(|c| c.3) {
                let which = name.as_ref().map_or_else(|| "the unnamed output definition".to_owned(), |n| format!("the output definition {}", n.local));
                return Err(static_error("XTSE1560", format!("two xsl:output declarations of {which} give {} different values", c.0)));
            }
            if name.is_some() {
                continue;
            }
            for (attribute, d, value, _) in &chosen {
                self.enter(d.module);
                read_output(&self.doc, d.element, &[((*attribute).to_owned(), (*value).to_owned())], params, method_given)?;
            }
            for d in members {
                for (attribute, value) in d.attributes.iter().filter(|(a, _)| GATHERED.contains(&a.as_str())) {
                    self.enter(d.module);
                    let mut one = xslt_output_defaults();
                    read_output(&self.doc, d.element, &[(attribute.clone(), value.clone())], &mut one, &mut false)?;
                    params.cdata_section_elements.append(&mut one.cdata_section_elements);
                    params.suppress_indentation.append(&mut one.suppress_indentation);
                }
            }
        }
        Ok(())
    }
}

/// Reads the attributes in no namespace of the xsl:output element e (as its shadow attributes make them) into params
/// (method_given: whether method was among them). An attribute of another namespace is the implementation's to read,
/// or to set aside.
pub(crate) fn read_output(doc: &Document, e: u32, attributes: &[(String, String)], params: &mut SerializationParams, method_given: &mut bool) -> Result<(), XPathError> {
    const STANDARD: &[&str] =
        &["default-collation", "default-mode", "default-validation", "exclude-result-prefixes", "expand-text", "extension-element-prefixes", "use-when", "xpath-default-namespace"];
    for (name, value) in attributes {
        let (name, value) = (name.as_str(), value.as_str());
        match name {
            "name" | "build-tree" | "parameter-document" => {}
            s if STANDARD.contains(&s) => {}
            "use-character-maps" => return Err(XPathError::new("KXNI0001", "xsl:output use-character-maps is not implemented yet")),
            n if PARAMETER_NAMES.contains(&n) => {
                params.set_lexical(doc, e, n, value).map_err(|err| if err.code == "SEPM0017" { XPathError::new(if n == "method" { "XTSE1570" } else { "XTSE0020" }, err.message) } else { err })?;
                if n == "method" {
                    *method_given = true;
                }
            }
            _ => return Err(XPathError::new("XTSE0090", format!("xsl:output has no attribute {name}"))),
        }
    }
    Ok(())
}
