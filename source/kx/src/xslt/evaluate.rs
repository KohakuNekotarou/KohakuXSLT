//! xsl:evaluate (XSLT 3.0 section 10.4): an XPath expression that is made as a string when the stylesheet runs,
//! compiled in a static context the instruction's place gives it and evaluated with the parameters and the context
//! item the instruction passes.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use super::compile::{Compiler, static_error};
use super::eval::{Ctx, Transformer};
use super::instructions::{Avt, AvtPart, Body, Expr, Instr, WithParam};
use super::out::Out;
use super::packages::{Kind, Visibility};
use crate::core::error::XPathError;
use crate::core::xmlchars;
use crate::tree::{NodeKind, NodeRef, in_scope_bindings};
use crate::xdm::item::{Item, QNameValue, Sequence};
use crate::xdm::types::XS_NAMESPACE;
use crate::xpath::context::{ARRAY_NAMESPACE, FN_NAMESPACE, MAP_NAMESPACE, MATH_NAMESPACE, StaticContext};
use crate::xpath::functions::FunctionLibrary;
use crate::xpath::sequence_types::{SeqTypeC, coerce_argument, parse_resolved_sequence_type};
use crate::xpath::compiler::CompiledXPath;
use crate::xpath::{Focus, compile_xpath, evaluate_with_focus};

/// The functions XSLT adds to the standard function namespace that a target expression cannot call (section 10.4.1):
/// those of appendix G.2 that F&O 3.1 does not define as well.
const XSLT_ONLY: &[&str] = &[
    "accumulator-after", "accumulator-before", "available-system-properties", "copy-of", "current", "current-group", "current-grouping-key",
    "current-merge-group", "current-merge-key", "current-output-uri", "document", "element-available", "function-available", "key", "regex-group",
    "snapshot", "stream-available", "system-property", "type-available", "unparsed-entity-public-id", "unparsed-entity-uri",
];

/// How many compiled target expressions one xsl:evaluate instruction remembers (section 10.4.3's note): past it all
/// are forgotten, so that a stylesheet evaluating expression after expression does not grow.
pub(super) const EVALUATE_CACHE: usize = 256;

/// The longest target expression (in bytes) that is remembered: a longer one is compiled each time.
pub(super) const REMEMBERED_TEXT: usize = 4096;

/// What a compiled target expression depends on, besides its instruction.
#[derive(PartialEq, Eq, Hash)]
pub(super) struct Key {
    pub(super) text: String,
    /// The parameters' names (namespace URI, local name), in the order of their values.
    pub(super) variables: Vec<(String, String)>,
    /// base-uri's value.
    pub(super) base_uri: Option<String>,
    /// The namespaces of the namespace-context node: prefix ("": the default namespace) and URI.
    pub(super) namespaces: Option<Vec<(String, String)>>,
}

/// The compiled target expressions an instruction remembers.
#[derive(Default)]
pub(super) struct Remembered(Mutex<HashMap<Key, Arc<CompiledXPath>>>);

impl Remembered {
    fn lock(&self) -> MutexGuard<'_, HashMap<Key, Arc<CompiledXPath>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The expression of key: the one remembered, else what compile makes of it (remembered when it compiles).
    pub(super) fn get(&self, key: Key, compile: impl FnOnce(&Key) -> Result<Arc<CompiledXPath>, XPathError>) -> Result<Arc<CompiledXPath>, XPathError> {
        if let Some(found) = self.lock().get(&key) {
            return Ok(found.clone());
        }
        let compiled = compile(&key)?;
        if key.text.len() <= REMEMBERED_TEXT {
            let mut remembered = self.lock();
            if remembered.len() >= EVALUATE_CACHE {
                remembered.clear();
            }
            remembered.insert(key, compiled.clone());
        }
        Ok(compiled)
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.lock().len()
    }
}

/// A compiled xsl:evaluate.
pub(crate) struct EvaluateC {
    /// xpath: the expression whose value is the target expression.
    xpath: Expr,
    /// as: the type the result is converted to.
    required: Option<SeqTypeC>,
    base_uri: Option<Avt>,
    with_params: Option<Expr>,
    context_item: Option<Expr>,
    namespace_context: Option<Expr>,
    /// schema-aware, when it is not fixed text (checked when the stylesheet is compiled then).
    schema_aware: Option<Avt>,
    params: Vec<WithParam>,
    /// The static context the instruction's place gives the target expression: its namespaces, the default namespace
    /// for elements and types, its base URI, the default collation, the decimal formats. The variables and the
    /// functions are given when the instruction is evaluated.
    statics: StaticContext,
    /// The functions a target expression of this package can call: set when the package's components have their
    /// visibilities.
    library: Arc<OnceLock<Arc<FunctionLibrary>>>,
    remembered: Remembered,
}

impl EvaluateC {
    /// The target expression of key compiled: in the instruction's static context, with the namespaces, the base URI
    /// and the variables of key. Section 10.4: a static error of it is XTDE3160 (a limit's error is the limit's).
    fn compile(&self, key: &Key) -> Result<Arc<CompiledXPath>, XPathError> {
        let mut sc = self.statics.clone();
        if let Some(bindings) = &key.namespaces {
            sc.namespaces.clear();
            sc.default_element_namespace.clear();
            for (prefix, uri) in bindings {
                if prefix.is_empty() {
                    sc.default_element_namespace.clone_from(uri);
                } else {
                    sc.namespaces.insert(prefix.clone(), uri.clone());
                }
            }
        }
        if let Some(base_uri) = &key.base_uri {
            sc.base_uri.clone_from(base_uri);
        }
        sc.functions = self.library.get().cloned();
        sc.variables = key.variables.iter().map(|(uri, local)| QNameValue { prefix: String::new(), uri: uri.clone(), local: local.clone() }).collect();
        compile_xpath(&key.text, &sc).map_err(|e| if e.code.starts_with("KXLM") { e } else { XPathError::new("XTDE3160", format!("the target expression of xsl:evaluate is not valid: {} {}", e.code, e.message)) })
    }
}

impl Compiler {
    /// Disables the dynamic evaluation feature statically (section 10.4.4), before anything is compiled.
    pub(super) fn disable_evaluate(&mut self) {
        self.dynamic_evaluation = false;
        self.library = super::functions::without_evaluate(&self.library);
        self.static_functions = super::functions::without_evaluate(&self.static_functions);
    }

    /// An xsl:evaluate instruction at e.
    pub(super) fn evaluate(&mut self, e: u32) -> Result<Instr, XPathError> {
        if !self.dynamic_evaluation {
            // Section 10.4.4: fallback processing, or an error when (and only when) the instruction is evaluated.
            return Ok(match self.fallbacks(e)? {
                Some(body) => Instr::Block(body),
                None => Instr::Fail { code: "XTDE3175", message: "xsl:evaluate is disabled".to_owned() },
            });
        }
        let Some(xpath) = self.owned(e, "xpath") else {
            return Err(static_error("XTSE0010", "xsl:evaluate needs an xpath attribute"));
        };
        let xpath = self.xpath(e, &xpath)?;
        let mut statics = self.static_context(e)?;
        statics.functions = None;
        let required = match self.owned(e, "as") {
            Some(text) => Some(parse_resolved_sequence_type(&text, &self.static_context(e)?)?),
            None => None,
        };
        let base_uri = match self.owned(e, "base-uri") {
            Some(text) => Some(self.avt(e, &text)?),
            None => None,
        };
        let schema_aware = match self.owned(e, "schema-aware") {
            Some(text) => match self.avt(e, &text)? {
                Avt(parts) if parts.iter().all(|p| matches!(p, AvtPart::Text(_))) => {
                    boolean(&text).ok_or_else(|| static_error("XTSE0020", format!("schema-aware=\"{text}\" is not a boolean")))?;
                    None
                }
                avt => Some(avt),
            },
            None => None,
        };
        let with_params = self.optional_xpath(e, "with-params")?;
        let context_item = self.optional_xpath(e, "context-item")?;
        let namespace_context = self.optional_xpath(e, "namespace-context")?;
        let params = self.with_params(e)?;
        if params.iter().any(|p| p.tunnel) {
            return Err(static_error("XTSE0020", "a parameter of xsl:evaluate is not a tunnel parameter"));
        }
        let _: Option<Body> = self.fallbacks(e)?;
        let library = self.evaluate_library.clone();
        Ok(Instr::Evaluate(Box::new(EvaluateC { xpath, required, base_uri, with_params, context_item, namespace_context, schema_aware, params, statics, library, remembered: Remembered::default() })))
    }

    /// Gives the package's xsl:evaluate instructions their functions (section 10.4.1), once its components have their
    /// visibilities: those of F&O in the standard namespaces and the constructor functions, and the stylesheet
    /// functions of the package that are not private or hidden.
    pub(super) fn set_evaluate_library(&mut self) {
        let visible: HashSet<(&str, &str, usize)> = self
            .components
            .iter()
            .filter(|c| c.kind == Kind::Function && !matches!(c.visibility, Visibility::Private | Visibility::Hidden))
            .map(|c| (c.name.uri.as_str(), c.name.local.as_str(), c.arity))
            .collect();
        let mut library = (*self.library).clone();
        library.retain(|uri, local, arity| match uri {
            FN_NAMESPACE => !XSLT_ONLY.contains(&local),
            MATH_NAMESPACE | MAP_NAMESPACE | ARRAY_NAMESPACE | XS_NAMESPACE => true,
            _ => visible.contains(&(uri, local, arity)),
        });
        // Set once for a package: a second call (there is none) would leave the first library.
        let _ = self.evaluate_library.set(Arc::new(library));
    }
}

/// A boolean attribute's value.
fn boolean(text: &str) -> Option<bool> {
    match text.trim_matches(xmlchars::is_whitespace) {
        "yes" | "true" | "1" => Some(true),
        "no" | "false" | "0" => Some(false),
        _ => None,
    }
}

/// xs:string, the type the xpath attribute's value is converted to.
fn string_type() -> &'static SeqTypeC {
    static TYPE: OnceLock<SeqTypeC> = OnceLock::new();
    TYPE.get_or_init(|| parse_resolved_sequence_type("xs:string", &StaticContext::default()).unwrap_or_default())
}

/// The element whose in-scope namespaces a namespace-context node gives: the node, or the element it is in.
fn namespace_element(node: &NodeRef) -> Option<NodeRef> {
    match node.kind() {
        NodeKind::Element => Some(node.clone()),
        _ => node.parent().filter(|p| p.kind() == NodeKind::Element),
    }
}

impl Transformer {
    /// Evaluates an xsl:evaluate instruction: its result goes to out.
    pub(super) fn evaluate_instruction(&self, c: &EvaluateC, ctx: &mut Ctx<'_>, out: &mut dyn Out) -> Result<(), XPathError> {
        let target = coerce_argument(self.eval(&c.xpath, ctx)?, string_type())?;
        let text = match target.as_slice() {
            [Item::Atomic(a)] => a.canonical(),
            _ => return Err(XPathError::new("XPTY0004", "the xpath attribute of xsl:evaluate does not give one string")),
        };
        if let Some(avt) = &c.schema_aware {
            let value = self.avt(avt, ctx)?;
            boolean(&value).ok_or_else(|| XPathError::new("XTDE0030", format!("schema-aware=\"{value}\" is not a boolean")))?;
        }
        // The parameters: the xsl:with-param children, then the map of with-params, whose values win.
        let mut params: Vec<(QNameValue, Sequence)> = Vec::with_capacity(c.params.len());
        for p in &c.params {
            params.push((p.name.clone(), self.value(&p.value, ctx, "XTTE0590")?));
        }
        if let Some(with_params) = &c.with_params {
            let value = self.eval(with_params, ctx)?;
            let [Item::Map(map)] = value.as_slice() else {
                return Err(XPathError::new("XTTE3165", "with-params of xsl:evaluate does not give one map"));
            };
            for (key, value) in map.entries() {
                let Some(name) = key.as_qname() else {
                    return Err(XPathError::new("XTTE3165", format!("a key of the map with-params of xsl:evaluate gives is no xs:QName: {}", key.canonical())));
                };
                match params.iter_mut().find(|(n, _)| n.uri == name.uri && n.local == name.local) {
                    Some(param) => param.1 = value.clone(),
                    None => params.push((name.clone(), value.clone())),
                }
            }
        }
        let context = match &c.context_item {
            Some(context_item) => {
                let mut value = self.eval(context_item, ctx)?;
                if value.len() > 1 {
                    return Err(XPathError::new("XTTE3210", format!("context-item of xsl:evaluate gives {} items", value.len())));
                }
                value.pop()
            }
            None => None,
        };
        let namespaces = match &c.namespace_context {
            Some(namespace_context) => {
                let value = self.eval(namespace_context, ctx)?;
                let [Item::Node(node)] = value.as_slice() else {
                    return Err(XPathError::new("XTTE3170", "namespace-context of xsl:evaluate does not give one node"));
                };
                let mut bindings = Vec::new();
                if let Some(element) = namespace_element(node) {
                    let names = element.doc.names();
                    for binding in in_scope_bindings(&element.doc, element.index) {
                        bindings.push((names.prefix(binding.prefix).to_owned(), names.uri_text(binding.uri).to_owned()));
                    }
                }
                Some(bindings)
            }
            None => None,
        };
        let base_uri = match &c.base_uri {
            Some(base_uri) => Some(self.avt(base_uri, ctx)?),
            None => None,
        };
        let key = Key { text, variables: params.iter().map(|(name, _)| (name.uri.clone(), name.local.clone())).collect(), base_uri, namespaces };
        let compiled = c.remembered.get(key, |key| c.compile(key))?;
        let values: Vec<Sequence> = params.into_iter().map(|(_, value)| value).collect();
        let saved = std::mem::replace(&mut ctx.dc.variables, values);
        let focus = match &context {
            Some(item) => Focus::of(item, 1, 1),
            None => Focus::ABSENT,
        };
        let result = evaluate_with_focus(&compiled, ctx.dc, focus);
        ctx.dc.variables = saved;
        let mut result = result?;
        if let Some(required) = &c.required {
            result = coerce_argument(result, required)?;
        }
        for item in &result {
            out.item(item)?;
        }
        Ok(())
    }
}
