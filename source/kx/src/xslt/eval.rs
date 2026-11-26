//! Running a stylesheet (XSLT 3.0 section 2.3): the transformation's state, and the instructions evaluated against
//! an Out. The evaluations of one transformation share one current dateTime, one deadline and one count of work
//! (DynamicContext::begin_outer).

use std::sync::Arc;

use super::instructions::{Avt, AvtPart, Body, Content, Expr, Instr, OutName, Stylesheet, Template, Value, VarRef};
use super::out::{Out, SequenceOut, TreeOut};
use crate::core::error::XPathError;
use crate::serialize::{Method, serialize};
use crate::tree::{NodeKind, NodeRef};
use crate::core::xmlchars;
use crate::xdm::item::{Item, QNameValue, Sequence, atomize, effective_boolean_value, string_value};
use crate::xpath::sequence_types::coerce_argument;
use crate::xpath::{DynamicContext, Focus, evaluate_with_focus};

const ERR_NAMESPACE: &str = "http://www.w3.org/2005/xqt-errors";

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
}

impl Transformer {
    pub fn new(stylesheet: Arc<Stylesheet>) -> Self {
        Self { stylesheet, global_context_item: None, params: Vec::new(), initial: Initial::Default }
    }

    /// Runs the transformation in dc.
    pub fn run(&self, dc: &mut DynamicContext) -> Result<Results, XPathError> {
        dc.begin_outer()?;
        let result = self.start(dc);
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

    fn initial_template(&self) -> Result<&Template, XPathError> {
        let s = &self.stylesheet;
        match &self.initial {
            Initial::Template(name) => s.named(name).ok_or_else(|| XPathError::new("XTDE0040", format!("the stylesheet has no template named {}", name.local))),
            Initial::Default => {
                let initial = QNameValue { prefix: "xsl".into(), uri: super::XSLT_NAMESPACE.into(), local: "initial-template".into() };
                if let Some(t) = s.named(&initial) {
                    return Ok(t);
                }
                match s.simplified {
                    Some(i) => Ok(&s.templates[i]),
                    None => Err(XPathError::new("KXNI0001", "template rules (applying templates to the global context item) are not implemented yet")),
                }
            }
        }
    }

    fn start(&self, dc: &mut DynamicContext) -> Result<Results, XPathError> {
        let template = self.initial_template()?;
        let mut ctx = Ctx { dc, frame: vec![Sequence::new(); template.frame_size], item: self.global_context_item.clone(), position: 1, size: 1, messages: Vec::new() };
        let mut out = TreeOut::document(&self.stylesheet.base_uri);
        self.body(&template.body, &mut ctx, &mut out)?;
        let doc = out.finish()?;
        Ok(Results { principal: vec![Item::Node(NodeRef::root(&doc))], messages: ctx.messages })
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
        let result = evaluate_with_focus(&expr.xpath, ctx.dc, focus);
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
    fn value(&self, value: &Value, ctx: &mut Ctx<'_>) -> Result<Sequence, XPathError> {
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
            Some(t) => coerce_argument(v, t).map_err(|e| if e.code == "XPTY0004" { XPathError::new("XTTE0570", e.message) } else { e }),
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
                    let saved = (ctx.item.take(), ctx.position, ctx.size);
                    let mut result = Ok(());
                    for (i, item) in items.into_iter().enumerate() {
                        ctx.item = Some(item);
                        ctx.position = i + 1;
                        ctx.size = size;
                        result = self.body(body, ctx, out);
                        if result.is_err() {
                            break;
                        }
                    }
                    (ctx.item, ctx.position, ctx.size) = saved;
                    result?;
                }
                Instr::Variable { slot, value } => {
                    let v = self.value(value, ctx)?;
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
                Instr::Copy { select, copy_namespaces, body } => self.copy(select, *copy_namespaces, body, ctx, out)?,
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
