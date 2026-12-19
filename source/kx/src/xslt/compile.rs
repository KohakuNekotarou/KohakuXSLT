//! Reading a stylesheet (XSLT 3.0 sections 3 and 4.3): its stylesheet element (or a literal result element as a
//! simplified stylesheet), its declarations, and their sequence constructors compiled into instructions. Whitespace
//! text of the stylesheet is stripped, except in xsl:text and under xml:space="preserve". Each XPath expression is
//! compiled in its element's static context: the in-scope namespaces, the [xsl:]xpath-default-namespace and
//! [xsl:]default-collation in effect, and the variables in scope.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use super::XSLT_NAMESPACE;
use super::attribute_table::ATTRIBUTES;
use super::build::{Bases, Build, Top, check_call, reserve};
use super::declarations::{RuleModes, alias_winners};
use super::instructions::{Avt, AvtPart, Body, Content, ContextUse, Expr, Instr, Mode, ModeRef, OutName, Rule, Stylesheet, Template, UnescapedText, Value, VarRef};
use super::output::OutputDecl;
use super::packages::{Component, Kind, Selection, Visibility};
use super::patterns::{Pattern, compile_pattern};
use crate::collation::{CODEPOINT, HTML_ASCII_CASE_INSENSITIVE, UCA};
use crate::core::error::XPathError;
use crate::core::xmlchars;
use crate::serialize::SerializationParams;
use crate::tree::{Document, NodeKind, in_scope_bindings};
use crate::xdm::item::{QNameValue, Sequence};
use crate::xml::{NamespaceDecl, XML_NAMESPACE};
use crate::xpath::functions::FunctionLibrary;
use crate::xpath::sequence_types::{SeqTypeC, parse_resolved_sequence_type};
use crate::xpath::{StaticContext, compile_xpath};

#[derive(Clone)]
pub struct CompileOptions {
    /// The stylesheet's base URI ("": the document's).
    pub base_uri: String,
    /// Where xsl:include and xsl:import read their modules (by default files, as fn:doc reads them).
    pub resources: Arc<crate::xpath::resources::Resources>,
    /// The static parameters' values (section 9.6), supplied before the stylesheet is compiled.
    pub static_params: Vec<(QNameValue, crate::xdm::item::Sequence)>,
    /// The packages xsl:use-package may name (section 3.5.2).
    pub packages: Vec<super::packages::PackageSource>,
    /// Whether xsl:evaluate is there (the dynamic evaluation feature, section 27.6). When it is not the feature is
    /// statically disabled (section 10.4.4): the instruction does its xsl:fallback or is XTDE3175 when evaluated,
    /// element-available and system-property say so.
    pub dynamic_evaluation: bool,
    /// Whether fn:transform is there: in the static expressions, whose transformations may name the packages
    /// above, and - unless the host changes Transformer::allow_transform - when the stylesheet runs. When it is not,
    /// the function is disabled (FOXT0004).
    pub allow_transform: bool,
    /// The limits of the compilation, which is one execution scope: its static expressions, its xsl:use-when and
    /// the modules it reads share one deadline and one count of bytes made (the default: Limits::default()).
    pub limits: crate::xpath::Limits,
    /// Whether a construct the stylesheet declares streamable that is not guaranteed streamable (section 19.10) is
    /// run without streaming. When it is not (the default) such a construct is XTSE3430, whose message says why it
    /// cannot stream and names this switch.
    pub allow_unstreamable: bool,
}

impl Default for CompileOptions {
    fn default() -> Self {
        Self { base_uri: String::new(), resources: Arc::default(), static_params: Vec::new(), packages: Vec::new(), dynamic_evaluation: true, allow_transform: true, limits: crate::xpath::Limits::default(), allow_unstreamable: false }
    }
}

/// How deeply sequence constructors may stand inside one another in a stylesheet (literal result elements and
/// instructions with content). Deeper is KXLM0004 when the stylesheet is read, not a crash: reading and running
/// recurse once a level. The deepest stylesheet in xslt30-test nests far less.
pub const MAX_NESTING: usize = 512;

/// Declarations this version reads later (KXNI0001 until then).
const DECLARATIONS_TO_COME: &[&str] = &[
    "import-schema",
];

/// Section D's XSLT elements that must be empty: only comments, processing instructions and whitespace that is
/// stripped (XTSE0260).
/// The XSLT elements whose whitespace text children go whatever xml:space says (section 4.3).
const WHITESPACE_PARENTS: &[&str] = &[
    "accumulator", "analyze-string", "apply-imports", "apply-templates", "attribute-set", "call-template", "character-map", "choose", "evaluate", "fork",
    "merge", "merge-source", "mode", "next-iteration", "next-match", "override", "package", "stylesheet", "transform", "use-package",
];

const EMPTY_ELEMENTS: &[&str] = &[
    "accept", "context-item", "copy-of", "decimal-format", "expose", "global-context-item", "import", "include", "mode", "namespace-alias", "number", "output",
    "output-character", "preserve-space", "strip-space",
];

/// Section D's XSLT elements that hold only certain XSLT elements, besides whitespace (XTSE0010 for others).
const ELEMENT_CONTENT: &[(&str, &[&str])] = &[
    ("accumulator", &["accumulator-rule"]),
    ("analyze-string", &["matching-substring", "non-matching-substring", "fallback"]),
    ("apply-imports", &["with-param"]),
    ("apply-templates", &["sort", "with-param"]),
    ("attribute-set", &["attribute"]),
    ("call-template", &["with-param"]),
    ("character-map", &["output-character"]),
    ("choose", &["when", "otherwise"]),
    ("evaluate", &["with-param", "fallback"]),
    ("fork", &["fallback", "sequence", "for-each-group"]),
    ("merge", &["merge-source", "merge-action", "fallback"]),
    ("merge-source", &["merge-key"]),
    ("next-iteration", &["with-param"]),
    ("next-match", &["with-param", "fallback"]),
    ("override", &["template", "function", "variable", "param", "attribute-set"]),
    ("use-package", &["accept", "override"]),
];

/// The XSLT elements that are a part of certain elements only (XTSE0010 elsewhere).
const PART_PARENTS: &[(&str, &[&str])] =
    &[("accumulator-rule", &["accumulator"]), ("catch", &["try"]), ("matching-substring", &["analyze-string"]), ("non-matching-substring", &["analyze-string"]), ("on-completion", &["iterate"])];

/// The declarations whose name may not be in a reserved namespace (section 3.7.1, XTSE0080; xsl:function's is checked
/// with its other rules).
const NAMED_IN_NO_RESERVED_NAMESPACE: &[&str] = &["template", "mode", "attribute-set", "variable", "param", "output", "key", "decimal-format", "accumulator", "character-map"];

/// The declarations this version reads.
const DECLARATIONS: &[&str] = &[
    "template", "output", "variable", "param", "function", "global-context-item", "include", "import", "mode", "strip-space", "preserve-space",
    "namespace-alias", "attribute-set", "key", "decimal-format", "character-map", "accumulator", "expose", "use-package",
];

/// What the table of attributes lists and is no XSLT element: the example of the specification's notation (section 2.2).
const PARTS_TO_COME: &[&str] = &[
    "example-element",
];

/// Whether local is the name of an XSLT element this version implements (fn:element-available, section 20.2.2).
pub(super) fn element_implemented(local: &str) -> bool {
    ATTRIBUTES.iter().any(|(name, _)| *name == local) && !INSTRUCTIONS_TO_COME.contains(&local) && !DECLARATIONS_TO_COME.contains(&local) && !PARTS_TO_COME.contains(&local)
}

/// Instructions this version runs later (KXNI0001 until then).
const INSTRUCTIONS_TO_COME: &[&str] = &[
    "array",
];

pub(super) struct Local {
    pub(super) name: QNameValue,
    pub(super) slot: usize,
    /// Whether an expression compiled so far refers to it.
    pub(super) used: bool,
}

pub(super) struct Compiler {
    /// The module being read: its document and base URI (Compiler::enter).
    pub(super) doc: Arc<Document>,
    pub(super) base_uri: String,
    /// The local variables in scope, innermost last.
    pub(super) scope: Vec<Local>,
    /// The slots the body being compiled needs so far.
    pub(super) frame_size: usize,
    /// The named templates (each with its index in the stylesheet's templates), known before any body is compiled.
    pub(super) template_names: Vec<(QNameValue, usize)>,
    /// The modes named so far, the unnamed one (None) first.
    pub(super) mode_names: Vec<Option<QNameValue>>,
    /// The xsl:mode declarations read (section 6.6.1).
    pub(super) mode_decls: Vec<super::declarations::ModeDecl>,
    /// The accumulators' names, each with the index of its xsl:accumulator declaration of the highest import
    /// precedence among the declarations in declaration order (section 18.2.8): known before any is compiled.
    pub(super) accumulator_names: Vec<(QNameValue, usize)>,
    /// The name tests of xsl:strip-space and xsl:preserve-space, in declaration order (section 4.4.2).
    pub(super) space_tests: Vec<super::strip::SpaceRule>,
    /// The namespace aliases in effect (section 11.1.4): one for each literal namespace URI.
    pub(super) aliases: Vec<super::declarations::Alias>,
    /// The attribute sets' names (a set's index is its place), and each one's declarations with their import
    /// precedences, in declaration order.
    pub(super) set_names: Vec<QNameValue>,
    pub(super) set_parts: Vec<Vec<(u32, super::instructions::AttributeSetPart)>>,
    /// Each xsl:attribute-set declaration: its set's place in set_names, its module and its element.
    pub(super) set_decls: Vec<(usize, usize, u32)>,
    /// Each stylesheet function in scope (the winner of its name and arity): name, arity, module and element.
    pub(super) function_decls: Vec<(QNameValue, usize, usize, u32)>,
    /// Each named template declared in this package: its index, module and element.
    pub(super) template_decls: Vec<(usize, usize, u32)>,
    /// What streamed content may call and use (super::stream_project), worked out when first asked for.
    pub(super) stream_calls: Option<super::stream_project::StreamCalls>,
    /// The xsl:key declarations read: each one's name, composite, collation and pattern and key specifier.
    pub(super) key_parts: Vec<(QNameValue, bool, String, bool, super::keys::KeyPart)>,
    /// The statically known decimal formats the xsl:decimal-format declarations make (None: there are none).
    pub(super) decimal_formats: Option<Arc<crate::xpath::context::DecimalFormats>>,
    /// The character maps, expanded (section 26.1): known before any output definition or instruction is read.
    pub(super) character_maps: super::character_maps::CharacterMaps,
    /// The xsl:number instructions compiled so far.
    pub(super) numbers: usize,
    /// The parameters of each xsl:iterate the body being compiled is in, innermost last (xsl:next-iteration).
    pub(super) iterations: Vec<Vec<super::iterate::IterationParam>>,
    pub(super) rules: Vec<(Rule, RuleModes)>,
    /// Each xsl:call-template: the template, and the non-tunnel parameters it passes (checked when all are read).
    pub(super) calls: Vec<(usize, Vec<QNameValue>, bool)>,
    /// The global variables and parameters, in declaration order (known before any expression is compiled).
    pub(super) globals: Vec<QNameValue>,
    /// The functions an expression may call: XSLT's and the stylesheet's own.
    pub(super) library: Arc<FunctionLibrary>,
    /// The functions the package's xsl:evaluate instructions give their target expressions (section 10.4.1): set
    /// once the components have their visibilities.
    pub(super) evaluate_library: Arc<std::sync::OnceLock<Arc<FunctionLibrary>>>,
    /// The functions of a static expression (section 9.7).
    pub(super) static_functions: Arc<FunctionLibrary>,
    /// Whether xsl:evaluate is there (CompileOptions::dynamic_evaluation).
    pub(super) dynamic_evaluation: bool,
    /// Whether constructs declared streamable that are not guaranteed streamable run without streaming
    /// (CompileOptions::allow_unstreamable).
    pub(super) allow_unstreamable: bool,
    /// The sequence constructors being compiled, one inside another (MAX_NESTING).
    pub(super) depth: usize,
    /// By module: the elements [xsl:]use-when leaves out (section 3.13.1), with their content.
    pub(super) excluded: Vec<HashSet<u32>>,
    /// The stylesheet's modules (super::modules), and the one being read.
    /// The URI of the module being read, as an error's place names it (Compiler::enter).
    pub(super) module_name: Arc<str>,
    /// The declaration being read: its module's URI and its line. An error that leaves Compiler::collect or
    /// Compiler::stylesheet without a place is given this one.
    pub(super) declaring: Option<(Arc<str>, u32)>,
    pub(super) modules: Vec<super::modules::Module>,
    pub(super) module: usize,
    /// The declaration being compiled: its import precedence, and the lowest precedence of the levels it imports.
    pub(super) precedence: u32,
    pub(super) level_low: u32,
    /// The names of the global variables a declaration of which is being compiled (not in scope there).
    pub(super) declaring_name: Option<QNameValue>,
    /// By global variable (the index of Compiler::globals): whether it is the binding of its name in scope (the one of
    /// the highest import precedence).
    pub(super) global_wins: Vec<bool>,
    /// The static variables declared so far, in stylesheet tree order (super::static_eval), and each one's value by
    /// (module, element).
    pub(super) statics: Vec<super::static_eval::StaticVar>,
    pub(super) static_values: HashMap<(usize, u32), Sequence>,
    /// The static parameters' values supplied.
    pub(super) static_params: Vec<(QNameValue, Sequence)>,
    /// The dynamic context of the static expressions: one execution scope for the compilation.
    pub(super) static_dc: crate::xpath::DynamicContext,
    /// By module: the shadow attributes' values (section 3.13.2), by element.
    pub(super) shadows: super::static_eval::Shadows,
    /// By module: whether some element in it designates an extension namespace.
    pub(super) extensions: Vec<bool>,
    /// The import precedence of each stylesheet level, once the walk has left it (None while it is walked): a level
    /// left has a lower precedence than every level still being walked, and of those the outer one is the higher.
    pub(super) level_precedence: Vec<Option<u32>>,
    /// Whether the outermost element is xsl:package (an explicit package, section 3.5), and whether the modes the
    /// package refers to are to be declared (declared-modes, section 3.5.4.1).
    pub(super) explicit: bool,
    pub(super) declared_modes: bool,
    /// The components declared so far (super::packages), and the xsl:expose declarations of the package manifest.
    pub(super) components: Vec<Component>,
    pub(super) exposes: Vec<Selection>,
    /// The modes the package refers to (section 3.5.4.1): each once.
    pub(super) mode_refs: Vec<usize>,
    /// By attribute set (its place in set_names): the visibility its declarations say (the outer None: none read yet).
    pub(super) set_visibility: Vec<Option<Option<Visibility>>>,
    /// The tables of the compilation (super::build), the package instance this compiler reads, and the first places
    /// of its own components in the tables.
    pub(super) build: Build,
    pub(super) instance: usize,
    pub(super) bases: Bases,
    /// By mode named so far (mode_names): its place in the tables.
    pub(super) mode_ids: Vec<usize>,
    /// The global variables in scope, each with its place in the tables.
    pub(super) global_scope: Vec<(QNameValue, usize)>,
    /// The attribute sets and the modes accepted from used packages, each with its place in the tables.
    pub(super) accepted_sets: Vec<(QNameValue, usize)>,
    pub(super) accepted_modes: Vec<(QNameValue, usize)>,
    /// Whether the declaration being compiled is a template rule in xsl:override (XTSE3460 for xsl:apply-imports).
    pub(super) override_rule: bool,
    /// The place in Stylesheet::accumulators of the first accumulator of accumulator_names.
    pub(super) accumulator_base: usize,
    /// The place in the tables of each attribute set of set_names, and for one declared in an xsl:override the
    /// place the set it overrides moved to.
    pub(super) set_places: Vec<usize>,
    pub(super) set_originals: Vec<(usize, usize)>,
    /// The declarations of the xsl:override elements, until they are compiled; while one is, what xsl:original
    /// names, and the modes of the used package.
    pub(super) overriding: Vec<super::overrides::Overriding>,
    pub(super) original: Option<super::overrides::Original>,
    pub(super) override_modes: Option<Arc<Vec<(QNameValue, usize, Visibility)>>>,
    /// The packages that can be used, and where the modules are read.
    pub(super) packages: Arc<Vec<super::packages::PackageEntry>>,
    pub(super) resources: Arc<crate::xpath::resources::Resources>,
    /// The xsl:value-of and xsl:sequence elements whose select a streamed xsl:source-document folds as it reads
    /// (stream_project), each with the address of its compiled select once it is compiled (0 until then).
    pub(super) folds: Vec<(u32, usize)>,
}

pub(super) fn same_name(a: &QNameValue, b: &QNameValue) -> bool {
    a.uri == b.uri && a.local == b.local
}

pub(super) fn static_error(code: &str, message: impl Into<String>) -> XPathError {
    XPathError::new(code, message)
}

pub(super) fn not_yet(what: &str) -> XPathError {
    XPathError::new("KXNI0001", format!("{what} is not implemented yet"))
}

/// Of named things (name, index, import precedence), the one of each name with the highest precedence, by name
/// and index; two of one name at that precedence are the error code (message: what is named twice) - two at a lower
/// one are not (XTSE0630, XTSE0660, XTSE0770, XTSE3350).
pub(super) fn winners(named: &[(QNameValue, usize, u32)], code: &str, message: &str) -> Result<Vec<(QNameValue, usize)>, XPathError> {
    // Each name's best so far, and whether another has its precedence.
    let mut out: Vec<(QNameValue, usize, u32, bool)> = Vec::new();
    for (name, index, precedence) in named {
        match out.iter_mut().find(|(n, ..)| same_name(n, name)) {
            Some(best) if best.2 == *precedence => best.3 = true,
            Some(best) if best.2 < *precedence => *best = (name.clone(), *index, *precedence, false),
            Some(_) => {}
            None => out.push((name.clone(), *index, *precedence, false)),
        }
    }
    if let Some((name, ..)) = out.iter().find(|w| w.3) {
        return Err(static_error(code, format!("{message} {}", name.local)));
    }
    Ok(out.into_iter().map(|(n, i, ..)| (n, i)).collect())
}

/// Whether text (trimmed) is an xs:decimal: digits with an optional sign and point.
pub(super) fn is_decimal(text: &str) -> bool {
    let digits = text.strip_prefix(['+', '-']).unwrap_or(text);
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    !(whole.is_empty() && fraction.is_empty()) && whole.chars().all(|c| c.is_ascii_digit()) && fraction.chars().all(|c| c.is_ascii_digit())
}

/// The children of e, in order, every one (Compiler::children leaves out the excluded elements).
pub(super) fn child_nodes(doc: &Document, e: u32) -> Vec<u32> {
    let mut out = Vec::new();
    let mut c = doc.first_child_of(e);
    while c != Document::NONE {
        out.push(c);
        c = doc.next_sibling_of(c);
    }
    out
}

impl Compiler {
    /// A compiler for the package (or stylesheet) doc holds, as the next instance of build.
    pub(super) fn new(
        doc: &Arc<Document>,
        base_uri: String,
        static_params: Vec<(QNameValue, Sequence)>,
        resources: Arc<crate::xpath::resources::Resources>,
        packages: Arc<Vec<super::packages::PackageEntry>>,
        mut build: Build,
        limits: crate::xpath::Limits,
    ) -> Result<Compiler, XPathError> {
        let instance = build.instances;
        build.instances += 1;
        let unnamed = build.new_mode(instance, None);
        let mut c = Compiler {
            doc: doc.clone(),
            base_uri: base_uri.clone(),
            scope: Vec::new(),
            frame_size: 0,
            template_names: Vec::new(),
            mode_names: vec![None],
            mode_decls: Vec::new(),
            accumulator_names: Vec::new(),
            space_tests: Vec::new(),
            aliases: Vec::new(),
            set_names: Vec::new(),
            set_parts: Vec::new(),
            key_parts: Vec::new(),
            decimal_formats: None,
            character_maps: HashMap::new(),
            numbers: 0,
            iterations: Vec::new(),
            rules: Vec::new(),
            calls: Vec::new(),
            globals: Vec::new(),
            library: super::functions::library_of(instance),
            evaluate_library: Arc::default(),
            static_functions: super::functions::static_library(),
            dynamic_evaluation: true,
            allow_unstreamable: false,
            depth: 0,
            excluded: vec![HashSet::new()],
            module_name: Arc::from(base_uri.as_str()),
            declaring: None,
            modules: vec![super::modules::Module { doc: doc.clone(), base_uri }],
            module: 0,
            precedence: 0,
            level_low: 0,
            declaring_name: None,
            global_wins: Vec::new(),
            set_decls: Vec::new(),
            function_decls: Vec::new(),
            template_decls: Vec::new(),
            stream_calls: None,
            statics: Vec::new(),
            static_values: HashMap::new(),
            static_params,
            static_dc: crate::xpath::DynamicContext::default(),
            shadows: vec![HashMap::new()],
            extensions: vec![false],
            level_precedence: vec![None],
            explicit: false,
            declared_modes: false,
            components: Vec::new(),
            exposes: Vec::new(),
            mode_refs: Vec::new(),
            set_visibility: Vec::new(),
            build,
            instance,
            bases: Bases::default(),
            mode_ids: vec![unnamed],
            global_scope: Vec::new(),
            accepted_sets: Vec::new(),
            accepted_modes: Vec::new(),
            accumulator_base: 0,
            override_rule: false,
            set_places: Vec::new(),
            set_originals: Vec::new(),
            overriding: Vec::new(),
            original: None,
            override_modes: None,
            packages,
            resources: resources.clone(),
            folds: Vec::new(),
        };
        c.static_dc.resources = resources;
        // One execution scope from here to the compilation's end: one deadline, one count of bytes made.
        c.static_dc.limits = limits;
        c.static_dc.begin_outer()?;
        Ok(c)
    }
}

/// Compiles the stylesheet doc holds.
pub fn compile(doc: &Arc<Document>, options: &CompileOptions) -> Result<Arc<Stylesheet>, XPathError> {
    compile_within(doc, options, None)
}

/// compile, for a stylesheet that an evaluation under way compiles (fn:transform): its static expressions are part
/// of outer's execution scope, so that the transformations they run in turn are counted with outer's and its
/// limits hold for them (not options.limits).
pub(crate) fn compile_within(doc: &Arc<Document>, options: &CompileOptions, outer: Option<&crate::xpath::DynamicContext>) -> Result<Arc<Stylesheet>, XPathError> {
    let base_uri = if options.base_uri.is_empty() { doc.base_uri().to_owned() } else { options.base_uri.clone() };
    let packages = Arc::new(super::packages::entries(&options.packages));
    let mut c = Compiler::new(doc, base_uri, options.static_params.clone(), options.resources.clone(), packages, Build::default(), options.limits.clone())?;
    if let Some(outer) = outer {
        c.static_dc.within(outer);
    }
    if !options.dynamic_evaluation {
        c.disable_evaluate();
    }
    c.allow_unstreamable = options.allow_unstreamable;
    if options.allow_transform {
        c.static_dc.transform_host = Some(Arc::new(super::transform_fn::TransformFn { packages: options.packages.clone(), dynamic_evaluation: options.dynamic_evaluation, allow_unstreamable: options.allow_unstreamable }));
    }
    let Some(root) = child_nodes(doc, 0).into_iter().find(|&n| doc.kind_of(n) == NodeKind::Element) else {
        return Err(static_error("XTSE0010", "the stylesheet document has no element"));
    };
    let (uri, local) = c.name(root);
    let (uri, local) = (uri.to_owned(), local.to_owned());
    if uri == XSLT_NAMESPACE {
        if local != "stylesheet" && local != "transform" {
            // Its attributes and those of its content first, as for a stylesheet (section 3.5 and those of each element).
            if local != "package" {
                c.check_attributes(root)?;
                return Err(static_error("XTSE0010", format!("xsl:{local} cannot be the outermost element of a stylesheet")));
            }
            c.explicit = true;
        }
        let decls = c.collect(root, &options.resources)?;
        if c.explicit {
            c.package_attributes(root)?;
        }
        let top = c.stylesheet(root, &decls)?;
        return std::mem::take(&mut c.build).finish(top).map(|mut stylesheet| {
            stylesheet.allow_transform = options.allow_transform;
            Arc::new(stylesheet)
        });
    }
    c.check_attributes(root)?;
    if c.excluded[0].contains(&root) {
        return Err(static_error("XTSE0010", "the literal result element used as the stylesheet is excluded by its xsl:use-when"));
    }
    if c.xsl_attribute(root, "version").is_none() {
        return Err(static_error("XTSE0150", "a literal result element used as the stylesheet needs an xsl:version attribute"));
    }
    let body = vec![c.literal_element(root)?];
    let template = Template { params: Vec::new(), body, as_type: None, context_use: ContextUse::Optional, context_as: None, frame_size: c.frame_size, snapshot_safe: false, shell: None, applies: Vec::new(), document_only: false, document_plan: None };
    let rules = vec![Rule { patterns: vec![Pattern::Root], priority: -0.5, template: 0, precedence: 0, low: 0, motionless: true }];
    Ok(Arc::new(Stylesheet {
        templates: vec![template],
        template_names: Vec::new(),
        private_initial_template: false,
        simplified: Some(0),
        named_outputs: Vec::new(),
        output: xslt_output_defaults(),
        output_method_given: false,
        xhtml_by_default: !version_one(c.xsl_attribute(root, "version")),
        dynamic_evaluation: c.dynamic_evaluation,
        looks_ahead: c.build.looks_ahead,
        allow_transform: options.allow_transform,
        build_tree: true,
        base_uri: c.base_uri,
        rules,
        modes: vec![Mode { rules: vec![0], initial: true, ..Mode::default() }],
        default_mode: 0,
        mode_names: vec![None],
        globals: Vec::new(),
        functions: Vec::new(),
        global_context: (ContextUse::Optional, None),
        space: Arc::default(),
        attribute_sets: Vec::new(),
        keys: Vec::new(),
        accumulators: Vec::new(),
        libraries: Vec::new(),
        function_decls: Vec::new(),
    }))
}

/// XSLT's defaults for the serialization parameters (section 26 and the serialization specification's table for
/// xsl:output): an XML declaration is written.
pub(super) fn xslt_output_defaults() -> SerializationParams {
    SerializationParams { omit_xml_declaration: false, ..SerializationParams::default() }
}

impl Compiler {
    /// e's (namespace URI, local name).
    pub(super) fn name(&self, e: u32) -> (&str, &str) {
        let names = self.doc.names();
        let n = self.doc.name_of(e);
        (names.uri(n.fp), names.local(n.fp))
    }

    /// The value of e's attribute in namespace uri with local name local; for an attribute in no namespace, the value
    /// its shadow attribute gave when it has one (section 3.13.2).
    pub(super) fn attribute_in(&self, e: u32, uri: &str, local: &str) -> Option<&str> {
        if uri.is_empty()
            && let Some(shadows) = self.shadows[self.module].get(&e)
            && let Some((_, value)) = shadows.iter().find(|(name, _)| name == local)
        {
            return Some(value);
        }
        let names = self.doc.names();
        let first = self.doc.first_attribute_of(e);
        (first..first + self.doc.attribute_count_of(e)).find(|&a| {
            let n = self.doc.attribute_name(a);
            names.uri(n.fp) == uri && names.local(n.fp) == local
        })
        .map(|a| self.doc.attribute_value(a))
    }

    /// An XSLT element's attribute (in no namespace).
    pub(super) fn attribute(&self, e: u32, local: &str) -> Option<&str> {
        self.attribute_in(e, "", local)
    }

    /// A literal result element's attribute in the XSLT namespace (xsl:version ...).
    pub(super) fn xsl_attribute(&self, e: u32, local: &str) -> Option<&str> {
        self.attribute_in(e, XSLT_NAMESPACE, local)
    }

    /// The standard attribute local in effect at e: on the nearest element that has it - an XSLT element's own
    /// attribute, a literal result element's xsl: one (section 3.5).
    pub(super) fn inherited(&self, e: u32, local: &str) -> Option<&str> {
        let mut x = e;
        while x != Document::NONE && self.doc.kind_of(x) == NodeKind::Element {
            let found = if self.name(x).0 == XSLT_NAMESPACE { self.attribute(x, local) } else { self.xsl_attribute(x, local) };
            if found.is_some() {
                return found;
            }
            x = self.doc.parent_of(x);
        }
        None
    }

    /// The (prefix, URI) bindings in scope at e, the default namespace among them as prefix "".
    pub(super) fn bindings(&self, e: u32) -> Vec<(String, String)> {
        let names = self.doc.names();
        in_scope_bindings(&self.doc, e).iter().map(|b| (names.prefix(b.prefix).to_owned(), names.uri_text(b.uri).to_owned())).filter(|(p, _)| p != "xml").collect()
    }

    /// A QName (or URIQualifiedName) written at e: a prefix from e's namespaces, none in no namespace (XTSE0280 for
    /// an undeclared prefix, XTSE0020 for what is not a QName).
    pub(super) fn qname(&self, e: u32, lexical: &str) -> Result<QNameValue, XPathError> {
        let text = lexical.trim_matches(xmlchars::is_whitespace);
        if let Some(rest) = text.strip_prefix("Q{")
            && let Some((uri, local)) = rest.split_once('}')
            && xmlchars::is_ncname(local)
        {
            return Ok(QNameValue { prefix: String::new(), uri: uri.to_owned(), local: local.to_owned() });
        }
        let (prefix, local) = text.split_once(':').unwrap_or(("", text));
        if !xmlchars::is_ncname(local) || (text.contains(':') && !xmlchars::is_ncname(prefix)) {
            return Err(static_error("XTSE0020", format!("\"{text}\" is not a QName")));
        }
        if prefix.is_empty() {
            return Ok(QNameValue { prefix: String::new(), uri: String::new(), local: local.to_owned() });
        }
        let uri = if prefix == "xml" { Some(XML_NAMESPACE.to_owned()) } else { self.bindings(e).into_iter().find(|(p, _)| p == prefix).map(|(_, u)| u) };
        match uri {
            Some(uri) => Ok(QNameValue { prefix: prefix.to_owned(), uri, local: local.to_owned() }),
            None => Err(static_error("XTSE0280", format!("the prefix {prefix} of {text} is not declared"))),
        }
    }

    /// A stylesheet whose main module's root is root, from the declarations of its modules (super::modules): the
    /// unknown ones reported before anything is compiled, the named templates (the one of the highest import
    /// precedence of each name), the globals and functions declared, then each compiled in its module.
    pub(super) fn stylesheet(&mut self, root: u32, all: &[super::modules::Decl]) -> Result<Top, XPathError> {
        let top = self.declarations(root, all);
        self.at_declaration(top)
    }

    /// Element e's place: the URI of the module being read, and e's line in it.
    pub(super) fn place_of(&self, e: u32) -> (Arc<str>, u32) {
        (self.module_name.clone(), self.doc.line_of(e))
    }

    /// result, its error given the place of the declaration that was being read (Compiler::declaring) when it has
    /// none of its own; no declaration is being read after it.
    pub(super) fn at_declaration<T>(&mut self, result: Result<T, XPathError>) -> Result<T, XPathError> {
        let declaring = self.declaring.take();
        result.map_err(|e| match &declaring {
            Some((module, line)) => e.in_module(module, *line),
            None => e,
        })
    }

    fn declarations(&mut self, root: u32, all: &[super::modules::Decl]) -> Result<Top, XPathError> {
        let xhtml_by_default = !version_one(self.attribute(root, "version"));
        let mut output = xslt_output_defaults();
        let mut output_method_given = false;
        let mut outputs: Vec<OutputDecl> = Vec::new();
        // An XSLT element that is no declaration is an error, or with forwards compatible behavior set aside.
        let mut decls = Vec::with_capacity(all.len());
        for d in all {
            self.enter(d.module);
            self.declaring = Some(self.place_of(d.element));
            if self.doc.kind_of(d.element) == NodeKind::Element
                && let (XSLT_NAMESPACE, local) = self.name(d.element)
                && !DECLARATIONS.contains(&local)
                && !DECLARATIONS_TO_COME.contains(&local)
            {
                if self.forwards(d.element) {
                    continue;
                }
                return Err(static_error("XTSE0010", format!("xsl:{local} is not a declaration")));
            }
            decls.push(*d);
        }
        self.declaring = None;
        let decls = decls.as_slice();
        let mut global_context: Option<(ContextUse, Option<SeqTypeC>)> = None;
        let mut global_context_modules = HashSet::new();
        let mut named: Vec<(QNameValue, usize, u32)> = Vec::new();
        let mut aliases = Vec::new();
        let mut decimal_formats = Vec::new();
        let mut character_maps = Vec::new();
        let mut accumulators_named: Vec<(QNameValue, usize, u32)> = Vec::new();
        // Each named template's visibility attribute, by the template's index.
        let mut named_visibility: Vec<(usize, Option<Visibility>)> = Vec::new();
        let mut uses = Vec::new();
        self.bases.templates = self.build.templates.len();
        let mut index = self.bases.templates;
        for d in decls {
            self.enter(d.module);
            self.declaring = Some(self.place_of(d.element));
            if d.simplified {
                index += 1;
                continue;
            }
            if self.doc.kind_of(d.element) != NodeKind::Element || self.name(d.element).0 != XSLT_NAMESPACE {
                continue;
            }
            let local = self.name(d.element).1.to_owned();
            match local.as_str() {
                "template" => {
                    match self.attribute(d.element, "name") {
                        Some(name) => {
                            named.push((self.qname(d.element, name)?, index, d.precedence));
                            named_visibility.push((index, self.declared_visibility(d.element)?));
                            self.template_decls.push((index, d.module, d.element));
                        }
                        None if self.attribute(d.element, "visibility").is_some() => {
                            return Err(static_error("XTSE0500", "an xsl:template without a name has no visibility"));
                        }
                        None => {}
                    }
                    index += 1;
                }
                // Section 3.5.2: in the stylesheet level of the principal module, the one of the highest precedence.
                "use-package" => {
                    if self.level_precedence.first().copied().flatten() != Some(d.precedence) {
                        return Err(static_error("XTSE3008", "xsl:use-package is in a module that is imported"));
                    }
                    uses.push(*d);
                }
                // Only in the package manifest (section 3.5).
                "expose" => {
                    if !self.explicit || d.module != 0 || self.doc.parent_of(d.element) != root {
                        return Err(static_error("XTSE0010", "xsl:expose is a child of xsl:package only"));
                    }
                    let selection = self.selection(d.element, false, "XTSE3022")?;
                    self.exposes.push(selection);
                }
                // Known before any literal result element is compiled.
                "namespace-alias" => aliases.push((self.namespace_alias(d.element)?, d.precedence)),
                // Known before any expression is compiled.
                "decimal-format" => decimal_formats.push((d.module, d.element, d.precedence)),
                "character-map" => character_maps.push(*d),
                "accumulator" => {
                    let name = self.required_name(d.element)?;
                    accumulators_named.push((name, accumulators_named.len(), d.precedence));
                }
                "attribute-set" => {
                    let name = self.required_name(d.element)?;
                    if !self.set_names.iter().any(|n| same_name(n, &name)) {
                        self.set_names.push(name.clone());
                    }
                    let set = self.set_names.iter().position(|n| same_name(n, &name)).unwrap_or(0);
                    self.set_decls.push((set, d.module, d.element));
                }
                _ => {}
            }
        }
        self.declaring = None;
        self.build.templates.resize_with(index, || None);
        self.template_names = winners(&named, "XTSE0660", "two templates are named")?;
        for (name, index) in &self.template_names {
            let declared = named_visibility.iter().find(|(i, _)| i == index).and_then(|(_, v)| *v);
            self.components.push(Component::new(Kind::Template, name.clone(), 0, *index, declared));
        }
        self.accumulator_names = winners(&accumulators_named, "XTSE3350", "two accumulators are named")?;
        self.aliases = alias_winners(aliases)?;
        if !decimal_formats.is_empty() {
            self.decimal_formats = Some(Arc::new(self.decimal_format_declarations(&decimal_formats)?));
        }
        self.character_maps = self.character_maps_of(&character_maps)?;
        self.set_parts = self.set_names.iter().map(|_| Vec::new()).collect();
        self.set_visibility = self.set_names.iter().map(|_| None).collect();
        self.bases.sets = reserve(&mut self.build.sets, self.set_names.len());
        self.set_places = (0..self.set_names.len()).map(|set| self.bases.sets + set).collect();
        self.declare_globals_and_functions(decls)?;
        // The used packages, each compiled for this one, once the places of this package's own components are taken
        // and before anything of it refers to theirs.
        for d in &uses {
            self.enter(d.module);
            self.declaring = Some(self.place_of(d.element));
            self.use_package(d)?;
        }
        self.declaring = None;
        // The accumulators of this package go to the table after those of the packages it uses.
        self.accumulator_base = self.build.accumulators.len();
        self.enter(0);
        let default_mode = self.default_mode(root)?;
        // The next template's place, and how many global variables and functions are compiled.
        let (mut next_template, mut next_global, mut next_function) = (self.bases.templates, 0, 0);
        let mut accumulators: Vec<Option<super::accumulators::Accumulator>> = Vec::new();
        for d in decls {
            self.enter(d.module);
            self.declaring = Some(self.place_of(d.element));
            (self.precedence, self.level_low) = (d.precedence, d.low);
            let child = d.element;
            if d.simplified {
                let template = self.simplified_template(child, next_template)?;
                self.build.templates[next_template] = Some(template);
                next_template += 1;
                continue;
            }
            match self.doc.kind_of(child) {
                NodeKind::Text if !self.doc.text_of(child).chars().all(xmlchars::is_whitespace) => {
                    return Err(static_error("XTSE0120", "text is not allowed among the declarations"));
                }
                NodeKind::Element => {
                    let (uri, local) = self.name(child);
                    if uri == XSLT_NAMESPACE {
                        match local {
                            "template" => {
                                let template = self.template(child, next_template)?;
                                self.build.templates[next_template] = Some(template);
                                next_template += 1;
                            }
                            "output" => outputs.push(OutputDecl { precedence: d.precedence, module: d.module, element: child, attributes: self.own_attributes(child) }),
                            "global-context-item" => {
                                if !global_context_modules.insert(d.module) {
                                    return Err(static_error("XTSE3087", "a stylesheet module has two xsl:global-context-item declarations"));
                                }
                                let declared = self.global_context_item(child)?;
                                // Section 3.5.6: a library package has no global context item to require.
                                if self.instance != 0 && declared.0 == ContextUse::Required {
                                    return Err(XPathError::new("XTTE0590", "a library package requires a global context item, and only the top-level package has one"));
                                }
                                match &global_context {
                                    Some(earlier) if format!("{earlier:?}") != format!("{declared:?}") => {
                                        return Err(static_error("XTSE3087", "the xsl:global-context-item declarations of the stylesheet differ"));
                                    }
                                    _ => global_context = Some(declared),
                                }
                            }
                            "variable" | "param" => {
                                let mut global = self.global(child, local == "param")?;
                                global.visible = self.global_wins.get(next_global).copied().unwrap_or(true);
                                self.build.globals[self.bases.globals + next_global] = Some(global);
                                next_global += 1;
                            }
                            "function" => {
                                let function = self.function(child)?;
                                self.build.functions[self.bases.functions + next_function] = Some(function);
                                next_function += 1;
                            }
                            "mode" => self.mode_declaration(child)?,
                            "strip-space" | "preserve-space" => self.space_declaration(child, local == "strip-space")?,
                            "namespace-alias" => {}
                            "attribute-set" => self.attribute_set_declaration(child)?,
                            "key" => self.key_declaration(child)?,
                            "accumulator" => accumulators.push(Some(self.accumulator_declaration(child)?)),
                            // Read before the declarations, with the names.
                            "decimal-format" | "character-map" | "expose" | "use-package" => {}
                            d if DECLARATIONS_TO_COME.contains(&d) => return Err(not_yet(&format!("xsl:{d}"))),
                            _ => return Err(static_error("XTSE0010", format!("xsl:{local} is not a declaration"))),
                        }
                    } else if uri.is_empty() {
                        return Err(static_error("XTSE0130", format!("the top-level element {local} is in no namespace")));
                    }
                    // Any other namespace: a user-defined data element, set aside.
                }
                _ => {}
            }
        }
        self.declaring = None;
        self.overriding_declarations()?;
        let mut named_outputs = Vec::new();
        let build_tree = self.output_definitions(&outputs, &mut output, &mut output_method_given, &mut named_outputs)?.unwrap_or(!matches!(output.method, crate::serialize::params::Method::Json | crate::serialize::params::Method::Adaptive));
        self.enter(0);
        // A call to a template another instance is still to compile is checked when all have finished.
        for (t, passed, lenient) in std::mem::take(&mut self.calls) {
            match &self.build.templates[t] {
                Some(template) => check_call(template, &passed, lenient)?,
                None => self.build.calls.push((t, passed, lenient)),
            }
        }
        self.visibilities()?;
        self.set_evaluate_library();
        let exported = |kind: Kind, index: usize| self.components.iter().any(|c| c.kind == kind && c.index == index && c.visibility.exported());
        // The initial function is public or final in the top-level package (section 2.3.5): an xsl:stylesheet's
        // functions are private unless they say otherwise (section 3.5.3.1 exposes its templates and modes only).
        for f in self.bases.functions..self.bases.functions + next_function {
            let initial = self.instance == 0 && exported(Kind::Function, f);
            if let Some(function) = &mut self.build.functions[f] {
                function.initial = initial;
            }
        }
        // A function declared in an xsl:override is in the place of the one it overrides.
        for c in self.components.iter().filter(|c| c.kind == Kind::Function && !c.accepted) {
            if let Some(function) = &mut self.build.functions[c.index] {
                function.initial = self.instance == 0 && c.visibility.exported();
            }
        }
        // What the top-level package accepts as public or final can begin a transformation too (section 2.3).
        let template_names: Vec<(QNameValue, usize)> = self.components.iter().filter(|c| c.kind == Kind::Template && c.visibility.exported()).map(|c| (c.name.clone(), c.index)).collect();
        let is_initial = |n: &QNameValue| n.uri == XSLT_NAMESPACE && n.local == "initial-template";
        let private_initial_template = self.template_names.iter().any(|(n, _)| is_initial(n)) && !template_names.iter().any(|(n, _)| is_initial(n));
        self.modes(default_mode)?;
        if !self.allow_unstreamable {
            super::streamability::check(self, decls)?;
            self.enter(0);
        }
        if self.instance == 0 {
            for c in self.components.iter().filter(|c| c.accepted && c.visibility.exported()) {
                match c.kind {
                    Kind::Function => {
                        if let Some(function) = &mut self.build.functions[c.index] {
                            function.initial = true;
                        }
                    }
                    Kind::Mode => self.build.modes[c.index].mode.initial = true,
                    _ => {}
                }
            }
        }
        // The rules go to the tables with the import precedences of this instance above those of the instances
        // finished before it, which are the ones it uses.
        let first = self.build.precedences;
        let mut next = first;
        for (mut rule, which) in std::mem::take(&mut self.rules) {
            rule.precedence += first;
            rule.low += first;
            next = next.max(rule.precedence + 1);
            let modes = match which {
                // All the modes of this package: not the ones it accepts.
                RuleModes::All => self.mode_ids.iter().copied().filter(|&m| self.build.modes[m].instance == self.instance).collect(),
                RuleModes::Some(list) => list.into_iter().map(|m| self.mode_ids[m]).collect(),
            };
            self.build.rules.push((rule, modes));
        }
        self.build.precedences = next;
        let space = Arc::new(super::strip::SpaceRules { rules: self.space_rules()? });
        for (set, attribute_set) in self.attribute_sets().into_iter().enumerate() {
            // Section 3.5.3.3: a streamable attribute set is overridden by a streamable one.
            if let Some(&(_, original)) = self.set_originals.iter().find(|(s, _)| *s == set)
                && self.build.sets[original].as_ref().is_some_and(|old| old.streamable && !attribute_set.streamable)
            {
                return Err(static_error("XTSE3070", "the attribute set in xsl:override is not streamable, and the one it overrides is"));
            }
            self.build.sets[self.set_places[set]] = Some(attribute_set);
        }
        self.set_cycle()?;
        let keys = self.keys()?;
        self.build.keys.extend(keys);
        self.build.accumulators.extend(self.accumulator_names.iter().filter_map(|&(_, i)| accumulators.get_mut(i).and_then(Option::take)));
        Ok(Top {
            template_names,
            private_initial_template,
            output,
            output_method_given,
            named_outputs,
            xhtml_by_default,
            dynamic_evaluation: self.dynamic_evaluation,
            build_tree,
            base_uri: self.base_uri.clone(),
            default_mode: self.mode_ids[default_mode],
            global_context: global_context.unwrap_or((ContextUse::Optional, None)),
            space,
        })
    }

    /// xsl:global-context-item (section 3.5.6): use (required, optional or absent; XTSE0020) and the item type as
    /// (none with use="absent", XTSE3089).
    fn global_context_item(&mut self, e: u32) -> Result<(ContextUse, Option<SeqTypeC>), XPathError> {
        let context_use = match self.attribute(e, "use").map(str::trim) {
            None | Some("optional") => ContextUse::Optional,
            Some("required") => ContextUse::Required,
            Some("absent") => ContextUse::Absent,
            Some(other) => return Err(static_error("XTSE0020", format!("use=\"{other}\" is not required, optional or absent"))),
        };
        let as_type = match self.owned(e, "as") {
            Some(_) if context_use == ContextUse::Absent => return Err(static_error("XTSE3089", "xsl:global-context-item use=\"absent\" has no as")),
            Some(text) => Some(self.item_type(e, &text)?),
            None => None,
        };
        Ok((context_use, as_type))
    }

    /// The attributes in no namespace of XSLT element e, as its shadow attributes make them (section 3.13.2).
    pub(super) fn own_attributes(&self, e: u32) -> Vec<(String, String)> {
        let shadows = self.shadows[self.module].get(&e);
        let shadowed = |local: &str| shadows.is_some_and(|s| s.iter().any(|(n, _)| n == local));
        let names = self.doc.names();
        let first = self.doc.first_attribute_of(e);
        let mut out: Vec<(String, String)> = (first..first + self.doc.attribute_count_of(e))
            .filter_map(|a| {
                let n = self.doc.attribute_name(a);
                let local = names.local(n.fp);
                (names.uri(n.fp).is_empty() && !local.starts_with('_') && !shadowed(local)).then(|| (local.to_owned(), self.doc.attribute_value(a).to_owned()))
            })
            .collect();
        out.extend(shadows.into_iter().flatten().cloned());
        out
    }

    /// Whether forwards compatible behavior is in effect at e (section 3.10): the [xsl:]version of e, or of its
    /// nearest ancestor that has one, is above 3.0 (xsl:output's version is the output's).
    pub(super) fn forwards(&self, e: u32) -> bool {
        self.effective_version(e).is_some_and(|v| v.trim().parse::<f64>().is_ok_and(|v| v > 3.0))
    }

    /// The effective version of e (section 3.9), as written: the [xsl:]version of the nearest ancestor-or-self that
    /// has one (not xsl:output's, which is another thing); None when none has one.
    pub(super) fn effective_version(&self, e: u32) -> Option<&str> {
        let mut x = e;
        while x != Document::NONE && self.doc.kind_of(x) == NodeKind::Element {
            let version = match self.name(x) {
                (XSLT_NAMESPACE, "output") => None,
                (XSLT_NAMESPACE, _) => self.attribute(x, "version"),
                _ => self.xsl_attribute(x, "version"),
            };
            if version.is_some() {
                return version;
            }
            x = self.doc.parent_of(x);
        }
        None
    }

    /// Whether e is processed with XSLT 1.0 behavior (section 3.9): its effective version is 1.0 - or another one
    /// below 2.0, which the specification leaves to the implementation and XSLT 2.0 gave this behavior. 2.0 behavior
    /// is 3.0's (section 3.9.2), and so is that of a version between the two.
    pub(super) fn version_1_0(&self, e: u32) -> bool {
        self.effective_version(e).is_some_and(|v| v.trim().parse::<f64>().is_ok_and(|v| v < 2.0))
    }

    /// The static context sc of an expression or a pattern in an attribute of e, as XSLT 1.0 behavior has it when e
    /// has that behavior (sections 3.9.1, 5.5.3): XPath 1.0 compatibility mode, and a call of a function that is not
    /// there XTDE1425 when it is evaluated (section 24.1.2).
    pub(super) fn behave_1_0(&self, e: u32, sc: &mut StaticContext) {
        if self.version_1_0(e) {
            sc.compatibility = true;
            sc.missing_function = Some("XTDE1425");
        }
    }

    /// The attributes of the stylesheet's elements (sections 3.5, 3.13, 11.1.2), before anything is compiled: from
    /// start (whose parent has forwards compatible behavior when outer) down, in document order, each element checked
    /// (Compiler::check_element). The children of a top-level element in another namespace are data, not checked.
    pub(super) fn check_from(&mut self, start: u32, outer: bool) -> Result<(), XPathError> {
        let doc = self.doc.clone();
        let root = child_nodes(&doc, 0).into_iter().find(|&n| doc.kind_of(n) == NodeKind::Element).unwrap_or(Document::NONE);
        let stylesheet_root = root != Document::NONE && doc.names().uri(doc.name_of(root).fp) == XSLT_NAMESPACE;
        // Each element with whether a version above 3.0 is in effect at its parent (so no element looks at its
        // ancestors: a deep stylesheet costs its size, not its size times its depth).
        let mut pending = vec![(start, outer)];
        // XSLT elements whose content is checked once the use-when of their children is known.
        let mut contents = Vec::new();
        while let Some((e, outer)) = pending.pop() {
            let Some(forwards) = self.check_element(e, outer)? else {
                continue;
            };
            if !forwards && doc.names().uri(doc.name_of(e).fp) == XSLT_NAMESPACE {
                contents.push(e);
            }
            let data = stylesheet_root && e != root && doc.parent_of(e) == root && doc.names().uri(doc.name_of(e).fp) != XSLT_NAMESPACE;
            if !data && !self.excluded[self.module].contains(&e) {
                // In reverse, so that the elements come off the stack in document order (static evaluation needs it).
                pending.extend(child_nodes(&doc, e).into_iter().rev().filter(|&c| doc.kind_of(c) == NodeKind::Element).map(|c| (c, forwards)));
            }
        }
        contents.into_iter().try_for_each(|e| self.check_content(e))
    }

    /// The content of the XSLT element e where section D gives it no sequence constructor: none (EMPTY_ELEMENTS,
    /// XTSE0260 for an element or text that is not stripped whitespace), or only the elements ELEMENT_CONTENT names
    /// (XTSE0010 for another element or text); and its parent, for a part of certain elements (PART_PARENTS, XTSE0010).
    fn check_content(&self, e: u32) -> Result<(), XPathError> {
        let local = self.name(e).1;
        if let Some((_, parents)) = PART_PARENTS.iter().find(|(name, _)| *name == local) {
            let p = self.doc.parent_of(e);
            let fits = p != crate::tree::Document::NONE
                && self.doc.kind_of(p) == NodeKind::Element
                && self.name(p).0 == XSLT_NAMESPACE
                && parents.contains(&self.name(p).1);
            if !fits {
                let names: Vec<String> = parents.iter().map(|a| format!("xsl:{a}")).collect();
                return Err(static_error("XTSE0010", format!("xsl:{local} is a child of {} only", names.join(", "))));
            }
        }
        let blank = |c: u32| self.doc.kind_of(c) == NodeKind::Text && self.doc.text_of(c).chars().all(xmlchars::is_whitespace);
        if EMPTY_ELEMENTS.contains(&local) {
            let preserved = self.preserves_space(e);
            if self.children(e).into_iter().any(|c| matches!(self.doc.kind_of(c), NodeKind::Element | NodeKind::Text) && (!blank(c) || preserved)) {
                return Err(static_error("XTSE0260", format!("xsl:{local} must be empty")));
            }
        } else if let Some((_, allowed)) = ELEMENT_CONTENT.iter().find(|(name, _)| *name == local) {
            for c in self.children(e) {
                let fits = match self.doc.kind_of(c) {
                    NodeKind::Element => self.name(c).0 == XSLT_NAMESPACE && allowed.contains(&self.name(c).1),
                    NodeKind::Text => blank(c),
                    _ => true,
                };
                if !fits {
                    let names: Vec<String> = allowed.iter().map(|a| format!("xsl:{a}")).collect();
                    return Err(static_error("XTSE0010", format!("xsl:{local} holds only {}", names.join(", "))));
                }
            }
        }
        Ok(())
    }

    /// The whole stylesheet tree under root, checked (a simplified stylesheet module).
    pub(super) fn check_attributes(&mut self, root: u32) -> Result<(), XPathError> {
        self.check_from(root, false)
    }

    /// The outermost element of a module checked alone (its declarations are checked as the modules are walked):
    /// whether forwards compatible behavior is in effect there.
    pub(super) fn check_root(&mut self, root: u32) -> Result<bool, XPathError> {
        Ok(self.check_element(root, false)?.unwrap_or(false))
    }

    /// Element e of the stylesheet, before anything is compiled (outer: forwards compatible behavior at its parent):
    /// its [xsl:]use-when (a shadow _use-when first), which may exclude it with its content (None; the outermost
    /// element keeps its attributes, section 3.13.1); then an XSLT element's other shadow attributes (section 3.13.2);
    /// then its attributes - an XSLT element's in no namespace or the XSLT namespace are its own or the standard ones
    /// (XTSE0090), a literal result element's in the XSLT namespace the ones section 11.1.2 defines (XTSE0805) - not
    /// where a version above 3.0 is in effect (section 3.10); expand-text is a boolean (XTSE0020), version a decimal
    /// (XTSE0110), extension-element-prefixes names declared prefixes (XTSE1430) of no reserved namespace (XTSE0085).
    /// Types and validation on a literal result element come later (KXNI0001). Some(whether forwards compatible
    /// behavior is in effect at e).
    pub(super) fn check_element(&mut self, e: u32, outer: bool) -> Result<Option<bool>, XPathError> {
        const STANDARD: &[&str] =
            &["default-collation", "default-mode", "default-validation", "exclude-result-prefixes", "expand-text", "extension-element-prefixes", "use-when", "version", "xpath-default-namespace"];
        const LITERAL: &[&str] = &[
            "default-collation", "default-mode", "default-validation", "exclude-result-prefixes", "expand-text", "extension-element-prefixes", "inherit-namespaces",
            "type", "use-attribute-sets", "use-when", "validation", "version", "xpath-default-namespace",
        ];
        // Names borrowed from the document, not from the compiler (which marks exclusions as it goes).
        let doc = self.doc.clone();
        let n = doc.name_of(e);
        let (uri, local) = (doc.names().uri(n.fp), doc.names().local(n.fp));
        let xslt = uri == XSLT_NAMESPACE;
        let outermost = doc.kind_of(doc.parent_of(e)) == NodeKind::Document;
        let own = ATTRIBUTES.iter().find(|(name, _)| *name == local).map(|(_, a)| *a);
        if xslt {
            self.evaluate_shadows(e, |target| target == "use-when")?;
        }
        let use_when = if xslt { self.attribute(e, "use-when") } else { self.xsl_attribute(e, "use-when") }.map(str::to_owned);
        // Where forwards compatible behavior is in effect, an XSLT element this version does not define is set
        // aside or falls back whatever its attributes are (section 3.10): an error in its use-when is not one. A limit
        // of the compilation is no error of the expression's.
        let unknown = xslt && own.is_none() && outer;
        if let Some(text) = use_when
            && !match self.use_when(e, &text) {
                Err(e) if unknown && !e.code.starts_with("KX") => true,
                kept => kept?,
            }
        {
            self.excluded[self.module].insert(e);
            if !outermost {
                return Ok(None);
            }
        }
        if xslt {
            let permitted = |target: &str| target != "use-when" && (STANDARD.contains(&target) || own.is_some_and(|o| o.contains(&target)));
            self.evaluate_shadows(e, permitted)?;
        }
        // This processor is not schema-aware (section 27.2): an xsl:import-schema declaration that use-when keeps is
        // XTSE1650, reported here so that it comes before what refers to the schema's types (XTSE1660).
        if xslt && local == "import-schema" && !outermost && doc.kind_of(doc.parent_of(doc.parent_of(e))) == NodeKind::Document {
            return Err(static_error("XTSE1650", "a processor that is not schema-aware has no xsl:import-schema"));
        }
        let own_version = match (xslt, local) {
            (true, "output") => None,
            (true, _) => self.attribute(e, "version"),
            (false, _) => self.xsl_attribute(e, "version"),
        };
        let forwards = own_version.map_or(outer, |v| v.trim().parse::<f64>().is_ok_and(|v| v > 3.0));
        let mut extension_lists = Vec::new();
        let first = doc.first_attribute_of(e);
        for a in first..first + doc.attribute_count_of(e) {
            let an = doc.attribute_name(a);
            let names = doc.names();
            let a_uri = names.uri(an.fp);
            let mut a_local = names.local(an.fp);
            let mut value = doc.attribute_value(a).trim();
            if xslt && a_uri.is_empty() {
                // _N stands for N, whose own attribute is then set aside (also its errors).
                let shadow_of = |name: &str| self.shadows[self.module].get(&e).and_then(|s| s.iter().find(|(t, _)| t == name)).map(|(_, v)| v.as_str());
                if let Some(target) = a_local.strip_prefix('_') {
                    if let Some(v) = shadow_of(target) {
                        (a_local, value) = (target, v.trim());
                    }
                } else if shadow_of(a_local).is_some() {
                    continue;
                }
            }
            let standard = if xslt { a_uri.is_empty() } else { a_uri == XSLT_NAMESPACE };
            if standard && a_local == "expand-text" && !matches!(value, "yes" | "no" | "true" | "false" | "1" | "0") {
                return Err(static_error("XTSE0020", format!("[xsl:]expand-text=\"{value}\" is not yes or no")));
            }
            if standard && a_local == "version" && !(xslt && local == "output") && !is_decimal(value) {
                return Err(static_error("XTSE0110", format!("[xsl:]version=\"{value}\" is not a number")));
            }
            if standard && a_local == "extension-element-prefixes" {
                extension_lists.push(value.to_owned());
            }
            if xslt && own.is_some() && (a_uri.is_empty() || a_uri == XSLT_NAMESPACE) {
                let known = a_uri.is_empty() && (STANDARD.contains(&a_local) || own.is_some_and(|o| o.contains(&a_local)));
                if !known && !forwards {
                    return Err(static_error("XTSE0090", format!("xsl:{local} has no attribute {a_local}")));
                }
            }
            if !xslt && a_uri == XSLT_NAMESPACE && !LITERAL.contains(&a_local) && !forwards {
                return Err(static_error("XTSE0805", format!("xsl:{a_local} is not an attribute of a literal result element")));
            }
            // This processor is not schema-aware (section 27.2, XTSE1660): no [xsl:]type, and [xsl:]validation and
            // [xsl:]default-validation only strip, preserve or lax - which change nothing where there are no types.
            let known = if xslt { a_uri.is_empty() && (STANDARD.contains(&a_local) || own.is_some_and(|o| o.contains(&a_local))) } else { a_uri == XSLT_NAMESPACE };
            if known {
                match a_local {
                    "type" => return Err(static_error("XTSE1660", "a processor that is not schema-aware has no [xsl:]type attribute")),
                    // default-validation is preserve or strip (section 3.7), validation also lax.
                    "validation" | "default-validation" => match value {
                        "strip" | "preserve" => {}
                        "lax" if a_local == "validation" => {}
                        "strict" => return Err(static_error("XTSE1660", format!("a processor that is not schema-aware has no [xsl:]{a_local}=\"strict\""))),
                        other => return Err(static_error("XTSE0020", format!("[xsl:]{a_local}=\"{other}\" is not a value it takes"))),
                    },
                    _ => {}
                }
            }
        }
        // XTSE0080 (section 3.7.1): a declaration's name in a reserved namespace (xsl:initial-template is the one
        // template name there); a name that is no QName is reported where the declaration is read.
        if xslt
            && NAMED_IN_NO_RESERVED_NAMESPACE.contains(&local)
            && let Some(text) = self.attribute(e, "name").map(str::to_owned)
            && let Ok(name) = self.qname(e, &text)
            && super::declarations::RESERVED_NAMESPACES.contains(&name.uri.as_str())
            && !(local == "template" && name.uri == XSLT_NAMESPACE && name.local == "initial-template")
        {
            return Err(static_error("XTSE0080", format!("the name {text} of xsl:{local} is in a reserved namespace")));
        }
        for list in extension_lists {
            self.check_extension_prefixes(e, &list)?;
        }
        Ok(Some(forwards))
    }

    /// [xsl:]extension-element-prefixes on e (section 24.2.1): each prefix declared there (#default: the default
    /// namespace; XTSE1430), none of a reserved namespace (XTSE0085).
    fn check_extension_prefixes(&mut self, e: u32, list: &str) -> Result<(), XPathError> {
        let bindings = self.bindings(e);
        for token in list.split(xmlchars::is_whitespace).filter(|t| !t.is_empty()) {
            let prefix = if token == "#default" { "" } else { token };
            let Some((_, uri)) = bindings.iter().find(|(p, _)| p == prefix) else {
                return Err(static_error("XTSE1430", format!("the extension element prefix {token} is not declared")));
            };
            if uri == XSLT_NAMESPACE || super::declarations::RESERVED_NAMESPACES.contains(&uri.as_str()) {
                return Err(static_error("XTSE0085", format!("the extension element prefix {token} is bound to a reserved namespace")));
            }
            self.extensions[self.module] = true;
        }
        Ok(())
    }

    /// The extension namespaces in effect at e (section 24.2.1): those [xsl:]extension-element-prefixes designates on
    /// e and its ancestors.
    pub(super) fn extension_uris(&self, e: u32) -> Vec<String> {
        let mut out = Vec::new();
        if !self.extensions[self.module] {
            return out;
        }
        let mut x = e;
        while x != Document::NONE && self.doc.kind_of(x) == NodeKind::Element {
            let list = if self.name(x).0 == XSLT_NAMESPACE { self.attribute(x, "extension-element-prefixes") } else { self.xsl_attribute(x, "extension-element-prefixes") };
            if let Some(list) = list {
                let bindings = self.bindings(x);
                for token in list.split(xmlchars::is_whitespace).filter(|t| !t.is_empty()) {
                    let prefix = if token == "#default" { "" } else { token };
                    out.extend(bindings.iter().filter(|(p, _)| p == prefix).map(|(_, u)| u.clone()));
                }
            }
            x = self.doc.parent_of(x);
        }
        out
    }

    /// e's children but the elements [xsl:]use-when excludes (none when e itself is excluded).
    /// Whether e has content (section 4.3): an element, or text that is not all white space - comments and
    /// processing instructions are none, nor what use-when excludes.
    pub(super) fn has_content(&self, e: u32) -> bool {
        self.children(e).into_iter().any(|c| match self.doc.kind_of(c) {
            NodeKind::Element => true,
            NodeKind::Text => !self.doc.text_of(c).chars().all(xmlchars::is_whitespace),
            _ => false,
        })
    }

    pub(super) fn children(&self, e: u32) -> Vec<u32> {
        let excluded = &self.excluded[self.module];
        if excluded.contains(&e) {
            return Vec::new();
        }
        child_nodes(&self.doc, e).into_iter().filter(|c| !excluded.contains(c)).collect()
    }

    /// A simplified stylesheet module included or imported (section 3.8): its literal result element as the body of a
    /// template rule match="/" in the unnamed mode (index: the template's place).
    fn simplified_template(&mut self, root: u32, index: usize) -> Result<Template, XPathError> {
        self.scope.clear();
        self.frame_size = 0;
        let body = vec![self.literal_element(root)?];
        let template = Template { params: Vec::new(), body, as_type: None, context_use: ContextUse::Optional, context_as: None, frame_size: self.frame_size, snapshot_safe: false, shell: None, applies: Vec::new(), document_only: false, document_plan: None };
        let rule = Rule { patterns: vec![Pattern::Root], priority: -0.5, template: index, precedence: self.precedence, low: self.level_low, motionless: true };
        self.rules.push((rule, RuleModes::Some(vec![0])));
        Ok(template)
    }

    /// e's base URI (section 5.4's static base URI): the stylesheet's, with the xml:base attributes of e and its
    /// ancestors resolved against it, outermost first.
    pub(super) fn element_base_uri(&self, e: u32) -> String {
        let mut values = Vec::new();
        // An element of a module read from another external entity than its parent has that entity's URI.
        let mut outermost = self.base_uri.as_str();
        let mut x = e;
        while x != Document::NONE && self.doc.kind_of(x) == NodeKind::Element {
            if let Some(v) = self.attribute_in(x, XML_NAMESPACE, "base") {
                values.push(v.trim());
                if crate::core::uri::is_absolute(v.trim()) {
                    break;
                }
            }
            if let Some(entity) = self.doc.entity_base_of(x) {
                outermost = entity;
                break;
            }
            x = self.doc.parent_of(x);
        }
        let mut base = outermost.to_owned();
        for v in values.into_iter().rev() {
            base = if crate::core::uri::is_absolute(v) || base.is_empty() { v.to_owned() } else { crate::core::uri::resolve_reference(v, &base).unwrap_or_else(|| v.to_owned()) };
        }
        base
    }

    /// Whether xml:space="preserve" is in effect at e.
    pub(super) fn preserves_space(&self, e: u32) -> bool {
        let mut x = e;
        while x != Document::NONE && self.doc.kind_of(x) == NodeKind::Element {
            match self.attribute_in(x, XML_NAMESPACE, "space") {
                Some("preserve") => return true,
                Some("default") => return false,
                _ => {}
            }
            x = self.doc.parent_of(x);
        }
        false
    }

    /// Whether expand-text="yes" (or true, 1) is in effect at e.
    pub(super) fn expands_text(&self, e: u32) -> bool {
        self.inherited(e, "expand-text").is_some_and(|v| matches!(v.trim(), "yes" | "true" | "1"))
    }

    /// Text of the stylesheet as an instruction: a text value template where expand-text is in effect at e.
    pub(super) fn text_instruction(&mut self, e: u32, text: &str) -> Result<Instr, XPathError> {
        if self.expands_text(e) {
            let avt = self.value_template(e, text, false)?;
            return Ok(Instr::TextTemplate(avt));
        }
        Ok(Instr::Text(text.to_owned()))
    }

    /// The sequence constructor that is parent's content. A variable it binds is in scope for the instructions after
    /// it, to the end of parent.
    pub(super) fn body(&mut self, parent: u32) -> Result<Body, XPathError> {
        let mark = self.scope.len();
        let result = self.body_in_scope(parent);
        self.scope.truncate(mark);
        result
    }

    /// The sequence constructor of nodes, children of parent, its variables in scope to its end only.
    pub(super) fn body_of_nodes(&mut self, parent: u32, nodes: &[u32]) -> Result<Body, XPathError> {
        let mark = self.scope.len();
        let result = self.body_of(parent, nodes);
        self.scope.truncate(mark);
        result
    }

    pub(super) fn body_in_scope(&mut self, parent: u32) -> Result<Body, XPathError> {
        let nodes = self.children(parent);
        self.body_of(parent, &nodes)
    }

    /// The sequence constructor of nodes, children of parent (KXLM0004 past MAX_NESTING of them inside one another).
    pub(super) fn body_of(&mut self, parent: u32, nodes: &[u32]) -> Result<Body, XPathError> {
        if self.depth >= MAX_NESTING {
            return Err(XPathError::new("KXLM0004", format!("the stylesheet's sequence constructors nest deeper than the limit of {MAX_NESTING}")));
        }
        self.depth += 1;
        let mark = self.scope.len();
        let result = self.body_nodes(parent, nodes);
        self.depth -= 1;
        // Compiled all the same, so that its static errors are reported; an empty one stays empty (what a static
        // rule says of content is said of it).
        let mut body = result?;
        let conditional = super::conditional::is_conditional(&body)?;
        // The variables it binds that no expression referred to are left out: a variable that is not referenced
        // need not be evaluated, and its value could only raise an error (section 9.11: whether it is, is
        // implementation-dependent).
        let unused: Vec<usize> = self.scope.get(mark..).unwrap_or_default().iter().filter(|l| !l.used).map(|l| l.slot).collect();
        if !unused.is_empty() {
            let mut kept = Vec::with_capacity(body.len());
            for instruction in body {
                if matches!(&instruction, Instr::Variable { slot, .. } if unused.contains(slot)) {
                    // Its place goes with it: a body nothing is left of is empty.
                    if matches!(kept.last(), Some(Instr::At(..))) {
                        kept.pop();
                    }
                } else {
                    kept.push(instruction);
                }
            }
            body = kept;
        }
        if conditional {
            body = vec![Instr::Conditional(body)];
        }
        Ok(body)
    }

    /// Whether whitespace text in parent, after the node before (if any) and ending with last, goes whatever
    /// xml:space says (section 4.3): its parent is one of WHITESPACE_PARENTS, it comes right before an xsl:param,
    /// xsl:sort, xsl:context-item or xsl:on-completion, or right after an xsl:catch.
    fn stripped_regardless(&self, parent: u32, before: Option<u32>, last: u32) -> bool {
        let xslt = |n: u32, locals: &[&str]| self.doc.kind_of(n) == NodeKind::Element && matches!(self.name(n), (XSLT_NAMESPACE, local) if locals.contains(&local));
        let next = self.doc.next_sibling_of(last);
        xslt(parent, WHITESPACE_PARENTS) || (next != crate::tree::Document::NONE && xslt(next, &["param", "sort", "context-item", "on-completion"])) || before.is_some_and(|b| xslt(b, &["catch"]))
    }

    fn body_nodes(&mut self, parent: u32, nodes: &[u32]) -> Result<Body, XPathError> {
        let mut out = Vec::new();
        let mut i = 0;
        while i < nodes.len() {
            let child = nodes[i];
            i += 1;
            match self.doc.kind_of(child) {
                // Comments and processing instructions are removed and the text nodes around them merged, then a
                // whitespace text node is stripped (section 4.3).
                NodeKind::Text | NodeKind::Comment | NodeKind::ProcessingInstruction => {
                    let start = i - 1;
                    let mut text = String::new();
                    let mut run = child;
                    loop {
                        if self.doc.kind_of(run) == NodeKind::Text {
                            text.push_str(self.doc.text_of(run));
                        }
                        match nodes.get(i) {
                            Some(&next) if matches!(self.doc.kind_of(next), NodeKind::Text | NodeKind::Comment | NodeKind::ProcessingInstruction) => {
                                run = next;
                                i += 1;
                            }
                            _ => break,
                        }
                    }
                    if text.is_empty() || (text.chars().all(xmlchars::is_whitespace) && (!self.preserves_space(parent) || self.stripped_regardless(parent, start.checked_sub(1).map(|k| nodes[k]), run))) {
                        continue;
                    }
                    // A text value template is evaluated, and can fail: its place is the element the text is in.
                    let (module, line) = self.place_of(parent);
                    let instruction = self.text_instruction(parent, &text).map_err(|e| e.in_module(&module, line))?;
                    if line != 0 && matches!(instruction, Instr::TextTemplate(_)) {
                        out.push(Instr::At(module, line));
                    }
                    out.push(instruction);
                }
                NodeKind::Element => {
                    // Its place first: for an error in what it compiles to, and here for one in compiling it.
                    let (module, line) = self.place_of(child);
                    let compiled = self.element_instruction(child).map_err(|e| e.in_module(&module, line))?;
                    if let Some(instruction) = compiled {
                        if line != 0 {
                            out.push(Instr::At(module, line));
                        }
                        out.push(instruction);
                    }
                }
                _ => {}
            }
        }
        Ok(out)
    }

    /// What an element in a sequence constructor compiles to: an instruction, an extension instruction or a literal
    /// result element (None for an instruction that produces nothing).
    fn element_instruction(&mut self, child: u32) -> Result<Option<Instr>, XPathError> {
        if self.name(child).0 == XSLT_NAMESPACE {
            return self.instruction(child);
        }
        if self.extensions[self.module] && self.extension_uris(child).iter().any(|u| u == self.name(child).0) {
            // An extension instruction (section 24.2). EXSLT's exsl:document is the one this processor has, an
            // xsl:result-document by the attributes the two share; another does its fallback.
            if self.name(child) == (super::functions::EXSLT_COMMON_NAMESPACE, "document") {
                return Ok(Some(self.result_document(child)?));
            }
            return Ok(Some(match self.fallbacks(child)? {
                Some(body) => Instr::Block(body),
                None => Instr::Unavailable(format!("Q{{{}}}{}", self.name(child).0, self.name(child).1)),
            }));
        }
        Ok(Some(self.literal_element(child)?))
    }

    /// An attribute's value as owned text (so the compiler may go on borrowing itself).
    pub(super) fn owned(&self, e: u32, local: &str) -> Option<String> {
        self.attribute(e, local).map(str::to_owned)
    }

    /// The expression of a required attribute (XTSE0010 when it is missing).
    pub(super) fn required_xpath(&mut self, e: u32, local: &str) -> Result<Expr, XPathError> {
        let Some(text) = self.owned(e, local) else {
            return Err(static_error("XTSE0010", format!("xsl:{} needs a {local} attribute", self.name(e).1)));
        };
        self.xpath(e, &text)
    }

    pub(super) fn optional_xpath(&mut self, e: u32, local: &str) -> Result<Option<Expr>, XPathError> {
        self.owned(e, local).map(|s| self.xpath(e, &s)).transpose()
    }

    pub(super) fn optional_avt(&mut self, e: u32, local: &str) -> Result<Option<Avt>, XPathError> {
        self.owned(e, local).map(|s| self.avt(e, &s)).transpose()
    }

    pub(super) fn required_avt(&mut self, e: u32, local: &str) -> Result<Avt, XPathError> {
        let Some(text) = self.owned(e, local) else {
            return Err(static_error("XTSE0010", format!("xsl:{} needs a {local} attribute", self.name(e).1)));
        };
        self.avt(e, &text)
    }

    /// Simple content (section 5.7.2): the select attribute or the content, not both (code: the instruction's error).
    /// xsl:comment, xsl:processing-instruction and xsl:namespace join content's strings with a space too.
    pub(super) fn content(&mut self, e: u32, both: &str) -> Result<Content, XPathError> {
        let select = self.optional_xpath(e, "select")?;
        let separator = self.optional_avt(e, "separator")?;
        let body = self.body(e)?;
        if select.is_some() && !body.is_empty() {
            return Err(static_error(both, format!("xsl:{} has both a select attribute and content", self.name(e).1)));
        }
        let spaced = matches!(self.name(e).1, "comment" | "processing-instruction" | "namespace");
        let first = self.name(e).1 == "value-of" && select.is_some() && separator.is_none() && self.version_1_0(e);
        Ok(Content { select, body, separator, spaced, first })
    }

    /// yes/no attribute (with its default): yes, true, 1 or no, false, 0 (XTSE0020 for anything else).
    pub(super) fn yes_no(&self, e: u32, local: &str, default: bool) -> Result<bool, XPathError> {
        match self.attribute(e, local).map(str::trim) {
            None => Ok(default),
            Some("yes" | "true" | "1") => Ok(true),
            Some("no" | "false" | "0") => Ok(false),
            Some(other) => Err(static_error("XTSE0020", format!("{local}=\"{other}\" is not yes or no"))),
        }
    }

    /// The sequence constructors of e's xsl:fallback children, one after another (section 24.2.3); None when it has
    /// none.
    pub(super) fn fallbacks(&mut self, e: u32) -> Result<Option<Body>, XPathError> {
        let mut body = Vec::new();
        let mut any = false;
        for child in self.children(e) {
            if self.doc.kind_of(child) == NodeKind::Element && self.name(child) == (XSLT_NAMESPACE, "fallback") {
                any = true;
                body.extend(self.body(child)?);
            }
        }
        Ok(any.then_some(body))
    }

    /// A variable or parameter that is not top-level is not static (section 9.6; XTSE0020).
    pub(super) fn not_static(&self, e: u32) -> Result<(), XPathError> {
        if self.yes_no(e, "static", false)? {
            return Err(static_error("XTSE0020", format!("a local xsl:{} is not static", self.name(e).1)));
        }
        Ok(())
    }

    /// An xsl:variable (section 9.3): its value compiled outside its own scope, then the name bound to a new slot.
    pub(super) fn variable(&mut self, e: u32) -> Result<Instr, XPathError> {
        self.not_static(e)?;
        let Some(name) = self.owned(e, "name") else {
            return Err(static_error("XTSE0010", "xsl:variable needs a name attribute"));
        };
        let name = self.qname(e, &name)?;
        let value = self.value(e)?;
        let slot = self.frame_size;
        self.frame_size += 1;
        self.scope.push(Local { name, slot, used: false });
        Ok(Instr::Variable { slot, value })
    }

    /// A variable's or parameter's value: select or content (XTSE0620 for both), and as.
    pub(super) fn value(&mut self, e: u32) -> Result<Value, XPathError> {
        let select = self.optional_xpath(e, "select")?;
        let as_type = match self.owned(e, "as") {
            Some(text) => Some(parse_resolved_sequence_type(&text, &self.static_context(e)?)?),
            None => None,
        };
        let body = self.body(e)?;
        if select.is_some() && !body.is_empty() {
            return Err(static_error("XTSE0620", "a variable has both a select attribute and content"));
        }
        Ok(Value { select, body, as_type, base_uri: self.element_base_uri(e) })
    }

    /// e's select compiled: its address noted if a streamed xsl:source-document folds it (Compiler::folds).
    fn note_fold(&mut self, e: u32, select: Option<&Expr>) {
        if let (Some(select), Some(f)) = (select, self.folds.iter_mut().find(|f| f.0 == e)) {
            f.1 = Arc::as_ptr(&select.xpath) as usize;
        }
    }

    /// An XSLT instruction (None for one that produces nothing, xsl:fallback).
    pub(super) fn instruction(&mut self, e: u32) -> Result<Option<Instr>, XPathError> {
        let local = self.name(e).1.to_owned();
        Ok(Some(match local.as_str() {
            "value-of" => {
                let content = self.content(e, "XTSE0870")?;
                self.note_fold(e, content.select.as_ref());
                if self.yes_no(e, "disable-output-escaping", false)? { Instr::Unescaped(Box::new(UnescapedText::ValueOf(content))) } else { Instr::ValueOf(content) }
            }
            "text" => {
                let mut text = String::new();
                for child in self.children(e) {
                    match self.doc.kind_of(child) {
                        NodeKind::Text => text.push_str(self.doc.text_of(child)),
                        NodeKind::Element => return Err(static_error("XTSE0010", "xsl:text holds text only")),
                        _ => {}
                    }
                }
                // An empty xsl:text still constructs a (zero-length) text node (section 11.4.2).
                let instruction = self.text_instruction(e, &text)?;
                if self.yes_no(e, "disable-output-escaping", false)? {
                    match instruction {
                        Instr::TextTemplate(avt) => Instr::Unescaped(Box::new(UnescapedText::Template(avt))),
                        _ => Instr::Unescaped(Box::new(UnescapedText::Text(text))),
                    }
                } else {
                    instruction
                }
            }
            "if" => {
                let test = self.required_xpath(e, "test")?;
                Instr::If { test, body: self.body(e)? }
            }
            "choose" => {
                let mut whens = Vec::new();
                let mut otherwise = None;
                for child in self.children(e) {
                    match self.doc.kind_of(child) {
                        NodeKind::Element if self.name(child) == (XSLT_NAMESPACE, "when") && otherwise.is_none() => {
                            let test = self.required_xpath(child, "test")?;
                            whens.push((test, self.body(child)?));
                        }
                        NodeKind::Element if self.name(child) == (XSLT_NAMESPACE, "otherwise") && otherwise.is_none() => otherwise = Some(self.body(child)?),
                        NodeKind::Element => return Err(static_error("XTSE0010", "xsl:choose holds xsl:when elements, then at most one xsl:otherwise")),
                        NodeKind::Text if !self.doc.text_of(child).chars().all(xmlchars::is_whitespace) => {
                            return Err(static_error("XTSE0010", "xsl:choose holds no text"));
                        }
                        _ => {}
                    }
                }
                if whens.is_empty() {
                    return Err(static_error("XTSE0010", "xsl:choose needs at least one xsl:when"));
                }
                Instr::Choose { whens, otherwise }
            }
            "for-each" => {
                let select = self.required_xpath(e, "select")?;
                let (sorts, rest) = self.leading_sorts(e);
                let sort = self.sort_keys(&sorts)?;
                Instr::ForEach { select, sort, body: self.body_of_nodes(e, &rest)? }
            }
            "perform-sort" => {
                // Section 13.2: xsl:sort+, then the sequence constructor - with select, only xsl:fallback
                // (XTSE1040).
                let select = self.optional_xpath(e, "select")?;
                let (sorts, rest) = self.leading_sorts(e);
                if sorts.is_empty() {
                    return Err(static_error("XTSE0010", "xsl:perform-sort needs at least one xsl:sort, before its other content"));
                }
                let sort = self.sort_keys(&sorts)?;
                if select.is_some()
                    && rest.iter().any(|&c| match self.doc.kind_of(c) {
                        NodeKind::Element => self.name(c) != (XSLT_NAMESPACE, "fallback"),
                        NodeKind::Text => !self.doc.text_of(c).chars().all(xmlchars::is_whitespace),
                        _ => false,
                    })
                {
                    return Err(static_error("XTSE1040", "xsl:perform-sort with a select attribute has content other than xsl:sort and xsl:fallback"));
                }
                let body = if select.is_some() { Vec::new() } else { self.body_of_nodes(e, &rest)? };
                Instr::PerformSort { select, sort, body }
            }
            "variable" => self.variable(e)?,
            "copy-of" => {
                let select = self.required_xpath(e, "select")?;
                let (copy_namespaces, accumulators) = (self.yes_no(e, "copy-namespaces", true)?, self.yes_no(e, "copy-accumulators", false)?);
                let children = copy_namespaces && !accumulators && (self.copies_children(e) || self.flat_document(e));
                Instr::CopyOf { select, copy_namespaces, accumulators, base: self.element_base_uri(e).into(), children }
            }
            // A copy of the document node into an element's content is its children's copy (Compiler::flat_document).
            "copy" | "document" if self.flat_document(e) => Instr::Block(self.body(e)?),
            "copy" => {
                let select = self.optional_xpath(e, "select")?;
                let copy_namespaces = self.yes_no(e, "copy-namespaces", true)?;
                let inherit = self.yes_no(e, "inherit-namespaces", true)?;
                let sets = self.used_attribute_sets(e, self.attribute(e, "use-attribute-sets"))?;
                Instr::Copy { select, copy_namespaces, inherit, sets, body: self.body(e)?, base: self.element_base_uri(e).into() }
            }
            "element" => {
                let name = self.required_avt(e, "name")?;
                let namespace = self.optional_avt(e, "namespace")?;
                let bindings = self.bindings(e);
                let inherit = self.yes_no(e, "inherit-namespaces", true)?;
                let sets = self.used_attribute_sets(e, self.attribute(e, "use-attribute-sets"))?;
                Instr::ComputedElement { name, namespace, bindings, sets, inherit, body: self.body(e)? }
            }
            "attribute" => {
                let name = self.required_avt(e, "name")?;
                let namespace = self.optional_avt(e, "namespace")?;
                let bindings = self.bindings(e);
                Instr::ComputedAttribute { name, namespace, bindings, value: self.content(e, "XTSE0840")? }
            }
            "comment" => Instr::Comment(self.content(e, "XTSE0940")?),
            "processing-instruction" => {
                let name = self.required_avt(e, "name")?;
                Instr::ProcessingInstruction { name, value: self.content(e, "XTSE0880")? }
            }
            "namespace" => {
                let name = self.required_avt(e, "name")?;
                Instr::Namespace { name, value: self.content(e, "XTSE0910")? }
            }
            "document" => Instr::Document(self.body(e)?),
            "message" => {
                let terminate = self.optional_avt(e, "terminate")?;
                // Written without curly brackets, a value that is no boolean is a static error (section 2.9).
                if let Some(text) = terminate.as_ref().and_then(super::sort::fixed)
                    && !matches!(text.trim(), "yes" | "no" | "true" | "false" | "1" | "0")
                {
                    return Err(static_error("XTSE0020", format!("terminate=\"{text}\" is not yes or no")));
                }
                let error_code = self.optional_avt(e, "error-code")?;
                let bindings = self.bindings(e);
                // select and the sequence constructor may come together (section 23.1).
                let value = Content { select: self.optional_xpath(e, "select")?, body: self.body(e)?, separator: None, spaced: false, first: false };
                Instr::Message { value, terminate, error_code, bindings }
            }
            "sequence" => {
                // select or the contained sequence constructor (XTSE3185 for both; xsl:fallback is not part of it).
                let body = self.body(e)?;
                match self.optional_xpath(e, "select")? {
                    Some(_) if !body.is_empty() => return Err(static_error("XTSE3185", "xsl:sequence has both a select attribute and content")),
                    Some(select) => {
                        self.note_fold(e, Some(&select));
                        Instr::Sequence(select)
                    }
                    None => Instr::Block(body),
                }
            }
            "apply-templates" => {
                let implicit = self.attribute(e, "select").is_none();
                let select = match self.owned(e, "select") {
                    Some(s) => self.xpath(e, &s)?,
                    None => self.xpath(e, "child::node()")?,
                };
                let mode_text = self.owned(e, "mode");
                // The mode among those this package names, then its place in the tables.
                let named = match mode_text.as_deref().map(str::trim) {
                    None | Some("#default") => Some(self.default_mode(e)?),
                    Some("#current") => None,
                    Some("#unnamed") => Some(0),
                    Some(q) => {
                        let name = self.qname(e, q)?;
                        Some(self.mode_index(name))
                    }
                };
                let mode = match named {
                    Some(m) => {
                        self.refer_to_mode(m);
                        ModeRef::Mode(self.mode_ids[m])
                    }
                    None => ModeRef::Current,
                };
                let params = self.with_params(e)?;
                let sorts: Vec<u32> = self.children(e).into_iter().filter(|&c| self.doc.kind_of(c) == NodeKind::Element && self.name(c) == (XSLT_NAMESPACE, "sort")).collect();
                let sort = self.sort_keys(&sorts)?;
                Instr::ApplyTemplates { select, implicit, mode, params, sort }
            }
            "call-template" => {
                let Some(name) = self.owned(e, "name") else {
                    return Err(static_error("XTSE0010", "xsl:call-template needs a name attribute"));
                };
                let name = self.qname(e, &name)?;
                let template = match self.original {
                    // Section 3.5.3.4: in a named template of an xsl:override, the template it overrides.
                    Some((Kind::Template, _, true)) if super::overrides::is_original(&name) => {
                        return Err(static_error("XTSE3075", "xsl:original names an abstract template"));
                    }
                    Some((Kind::Template, original, false)) if super::overrides::is_original(&name) => original,
                    _ => match self.template_names.iter().find(|(n, _)| same_name(n, &name)) {
                        Some(&(_, t)) => t,
                        None => return Err(static_error("XTSE0650", format!("there is no template named {}", name.local))),
                    },
                };
                let params = self.with_params(e)?;
                self.calls.push((template, params.iter().filter(|p| !p.tunnel).map(|p| p.name.clone()).collect(), self.version_1_0(e)));
                Instr::CallTemplate { template, params }
            }
            "next-match" => Instr::NextMatch { params: self.with_params(e)? },
            "evaluate" => self.evaluate(e)?,
            "apply-imports" if self.override_rule => {
                return Err(static_error("XTSE3460", "xsl:apply-imports is in a template rule of xsl:override: xsl:next-match invokes the rule overridden"));
            }
            "apply-imports" => Instr::ApplyImports { params: self.with_params(e)? },
            "for-each-group" => self.for_each_group(e)?,
            "merge" => self.merge(e)?,
            "number" => self.number(e)?,
            "analyze-string" | "iterate" | "next-iteration" | "break" => self.loop_instruction(e, &local)?,
            "try" | "assert" => self.guarded_instruction(e, &local)?,
            "on-empty" | "on-non-empty" | "where-populated" => self.conditional_instruction(e, &local)?,
            "map" | "map-entry" => self.map_instruction(e, &local)?,
            "include" => return Err(static_error("XTSE0170", "xsl:include is a top-level element")),
            "import" => return Err(static_error("XTSE0190", "xsl:import is a top-level element")),
            "fork" => self.fork(e)?,
            "result-document" => self.result_document(e)?,
            "source-document" => self.source_document(e)?,
            "fallback" => return Ok(None),
            i if INSTRUCTIONS_TO_COME.contains(&i) => return Err(not_yet(&format!("xsl:{i}"))),
            // With forwards compatible behavior, an element that is no instruction does its fallback (section 3.10).
            _ if self.forwards(e) => match self.fallbacks(e)? {
                Some(body) => Instr::Block(body),
                None => return Err(static_error("XTSE0010", format!("xsl:{local} is not an instruction, and has no xsl:fallback"))),
            },
            _ => return Err(static_error("XTSE0010", format!("xsl:{local} is not an instruction"))),
        }))
    }

    /// xsl:fork (section 16.1): xsl:sequence instructions or a single xsl:for-each-group, with xsl:fallback anywhere
    /// (XTSE0010 otherwise); its value is that of its content evaluated as a sequence constructor, the xsl:fallback
    /// children ignored.
    fn fork(&mut self, e: u32) -> Result<Instr, XPathError> {
        let content = || static_error("XTSE0010", "xsl:fork holds xsl:sequence instructions or a single xsl:for-each-group, and xsl:fallback");
        let (mut sequences, mut groupings) = (0, 0);
        for c in self.children(e) {
            match self.doc.kind_of(c) {
                NodeKind::Element => match self.name(c) {
                    (XSLT_NAMESPACE, "fallback") => {}
                    (XSLT_NAMESPACE, "sequence") => sequences += 1,
                    (XSLT_NAMESPACE, "for-each-group") => groupings += 1,
                    _ => return Err(content()),
                },
                NodeKind::Text if self.doc.text_of(c).chars().all(|ch| matches!(ch, ' ' | '\t' | '\n' | '\r')) => {}
                NodeKind::Comment | NodeKind::ProcessingInstruction => {}
                _ => return Err(content()),
            }
        }
        if groupings > 1 || (groupings == 1 && sequences > 0) {
            return Err(content());
        }
        Ok(Instr::Fork(self.body(e)?))
    }

    /// A literal result element (section 11.1): its name, the namespace nodes it copies (those in scope but the
    /// XSLT namespace and the ones [xsl:]exclude-result-prefixes names), its attributes (value templates) but the
    /// xsl: ones.
    pub(super) fn literal_element(&mut self, e: u32) -> Result<Instr, XPathError> {
        let names = self.doc.names();
        let n = self.doc.name_of(e);
        let mut name = OutName { prefix: names.prefix(n.prefix).to_owned(), uri: names.uri(n.fp).to_owned(), local: names.local(n.fp).to_owned() };
        // Namespace aliasing (section 11.1.4): a name in a literal namespace goes to its target namespace, with the
        // result prefix; a namespace node of a literal namespace is not copied, one of a target namespace is.
        if let Some(a) = self.aliases.iter().find(|a| a.literal == name.uri) {
            (name.uri, name.prefix) = (a.target.clone(), a.prefix.clone());
        }
        let excluded = self.excluded_uris(e)?;
        let namespaces = self
            .bindings(e)
            .into_iter()
            .filter(|(_, u)| {
                self.aliases.iter().any(|a| a.target == *u) || (u != XSLT_NAMESPACE && !excluded.contains(u) && !self.aliases.iter().any(|a| a.literal == *u))
            })
            .map(|(prefix, uri)| NamespaceDecl { prefix, uri })
            .collect();
        let sets = self.used_attribute_sets(e, self.xsl_attribute(e, "use-attribute-sets"))?;
        let inherit = match self.xsl_attribute(e, "inherit-namespaces").map(str::trim) {
            None | Some("yes" | "true" | "1") => true,
            Some("no" | "false" | "0") => false,
            Some(v) => return Err(static_error("XTSE0020", format!("xsl:inherit-namespaces=\"{v}\" is not yes or no"))),
        };
        let mut attributes = Vec::new();
        let first = self.doc.first_attribute_of(e);
        for a in first..first + self.doc.attribute_count_of(e) {
            let an = self.doc.attribute_name(a);
            let uri = self.doc.names().uri(an.fp).to_owned();
            if uri == XSLT_NAMESPACE {
                continue;
            }
            let mut aname = OutName { prefix: self.doc.names().prefix(an.prefix).to_owned(), uri, local: self.doc.names().local(an.fp).to_owned() };
            // An attribute in no namespace keeps its name (xslt30-test namespace-alias-1904).
            if !aname.uri.is_empty()
                && let Some(a) = self.aliases.iter().find(|a| a.literal == aname.uri)
            {
                (aname.uri, aname.prefix) = (a.target.clone(), a.prefix.clone());
            }
            let value = self.doc.attribute_value(a).to_owned();
            attributes.push((aname, self.avt(e, &value)?));
        }
        let body = self.body(e)?;
        Ok(Instr::Element { name, namespaces, attributes, sets, inherit, body })
    }

    /// The namespace URIs excluded at e (section 11.1.3): the extension namespaces, and those
    /// [xsl:]exclude-result-prefixes excludes on e and its ancestors - #all is every namespace in scope there,
    /// #default the default one (XTSE0808 for a prefix not declared).
    pub(super) fn excluded_uris(&self, e: u32) -> Result<Vec<String>, XPathError> {
        let mut out = self.extension_uris(e);
        let mut x = e;
        while x != Document::NONE && self.doc.kind_of(x) == NodeKind::Element {
            let list = if self.name(x).0 == XSLT_NAMESPACE { self.attribute(x, "exclude-result-prefixes") } else { self.xsl_attribute(x, "exclude-result-prefixes") };
            if let Some(list) = list {
                let bindings = self.bindings(x);
                for token in list.split(xmlchars::is_whitespace).filter(|t| !t.is_empty()) {
                    match token {
                        "#all" => out.extend(bindings.iter().map(|(_, u)| u.clone())),
                        "#default" => match bindings.iter().find(|(p, _)| p.is_empty()) {
                            Some((_, u)) => out.push(u.clone()),
                            None => return Err(static_error("XTSE0809", "#default is excluded where there is no default namespace")),
                        },
                        p => match bindings.iter().find(|(q, _)| q == p) {
                            Some((_, u)) => out.push(u.clone()),
                            None => return Err(static_error("XTSE0808", format!("the excluded prefix {p} is not declared"))),
                        },
                    }
                }
            }
            x = self.doc.parent_of(x);
        }
        Ok(out)
    }

    /// The XPath static context at e (section 5.4).
    pub(super) fn static_context(&self, e: u32) -> Result<StaticContext, XPathError> {
        let mut sc = StaticContext::default();
        sc.namespaces.clear();
        // The default namespace is kept under "" for fn:element-available (section 20.2.2); a name in an expression
        // never takes it (resolve_prefix gives xpath-default-namespace for no prefix).
        for (prefix, uri) in self.bindings(e) {
            if !prefix.is_empty() || !uri.is_empty() {
                sc.namespaces.insert(prefix, uri);
            }
        }
        sc.default_element_namespace = self.inherited(e, "xpath-default-namespace").unwrap_or("").trim().to_owned();
        sc.base_uri = self.element_base_uri(e);
        sc.functions = Some(self.library.clone());
        sc.decimal_formats.clone_from(&self.decimal_formats);
        if let Some(list) = self.inherited(e, "default-collation") {
            let known = list.split(xmlchars::is_whitespace).find(|u| *u == CODEPOINT || *u == HTML_ASCII_CASE_INSENSITIVE || u.starts_with(UCA));
            match known {
                Some(uri) => sc.default_collation = uri.to_owned(),
                None => return Err(static_error("XTSE0125", format!("[xsl:]default-collation names no collation this processor knows: {list}"))),
            }
        }
        Ok(sc)
    }

    /// Notes that text may call fn:has-children (Stylesheet::looks_ahead).
    pub(super) fn note_children(&mut self, text: &str) {
        if text.contains("has-children") {
            self.build.looks_ahead = true;
        }
    }

    /// The XPath expression text written at e, compiled in e's static context with the variables in scope.
    pub(super) fn xpath(&mut self, e: u32, text: &str) -> Result<Expr, XPathError> {
        self.xpath_as(e, text, true)
    }

    /// Compiler::xpath; attribute: the expression is in an attribute, where XSLT 1.0 behavior is in effect when e has
    /// it - not in a text node (a text value template: section 3.9.1).
    fn xpath_as(&mut self, e: u32, text: &str, attribute: bool) -> Result<Expr, XPathError> {
        let (mut sc, vars, base) = self.expression_context(e)?;
        if attribute {
            self.behave_1_0(e, &mut sc);
        }
        let xpath = compile_xpath(text, &sc)?;
        self.note_children(text);
        self.mark_used(base, xpath.used_externals());
        Ok(Expr { xpath, vars })
    }

    /// A pattern written at e that is no template rule's (xsl:for-each-group's): it sees the local variables in scope
    /// as well as the global ones. A selection pattern that refers to a local variable is evaluated with each item,
    /// the variable's value not being the same for every evaluation.
    pub(super) fn pattern(&mut self, e: u32, text: &str) -> Result<Vec<Pattern>, XPathError> {
        Ok(self.pattern_seeing(e, text)?.0)
    }

    /// Compiler::pattern, and whether the pattern refers to a local variable.
    pub(super) fn pattern_seeing(&mut self, e: u32, text: &str) -> Result<(Vec<Pattern>, bool), XPathError> {
        let (mut sc, vars, base) = self.expression_context(e)?;
        self.behave_1_0(e, &mut sc);
        let mut patterns = Vec::new();
        let mut any_local = false;
        self.note_children(text);
        for (mut pattern, _) in compile_pattern(text, &sc, &vars)? {
            let mut sees_local = false;
            for expr in pattern.exprs() {
                sees_local |= self.mark_used(base, expr.xpath.used_externals());
            }
            if sees_local {
                pattern.evaluate_per_item();
            }
            any_local |= sees_local;
            patterns.push(pattern);
        }
        Ok((patterns, any_local))
    }

    /// The static context of an expression written at e and its external variables: the local variables in scope,
    /// innermost first, then the global ones (their indexes from the one returned).
    fn expression_context(&mut self, e: u32) -> Result<(StaticContext, Vec<VarRef>, usize), XPathError> {
        let mut sc = self.static_context(e)?;
        let mut vars = Vec::new();
        let base = sc.variables.len();
        for local in self.scope.iter().rev() {
            sc.variables.push(local.name.clone());
            vars.push(VarRef::Local(local.slot));
        }
        vars.extend(self.global_variables(&mut sc));
        Ok((sc, vars, base))
    }

    /// Marks the local variables among the external variables used (indexes from base) as referred to: whether there
    /// is one.
    fn mark_used(&mut self, base: usize, used: &[usize]) -> bool {
        let locals = self.scope.len();
        let mut any = false;
        for &u in used {
            if (base..base + locals).contains(&u) {
                self.scope[locals - 1 - (u - base)].used = true;
                any = true;
            }
        }
        any
    }

    /// An attribute value template written at e (section 5.6): {expr} parts and fixed parts, {{ and }} for braces
    /// (XTSE0350 for a { without its }, XTSE0370 for a } alone). An expression ends at the } that closes it, string
    /// literals, comments and nested braces (map and function constructors) skipped. With XSLT 1.0 behavior an
    /// expression gives the first item of its value only (section 5.6.1).
    pub(super) fn avt(&mut self, e: u32, text: &str) -> Result<Avt, XPathError> {
        self.value_template(e, text, true)
    }

    /// A value template written at e (section 5.6): in an attribute, or in a text node (a text value template,
    /// which XSLT 1.0 behavior leaves as it is).
    fn value_template(&mut self, e: u32, text: &str, attribute: bool) -> Result<Avt, XPathError> {
        let first = attribute && self.version_1_0(e);
        let chars: Vec<char> = text.chars().collect();
        let mut parts = Vec::new();
        let mut fixed = String::new();
        let mut i = 0;
        while i < chars.len() {
            match chars[i] {
                '{' if chars.get(i + 1) == Some(&'{') => {
                    fixed.push('{');
                    i += 2;
                }
                '{' => {
                    let end = expression_end(&chars, i + 1).ok_or_else(|| static_error("XTSE0350", format!("a {{ without its }} in \"{text}\"")))?;
                    if !fixed.is_empty() {
                        parts.push(AvtPart::Text(std::mem::take(&mut fixed)));
                    }
                    let expression: String = chars[i + 1..end].iter().collect();
                    let expression = if blank_expression(&expression) { "()".to_owned() } else { expression };
                    let expression = self.xpath_as(e, &expression, attribute)?;
                    parts.push(if first { AvtPart::First(expression) } else { AvtPart::Expr(expression) });
                    i = end + 1;
                }
                '}' if chars.get(i + 1) == Some(&'}') => {
                    fixed.push('}');
                    i += 2;
                }
                '}' => return Err(static_error("XTSE0370", format!("a }} that closes nothing in \"{text}\""))),
                c => {
                    fixed.push(c);
                    i += 1;
                }
            }
        }
        if !fixed.is_empty() {
            parts.push(AvtPart::Text(fixed));
        }
        Ok(Avt(parts))
    }
}

/// The index of the } that ends the expression beginning at start (string literals, comments and nested braces
/// skipped); None when there is none.
pub(super) fn expression_end(chars: &[char], start: usize) -> Option<usize> {
    let mut depth = 0usize;
    let mut i = start;
    while i < chars.len() {
        match chars[i] {
            q @ ('\'' | '"') => {
                i += 1;
                loop {
                    let c = *chars.get(i)?;
                    i += 1;
                    if c == q {
                        if chars.get(i) == Some(&q) {
                            i += 1;
                            continue;
                        }
                        break;
                    }
                }
                continue;
            }
            '(' if chars.get(i + 1) == Some(&':') => {
                let mut nesting = 1usize;
                i += 2;
                while nesting > 0 {
                    if chars.get(i) == Some(&'(') && chars.get(i + 1) == Some(&':') {
                        nesting += 1;
                        i += 2;
                    } else if chars.get(i) == Some(&':') && chars.get(i + 1) == Some(&')') {
                        nesting -= 1;
                        i += 2;
                    } else {
                        chars.get(i)?;
                        i += 1;
                    }
                }
                continue;
            }
            '{' => depth += 1,
            '}' if depth == 0 => return Some(i),
            '}' => depth -= 1,
            _ => {}
        }
        i += 1;
    }
    None
}

/// Whether a version attribute's value is 1.0 (as a decimal: "1" and "1.00" too).
/// Whether an expression of a value template is only white space and comments (section 5.6.1: its value is then the
/// empty sequence). Comments nest; an unclosed one is no blank (the parser reports it).
pub(super) fn blank_expression(text: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    let (mut i, mut depth) = (0, 0usize);
    while i < chars.len() {
        if chars[i] == '(' && chars.get(i + 1) == Some(&':') {
            depth += 1;
            i += 2;
        } else if depth > 0 && chars[i] == ':' && chars.get(i + 1) == Some(&')') {
            depth -= 1;
            i += 2;
        } else if depth > 0 || xmlchars::is_whitespace(chars[i]) {
            i += 1;
        } else {
            return false;
        }
    }
    depth == 0
}

fn version_one(version: Option<&str>) -> bool {
    version.is_some_and(|v| {
        let v = v.trim();
        let (whole, fraction) = v.split_once('.').unwrap_or((v, ""));
        !whole.is_empty() && whole.trim_start_matches('0') == "1" && fraction.bytes().all(|b| b == b'0')
    })
}
