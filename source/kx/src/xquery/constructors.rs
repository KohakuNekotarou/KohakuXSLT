//! XQuery 3.1's node constructors (section 3.9): direct and computed. Each writes its node into the tree being built
//! around it (Expr::write), so that a node built inside another is not built apart and copied; evaluated on its own,
//! it builds a tree of its own. Content is built by XQuery's rules (xslt::Rules::XQuery).

use crate::core::error::XPathError;
use crate::core::xmlchars::{is_ncname, is_whitespace};
use std::sync::Arc;

use crate::tree::NodeRef;
use crate::xdm::item::{Atomic, Item, Sequence};
use crate::xdm::types::Type;
use crate::xml::{NamespaceDecl, XML_NAMESPACE, XMLNS_NAMESPACE};
use crate::xpath::DynamicContext;
use crate::xpath::context::Focus;
use crate::xpath::lexer::collapse_whitespace;
use crate::xpath::expr::{Expr, ExprPtr, NamespacesPtr, atomize_into, atomize_optional};
use crate::xslt::{Out, OutName, Rules, SequenceOut, TreeOut};

type R = Result<(), XPathError>;

/// A part of a node's content or of an attribute's value: characters written, a direct constructor (its node built in
/// place), or an expression (its nodes copied).
pub(crate) enum Content {
    Chars(String),
    Node(ExprPtr),
    Expr(ExprPtr),
}

/// A constructor's name: written, or computed (resolved, a string's prefix, in namespaces).
pub(crate) enum NameSpec {
    Fixed(OutName),
    Computed(ExprPtr, NamespacesPtr),
}

/// The atomized value of expr as strings joined by spaces; None for an empty sequence.
fn joined(expr: &dyn Expr, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Option<String>, XPathError> {
    let mut atoms = Vec::new();
    atomize_into(&expr.evaluate(dc, focus)?, &mut atoms)?;
    if atoms.is_empty() {
        return Ok(None);
    }
    let strings: Vec<String> = atoms.iter().filter_map(|a| if let Item::Atomic(a) = a { Some(a.canonical()) } else { None }).collect();
    Ok(Some(strings.join(" ")))
}

/// The parts of a value one after another: an expression's atomized values joined by spaces (sections 3.9.1.1,
/// 3.9.3.2).
fn value_of(parts: &[Content], dc: &mut DynamicContext, focus: Focus<'_>) -> Result<String, XPathError> {
    let mut value = String::new();
    for part in parts {
        match part {
            Content::Chars(text) => value.push_str(text),
            Content::Node(e) | Content::Expr(e) => value.push_str(&joined(e.as_ref(), dc, focus)?.unwrap_or_default()),
        }
    }
    Ok(value)
}

/// A string or untypedAtomic value (those a name or a target may be given as).
fn stringish(a: &Atomic) -> bool {
    a.ty() == Type::UntypedAtomic || a.ty().is_subtype_of(Type::String)
}

/// The single atomic value a name expression gives (XPTY0004 for none or more).
fn single(expr: &dyn Expr, dc: &mut DynamicContext, focus: Focus<'_>, what: &str) -> Result<Atomic, XPathError> {
    atomize_optional(expr.evaluate(dc, focus)?, what)?.ok_or_else(|| XPathError::new("XPTY0004", format!("{what} is an empty sequence")))
}

impl NameSpec {
    /// The name: a computed one from a QName, or a lexical QName resolved (unprefixed: in the default element
    /// namespace for an element, no namespace for an attribute) - XQDY0074 when it cannot be.
    pub(crate) fn name(&self, element: bool, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<OutName, XPathError> {
        let (expr, namespaces) = match self {
            NameSpec::Fixed(name) => return Ok(name.clone()),
            NameSpec::Computed(expr, namespaces) => (expr, namespaces),
        };
        let a = single(expr.as_ref(), dc, focus, "the name")?;
        let mut name = match a.as_qname().filter(|_| a.ty() == Type::QName) {
            Some(q) => OutName { prefix: q.prefix.clone(), uri: q.uri.clone(), local: q.local.clone() },
            None if stringish(&a) => lexical_name(&a.canonical(), element, namespaces)?,
            None => return Err(XPathError::new("XPTY0004", format!("a name is a QName or a string, not xs:{}", a.ty().local_name()))),
        };
        if name.prefix.is_empty() && name.uri == XML_NAMESPACE {
            name.prefix = "xml".into();
        }
        Ok(name)
    }
}

/// A name written as a string: a lexical QName (its prefix resolved in namespaces; unprefixed, in the default element
/// namespace for an element, no namespace for an attribute) or Q{uri}local - XQDY0074 for none of them.
fn lexical_name(text: &str, element: bool, namespaces: &NamespacesPtr) -> Result<OutName, XPathError> {
    let bad = || XPathError::new("XQDY0074", format!("\"{text}\" is not a QName whose prefix is declared"));
    let t = text.trim_matches(is_whitespace);
    if let Some((uri, local)) = t.strip_prefix("Q{").and_then(|rest| rest.split_once('}')) {
        if uri.contains('{') || !is_ncname(local) {
            return Err(bad());
        }
        return Ok(OutName { prefix: String::new(), uri: collapse_whitespace(uri), local: local.to_owned() });
    }
    let (prefix, local) = t.split_once(':').unwrap_or(("", t));
    if !is_ncname(local) || (t.contains(':') && !is_ncname(prefix)) {
        return Err(bad());
    }
    let uri = if prefix.is_empty() && !element { String::new() } else { namespaces.resolve(prefix).ok_or_else(bad)? };
    Ok(OutName { prefix: prefix.to_owned(), uri, local: local.to_owned() })
}

/// An element's name: XQDY0096 for one the xmlns or xml prefix or namespace may not be in (section 3.9.3.1).
pub(crate) fn check_element_name(n: &OutName) -> R {
    if n.prefix == "xmlns" || n.uri == XMLNS_NAMESPACE || ((n.prefix == "xml") != (n.uri == XML_NAMESPACE)) {
        return Err(XPathError::new("XQDY0096", format!("an element cannot be named {}:{} in {}", n.prefix, n.local, n.uri)));
    }
    Ok(())
}

/// An attribute's name: XQDY0044 for xmlns, or one the xml prefix or namespace may not be in (section 3.9.3.2).
pub(crate) fn check_attribute_name(n: &OutName) -> R {
    let xmlns = n.prefix == "xmlns" || n.uri == XMLNS_NAMESPACE || (n.uri.is_empty() && n.local == "xmlns");
    if xmlns || ((n.prefix == "xml") != (n.uri == XML_NAMESPACE)) {
        return Err(XPathError::new("XQDY0044", format!("an attribute cannot be named {}:{} in {}", n.prefix, n.local, n.uri)));
    }
    Ok(())
}

/// Writes content into out: characters as text, a direct constructor's node, each expression's value - its atomic
/// values joined by spaces, apart from the expressions before and after it (section 3.9.1.3). An expression's nodes
/// are copies, which only copy-namespaces other than preserve, inherit (copies) tell from nodes built in place.
fn write_content(content: &[Content], copies: bool, dc: &mut DynamicContext, focus: Focus<'_>, out: &mut dyn Out) -> R {
    for part in content {
        match part {
            Content::Chars(text) => out.text(text)?,
            Content::Node(e) => e.write(dc, focus, out)?,
            Content::Expr(e) => {
                out.text("")?;
                if copies {
                    e.evaluate(dc, focus)?.iter().try_for_each(|item| out.item(item))?;
                } else {
                    e.write(dc, focus, out)?;
                }
            }
        }
    }
    Ok(())
}

/// Whether nodes an expression in content gives are copied apart from those built in place: unless copy-namespaces is
/// preserve, inherit.
fn copies(rules: Rules, inherit: bool) -> bool {
    rules != Rules::XQuery { preserve: true } || !inherit
}

/// The items a write of one node gives on its own: a node without a parent.
fn alone(write: impl FnOnce(&mut SequenceOut) -> R, dc: &DynamicContext) -> Result<Sequence, XPathError> {
    let mut out = SequenceOut::new(&dc.meter());
    write(&mut out)?;
    Ok(out.items)
}

/// The namespaces in scope at which building an element looks at the clock.
const NAMESPACES_PER_CHECK: usize = 256;

/// An element constructor: its name, the namespaces it declares and those of the direct constructors around it, its
/// attributes and content, the static base URI.
pub(crate) struct ElementConstructor {
    pub name: NameSpec,
    pub computed: bool,
    pub namespaces: Arc<[NamespaceDecl]>,
    pub content: Vec<Content>,
    pub base: String,
    pub rules: Rules,
    pub inherit: bool,
    /// A direct constructor in another's content (section 3.9.4): the parent's namespace fixup is not its.
    pub nested: bool,
}

impl Expr for ElementConstructor {
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        let mut tree = TreeOut::parentless_with_base(&self.base, &dc.meter()).with_rules(self.rules);
        self.write(dc, focus, &mut tree)?;
        Ok(vec![Item::Node(NodeRef::node(&tree.finish()?, 0))])
    }

    #[allow(private_interfaces)]
    fn write(&self, dc: &mut DynamicContext, focus: Focus<'_>, out: &mut dyn Out) -> R {
        // An element is a step of work; one with many namespaces in scope, many (namespace fixup looks at each).
        if self.namespaces.len() < NAMESPACES_PER_CHECK { dc.tick()? } else { dc.check_time()? }
        let name = self.name.name(true, dc, focus)?;
        if self.computed {
            check_element_name(&name)?;
        }
        out.start_shared(&name, &self.namespaces)?;
        if !self.inherit {
            out.no_inherit();
        }
        if self.nested {
            out.declared_only();
        }
        write_content(&self.content, copies(self.rules, self.inherit), dc, focus, out)?;
        out.end_element()
    }
}

/// An attribute constructor: its name and its value's parts.
pub(crate) struct AttributeConstructor {
    pub name: NameSpec,
    pub value: Vec<Content>,
}

impl AttributeConstructor {
    fn made(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<(OutName, String), XPathError> {
        let name = self.name.name(false, dc, focus)?;
        check_attribute_name(&name)?;
        Ok((name, value_of(&self.value, dc, focus)?))
    }
}

impl Expr for AttributeConstructor {
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        let (name, value) = self.made(dc, focus)?;
        Ok(vec![Item::Node(TreeOut::parentless_attribute(&name, &value, &dc.meter())?)])
    }

    #[allow(private_interfaces)]
    fn write(&self, dc: &mut DynamicContext, focus: Focus<'_>, out: &mut dyn Out) -> R {
        let (name, value) = self.made(dc, focus)?;
        out.attribute(&name, &value)
    }
}

/// What a text, comment or processing instruction constructor builds.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Leaf {
    Text,
    Comment,
    Pi,
}

/// A text, comment or processing instruction constructor: the target (a processing instruction's), its content
/// (written characters: a direct one's).
pub(crate) struct LeafConstructor {
    pub kind: Leaf,
    pub target: Option<NameSpec>,
    pub content: Vec<Content>,
}

impl LeafConstructor {
    /// The node's target and characters; None for a text constructor whose content is empty (no node).
    fn made(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Option<(String, String)>, XPathError> {
        let text = match self.content.as_slice() {
            [Content::Expr(e)] => joined(e.as_ref(), dc, focus)?,
            parts => Some(value_of(parts, dc, focus)?),
        };
        let text = match (text, self.kind) {
            (None, Leaf::Text) => return Ok(None),
            (text, _) => text.unwrap_or_default(),
        };
        match self.kind {
            Leaf::Text => Ok(Some((String::new(), text))),
            Leaf::Comment if text.contains("--") || text.ends_with('-') => Err(XPathError::new("XQDY0072", "a comment cannot hold '--' or end with '-'")),
            Leaf::Comment => Ok(Some((String::new(), text))),
            Leaf::Pi => {
                let target = self.target(dc, focus)?;
                let data = text.trim_start_matches(is_whitespace);
                if data.contains("?>") {
                    return Err(XPathError::new("XQDY0026", "a processing instruction cannot hold '?>'"));
                }
                Ok(Some((target, data.to_owned())))
            }
        }
    }

    fn target(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<String, XPathError> {
        pi_target(self.target.as_ref(), dc, focus)
    }

    fn put(&self, out: &mut dyn Out, (target, text): (String, String)) -> R {
        match self.kind {
            Leaf::Text => out.text(&text),
            Leaf::Comment => out.comment(&text),
            Leaf::Pi => out.processing_instruction(&target, &text),
        }
    }
}

impl Expr for LeafConstructor {
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        match self.made(dc, focus)? {
            Some(made) => alone(|out| self.put(out, made), dc),
            None => Ok(Sequence::new()),
        }
    }

    #[allow(private_interfaces)]
    fn write(&self, dc: &mut DynamicContext, focus: Focus<'_>, out: &mut dyn Out) -> R {
        match self.made(dc, focus)? {
            Some(made) => self.put(out, made),
            None => Ok(()),
        }
    }
}

/// A computed namespace constructor: its prefix (written, or an expression) and its URI.
pub(crate) struct NamespaceConstructor {
    pub prefix: NameSpec,
    pub uri: Option<ExprPtr>,
}

impl NamespaceConstructor {
    /// The binding (section 3.9.3.7): XQDY0074 for a prefix that is not an NCName, XQDY0101 for one that may not be
    /// made.
    fn made(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<(String, String), XPathError> {
        let prefix = match &self.prefix {
            NameSpec::Fixed(name) => name.local.clone(),
            NameSpec::Computed(expr, _) => match atomize_optional(expr.evaluate(dc, focus)?, "the prefix")? {
                None => String::new(),
                Some(a) if !stringish(&a) => return Err(XPathError::new("XPTY0004", format!("a prefix is an NCName or a string, not xs:{}", a.ty().local_name()))),
                Some(a) => {
                    let p = a.canonical().trim_matches(is_whitespace).to_owned();
                    if !p.is_empty() && !is_ncname(&p) {
                        return Err(XPathError::new("XQDY0074", format!("\"{p}\" is not an NCName")));
                    }
                    p
                }
            },
        };
        let uri = match &self.uri {
            Some(e) => joined(e.as_ref(), dc, focus)?.unwrap_or_default(),
            None => String::new(),
        };
        if prefix == "xmlns" || uri == XMLNS_NAMESPACE || uri.is_empty() || ((prefix == "xml") != (uri == XML_NAMESPACE)) {
            return Err(XPathError::new("XQDY0101", format!("the prefix \"{prefix}\" cannot be bound to \"{uri}\"")));
        }
        Ok((prefix, uri))
    }
}

impl Expr for NamespaceConstructor {
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        let (prefix, uri) = self.made(dc, focus)?;
        Ok(vec![Item::Node(TreeOut::parentless_namespace(&prefix, &uri, &dc.meter())?)])
    }

    #[allow(private_interfaces)]
    fn write(&self, dc: &mut DynamicContext, focus: Focus<'_>, out: &mut dyn Out) -> R {
        let (prefix, uri) = self.made(dc, focus)?;
        out.namespace(&prefix, &uri)
    }
}

/// A document constructor: its content, the static base URI.
pub(crate) struct DocumentConstructor {
    pub content: Vec<Content>,
    pub base: String,
    pub rules: Rules,
    pub inherit: bool,
}

impl Expr for DocumentConstructor {
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        let mut tree = TreeOut::document(&self.base, &dc.meter()).with_rules(self.rules);
        write_content(&self.content, copies(self.rules, self.inherit), dc, focus, &mut tree)?;
        Ok(vec![Item::Node(NodeRef::root(&tree.finish()?))])
    }
}

/// A processing instruction's target: an NCName other than xml (XQDY0041, XQDY0064).
pub(crate) fn pi_target(spec: Option<&NameSpec>, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<String, XPathError> {
    let target = match spec {
        Some(NameSpec::Fixed(name)) => name.local.clone(),
        Some(NameSpec::Computed(expr, _)) => {
            let a = single(expr.as_ref(), dc, focus, "the target")?;
            if !stringish(&a) {
                return Err(XPathError::new("XPTY0004", format!("a target is an NCName or a string, not xs:{}", a.ty().local_name())));
            }
            let t = a.canonical().trim_matches(is_whitespace).to_owned();
            if !is_ncname(&t) {
                return Err(XPathError::new("XQDY0041", format!("\"{t}\" is not an NCName")));
            }
            t
        }
        None => String::new(),
    };
    if target.eq_ignore_ascii_case("xml") {
        return Err(XPathError::new("XQDY0064", "a processing instruction's target cannot be xml"));
    }
    Ok(target)
}
