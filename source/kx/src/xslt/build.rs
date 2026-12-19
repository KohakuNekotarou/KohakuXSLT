//! The tables one compilation fills. A stylesheet is assembled from packages (XSLT 3.0 section 3.5), and each use of a
//! package is compiled as a package instance of its own: all the instances put their templates, global variables,
//! functions, attribute sets, template rules and modes into these tables, so an instruction refers to a component by
//! its place, whichever instance declares it. An instance takes the places of its components before the packages it
//! uses are compiled - their references to a component it overrides are to that component's place - and fills them
//! afterwards.

use super::accumulators::Accumulator;
use super::compile::{same_name, static_error};
use super::eval::OutputFormat;
use super::instructions::{AttributeSet, ContextUse, Function, Global, Mode, Rule, Stylesheet, Template};
use super::keys::KeyDef;
use super::patterns::Pattern;
use super::strip::SpaceRules;
use crate::core::error::XPathError;
use crate::serialize::SerializationParams;
use crate::xdm::item::QNameValue;
use crate::xpath::sequence_types::SeqTypeC;
use std::sync::Arc;

/// A mode in the making: its properties, its name (None: an unnamed mode) and the instance that declares it.
pub(super) struct ModeSlot {
    pub mode: Mode,
    pub name: Option<QNameValue>,
    pub instance: usize,
    /// typed="strict": XTSE3105 for a rule whose pattern begins with an element's name.
    pub strict: bool,
}

#[derive(Default)]
pub(super) struct Build {
    pub templates: Vec<Option<Template>>,
    pub globals: Vec<Option<Global>>,
    pub functions: Vec<Option<Function>>,
    pub sets: Vec<Option<AttributeSet>>,
    /// The template rules with the modes each is for, in the order the instances finished.
    pub rules: Vec<(Rule, Vec<usize>)>,
    pub modes: Vec<ModeSlot>,
    /// Each xsl:call-template to a template that was not compiled when the call's instance finished: the template,
    /// and the non-tunnel parameters passed (checked when all the instances have).
    pub calls: Vec<(usize, Vec<QNameValue>, bool)>,
    pub keys: Vec<KeyDef>,
    pub accumulators: Vec<Accumulator>,
    /// The package instances begun.
    pub instances: usize,
    /// The import precedences the finished instances took: the rules of the next to finish are numbered from here,
    /// so that an instance's rules come before those of the instances it uses (section 3.5.4) and
    /// xsl:apply-imports stays within its instance.
    pub precedences: u32,
    pub libraries: Vec<super::instructions::LibraryLocal>,
    /// The function declarations a lookup by name in a library package is bound to (section 3.5.3.6): where the
    /// body of each stands among functions - an override moves it.
    pub function_decls: Vec<usize>,
    /// The packages being compiled, the outermost first: each one's name and version (XTSE3005 for one that would
    /// use itself).
    pub using: Vec<(String, super::package_version::PackageVersion)>,
    /// Whether an expression or pattern may call fn:has-children (Stylesheet::looks_ahead).
    pub looks_ahead: bool,
}

/// The first places of an instance's own templates, global variables, functions and attribute sets.
#[derive(Clone, Copy, Default)]
pub(super) struct Bases {
    pub templates: usize,
    pub globals: usize,
    pub functions: usize,
    pub sets: usize,
}

/// What the top-level package says for the stylesheet as a whole.
pub(super) struct Top {
    pub template_names: Vec<(QNameValue, usize)>,
    pub private_initial_template: bool,
    pub output: SerializationParams,
    pub output_method_given: bool,
    pub named_outputs: Vec<(QNameValue, OutputFormat)>,
    pub xhtml_by_default: bool,
    pub dynamic_evaluation: bool,
    pub build_tree: bool,
    pub base_uri: String,
    pub default_mode: usize,
    pub global_context: (ContextUse, Option<SeqTypeC>),
    pub space: Arc<SpaceRules>,
}

/// More places at the end of a table, to be filled: the first of them.
pub(super) fn reserve<T>(table: &mut Vec<Option<T>>, count: usize) -> usize {
    let first = table.len();
    table.resize_with(first + count, || None);
    first
}

/// XTSE0680 and XTSE0690 (section 10.1.2): an xsl:call-template that passes the non-tunnel parameters named passed
/// to template. lenient: the instruction has XSLT 1.0 behavior, where a parameter the template does not declare is
/// no error.
pub(super) fn check_call(template: &Template, passed: &[QNameValue], lenient: bool) -> Result<(), XPathError> {
    let params = &template.params;
    if !lenient && let Some(n) = passed.iter().find(|n| !params.iter().any(|p| !p.tunnel && same_name(&p.name, n))) {
        return Err(static_error("XTSE0680", format!("xsl:call-template passes {}, which the template does not declare", n.local)));
    }
    if let Some(p) = params.iter().find(|p| p.required && !p.tunnel && !passed.iter().any(|n| same_name(&p.name, n))) {
        return Err(static_error("XTSE0690", format!("xsl:call-template does not pass the required parameter {}", p.name.local)));
    }
    Ok(())
}

fn filled<T>(table: Vec<Option<T>>, what: &str) -> Result<Vec<T>, XPathError> {
    let count = table.len();
    let all: Vec<T> = table.into_iter().flatten().collect();
    if all.len() == count { Ok(all) } else { Err(XPathError::new("KXIN0001", format!("a place taken for {what} was not filled"))) }
}

impl Build {
    /// A new mode of instance: its place.
    pub(super) fn new_mode(&mut self, instance: usize, name: Option<QNameValue>) -> usize {
        self.modes.push(ModeSlot { mode: Mode::default(), name, instance, strict: false });
        self.modes.len() - 1
    }

    /// The stylesheet, when every instance has finished: each mode's rules, the one to choose first first - the
    /// highest import precedence, then priority, then the last declared (section 6.4).
    /// The number, among function_decls, of the declaration whose body stands at place.
    pub(super) fn function_decl(&mut self, place: usize) -> usize {
        self.function_decls.iter().position(|&p| p == place).unwrap_or_else(|| {
            self.function_decls.push(place);
            self.function_decls.len() - 1
        })
    }

    /// The body of the function at from stands at to from now on.
    pub(super) fn function_moved(&mut self, from: usize, to: usize) {
        if let Some(place) = self.function_decls.iter_mut().find(|place| **place == from) {
            *place = to;
        }
    }

    pub(super) fn finish(self, top: Top) -> Result<Stylesheet, XPathError> {
        let templates = filled(self.templates, "a template")?;
        for (t, passed, lenient) in &self.calls {
            check_call(&templates[*t], passed, *lenient)?;
        }
        let mut modes = self.modes;
        for (i, (_, which)) in self.rules.iter().enumerate() {
            for &m in which {
                modes[m].mode.rules.push(i);
            }
        }
        let rules: Vec<Rule> = self.rules.into_iter().map(|(r, _)| r).collect();
        for slot in &mut modes {
            slot.mode.rules.sort_by(|&a, &b| {
                let (ra, rb) = (&rules[a], &rules[b]);
                rb.precedence.cmp(&ra.precedence).then(rb.priority.total_cmp(&ra.priority)).then(b.cmp(&a))
            });
            if slot.strict && slot.mode.rules.iter().any(|&r| rules[r].patterns.iter().any(Pattern::names_element_first)) {
                return Err(static_error("XTSE3105", "a template rule of a mode with typed=\"strict\" begins its pattern with an element name, and there is no element declaration"));
            }
        }
        let mode_names = modes.iter().map(|m| m.name.clone()).collect();
        Ok(Stylesheet {
            templates,
            template_names: top.template_names,
            private_initial_template: top.private_initial_template,
            simplified: None,
            named_outputs: top.named_outputs,
            output: top.output,
            output_method_given: top.output_method_given,
            xhtml_by_default: top.xhtml_by_default,
            dynamic_evaluation: top.dynamic_evaluation,
            looks_ahead: self.looks_ahead,
            allow_transform: true,
            build_tree: top.build_tree,
            base_uri: top.base_uri,
            rules,
            modes: modes.into_iter().map(|m| m.mode).collect(),
            default_mode: top.default_mode,
            mode_names,
            globals: filled(self.globals, "a global variable")?,
            functions: filled(self.functions, "a function")?,
            global_context: top.global_context,
            space: top.space,
            attribute_sets: filled(self.sets, "an attribute set")?,
            keys: self.keys,
            accumulators: self.accumulators,
            libraries: self.libraries,
            function_decls: self.function_decls,
        })
    }
}
