//! xsl:override (XSLT 3.0 sections 3.5.3.3 to 3.5.4): a declaration of the using package takes the place, in the
//! tables, of the component it overrides, so that every reference compiled into the used package (and into the
//! packages that one uses) reaches it. The overridden component moves to a new place, the one xsl:original names. A
//! template rule in xsl:override joins a mode of the used package, ahead of that package's rules.

use std::collections::HashMap;
use std::sync::Arc;

use super::XSLT_NAMESPACE;
use super::compile::{Compiler, same_name, static_error};
use super::declarations::RuleModes;
use super::instructions::{Instr, Template};
use super::modules::Decl;
use super::packages::{Component, Kind, Match, Selection, Visibility};
use crate::core::error::XPathError;
use crate::tree::NodeKind;
use crate::xdm::item::QNameValue;
use crate::xpath::StaticContext;
use crate::xpath::functions::FunctionDef;
use crate::xpath::sequence_types::{SeqTypeC, parse_resolved_sequence_type};
use crate::xpath::subtype::subtype;

/// A declaration in an xsl:override, compiled among the declarations of its package once every used package is.
pub(super) struct Overriding {
    pub module: usize,
    pub element: u32,
    pub precedence: u32,
    pub low: u32,
    /// The component it overrides, for one with a name: its kind, its place in the tables (now this declaration's),
    /// the place it moved to, and whether it is abstract (xsl:original is then XTSE3075).
    pub named: Option<(Kind, usize, usize, bool)>,
    /// A function's parameter types and result type.
    pub signature: Option<Arc<(Vec<SeqTypeC>, SeqTypeC)>>,
    /// The modes of the used package, each with its visibility there: the ones a template rule here may join.
    pub modes: Arc<Vec<(QNameValue, usize, Visibility)>>,
}

/// What xsl:original names while an overriding declaration is compiled: the kind of the overridden component, its
/// place, and whether it is abstract.
pub(super) type Original = (Kind, usize, bool);

/// The name xsl:original.
pub(super) fn original_name() -> QNameValue {
    QNameValue { prefix: "xsl".to_owned(), uri: XSLT_NAMESPACE.to_owned(), local: "original".to_owned() }
}

/// Whether name is xsl:original.
pub(super) fn is_original(name: &QNameValue) -> bool {
    name.uri == XSLT_NAMESPACE && name.local == "original"
}

/// The body of an abstract component (section 3.5.3.2): XTDE3052 when it is invoked.
pub(super) fn abstract_body(name: &QNameValue) -> Vec<Instr> {
    vec![Instr::Fail { code: "XTDE3052", message: format!("{} is abstract, and no package overrides it", name.local) }]
}

/// The error of a body that is abstract_body's: an abstract template is not invoked, whatever its parameters are given.
pub(super) fn abstract_error(body: &[Instr]) -> Option<XPathError> {
    match body {
        [Instr::Fail { code: "XTDE3052", message }] => Some(XPathError::new("XTDE3052", message.clone())),
        _ => None,
    }
}

/// Whether the message of an error for a name that is not declared names one whose local part is "original", as
/// the names of xsl:original are written.
fn names_original(message: &str) -> bool {
    message.split(|c: char| c.is_whitespace() || c == '$').any(|word| word.split('#').next().and_then(|name| name.rsplit([':', '}']).next()) == Some("original"))
}

/// Whether two types are identical (section 3.5.3.3): each is a subtype of the other.
fn identical(a: &SeqTypeC, b: &SeqTypeC) -> bool {
    subtype(a, b) && subtype(b, a)
}

/// identical for declared types, of which an absent one is default ("item()*", or "item()" for a context item).
fn identical_declared(a: Option<&SeqTypeC>, b: Option<&SeqTypeC>, default: &str) -> bool {
    match (a, b) {
        (None, None) => true,
        _ => {
            let Ok(default) = parse_resolved_sequence_type(default, &StaticContext::default()) else {
                return false;
            };
            identical(a.unwrap_or(&default), b.unwrap_or(&default))
        }
    }
}

/// Whether the named template new may override old (section 3.5.3.3): the same result type; each parameter of old
/// that does not tunnel again in new, with its type and its required; a tunnel parameter of old, where new has one
/// of its name, a tunnel parameter of its type there; any other parameter of new not required; and the context
/// items equivalent.
fn compatible_templates(old: &Template, new: &Template) -> bool {
    let same_type = |a: &Option<SeqTypeC>, b: &Option<SeqTypeC>| identical_declared(a.as_ref(), b.as_ref(), "item()*");
    if !same_type(&old.as_type, &new.as_type) {
        return false;
    }
    for p in &old.params {
        match new.params.iter().find(|q| same_name(&q.name, &p.name) && (p.tunnel || !q.tunnel)) {
            Some(q) if p.tunnel => {
                if !q.tunnel || !same_type(&p.value.as_type, &q.value.as_type) {
                    return false;
                }
            }
            Some(q) => {
                if q.required != p.required || !same_type(&p.value.as_type, &q.value.as_type) {
                    return false;
                }
            }
            None if p.tunnel => {}
            None => return false,
        }
    }
    let added = |q: &super::instructions::Param| !old.params.iter().any(|p| same_name(&p.name, &q.name) && p.tunnel == q.tunnel);
    if new.params.iter().any(|q| added(q) && q.required) {
        return false;
    }
    old.context_use == new.context_use && identical_declared(old.context_as.as_ref(), new.context_as.as_ref(), "item()")
}

impl Compiler {
    /// The declarations in the xsl:override children (overrides) of the xsl:use-package d, against the components of
    /// the used package, whose rules are the ones from rules_from on: each named one takes the place of the
    /// component of its name (XTSE3058 when there is none, XTSE3060 when that one is not public or abstract,
    /// XTSE3051 when an xsl:accept names it, XTSE3055 for a second declaration of its name in this package), which
    /// is taken out of components; all wait in self.overriding.
    pub(super) fn override_declarations(&mut self, overrides: &[u32], d: &Decl, components: &mut Vec<Component>, accepts: &[Selection], rules_from: usize) -> Result<(), XPathError> {
        let modes: Arc<Vec<(QNameValue, usize, Visibility)>> = Arc::new(components.iter().filter(|c| c.kind == Kind::Mode).map(|c| (c.name.clone(), c.index, c.visibility)).collect());
        // The named templates overridden: where each was, and where it is now.
        let mut moved: HashMap<usize, usize> = HashMap::new();
        for &o in overrides {
            for e in self.children(o) {
                if self.doc.kind_of(e) != NodeKind::Element || self.name(e).0 != XSLT_NAMESPACE || self.excluded[self.module].contains(&e) {
                    continue;
                }
                let (named, signature) = self.override_declaration(e, components, accepts, &mut moved)?;
                self.overriding.push(Overriding { module: d.module, element: e, precedence: d.precedence, low: d.low, named, signature, modes: modes.clone() });
            }
        }
        // A rule of the used package whose template is overridden by its name keeps the template it had.
        if !moved.is_empty() {
            for (rule, _) in &mut self.build.rules[rules_from..] {
                if let Some(&now) = moved.get(&rule.template) {
                    rule.template = now;
                }
            }
        }
        Ok(())
    }

    /// One declaration of an xsl:override: what it overrides, and a function's signature.
    #[allow(clippy::type_complexity)]
    fn override_declaration(&mut self, e: u32, components: &mut Vec<Component>, accepts: &[Selection], moved: &mut HashMap<usize, usize>) -> Result<(Option<(Kind, usize, usize, bool)>, Option<Arc<(Vec<SeqTypeC>, SeqTypeC)>>), XPathError> {
        let local = self.name(e).1.to_owned();
        let (kind, param) = match local.as_str() {
            "template" => (Kind::Template, false),
            "function" => (Kind::Function, false),
            "variable" => (Kind::Variable, false),
            "param" => (Kind::Variable, true),
            "attribute-set" => (Kind::AttributeSet, false),
            _ => return Err(static_error("XTSE0010", format!("xsl:{local} is not a declaration xsl:override holds"))),
        };
        if kind == Kind::Template && self.attribute(e, "name").is_none() {
            // A template rule only: section 3.5.4.
            return Ok((None, None));
        }
        if kind == Kind::Variable && self.is_static_declaration(e)? {
            return Err(static_error("XTSE3060", "a static variable or parameter is private to its package: it overrides nothing"));
        }
        let mut signature = None;
        let (name, arity) = if kind == Kind::Function {
            let (name, types, result) = self.function_signature(e)?;
            let arity = types.len();
            signature = Some(Arc::new((types, result)));
            (name, arity)
        } else {
            (self.required_name(e)?, 0)
        };
        let declared = if param { None } else { self.declared_visibility(e)? };
        let probe = Component { param, signature: signature.clone(), ..Component::new(kind, name.clone(), arity, 0, declared) };
        let own_set = kind == Kind::AttributeSet && self.set_names.iter().any(|n| same_name(n, &name));
        let own_global = kind == Kind::Variable && self.globals.iter().any(|n| same_name(n, &name));
        if own_set || own_global || self.components.iter().any(|c| !c.accepted && c.homonymous(&probe)) {
            // Two functions of one name and arity are XTSE0770 as well, the code xslt30-test expects for them
            // (override-f-019, override-f-020).
            let code = if kind == Kind::Function { "XTSE0770" } else { "XTSE3055" };
            return Err(static_error(code, format!("the declaration of {} in xsl:override has the name of another declaration of the package", name.local)));
        }
        let Some(at) = components.iter().position(|c| c.homonymous(&probe)) else {
            return Err(static_error("XTSE3058", format!("the declaration of {} in xsl:override matches no component of the used package", name.local)));
        };
        if self.components.iter().any(|c| c.homonymous(&probe)) {
            return Err(static_error("XTSE3050", format!("{} is declared in xsl:override, and accepted from another used package", name.local)));
        }
        let overridden = components.remove(at);
        if !matches!(overridden.visibility, Visibility::Public | Visibility::Abstract) {
            return Err(static_error("XTSE3060", format!("{} is {:?} in the used package: it cannot be overridden", name.local, overridden.visibility)));
        }
        if accepts.iter().any(|a| a.matches(&overridden) == Some(Match::Explicit)) {
            return Err(static_error("XTSE3051", format!("xsl:accept names {}, which the xsl:override beside it declares", name.local)));
        }
        if let (Some(new), Some(old)) = (&signature, &overridden.signature)
            && !(new.0.iter().zip(&old.0).all(|(a, b)| identical(a, b)) && identical(&new.1, &old.1))
        {
            return Err(static_error("XTSE3070", format!("the function {} in xsl:override has not the types of the one it overrides", name.local)));
        }
        let place = overridden.index;
        // The overridden component to a new place; this declaration's name to its old one.
        let original = match kind {
            Kind::Template => {
                let old = self.build.templates[place].take();
                self.build.templates.push(old);
                self.template_names.push((name.clone(), place));
                let now = self.build.templates.len() - 1;
                moved.insert(place, now);
                now
            }
            Kind::Variable => {
                let old = self.build.globals[place].take();
                self.build.globals.push(old);
                self.global_scope.push((name.clone(), place));
                self.build.globals.len() - 1
            }
            Kind::Function => {
                let old = self.build.functions[place].take();
                self.build.functions.push(old);
                // What the used package finds by this name when its expressions are evaluated is the function
                // overridden still (section 3.5.3.6).
                self.build.function_moved(place, self.build.functions.len() - 1);
                if let Some(signature) = &signature {
                    let mut library = (*self.library).clone();
                    if self.instance != 0 {
                        super::packages::bind_dynamically(&mut self.build, &mut library, &name, &signature.0, &signature.1, place, false);
                    }
                    library.add(FunctionDef {
                        uri: name.uri.clone(),
                        local: name.local.clone(),
                        params: signature.0.clone(),
                        result: signature.1.clone(),
                        variadic: false,
                        updating: false,
                        implementation: Box::new(move |call, args| super::globals::call_function(place, call, args)),
                    });
                    self.library = Arc::new(library);
                }
                self.build.functions.len() - 1
            }
            Kind::AttributeSet => {
                let old = self.build.sets[place].take();
                self.build.sets.push(old);
                // An attribute set of this package, whose place is not among the ones reserved for them.
                self.set_names.push(name.clone());
                self.set_parts.push(Vec::new());
                self.set_visibility.push(None);
                self.set_places.push(place);
                let now = self.build.sets.len() - 1;
                self.set_originals.push((self.set_names.len() - 1, now));
                now
            }
            Kind::Mode => place,
        };
        // An attribute set's component is made with those of the other sets of the package.
        if kind != Kind::AttributeSet {
            self.components.push(Component { index: place, ..probe });
        }
        Ok((Some((kind, place, original, overridden.visibility == Visibility::Abstract)), signature))
    }

    /// The declarations of the xsl:override elements compiled, each into the place of what it overrides: with
    /// xsl:original the name of the overridden component (XTSE3075 when that one is abstract), and XTSE3070 when
    /// its signature is not compatible with that one's.
    pub(super) fn overriding_declarations(&mut self) -> Result<(), XPathError> {
        for o in std::mem::take(&mut self.overriding) {
            self.enter(o.module);
            (self.precedence, self.level_low) = (o.precedence, o.low);
            self.original = o.named.map(|(kind, _, original, abstract_one)| (kind, original, abstract_one));
            self.override_modes = Some(o.modes.clone());
            self.override_rule = self.name(o.element).1 == "template" && self.attribute(o.element, "match").is_some();
            let done = self.overriding_declaration(&o);
            self.override_rule = false;
            let abstract_one = self.original.is_some_and(|(_, _, abstract_one)| abstract_one);
            (self.original, self.override_modes) = (None, None);
            done.map_err(|e| {
                // The names xsl:original would have are not declared when the overridden component is abstract.
                if abstract_one && matches!(e.code.as_str(), "XPST0008" | "XPST0017") && names_original(&e.message) {
                    static_error("XTSE3075", "xsl:original names an abstract component")
                } else {
                    e
                }
            })?;
        }
        Ok(())
    }

    fn overriding_declaration(&mut self, o: &Overriding) -> Result<(), XPathError> {
        let e = o.element;
        let incompatible = |what: &str| static_error("XTSE3070", format!("the {what} in xsl:override is not compatible with the one it overrides"));
        match o.named {
            // A template rule: its template has a place of its own.
            None => {
                self.build.templates.push(None);
                let place = self.build.templates.len() - 1;
                let template = self.template(e, place)?;
                self.build.templates[place] = Some(template);
            }
            Some((Kind::Template, place, original, _)) => {
                let template = self.template(e, place)?;
                if self.build.templates[original].as_ref().is_some_and(|old| !compatible_templates(old, &template)) {
                    return Err(incompatible("template"));
                }
                self.build.templates[place] = Some(template);
            }
            Some((Kind::Variable, place, original, _)) => {
                let global = self.global(e, self.name(e).1 == "param")?;
                if self.build.globals[original].as_ref().is_some_and(|old| !identical_declared(old.value.as_type.as_ref(), global.value.as_type.as_ref(), "item()*")) {
                    return Err(incompatible("variable"));
                }
                self.build.globals[place] = Some(global);
            }
            Some((Kind::Function, place, original, abstract_one)) => {
                let saved = self.library.clone();
                if !abstract_one && let Some(signature) = &o.signature {
                    let mut library = (*saved).clone();
                    // A name of the static context alone: the function item has the name of the function, and
                    // no lookup by name finds xsl:original (section 3.5.3.4).
                    let name = self.required_name(e)?;
                    let def = FunctionDef {
                        uri: name.uri.clone(),
                        local: name.local.clone(),
                        params: signature.0.clone(),
                        result: signature.1.clone(),
                        variadic: false,
                        updating: false,
                        implementation: Box::new(move |call, args| super::globals::call_function(original, call, args)),
                    };
                    library.add_static_only(XSLT_NAMESPACE, "original", def, name);
                    self.library = Arc::new(library);
                }
                let function = self.function(e);
                self.library = saved;
                let function = function?;
                if self.build.functions[original].as_ref().is_some_and(|old| old.new_each_time != function.new_each_time) {
                    return Err(incompatible("function"));
                }
                self.build.functions[place] = Some(function);
            }
            Some((Kind::AttributeSet, ..)) => self.attribute_set_declaration(e)?,
            Some((Kind::Mode, ..)) => {}
        }
        Ok(())
    }

    /// The modes of a template rule in xsl:override (section 3.5.4), which are modes of the used package: XTSE3440
    /// for all the modes or the unnamed one, XTSE3058 for one that is not the used package's (or that an xsl:accept
    /// hides), XTSE3060 for one that is not public there.
    pub(super) fn check_override_modes(&self, modes: &RuleModes, of_used: &[(QNameValue, usize, Visibility)]) -> Result<(), XPathError> {
        let RuleModes::Some(list) = modes else {
            return Err(static_error("XTSE3440", "a template rule in xsl:override names its modes: not #all"));
        };
        for &m in list {
            if m == 0 {
                return Err(static_error("XTSE3440", "a template rule in xsl:override is not in the unnamed mode"));
            }
            let Some(name) = &self.mode_names[m] else { continue };
            match of_used.iter().find(|(n, ..)| same_name(n, name)) {
                Some((_, place, Visibility::Public)) if *place == self.mode_ids[m] => {}
                None | Some((_, _, Visibility::Public)) => {
                    return Err(static_error("XTSE3058", format!("the mode {} of a template rule in xsl:override is no mode of the used package this package sees", name.local)));
                }
                Some((_, _, visibility)) => {
                    return Err(static_error("XTSE3060", format!("the mode {} is {visibility:?} in the used package: a template rule cannot be added to it", name.local)));
                }
            }
        }
        Ok(())
    }
}
