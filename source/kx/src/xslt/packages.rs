//! Packages (XSLT 3.0 section 3.5): the components a package declares - named templates, stylesheet functions,
//! global variables and parameters, attribute sets and named modes - and the visibility of each, as its declaration
//! and the xsl:expose declarations of the package give it (section 3.5.3.1).

use super::compile::{Compiler, same_name, static_error};
use crate::core::error::XPathError;
use crate::core::xmlchars;
use crate::tree::NodeKind;
use crate::xdm::item::QNameValue;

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
}

impl Component {
    /// A component as its declaration makes it, before xsl:expose is applied.
    pub(super) fn new(kind: Kind, name: QNameValue, arity: usize, index: usize, declared: Option<Visibility>) -> Component {
        Component { kind, name, arity, index, declared, param: false, visibility: Visibility::Private, exposed: false }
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
        self.tokens.iter().filter(|t| !t.wildcard()).find(|t| !components.iter().any(|c| !c.param && self.kind.is_none_or(|k| k == c.kind) && t.matches(c))).map(|t| match t {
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

/// A selection of every component of a kind, as xsl:stylesheet exposes its named templates and modes.
pub(super) fn all_of(kind: Kind, visibility: Visibility) -> Selection {
    Selection { kind: Some(kind), tokens: vec![NameToken::All], visibility }
}

impl Compiler {
    /// The attributes of xsl:package that are its own (section 3.5): declared-modes, by default yes, and
    /// package-version, a version of section 3.5.1 (XTSE0020).
    pub(super) fn package_attributes(&mut self, root: u32) -> Result<(), XPathError> {
        self.declared_modes = self.yes_no(root, "declared-modes", true)?;
        if let Some(version) = self.attribute(root, "package-version")
            && super::package_version::PackageVersion::parse(version).is_none()
        {
            return Err(static_error("XTSE0020", format!("package-version=\"{version}\" is no package version")));
        }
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
            self.components.push(Component::new(Kind::AttributeSet, name.clone(), 0, set, declared));
        }
        let modes = self.mode_components()?;
        self.components.extend(modes);
        let exposes = if self.explicit { std::mem::take(&mut self.exposes) } else { vec![all_of(Kind::Mode, Visibility::Public), all_of(Kind::Template, Visibility::Public)] };
        expose(&mut self.components, &exposes)?;
        if let Some(c) = self.components.iter().find(|c| c.visibility == Visibility::Abstract) {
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
