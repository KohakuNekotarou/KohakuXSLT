//! The compiled form of a stylesheet: its declarations, and each sequence constructor as a list of instructions
//! (a tree: an instruction holds the sequence constructors inside it). Immutable once compiled.

use std::sync::Arc;

use crate::serialize::SerializationParams;
use crate::xdm::item::QNameValue;
use crate::xml::NamespaceDecl;
use crate::xpath::CompiledXPath;

/// A compiled stylesheet.
pub struct Stylesheet {
    pub(crate) templates: Vec<Template>,
    /// The template a simplified stylesheet (a literal result element as the stylesheet) makes.
    pub(crate) simplified: Option<usize>,
    /// The unnamed output definition (XSLT's defaults where xsl:output says nothing).
    pub(crate) output: SerializationParams,
    /// Whether xsl:output gave the method (else it follows the result's first element, section 26.1).
    pub(crate) output_method_given: bool,
    pub(crate) base_uri: String,
}

impl Stylesheet {
    /// The named template of that expanded name.
    pub(crate) fn named(&self, name: &QNameValue) -> Option<&Template> {
        self.templates.iter().find(|t| t.name.as_ref().is_some_and(|n| n.uri == name.uri && n.local == name.local))
    }
}

pub(crate) struct Template {
    pub name: Option<QNameValue>,
    pub body: Body,
    /// The local variables' slots the body needs.
    pub frame_size: usize,
}

/// A sequence constructor.
pub(crate) type Body = Vec<Instr>;

pub(crate) enum Instr {
    /// A text node of the stylesheet, or xsl:text.
    Text(String),
    ValueOf { select: Option<Expr>, body: Body, separator: Option<Avt> },
    Sequence(Expr),
    /// A literal result element: its name, the namespace nodes it copies, its attributes.
    Element { name: OutName, namespaces: Vec<NamespaceDecl>, attributes: Vec<(OutName, Avt)>, body: Body },
}

/// A name a result node is given.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OutName {
    pub prefix: String,
    pub uri: String,
    pub local: String,
}

/// An XPath expression of the stylesheet: compiled, and for each of its external variables (StaticContext::variables
/// in the order vars has) the XSLT variable that gives the value.
pub(crate) struct Expr {
    pub xpath: Arc<CompiledXPath>,
    pub vars: Vec<VarRef>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum VarRef {
    /// A slot of the frame of the template or function being evaluated.
    Local(usize),
}

/// An attribute value template: fixed parts and expressions (section 5.6).
pub(crate) struct Avt(pub Vec<AvtPart>);

pub(crate) enum AvtPart {
    Text(String),
    Expr(Expr),
}
