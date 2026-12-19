//! Reading the declarations of a stylesheet (XSLT 3.0 sections 3, 6, 9.5, 10): templates with their rules,
//! parameters and modes; the global variables and parameters and the stylesheet functions, known before any
//! expression is compiled; the calls of templates checked when all are read.

use std::sync::Arc;

use super::XSLT_NAMESPACE;
use super::build::reserve;
use super::compile::{Compiler, Local, is_decimal, same_name, static_error};
use super::instructions::{AttributeSet, AttributeSetPart, ContextUse, Function, Global, Mode, OnNoMatch, Param, Rule, Template, Value, VarRef, WithParam};
use super::overrides::{abstract_body, is_original};
use super::packages::{Component, Kind, Visibility};
use super::patterns::{Pattern, compile_pattern};
use super::strip::SpaceRule;
use crate::core::error::XPathError;
use crate::core::xmlchars;
use crate::tree::{Document, NodeKind};
use crate::xdm::item::QNameValue;
use crate::xml::XML_NAMESPACE;
use crate::xpath::StaticContext;
use crate::xpath::focus::reads_focus;
use crate::xpath::parser::parse_xpath;
use crate::xpath::functions::FunctionDef;
use crate::xpath::sequence_types::{SeqTypeC, parse_resolved_sequence_type};

/// Namespaces a stylesheet function's name may not be in (section 3.7.1, XTSE0080).
pub(super) const RESERVED_NAMESPACES: &[&str] = &[
    XSLT_NAMESPACE,
    "http://www.w3.org/2005/xpath-functions",
    "http://www.w3.org/2001/XMLSchema",
    "http://www.w3.org/2005/xpath-functions/math",
    "http://www.w3.org/2005/xpath-functions/map",
    "http://www.w3.org/2005/xpath-functions/array",
    "http://www.w3.org/2005/xqt-errors",
    "http://www.w3.org/2001/XMLSchema-instance",
    XML_NAMESPACE,
];

/// The modes a template rule is for.
#[derive(Clone)]
pub(super) enum RuleModes {
    All,
    Some(Vec<usize>),
}

/// A priority attribute: an xs:decimal (XTSE0530).
fn priority(text: &str) -> Result<f64, XPathError> {
    let t = text.trim_matches(xmlchars::is_whitespace);
    match t.parse::<f64>() {
        Ok(p) if is_decimal(t) => Ok(p),
        _ => Err(static_error("XTSE0530", format!("priority=\"{text}\" is not a decimal"))),
    }
}

/// One xsl:mode declaration (section 6.6.1): its mode, its import precedence, and the attributes it gives with
/// their values as compared.
pub(super) struct ModeDecl {
    mode: usize,
    precedence: u32,
    values: Vec<(&'static str, String)>,
}

/// The attributes of xsl:mode that give its mode a property (all but name).
const MODE_PROPERTIES: &[&str] =
    &["on-no-match", "on-multiple-match", "streamable", "typed", "use-accumulators", "visibility", "warning-on-multiple-match", "warning-on-no-match"];

/// Of the xsl:mode declarations of mode, the value of attribute attr with the highest import precedence (section
/// 6.6.1): XTSE0545 for two values there.
pub(super) fn effective<'d>(decls: &'d [ModeDecl], mode: usize, attr: &str) -> Result<Option<&'d str>, XPathError> {
    let mut best: Option<(u32, &str)> = None;
    let mut conflict = false;
    for d in decls.iter().filter(|d| d.mode == mode) {
        for (_, value) in d.values.iter().filter(|(a, _)| *a == attr) {
            match best {
                Some((p, _)) if d.precedence < p => {}
                Some((p, b)) if d.precedence == p => conflict |= b != value,
                _ => {
                    best = Some((d.precedence, value));
                    conflict = false;
                }
            }
        }
    }
    if conflict {
        return Err(static_error("XTSE0545", format!("two xsl:mode declarations of one import precedence give {attr} two values")));
    }
    Ok(best.map(|(_, v)| v))
}

impl Compiler {
    /// An xsl:mode declaration (section 6.6.1), empty (XTSE0010): its attributes' values checked (XTSE0020; the
    /// unnamed mode is private; use-accumulators XTSE3300) and kept for its mode's properties.
    pub(super) fn mode_declaration(&mut self, e: u32) -> Result<(), XPathError> {
        for c in self.children(e) {
            let text = self.doc.kind_of(c) == NodeKind::Text && self.doc.text_of(c).chars().all(xmlchars::is_whitespace);
            if !text && matches!(self.doc.kind_of(c), NodeKind::Element | NodeKind::Text) {
                return Err(static_error("XTSE0010", "xsl:mode has no content"));
            }
        }
        let mode = match self.owned(e, "name") {
            Some(n) => {
                let name = self.qname(e, n.trim_matches(xmlchars::is_whitespace))?;
                // Section 3.5.4: not a mode accepted from a used package.
                if self.accepted_modes.iter().any(|(accepted, _)| same_name(accepted, &name)) {
                    return Err(static_error("XTSE3050", format!("xsl:mode declares {}, and a mode of that name is accepted from a used package", name.local)));
                }
                self.mode_index(name)
            }
            None => 0,
        };
        let mut values: Vec<(&'static str, String)> = Vec::new();
        let choices: [(&'static str, &[&str]); 3] = [
            ("on-no-match", &["deep-copy", "shallow-copy", "deep-skip", "shallow-skip", "text-only-copy", "fail"]),
            ("on-multiple-match", &["fail", "use-last"]),
            ("visibility", &["public", "private", "final"]),
        ];
        for (attr, allowed) in choices {
            if let Some(v) = self.owned(e, attr) {
                let v = v.trim_matches(xmlchars::is_whitespace);
                if !allowed.contains(&v) {
                    return Err(static_error("XTSE0020", format!("{attr}=\"{v}\" is not one of {}", allowed.join(", "))));
                }
                values.push((attr, v.to_owned()));
            }
        }
        if mode == 0 && values.iter().any(|(a, v)| *a == "visibility" && v != "private") {
            return Err(static_error("XTSE0020", "the unnamed mode is private"));
        }
        for attr in ["streamable", "warning-on-no-match", "warning-on-multiple-match"] {
            if self.attribute(e, attr).is_some() {
                values.push((attr, if self.yes_no(e, attr, false)? { "yes" } else { "no" }.to_owned()));
            }
        }
        if let Some(v) = self.owned(e, "typed") {
            let v = match v.trim_matches(xmlchars::is_whitespace) {
                "yes" | "true" | "1" => "yes",
                "no" | "false" | "0" => "no",
                s @ ("strict" | "lax" | "unspecified") => s,
                other => return Err(static_error("XTSE0020", format!("typed=\"{other}\" is not a boolean, strict, lax or unspecified"))),
            };
            values.push(("typed", v.to_owned()));
        }
        if let Some(list) = self.owned(e, "use-accumulators") {
            values.push(("use-accumulators", self.use_accumulators(e, &list)?));
        }
        self.mode_decls.push(ModeDecl { mode, precedence: self.precedence, values });
        Ok(())
    }

    /// An xsl:strip-space or xsl:preserve-space declaration (section 4.4.2), empty (XTSE0010): the NameTests of its
    /// elements attribute (XTSE0020 for a token that is none, XTSE0280 for a prefix not declared; an unprefixed name
    /// in the default namespace for elements, as an XPath node test has it).
    pub(super) fn space_declaration(&mut self, e: u32, strip: bool) -> Result<(), XPathError> {
        for c in self.children(e) {
            let text = self.doc.kind_of(c) == NodeKind::Text && self.doc.text_of(c).chars().all(xmlchars::is_whitespace);
            if !text && matches!(self.doc.kind_of(c), NodeKind::Element | NodeKind::Text) {
                return Err(static_error("XTSE0010", format!("xsl:{} has no content", self.name(e).1)));
            }
        }
        let Some(elements) = self.owned(e, "elements") else {
            return Err(static_error("XTSE0010", format!("xsl:{} needs an elements attribute", self.name(e).1)));
        };
        let default_namespace = self.static_context(e)?.default_element_namespace;
        let bindings = self.bindings(e);
        let prefixed = |prefix: &str| match bindings.iter().find(|(p, _)| p == prefix) {
            Some((_, uri)) => Ok(uri.clone()),
            None => Err(static_error("XTSE0280", format!("the prefix {prefix} is not declared"))),
        };
        for token in elements.split(xmlchars::is_whitespace).filter(|t| !t.is_empty()) {
            let braced = token.strip_prefix("Q{").and_then(|t| t.split_once('}'));
            let (uri, local, priority) = match (token, braced, token.split_once(':')) {
                ("*", _, _) => (None, None, -0.5),
                (_, Some((u, "*")), _) => (Some(u.to_owned()), None, -0.25),
                (_, Some((u, l)), _) if xmlchars::is_ncname(l) => (Some(u.to_owned()), Some(l.to_owned()), 0.0),
                (_, None, Some(("*", l))) if xmlchars::is_ncname(l) => (None, Some(l.to_owned()), -0.25),
                (_, None, Some((p, "*"))) if xmlchars::is_ncname(p) => (Some(prefixed(p)?), None, -0.25),
                (_, None, Some((p, l))) if xmlchars::is_ncname(p) && xmlchars::is_ncname(l) => (Some(prefixed(p)?), Some(l.to_owned()), 0.0),
                (l, None, None) if xmlchars::is_ncname(l) => (Some(default_namespace.clone()), Some(l.to_owned()), 0.0),
                _ => return Err(static_error("XTSE0020", format!("\"{token}\" in elements is not a NameTest"))),
            };
            self.space_tests.push(SpaceRule { uri, local, priority, precedence: self.precedence, strip });
        }
        Ok(())
    }

    /// The name tests of the stylesheet's xsl:strip-space and xsl:preserve-space declarations: XTSE0270 for one test
    /// (the same names) in both at one import precedence.
    pub(super) fn space_rules(&mut self) -> Result<Vec<SpaceRule>, XPathError> {
        let tests = std::mem::take(&mut self.space_tests);
        for s in tests.iter().filter(|t| t.strip) {
            if tests.iter().any(|p| !p.strip && p.precedence == s.precedence && p.uri == s.uri && p.local == s.local) {
                return Err(static_error("XTSE0270", "one name test is in both an xsl:strip-space and an xsl:preserve-space of one import precedence"));
            }
        }
        Ok(tests)
    }

    /// An xsl:namespace-alias declaration (section 11.1.4), empty (XTSE0010): the URIs its stylesheet-prefix and
    /// result-prefix stand for (#default: the default namespace, the null one where there is none; xml is always
    /// bound; XTSE0812 for a prefix not declared), and the result prefix.
    pub(super) fn namespace_alias(&self, e: u32) -> Result<Alias, XPathError> {
        self.no_content(e)?;
        let bindings = self.bindings(e);
        let bound = |which: &str| -> Result<(String, String), XPathError> {
            let Some(prefix) = self.attribute(e, which).map(|p| p.trim_matches(xmlchars::is_whitespace)) else {
                return Err(static_error("XTSE0010", format!("xsl:namespace-alias needs a {which} attribute")));
            };
            if prefix == "#default" {
                return Ok((String::new(), bindings.iter().find(|(p, _)| p.is_empty()).map_or_else(String::new, |(_, u)| u.clone())));
            }
            if prefix == "xml" {
                return Ok((prefix.to_owned(), XML_NAMESPACE.to_owned()));
            }
            match bindings.iter().find(|(p, _)| p == prefix) {
                Some((_, uri)) => Ok((prefix.to_owned(), uri.clone())),
                None => Err(static_error("XTSE0812", format!("the prefix {prefix} of xsl:namespace-alias is not declared"))),
            }
        };
        let (_, literal) = bound("stylesheet-prefix")?;
        let (prefix, target) = bound("result-prefix")?;
        Ok(Alias { literal, target, prefix })
    }

    /// XTSE0010 unless e has no content but whitespace, comments and processing instructions.
    fn no_content(&self, e: u32) -> Result<(), XPathError> {
        for c in self.children(e) {
            let blank = self.doc.kind_of(c) == NodeKind::Text && self.doc.text_of(c).chars().all(xmlchars::is_whitespace);
            if !blank && matches!(self.doc.kind_of(c), NodeKind::Element | NodeKind::Text) {
                return Err(static_error("XTSE0010", format!("xsl:{} has no content", self.name(e).1)));
            }
        }
        Ok(())
    }

    /// An xsl:attribute-set declaration (section 10.2): its use-attribute-sets, then its xsl:attribute instructions
    /// (XTSE0010 for other content) in a frame of their own.
    pub(super) fn attribute_set_declaration(&mut self, e: u32) -> Result<(), XPathError> {
        let name = self.required_name(e)?;
        let Some(set) = self.set_names.iter().position(|n| same_name(n, &name)) else {
            return Err(static_error("XTSE0710", format!("no attribute set is named {}", name.local)));
        };
        // Section 10.2.2: on all the declarations of the set or on none, with one value.
        let declared = self.declared_visibility(e)?;
        match self.set_visibility[set] {
            None => self.set_visibility[set] = Some(declared),
            Some(earlier) if earlier != declared => {
                return Err(static_error("XTSE0010", format!("the xsl:attribute-set declarations named {} differ in visibility", name.local)));
            }
            Some(_) => {}
        }
        let streamable = self.yes_no(e, "streamable", false)?;
        let uses = self.used_attribute_sets(e, self.attribute(e, "use-attribute-sets"))?;
        let mut attributes = false;
        for c in self.children(e) {
            let blank = self.doc.kind_of(c) == NodeKind::Text && self.doc.text_of(c).chars().all(xmlchars::is_whitespace);
            let attribute = self.doc.kind_of(c) == NodeKind::Element && self.name(c) == (XSLT_NAMESPACE, "attribute");
            attributes |= attribute;
            if !blank && !attribute && matches!(self.doc.kind_of(c), NodeKind::Element | NodeKind::Text) {
                return Err(static_error("XTSE0010", "an xsl:attribute-set contains only xsl:attribute instructions"));
            }
        }
        if declared == Some(Visibility::Abstract) && (attributes || self.attribute(e, "use-attribute-sets").is_some()) {
            return Err(static_error("XTSE0010", "an abstract xsl:attribute-set has no xsl:attribute and no use-attribute-sets"));
        }
        self.scope.clear();
        self.frame_size = 0;
        let body = if declared == Some(Visibility::Abstract) { abstract_body(&name) } else { self.body(e)? };
        self.set_parts[set].push((self.precedence, AttributeSetPart { uses, body, frame_size: self.frame_size, streamable }));
        Ok(())
    }

    /// The attribute sets a [xsl:]use-attribute-sets value names (section 10.2.1): XTSE0710 for what is not an EQName
    /// or names no set.
    pub(super) fn used_attribute_sets(&self, e: u32, value: Option<&str>) -> Result<Vec<usize>, XPathError> {
        let Some(value) = value else {
            return Ok(Vec::new());
        };
        let mut sets = Vec::new();
        for token in value.split(xmlchars::is_whitespace).filter(|t| !t.is_empty()) {
            let name = self.qname(e, token).map_err(|err| if err.code == "XTSE0020" { static_error("XTSE0710", err.message) } else { err })?;
            // Section 3.5.3.4: in an attribute set of an xsl:override, the set it overrides.
            if is_original(&name)
                && let Some((Kind::AttributeSet, original, abstract_one)) = self.original
            {
                if abstract_one {
                    return Err(static_error("XTSE3075", "xsl:original names an abstract attribute set"));
                }
                sets.push(original);
                continue;
            }
            let accepted = || self.accepted_sets.iter().find(|(n, _)| same_name(n, &name)).map(|&(_, place)| place);
            match self.set_names.iter().position(|n| same_name(n, &name)).map(|set| self.set_places[set]).or_else(accepted) {
                Some(place) => sets.push(place),
                None => return Err(static_error("XTSE0710", format!("no attribute set is named {token}"))),
            }
        }
        Ok(sets)
    }

    /// XTSE0720 when an attribute set of this package is dependent on itself through use-attribute-sets (section
    /// 10.2.3): an error even if the set is never used or an override breaks the cycle, so every declaration counts.
    /// The package's own sets only: a cycle an xsl:override makes through a used package's sets is found when it
    /// runs (XTDE0640, xslt30-test override-as-003).
    pub(super) fn set_cycle(&self) -> Result<(), XPathError> {
        let sets = &self.build.sets;
        let uses = |s: usize| {
            sets[s].iter().flat_map(|set| &set.parts).flat_map(|part| part.uses.iter().copied()).filter(|u| self.set_places.contains(u))
        };
        for (set, &start) in self.set_places.iter().enumerate() {
            let (mut seen, mut todo) = (vec![false; sets.len()], uses(start).collect::<Vec<_>>());
            while let Some(s) = todo.pop() {
                if s == start {
                    return Err(static_error("XTSE0720", format!("the attribute set {} is dependent on itself", self.set_names[set].local)));
                }
                if !std::mem::replace(&mut seen[s], true) {
                    todo.extend(uses(s));
                }
            }
        }
        Ok(())
    }

    /// The attribute sets, each one's declarations the lower import precedence first, then in declaration order.
    pub(super) fn attribute_sets(&mut self) -> Vec<AttributeSet> {
        std::mem::take(&mut self.set_parts)
            .into_iter()
            .map(|mut parts| {
                parts.sort_by_key(|(precedence, _)| *precedence);
                let streamable = !parts.is_empty() && parts.iter().all(|(_, part)| part.streamable);
                AttributeSet { parts: parts.into_iter().map(|(_, part)| part).collect(), streamable }
            })
            .collect()
    }

    /// Each mode with its rules (the ones for all modes among them), the one to choose first first: the highest
    /// priority, of equals the last declared (section 6.4); and its properties, of each attribute of its xsl:mode
    /// declarations the value of the highest import precedence (XTSE0545). typed="strict" with a rule whose pattern
    /// begins with a step that names an element is XTSE3105 (this processor has no element declarations, section
    /// 6.6.3). A mode can be the initial mode (section 2.3.3) when it is the unnamed mode, the default mode of the
    /// stylesheet (default_mode), or public: xsl:stylesheet is a package that exposes every mode as public (section
    /// 3.5), so a mode is public unless an xsl:mode declares it private, and a mode no xsl:mode declares counts when a
    /// template rule names it.
    pub(super) fn modes(&mut self, default_mode: usize) -> Result<(), XPathError> {
        let count = self.mode_names.len();
        // By mode: whether a template rule names it, and whether one of its rules begins with an element's name.
        let mut named = vec![false; count];
        let mut element_first = vec![false; count];
        for (rule, which) in &self.rules {
            let first = rule.patterns.iter().any(Pattern::names_element_first);
            match which {
                RuleModes::All => element_first.iter_mut().for_each(|e| *e |= first),
                RuleModes::Some(list) => {
                    for &m in list {
                        named[m] = true;
                        element_first[m] |= first;
                    }
                }
            }
        }
        for m in 0..count {
            let place = self.mode_ids[m];
            if self.build.modes[place].instance != self.instance {
                continue;
            }
            let mut mode = Mode::default();
            for attr in MODE_PROPERTIES {
                effective(&self.mode_decls, m, attr)?;
            }
            mode.on_no_match = match effective(&self.mode_decls, m, "on-no-match")? {
                Some("deep-copy") => OnNoMatch::DeepCopy,
                Some("shallow-copy") => OnNoMatch::ShallowCopy,
                Some("deep-skip") => OnNoMatch::DeepSkip,
                Some("shallow-skip") => OnNoMatch::ShallowSkip,
                Some("fail") => OnNoMatch::Fail,
                _ => OnNoMatch::TextOnlyCopy,
            };
            mode.fail_on_multiple = effective(&self.mode_decls, m, "on-multiple-match")? == Some("fail");
            mode.warn_on_no_match = effective(&self.mode_decls, m, "warning-on-no-match")? == Some("yes");
            mode.warn_on_multiple = effective(&self.mode_decls, m, "warning-on-multiple-match")? == Some("yes");
            let typed = effective(&self.mode_decls, m, "typed")?;
            mode.typed = matches!(typed, Some("yes" | "strict" | "lax"));
            if typed == Some("strict") && element_first[m] {
                return Err(static_error("XTSE3105", "a template rule of a mode with typed=\"strict\" begins its pattern with an element name, and there is no element declaration"));
            }
            // Section 2.3.3: the unnamed mode, the package's default mode, a mode an xsl:mode declares that is public
            // or final, and where modes need no declaration one that only a template rule names - unless an
            // xsl:expose that matches it leaves it private.
            let declared = self.mode_decls.iter().any(|d| d.mode == m);
            let component = self.components.iter().find(|c| c.kind == Kind::Mode && c.index == place);
            let exported = component.is_some_and(|c| c.visibility.exported());
            let hidden = component.is_some_and(|c| c.exposed) && !exported;
            mode.initial = self.instance == 0 && (m == 0 || m == default_mode || if declared { exported } else { !self.declared_modes && named[m] && !hidden });
            mode.accumulators = super::accumulators::Applicable::of(effective(&self.mode_decls, m, "use-accumulators")?);
            let slot = &mut self.build.modes[place];
            (slot.mode, slot.strict) = (mode, typed == Some("strict"));
        }
        Ok(())
    }

    /// The named modes as components, each with the visibility an xsl:mode declaration says.
    pub(super) fn mode_components(&self) -> Result<Vec<Component>, XPathError> {
        let mut out = Vec::new();
        for (m, name) in self.mode_names.iter().enumerate() {
            let Some(name) = name else { continue };
            if self.build.modes[self.mode_ids[m]].instance != self.instance {
                continue;
            }
            let declared = effective(&self.mode_decls, m, "visibility")?.and_then(|v| Visibility::parse(v, false));
            out.push(Component::new(Kind::Mode, name.clone(), 0, self.mode_ids[m], declared));
        }
        Ok(out)
    }

    /// Whether mode m is declared (section 3.5.4.1): an xsl:mode declares it, or it is accepted from a used package.
    pub(super) fn mode_declared(&self, m: usize) -> bool {
        self.mode_decls.iter().any(|d| d.mode == m) || self.build.modes[self.mode_ids[m]].instance != self.instance
    }

    /// The mode named name, registered when first named.
    pub(super) fn mode_index(&mut self, name: QNameValue) -> usize {
        if let Some(i) = self.mode_names.iter().position(|m| m.as_ref().is_some_and(|n| same_name(n, &name))) {
            return i;
        }
        // A mode accepted from a used package is that package's; another is this package's own.
        let place = match self.accepted_modes.iter().find(|(n, _)| same_name(n, &name)) {
            Some(&(_, place)) => place,
            None => self.build.new_mode(self.instance, Some(name.clone())),
        };
        self.mode_names.push(Some(name));
        self.mode_ids.push(place);
        self.mode_names.len() - 1
    }

    /// The default mode at e (section 3.7.2): [xsl:]default-mode on the nearest element that has it, else unnamed.
    pub(super) fn default_mode(&mut self, e: u32) -> Result<usize, XPathError> {
        let mut x = e;
        while x != Document::NONE && self.doc.kind_of(x) == NodeKind::Element {
            if let Some(mode) = self.own_default_mode(x)? {
                return Ok(mode);
            }
            x = self.doc.parent_of(x);
        }
        Ok(0)
    }

    /// The mode that element e's own [xsl:]default-mode attribute names.
    pub(super) fn own_default_mode(&mut self, e: u32) -> Result<Option<usize>, XPathError> {
        let found = if self.name(e).0 == XSLT_NAMESPACE { self.attribute(e, "default-mode") } else { self.xsl_attribute(e, "default-mode") };
        let Some(v) = found.map(|v| v.trim().to_owned()) else {
            return Ok(None);
        };
        if v == "#unnamed" {
            return Ok(Some(0));
        }
        let name = self.qname(e, &v)?;
        Ok(Some(self.mode_index(name)))
    }

    /// The modes xsl:template's mode attribute names (section 6.6.1): #all, or a list of #default, #unnamed and names
    /// (XTSE0550 for an empty list, a name twice, #all with others); the default mode when it is absent.
    pub(super) fn template_modes(&mut self, e: u32) -> Result<RuleModes, XPathError> {
        let Some(list) = self.owned(e, "mode") else {
            return Ok(RuleModes::Some(vec![self.default_mode(e)?]));
        };
        let tokens: Vec<&str> = list.split(xmlchars::is_whitespace).filter(|t| !t.is_empty()).collect();
        if tokens.contains(&"#all") {
            return if tokens.len() == 1 { Ok(RuleModes::All) } else { Err(static_error("XTSE0550", "mode=\"#all\" goes alone")) };
        }
        let mut modes = Vec::new();
        for token in &tokens {
            let m = match *token {
                "#default" => self.default_mode(e)?,
                "#unnamed" => 0,
                t if t.starts_with('#') => return Err(static_error("XTSE0550", format!("{t} cannot be a template's mode"))),
                t => {
                    // A token that is no EQName is XTSE0550; a prefix not declared stays XTSE0280.
                    let name = self.qname(e, t).map_err(|err| if err.code == "XTSE0020" { static_error("XTSE0550", format!("\"{t}\" in mode=\"{list}\" is no mode name")) } else { err })?;
                    self.mode_index(name)
                }
            };
            if modes.contains(&m) {
                return Err(static_error("XTSE0550", format!("mode=\"{list}\" names a mode twice")));
            }
            modes.push(m);
        }
        if modes.is_empty() {
            return Err(static_error("XTSE0550", "mode=\"\" names no mode"));
        }
        Ok(RuleModes::Some(modes))
    }

    /// An xsl:param of a template (section 9.2): in scope for the parameters after it and the body (XTSE0580 for a
    /// name twice, XTSE0010 for required="yes" with a default value).
    pub(super) fn param(&mut self, e: u32, before: &[Param]) -> Result<Param, XPathError> {
        self.not_static(e)?;
        let Some(name) = self.owned(e, "name") else {
            return Err(static_error("XTSE0010", "xsl:param needs a name attribute"));
        };
        let name = self.qname(e, &name)?;
        if before.iter().any(|p| same_name(&p.name, &name)) {
            return Err(static_error("XTSE0580", format!("two parameters are named {}", name.local)));
        }
        let required = self.yes_no(e, "required", false)?;
        let tunnel = self.yes_no(e, "tunnel", false)?;
        let value = self.value(e)?;
        if required && (value.select.is_some() || !value.body.is_empty()) {
            return Err(static_error("XTSE0010", "a required parameter has no default value"));
        }
        let slot = self.frame_size;
        self.frame_size += 1;
        self.scope.push(Local { name: name.clone(), slot, used: false });
        Ok(Param { name, slot, value, required, tunnel })
    }

    /// The xsl:with-param children of e (section 10.1.1; XTSE0670 for a name twice); xsl:sort is to come, xsl:fallback
    /// is ignored.
    pub(super) fn with_params(&mut self, e: u32) -> Result<Vec<WithParam>, XPathError> {
        let sorts = self.name(e).1 == "apply-templates";
        let mut params: Vec<WithParam> = Vec::new();
        for child in self.children(e) {
            match self.doc.kind_of(child) {
                NodeKind::Element => match self.name(child) {
                    (XSLT_NAMESPACE, "with-param") => {
                        let Some(name) = self.owned(child, "name") else {
                            return Err(static_error("XTSE0010", "xsl:with-param needs a name attribute"));
                        };
                        let name = self.qname(child, &name)?;
                        let tunnel = self.yes_no(child, "tunnel", false)?;
                        if params.iter().any(|p| same_name(&p.name, &name)) {
                            return Err(static_error("XTSE0670", format!("two xsl:with-param elements are named {}", name.local)));
                        }
                        let value = self.value(child)?;
                        params.push(WithParam { name, tunnel, value });
                    }
                    // Compiled as the sort key specification (super::sort).
                    (XSLT_NAMESPACE, "sort") if sorts => {}
                    (XSLT_NAMESPACE, "fallback") => {}
                    (_, local) => return Err(static_error("XTSE0010", format!("{local} cannot be a child of xsl:{}", self.name(e).1))),
                },
                NodeKind::Text if !self.doc.text_of(child).chars().all(xmlchars::is_whitespace) => {
                    return Err(static_error("XTSE0010", format!("xsl:{} holds no text", self.name(e).1)));
                }
                _ => {}
            }
        }
        Ok(params)
    }

    /// The names of the global variables and parameters, and the stylesheet functions put in the library with their
    /// signatures, before any expression is compiled: an expression may use one declared after it. Of one name (and
    /// arity), the declaration of the highest import precedence is the one in scope; two at that precedence are
    /// XTSE0630 (XTSE0770 for functions).
    pub(super) fn declare_globals_and_functions(&mut self, decls: &[super::modules::Decl]) -> Result<(), XPathError> {
        let mut library = (*self.library).clone();
        let mut global_names: Vec<(QNameValue, usize, u32)> = Vec::new();
        // Each function: its name, arity, precedence, parameter and result types.
        let mut functions: Vec<(QNameValue, u32, Vec<SeqTypeC>, SeqTypeC)> = Vec::new();
        // By global and by function: the visibility its declaration says, and for a global whether it is a
        // parameter that is not static.
        let mut global_facts: Vec<(Option<Visibility>, bool)> = Vec::new();
        let mut function_visibility: Vec<Option<Visibility>> = Vec::new();
        let mut function_places: Vec<(usize, u32)> = Vec::new();
        for d in decls {
            self.enter(d.module);
            let child = d.element;
            if self.doc.kind_of(child) != NodeKind::Element || self.name(child).0 != XSLT_NAMESPACE {
                continue;
            }
            match self.name(child).1 {
                "variable" | "param" => {
                    let name = self.required_name(child)?;
                    global_names.push((name.clone(), self.globals.len(), d.precedence));
                    let param = self.name(child).1 == "param";
                    global_facts.push(if self.is_static_declaration(child)? {
                        (Some(Visibility::Private), false)
                    } else if param {
                        (None, true)
                    } else {
                        (self.declared_visibility(child)?, false)
                    });
                    self.globals.push(name);
                }
                "function" => {
                    let (name, types, result) = self.function_signature(child)?;
                    function_visibility.push(self.declared_visibility(child)?);
                    functions.push((name, d.precedence, types, result));
                    function_places.push((d.module, child));
                }
                _ => {}
            }
        }
        self.bases.globals = reserve(&mut self.build.globals, self.globals.len());
        self.bases.functions = reserve(&mut self.build.functions, functions.len());
        let wins = super::compile::winners(&global_names, "XTSE0630", "two global variables or parameters are named")?;
        self.global_wins = (0..self.globals.len()).map(|g| wins.iter().any(|(_, i)| *i == g)).collect();
        for (name, g) in &wins {
            let (declared, param) = global_facts[*g];
            let place = self.bases.globals + *g;
            self.components.push(Component { param, ..Component::new(Kind::Variable, name.clone(), 0, place, declared) });
            self.global_scope.push((name.clone(), place));
        }
        // A function's identity is its name and arity: the arity goes into the name for the choice of the winners.
        let keyed: Vec<(QNameValue, usize, u32)> = functions
            .iter()
            .enumerate()
            .map(|(i, (name, precedence, types, _))| (QNameValue { local: format!("{}#{}", name.local, types.len()), ..name.clone() }, i, *precedence))
            .collect();
        for (_, index) in super::compile::winners(&keyed, "XTSE0770", "two functions have the name and arity")? {
            let (name, _, types, result) = functions[index].clone();
            let place = self.bases.functions + index;
            let (module, element) = function_places[index];
            self.function_decls.push((name.clone(), types.len(), module, element));
            let signature = Some(Arc::new((types.clone(), result.clone())));
            self.components.push(Component { signature, ..Component::new(Kind::Function, name.clone(), types.len(), place, function_visibility[index]) });
            if self.instance != 0 {
                super::packages::bind_dynamically(&mut self.build, &mut library, &name, &types, &result, place, function_visibility[index] == Some(Visibility::Abstract));
            }
            library.add(FunctionDef {
                uri: name.uri,
                local: name.local,
                params: types,
                result,
                variadic: false,
                updating: false,
                implementation: Box::new(move |call, args| super::globals::call_function(place, call, args)),
            });
        }
        self.library = Arc::new(library);
        Ok(())
    }

    /// The name of the xsl:function e (XTSE0740 in no namespace, XTSE0080 in a reserved one), the types of its
    /// parameters and of its result (item()* where there is no as).
    pub(super) fn function_signature(&mut self, e: u32) -> Result<(QNameValue, Vec<SeqTypeC>, SeqTypeC), XPathError> {
        let name = self.required_name(e)?;
        if name.uri.is_empty() {
            return Err(static_error("XTSE0740", format!("the function name {} is in no namespace", name.local)));
        }
        if RESERVED_NAMESPACES.contains(&name.uri.as_str()) {
            return Err(static_error("XTSE0080", format!("the function name {} is in a reserved namespace", name.local)));
        }
        let params: Vec<u32> = self.children(e).into_iter().filter(|&n| self.doc.kind_of(n) == NodeKind::Element && self.name(n) == (XSLT_NAMESPACE, "param")).collect();
        let any = || parse_resolved_sequence_type("item()*", &StaticContext::default());
        let mut types = Vec::new();
        for &p in &params {
            types.push(match self.owned(p, "as") {
                Some(text) => parse_resolved_sequence_type(&text, &self.static_context(p)?)?,
                None => any()?,
            });
        }
        let result = match self.owned(e, "as") {
            Some(text) => parse_resolved_sequence_type(&text, &self.static_context(e)?)?,
            None => any()?,
        };
        Ok((name, types, result))
    }

    /// The name attribute of e as a QName (XTSE0010 when it is missing).
    pub(super) fn required_name(&self, e: u32) -> Result<QNameValue, XPathError> {
        let Some(name) = self.attribute(e, "name") else {
            return Err(static_error("XTSE0010", format!("xsl:{} needs a name attribute", self.name(e).1)));
        };
        self.qname(e, name)
    }

    /// A global xsl:variable or xsl:param (section 9.5): its value, in a frame of its own; a static one's value is the
    /// one its declaration was given (section 9.6). A stylesheet parameter does not tunnel (XTSE0020).
    pub(super) fn global(&mut self, e: u32, param: bool) -> Result<Global, XPathError> {
        let name = self.required_name(e)?;
        if param && self.yes_no(e, "tunnel", false)? {
            return Err(static_error("XTSE0020", format!("the stylesheet parameter {} does not tunnel", name.local)));
        }
        if let Some(fixed) = self.static_values.get(&(self.module, e)).cloned() {
            let value = Value { select: None, body: Vec::new(), as_type: None, base_uri: String::new() };
            return Ok(Global { name, value, param: None, frame_size: 0, fixed: Some(fixed), visible: true, library: self.instance != 0, focused: false, at: self.place_of(e) });
        }
        self.scope.clear();
        self.frame_size = 0;
        let required = if param { Some(self.yes_no(e, "required", false)?) } else { None };
        self.declaring_name = Some(name.clone());
        let value = self.value(e);
        self.declaring_name = None;
        let mut value = value?;
        // Section 9.1: an abstract variable has no select attribute and no content.
        if !param && self.declared_visibility(e)? == Some(Visibility::Abstract) {
            if value.select.is_some() || !value.body.is_empty() {
                return Err(static_error("XTSE0010", "an abstract xsl:variable has no select attribute and no content"));
            }
            value.body = abstract_body(&name);
        }
        if required == Some(true) && (value.select.is_some() || !value.body.is_empty()) {
            return Err(static_error("XTSE0010", "a required parameter has no default value"));
        }
        let focused = !value.body.is_empty() || self.owned(e, "select").is_some_and(|text| parse_xpath(&text).map_or(true, |ast| reads_focus(&ast)));
        Ok(Global { name, value, param: required, frame_size: self.frame_size, fixed: None, visible: true, library: self.instance != 0, focused, at: self.place_of(e) })
    }

    /// An xsl:function (section 10.3): its parameters (no default value, XTSE0760; a name twice, XTSE0580), the
    /// first slots of its frame, then its body.
    pub(super) fn function(&mut self, e: u32) -> Result<Function, XPathError> {
        let name = self.required_name(e)?;
        // This processor has no extension functions for these to override; still yes or no, and the same when both
        // are present (section 10.3.1, XTSE0020).
        let overrides = self.yes_no(e, "override-extension-function", true)?;
        if self.attribute(e, "override-extension-function").is_some() && self.attribute(e, "override").is_some() && self.yes_no(e, "override", true)? != overrides {
            return Err(static_error("XTSE0020", "xsl:function's override-extension-function and override differ"));
        }
        self.yes_no(e, "override", true)?;
        // new-each-time is yes, no or maybe, cache a boolean (XTSE0020).
        let new_each_time = match self.attribute(e, "new-each-time") {
            Some(value) if value.trim() == "maybe" => None,
            Some(_) => Some(self.yes_no(e, "new-each-time", true)?),
            None => None,
        };
        // cache="yes" asks for the results to be kept (section 10.3.8): they are, unless each call is to give new
        // nodes (new-each-time="yes").
        let cached = self.yes_no(e, "cache", false)?;
        let deterministic = new_each_time == Some(false) || (cached && new_each_time != Some(true));
        self.scope.clear();
        self.frame_size = 0;
        let nodes = self.children(e);
        let mut params: Vec<Option<SeqTypeC>> = Vec::new();
        let mut names: Vec<QNameValue> = Vec::new();
        let mut rest = 0;
        for (i, &n) in nodes.iter().enumerate() {
            match self.doc.kind_of(n) {
                NodeKind::Element if self.name(n) == (XSLT_NAMESPACE, "param") => {
                    self.not_static(n)?;
                    let pname = self.required_name(n)?;
                    if names.iter().any(|p| same_name(p, &pname)) {
                        return Err(static_error("XTSE0580", format!("two parameters are named {}", pname.local)));
                    }
                    // A function parameter is always required and never a tunnel parameter (section 9.2).
                    if !self.yes_no(n, "required", true)? || self.yes_no(n, "tunnel", false)? {
                        return Err(static_error("XTSE0020", "a parameter of a stylesheet function is required and is no tunnel parameter"));
                    }
                    let has_content = self.has_content(n);
                    if self.attribute(n, "select").is_some() || has_content {
                        return Err(static_error("XTSE0760", "a parameter of a stylesheet function has no default value"));
                    }
                    params.push(match self.owned(n, "as") {
                        Some(text) => Some(parse_resolved_sequence_type(&text, &self.static_context(n)?)?),
                        None => None,
                    });
                    let slot = self.frame_size;
                    self.frame_size += 1;
                    self.scope.push(Local { name: pname.clone(), slot, used: false });
                    names.push(pname);
                    rest = i + 1;
                }
                NodeKind::Element => break,
                NodeKind::Text if !self.doc.text_of(n).chars().all(xmlchars::is_whitespace) => break,
                _ => {}
            }
        }
        let as_type = match self.owned(e, "as") {
            Some(text) => Some(parse_resolved_sequence_type(&text, &self.static_context(e)?)?),
            None => None,
        };
        let mut body = self.body_of(e, &nodes[rest..])?;
        // Section 10.3.4: an abstract function has no body.
        if self.declared_visibility(e)? == Some(Visibility::Abstract) {
            if !body.is_empty() {
                return Err(static_error("XTSE0010", "an abstract xsl:function has no content but its parameters"));
            }
            body = abstract_body(&name);
        }
        Ok(Function { name, params, as_type, body, frame_size: self.frame_size, deterministic, new_each_time, initial: true })
    }

    /// The variables an expression at e sees beyond its local ones: the global ones in scope (of each name the one
    /// of the highest import precedence, none of the name being declared), added to sc.
    pub(super) fn global_variables(&self, sc: &mut StaticContext) -> Vec<VarRef> {
        let visible = || self.global_scope.iter().filter(|(name, _)| self.declaring_name.as_ref().is_none_or(|n| !same_name(n, name)));
        sc.variables.extend(visible().map(|(name, _)| name.clone()));
        let mut refs: Vec<VarRef> = visible().map(|&(_, place)| VarRef::Global(place)).collect();
        // Section 3.5.3.4: in a variable of an xsl:override, the variable it overrides.
        if let Some((Kind::Variable, original, false)) = self.original {
            sc.variables.push(super::overrides::original_name());
            refs.push(VarRef::Global(original));
        }
        refs
    }

    /// An xsl:template (section 6.4, 10.1): its parameters, its body, and with a match pattern its rules.
    pub(super) fn template(&mut self, e: u32, index: usize) -> Result<Template, XPathError> {
        let name = self.attribute(e, "name").map(|n| self.qname(e, n)).transpose()?;
        let match_text = self.owned(e, "match");
        if name.is_none() && match_text.is_none() {
            return Err(static_error("XTSE0500", "xsl:template needs a match or a name attribute"));
        }
        if match_text.is_none() && (self.attribute(e, "mode").is_some() || self.attribute(e, "priority").is_some()) {
            return Err(static_error("XTSE0500", "xsl:template has a mode or a priority only with a match attribute"));
        }
        if let Some(text) = match_text {
            let mut sc = self.static_context(e)?;
            self.behave_1_0(e, &mut sc);
            let vars = self.global_variables(&mut sc);
            let alternatives = compile_pattern(&text, &sc, &vars)?;
            self.note_children(&text);
            let motionless = super::stream_modes::motionless_pattern(&text);
            let modes = self.template_modes(e)?;
            match self.override_modes.clone() {
                Some(of_used) => self.check_override_modes(&modes, &of_used)?,
                // Section 3.5.4: a rule joins a mode of a used package only from an xsl:override.
                None => {
                    if let RuleModes::Some(list) = &modes
                        && let Some(&m) = list.iter().find(|&&m| self.build.modes[self.mode_ids[m]].instance != self.instance)
                    {
                        let name = self.mode_names[m].as_ref().map_or("", |n| n.local.as_str());
                        return Err(static_error("XTSE3050", format!("a template rule is in the mode {name} of a used package, and not in an xsl:override")));
                    }
                }
            }
            if let RuleModes::Some(list) = &modes {
                for &m in list {
                    self.refer_to_mode(m);
                }
            }
            match self.owned(e, "priority") {
                Some(p) => {
                    let priority = priority(&p)?;
                    let patterns = alternatives.into_iter().map(|(p, _)| p).collect();
                    self.rules.push((Rule { patterns, priority, template: index, precedence: self.precedence, low: self.level_low, motionless }, modes));
                }
                None => {
                    for (pattern, priority) in alternatives {
                        self.rules.push((Rule { patterns: vec![pattern], priority, template: index, precedence: self.precedence, low: self.level_low, motionless }, modes.clone()));
                    }
                }
            }
        }
        let as_type = match self.owned(e, "as") {
            Some(text) => Some(parse_resolved_sequence_type(&text, &self.static_context(e)?)?),
            None => None,
        };
        self.scope.clear();
        self.frame_size = 0;
        let nodes = self.children(e);
        let mut params: Vec<Param> = Vec::new();
        let mut rest = 0;
        let (mut context_use, mut context_as, mut context_seen) = (ContextUse::Optional, None, false);
        for (i, &n) in nodes.iter().enumerate() {
            match self.doc.kind_of(n) {
                NodeKind::Element if self.name(n) == (XSLT_NAMESPACE, "param") => {
                    let p = self.param(n, &params)?;
                    params.push(p);
                    rest = i + 1;
                }
                NodeKind::Element if self.name(n) == (XSLT_NAMESPACE, "context-item") => {
                    if context_seen || !params.is_empty() {
                        return Err(static_error("XTSE0010", "xsl:context-item is the first child of xsl:template, once"));
                    }
                    (context_use, context_as) = self.context_item(n, name.is_some())?;
                    context_seen = true;
                    rest = i + 1;
                }
                NodeKind::Element => break,
                NodeKind::Text if !self.doc.text_of(n).chars().all(xmlchars::is_whitespace) => break,
                _ => {}
            }
        }
        let mut body = self.body_of(e, &nodes[rest..])?;
        // Section 10.1: an abstract template has no body and no match pattern.
        if let Some(name) = &name
            && self.declared_visibility(e)? == Some(Visibility::Abstract)
        {
            if !body.is_empty() || self.attribute(e, "match").is_some() {
                return Err(static_error("XTSE0010", "an abstract xsl:template has no content but its parameters, and no match attribute"));
            }
            body = abstract_body(name);
        }
        // Or so with the stylesheet functions and attribute sets that stay within a cut (StreamCalls, worked out the
        // first time a template needs it; the functions and sets are all declared by now).
        let mut snapshot_safe = self.snapshot_safe(e, false);
        if !snapshot_safe && self.instance == 0 && (!self.function_decls.is_empty() || !self.set_decls.is_empty()) {
            self.learn_stream_calls();
            snapshot_safe = self.snapshot_safe(e, true);
        }
        // A rule for the document node alone: a document node streamed has nothing beside it or above it, so its
        // body may look anywhere (Template::document_only), and one with no parameters may be run as a streamable
        // xsl:source-document's content is (StreamPlan).
        let root = self.attribute(e, "match").is_some_and(|m| m.trim_matches(xmlchars::is_whitespace) == "/");
        // A mode it applies that cannot be told: taken as not safe.
        let applies = if snapshot_safe || root { self.applied_modes(e) } else { None };
        let document_only = root && applies.is_some();
        let snapshot_safe = snapshot_safe && applies.is_some();
        let shell = if snapshot_safe { self.shell(e) } else { None };
        let plain = rest == 0 && as_type.is_none() && self.instance == 0 && !self.reaches_rule(e);
        let document_plan = if document_only && shell.is_none() && plain { self.stream_plan(e).ok().map(Box::new) } else { None };
        Ok(Template { params, body, as_type, context_use, context_as, frame_size: self.frame_size, snapshot_safe, shell, applies: applies.unwrap_or_default(), document_only, document_plan })
    }

    /// xsl:context-item (section 10.1.4): use (required, optional, absent; a template rule's only required, XTSE0020)
    /// and the item type as (not with absent, XTSE3088).
    pub(super) fn context_item(&mut self, e: u32, named: bool) -> Result<(ContextUse, Option<crate::xpath::sequence_types::SeqTypeC>), XPathError> {
        let context_use = match self.attribute(e, "use").map(str::trim) {
            None | Some("optional") => ContextUse::Optional,
            Some("required") => ContextUse::Required,
            Some("absent") => ContextUse::Absent,
            Some(other) => return Err(static_error("XTSE0020", format!("use=\"{other}\" is not required, optional or absent"))),
        };
        if !named && self.attribute(e, "use").is_some() && context_use != ContextUse::Required {
            return Err(static_error("XTSE0020", "the xsl:context-item of a template rule can only be required"));
        }
        let as_type = match self.owned(e, "as") {
            Some(_) if context_use == ContextUse::Absent => return Err(static_error("XTSE3088", "xsl:context-item use=\"absent\" has no as")),
            Some(text) => Some(self.item_type(e, &text)?),
            None => None,
        };
        Ok((context_use, as_type))
    }

    /// The as of xsl:context-item and xsl:global-context-item: an ItemType, a sequence type of exactly one item
    /// (XTSE0020 for an occurrence indicator or empty-sequence()).
    pub(super) fn item_type(&mut self, e: u32, text: &str) -> Result<crate::xpath::sequence_types::SeqTypeC, XPathError> {
        let t = parse_resolved_sequence_type(text, &self.static_context(e)?)?;
        if t.empty_sequence || t.occurrence.is_some() {
            return Err(static_error("XTSE0020", format!("xsl:{} as=\"{}\" is no item type", self.name(e).1, text.trim())));
        }
        Ok(t)
    }
}

/// A namespace alias (section 11.1.4): names in the literal namespace go to the target namespace, with the prefix.
#[derive(Clone, Debug)]
pub(super) struct Alias {
    pub literal: String,
    pub target: String,
    pub prefix: String,
}

/// The namespace aliases in effect, from the declarations (with their import precedences) in declaration order:
/// for each literal namespace the one of the highest import precedence - XTSE0810 when two there name different
/// targets; of one target the last declared result prefix.
pub(super) fn alias_winners(declared: Vec<(Alias, u32)>) -> Result<Vec<Alias>, XPathError> {
    let mut won: Vec<(Alias, u32)> = Vec::new();
    let mut conflicts: Vec<(String, u32)> = Vec::new();
    for (alias, precedence) in declared {
        match won.iter_mut().find(|(a, _)| a.literal == alias.literal) {
            None => won.push((alias, precedence)),
            Some(w) if precedence > w.1 => *w = (alias, precedence),
            Some(w) if precedence == w.1 && w.0.target != alias.target => conflicts.push((alias.literal, precedence)),
            Some(w) if precedence == w.1 => w.0.prefix = alias.prefix,
            Some(_) => {}
        }
    }
    if won.iter().any(|(a, p)| conflicts.iter().any(|(l, q)| *l == a.literal && q == p)) {
        return Err(static_error("XTSE0810", "two xsl:namespace-alias declarations of one import precedence give a namespace different targets"));
    }
    Ok(won.into_iter().map(|(a, _)| a).collect())
}
