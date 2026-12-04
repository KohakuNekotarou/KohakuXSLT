//! xsl:iterate (XSLT 3.0 section 7.2): the items of a sequence in turn, in a loop - not a recursion - with parameters
//! that xsl:next-iteration sets for the next item, until the items run out (xsl:on-completion) or an xsl:break ends
//! it. xsl:break and xsl:next-iteration stand in a tail position of the body, so nothing of the iteration follows them:
//! xsl:next-iteration writes the parameters' slots, and xsl:break writes its value and tells the loop to stop.

use super::XSLT_NAMESPACE;
use super::compile::{Compiler, same_name, static_error};
use super::eval::{Ctx, Transformer, retyped};
use super::instructions::{Body, Expr, Instr, Param, Value};
use super::out::Out;
use crate::core::error::XPathError;
use crate::core::xmlchars;
use crate::tree::{Document, NodeKind};
use crate::xdm::item::QNameValue;
use crate::xpath::sequence_types::{SeqTypeC, coerce_argument};

/// The value of xsl:break or xsl:on-completion: select's, or the content's (none: the empty sequence).
pub(crate) struct Ending {
    pub select: Option<Expr>,
    pub body: Body,
}

/// An xsl:iterate instruction.
pub(crate) struct IterateC {
    pub select: Expr,
    pub params: Vec<Param>,
    pub on_completion: Option<Ending>,
    pub body: Body,
}

/// A parameter xsl:next-iteration sets: the parameter's slot and declared type, and the value given.
pub(crate) struct NextParam {
    pub slot: usize,
    pub as_type: Option<SeqTypeC>,
    pub value: Value,
}

/// A parameter of the xsl:iterate being compiled, as its xsl:next-iteration finds it: name, slot, declared type.
pub(super) type IterationParam = (QNameValue, usize, Option<SeqTypeC>);

impl Compiler {
    /// xsl:iterate (section 7.2): select, then xsl:param* (never mandatory: XTSE3520; required and tunnel only no:
    /// XTSE0020), xsl:on-completion? and the body (XTSE0010 for another order). The parameters are in scope for the
    /// ones after them, xsl:on-completion and the body; the body's variables are not in scope in xsl:on-completion.
    fn iterate(&mut self, e: u32) -> Result<Instr, XPathError> {
        let select = self.required_xpath(e, "select")?;
        let mark = self.scope.len();
        let result = self.iterate_content(e, select);
        self.scope.truncate(mark);
        result
    }

    fn iterate_content(&mut self, e: u32, select: Expr) -> Result<Instr, XPathError> {
        let nodes = self.children(e);
        let mut params: Vec<Param> = Vec::new();
        let mut on_completion = None;
        let mut rest = nodes.len();
        for (i, &n) in nodes.iter().enumerate() {
            match self.doc.kind_of(n) {
                NodeKind::Element if self.name(n) == (XSLT_NAMESPACE, "param") => {
                    if on_completion.is_some() {
                        return Err(static_error("XTSE0010", "xsl:iterate's xsl:param elements come before its xsl:on-completion"));
                    }
                    if self.yes_no(n, "required", false)? || self.yes_no(n, "tunnel", false)? {
                        return Err(static_error("XTSE0020", "a parameter of xsl:iterate is neither required nor a tunnel parameter"));
                    }
                    let p = self.param(n, &params)?;
                    if p.value.select.is_none() && p.value.body.is_empty() && p.value.as_type.as_ref().is_some_and(|t| coerce_argument(Vec::new(), t).is_err()) {
                        return Err(static_error("XTSE3520", format!("the parameter {} of xsl:iterate has no default value its type allows", p.name.local)));
                    }
                    params.push(p);
                }
                NodeKind::Element if self.name(n) == (XSLT_NAMESPACE, "on-completion") => {
                    if on_completion.is_some() {
                        return Err(static_error("XTSE0010", "xsl:iterate has one xsl:on-completion at most"));
                    }
                    on_completion = Some(self.ending(n)?);
                }
                NodeKind::Element => {
                    rest = i;
                    break;
                }
                NodeKind::Text if !self.doc.text_of(n).chars().all(xmlchars::is_whitespace) => {
                    rest = i;
                    break;
                }
                _ => {}
            }
        }
        self.iterations.push(params.iter().map(|p| (p.name.clone(), p.slot, p.value.as_type.clone())).collect());
        let body = self.body_of_nodes(e, &nodes[rest..]);
        self.iterations.pop();
        Ok(Instr::Iterate(Box::new(IterateC { select, params, on_completion, body: body? })))
    }

    /// The value of xsl:break or xsl:on-completion: select or the content, not both (XTSE3125).
    fn ending(&mut self, e: u32) -> Result<Ending, XPathError> {
        let select = self.optional_xpath(e, "select")?;
        let has_children = self.children(e).into_iter().any(|c| match self.doc.kind_of(c) {
            NodeKind::Element => true,
            NodeKind::Text => !self.doc.text_of(c).chars().all(xmlchars::is_whitespace),
            _ => false,
        });
        if select.is_some() && has_children {
            return Err(static_error("XTSE3125", format!("xsl:{} has a select attribute and content", self.name(e).1)));
        }
        Ok(Ending { select, body: self.body(e)? })
    }

    /// xsl:analyze-string, xsl:iterate, xsl:next-iteration or xsl:break (local): outside Compiler::instruction,
    /// whose stack frame each of its arms makes larger, on a recursion as deep as the stylesheet's nesting.
    pub(super) fn loop_instruction(&mut self, e: u32, local: &str) -> Result<Instr, XPathError> {
        match local {
            "analyze-string" => self.analyze_string(e),
            "iterate" => self.iterate(e),
            "next-iteration" => self.next_iteration(e),
            _ => self.break_instruction(e),
        }
    }

    /// xsl:break (section 7.2).
    fn break_instruction(&mut self, e: u32) -> Result<Instr, XPathError> {
        self.in_tail_position(e)?;
        Ok(Instr::Break(Box::new(self.ending(e)?)))
    }

    /// xsl:next-iteration (section 7.2): its xsl:with-param elements name parameters of the innermost xsl:iterate
    /// (XTSE3130), and are no tunnel parameters (XTSE0020).
    fn next_iteration(&mut self, e: u32) -> Result<Instr, XPathError> {
        self.in_tail_position(e)?;
        let given = self.with_params(e)?;
        let Some(declared) = self.iterations.last() else {
            return Err(static_error("XTSE3120", "xsl:next-iteration is not within an xsl:iterate"));
        };
        let mut params = Vec::with_capacity(given.len());
        for p in given {
            if p.tunnel {
                return Err(static_error("XTSE0020", "an xsl:with-param of xsl:next-iteration is not a tunnel parameter"));
            }
            let Some((_, slot, as_type)) = declared.iter().find(|(name, _, _)| same_name(name, &p.name)) else {
                return Err(static_error("XTSE3130", format!("the xsl:iterate has no parameter named {}", p.name.local)));
            };
            params.push(NextParam { slot: *slot, as_type: as_type.clone(), value: p.value });
        }
        Ok(Instr::NextIteration(params))
    }

    /// XTSE3120 unless e is in a tail position of an xsl:iterate's body (section 7.2): last in it but for
    /// xsl:fallback, or so in an xsl:if, a branch of an xsl:choose, the body of an xsl:try (before its xsl:catch) or
    /// an xsl:catch that is itself in a tail position. Outside any xsl:iterate e is out of place: XTSE0010.
    fn in_tail_position(&self, e: u32) -> Result<(), XPathError> {
        let mut n = e;
        loop {
            let p = self.doc.parent_of(n);
            if p == Document::NONE || self.doc.kind_of(p) != NodeKind::Element {
                break;
            }
            let (uri, local) = self.name(p);
            if uri != XSLT_NAMESPACE {
                break;
            }
            let following: &[&str] = match local {
                "iterate" | "if" | "when" | "otherwise" | "catch" => &["fallback"],
                "try" => &["fallback", "catch"],
                "choose" if matches!(self.name(n), (XSLT_NAMESPACE, "when" | "otherwise")) => {
                    n = p;
                    continue;
                }
                _ => break,
            };
            if !self.last_but(n, p, following) {
                break;
            }
            if local == "iterate" {
                return Ok(());
            }
            n = p;
        }
        let mut a = self.doc.parent_of(e);
        while a != Document::NONE {
            if self.doc.kind_of(a) == NodeKind::Element && self.name(a) == (XSLT_NAMESPACE, "iterate") {
                return Err(static_error("XTSE3120", format!("xsl:{} is not in a tail position of an xsl:iterate's body", self.name(e).1)));
            }
            a = self.doc.parent_of(a);
        }
        Err(static_error("XTSE0010", format!("xsl:{} is not within an xsl:iterate", self.name(e).1)))
    }

    /// Whether only whitespace text, comments, processing instructions and the XSLT elements named in following come
    /// after n among p's children.
    fn last_but(&self, n: u32, p: u32, following: &[&str]) -> bool {
        let children = self.children(p);
        let Some(i) = children.iter().position(|&c| c == n) else {
            return false;
        };
        children[i + 1..].iter().all(|&c| match self.doc.kind_of(c) {
            NodeKind::Element => matches!(self.name(c), (XSLT_NAMESPACE, local) if following.contains(&local)),
            NodeKind::Text => self.doc.text_of(c).chars().all(xmlchars::is_whitespace),
            _ => true,
        })
    }
}

impl Transformer {
    /// xsl:iterate (section 7.2): the parameters' default values in the focus of the instruction, then the body for
    /// each item in turn - stopped by xsl:break - then xsl:on-completion, without a focus, if no xsl:break came. There
    /// is no current template rule inside (section 6.8).
    pub(super) fn iterate(&self, it: &IterateC, ctx: &mut Ctx<'_>, out: &mut dyn Out) -> Result<(), XPathError> {
        let items = self.eval(&it.select, ctx)?;
        for p in &it.params {
            let v = self.value(&p.value, ctx, "XTTE0600")?;
            ctx.frame[p.slot] = v;
        }
        let size = items.len();
        let saved = (ctx.item.take(), ctx.position, ctx.size, ctx.rule.take(), std::mem::replace(&mut ctx.breaking, false));
        let mut result = Ok(());
        for (i, item) in items.into_iter().enumerate() {
            ctx.item = Some(item);
            ctx.position = i + 1;
            ctx.size = size;
            result = ctx.dc.tick().and_then(|()| self.body(&it.body, ctx, out));
            if result.is_err() || ctx.breaking {
                break;
            }
        }
        (ctx.item, ctx.position, ctx.size) = (None, 0, 0);
        if result.is_ok()
            && !ctx.breaking
            && let Some(ending) = &it.on_completion
        {
            result = self.ending(ending, ctx, out);
        }
        (ctx.item, ctx.position, ctx.size, ctx.rule, ctx.breaking) = saved;
        result
    }

    /// xsl:break's or xsl:on-completion's value, written out.
    pub(super) fn ending(&self, ending: &Ending, ctx: &mut Ctx<'_>, out: &mut dyn Out) -> Result<(), XPathError> {
        match &ending.select {
            Some(select) => {
                for item in self.eval(select, ctx)? {
                    out.item(&item)?;
                }
                Ok(())
            }
            None => self.body(&ending.body, ctx, out),
        }
    }

    /// xsl:next-iteration (section 7.2): the values given, all computed before any is set, converted to the types
    /// the parameters declare (XTTE0590).
    pub(super) fn next_iteration(&self, params: &[NextParam], ctx: &mut Ctx<'_>) -> Result<(), XPathError> {
        let mut values = Vec::with_capacity(params.len());
        for p in params {
            let v = self.value(&p.value, ctx, "XTTE0570")?;
            values.push(match &p.as_type {
                Some(t) => coerce_argument(v, t).map_err(|e| retyped(e, "XTTE0590"))?,
                None => v,
            });
        }
        for (p, v) in params.iter().zip(values) {
            ctx.frame[p.slot] = v;
        }
        Ok(())
    }
}
