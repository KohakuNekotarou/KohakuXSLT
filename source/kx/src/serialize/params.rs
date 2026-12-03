//! Serialization parameters (XSLT and XQuery Serialization 3.1 section 3): their values, read from an
//! output:serialization-parameters element as section 3.1 and the schema of appendix B describe, and the checks of
//! their combinations. The defaults are those of fn:serialize's table (F&O 3.1 section 14.9.1).

use super::encoding::Encoding;
use crate::core::error::XPathError;
use crate::unicode::Form;
use crate::core::xmlchars::{is_name_char, is_ncname};
use crate::tree::{Document, NodeKind, NodeRef, in_scope_bindings};

pub const OUTPUT_NAMESPACE: &str = "http://www.w3.org/2010/xslt-xquery-serialization";

/// The output methods this specification defines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Xml,
    Xhtml,
    Html,
    Text,
    Json,
    Adaptive,
}

impl Method {
    /// The method of that name (with no namespace).
    pub fn from_name(name: &str) -> Option<Method> {
        Some(match name {
            "xml" => Method::Xml,
            "xhtml" => Method::Xhtml,
            "html" => Method::Html,
            "text" => Method::Text,
            "json" => Method::Json,
            "adaptive" => Method::Adaptive,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExpandedName {
    pub uri: String,
    pub local: String,
}

/// The names of the parameters Serialization 3.1 defines, in its order.
pub const PARAMETER_NAMES: [&str; 21] = [
    "allow-duplicate-names",
    "byte-order-mark",
    "cdata-section-elements",
    "doctype-public",
    "doctype-system",
    "encoding",
    "escape-uri-attributes",
    "html-version",
    "include-content-type",
    "indent",
    "item-separator",
    "json-node-output-method",
    "media-type",
    "method",
    "normalization-form",
    "omit-xml-declaration",
    "standalone",
    "suppress-indentation",
    "undeclare-prefixes",
    "use-character-maps",
    "version",
];

#[derive(Clone, Debug)]
pub struct SerializationParams {
    pub allow_duplicate_names: bool,
    pub byte_order_mark: bool,
    pub cdata_section_elements: Vec<ExpandedName>,
    pub doctype_public: Option<String>,
    pub doctype_system: Option<String>,
    pub encoding: String,
    pub escape_uri_attributes: bool,
    pub html_version: Option<f64>,
    pub include_content_type: bool,
    pub indent: bool,
    pub item_separator: Option<String>,
    pub json_node_output_method: Method,
    pub media_type: Option<String>,
    pub method: Method,
    pub normalization_form: String,
    pub omit_xml_declaration: bool,
    /// None: omit.
    pub standalone: Option<bool>,
    pub suppress_indentation: Vec<ExpandedName>,
    pub undeclare_prefixes: bool,
    /// (character, replacement), in the order given.
    pub use_character_maps: Vec<(char, String)>,
    pub version: String,
}

impl Default for SerializationParams {
    fn default() -> Self {
        Self {
            allow_duplicate_names: false,
            byte_order_mark: false,
            cdata_section_elements: Vec::new(),
            doctype_public: None,
            doctype_system: None,
            encoding: "utf-8".into(),
            escape_uri_attributes: true,
            html_version: Some(5.0),
            include_content_type: true,
            indent: false,
            item_separator: None,
            json_node_output_method: Method::Xml,
            media_type: None,
            method: Method::Xml,
            normalization_form: "none".into(),
            omit_xml_declaration: true,
            standalone: None,
            suppress_indentation: Vec::new(),
            undeclare_prefixes: false,
            use_character_maps: Vec::new(),
            version: "1.0".into(),
        }
    }
}

fn invalid(message: impl Into<String>) -> XPathError {
    XPathError::new("SEPM0017", message)
}

/// xs:token's white space: collapsed.
fn collapsed(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn yes_no(name: &str, value: &str) -> Result<bool, XPathError> {
    match collapsed(value).as_str() {
        "yes" | "true" | "1" => Ok(true),
        "no" | "false" | "0" => Ok(false),
        other => Err(invalid(format!("{name}: \"{other}\" is not yes, no, true, false, 1 or 0"))),
    }
}

/// [A-Za-z][A-Za-z0-9._-]* (XML 1.0's EncName).
pub fn is_encoding_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic()) && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// A lexical xs:decimal (white space collapsed).
fn decimal(name: &str, value: &str) -> Result<f64, XPathError> {
    let v = collapsed(value);
    let digits = v.strip_prefix(['+', '-']).unwrap_or(&v);
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    let ok = !(whole.is_empty() && fraction.is_empty()) && whole.bytes().chain(fraction.bytes()).all(|b| b.is_ascii_digit());
    match v.parse::<f64>() {
        Ok(number) if ok => Ok(number),
        _ => Err(invalid(format!("{name}: \"{v}\" is not a decimal"))),
    }
}

/// A QName of the attribute's value (prefix resolved, an unprefixed one in the default namespace, as xs:QName is) or
/// an EQName Q{uri}local.
fn expanded_name(doc: &Document, element: u32, token: &str) -> Option<ExpandedName> {
    if let Some(rest) = token.strip_prefix("Q{") {
        let (uri, local) = rest.split_once('}')?;
        return (!uri.contains('{') && is_ncname(local)).then(|| ExpandedName { uri: uri.to_owned(), local: local.to_owned() });
    }
    let (prefix, local) = token.split_once(':').unwrap_or(("", token));
    if !is_ncname(local) || (token.contains(':') && !is_ncname(prefix)) {
        return None;
    }
    let names = doc.names();
    let bound = in_scope_bindings(doc, element).into_iter().find(|b| names.prefix(b.prefix) == prefix).map(|b| names.uri_text(b.uri).to_owned());
    match bound {
        Some(uri) => Some(ExpandedName { uri, local: local.to_owned() }),
        None if prefix.is_empty() => Some(ExpandedName { uri: String::new(), local: local.to_owned() }),
        None => None,
    }
}

/// method and json-node-output-method: one of the names, Q{}name, or a name with a namespace (an
/// implementation-defined method: this processor has none, SEPM0016).
fn method_value(doc: &Document, element: u32, name: &str, value: &str, json_node: bool) -> Result<Method, XPathError> {
    let v = collapsed(value);
    let plain = v.strip_prefix("Q{").and_then(|r| r.split_once('}')).filter(|(uri, _)| uri.trim().is_empty()).map_or(v.as_str(), |(_, local)| local);
    if let Some(method) = Method::from_name(plain).filter(|m| !json_node || matches!(m, Method::Xml | Method::Xhtml | Method::Html | Method::Text)) {
        return Ok(method);
    }
    // Another method must be named with a namespace: a prefixed QName or Q{uri}local (an unprefixed name is not one,
    // whatever the default namespace).
    let qualified = (v.starts_with("Q{") || v.contains(':')).then(|| expanded_name(doc, element, &v)).flatten();
    match qualified {
        Some(n) if !n.uri.trim().is_empty() => Err(XPathError::new("SEPM0016", format!("{name}: Q{{{}}}{} is not an output method this processor has", n.uri, n.local))),
        _ => Err(invalid(format!("{name}: \"{v}\" is not an output method"))),
    }
}

impl SerializationParams {
    /// The parameters an output:serialization-parameters element gives (section 3.1, the schema of appendix B):
    /// its children in the output namespace, each read from its value attribute; children in other namespaces read
    /// past. SEPM0017 for what the schema does not allow, SEPM0019 for a parameter given twice, SEPM0018 for a
    /// character mapped twice; XPTY0004 for another element.
    pub fn from_element(element: &NodeRef) -> Result<Self, XPathError> {
        let mut params = Self::default();
        params.apply_element(element)?;
        Ok(params)
    }

    /// The parameters an output:serialization-parameters element gives (as from_element reads them) set over self's:
    /// the names of those it gives.
    pub fn apply_element(&mut self, element: &NodeRef) -> Result<Vec<String>, XPathError> {
        if element.kind() != NodeKind::Element || element.namespace_uri() != OUTPUT_NAMESPACE || element.local_name() != "serialization-parameters" {
            return Err(XPathError::new("XPTY0004", "the serialization parameters must be an output:serialization-parameters element"));
        }
        let doc = &element.doc;
        let e = element.index;
        no_attributes_but_namespaced(doc, e, &[])?;
        let mut seen: Vec<(String, String)> = Vec::new();
        let mut c = doc.first_child_of(e);
        while c != Document::NONE {
            match doc.kind_of(c) {
                NodeKind::Element => {
                    let child = NodeRef::node(doc, c);
                    let key = (child.namespace_uri().to_owned(), child.local_name().to_owned());
                    if seen.contains(&key) {
                        return Err(XPathError::new("SEPM0019", format!("the parameter {} is given more than once", key.1)));
                    }
                    if key.0 == OUTPUT_NAMESPACE {
                        self.read(doc, c, &key.1)?;
                    } else if key.0.is_empty() {
                        // The schema's ##other: another namespace, never none.
                        return Err(invalid(format!("{} is in no namespace (a parameter is output:{0})", key.1)));
                    }
                    seen.push(key);
                }
                NodeKind::Text if !doc.text_of(c).trim().is_empty() => return Err(invalid("text is not allowed among the parameters")),
                _ => {}
            }
            c = doc.next_sibling_of(c);
        }
        Ok(seen.into_iter().filter(|(uri, _)| uri == OUTPUT_NAMESPACE).map(|(_, name)| name).collect())
    }

    /// One parameter element of the output namespace.
    fn read(&mut self, doc: &Document, e: u32, name: &str) -> Result<(), XPathError> {
        if name == "use-character-maps" {
            no_attributes_but_namespaced(doc, e, &[])?;
            return self.read_character_maps(doc, e);
        }
        if !PARAMETER_NAMES.contains(&name) {
            return Err(invalid(format!("{name} is not a serialization parameter")));
        }
        no_attributes_but_namespaced(doc, e, &["value"])?;
        if has_content(doc, e) {
            return Err(invalid(format!("{name} must be empty")));
        }
        let value = attribute(doc, e, "value").ok_or_else(|| invalid(format!("{name} has no value attribute")))?;
        self.set_lexical(doc, e, name, value)
    }

    /// Sets the parameter name (one of the 20 that take a lexical value: not use-character-maps) from value as
    /// written on the element e of doc (its QNames resolved by e's namespaces): XSLT's xsl:output attributes and the
    /// parameter document's value attributes. SEPM0017 for a value the parameter does not take.
    pub(crate) fn set_lexical(&mut self, doc: &Document, e: u32, name: &str, value: &str) -> Result<(), XPathError> {
        let names = |value: &str| -> Result<Vec<ExpandedName>, XPathError> {
            value.split_whitespace().map(|t| expanded_name(doc, e, t).ok_or_else(|| invalid(format!("{name}: \"{t}\" is not a QName in scope")))).collect()
        };
        match name {
            "allow-duplicate-names" => self.allow_duplicate_names = yes_no(name, value)?,
            "byte-order-mark" => self.byte_order_mark = yes_no(name, value)?,
            "cdata-section-elements" => self.cdata_section_elements = names(value)?,
            "doctype-public" => {
                let v = collapsed(value);
                if !v.chars().all(|c| c.is_ascii_alphanumeric() || " \r\n\t-'()+,./:=?;!*#@$_%".contains(c)) {
                    return Err(invalid(format!("{name}: \"{v}\" has a character a public identifier cannot")));
                }
                self.doctype_public = Some(v);
            }
            "doctype-system" => {
                if value.contains('\'') && value.contains('"') {
                    return Err(invalid(format!("{name} cannot hold both an apostrophe and a quotation mark")));
                }
                self.doctype_system = Some(value.to_owned());
            }
            "encoding" => {
                let v = collapsed(value);
                if !is_encoding_name(&v) {
                    return Err(invalid(format!("{name}: \"{v}\" is not an encoding name")));
                }
                self.encoding = v;
            }
            "escape-uri-attributes" => self.escape_uri_attributes = yes_no(name, value)?,
            "html-version" => self.html_version = Some(decimal(name, value)?),
            "include-content-type" => self.include_content_type = yes_no(name, value)?,
            "indent" => self.indent = yes_no(name, value)?,
            "item-separator" => self.item_separator = Some(value.to_owned()),
            "json-node-output-method" => self.json_node_output_method = method_value(doc, e, name, value, true)?,
            "media-type" => self.media_type = Some(collapsed(value)),
            "method" => self.method = method_value(doc, e, name, value, false)?,
            "normalization-form" => {
                let v = collapsed(value);
                if v.is_empty() || !v.chars().all(is_name_char) {
                    return Err(invalid(format!("{name}: \"{v}\" is not an NMTOKEN")));
                }
                self.normalization_form = v;
            }
            "omit-xml-declaration" => self.omit_xml_declaration = yes_no(name, value)?,
            "standalone" => {
                self.standalone = match collapsed(value).as_str() {
                    "omit" => None,
                    _ => Some(yes_no(name, value)?),
                }
            }
            "suppress-indentation" => self.suppress_indentation = names(value)?,
            "undeclare-prefixes" => self.undeclare_prefixes = yes_no(name, value)?,
            _ => self.version = collapsed(value), // "version", the last of the names
        }
        Ok(())
    }

    /// use-character-maps: output:character-map children, each a character and its map-string; other namespaces'
    /// elements read past.
    fn read_character_maps(&mut self, doc: &Document, e: u32) -> Result<(), XPathError> {
        let mut maps: Vec<(char, String)> = Vec::new();
        let mut c = doc.first_child_of(e);
        while c != Document::NONE {
            match doc.kind_of(c) {
                NodeKind::Element => {
                    let names = doc.names();
                    let fp = doc.name_of(c).fp;
                    if names.uri(fp) == OUTPUT_NAMESPACE {
                        if names.local(fp) != "character-map" {
                            return Err(invalid(format!("{} is not allowed in use-character-maps", names.local(fp))));
                        }
                        no_attributes_but_namespaced(doc, c, &["character", "map-string"])?;
                        if has_content(doc, c) {
                            return Err(invalid("character-map must be empty"));
                        }
                        if let Some(character) = attribute(doc, c, "character") {
                            let mut chars = character.chars();
                            let (Some(ch), None) = (chars.next(), chars.next()) else {
                                return Err(invalid(format!("character-map: \"{character}\" is not one character")));
                            };
                            if maps.iter().any(|(m, _)| *m == ch) {
                                return Err(XPathError::new("SEPM0018", format!("the character {ch} is mapped more than once")));
                            }
                            maps.push((ch, attribute(doc, c, "map-string").unwrap_or_default().to_owned()));
                        }
                    }
                }
                NodeKind::Text if !doc.text_of(c).trim().is_empty() => return Err(invalid("text is not allowed in use-character-maps")),
                _ => {}
            }
            c = doc.next_sibling_of(c);
        }
        self.use_character_maps = maps;
        Ok(())
    }

    /// The requested HTML version (section 7.4.1): html-version, or else version.
    /// The normalization form the characters of text and attribute nodes are put in (section 5.1.9): None for none
    /// (and a value check refuses); fully-normalized is NFC, with fully_normalized's check of the starts.
    pub fn normalization(&self) -> Option<Form> {
        match self.normalization_form.as_str() {
            "NFC" | "fully-normalized" => Some(Form::Nfc),
            "NFD" => Some(Form::Nfd),
            "NFKC" => Some(Form::Nfkc),
            "NFKD" => Some(Form::Nfkd),
            _ => None,
        }
    }

    /// Whether no text or attribute value the xml, xhtml and html methods write may start with a composing
    /// character (SERE0012).
    pub fn fully_normalized(&self) -> bool {
        self.normalization_form == "fully-normalized"
    }

    pub fn requested_html_version(&self) -> f64 {
        self.html_version.unwrap_or_else(|| self.version.trim().parse().unwrap_or(5.0))
    }

    /// The checks of the parameters' values and combinations the output method makes (sections 5-10, appendix C).
    pub fn check(&self) -> Result<(), XPathError> {
        if self.omit_xml_declaration && matches!(self.method, Method::Xml | Method::Xhtml) {
            if self.standalone.is_some() {
                return Err(XPathError::new("SEPM0009", "standalone needs the XML declaration that omit-xml-declaration omits"));
            }
            if self.version != "1.0" && self.doctype_system.is_some() {
                return Err(XPathError::new("SEPM0009", "a version other than 1.0 with doctype-system needs the XML declaration"));
            }
        }
        if matches!(self.method, Method::Xml | Method::Xhtml) {
            if !matches!(self.version.as_str(), "1.0" | "1.1") {
                return Err(XPathError::new("SESU0013", format!("XML {} is not supported (1.0 and 1.1 are)", self.version)));
            }
            if self.undeclare_prefixes && self.version == "1.0" {
                return Err(XPathError::new("SEPM0010", "prefixes cannot be undeclared in XML 1.0"));
            }
        }
        if self.method == Method::Html {
            let v = self.requested_html_version();
            if !(1.0..=5.0).contains(&v) {
                return Err(XPathError::new("SESU0013", format!("HTML {v} is not supported (1.0 to 5.0 are)")));
            }
        }
        Encoding::from_name(&self.encoding)?;
        if !matches!(self.normalization_form.as_str(), "none" | "NFC" | "NFD" | "NFKC" | "NFKD" | "fully-normalized") {
            return Err(XPathError::new("SESU0011", format!("the normalization form {} is not supported (none, NFC, NFD, NFKC, NFKD and fully-normalized are)", self.normalization_form)));
        }
        Ok(())
    }
}

/// The value of element's no-namespace attribute local.
fn attribute<'a>(doc: &'a Document, element: u32, local: &str) -> Option<&'a str> {
    let names = doc.names();
    let first = doc.first_attribute_of(element);
    (first..first + doc.attribute_count_of(element)).find(|&a| {
        let n = doc.attribute_name(a);
        names.uri(n.fp).is_empty() && names.local(n.fp) == local
    })
    .map(|a| doc.attribute_value(a))
}

/// SEPM0017 for an attribute in no namespace that is not among allowed.
fn no_attributes_but_namespaced(doc: &Document, element: u32, allowed: &[&str]) -> Result<(), XPathError> {
    let names = doc.names();
    let first = doc.first_attribute_of(element);
    for a in first..first + doc.attribute_count_of(element) {
        let n = doc.attribute_name(a);
        if names.uri(n.fp).is_empty() && !allowed.contains(&names.local(n.fp)) {
            return Err(invalid(format!("the attribute {} is not allowed here", names.local(n.fp))));
        }
    }
    Ok(())
}

/// Whether element has children the schema's empty content does not allow (elements or text; comments and
/// processing instructions are not content).
fn has_content(doc: &Document, element: u32) -> bool {
    let mut c = doc.first_child_of(element);
    while c != Document::NONE {
        if matches!(doc.kind_of(c), NodeKind::Element | NodeKind::Text) {
            return true;
        }
        c = doc.next_sibling_of(c);
    }
    false
}
