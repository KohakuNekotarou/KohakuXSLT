//! Packages (XSLT 3.0 section 3.5): the components a package declares - named templates, stylesheet functions,
//! global variables and parameters, attribute sets and named modes - and the visibility of each, as its declaration
//! and the xsl:expose declarations of the package give it (section 3.5.3.1).

use std::sync::Arc;

use super::XSLT_NAMESPACE;
use super::compile::{Compiler, child_nodes, same_name, static_error};
use super::package_version::{PackageVersion, VersionRange};
use crate::core::error::XPathError;
use crate::core::xmlchars;
use crate::tree::{Document, NodeKind};
use crate::xdm::item::QNameValue;
use crate::xpath::functions::FunctionDef;
use crate::xpath::sequence_types::SeqTypeC;

/// The most package instances one compilation makes, and the most packages that may use one another in a chain
/// (KXLM0007 beyond): a package used by two others is compiled for each, so a chain of such pairs doubles with
/// every link.
pub const MAX_INSTANCES: usize = 1000;
pub const MAX_USE_DEPTH: usize = 64;

/// A package that xsl:use-package may name (section 3.5.2).
#[derive(Clone)]
pub struct PackageSource {
    /// The document whose outermost element is its xsl:package.
    pub doc: Arc<Document>,
    /// Its base URI ("": the document's).
    pub base_uri: String,
    /// A name and a version given apart from the xsl:package element (by a catalog): the ones it goes by where the
    /// element has no name or no package-version of its own.
    pub name: Option<String>,
    pub version: Option<String>,
}

/// A package that can be used: its source with the name and the version it goes by.
pub(super) struct PackageEntry {
    pub source: PackageSource,
    pub name: String,
    pub version: PackageVersion,
}

/// The packages of sources that can be used: those whose outermost element is xsl:package, with a name and a
/// version that is one (1 when there is none, section 3.5.1).
pub(super) fn entries(sources: &[PackageSource]) -> Vec<PackageEntry> {
    let mut out = Vec::new();
    for source in sources {
        let doc = &source.doc;
        let Some(root) = child_nodes(doc, 0).into_iter().find(|&n| doc.kind_of(n) == NodeKind::Element) else {
            continue;
        };
        let n = doc.name_of(root);
        if doc.names().uri(n.fp) != XSLT_NAMESPACE || doc.names().local(n.fp) != "package" {
            continue;
        }
        let first = doc.first_attribute_of(root);
        let own = |local: &str| {
            (first..first + doc.attribute_count_of(root)).find(|&a| {
                let an = doc.attribute_name(a);
                doc.names().uri(an.fp).is_empty() && doc.names().local(an.fp) == local
            })
            .map(|a| doc.attribute_value(a).to_owned())
        };
        let Some(name) = own("name").or_else(|| source.name.clone()) else {
            continue;
        };
        let version = own("package-version").or_else(|| source.version.clone()).unwrap_or_else(|| "1".to_owned());
        if let Some(version) = PackageVersion::parse(&version) {
            out.push(PackageEntry { source: source.clone(), name: name.trim_matches(xmlchars::is_whitespace).to_owned(), version });
        }
    }
    out
}

/// The visibility of a component (section 3.5.3.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Visibility {
    Public,
    Private,
    Final,
    Abstract,
    Hidden,
}

impl Visibility {
    /// A visibility attribute's value (hidden: only xsl:accept has it).
    pub(super) fn parse(text: &str, hidden: bool) -> Option<Visibility> {
        match text.trim_matches(xmlchars::is_whitespace) {
            "public" => Some(Self::Public),
            "private" => Some(Self::Private),
            "final" => Some(Self::Final),
            "abstract" => Some(Self::Abstract),
            "hidden" if hidden => Some(Self::Hidden),
            _ => None,
        }
    }

    /// Public or final: what a transformation can be started with, and what a using package can refer to.
    pub(crate) fn exported(self) -> bool {
        matches!(self, Self::Public | Self::Final)
    }
}

/// The kinds of component xsl:expose and xsl:accept select.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Template,
    Function,
    AttributeSet,
    Variable,
    Mode,
}

/// A component of a package: its symbolic identifier (kind, name, and a function's arity), its place in the
/// stylesheet's table of its kind, and its visibility.
#[derive(Clone, Debug)]
pub(super) struct Component {
    pub kind: Kind,
    pub name: QNameValue,
    pub arity: usize,
    pub index: usize,
    /// The visibility its declaration gives it (the visibility attribute; private for a static variable and for a
    /// mode no xsl:mode declares).
    pub declared: Option<Visibility>,
    /// An xsl:param that is not static: always public, and matched by no xsl:expose or xsl:accept.
    pub param: bool,
    pub visibility: Visibility,
    /// Whether an xsl:expose matched it.
    pub exposed: bool,
    /// Accepted from a used package, not declared in this one.
    pub accepted: bool,
    /// A function's parameter types and result type.
    pub signature: Option<Arc<(Vec<SeqTypeC>, SeqTypeC)>>,
}

impl Component {
    /// A component as its declaration makes it, before xsl:expose is applied.
    pub(super) fn new(kind: Kind, name: QNameValue, arity: usize, index: usize, declared: Option<Visibility>) -> Component {
        Component { kind, name, arity, index, declared, param: false, visibility: Visibility::Private, exposed: false, accepted: false, signature: None }
    }

    /// Whether other has its symbolic identifier (section 3.5.3): the kind, the name, and a function's arity.
    pub(super) fn homonymous(&self, other: &Component) -> bool {
        self.kind == other.kind && self.arity == other.arity && same_name(&self.name, &other.name)
    }
}

/// One token of a names attribute: a wildcard, or a name (for functions perhaps with an arity).
#[derive(Clone, Debug)]
enum NameToken {
    All,
    Namespace(String),
    Local(String),
    Name(QNameValue),
    Function(QNameValue, usize),
}

impl NameToken {
    fn wildcard(&self) -> bool {
        matches!(self, Self::All | Self::Namespace(_) | Self::Local(_))
    }

    fn matches(&self, c: &Component) -> bool {
        match self {
            Self::All => true,
            Self::Namespace(uri) => c.name.uri == *uri,
            Self::Local(local) => c.name.local == *local,
            // A function is named with its arity.
            Self::Name(name) => c.kind != Kind::Function && same_name(name, &c.name),
            Self::Function(name, arity) => c.kind == Kind::Function && same_name(name, &c.name) && c.arity == *arity,
        }
    }
}

/// An xsl:expose or xsl:accept: the kind of component (None: all kinds), the names, and the visibility it gives.
#[derive(Clone, Debug)]
pub(super) struct Selection {
    kind: Option<Kind>,
    tokens: Vec<NameToken>,
    pub(super) visibility: Visibility,
}

/// How a selection matches a component: by its name, by a wildcard that names a part of it, or by "*".
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Match {
    Explicit,
    Partial,
    All,
}

impl Selection {
    /// The most specific way a token of this selection matches c (a parameter is matched by none).
    pub(super) fn matches(&self, c: &Component) -> Option<Match> {
        if c.param || self.kind.is_some_and(|k| k != c.kind) {
            return None;
        }
        self.tokens
            .iter()
            .filter(|t| t.matches(c))
            .map(|t| match t {
                NameToken::All => Match::All,
                NameToken::Namespace(_) | NameToken::Local(_) => Match::Partial,
                NameToken::Name(_) | NameToken::Function(..) => Match::Explicit,
            })
            .min()
    }

    /// A token that is no wildcard and matches none of the components (its text, for the message).
    pub(super) fn unmatched(&self, components: &[Component]) -> Option<String> {
        self.tokens.iter().filter(|t| !t.wildcard()).find(|t| !components.iter().any(|c| !c.param && !c.accepted && self.kind.is_none_or(|k| k == c.kind) && t.matches(c))).map(|t| match t {
            NameToken::Name(n) => n.local.clone(),
            NameToken::Function(n, arity) => format!("{}#{arity}", n.local),
            _ => String::new(),
        })
    }
}

/// Whether a component whose declaration says declared may be exposed, by its name, as exposed (the table of
/// section 3.5.3.1).
fn consistent(declared: Visibility, exposed: Visibility) -> bool {
    match exposed {
        Visibility::Public => declared == Visibility::Public,
        Visibility::Private => declared != Visibility::Abstract,
        Visibility::Final => matches!(declared, Visibility::Public | Visibility::Final),
        Visibility::Abstract => declared == Visibility::Abstract,
        Visibility::Hidden => false,
    }
}

/// Gives each component its visibility (section 3.5.3.1): a parameter is public; else the last xsl:expose that names
/// the component (XTSE3010 when the declaration's visibility does not allow it), else the declaration's visibility,
/// else the last xsl:expose that matches it by a part of its name, else the last that matches it by "*", else
/// private. XTSE3020 for a name that is no component's; XTSE3025 when a component its declaration does not make
/// abstract would become abstract.
pub(super) fn expose(components: &mut [Component], exposes: &[Selection]) -> Result<(), XPathError> {
    for c in components.iter_mut() {
        // What is accepted from a used package has the visibility xsl:accept gave it.
        if c.accepted {
            continue;
        }
        if c.param {
            c.visibility = Visibility::Public;
            continue;
        }
        let exposed = exposes.iter().any(|e| e.matches(c).is_some());
        let last = |how: Match| exposes.iter().rev().find(|e| e.matches(c) == Some(how)).map(|e| e.visibility);
        let visibility = match (last(Match::Explicit), c.declared) {
            (Some(exposed), Some(declared)) if !consistent(declared, exposed) => {
                return Err(static_error("XTSE3010", format!("xsl:expose makes {} what its declaration's visibility does not allow", c.name.local)));
            }
            (Some(exposed), _) => exposed,
            (None, Some(declared)) => declared,
            (None, None) => last(Match::Partial).or_else(|| last(Match::All)).unwrap_or(Visibility::Private),
        };
        (c.visibility, c.exposed) = (visibility, exposed);
        if c.visibility == Visibility::Abstract && c.declared != Some(Visibility::Abstract) {
            return Err(static_error("XTSE3025", format!("xsl:expose makes {} abstract, and its declaration does not", c.name.local)));
        }
    }
    // After the components' own errors: a stylesheet with both is reported by the component's.
    for e in exposes {
        if let Some(name) = e.unmatched(components) {
            return Err(static_error("XTSE3020", format!("xsl:expose names {name}, which is no component of the package")));
        }
    }
    Ok(())
}

/// The visibility xsl:accept gives, by its visibility attribute, to a component with the visibility used in the used
/// package (the table of section 3.5.3.2): None where that is not permitted.
fn acceptable(accept: Visibility, used: Visibility) -> Option<Visibility> {
    match (accept, used) {
        (Visibility::Public, Visibility::Public) => Some(Visibility::Public),
        (Visibility::Private | Visibility::Final, Visibility::Public | Visibility::Final) => Some(accept),
        (Visibility::Abstract, Visibility::Abstract) => Some(Visibility::Abstract),
        (Visibility::Hidden, Visibility::Public | Visibility::Final | Visibility::Abstract) => Some(Visibility::Hidden),
        _ => None,
    }
}

/// The components of a used package as the using package has them (section 3.5.3.2): each with the visibility the
/// last xsl:accept that names it gives (XTSE3040 when the table does not permit it), else the last that matches it
/// by a part of its name and may give it its visibility, else the last such that matches it by "*"; without one,
/// what is public or final becomes private, and all else hidden. The hidden ones are left out: nothing in the using
/// package refers to them. XTSE3030 for a name that is no component's.
pub(super) fn accept(components: Vec<Component>, accepts: &[Selection]) -> Result<Vec<Component>, XPathError> {
    // What the used package itself accepted counts as its component here.
    let all: Vec<Component> = components.into_iter().map(|c| Component { accepted: false, ..c }).collect();
    for a in accepts {
        if let Some(name) = a.unmatched(&all) {
            return Err(static_error("XTSE3030", format!("xsl:accept names {name}, which is no component of the used package")));
        }
    }
    let mut out = Vec::new();
    for c in all {
        let last = |how: Match| accepts.iter().rev().filter(|a| a.matches(&c) == Some(how)).find_map(|a| acceptable(a.visibility, c.visibility));
        let visibility = match accepts.iter().rev().find(|a| a.matches(&c) == Some(Match::Explicit)) {
            Some(a) => acceptable(a.visibility, c.visibility)
                .ok_or_else(|| static_error("XTSE3040", format!("xsl:accept cannot make {} {:?}: the used package has it {:?}", c.name.local, a.visibility, c.visibility)))?,
            None => last(Match::Partial).or_else(|| last(Match::All)).unwrap_or(match c.visibility {
                Visibility::Public | Visibility::Final => Visibility::Private,
                _ => Visibility::Hidden,
            }),
        };
        if visibility != Visibility::Hidden {
            out.push(Component { visibility, declared: None, exposed: false, accepted: true, ..c });
        }
    }
    Ok(out)
}

/// In a library package, makes the function at place - of that name, with those types - what a lookup by name finds
/// there when an expression is evaluated (section 3.5.3.6): the function as the package has it, whatever package
/// overrides it later; none for an abstract one. (The top-level package needs none of it: nothing overrides what
/// it has.)
pub(super) fn bind_dynamically(build: &mut super::build::Build, library: &mut crate::xpath::functions::FunctionLibrary, name: &QNameValue, params: &[SeqTypeC], result: &SeqTypeC, place: usize, abstract_one: bool) {
    let def = (!abstract_one).then(|| {
        let decl = build.function_decl(place);
        FunctionDef {
            uri: name.uri.clone(),
            local: name.local.clone(),
            params: params.to_vec(),
            result: result.clone(),
            variadic: false,
            updating: false,
            implementation: Box::new(move |call, args| super::globals::call_declared_function(decl, call, args)),
        }
    });
    library.add_dynamic(&name.uri, &name.local, params.len(), def);
}

/// A selection of every component of a kind, as xsl:stylesheet exposes its named templates and modes.
pub(super) fn all_of(kind: Kind, visibility: Visibility) -> Selection {
    Selection { kind: Some(kind), tokens: vec![NameToken::All], visibility }
}

impl Compiler {
    /// The attributes of xsl:package that are its own (section 3.5): declared-modes, by default yes, and
    /// package-version, a version of section 3.5.1 (XTSE0020).
    pub(super) fn package_attributes(&mut self, root: u32) -> Result<(), XPathError> {
        self.declared_modes = self.yes_no(root, "declared-modes", true)?;
        let version = self.attribute(root, "package-version").unwrap_or("1");
        let Some(version) = PackageVersion::parse(version) else {
            return Err(static_error("XTSE0020", format!("package-version=\"{version}\" is no package version")));
        };
        // The top-level package is being compiled under its own name; a used one under the name it was found by.
        if self.instance == 0
            && let Some(name) = self.attribute(root, "name")
        {
            self.build.using.push((name.trim_matches(xmlchars::is_whitespace).to_owned(), version));
        }
        Ok(())
    }

    /// xsl:use-package (section 3.5.2): the package of that name whose version the package-version range takes -
    /// of several the highest version (XTSE3000 when there is none, XTSE3005 when it is being compiled already: it
    /// would use itself) - compiled as an instance for this package, and its components as the xsl:accept children
    /// make them visible here (XTSE3050 for two of one name).
    pub(super) fn use_package(&mut self, d: &super::modules::Decl) -> Result<(), XPathError> {
        let e = d.element;
        let Some(name) = self.attribute(e, "name") else {
            return Err(static_error("XTSE0010", "xsl:use-package needs a name attribute"));
        };
        let name = name.trim_matches(xmlchars::is_whitespace).to_owned();
        let range = self.attribute(e, "package-version").unwrap_or("*");
        let Some(range) = VersionRange::parse(range) else {
            return Err(static_error("XTSE0020", format!("package-version=\"{range}\" is no range of package versions")));
        };
        let (mut accepts, mut overrides) = (Vec::new(), Vec::new());
        for child in self.children(e) {
            if self.doc.kind_of(child) != NodeKind::Element || self.excluded[self.module].contains(&child) {
                continue;
            }
            match self.name(child) {
                (XSLT_NAMESPACE, "accept") => accepts.push(self.selection(child, true, "XTSE3032")?),
                (XSLT_NAMESPACE, "override") => overrides.push(child),
                _ => {}
            }
        }
        let mut best: Option<usize> = None;
        for (i, entry) in self.packages.iter().enumerate() {
            if entry.name == name && range.matches(&entry.version) && best.is_none_or(|b| entry.version > self.packages[b].version) {
                best = Some(i);
            }
        }
        let Some(best) = best else {
            return Err(static_error("XTSE3000", format!("there is no package named {name} of a version in the range asked for")));
        };
        let packages = self.packages.clone();
        let entry = &packages[best];
        if self.build.using.iter().any(|(n, v)| *n == entry.name && *v == entry.version) {
            return Err(static_error("XTSE3005", format!("the package {name} uses itself")));
        }
        if self.build.instances >= MAX_INSTANCES || self.build.using.len() >= MAX_USE_DEPTH {
            return Err(XPathError::new("KXLM0007", format!("the stylesheet uses packages past the limit of {MAX_INSTANCES} uses, or of {MAX_USE_DEPTH} one inside another")));
        }
        let doc = &entry.source.doc;
        let base_uri = if entry.source.base_uri.is_empty() { doc.base_uri().to_owned() } else { entry.source.base_uri.clone() };
        self.build.using.push((entry.name.clone(), entry.version.clone()));
        let rules_from = self.build.rules.len();
        let mut used = Compiler::new(doc, base_uri, self.static_params.clone(), self.resources.clone(), self.packages.clone(), std::mem::take(&mut self.build), self.static_dc.limits.clone())?;
        if !self.dynamic_evaluation {
            used.disable_evaluate();
        }
        used.allow_unstreamable = self.allow_unstreamable;
        used.static_dc.transform_host = self.static_dc.transform_host.clone();
        used.static_dc.within(&self.static_dc);
        used.explicit = true;
        let root = child_nodes(doc, 0).into_iter().find(|&n| doc.kind_of(n) == NodeKind::Element).unwrap_or(Document::NONE);
        let resources = self.resources.clone();
        let decls = used.collect(root, &resources)?;
        used.package_attributes(root)?;
        let top = used.stylesheet(root, &decls)?;
        self.build = std::mem::take(&mut used.build);
        // Section 3.5.5: its output definitions and its whitespace stripping are its own.
        let unnamed = super::eval::OutputFormat { params: top.output, method_given: top.output_method_given, build_tree: top.build_tree };
        self.build.libraries.push(super::instructions::LibraryLocal { instance: used.instance, unnamed, named: top.named_outputs, space: top.space });
        self.build.using.pop();
        let mut components = std::mem::take(&mut used.components);
        self.override_declarations(&overrides, d, &mut components, &accepts, rules_from)?;
        for c in accept(components, &accepts)? {
            self.accepted(c)?;
        }
        Ok(())
    }

    /// Component c, accepted from a used package, is in scope here by its name (XTSE3050 for a second of its name,
    /// accepted or declared).
    fn accepted(&mut self, c: Component) -> Result<(), XPathError> {
        let declared_set = c.kind == Kind::AttributeSet && self.set_names.iter().any(|n| same_name(n, &c.name));
        if declared_set || self.components.iter().any(|other| other.homonymous(&c)) {
            return Err(static_error("XTSE3050", format!("two components of the package are named {}: one is accepted from a used package", c.name.local)));
        }
        match c.kind {
            Kind::Template => self.template_names.push((c.name.clone(), c.index)),
            Kind::Variable => self.global_scope.push((c.name.clone(), c.index)),
            Kind::AttributeSet => self.accepted_sets.push((c.name.clone(), c.index)),
            Kind::Mode => self.accepted_modes.push((c.name.clone(), c.index)),
            Kind::Function => {
                if let Some(signature) = &c.signature {
                    let place = c.index;
                    let mut library = (*self.library).clone();
                    if self.instance != 0 {
                        bind_dynamically(&mut self.build, &mut library, &c.name, &signature.0, &signature.1, place, c.visibility == Visibility::Abstract);
                    }
                    library.add(FunctionDef {
                        uri: c.name.uri.clone(),
                        local: c.name.local.clone(),
                        params: signature.0.clone(),
                        result: signature.1.clone(),
                        variadic: false,
                        updating: false,
                        implementation: Box::new(move |call, args| super::globals::call_function(place, call, args)),
                    });
                    self.library = Arc::new(library);
                }
            }
        }
        self.components.push(c);
        Ok(())
    }

    /// Notes that the package refers to mode m (section 3.5.4.1).
    pub(super) fn refer_to_mode(&mut self, m: usize) {
        if !self.mode_refs.contains(&m) {
            self.mode_refs.push(m);
        }
    }

    /// Notes the modes that the [xsl:]default-mode attributes of the package's modules name, wherever they stand
    /// (section 3.5.4.1).
    fn refer_to_default_modes(&mut self) -> Result<(), XPathError> {
        let current = self.module;
        for m in 0..self.modules.len() {
            self.enter(m);
            // From the document node: the outermost element is xsl:package in one module of them.
            let mut stack = self.children(0);
            while let Some(e) = stack.pop() {
                if self.doc.kind_of(e) != NodeKind::Element {
                    continue;
                }
                if let Some(mode) = self.own_default_mode(e)? {
                    self.refer_to_mode(mode);
                }
                stack.extend(self.children(e));
            }
        }
        self.enter(current);
        Ok(())
    }

    /// Every component's visibility, once all the declarations are read: the attribute sets and the named modes join
    /// the components, and xsl:expose is applied - for xsl:stylesheet, its named templates and modes are public
    /// (section 3.5). XTSE3080 for a component left abstract in the package the transformation runs; XTSE3085 for a
    /// mode referred to and not declared where declared-modes says they are to be.
    pub(super) fn visibilities(&mut self) -> Result<(), XPathError> {
        for (set, name) in self.set_names.iter().enumerate() {
            let declared = self.set_visibility.get(set).copied().flatten().flatten();
            self.components.push(Component::new(Kind::AttributeSet, name.clone(), 0, self.set_places[set], declared));
        }
        let modes = self.mode_components()?;
        self.components.extend(modes);
        let exposes = if self.explicit { std::mem::take(&mut self.exposes) } else { vec![all_of(Kind::Mode, Visibility::Public), all_of(Kind::Template, Visibility::Public)] };
        expose(&mut self.components, &exposes)?;
        if self.instance == 0
            && let Some(c) = self.components.iter().find(|c| c.visibility == Visibility::Abstract)
        {
            return Err(static_error("XTSE3080", format!("{} is abstract in the package the transformation is to run", c.name.local)));
        }
        if !self.declared_modes {
            return Ok(());
        }
        self.refer_to_default_modes()?;
        if let Some(&m) = self.mode_refs.iter().find(|&&m| !self.mode_declared(m)) {
            let name = self.mode_names.get(m).cloned().flatten().map_or_else(|| "the unnamed mode".to_owned(), |n| format!("the mode {}", n.local));
            return Err(static_error("XTSE3085", format!("{name} is referred to and no xsl:mode declares it")));
        }
        Ok(())
    }

    /// The visibility attribute of declaration e (XTSE0020 for a value that is none).
    pub(super) fn declared_visibility(&self, e: u32) -> Result<Option<Visibility>, XPathError> {
        match self.attribute(e, "visibility") {
            None => Ok(None),
            Some(v) => match Visibility::parse(v, false) {
                Some(v) => Ok(Some(v)),
                None => Err(static_error("XTSE0020", format!("visibility=\"{v}\" is not public, private, final or abstract"))),
            },
        }
    }

    /// An xsl:expose (or, with hidden, an xsl:accept): component, names and visibility (XTSE0020 for a value that
    /// is none; a NamedFunctionRef names functions only). all_needs_wildcards: the error of component="*" with a
    /// name that is no wildcard (XTSE3022, XTSE3032).
    pub(super) fn selection(&self, e: u32, hidden: bool, all_needs_wildcards: &str) -> Result<Selection, XPathError> {
        let element = self.name(e).1.to_owned();
        let required = |attr: &str| self.attribute(e, attr).ok_or_else(|| static_error("XTSE0010", format!("xsl:{element} needs a {attr} attribute")));
        let kind = match required("component")?.trim_matches(xmlchars::is_whitespace) {
            "template" => Some(Kind::Template),
            "function" => Some(Kind::Function),
            "attribute-set" => Some(Kind::AttributeSet),
            "variable" => Some(Kind::Variable),
            "mode" => Some(Kind::Mode),
            "*" => None,
            other => return Err(static_error("XTSE0020", format!("component=\"{other}\" is not template, function, attribute-set, variable, mode or *"))),
        };
        let visibility = required("visibility")?;
        let Some(visibility) = Visibility::parse(visibility, hidden) else {
            return Err(static_error("XTSE0020", format!("visibility=\"{visibility}\" is not a visibility xsl:{element} gives")));
        };
        let mut tokens = Vec::new();
        for token in required("names")?.split(xmlchars::is_whitespace).filter(|t| !t.is_empty()) {
            tokens.push(self.name_token(e, token)?);
        }
        if tokens.is_empty() {
            return Err(static_error("XTSE0020", format!("xsl:{element} names nothing")));
        }
        if kind.is_none() && tokens.iter().any(|t| !t.wildcard()) {
            return Err(static_error(all_needs_wildcards, format!("xsl:{element} component=\"*\" takes wildcards only")));
        }
        Ok(Selection { kind, tokens, visibility })
    }

    /// One token of a names attribute: a NameTest (*, prefix:*, Q{uri}*, *:local, an EQName), or an EQName#arity,
    /// which names a function (XTSE0020 for another, and for a prefix that is not declared).
    fn name_token(&self, e: u32, token: &str) -> Result<NameToken, XPathError> {
        let bad = || static_error("XTSE0020", format!("\"{token}\" is no name test"));
        if token == "*" {
            return Ok(NameToken::All);
        }
        if let Some(local) = token.strip_prefix("*:") {
            return if xmlchars::is_ncname(local) { Ok(NameToken::Local(local.to_owned())) } else { Err(bad()) };
        }
        if let Some(rest) = token.strip_prefix("Q{")
            && let Some((uri, "*")) = rest.split_once('}')
        {
            return Ok(NameToken::Namespace(uri.trim_matches(xmlchars::is_whitespace).to_owned()));
        }
        if let Some(prefix) = token.strip_suffix(":*") {
            if !xmlchars::is_ncname(prefix) {
                return Err(bad());
            }
            // The prefix's namespace, as a name of that prefix has it.
            return Ok(NameToken::Namespace(self.qname(e, &format!("{prefix}:x")).map_err(|_| bad())?.uri));
        }
        // A function's arity follows the last "#" after any Q{uri}.
        let body = token.rfind('}').map_or(0, |i| i + 1);
        if let Some(hash) = token[body..].rfind('#').map(|i| i + body) {
            let (name, arity) = (&token[..hash], &token[hash + 1..]);
            // Of another kind of component it is a name that none has.
            if arity.is_empty() || !arity.bytes().all(|b| b.is_ascii_digit()) {
                return Err(bad());
            }
            let arity = arity.parse::<usize>().map_err(|_| bad())?;
            return Ok(NameToken::Function(self.qname(e, name).map_err(|_| bad())?, arity));
        }
        Ok(NameToken::Name(self.qname(e, token).map_err(|_| bad())?))
    }
}
