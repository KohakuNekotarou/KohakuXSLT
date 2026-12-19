//! Global variables and parameters, stylesheet functions, and the initial call of a transformation at run time
//! (XSLT 3.0 sections 9.5, 10.3, 2.3.3).

use std::sync::Arc;

use super::eval::{Ctx, Initial, Transformer, retyped, same_name};
use super::instructions::ContextUse;
use super::functions::XsltState;
use super::out::{Out, SequenceOut};
use crate::core::error::XPathError;
use crate::xdm::item::{Item, QNameValue, Sequence};
use crate::xpath::sequence_types::coerce_argument;

/// A stylesheet function called from XPath (the library's implementation of each): run in the transformation the
/// dynamic context belongs to.
pub(crate) fn call_function(index: usize, call: &mut crate::xpath::functions::CallContext<'_>, args: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let Some(state) = call.dynamic.extension.clone().and_then(|e| e.downcast::<XsltState>().ok()) else {
        return Err(XPathError::new("XTDE0041", "a stylesheet function is called outside a transformation of its stylesheet"));
    };
    let transformer = &state.transformer;
    let mut ctx = Ctx { dc: call.dynamic, frame: Vec::new(), item: None, position: 0, size: 0, mode: transformer.stylesheet.default_mode, rule: None, tunnel: Arc::new(Vec::new()), passing: Arc::new(Vec::new()), state: state.clone(), breaking: false };
    transformer.call_function_in(index, args.iter_mut().map(std::mem::take).collect(), &mut ctx)
}

/// The stylesheet function of the declaration decl (Stylesheet::function_decls), called from XPath: what a lookup by
/// name in a library package finds (section 3.5.3.6) - the function as that package has it, whatever package has
/// overridden it since.
pub(crate) fn call_declared_function(decl: usize, call: &mut crate::xpath::functions::CallContext<'_>, args: &mut [Sequence]) -> Result<Sequence, XPathError> {
    let place = call.dynamic.extension.as_deref().and_then(|e| e.downcast_ref::<XsltState>()).and_then(|state| state.transformer.stylesheet.function_decls.get(decl).copied());
    match place {
        Some(place) => call_function(place, call, args),
        None => Err(XPathError::new("XTDE0041", "a stylesheet function is called outside a transformation of its stylesheet")),
    }
}

/// What an entry of the table of kept results takes beside its key and its items, roughly.
const KEPT_RESULT_BYTES: usize = 64;

impl Transformer {
    /// The mode templates are first applied in: the initial mode, or the default mode.
    fn initial_mode(&self) -> Result<usize, XPathError> {
        let s = &self.stylesheet;
        match &self.initial {
            Initial::Mode { unnamed: true, name: None, .. } => Ok(0),
            // Section 2.3.3: a mode that is not public and that no template rule names is not an initial mode.
            // Packages may each have a mode of the name: the one the top-level package sees.
            Initial::Mode { name: Some(n), .. } => (0..s.modes.len())
                .find(|&m| s.modes[m].initial && s.mode_names[m].as_ref().is_some_and(|m| same_name(m, n)))
                .ok_or_else(|| XPathError::new("XTDE0045", format!("the stylesheet has no mode named {} that can be the initial mode", n.local))),
            _ => Ok(s.default_mode),
        }
    }

    /// Whether the source may be read as a stream (stream_source) and give what the tree would: templates are applied
    /// to it in an initial mode this processor streams (streamable_mode) whose accumulators are all streamable, and
    /// nothing else looks at it - no initial template, no initial match selection given, no global variable that may
    /// read the global context item, none required.
    pub fn can_stream_source(&self) -> bool {
        let s = &self.stylesheet;
        let applies = match &self.initial {
            Initial::Default => s.named(&initial_template()).is_none() && s.simplified.is_none(),
            Initial::Mode { select, .. } => select.is_none(),
            Initial::Template(_) | Initial::Function { .. } => false,
        };
        let Ok(mode) = self.initial_mode() else { return false };
        applies
            && s.global_context.0 != ContextUse::Required
            && !s.globals.iter().any(|g| g.focused && !g.library)
            && self.all_streamable(&s.modes[mode].accumulators)
            && self.streamable_mode(mode)
    }

    /// How the transformation is entered (section 2.3.3): a named template (xsl:initial-template by default), templates
    /// applied in a mode to the initial match selection, or a stylesheet function. Without xsl:initial-template, a
    /// simplified stylesheet without a global context item runs its template.
    pub(super) fn initial_call(&self, ctx: &mut Ctx<'_>, out: &mut dyn Out) -> Result<(), XPathError> {
        let s = &self.stylesheet;
        let (normal, tunnel) = (&self.initial_params, Arc::new(self.initial_tunnel_params.clone()));
        if let Some(source) = &self.stream_source {
            return self.stream_initial(source, self.initial_mode()?, ctx, out);
        }
        match &self.initial {
            Initial::Template(name) => {
                let t = s.named(name).ok_or_else(|| XPathError::new("XTDE0040", format!("the stylesheet has no template named {}", name.local)))?;
                self.invoke(&s.templates[t], normal, tunnel, ctx, out)
            }
            Initial::Default => {
                if let Some(t) = s.named(&initial_template()) {
                    return self.invoke(&s.templates[t], normal, tunnel, ctx, out);
                }
                if let (Some(t), None) = (s.simplified, &self.global_context_item) {
                    return self.invoke(&s.templates[t], normal, tunnel, ctx, out);
                }
                let Some(item) = self.global_context_item.clone() else {
                    if s.private_initial_template {
                        return Err(XPathError::new("XTDE0040", "the template named xsl:initial-template is not public"));
                    }
                    return Err(XPathError::new("XTDE0044", "templates are to be applied, and there is no global context item to apply them to"));
                };
                super::accumulators::set_applicable(&ctx.state, std::slice::from_ref(&item), &s.modes[s.default_mode].accumulators);
                self.apply(vec![item], s.default_mode, normal, &tunnel, ctx, out)
            }
            Initial::Mode { select, .. } => {
                let mode = self.initial_mode()?;
                let items = match (select, &self.global_context_item) {
                    (Some(items), _) => items.clone(),
                    (None, Some(item)) => vec![item.clone()],
                    (None, None) => return Err(XPathError::new("XTDE0044", "templates are to be applied, and there is no initial match selection")),
                };
                super::accumulators::set_applicable(&ctx.state, &items, &s.modes[mode].accumulators);
                self.apply(items, mode, normal, &tunnel, ctx, out)
            }
            Initial::Function { name, args } => {
                let f = s
                    .functions
                    .iter()
                    .position(|f| f.initial && same_name(&f.name, name) && f.params.len() == args.len())
                    .ok_or_else(|| XPathError::new("XTDE0041", format!("the stylesheet has no function {}#{}", name.local, args.len())))?;
                let mut converted = Vec::with_capacity(args.len());
                // The function conversion rules, as for a function call (section 2.3.5): their errors as they are.
                for (value, ty) in args.iter().zip(&s.functions[f].params) {
                    converted.push(match ty {
                        Some(t) => coerce_argument(value.clone(), t)?,
                        None => value.clone(),
                    });
                }
                for item in &self.call_function_in(f, converted, ctx)? {
                    out.item(item)?;
                }
                Ok(())
            }
        }
    }

    /// Stylesheet function index called with args (converted already): a frame of its own with them in its first
    /// slots, no focus, no current template rule, no tunnel parameters; its result converted to as (XTTE0780).
    pub(super) fn call_function_in(&self, index: usize, args: Vec<Sequence>, ctx: &mut Ctx<'_>) -> Result<Sequence, XPathError> {
        let f = &self.stylesheet.functions[index];
        // A deterministic function (new-each-time="no", cache="yes") gives a call with the same arguments the same result.
        let key = if f.deterministic { call_key(&args).map(|k| (index, k)) } else { None };
        if let Some(k) = &key
            && let Some(value) = ctx.state.result_of(k)
        {
            return Ok(value);
        }
        let result = self.run_function(f, args, ctx);
        if let (Some(k), Ok(value)) = (key, &result) {
            // The table lasts as long as the transformation: what it holds - the key, a copy of the arguments'
            // strings, and the result - is counted as made, or calls with ever new arguments grow it past any limit.
            let key_bytes: usize = k.1.iter().map(|part| part.capacity() + size_of::<String>()).sum();
            ctx.dc.charge((key_bytes + value.len() * size_of::<Item>() + KEPT_RESULT_BYTES) as u64)?;
            ctx.state.keep_result(k, value.clone());
        }
        result
    }

    fn run_function(&self, f: &super::instructions::Function, args: Vec<Sequence>, ctx: &mut Ctx<'_>) -> Result<Sequence, XPathError> {
        ctx.dc.enter_call()?;
        let mut frame = vec![Sequence::new(); f.frame_size];
        for (slot, value) in args.into_iter().enumerate() {
            frame[slot] = value;
        }
        let saved = (ctx.item.take(), ctx.position, ctx.size, ctx.rule.take(), ctx.mode, std::mem::replace(&mut ctx.frame, frame), std::mem::replace(&mut ctx.tunnel, Arc::new(Vec::new())));
        ctx.mode = self.stylesheet.default_mode;
        let mut items = SequenceOut::new(&ctx.dc.meter());
        let result = self.outside(ctx, |s, ctx| s.body(&f.body, ctx, &mut items)).and_then(|()| match &f.as_type {
            Some(t) => coerce_argument(std::mem::take(&mut items.items), t).map_err(|e| retyped(e, "XTTE0780")),
            None => Ok(std::mem::take(&mut items.items)),
        });
        (ctx.item, ctx.position, ctx.size, ctx.rule, ctx.mode, ctx.frame, ctx.tunnel) = saved;
        ctx.dc.leave_call();
        result
    }

    /// Global g's value (section 9.5): evaluated when first used, in the global context (the global context item as
    /// the focus, no current template rule, the default mode), and kept: the expressions that name it share the
    /// value, they take no copy of it.
    pub(super) fn global(&self, g: usize, ctx: &mut Ctx<'_>) -> Result<Arc<Sequence>, XPathError> {
        if let Some(v) = ctx.state.begin_global(g)? {
            return Ok(v);
        }
        let decl = &self.stylesheet.globals[g];
        let frame = vec![Sequence::new(); decl.frame_size];
        let saved = (ctx.item.take(), ctx.position, ctx.size, ctx.rule.take(), ctx.mode, std::mem::replace(&mut ctx.frame, frame), std::mem::replace(&mut ctx.tunnel, Arc::new(Vec::new())));
        (ctx.position, ctx.size, ctx.mode) = (0, 0, self.stylesheet.default_mode);
        if !decl.library
            && let Some(item) = self.global_focus()
        {
            (ctx.item, ctx.position, ctx.size) = (Some(item.clone()), 1, 1);
        }
        // Section 8.3: an error here is not caught by an xsl:try around the reference.
        let result = self.outside(ctx, |s, ctx| s.global_value(decl, ctx)).map(Arc::new).map_err(|mut e| {
            e.from_global = true;
            e.in_module(&decl.at.0, decl.at.1)
        });
        (ctx.item, ctx.position, ctx.size, ctx.rule, ctx.mode, ctx.frame, ctx.tunnel) = saved;
        ctx.state.end_global(g, result.as_ref().ok().cloned());
        result
    }

    /// Section 2.3.2 (XTDE0050): when the stylesheet is primed, a visible stylesheet parameter that is required -
    /// explicitly, or implicitly by an as that does not allow the empty sequence it would get - has a value supplied,
    /// whether it is used or not.
    pub(super) fn check_required_parameters(&self) -> Result<(), XPathError> {
        for decl in self.stylesheet.globals.iter().filter(|d| d.visible && d.fixed.is_none()) {
            let Some(required) = decl.param else { continue };
            if self.params.iter().any(|(n, _)| same_name(n, &decl.name)) {
                continue;
            }
            let implicit = decl.value.select.is_none() && decl.value.body.is_empty() && decl.value.as_type.as_ref().is_some_and(|t| coerce_argument(Vec::new(), t).is_err());
            if required || implicit {
                return Err(XPathError::new("XTDE0050", format!("the stylesheet parameter {} is required and was not supplied", decl.name.local)));
            }
        }
        Ok(())
    }

    /// A global variable's value, or a stylesheet parameter's: the one supplied (converted to as, XTTE0590), else
    /// its default (XTDE0050 for a required one, or one whose as does not allow the empty sequence it would get).
    pub(super) fn global_value(&self, decl: &super::instructions::Global, ctx: &mut Ctx<'_>) -> Result<Sequence, XPathError> {
        if let Some(value) = &decl.fixed {
            return Ok(value.clone());
        }
        let Some(required) = decl.param else {
            return self.value(&decl.value, ctx, "XTTE0570");
        };
        let missing = || XPathError::new("XTDE0050", format!("the stylesheet parameter {} is required and was not supplied", decl.name.local));
        match (self.params.iter().find(|(n, _)| same_name(n, &decl.name)), &decl.value.as_type) {
            (Some((_, v)), Some(t)) => coerce_argument(v.clone(), t).map_err(|e| retyped(e, "XTTE0590")),
            (Some((_, v)), None) => Ok(v.clone()),
            (None, _) if required => Err(missing()),
            (None, Some(t)) if decl.value.select.is_none() && decl.value.body.is_empty() => coerce_argument(Vec::new(), t).map_err(|_| missing()),
            (None, _) => self.value(&decl.value, ctx, "XTTE0600"),
        }
    }
}

/// The key of a deterministic call's arguments (section 10.3.4: "the same" arguments): each argument's length, then
/// its nodes by identity and its atomic values by type and value (a QName by its expanded name); None when one holds a
/// function item, map or array
/// (such a call is not kept).
fn call_key(args: &[Sequence]) -> Option<Vec<String>> {
    let mut key = Vec::with_capacity(args.len() * 2);
    for arg in args {
        key.push(format!("#{}", arg.len()));
        for item in arg {
            key.push(match item {
                Item::Node(n) => {
                    let (a, b, c) = crate::xpath::expr_path::tree_node_key(n);
                    format!("n{a}:{b}:{c}")
                }
                // A QName (and a NOTATION) by its namespace and local name: its string value has the prefix only.
                Item::Atomic(a) => match a.as_qname() {
                    Some(q) => format!("q{:?}:{{{}}}{}", a.ty(), q.uri, q.local),
                    None => format!("a{:?}:{}", a.ty(), crate::xdm::item::string_value(item).ok()?),
                },
                _ => return None,
            });
        }
    }
    Some(key)
}

/// xsl:initial-template, the name of the template a transformation starts with by default.
fn initial_template() -> QNameValue {
    QNameValue { prefix: "xsl".into(), uri: super::XSLT_NAMESPACE.into(), local: "initial-template".into() }
}
