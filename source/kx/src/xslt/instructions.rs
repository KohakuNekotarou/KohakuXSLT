//! The compiled form of a stylesheet: its declarations, and each sequence constructor as a list of instructions
//! (a tree: an instruction holds the sequence constructors inside it). Immutable once compiled.

use std::sync::Arc;

use crate::serialize::SerializationParams;
use crate::xdm::item::QNameValue;
use crate::xml::NamespaceDecl;
use crate::xpath::CompiledXPath;
use crate::xpath::sequence_types::SeqTypeC;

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
    /// A text value template (expand-text="yes", section 5.6.2).
    TextTemplate(Avt),
    ValueOf(Content),
    Sequence(Expr),
    /// A literal result element: its name, the namespace nodes it copies, its attributes.
    Element { name: OutName, namespaces: Vec<NamespaceDecl>, attributes: Vec<(OutName, Avt)>, body: Body },
    If { test: Expr, body: Body },
    Choose { whens: Vec<(Expr, Body)>, otherwise: Option<Body> },
    ForEach { select: Expr, body: Body },
    /// xsl:variable: its value goes to a slot of the frame.
    Variable { slot: usize, value: Value },
    CopyOf { select: Expr, copy_namespaces: bool },
    Copy { select: Option<Expr>, copy_namespaces: bool, body: Body },
    /// xsl:element: the name (and namespace) value templates, and the namespaces in scope to resolve a prefix by.
    ComputedElement { name: Avt, namespace: Option<Avt>, bindings: Vec<(String, String)>, body: Body },
    ComputedAttribute { name: Avt, namespace: Option<Avt>, bindings: Vec<(String, String)>, value: Content },
    Comment(Content),
    ProcessingInstruction { name: Avt, value: Content },
    Namespace { name: Avt, value: Content },
    Document(Body),
    Message { value: Content, terminate: Option<Avt>, error_code: Option<Avt>, bindings: Vec<(String, String)> },
}

/// What simple content is made of (section 5.7.2): select's value, or the sequence constructor's, joined by the
/// separator (when it is absent: a space for select, nothing for content).
pub(crate) struct Content {
    pub select: Option<Expr>,
    pub body: Body,
    pub separator: Option<Avt>,
}

/// A variable's value (section 9.3): select's, or the content's (a temporary tree without as), converted to as.
pub(crate) struct Value {
    pub select: Option<Expr>,
    pub body: Body,
    pub as_type: Option<SeqTypeC>,
    pub base_uri: String,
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
