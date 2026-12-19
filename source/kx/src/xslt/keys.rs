//! Keys (XSLT 3.0 section 20.2): the xsl:key declarations compiled into keys, and for each key and tree an index made
//! on first use - one walk over the tree, each node's key values evaluated once - in which fn:key looks values up by
//! the buckets of super::group (a value compared with the values of its own bucket only).

use std::collections::HashMap;
use std::sync::Arc;

use super::compile::{Compiler, static_error};
use super::eval::{Ctx, Transformer};
use super::group::{BucketKey, atomized_keys, group_bucket, key_bytes};
use super::instructions::{Body, Expr};
use super::out::SequenceOut;
use super::patterns::Pattern;
use crate::collation::{CODEPOINT, Collation, HTML_ASCII_CASE_INSENSITIVE, UCA};
use crate::core::error::XPathError;
use crate::core::xmlchars;
use crate::tree::{Axis, NodeKind, NodeRef, iterate_axis};
use crate::xdm::deep_equal::atomic_equal;
use crate::xdm::item::{Atomic, Item, QNameValue, Sequence};
use crate::xpath::expr_path::tree_node_key;

/// A key (section 20.2.1): the xsl:key declarations of one name.
pub(crate) struct KeyDef {
    /// The package it is declared in, by its number among the packages of the stylesheet: a key is local to its
    /// package (section 3.5.5).
    pub instance: usize,
    pub name: QNameValue,
    pub parts: Vec<KeyPart>,
    pub composite: bool,
    /// The collation's absolute URI.
    pub collation: String,
    /// The key is processed in backwards compatible mode (section 20.2.2: one of its declarations has XSLT 1.0
    /// behavior, and it is not composite): its key values, and the values asked for, are cast to strings.
    pub strings: bool,
}

/// One xsl:key declaration: its match pattern and its key specifier (use, or the content), which sees its own local
/// variables (a frame of frame_size slots) and the global ones.
pub(crate) struct KeyPart {
    pub patterns: Vec<Pattern>,
    pub use_expr: Option<Expr>,
    pub body: Body,
    pub frame_size: usize,
}

/// A key's index of one tree: each key value (one value, or with composite a sequence) in its bucket with the number
/// of its node, and the nodes in document order.
pub(crate) struct KeyIndex {
    buckets: HashMap<Vec<BucketKey>, Vec<(Vec<Atomic>, usize)>>,
    nodes: Vec<NodeRef>,
    composite: bool,
    collation: Arc<Collation>,
}

impl KeyIndex {
    /// The nodes with a key value equal (eq) to one of values - with composite, the nodes whose key value is
    /// deep-equal to values - in document order, each once (section 20.2.2). Values that do not compare are not equal.
    pub(crate) fn lookup(&self, values: &[Atomic], implicit_timezone: i16) -> Result<Vec<NodeRef>, XPathError> {
        let mut found = Vec::new();
        let mut look = |key: &[Atomic], nan_equal: bool| -> Result<(), XPathError> {
            let bucket = key.iter().map(|a| group_bucket(a, implicit_timezone, &self.collation)).collect::<Result<Vec<_>, _>>()?;
            for (k, n) in self.buckets.get(&bucket).into_iter().flatten() {
                if k.len() == key.len() && k.iter().zip(key).all(|(x, y)| atomic_equal(x, y, nan_equal, implicit_timezone, &self.collation)) {
                    found.push(*n);
                }
            }
            Ok(())
        };
        if self.composite {
            look(values, true)?;
        } else {
            for v in values {
                look(std::slice::from_ref(v), false)?;
            }
        }
        found.sort_unstable();
        found.dedup();
        Ok(found.into_iter().map(|n| self.nodes[n].clone()).collect())
    }
}

/// Whether the collation URI is one this processor knows.
fn known_collation(uri: &str) -> bool {
    uri == CODEPOINT || uri == HTML_ASCII_CASE_INSENSITIVE || uri.starts_with(UCA)
}

impl Compiler {
    /// An xsl:key declaration (section 20.2.1): its name, its match pattern, and use or content - one of the two
    /// (XTSE1205); collation a URI this processor knows (XTSE1210), resolved against the element's base URI, else the
    /// default collation. The declarations of a name become one key (Compiler::keys).
    pub(super) fn key_declaration(&mut self, e: u32) -> Result<(), XPathError> {
        let name = self.required_name(e)?;
        self.scope.clear();
        self.frame_size = 0;
        let Some(text) = self.owned(e, "match") else {
            return Err(static_error("XTSE0010", "xsl:key needs a match attribute"));
        };
        let patterns = self.pattern(e, &text)?;
        let use_expr = self.optional_xpath(e, "use")?;
        let body = self.body(e)?;
        if use_expr.is_some() != body.is_empty() {
            return Err(static_error("XTSE1205", "an xsl:key has a use attribute or content: one of the two"));
        }
        let composite = self.yes_no(e, "composite", false)?;
        let collation = match self.owned(e, "collation") {
            Some(uri) => {
                let uri = uri.trim_matches(xmlchars::is_whitespace).to_owned();
                let base = self.element_base_uri(e);
                let uri = if crate::core::uri::is_absolute(&uri) || base.is_empty() { uri } else { crate::core::uri::resolve_reference(&uri, &base).unwrap_or(uri) };
                if !known_collation(&uri) {
                    return Err(static_error("XTSE1210", format!("collation=\"{uri}\" is not a collation this processor knows")));
                }
                uri
            }
            None => self.static_context(e)?.default_collation,
        };
        let part = KeyPart { patterns, use_expr, body, frame_size: self.frame_size };
        self.key_parts.push((name, composite, collation, self.version_1_0(e), part));
        Ok(())
    }

    /// The keys: the declarations of each name, in declaration order, with one collation (XTSE1220) and one value
    /// of composite (XTSE1222).
    pub(super) fn keys(&mut self) -> Result<Vec<KeyDef>, XPathError> {
        let mut keys: Vec<KeyDef> = Vec::new();
        for (name, composite, collation, backwards, part) in std::mem::take(&mut self.key_parts) {
            let strings = backwards && !composite;
            match keys.iter_mut().find(|k| k.name.uri == name.uri && k.name.local == name.local) {
                Some(k) if k.collation != collation => return Err(static_error("XTSE1220", format!("the xsl:key declarations named {} have different collations", name.local))),
                Some(k) if k.composite != composite => return Err(static_error("XTSE1222", format!("the xsl:key declarations named {} differ in composite", name.local))),
                Some(k) => {
                    k.strings |= strings;
                    k.parts.push(part);
                }
                None => keys.push(KeyDef { instance: self.instance, name, parts: vec![part], composite, collation, strings }),
            }
        }
        Ok(keys)
    }
}

/// values, each cast to xs:string: the values of a key processed in backwards compatible mode (section 20.2.2).
pub(super) fn as_strings(values: Vec<Atomic>) -> Vec<Atomic> {
    values.into_iter().map(|a| if a.ty() == crate::xdm::types::Type::String { a } else { Atomic::string(a.canonical()) }).collect()
}

/// The nodes of the tree under root in document order, each element's namespace nodes (when namespaces says so: only
/// a key whose pattern can match one walks them) and attributes right after it.
fn tree_nodes(root: &NodeRef, namespaces: bool) -> impl Iterator<Item = NodeRef> {
    iterate_axis(root, Axis::DescendantOrSelf).flat_map(move |n| {
        let mut after: Vec<NodeRef> = Vec::new();
        if n.kind() == NodeKind::Element {
            if namespaces {
                after.extend(iterate_axis(&n, Axis::Namespace));
            }
            after.extend(iterate_axis(&n, Axis::Attribute));
        }
        std::iter::once(n).chain(after)
    })
}

impl Transformer {
    /// Key k's index of the tree whose root is root, made on first use; XTDE0640 when making it needs it (a key whose
    /// pattern or key specifier calls key() on itself).
    pub(super) fn key_index(&self, k: usize, root: &NodeRef, ctx: &mut Ctx<'_>) -> Result<Arc<KeyIndex>, XPathError> {
        let id = (k, tree_node_key(root));
        if let Some(index) = ctx.state.begin_key(id)? {
            return Ok(index);
        }
        let result = self.make_key_index(k, root, ctx);
        ctx.state.end_key(id, result.as_ref().ok().cloned());
        result
    }

    /// Section 20.2.2: each node of the tree matched against each declaration's pattern; for one that matches, its key
    /// specifier evaluated with it as a singleton focus - no current template rule, the default mode, no current group
    /// or captured substrings - and each value (or the composite one) put in its bucket.
    fn make_key_index(&self, k: usize, root: &NodeRef, ctx: &mut Ctx<'_>) -> Result<Arc<KeyIndex>, XPathError> {
        let key = &self.stylesheet.keys[k];
        let tz = ctx.dc.implicit_timezone;
        let collation = ctx.dc.collation(&key.collation)?;
        let mut buckets: HashMap<Vec<BucketKey>, Vec<(Vec<Atomic>, usize)>> = HashMap::new();
        let mut nodes = Vec::new();
        let saved = (ctx.item.take(), ctx.position, ctx.size, ctx.rule.take(), ctx.mode, std::mem::take(&mut ctx.frame), std::mem::replace(&mut ctx.tunnel, Arc::new(Vec::new())));
        ctx.mode = self.stylesheet.default_mode;
        let namespaces = key.parts.iter().flat_map(|p| &p.patterns).any(Pattern::may_match_namespace);
        let result = self.outside(ctx, |s, ctx| {
            for node in tree_nodes(root, namespaces) {
                ctx.dc.tick()?;
                let item = Item::Node(node.clone());
                let mut matched = false;
                for part in &key.parts {
                    if !s.patterns_match(&part.patterns, &item, ctx)? {
                        continue;
                    }
                    let mut values = s.key_values(part, item.clone(), ctx)?;
                    if key.strings {
                        values = as_strings(values);
                    }
                    let values = if key.composite { vec![values] } else { values.into_iter().map(|v| vec![v]).collect() };
                    for value in values {
                        ctx.dc.charge(key_bytes(&value))?;
                        let bucket = value.iter().map(|a| group_bucket(a, tz, &collation)).collect::<Result<Vec<_>, _>>()?;
                        buckets.entry(bucket).or_default().push((value, nodes.len()));
                    }
                    matched = true;
                }
                if matched {
                    nodes.push(node);
                }
            }
            Ok(())
        });
        (ctx.item, ctx.position, ctx.size, ctx.rule, ctx.mode, ctx.frame, ctx.tunnel) = saved;
        result?;
        Ok(Arc::new(KeyIndex { buckets, nodes, composite: key.composite, collation }))
    }

    /// The key values part's key specifier gives node: atomized, xs:untypedAtomic values cast to xs:string.
    fn key_values(&self, part: &KeyPart, node: Item, ctx: &mut Ctx<'_>) -> Result<Vec<Atomic>, XPathError> {
        let frame = std::mem::replace(&mut ctx.frame, vec![Sequence::new(); part.frame_size]);
        let value = self.with_focus(node, ctx, |s, ctx| match &part.use_expr {
            Some(e) => s.eval(e, ctx),
            None => {
                let mut items = SequenceOut::new(&ctx.dc.meter());
                s.body(&part.body, ctx, &mut items)?;
                Ok(items.items)
            }
        });
        ctx.frame = frame;
        atomized_keys(&value?)
    }
}
