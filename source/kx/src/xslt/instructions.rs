//! The compiled form of a stylesheet: its declarations, and each sequence constructor as a list of instructions
//! (a tree: an instruction holds the sequence constructors inside it). Immutable once compiled.

use std::sync::Arc;

use super::patterns::Pattern;
use super::sort::SortKey;
use crate::serialize::SerializationParams;
use crate::xdm::item::QNameValue;
use crate::xml::NamespaceDecl;
use crate::xpath::CompiledXPath;
use crate::xpath::sequence_types::SeqTypeC;

/// A compiled stylesheet.
pub struct Stylesheet {
    pub(crate) templates: Vec<Template>,
    /// The named templates that can be the initial template (section 2.3.4) - the public and final ones: each name
    /// with its template of the highest import precedence.
    pub(crate) template_names: Vec<(QNameValue, usize)>,
    /// Whether a template is named xsl:initial-template and cannot be the initial template: the error when there is
    /// no global context item to apply templates to instead (XTDE0040, section 2.3.4).
    pub(crate) private_initial_template: bool,
    /// The template a simplified stylesheet (a literal result element as the stylesheet) makes.
    pub(crate) simplified: Option<usize>,
    /// The unnamed output definition (XSLT's defaults where xsl:output says nothing).
    pub(crate) output: SerializationParams,
    /// Whether xsl:output gave the method (else it follows the result's first element, section 26.1).
    pub(crate) output_method_given: bool,
    /// The named output definitions (section 26), for xsl:result-document's format.
    pub(crate) named_outputs: Vec<(QNameValue, super::eval::OutputFormat)>,
    /// Whether html in the XHTML namespace as the result's first element makes the default method xhtml: not when
    /// the principal stylesheet module's outermost element has the version 1.0 (section 26.1).
    pub(crate) xhtml_by_default: bool,
    /// Whether xsl:evaluate is there (CompileOptions::dynamic_evaluation).
    pub(crate) dynamic_evaluation: bool,
    /// Whether an expression or pattern of the stylesheet may call fn:has-children (its text names it): a document
    /// read as a stream is then read with the cursor looking ahead, so that a spine says whether its node has
    /// children (StreamCursor::look_ahead).
    pub(crate) looks_ahead: bool,
    /// CompileOptions::allow_transform.
    pub(crate) allow_transform: bool,
    /// Whether the raw result is made a tree (section 2.3.6): the unnamed output definition's build-tree, else yes
    /// but for the json and adaptive methods.
    pub(crate) build_tree: bool,
    pub(crate) base_uri: String,
    /// The template rules, in declaration order (a union pattern without a priority is one rule per alternative).
    pub(crate) rules: Vec<Rule>,
    /// The modes, the unnamed one first: each with its rules, the one to choose first first.
    pub(crate) modes: Vec<Mode>,
    /// The stylesheet's default mode ([xsl:]default-mode on its outermost element).
    pub(crate) default_mode: usize,
    /// The modes' names, in the order of modes (None: the unnamed mode).
    pub(crate) mode_names: Vec<Option<QNameValue>>,
    pub(crate) globals: Vec<Global>,
    pub(crate) functions: Vec<Function>,
    /// xsl:global-context-item (section 3.5.6): whether a global context item is wanted, and its type.
    pub(crate) global_context: (ContextUse, Option<SeqTypeC>),
    /// xsl:strip-space and xsl:preserve-space (section 4.4.2).
    pub(crate) space: Arc<super::strip::SpaceRules>,
    /// The attribute sets (section 10.2), as [xsl:]use-attribute-sets refers to them.
    pub(crate) attribute_sets: Vec<AttributeSet>,
    /// The keys (section 20.2), as fn:key names them.
    pub(crate) keys: Vec<super::keys::KeyDef>,
    /// The accumulators (section 18.2), as the accumulator functions name them.
    pub(crate) accumulators: Vec<super::accumulators::Accumulator>,
    /// What is local to each library package (section 3.5.5).
    pub(crate) libraries: Vec<LibraryLocal>,
    /// Where among functions the body of each function declaration that a lookup by name in a library package is
    /// bound to stands (section 3.5.3.6).
    pub(crate) function_decls: Vec<usize>,
}

/// What a library package has for itself (section 3.5.5): its output definitions, and its whitespace stripping for
/// the documents its own calls of fn:doc, fn:document and fn:collection read. (instance: the number of the package
/// among the packages of the stylesheet; the top-level package is 0, and its own are the stylesheet's.)
pub(crate) struct LibraryLocal {
    pub instance: usize,
    pub unnamed: super::eval::OutputFormat,
    pub named: Vec<(QNameValue, super::eval::OutputFormat)>,
    pub space: Arc<super::strip::SpaceRules>,
}

/// An attribute set (section 10.2): the xsl:attribute-set declarations of its name, the lower import precedence
/// first, then in declaration order.
pub(crate) struct AttributeSet {
    pub parts: Vec<AttributeSetPart>,
    /// Every declaration of it says streamable="yes".
    pub streamable: bool,
}

/// One xsl:attribute-set declaration: the sets its use-attribute-sets invokes, then its xsl:attribute instructions,
/// which see only their own local variables (a frame of frame_size slots) and the global ones.
pub(crate) struct AttributeSetPart {
    pub uses: Vec<usize>,
    pub body: Body,
    pub frame_size: usize,
    pub streamable: bool,
}

impl Stylesheet {
    /// The index of the named template of that expanded name.
    pub(crate) fn named(&self, name: &QNameValue) -> Option<usize> {
        self.template_names.iter().find(|(n, _)| n.uri == name.uri && n.local == name.local).map(|&(_, t)| t)
    }
}

pub(crate) struct Template {
    pub params: Vec<Param>,
    pub body: Body,
    /// The declared type of the result (as).
    pub as_type: Option<SeqTypeC>,
    /// xsl:context-item (section 10.1.4): whether a context item is wanted, and its type.
    pub context_use: ContextUse,
    pub context_as: Option<SeqTypeC>,
    /// The local variables' slots the body needs (the parameters' first).
    pub frame_size: usize,
    /// Whether its body gives the same result with a snapshot of a streamed node as the context item (the node, its
    /// subtree, its ancestors with their attributes) as with the node itself (stream_modes::Compiler::snapshot_safe).
    pub snapshot_safe: bool,
    /// Some when its body only wraps the processing of the node's children (stream_modes::Shell).
    pub shell: Option<super::stream_modes::Shell>,
    /// When snapshot_safe or document_only: the modes its xsl:apply-templates name
    /// (stream_modes::Compiler::applied_modes), which a rule applied to a cut applies in turn.
    pub applies: Vec<usize>,
    /// It is the rule match="/", and the modes it applies are known: streamed, it is applied to the document node
    /// alone, which has nothing beside it or above it.
    pub document_only: bool,
    /// For document_only with no parameters: its body as it may be run on the document read as a stream.
    pub document_plan: Option<Box<super::source_document::StreamPlan>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ContextUse {
    Required,
    Optional,
    /// The parameters and the body are evaluated with an absent focus.
    Absent,
}

/// A global variable or a stylesheet parameter (section 9.5), evaluated when it is first used.
pub(crate) struct Global {
    pub name: QNameValue,
    pub value: Value,
    /// A stylesheet parameter: whether it is required.
    pub param: Option<bool>,
    pub frame_size: usize,
    /// A static variable's or parameter's value, known when the stylesheet was compiled (section 9.6).
    pub fixed: Option<crate::xdm::item::Sequence>,
    /// Not masked by another of its name with a higher import precedence (section 9.5).
    pub visible: bool,
    /// Declared in a library package: evaluated without the global context item (section 3.5.6).
    pub library: bool,
    /// Its value may read the global context item: a select that reads the focus, or content (taken to).
    pub focused: bool,
    /// Where it is declared: the module's URI and the line (0: not known).
    pub at: (Arc<str>, u32),
}

/// A stylesheet function (section 10.3): its parameters are the first slots of its frame.
pub(crate) struct Function {
    pub name: QNameValue,
    pub params: Vec<Option<SeqTypeC>>,
    pub as_type: Option<SeqTypeC>,
    pub body: Body,
    pub frame_size: usize,
    /// new-each-time="no" (section 10.3.4), or cache="yes" without new-each-time="yes" (section 10.3.8): a call with
    /// the same arguments returns the result of the first one.
    pub deterministic: bool,
    /// new-each-time as it is in effect: yes, no, or maybe (None).
    pub new_each_time: Option<bool>,
    /// Whether it can be the initial function (section 2.3.5): public or final.
    pub initial: bool,
}

/// A template rule (section 6.4): a template's match pattern - one alternative of it, or all with a priority given.
pub(crate) struct Rule {
    pub patterns: Vec<Pattern>,
    pub priority: f64,
    pub template: usize,
    /// The import precedence of its stylesheet level, and the lowest of the levels that level imports
    /// (xsl:apply-imports looks at the rules of precedence low..precedence).
    pub precedence: u32,
    pub low: u32,
    /// Whether its pattern is decided by a node's name, kind, attributes and ancestors alone: what a streamed node's
    /// spine holds (stream_modes::motionless_pattern).
    pub motionless: bool,
}

#[derive(Default)]
pub(crate) struct Mode {
    /// Indexes of Stylesheet::rules: highest priority first, of equal priorities the last declared first.
    pub rules: Vec<usize>,
    pub on_no_match: OnNoMatch,
    /// on-multiple-match="fail": XTDE0540 when rules of two templates with the same import precedence and priority
    /// match an item (section 6.4).
    pub fail_on_multiple: bool,
    /// warning-on-no-match="yes" (section 6.6.1): a warning when templates are applied to an item no template rule
    /// of the mode matches. "no" by default.
    pub warn_on_no_match: bool,
    /// warning-on-multiple-match="yes": a warning when rules of two templates with the same import precedence and
    /// priority match an item. "no" by default.
    pub warn_on_multiple: bool,
    /// typed="yes", "strict" or "lax" (section 6.6.3): the elements and attributes xsl:apply-templates selects in it
    /// are to be typed, and this processor's are all untyped (XTTE3100).
    pub typed: bool,
    /// Whether it can be the initial mode (section 2.3.3).
    pub initial: bool,
    /// use-accumulators (section 18.2.2): the accumulators applicable to the trees of the initial match selection
    /// when it is the initial mode.
    pub accumulators: super::accumulators::Applicable,
}

/// The built-in template rules of a mode (section 6.7): what is done with an item no template rule matches.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum OnNoMatch {
    #[default]
    TextOnlyCopy,
    DeepCopy,
    ShallowCopy,
    DeepSkip,
    ShallowSkip,
    Fail,
}

/// An xsl:param of a template (section 9.2): its slot, its default value and type.
pub(crate) struct Param {
    pub name: QNameValue,
    pub slot: usize,
    pub value: Value,
    pub required: bool,
    pub tunnel: bool,
}

/// An xsl:with-param (section 10.1.1).
pub(crate) struct WithParam {
    pub name: QNameValue,
    pub tunnel: bool,
    pub value: Value,
}

/// The mode xsl:apply-templates applies.
#[derive(Clone, Copy, Debug)]
pub(crate) enum ModeRef {
    Current,
    Mode(usize),
}

/// A sequence constructor.
pub(crate) type Body = Vec<Instr>;

pub(crate) enum Instr {
    /// No instruction: the instruction or literal result element that comes next in the sequence constructor begins
    /// in this line of this stylesheet module (the module's URI). There when the module was read with the lines of
    /// its elements; an error that leaves the sequence constructor is given the place (XPathError::in_module).
    At(Arc<str>, u32),
    /// A text node of the stylesheet, or xsl:text.
    Text(String),
    /// A text value template (expand-text="yes", section 5.6.2).
    TextTemplate(Avt),
    ValueOf(Content),
    /// xsl:text or xsl:value-of with disable-output-escaping="yes" (section 26.2).
    Unescaped(Box<UnescapedText>),
    Sequence(Expr),
    /// A literal result element: its name, the namespace nodes it copies, its attributes, the attribute sets it uses;
    /// inherit: whether its children have its namespace nodes ([xsl:]inherit-namespaces, here and below).
    Element { name: OutName, namespaces: Vec<NamespaceDecl>, attributes: Vec<(OutName, Avt)>, sets: Vec<usize>, inherit: bool, body: Body },
    If { test: Expr, body: Body },
    Choose { whens: Vec<(Expr, Body)>, otherwise: Option<Body> },
    ForEach { select: Expr, sort: Vec<SortKey>, body: Body },
    /// xsl:variable: its value goes to a slot of the frame.
    Variable { slot: usize, value: Value },
    /// accumulators: copy-accumulators="yes" (section 18.2.10).
    /// base: the instruction's base URI (xsl:copy's too), which an xml:base attribute of a copy without a parent
    /// is resolved against.
    /// children: select is child::node() (or node()), copy-namespaces and copy-accumulators as by default, and no
    /// validation or type: of a streamed document node it copies the children as they are read
    /// (stream_modes::Applied::Copied).
    CopyOf { select: Expr, copy_namespaces: bool, accumulators: bool, base: Box<str>, children: bool },
    Copy { select: Option<Expr>, copy_namespaces: bool, inherit: bool, sets: Vec<usize>, body: Body, base: Box<str> },
    /// xsl:element: the name (and namespace) value templates, and the namespaces in scope to resolve a prefix by.
    ComputedElement { name: Avt, namespace: Option<Avt>, bindings: Vec<(String, String)>, sets: Vec<usize>, inherit: bool, body: Body },
    ComputedAttribute { name: Avt, namespace: Option<Avt>, bindings: Vec<(String, String)>, value: Content },
    Comment(Content),
    ProcessingInstruction { name: Avt, value: Content },
    Namespace { name: Avt, value: Content },
    Document(Body),
    Message { value: Content, terminate: Option<Avt>, error_code: Option<Avt>, bindings: Vec<(String, String)> },
    /// xsl:result-document (section 25.1).
    ResultDocument(Box<super::result_document::ResultDocumentC>),
    /// xsl:source-document (section 18.1).
    SourceDocument(Box<super::source_document::SourceDocumentC>),
    /// implicit: no select attribute (child::node()).
    ApplyTemplates { select: Expr, implicit: bool, mode: ModeRef, params: Vec<WithParam>, sort: Vec<SortKey> },
    /// xsl:for-each-group (section 14).
    ForEachGroup(Box<super::group::ForEachGroup>),
    Number(Box<super::number::NumberC>),
    /// xsl:analyze-string (section 17.1).
    AnalyzeString(Box<super::analyze::AnalyzeC>),
    /// xsl:iterate (section 7.2).
    Iterate(Box<super::iterate::IterateC>),
    /// xsl:next-iteration: the parameters it sets.
    NextIteration(Vec<super::iterate::NextParam>),
    /// xsl:break: its value.
    Break(Box<super::iterate::Ending>),
    /// xsl:merge (section 15).
    Merge(Box<super::group::Merge>),
    /// xsl:try (section 8.3).
    Try(Box<super::try_catch::TryC>),
    /// xsl:assert (section 23.2).
    Assert(Box<super::try_catch::AssertC>),
    /// A sequence constructor with xsl:on-empty or xsl:on-non-empty (section 8.4), which it evaluates itself.
    Conditional(Body),
    OnEmpty(Box<super::iterate::Ending>),
    OnNonEmpty(Box<super::iterate::Ending>),
    /// xsl:where-populated (section 8.4.1).
    WherePopulated(Body),
    /// xsl:map (section 21.3): the maps of its content merged.
    Map(Body),
    MapEntry(Box<super::maps::MapEntryC>),
    /// xsl:perform-sort (section 13.2): select's items, or the content's, sorted.
    PerformSort { select: Option<Expr>, sort: Vec<SortKey>, body: Body },
    CallTemplate { template: usize, params: Vec<WithParam> },
    /// xsl:evaluate (section 10.4).
    Evaluate(Box<super::evaluate::EvaluateC>),
    NextMatch { params: Vec<WithParam> },
    ApplyImports { params: Vec<WithParam> },
    /// A sequence constructor evaluated where it stands: an xsl:sequence's content (section 11.6), or the xsl:fallback
    /// children of an instruction this processor does not have (sections 3.10, 24.2.3).
    Block(Body),
    /// xsl:fork (section 16.1): its branches evaluated in turn; Fork and not Block so that a streamed
    /// xsl:source-document can find it (stream_project::StreamFork).
    Fork(Body),
    /// An extension instruction this processor does not have, without xsl:fallback (its name): XTDE1450 when evaluated.
    Unavailable(String),
    /// A dynamic error when evaluated (an element of backwards compatible behavior, XTDE0160).
    Fail { code: &'static str, message: String },
}

/// The text node of an instruction whose output escaping is disabled.
pub(crate) enum UnescapedText {
    Text(String),
    Template(Avt),
    ValueOf(Content),
}

/// What simple content is made of (section 5.7.2): select's value, or the sequence constructor's, joined by the
/// separator (when it is absent: a space for select, nothing for content).
pub(crate) struct Content {
    pub select: Option<Expr>,
    pub body: Body,
    pub separator: Option<Avt>,
    /// The default separator is a space for content too (xsl:comment, xsl:processing-instruction, xsl:namespace).
    pub spaced: bool,
    /// XSLT 1.0 behavior of an xsl:value-of with select and no separator: the first item of the atomized value
    /// only (section 11.4.3).
    pub first: bool,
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
    /// A global variable or stylesheet parameter.
    Global(usize),
}

/// An attribute value template: fixed parts and expressions (section 5.6).
pub(crate) struct Avt(pub Vec<AvtPart>);

pub(crate) enum AvtPart {
    Text(String),
    Expr(Expr),
    /// An expression of an element with XSLT 1.0 behavior: the first item of its atomized value (section 5.6.1).
    First(Expr),
}
