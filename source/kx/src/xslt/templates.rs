//! Template rules and named templates at run time (XSLT 3.0 sections 6, 10.1): the call of a template (its frame,
//! its parameters, its context item), xsl:apply-templates choosing a rule in a mode, and the built-in rules.

use std::collections::HashSet;
use std::sync::Arc;

use super::eval::{Ctx, Params, Transformer, retyped, same_name};
use super::instructions::{ContextUse, Expr, OnNoMatch, Rule, Template, WithParam};
use super::out::{Out, SequenceOut};
use super::functions::NodeKey;
use super::patterns::{Matching, Pattern};
use crate::xpath::expr_path::{node_key, tree_node_key};
use crate::core::error::XPathError;
use crate::tree::{Axis, NodeKind, NodeRef, iterate_axis};
use crate::xdm::item::{Item, QNameValue, Sequence};
use crate::xpath::sequence_types::{coerce_argument, matches_sequence};

/// The rules of a mode apply_one looks at: those from a place in the mode's order on (xsl:apply-templates from 0,
/// xsl:next-match after the current one), or those of an import precedence in a range (xsl:apply-imports).
pub(super) enum Candidates {
    From(usize),
    Imported(std::ops::Range<u32>),
}

/// The children of node, in order.
fn children(node: &NodeRef) -> Sequence {
    let mut out = Vec::new();
    let mut c = node.doc.first_child_of(node.index);
    while c != crate::tree::Document::NONE {
        out.push(Item::Node(NodeRef::node(&node.doc, c)));
        c = node.doc.next_sibling_of(c);
    }
    out
}

fn attributes(node: &NodeRef) -> Sequence {
    iterate_axis(node, Axis::Attribute).map(Item::Node).collect()
}

/// Whether an error evaluating a pattern ends the transformation rather than being a non-match (section 5.5.4): a
/// circularity's (section 9.11), a limit's.
fn reported_from_patterns(e: &XPathError) -> bool {
    e.code.starts_with("KXLM") || (e.code == "XTDE0640" && e.code_namespace.is_none())
}

/// Patterns matched in a transformation: their expressions evaluated in its context, the nodes of a selection
/// pattern remembered for each tree in its XsltState.
struct RuleMatching<'r, 'a> {
    transformer: &'r Transformer,
    ctx: &'r mut Ctx<'a>,
}

impl Matching for RuleMatching<'_, '_> {
    fn evaluate(&mut self, e: &Expr, item: &Item, current: &Item) -> Result<Sequence, XPathError> {
        self.transformer.outside(self.ctx, |s, ctx| s.with_focus(item.clone(), ctx, |s, ctx| s.eval_with_current(e, ctx, Some(current.clone()))))
    }

    fn selected(&mut self, e: &Expr, root: &NodeRef, node: &NodeRef) -> Result<bool, XPathError> {
        let state = self.ctx.state.clone();
        let key = (std::ptr::from_ref(e) as usize, tree_node_key(root));
        if let Some(nodes) = state.selection(&key) {
            return Ok(nodes.contains(&node_key(node)));
        }
        let root_item = Item::Node(root.clone());
        match self.evaluate(e, &root_item, &root_item) {
            Ok(items) => {
                let nodes: HashSet<NodeKey> = items.iter().filter_map(|i| if let Item::Node(n) = i { Some(node_key(n)) } else { None }).collect();
                let found = nodes.contains(&node_key(node));
                state.remember_selection(key, Arc::new(nodes));
                Ok(found)
            }
            // The expression does not depend on the item: its error is the same for every node of the tree, which
            // then matches nothing (a circularity's or a limit's error ends the transformation).
            Err(error) => {
                if !reported_from_patterns(&error) {
                    state.remember_selection(key, Arc::new(HashSet::new()));
                }
                Err(error)
            }
        }
    }
}

impl Transformer {
    /// Calls template (sections 6.4, 10.1): a frame of its own, its parameters from normal (by name) and the tunnel
    /// parameters, then its body (its result converted to as, XTTE0505). KXLM0004 past the limit of nested calls.
    pub(super) fn invoke(&self, template: &Template, normal: &[(QNameValue, Sequence)], tunnel: Arc<Params>, ctx: &mut Ctx<'_>, out: &mut dyn Out) -> Result<(), XPathError> {
        if let Some(e) = super::overrides::abstract_error(&template.body) {
            return Err(e);
        }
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
        let result = ctx.dc.tick().and_then(|()| self.invoking(ctx, |s, ctx| s.invoke_in_frame(template, normal, ctx, out)));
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
                // The caller's output state (section 25.2): disabled output escaping keeps its mark where it would.
                let mut items = SequenceOut::marking(out.keeps_marks(), &ctx.dc.meter());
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

    /// xsl:apply-templates (section 6.3): each item, the context item in turn, processed in mode. In a typed mode an
    /// element or attribute is XTTE3100 (section 6.6.3: this processor's nodes are untyped).
    pub(super) fn apply(&self, items: Sequence, mode: usize, normal: &[(QNameValue, Sequence)], tunnel: &Arc<Params>, ctx: &mut Ctx<'_>, out: &mut dyn Out) -> Result<(), XPathError> {
        if self.stylesheet.modes[mode].typed && items.iter().any(|i| matches!(i, Item::Node(n) if matches!(n.kind(), NodeKind::Element | NodeKind::Attribute))) {
            return Err(XPathError::new("XTTE3100", "xsl:apply-templates selects an untyped element or attribute in a mode whose nodes are typed"));
        }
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
        if let Some((place, r)) = chosen
            && (s.modes[mode].fail_on_multiple || s.modes[mode].warn_on_multiple)
        {
            // Section 6.4: on-multiple-match="fail" - another template's rule of the same import precedence and
            // priority (they come next in the mode's order) matching too is XTDE0540. Section 6.6.1: with
            // warning-on-multiple-match="yes" and no such error, it is warned of.
            let chosen_rule = &s.rules[r];
            for &other in &s.modes[mode].rules[place + 1..] {
                let o = &s.rules[other];
                if o.precedence != chosen_rule.precedence || o.priority.total_cmp(&chosen_rule.priority).is_ne() {
                    break;
                }
                if o.template != chosen_rule.template && !imported.as_ref().is_some_and(|range| !range.contains(&o.precedence)) && self.rule_matches(o, &item, ctx)? {
                    if s.modes[mode].fail_on_multiple {
                        return Err(XPathError::new("XTDE0540", "the rules of two templates with the same import precedence and priority match the item"));
                    }
                    ctx.state.warn((mode, Some(r)), || format!("more than one template rule of {} with the same import precedence and priority matches an item; the last one is used", self.mode_text(mode)));
                    break;
                }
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
                // Section 6.6.1, warning-on-no-match: for templates applied, not for xsl:next-match and
                // xsl:apply-imports finding no other rule.
                if s.modes[mode].warn_on_no_match && from == 0 && imported.is_none() {
                    ctx.state.warn((mode, None), || format!("no template rule of {} matches an item templates are applied to; the built-in rule is used", self.mode_text(mode)));
                }
                ctx.rule = None;
                self.built_in(&item, mode, normal, tunnel, ctx, out)
            }
        };
        (ctx.mode, ctx.rule) = saved;
        result
    }

    /// A mode as a warning names it.
    fn mode_text(&self, mode: usize) -> String {
        match self.stylesheet.mode_names.get(mode).and_then(|name| name.as_ref()) {
            Some(name) if name.uri.is_empty() => format!("the mode {}", name.local),
            Some(name) => format!("the mode Q{{{}}}{}", name.uri, name.local),
            None => "the unnamed mode".to_owned(),
        }
    }

    /// Whether item matches one of the rule's patterns.
    pub(super) fn rule_matches(&self, rule: &Rule, item: &Item, ctx: &mut Ctx<'_>) -> Result<bool, XPathError> {
        self.patterns_match(&rule.patterns, item, ctx)
    }

    /// Whether item matches one of patterns (a pattern's alternatives). An error evaluating a pattern is a non-match
    /// (section 5.5.4), but a circularity is reported (XTDE0640, which overrides that rule) and a limit's (KXLM) ends
    /// the transformation.
    pub(super) fn patterns_match(&self, patterns: &[Pattern], item: &Item, ctx: &mut Ctx<'_>) -> Result<bool, XPathError> {
        for pattern in patterns {
            let matched = pattern.matches(item, &mut RuleMatching { transformer: self, ctx });
            match matched {
                Ok(true) => return Ok(true),
                Ok(false) => {}
                Err(e) if reported_from_patterns(&e) => return Err(e),
                Err(_) => {}
            }
        }
        Ok(false)
    }

    /// The built-in template rule of mode for item (section 6.7), as the mode's on-no-match chooses; the templates it
    /// applies are applied in the same mode, with the parameters passed on.
    /// - text-only-copy (the default): document and element nodes apply templates to their children, arrays to their
    ///   members; text and attribute nodes and atomic values become text; anything else gives nothing.
    /// - deep-copy: the item copied (a node with all it holds).
    /// - shallow-copy: the item copied, an element's or document node's content made by applying templates to its
    ///   attributes, then to its children.
    /// - deep-skip: a document node applies templates to its children; anything else gives nothing.
    /// - shallow-skip: document and element nodes apply templates to their attributes, then to their children,
    ///   arrays to their members; anything else gives nothing.
    /// - fail: XTDE0555.
    pub(super) fn built_in(&self, item: &Item, mode: usize, normal: &[(QNameValue, Sequence)], tunnel: &Arc<Params>, ctx: &mut Ctx<'_>, out: &mut dyn Out) -> Result<(), XPathError> {
        let node = if let Item::Node(n) = item { Some(n) } else { None };
        let kind = node.map(NodeRef::kind);
        let container = matches!(kind, Some(NodeKind::Document | NodeKind::Element));
        let apply = |items: Sequence, ctx: &mut Ctx<'_>, out: &mut dyn Out| -> Result<(), XPathError> {
            ctx.dc.enter_call()?;
            let result = self.apply(items, mode, normal, tunnel, ctx, out);
            ctx.dc.leave_call();
            result
        };
        let members = |item: &Item| match item {
            Item::Array(a) => Some(a.members().iter().flat_map(|m| m.iter().cloned()).collect::<Sequence>()),
            _ => None,
        };
        match self.stylesheet.modes[mode].on_no_match {
            OnNoMatch::TextOnlyCopy => match (node, kind) {
                (Some(n), _) if container => apply(children(n), ctx, out),
                (Some(n), Some(NodeKind::Text | NodeKind::Attribute)) => out.text(&n.string_value()),
                (Some(_), _) => Ok(()),
                (None, _) => match item {
                    Item::Atomic(a) => out.text(&a.canonical()),
                    _ => members(item).map_or(Ok(()), |m| apply(m, ctx, out)),
                },
            },
            OnNoMatch::DeepCopy => match node {
                Some(n) => {
                    super::eval::say_copy_bases(n, &self.stylesheet.base_uri, out);
                    out.copy(n, true)
                }
                None => out.item(item),
            },
            OnNoMatch::ShallowCopy => self.copy_item(item, true, &self.stylesheet.base_uri, ctx, out, |_, ctx, out| match node {
                Some(n) => {
                    apply(attributes(n), ctx, out)?;
                    apply(children(n), ctx, out)
                }
                None => Ok(()),
            }),
            OnNoMatch::DeepSkip => match node {
                Some(n) if kind == Some(NodeKind::Document) => apply(children(n), ctx, out),
                _ => Ok(()),
            },
            OnNoMatch::ShallowSkip => match node {
                Some(n) if container => {
                    apply(attributes(n), ctx, out)?;
                    apply(children(n), ctx, out)
                }
                Some(_) => Ok(()),
                None => members(item).map_or(Ok(()), |m| apply(m, ctx, out)),
            },
            OnNoMatch::Fail => Err(XPathError::new("XTDE0555", "no template rule matches the item, and the mode's on-no-match is fail")),
        }
    }
}
