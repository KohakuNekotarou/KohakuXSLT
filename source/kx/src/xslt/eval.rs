//! Running a stylesheet (XSLT 3.0 section 2.3): the transformation's state, and the instructions evaluated against
//! an Out. The evaluations of one transformation share one current dateTime, one deadline and one count of work
//! (DynamicContext::begin_outer).

use std::sync::Arc;

use super::instructions::{Avt, AvtPart, Body, Expr, Instr, Stylesheet, Template, VarRef};
use super::out::{Out, SequenceOut, TreeOut};
use crate::core::error::XPathError;
use crate::serialize::{Method, serialize};
use crate::tree::{NodeKind, NodeRef};
use crate::xdm::item::{Item, QNameValue, Sequence, atomize};
use crate::xpath::{DynamicContext, Focus, evaluate_with_focus};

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
        let mut ctx = Ctx { dc, frame: vec![Sequence::new(); template.frame_size], item: self.global_context_item.clone(), position: 1, size: 1 };
        let mut out = TreeOut::document(&self.stylesheet.base_uri);
        self.body(&template.body, &mut ctx, &mut out)?;
        let doc = out.finish()?;
        Ok(Results { principal: vec![Item::Node(NodeRef::root(&doc))], messages: Vec::new() })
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
                Instr::Sequence(e) => {
                    for item in self.eval(e, ctx)? {
                        out.item(&item)?;
                    }
                }
                Instr::ValueOf { select, body, separator } => {
                    let separator = match separator {
                        Some(s) => self.avt(s, ctx)?,
                        None if select.is_some() => " ".to_owned(),
                        None => String::new(),
                    };
                    let strings = self.value_of_strings(select, body, ctx)?;
                    out.text(&strings.join(&separator))?;
                }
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
