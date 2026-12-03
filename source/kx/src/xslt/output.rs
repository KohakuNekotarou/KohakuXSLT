//! xsl:output (XSLT 3.0 section 26): the unnamed output definition's attributes read into SerializationParams
//! (over XSLT's defaults); XTSE0020 for a value an attribute does not take, XTSE0090 for an attribute xsl:output
//! does not have.

use crate::core::error::XPathError;
use crate::serialize::SerializationParams;
use crate::serialize::params::PARAMETER_NAMES;
use crate::tree::Document;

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
                params.set_lexical(doc, e, n, value).map_err(|err| if err.code == "SEPM0017" { XPathError::new("XTSE0020", err.message) } else { err })?;
                if n == "method" {
                    *method_given = true;
                }
            }
            _ => return Err(XPathError::new("XTSE0090", format!("xsl:output has no attribute {name}"))),
        }
    }
    Ok(())
}
