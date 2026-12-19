//! xsl:try and xsl:catch (XSLT 3.0 section 8.3), and xsl:assert (section 23.2). The body of an xsl:try writes to a
//! recording, which goes on to the instruction's output when the body succeeds and is dropped when it fails: a
//! failed body leaves no output (section 8.3.1). A caught error then puts the focus, the current template rule, the
//! mode, the tunnel parameters and the stacks of the transformation's state back as they were when the xsl:try
//! began, and the first xsl:catch whose NameTests match its code is evaluated with the error variables bound.

use super::XSLT_NAMESPACE;
use super::compile::{Compiler, Local, static_error};
use super::eval::{Ctx, Transformer};
use super::instructions::{Avt, Body, Content, Expr, Instr};
use super::iterate::Ending;
use super::out::Out;
use super::record::RecordingOut;
use crate::core::error::XPathError;
use crate::core::xmlchars;
use crate::tree::NodeKind;
use crate::xdm::item::{Atomic, Item, QNameValue, effective_boolean_value};
use crate::xpath::context::ERR_NAMESPACE;

/// The variables of an xsl:catch (section 8.3), in the order of their slots.
const ERROR_VARIABLES: [&str; 6] = ["code", "description", "value", "module", "line-number", "column-number"];

/// A NameTest of an xsl:catch's errors attribute: the namespace URI and the local name it asks for (None: any).
pub(crate) struct ErrorTest {
    uri: Option<String>,
    local: Option<String>,
}

pub(crate) struct Catch {
    tests: Vec<ErrorTest>,
    value: Ending,
}

/// An xsl:try instruction.
pub(crate) struct TryC {
    pub select: Option<Expr>,
    pub body: Body,
    pub catches: Vec<Catch>,
    /// The first of the slots of the error variables, which the catches share.
    pub slot: usize,
    /// The URI of the stylesheet module the xsl:try is in (err:module; None when it has none).
    pub module: Option<String>,
}

/// An xsl:assert instruction: its test, and the message's content and error code as xsl:message has them.
pub(crate) struct AssertC {
    pub test: Expr,
    pub value: Content,
    pub error_code: Option<Avt>,
    pub bindings: Vec<(String, String)>,
}

impl Catch {
    /// Whether one of the NameTests matches the error's code (in the standard error namespace when the error names
    /// none).
    fn catches(&self, e: &XPathError) -> bool {
        let uri = e.code_namespace.as_deref().unwrap_or(ERR_NAMESPACE);
        self.tests.iter().any(|t| t.uri.as_deref().is_none_or(|u| u == uri) && t.local.as_deref().is_none_or(|l| l == e.code))
    }
}

impl Compiler {
    /// xsl:try or xsl:assert (local): outside Compiler::instruction, whose stack frame each of its arms makes larger.
    pub(super) fn guarded_instruction(&mut self, e: u32, local: &str) -> Result<Instr, XPathError> {
        if local == "try" { self.try_instruction(e) } else { self.assert_instruction(e) }
    }

    fn xsl_element_named(&self, n: u32, local: &str) -> bool {
        self.doc.kind_of(n) == NodeKind::Element && self.name(n) == (XSLT_NAMESPACE, local)
    }

    /// xsl:try (section 8.3): select or a sequence constructor (XTSE3140 for both), then xsl:catch elements - one at
    /// least - with xsl:fallback anywhere (XTSE0010 for anything else after the first xsl:catch).
    fn try_instruction(&mut self, e: u32) -> Result<Instr, XPathError> {
        let select = self.optional_xpath(e, "select")?;
        self.yes_no(e, "rollback-output", true)?;
        let nodes = self.children(e);
        let Some(first) = nodes.iter().position(|&n| self.xsl_element_named(n, "catch")) else {
            return Err(static_error("XTSE0010", "xsl:try needs an xsl:catch"));
        };
        for &n in &nodes[first..] {
            let fits = match self.doc.kind_of(n) {
                NodeKind::Element => self.xsl_element_named(n, "catch") || self.xsl_element_named(n, "fallback"),
                NodeKind::Text => self.doc.text_of(n).chars().all(xmlchars::is_whitespace),
                _ => true,
            };
            if !fits {
                return Err(static_error("XTSE0010", "only xsl:catch and xsl:fallback come after the first xsl:catch of an xsl:try"));
            }
        }
        let body = self.body_of_nodes(e, &nodes[..first])?;
        if select.is_some() && !body.is_empty() {
            return Err(static_error("XTSE3140", "xsl:try has both a select attribute and a sequence constructor"));
        }
        let slot = self.frame_size;
        self.frame_size += ERROR_VARIABLES.len();
        let mut catches = Vec::new();
        for &n in &nodes[first..] {
            if self.xsl_element_named(n, "catch") {
                catches.push(self.catch(n, slot)?);
            }
        }
        let module = (!self.base_uri.is_empty()).then(|| self.base_uri.clone());
        Ok(Instr::Try(Box::new(TryC { select, body, catches, slot, module })))
    }

    /// An xsl:catch: its errors (* by default) and its value - select or the content (XTSE3150 for both) - with the
    /// error variables in scope.
    fn catch(&mut self, e: u32, slot: usize) -> Result<Catch, XPathError> {
        let tests = match self.owned(e, "errors") {
            Some(text) => self.error_tests(e, &text)?,
            None => vec![ErrorTest { uri: None, local: None }],
        };
        let mark = self.scope.len();
        for (i, local) in ERROR_VARIABLES.iter().enumerate() {
            let name = QNameValue { prefix: "err".to_owned(), uri: ERR_NAMESPACE.to_owned(), local: (*local).to_owned() };
            self.scope.push(Local { name, slot: slot + i, used: false });
        }
        let value = self.catch_value(e);
        self.scope.truncate(mark);
        Ok(Catch { tests, value: value? })
    }

    fn catch_value(&mut self, e: u32) -> Result<Ending, XPathError> {
        let select = self.optional_xpath(e, "select")?;
        let has_content = self.children(e).into_iter().any(|c| match self.doc.kind_of(c) {
            NodeKind::Element => true,
            NodeKind::Text => !self.doc.text_of(c).chars().all(xmlchars::is_whitespace),
            _ => false,
        });
        if select.is_some() && has_content {
            return Err(static_error("XTSE3150", "xsl:catch has both a select attribute and content"));
        }
        Ok(Ending { select, body: self.body(e)? })
    }

    /// The NameTests of an xsl:catch's errors attribute: XTSE0020 for a token that is none, XTSE0280 for a prefix
    /// not declared; an unprefixed name is in no namespace (an error code is no element name).
    fn error_tests(&self, e: u32, text: &str) -> Result<Vec<ErrorTest>, XPathError> {
        let bindings = self.bindings(e);
        let prefixed = |prefix: &str| match bindings.iter().find(|(p, _)| p == prefix) {
            Some((_, uri)) => Ok(uri.clone()),
            None => Err(static_error("XTSE0280", format!("the prefix {prefix} is not declared"))),
        };
        let mut tests = Vec::new();
        for token in text.split(xmlchars::is_whitespace).filter(|t| !t.is_empty()) {
            let braced = token.strip_prefix("Q{").and_then(|t| t.split_once('}'));
            let (uri, local) = match (token, braced, token.split_once(':')) {
                ("*", _, _) => (None, None),
                (_, Some((u, "*")), _) => (Some(u.to_owned()), None),
                (_, Some((u, l)), _) if xmlchars::is_ncname(l) => (Some(u.to_owned()), Some(l.to_owned())),
                (_, None, Some(("*", l))) if xmlchars::is_ncname(l) => (None, Some(l.to_owned())),
                (_, None, Some((p, "*"))) if xmlchars::is_ncname(p) => (Some(prefixed(p)?), None),
                (_, None, Some((p, l))) if xmlchars::is_ncname(p) && xmlchars::is_ncname(l) => (Some(prefixed(p)?), Some(l.to_owned())),
                (l, None, None) if xmlchars::is_ncname(l) => (Some(String::new()), Some(l.to_owned())),
                _ => return Err(static_error("XTSE0020", format!("\"{token}\" in errors is not a NameTest"))),
            };
            tests.push(ErrorTest { uri, local });
        }
        Ok(tests)
    }

    /// xsl:assert (section 23.2): test, and select, the content and error-code as xsl:message has them.
    fn assert_instruction(&mut self, e: u32) -> Result<Instr, XPathError> {
        let test = self.required_xpath(e, "test")?;
        let error_code = self.optional_avt(e, "error-code")?;
        let bindings = self.bindings(e);
        let value = Content { select: self.optional_xpath(e, "select")?, body: self.body(e)?, separator: None, spaced: false, first: false };
        Ok(Instr::Assert(Box::new(AssertC { test, value, error_code, bindings })))
    }
}

impl Transformer {
    /// xsl:try (section 8.3). Limits, what this processor does not have (the KX codes), and errors in evaluating a
    /// global variable or parameter (declared outside any xsl:try) are not caught.
    pub(super) fn try_instruction(&self, t: &TryC, ctx: &mut Ctx<'_>, out: &mut dyn Out) -> Result<(), XPathError> {
        let saved = (ctx.item.clone(), ctx.position, ctx.size, ctx.rule, ctx.mode, ctx.tunnel.clone(), ctx.breaking);
        let depths = ctx.state.depths();
        let error = match &t.select {
            Some(select) => match self.eval(select, ctx) {
                Ok(items) => return items.iter().try_for_each(|item| out.item(item)),
                Err(e) => e,
            },
            None => {
                let mut recorded = RecordingOut::building(out.keeps_marks(), &ctx.dc.meter());
                ctx.state.trying(true);
                let done = self.body(&t.body, ctx, &mut recorded);
                ctx.state.trying(false);
                match done {
                    Ok(()) => return recorded.replay(out),
                    Err(e) => e,
                }
            }
        };
        if error.code.starts_with("KX") || error.from_global {
            return Err(error);
        }
        let Some(catch) = t.catches.iter().find(|c| c.catches(&error)) else {
            return Err(error);
        };
        (ctx.item, ctx.position, ctx.size, ctx.rule, ctx.mode, ctx.tunnel, ctx.breaking) = saved;
        for uri in ctx.state.restore_depths(depths) {
            ctx.dc.allow_reading(&uri);
        }
        Self::bind_error(t, error, ctx);
        self.ending(&catch.value, ctx, out)
    }

    /// The error variables' values: the code (prefix err in the standard error namespace, none in another), the
    /// description (the message, unless fn:error was given none), the value; the module and the line number of the
    /// instruction the error came from when the error has that place (else the xsl:try's module and no line); no
    /// column number.
    fn bind_error(t: &TryC, e: XPathError, ctx: &mut Ctx<'_>) {
        let XPathError { code, code_namespace, message, detail, source, .. } = e;
        let uri = code_namespace.unwrap_or_else(|| ERR_NAMESPACE.to_owned());
        let prefix = if uri == ERR_NAMESPACE { "err" } else { "" };
        let (value, described) = match detail {
            Some(d) => (d.value().to_vec(), d.described()),
            None => (Vec::new(), true),
        };
        let description = if described { vec![Item::Atomic(Atomic::string(message))] } else { Vec::new() };
        let (module, line) = match source {
            Some(s) if !s.module.is_empty() => (vec![Item::Atomic(Atomic::string(s.module.to_string()))], vec![Item::Atomic(Atomic::integer(crate::core::integer::Integer::from(i64::from(s.line))))]),
            Some(s) => (Vec::new(), vec![Item::Atomic(Atomic::integer(crate::core::integer::Integer::from(i64::from(s.line))))]),
            None => (t.module.iter().map(|m| Item::Atomic(Atomic::string(m.clone()))).collect(), Vec::new()),
        };
        let code = vec![Item::Atomic(Atomic::qname(QNameValue { prefix: prefix.to_owned(), uri, local: code }))];
        for (i, v) in [code, description, value, module, line, Vec::new()].into_iter().enumerate() {
            ctx.frame[t.slot + i] = v;
        }
    }

    /// xsl:assert (section 23.2): nothing when assertions are disabled or test is true; else - test false, or an
    /// error in it - what xsl:message does with terminate="yes", XTMM9001 by default.
    pub(super) fn assert(&self, a: &AssertC, ctx: &mut Ctx<'_>) -> Result<(), XPathError> {
        if !self.assertions {
            return Ok(());
        }
        match self.eval(&a.test, ctx).and_then(|v| effective_boolean_value(&v)) {
            Ok(true) => return Ok(()),
            Err(e) if e.code.starts_with("KX") => return Err(e),
            _ => {}
        }
        let content = self.message_content(&a.value, ctx)?;
        self.send_message(content, true, &a.error_code, &a.bindings, "XTMM9001", ctx)
    }
}
