//! Running a stylesheet (XSLT 3.0 section 2.3): the transformation's state, and the instructions evaluated against
//! an Out. The evaluations of one transformation share one current dateTime, one deadline and one count of work
//! (DynamicContext::begin_outer).

use std::sync::Arc;

use super::functions::XsltState;
use super::instructions::{Avt, AvtPart, Body, Content, ContextUse, Expr, Instr, ModeRef, OutName, Rule, Stylesheet, Template, Value, VarRef, WithParam};
use super::out::{Out, SequenceOut, TreeOut};
use crate::core::error::XPathError;
use crate::serialize::{Method, serialize};
use crate::tree::{NodeKind, NodeRef};
use crate::core::xmlchars;
use crate::xdm::item::{Item, QNameValue, Sequence, atomize, effective_boolean_value, string_value};
use crate::xpath::sequence_types::{coerce_argument, matches_sequence};
use crate::xpath::{DynamicContext, Focus, evaluate_with_focus};

const ERR_NAMESPACE: &str = "http://www.w3.org/2005/xqt-errors";

/// Parameters by name, as a call passes them.
type Params = Vec<(QNameValue, Sequence)>;

fn same_name(a: &QNameValue, b: &QNameValue) -> bool {
    a.uri == b.uri && a.local == b.local
}

/// A type error of the function conversion rules (XPTY0004) as XSLT's code for where it happened.
fn retyped(e: XPathError, code: &str) -> XPathError {
    if e.code == "XPTY0004" { XPathError::new(code, e.message) } else { e }
}

/// How a transformation is entered (section 2.3.3).
#[derive(Clone, Debug, Default)]
pub enum Initial {
    /// xsl:initial-template if the stylesheet has it, else the template rules for the global context item.
    #[default]
    Default,
    /// The named template.
    Template(QNameValue),
}

/// A message xsl:message wrote.
#[derive(Clone, Debug)]
pub struct Message {
    pub content: Sequence,
    pub terminate: bool,
}

/// What a transformation gave.
pub struct Results {
    /// The principal result: a document node (build-tree).
    pub principal: Sequence,
    pub messages: Vec<Message>,
}

/// One transformation of a compiled stylesheet: what it starts with and how.
pub struct Transformer {
    stylesheet: Arc<Stylesheet>,
    /// The global context item, which the initial template has as its context item too.
    pub global_context_item: Option<Item>,
    /// The stylesheet parameters' values.
    pub params: Vec<(QNameValue, Sequence)>,
    pub initial: Initial,
}

/// The state of the instruction being evaluated: its focus and the frame of its template's local variables.
struct Ctx<'a> {
    dc: &'a mut DynamicContext,
    frame: Vec<Sequence>,
    item: Option<Item>,
    position: usize,
    size: usize,
    messages: Vec<Message>,
    /// The current mode (section 6.6).
    mode: usize,
    /// The current template rule (section 6.8): its mode, and its place in that mode's rules.
    rule: Option<(usize, usize)>,
    /// The tunnel parameters in effect (section 10.1.3).
    tunnel: Arc<Params>,
    state: Arc<XsltState>,
}

impl Transformer {
    pub fn new(stylesheet: Arc<Stylesheet>) -> Self {
        Self { stylesheet, global_context_item: None, params: Vec::new(), initial: Initial::Default }
    }

    /// Runs the transformation in dc.
    pub fn run(&self, dc: &mut DynamicContext) -> Result<Results, XPathError> {
        dc.begin_outer()?;
        let state = Arc::new(XsltState::default());
        let extension: Arc<dyn std::any::Any + Send + Sync> = state.clone();
        let saved = dc.extension.replace(extension);
        let result = self.start(dc, state);
        dc.extension = saved;
        dc.end_outer();
        result
    }

    /// The principal result serialized by the unnamed output definition (the method html when it gives none and the
    /// result's first element is html in no namespace, section 26.1).
    pub fn serialize(&self, results: &Results, dc: &mut DynamicContext) -> Result<String, XPathError> {
        let mut params = self.stylesheet.output.clone();
        if !self.stylesheet.output_method_given
            && let [Item::Node(root)] = results.principal.as_slice()
            && root.kind() == NodeKind::Document
        {
            let doc = &root.doc;
            let mut c = doc.first_child_of(0);
            while c != crate::tree::Document::NONE && doc.kind_of(c) != NodeKind::Element {
                c = doc.next_sibling_of(c);
            }
            if c != crate::tree::Document::NONE {
                let e = NodeRef::node(doc, c);
                if e.namespace_uri().is_empty() && e.local_name().eq_ignore_ascii_case("html") {
                    params.method = Method::Html;
                }
            }
        }
        serialize(&results.principal, &params, &mut || dc.tick())
    }

    /// The template the transformation begins with (section 2.3.3): the one named, or xsl:initial-template; None:
    /// templates are applied to the global context item in the default mode. A simplified stylesheet without a global
    /// context item runs its template.
    fn initial_template(&self) -> Result<Option<usize>, XPathError> {
        let s = &self.stylesheet;
        match &self.initial {
            Initial::Template(name) => s.named(name).map(Some).ok_or_else(|| XPathError::new("XTDE0040", format!("the stylesheet has no template named {}", name.local))),
            Initial::Default => {
                let initial = QNameValue { prefix: "xsl".into(), uri: super::XSLT_NAMESPACE.into(), local: "initial-template".into() };
                if let Some(t) = s.named(&initial) {
                    return Ok(Some(t));
                }
                match s.simplified {
                    Some(i) if self.global_context_item.is_none() => Ok(Some(i)),
                    _ => Ok(None),
                }
            }
        }
    }

    fn start(&self, dc: &mut DynamicContext, state: Arc<XsltState>) -> Result<Results, XPathError> {
        let s = &self.stylesheet;
        let initial = self.initial_template()?;
        let mut ctx = Ctx {
            dc,
            frame: Vec::new(),
            item: self.global_context_item.clone(),
            position: 1,
            size: 1,
            messages: Vec::new(),
            mode: s.default_mode,
            rule: None,
            tunnel: Arc::new(Vec::new()),
            state,
        };
        let mut out = TreeOut::document(&s.base_uri);
        match initial {
            Some(t) => self.invoke(&s.templates[t], &[], Arc::new(Vec::new()), &mut ctx, &mut out)?,
            None => {
                let Some(item) = ctx.item.clone() else {
                    return Err(XPathError::new("XTDE0044", "templates are to be applied, and there is no global context item to apply them to"));
                };
                self.apply(vec![item], s.default_mode, &[], &Arc::new(Vec::new()), &mut ctx, &mut out)?;
            }
        }
        let doc = out.finish()?;
        Ok(Results { principal: vec![Item::Node(NodeRef::root(&doc))], messages: ctx.messages })
    }

    /// Calls template (sections 6.4, 10.1): a frame of its own, its parameters from normal (by name) and the tunnel
    /// parameters, then its body (its result converted to as, XTTE0505). KXLM0004 past the limit of nested calls.
    fn invoke(&self, template: &Template, normal: &[(QNameValue, Sequence)], tunnel: Arc<Params>, ctx: &mut Ctx<'_>, out: &mut dyn Out) -> Result<(), XPathError> {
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

    fn invoke_focused(&self, template: &Template, normal: &[(QNameValue, Sequence)], tunnel: Arc<Params>, ctx: &mut Ctx<'_>, out: &mut dyn Out) -> Result<(), XPathError> {
        ctx.dc.enter_call()?;
        let frame = std::mem::replace(&mut ctx.frame, vec![Sequence::new(); template.frame_size]);
        let tunnel = std::mem::replace(&mut ctx.tunnel, tunnel);
        let result = ctx.dc.tick().and_then(|()| self.invoke_in_frame(template, normal, ctx, out));
        ctx.frame = frame;
        ctx.tunnel = tunnel;
        ctx.dc.leave_call();
        result
    }

    fn invoke_in_frame(&self, template: &Template, normal: &[(QNameValue, Sequence)], ctx: &mut Ctx<'_>, out: &mut dyn Out) -> Result<(), XPathError> {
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
    fn passed(&self, params: &[WithParam], ctx: &mut Ctx<'_>) -> Result<(Params, Arc<Params>), XPathError> {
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
    fn apply(&self, items: Sequence, mode: usize, normal: &[(QNameValue, Sequence)], tunnel: &Arc<Params>, ctx: &mut Ctx<'_>, out: &mut dyn Out) -> Result<(), XPathError> {
        let size = items.len();
        let saved = (ctx.item.take(), ctx.position, ctx.size);
        let mut result = Ok(());
        for (i, item) in items.into_iter().enumerate() {
            ctx.item = Some(item);
            ctx.position = i + 1;
            ctx.size = size;
            result = self.apply_one(mode, 0, normal, tunnel, ctx, out);
            if result.is_err() {
                break;
            }
        }
        (ctx.item, ctx.position, ctx.size) = saved;
        result
    }

    /// The context item processed in mode by the first of its rules from from on that matches it (it becomes the
    /// current template rule), else by the built-in rule.
    fn apply_one(&self, mode: usize, from: usize, normal: &[(QNameValue, Sequence)], tunnel: &Arc<Params>, ctx: &mut Ctx<'_>, out: &mut dyn Out) -> Result<(), XPathError> {
        let s = &self.stylesheet;
        let Some(item) = ctx.item.clone() else {
            return Err(XPathError::new("XTDE0560", "there is no context item to match"));
        };
        let mut chosen = None;
        for (place, &r) in s.modes[mode].rules.iter().enumerate().skip(from) {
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
    fn rule_matches(&self, rule: &Rule, item: &Item, ctx: &mut Ctx<'_>) -> Result<bool, XPathError> {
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
    fn built_in(&self, item: &Item, mode: usize, normal: &[(QNameValue, Sequence)], tunnel: &Arc<Params>, ctx: &mut Ctx<'_>, out: &mut dyn Out) -> Result<(), XPathError> {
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

    /// The value of expr in ctx: its external variables given the values of the XSLT variables they are.
    fn eval(&self, expr: &Expr, ctx: &mut Ctx<'_>) -> Result<Sequence, XPathError> {
        let mut values = vec![Sequence::new(); expr.vars.len()];
        for &i in expr.xpath.used_externals() {
            values[i] = match expr.vars[i] {
                VarRef::Local(slot) => ctx.frame[slot].clone(),
            };
        }
        let saved = std::mem::replace(&mut ctx.dc.variables, values);
        let focus = match &ctx.item {
            Some(item) => Focus::of(item, ctx.position, ctx.size),
            None => Focus::ABSENT,
        };
        ctx.state.push_current(ctx.item.clone());
        let result = evaluate_with_focus(&expr.xpath, ctx.dc, focus);
        ctx.state.pop_current();
        ctx.dc.variables = saved;
        result
    }

    /// The strings of the atomized value of items.
    fn strings(items: &[Item]) -> Result<Vec<String>, XPathError> {
        let mut atoms = Sequence::new();
        for item in items {
            atomize(item, &mut atoms)?;
        }
        Ok(atoms.iter().map(|a| if let Item::Atomic(a) = a { a.canonical() } else { String::new() }).collect())
    }

    /// An attribute value template's value: each expression's atomized value joined by spaces.
    fn avt(&self, avt: &Avt, ctx: &mut Ctx<'_>) -> Result<String, XPathError> {
        let mut out = String::new();
        for part in &avt.0 {
            match part {
                AvtPart::Text(t) => out.push_str(t),
                AvtPart::Expr(e) => {
                    let value = self.eval(e, ctx)?;
                    out.push_str(&Self::strings(&value)?.join(" "));
                }
            }
        }
        Ok(out)
    }

    /// Simple content's string (section 5.7.2): its strings joined by the separator (a space for select, nothing for
    /// content, when the instruction gives none).
    fn content(&self, content: &Content, ctx: &mut Ctx<'_>) -> Result<String, XPathError> {
        let separator = match &content.separator {
            Some(s) => self.avt(s, ctx)?,
            None if content.select.is_some() => " ".to_owned(),
            None => String::new(),
        };
        Ok(self.value_of_strings(&content.select, &content.body, ctx)?.join(&separator))
    }

    /// A variable's value (section 9.3): select's, or the content's - a temporary tree (document node) without as,
    /// the sequence with it; "" with neither (the empty sequence with as); converted to as (XTTE0570).
    fn value(&self, value: &Value, ctx: &mut Ctx<'_>, code: &str) -> Result<Sequence, XPathError> {
        let v = match (&value.select, &value.as_type) {
            (Some(select), _) => self.eval(select, ctx)?,
            (None, None) if value.body.is_empty() => vec![Item::Atomic(crate::xdm::item::Atomic::string(""))],
            (None, None) => {
                let mut tree = TreeOut::document(&value.base_uri);
                self.body(&value.body, ctx, &mut tree)?;
                vec![Item::Node(NodeRef::root(&tree.finish()?))]
            }
            (None, Some(_)) => {
                let mut items = SequenceOut::default();
                self.body(&value.body, ctx, &mut items)?;
                items.items
            }
        };
        match &value.as_type {
            Some(t) => coerce_argument(v, t).map_err(|e| retyped(e, code)),
            None => Ok(v),
        }
    }

    /// A lexical QName (or URIQualifiedName) made the name of a computed element or attribute (sections 11.2, 11.3):
    /// with namespace given, that URI (and the lexical prefix); else the prefix from bindings - the default namespace
    /// for an unprefixed element name, none for an attribute's. invalid: the code for what is not a QName; unbound:
    /// for a prefix not in scope.
    fn computed_name(lexical: &str, namespace: Option<String>, bindings: &[(String, String)], element: bool, invalid: &str, unbound: &str) -> Result<OutName, XPathError> {
        let text = lexical.trim_matches(xmlchars::is_whitespace);
        if let Some(rest) = text.strip_prefix("Q{")
            && let Some((uri, local)) = rest.split_once('}')
            && xmlchars::is_ncname(local)
        {
            return Ok(OutName { prefix: String::new(), uri: namespace.unwrap_or_else(|| uri.to_owned()), local: local.to_owned() });
        }
        let (prefix, local) = text.split_once(':').unwrap_or(("", text));
        if !xmlchars::is_ncname(local) || (!prefix.is_empty() && !xmlchars::is_ncname(prefix)) {
            return Err(XPathError::new(invalid, format!("\"{text}\" is not a QName")));
        }
        let uri = match namespace {
            Some(uri) => uri,
            None if prefix.is_empty() && !element => String::new(),
            None if prefix == "xml" => crate::xml::XML_NAMESPACE.to_owned(),
            None => match bindings.iter().find(|(p, _)| p == prefix) {
                Some((_, u)) => u.clone(),
                None if prefix.is_empty() => String::new(),
                None => return Err(XPathError::new(unbound, format!("the prefix {prefix} of {text} is not in scope"))),
            },
        };
        Ok(OutName { prefix: prefix.to_owned(), uri, local: local.to_owned() })
    }

    /// The node xsl:copy copies (section 11.9.1): the context item, or select's one item.
    fn copy(&self, select: &Option<Expr>, copy_namespaces: bool, body: &Body, ctx: &mut Ctx<'_>, out: &mut dyn Out) -> Result<(), XPathError> {
        let item = match select {
            Some(s) => match self.eval(s, ctx)?.as_slice() {
                [item] => item.clone(),
                [] => return Ok(()),
                _ => return Err(XPathError::new("XTTE3180", "xsl:copy select gives more than one item")),
            },
            None => ctx.item.clone().ok_or_else(|| XPathError::new("XTTE0945", "xsl:copy has no context item"))?,
        };
        let Item::Node(node) = &item else {
            return out.item(&item);
        };
        match node.kind() {
            NodeKind::Element => {
                let name = OutName { prefix: node.prefix().to_owned(), uri: node.namespace_uri().to_owned(), local: node.local_name().to_owned() };
                let namespaces: Vec<crate::xml::NamespaceDecl> = if copy_namespaces {
                    let names = node.doc.names();
                    crate::tree::in_scope_bindings(&node.doc, node.index)
                        .iter()
                        .map(|b| crate::xml::NamespaceDecl { prefix: names.prefix(b.prefix).to_owned(), uri: names.uri_text(b.uri).to_owned() })
                        .filter(|d| d.prefix != "xml")
                        .collect()
                } else {
                    Vec::new()
                };
                out.start_element(&name, &namespaces)?;
                self.with_focus(item.clone(), ctx, |s, ctx| s.body(body, ctx, out))?;
                out.end_element()
            }
            NodeKind::Document => {
                let mut tree = TreeOut::document(node.doc.base_uri());
                self.with_focus(item.clone(), ctx, |s, ctx| s.body(body, ctx, &mut tree))?;
                out.item(&Item::Node(NodeRef::root(&tree.finish()?)))
            }
            _ => out.copy(node, copy_namespaces),
        }
    }

    /// Runs work with item as the context item (position 1 of 1), the focus restored after.
    fn with_focus<T>(&self, item: Item, ctx: &mut Ctx<'_>, work: impl FnOnce(&Self, &mut Ctx<'_>) -> Result<T, XPathError>) -> Result<T, XPathError> {
        let saved = (ctx.item.replace(item), ctx.position, ctx.size);
        ctx.position = 1;
        ctx.size = 1;
        let result = work(self, ctx);
        (ctx.item, ctx.position, ctx.size) = saved;
        result
    }

    /// xsl:message (section 23.1): its content (a document node, or select's value) kept; with terminate, the
    /// transformation ends with error-code (XTMM9000 by default).
    fn message(&self, value: &Content, terminate: &Option<Avt>, error_code: &Option<Avt>, bindings: &[(String, String)], ctx: &mut Ctx<'_>) -> Result<(), XPathError> {
        let content = match &value.select {
            Some(select) => self.eval(select, ctx)?,
            None => {
                let mut tree = TreeOut::document(&self.stylesheet.base_uri);
                self.body(&value.body, ctx, &mut tree)?;
                vec![Item::Node(NodeRef::root(&tree.finish()?))]
            }
        };
        let stop = match terminate {
            None => false,
            Some(t) => match self.avt(t, ctx)?.trim() {
                "yes" | "true" | "1" => true,
                "no" | "false" | "0" => false,
                other => return Err(XPathError::new("XTDE0030", format!("terminate=\"{other}\" is not yes or no"))),
            },
        };
        let text = content.iter().map(string_value).collect::<Result<Vec<_>, _>>()?.join(" ");
        ctx.messages.push(Message { content, terminate: stop });
        if !stop {
            return Ok(());
        }
        let (code, namespace) = match error_code {
            None => ("XTMM9000".to_owned(), ERR_NAMESPACE.to_owned()),
            Some(c) => {
                let name = Self::computed_name(&self.avt(c, ctx)?, None, bindings, false, "XTDE1310", "XTDE1310")?;
                (name.local, name.uri)
            }
        };
        let mut e = XPathError::new(code, format!("xsl:message terminated the transformation: {text}"));
        e.code_namespace = namespace;
        Err(e)
    }

    /// The strings xsl:value-of joins (section 11.4.2): select's atomized value; or the sequence constructor's
    /// result, its adjacent text nodes merged and zero-length ones removed, each item atomized.
    fn value_of_strings(&self, select: &Option<Expr>, body: &Body, ctx: &mut Ctx<'_>) -> Result<Vec<String>, XPathError> {
        if let Some(select) = select {
            let value = self.eval(select, ctx)?;
            return Self::strings(&value);
        }
        let mut items = SequenceOut::default();
        self.body(body, ctx, &mut items)?;
        let mut out: Vec<String> = Vec::new();
        let mut text: Option<String> = None;
        for item in &items.items {
            match item {
                Item::Node(n) if n.kind() == NodeKind::Text => text.get_or_insert_with(String::new).push_str(&n.string_value()),
                _ => {
                    if let Some(t) = text.take().filter(|t| !t.is_empty()) {
                        out.push(t);
                    }
                    out.extend(Self::strings(std::slice::from_ref(item))?);
                }
            }
        }
        if let Some(t) = text.filter(|t| !t.is_empty()) {
            out.push(t);
        }
        Ok(out)
    }

    /// Evaluates the sequence constructor body, writing to out.
    fn body(&self, body: &[Instr], ctx: &mut Ctx<'_>, out: &mut dyn Out) -> Result<(), XPathError> {
        for instruction in body {
            ctx.dc.tick()?;
            match instruction {
                Instr::Text(t) => out.text(t)?,
                Instr::TextTemplate(avt) => {
                    let text = self.avt(avt, ctx)?;
                    out.text(&text)?;
                }
                Instr::Sequence(e) => {
                    for item in self.eval(e, ctx)? {
                        out.item(&item)?;
                    }
                }
                Instr::ValueOf(content) => {
                    let text = self.content(content, ctx)?;
                    out.text(&text)?;
                }
                Instr::If { test, body } => {
                    if effective_boolean_value(&self.eval(test, ctx)?)? {
                        self.body(body, ctx, out)?;
                    }
                }
                Instr::Choose { whens, otherwise } => {
                    let mut chosen = otherwise.as_ref();
                    for (test, body) in whens {
                        if effective_boolean_value(&self.eval(test, ctx)?)? {
                            chosen = Some(body);
                            break;
                        }
                    }
                    if let Some(body) = chosen {
                        self.body(body, ctx, out)?;
                    }
                }
                Instr::ForEach { select, body } => {
                    let items = self.eval(select, ctx)?;
                    let size = items.len();
                    // The focus changes: there is no current template rule inside (section 6.8).
                    let saved = (ctx.item.take(), ctx.position, ctx.size, ctx.rule.take());
                    let mut result = Ok(());
                    for (i, item) in items.into_iter().enumerate() {
                        ctx.item = Some(item);
                        ctx.position = i + 1;
                        ctx.size = size;
                        result = ctx.dc.tick().and_then(|()| self.body(body, ctx, out));
                        if result.is_err() {
                            break;
                        }
                    }
                    (ctx.item, ctx.position, ctx.size, ctx.rule) = saved;
                    result?;
                }
                Instr::Variable { slot, value } => {
                    let v = self.value(value, ctx, "XTTE0570")?;
                    ctx.frame[*slot] = v;
                }
                Instr::CopyOf { select, copy_namespaces } => {
                    for item in self.eval(select, ctx)? {
                        match &item {
                            Item::Node(n) => out.copy(n, *copy_namespaces)?,
                            _ => out.item(&item)?,
                        }
                    }
                }
                Instr::Copy { select, copy_namespaces, body } => {
                    // With select, the focus changes: there is no current template rule inside (section 6.8).
                    let rule = ctx.rule;
                    if select.is_some() {
                        ctx.rule = None;
                    }
                    let result = self.copy(select, *copy_namespaces, body, ctx, out);
                    ctx.rule = rule;
                    result?;
                }
                Instr::ApplyTemplates { select, mode, params } => {
                    let items = self.eval(select, ctx)?;
                    let mode = match mode {
                        ModeRef::Current => ctx.mode,
                        ModeRef::Mode(m) => *m,
                    };
                    let (normal, tunnel) = self.passed(params, ctx)?;
                    self.apply(items, mode, &normal, &tunnel, ctx, out)?;
                }
                Instr::CallTemplate { template, params } => {
                    let (normal, tunnel) = self.passed(params, ctx)?;
                    self.invoke(&self.stylesheet.templates[*template], &normal, tunnel, ctx, out)?;
                }
                Instr::NextMatch { params } => {
                    let Some((mode, place)) = ctx.rule else {
                        return Err(XPathError::new("XTDE0560", "xsl:next-match is evaluated where there is no current template rule"));
                    };
                    let (normal, tunnel) = self.passed(params, ctx)?;
                    self.apply_one(mode, place + 1, &normal, &tunnel, ctx, out)?;
                }
                Instr::ComputedElement { name, namespace, bindings, body } => {
                    let lexical = self.avt(name, ctx)?;
                    let namespace = namespace.as_ref().map(|n| self.avt(n, ctx)).transpose()?;
                    let name = Self::computed_name(&lexical, namespace, bindings, true, "XTDE0820", "XTDE0830")?;
                    out.start_element(&name, &[])?;
                    self.body(body, ctx, out)?;
                    out.end_element()?;
                }
                Instr::ComputedAttribute { name, namespace, bindings, value } => {
                    let lexical = self.avt(name, ctx)?;
                    let namespace = namespace.as_ref().map(|n| self.avt(n, ctx)).transpose()?;
                    if namespace.is_none() && lexical.trim() == "xmlns" {
                        return Err(XPathError::new("XTDE0855", "an attribute cannot be named xmlns"));
                    }
                    let name = Self::computed_name(&lexical, namespace, bindings, false, "XTDE0850", "XTDE0860")?;
                    let text = self.content(value, ctx)?;
                    out.attribute(&name, &text)?;
                }
                Instr::Comment(value) => {
                    let text = self.content(value, ctx)?;
                    // A space after each '-' that another '-' follows or that ends the comment (section 11.6).
                    let chars: Vec<char> = text.chars().collect();
                    let mut fixed = String::with_capacity(text.len());
                    for (i, c) in chars.iter().enumerate() {
                        fixed.push(*c);
                        if *c == '-' && chars.get(i + 1).is_none_or(|n| *n == '-') {
                            fixed.push(' ');
                        }
                    }
                    out.comment(&fixed)?;
                }
                Instr::ProcessingInstruction { name, value } => {
                    let target = self.avt(name, ctx)?.trim_matches(xmlchars::is_whitespace).to_owned();
                    if !xmlchars::is_ncname(&target) || target.eq_ignore_ascii_case("xml") {
                        return Err(XPathError::new("XTDE0890", format!("\"{target}\" cannot name a processing instruction")));
                    }
                    let text = self.content(value, ctx)?;
                    let data = text.trim_start_matches(xmlchars::is_whitespace).replace("?>", "? >");
                    out.processing_instruction(&target, &data)?;
                }
                Instr::Namespace { name, value } => {
                    let prefix = self.avt(name, ctx)?.trim_matches(xmlchars::is_whitespace).to_owned();
                    let uri = self.content(value, ctx)?;
                    if !(prefix.is_empty() || xmlchars::is_ncname(&prefix)) || prefix == "xmlns" {
                        return Err(XPathError::new("XTDE0920", format!("\"{prefix}\" cannot be a namespace prefix")));
                    }
                    if uri.is_empty() {
                        return Err(XPathError::new("XTDE0930", "a namespace node needs a URI"));
                    }
                    if (prefix == "xml") != (uri == crate::xml::XML_NAMESPACE) {
                        return Err(XPathError::new("XTDE0925", "the prefix xml and the XML namespace go only together"));
                    }
                    out.namespace(&prefix, &uri)?;
                }
                Instr::Document(body) => {
                    let mut tree = TreeOut::document(&self.stylesheet.base_uri);
                    self.body(body, ctx, &mut tree)?;
                    out.item(&Item::Node(NodeRef::root(&tree.finish()?)))?;
                }
                Instr::Message { value, terminate, error_code, bindings } => self.message(value, terminate, error_code, bindings, ctx)?,
                Instr::Element { name, namespaces, attributes, body } => {
                    out.start_element(name, namespaces)?;
                    for (attribute, value) in attributes {
                        let value = self.avt(value, ctx)?;
                        out.attribute(attribute, &value)?;
                    }
                    self.body(body, ctx, out)?;
                    out.end_element()?;
                }
            }
        }
        Ok(())
    }
}
