//! Template rules and named templates at run time (XSLT 3.0 sections 6, 10.1): the call of a template (its frame,
//! its parameters, its context item), xsl:apply-templates choosing a rule in a mode, and the built-in rules.

use std::sync::Arc;

use super::eval::{Ctx, Params, Transformer, retyped, same_name};
use super::instructions::{ContextUse, Expr, Rule, Template, WithParam};
use super::out::{Out, SequenceOut};
use crate::core::error::XPathError;
use crate::tree::{NodeKind, NodeRef};
use crate::xdm::item::{Item, QNameValue, Sequence};
use crate::xpath::sequence_types::{coerce_argument, matches_sequence};

/// The rules of a mode apply_one looks at: those from a place in the mode's order on (xsl:apply-templates from 0,
/// xsl:next-match after the current one), or those of an import precedence in a range (xsl:apply-imports).
pub(super) enum Candidates {
    From(usize),
    Imported(std::ops::Range<u32>),
}

impl Transformer {
    /// Calls template (sections 6.4, 10.1): a frame of its own, its parameters from normal (by name) and the tunnel
    /// parameters, then its body (its result converted to as, XTTE0505). KXLM0004 past the limit of nested calls.
    pub(super) fn invoke(&self, template: &Template, normal: &[(QNameValue, Sequence)], tunnel: Arc<Params>, ctx: &mut Ctx<'_>, out: &mut dyn Out) -> Result<(), XPathError> {
        match (&ctx.item, template.context_use, &template.context_as) {
            (None, ContextUse::Required, _) => return Err(XPathError::new("XTTE3090", "the template requires a context item, and there is none")),
            (Some(item), ContextUse::Required | ContextUse::Optional, Some(t)) if !matches_sequence(std::slice::from_ref(item), t) => {
                return Err(XPathError::new("XTTE0590", "the context item is not of the type the template's xsl:context-item requires"));
            }
            _ => {}
        }
        if template.context_use == ContextUse::Absent {
            // The parameters and the body see no focus, and no current template rule (section 6.8).
            let saved = (ctx.item.take(), ctx.position, ctx.size, ctx.rule.take());
            let result = self.invoke_focused(template, normal, tunnel, ctx, out);
            (ctx.item, ctx.position, ctx.size, ctx.rule) = saved;
            return result;
        }
        self.invoke_focused(template, normal, tunnel, ctx, out)
    }

    pub(super) fn invoke_focused(&self, template: &Template, normal: &[(QNameValue, Sequence)], tunnel: Arc<Params>, ctx: &mut Ctx<'_>, out: &mut dyn Out) -> Result<(), XPathError> {
        ctx.dc.enter_call()?;
        let frame = std::mem::replace(&mut ctx.frame, vec![Sequence::new(); template.frame_size]);
        let tunnel = std::mem::replace(&mut ctx.tunnel, tunnel);
        let result = ctx.dc.tick().and_then(|()| self.invoke_in_frame(template, normal, ctx, out));
        ctx.frame = frame;
        ctx.tunnel = tunnel;
        ctx.dc.leave_call();
        result
    }

    pub(super) fn invoke_in_frame(&self, template: &Template, normal: &[(QNameValue, Sequence)], ctx: &mut Ctx<'_>, out: &mut dyn Out) -> Result<(), XPathError> {
        for p in &template.params {
            let given = if p.tunnel { ctx.tunnel.iter().find(|(n, _)| same_name(n, &p.name)) } else { normal.iter().find(|(n, _)| same_name(n, &p.name)) };
            let missing = || XPathError::new("XTDE0700", format!("the template parameter {} is required and was not supplied", p.name.local));
            let v = match (given, &p.value.as_type) {
                (Some((_, v)), Some(t)) => coerce_argument(v.clone(), t).map_err(|e| retyped(e, "XTTE0590"))?,
                (Some((_, v)), None) => v.clone(),
                (None, _) if p.required => return Err(missing()),
                // No default and an as that does not allow the empty sequence: the parameter is implicitly required.
                (None, Some(t)) if p.value.select.is_none() && p.value.body.is_empty() => coerce_argument(Vec::new(), t).map_err(|_| missing())?,
                (None, _) => self.value(&p.value, ctx, "XTTE0600")?,
            };
            ctx.frame[p.slot] = v;
        }
        match &template.as_type {
            None => self.body(&template.body, ctx, out),
            Some(t) => {
                let mut items = SequenceOut::default();
                self.body(&template.body, ctx, &mut items)?;
                for item in &coerce_argument(items.items, t).map_err(|e| retyped(e, "XTTE0505"))? {
                    out.item(item)?;
                }
                Ok(())
            }
        }
    }

    /// The parameters of a call, evaluated in the caller's context: the ones passed by name, and the tunnel
    /// parameters - those in effect with the call's own put in.
    pub(super) fn passed(&self, params: &[WithParam], ctx: &mut Ctx<'_>) -> Result<(Params, Arc<Params>), XPathError> {
        let mut normal = Vec::new();
        let mut tunnel: Option<Params> = None;
        for p in params {
            let v = self.value(&p.value, ctx, "XTTE0570")?;
            if p.tunnel {
                let t = tunnel.get_or_insert_with(|| (*ctx.tunnel).clone());
                t.retain(|(n, _)| !same_name(n, &p.name));
                t.push((p.name.clone(), v));
            } else {
                normal.push((p.name.clone(), v));
            }
        }
        let tunnel = tunnel.map_or_else(|| ctx.tunnel.clone(), Arc::new);
        Ok((normal, tunnel))
    }

    /// xsl:apply-templates (section 6.3): each item, the context item in turn, processed in mode.
    pub(super) fn apply(&self, items: Sequence, mode: usize, normal: &[(QNameValue, Sequence)], tunnel: &Arc<Params>, ctx: &mut Ctx<'_>, out: &mut dyn Out) -> Result<(), XPathError> {
        let size = items.len();
        let saved = (ctx.item.take(), ctx.position, ctx.size);
        let mut result = Ok(());
        for (i, item) in items.into_iter().enumerate() {
            ctx.item = Some(item);
            ctx.position = i + 1;
            ctx.size = size;
            result = self.apply_one(mode, Candidates::From(0), normal, tunnel, ctx, out);
            if result.is_err() {
                break;
            }
        }
        (ctx.item, ctx.position, ctx.size) = saved;
        result
    }

    /// The context item processed in mode by the first of the candidates that matches it (it becomes the current
    /// template rule), else by the built-in rule.
    pub(super) fn apply_one(&self, mode: usize, candidates: Candidates, normal: &[(QNameValue, Sequence)], tunnel: &Arc<Params>, ctx: &mut Ctx<'_>, out: &mut dyn Out) -> Result<(), XPathError> {
        let s = &self.stylesheet;
        let Some(item) = ctx.item.clone() else {
            return Err(XPathError::new("XTDE0560", "there is no context item to match"));
        };
        let (from, imported) = match candidates {
            Candidates::From(place) => (place, None),
            Candidates::Imported(range) => (0, Some(range)),
        };
        let mut chosen = None;
        for (place, &r) in s.modes[mode].rules.iter().enumerate().skip(from) {
            if imported.as_ref().is_some_and(|range| !range.contains(&s.rules[r].precedence)) {
                continue;
            }
            if self.rule_matches(&s.rules[r], &item, ctx)? {
                chosen = Some((place, r));
                break;
            }
        }
        let saved = (ctx.mode, ctx.rule);
        ctx.mode = mode;
        let result = match chosen {
            Some((place, r)) => {
                ctx.rule = Some((mode, place));
                self.invoke(&s.templates[s.rules[r].template], normal, tunnel.clone(), ctx, out)
            }
            None => {
                ctx.rule = None;
                self.built_in(&item, mode, normal, tunnel, ctx, out)
            }
        };
        (ctx.mode, ctx.rule) = saved;
        result
    }

    /// Whether item matches one of the rule's patterns. An error evaluating a pattern is a non-match (section 5.5.4),
    /// but a limit's (KXLM) ends the transformation.
    pub(super) fn rule_matches(&self, rule: &Rule, item: &Item, ctx: &mut Ctx<'_>) -> Result<bool, XPathError> {
        for pattern in &rule.patterns {
            let matched = pattern.matches(item, &mut |e: &Expr, it: &Item| self.with_focus(it.clone(), ctx, |s, ctx| s.eval(e, ctx)));
            match matched {
                Ok(true) => return Ok(true),
                Ok(false) => {}
                Err(e) if e.code.starts_with("KXLM") => return Err(e),
                Err(_) => {}
            }
        }
        Ok(false)
    }

    /// The built-in template rule of a mode with no xsl:mode (text-only-copy, section 6.7.1): document and element
    /// nodes apply templates to their children, arrays to their members (parameters passed on); text and attribute
    /// nodes and atomic values become text; anything else gives nothing.
    pub(super) fn built_in(&self, item: &Item, mode: usize, normal: &[(QNameValue, Sequence)], tunnel: &Arc<Params>, ctx: &mut Ctx<'_>, out: &mut dyn Out) -> Result<(), XPathError> {
        let inner = match item {
            Item::Node(n) => match n.kind() {
                NodeKind::Document | NodeKind::Element => {
                    let mut children = Vec::new();
                    let mut c = n.doc.first_child_of(n.index);
                    while c != crate::tree::Document::NONE {
                        children.push(Item::Node(NodeRef::node(&n.doc, c)));
                        c = n.doc.next_sibling_of(c);
                    }
                    children
                }
                NodeKind::Text | NodeKind::Attribute => return out.text(&n.string_value()),
                _ => return Ok(()),
            },
            Item::Atomic(a) => return out.text(&a.canonical()),
            Item::Array(a) => a.members().iter().flat_map(|m| m.iter().cloned()).collect(),
            Item::Map(_) | Item::Function(_) => return Ok(()),
        };
        ctx.dc.enter_call()?;
        let result = self.apply(inner, mode, normal, tunnel, ctx, out);
        ctx.dc.leave_call();
        result
    }
}
