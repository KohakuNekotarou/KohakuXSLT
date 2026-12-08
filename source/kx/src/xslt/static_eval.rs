//! Static evaluation (XSLT 3.0 sections 3.13, 9.6, 9.7): the static variables and parameters, [xsl:]use-when, and
//! the shadow attributes, all evaluated as the modules are walked in stylesheet tree order (super::modules). A static
//! expression sees the static variables declared before its element in that order, the core functions and XSLT's
//! static ones, no focus; every static expression of one compilation is in one execution scope.

use std::collections::HashMap;

use super::XSLT_NAMESPACE;
use super::compile::{Compiler, expression_end, same_name, static_error};
use super::eval::retyped;
use crate::core::error::XPathError;
use crate::tree::NodeKind;
use crate::xdm::item::{Item, QNameValue, Sequence, atomize};
use crate::xpath::sequence_types::{coerce_argument, parse_resolved_sequence_type};
use crate::xpath::{StaticContext, compile_xpath};

/// A static variable or parameter (section 9.6): its value, known once its declaration is reached.
pub(super) struct StaticVar {
    pub(super) name: QNameValue,
    pub(super) value: Sequence,
    pub(super) param: bool,
    /// A parameter whose value was supplied (not its default).
    pub(super) supplied: bool,
    /// The stylesheet level it is declared in (its import precedence is known when the walk ends).
    pub(super) level: usize,
}

/// The shadow attributes' values, by module and element: (attribute name, value).
pub(super) type Shadows = Vec<HashMap<u32, Vec<(String, String)>>>;

/// The strings of the atomized value of items, as a value template joins them.
fn strings(items: &[Item]) -> Result<Vec<String>, XPathError> {
    let mut atoms = Sequence::new();
    for item in items {
        atomize(item, &mut atoms)?;
    }
    Ok(atoms.iter().map(|a| if let Item::Atomic(a) = a { a.canonical() } else { String::new() }).collect())
}

impl Compiler {
    /// Where static variable v stands in import precedence while the walk is at its present place: higher is the
    /// higher precedence (see level_precedence).
    fn precedence_now(&self, v: &StaticVar) -> (bool, usize) {
        match self.level_precedence[v.level] {
            Some(p) => (false, p as usize),
            None => (true, usize::MAX - v.level),
        }
    }

    /// The static context of a static expression at e (section 9.7): e's namespaces, default element namespace and
    /// base URI, the codepoint collation, the static functions; with the values of the static variables in scope (of
    /// each name the one of highest import precedence, section 9.6).
    fn static_context_at(&self, e: u32) -> Result<(StaticContext, Vec<Sequence>), XPathError> {
        let mut sc = self.static_context(e)?;
        sc.default_collation = StaticContext::default().default_collation;
        sc.functions = Some(self.static_functions.clone());
        let mut chosen: Vec<&StaticVar> = Vec::new();
        for v in self.statics.iter().rev() {
            match chosen.iter_mut().find(|w| same_name(&w.name, &v.name)) {
                Some(w) if self.precedence_now(v) > self.precedence_now(w) => *w = v,
                Some(_) => {}
                None => chosen.push(v),
            }
        }
        sc.variables = chosen.iter().map(|v| v.name.clone()).collect();
        Ok((sc, chosen.into_iter().map(|v| v.value.clone()).collect()))
    }

    /// The value of the static expression text written at e.
    pub(super) fn static_value(&mut self, e: u32, text: &str) -> Result<Sequence, XPathError> {
        let (sc, values) = self.static_context_at(e)?;
        let compiled = compile_xpath(text, &sc)?;
        let saved = std::mem::replace(&mut self.static_dc.variables, values.into_iter().map(Into::into).collect());
        let result = crate::xpath::evaluate(&compiled, &mut self.static_dc);
        self.static_dc.variables = saved;
        result
    }

    /// A value template of static expressions written at e (a shadow attribute's, section 3.13.2): its fixed parts
    /// and each expression's atomized value joined by spaces (XTSE0350, XTSE0370 as for an attribute value template).
    fn static_template(&mut self, e: u32, text: &str) -> Result<String, XPathError> {
        let chars: Vec<char> = text.chars().collect();
        let mut out = String::new();
        let mut i = 0;
        while i < chars.len() {
            match chars[i] {
                '{' if chars.get(i + 1) == Some(&'{') => {
                    out.push('{');
                    i += 2;
                }
                '{' => {
                    let end = expression_end(&chars, i + 1).ok_or_else(|| static_error("XTSE0350", format!("a {{ without its }} in \"{text}\"")))?;
                    let expression: String = chars[i + 1..end].iter().collect();
                    if !expression.trim().is_empty() {
                        let value = self.static_value(e, &expression)?;
                        out.push_str(&strings(&value)?.join(" "));
                    }
                    i = end + 1;
                }
                '}' if chars.get(i + 1) == Some(&'}') => {
                    out.push('}');
                    i += 2;
                }
                '}' => return Err(static_error("XTSE0370", format!("a }} that closes nothing in \"{text}\""))),
                c => {
                    out.push(c);
                    i += 1;
                }
            }
        }
        Ok(out)
    }

    /// Evaluates the shadow attributes of XSLT element e (section 3.13.2) whose names pass keep (given the name they
    /// shadow): each _N's value becomes N's, the attribute N set aside.
    pub(super) fn evaluate_shadows(&mut self, e: u32, keep: impl Fn(&str) -> bool) -> Result<(), XPathError> {
        let first = self.doc.first_attribute_of(e);
        let mut found = Vec::new();
        for a in first..first + self.doc.attribute_count_of(e) {
            let n = self.doc.attribute_name(a);
            let names = self.doc.names();
            if !names.uri(n.fp).is_empty() {
                continue;
            }
            if let Some(target) = names.local(n.fp).strip_prefix('_')
                && keep(target)
                && !self.shadows[self.module].get(&e).is_some_and(|s| s.iter().any(|(t, _)| t == target))
            {
                found.push((target.to_owned(), self.doc.attribute_value(a).to_owned()));
            }
        }
        for (target, text) in found {
            let value = self.static_template(e, &text)?;
            self.shadows[self.module].entry(e).or_default().push((target, value));
        }
        Ok(())
    }

    /// Whether [xsl:]use-when's expression at e is true (section 3.13.1).
    pub(super) fn use_when(&mut self, e: u32, text: &str) -> Result<bool, XPathError> {
        let value = self.static_value(e, text)?;
        crate::xdm::item::effective_boolean_value(&value)
    }

    /// A top-level xsl:variable or xsl:param with static="yes" (section 9.6), reached in stylesheet tree order: its
    /// value - for a parameter the one supplied (XTTE0590), else its default (XTDE0050 for a required one or one
    /// that is implicitly so) - converted to as and kept, in scope for the static expressions after it. A static
    /// variable needs select, neither has content (XTSE0010); visibility is private if anything (XTSE0020).
    pub(super) fn declare_static(&mut self, e: u32, level: usize) -> Result<(), XPathError> {
        let param = self.name(e).1 == "param";
        let name = self.required_name(e)?;
        let has_content = self.has_content(e);
        let select = self.owned(e, "select");
        if has_content && select.is_some() {
            return Err(static_error("XTSE0620", format!("the static {} {} has both a select attribute and content", if param { "parameter" } else { "variable" }, name.local)));
        }
        if has_content {
            return Err(static_error("XTSE0010", format!("the static {} {} has content", if param { "parameter" } else { "variable" }, name.local)));
        }
        if !param && select.is_none() {
            return Err(static_error("XTSE0010", format!("the static variable {} needs a select attribute", name.local)));
        }
        let required = param && self.yes_no(e, "required", false)?;
        if required && select.is_some() {
            return Err(static_error("XTSE0010", "a required parameter has no default value"));
        }
        if self.attribute(e, "visibility").is_some_and(|v| v.trim() != "private") {
            return Err(static_error("XTSE0020", format!("the static variable {} is private", name.local)));
        }
        let as_type = match self.owned(e, "as") {
            Some(text) => Some(parse_resolved_sequence_type(&text, &self.static_context(e)?)?),
            None => None,
        };
        let convert = |value: Sequence, code: &str| match &as_type {
            Some(t) => coerce_argument(value, t).map_err(|err| retyped(err, code)),
            None => Ok(value),
        };
        let missing = || XPathError::new("XTDE0050", format!("the static parameter {} is required and was not supplied", name.local));
        let supplied = if param { self.static_params.iter().find(|(n, _)| same_name(n, &name)).map(|(_, v)| v.clone()) } else { None };
        let value = match (supplied.clone(), select) {
            (Some(v), _) => convert(v, "XTTE0590")?,
            (None, _) if required => return Err(missing()),
            (None, Some(text)) => {
                let v = self.static_value(e, &text)?;
                convert(v, if param { "XTTE0600" } else { "XTTE0570" })?
            }
            (None, None) if as_type.is_some() => convert(Sequence::new(), "XTTE0600").map_err(|_| missing())?,
            (None, None) => vec![Item::Atomic(crate::xdm::item::Atomic::string(""))],
        };
        self.static_values.insert((self.module, e), value.clone());
        self.statics.push(StaticVar { name, value, param, supplied: supplied.is_some(), level });
        Ok(())
    }

    /// Of two static variables of one name at different import precedences, whether they are consistent (section
    /// 9.6): both variables or both parameters, and unless both are supplied parameters, values identical and without
    /// function items.
    pub(super) fn consistent(a: &StaticVar, b: &StaticVar) -> Result<bool, XPathError> {
        if a.param != b.param {
            return Ok(false);
        }
        if a.param && a.supplied && b.supplied {
            return Ok(true);
        }
        let functions = |v: &Sequence| v.iter().any(|i| matches!(i, Item::Function(_)));
        if functions(&a.value) || functions(&b.value) {
            return Ok(false);
        }
        crate::xdm::deep_equal::deep_equal(&a.value, &b.value, 0, &crate::collation::Collation::codepoint())
    }

    /// Whether XSLT element e is declared static (a top-level xsl:variable or xsl:param with static="yes").
    pub(super) fn is_static_declaration(&self, e: u32) -> Result<bool, XPathError> {
        if self.doc.kind_of(e) != NodeKind::Element || !matches!(self.name(e), (XSLT_NAMESPACE, "variable" | "param")) {
            return Ok(false);
        }
        self.yes_no(e, "static", false)
    }
}
