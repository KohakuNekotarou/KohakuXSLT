//! Whitespace stripping (XSLT 3.0 section 4.4.2): which elements' whitespace text nodes xsl:strip-space and
//! xsl:preserve-space strip, and the documents a transformation reads copied without them.

use std::collections::HashMap;
use std::sync::Arc;

use crate::tree::{Document, NodeKind};
use crate::xml::XML_NAMESPACE;

/// One name test of an xsl:strip-space or xsl:preserve-space declaration.
pub(crate) struct SpaceRule {
    /// The namespace URI the test asks for (None: any).
    pub uri: Option<String>,
    /// The local name the test asks for (None: any).
    pub local: Option<String>,
    /// The test's default priority: a name 0, p:* and *:local -0.25, * -0.5 (as a pattern's, section 6.5).
    pub priority: f64,
    pub precedence: u32,
    /// xsl:strip-space (else xsl:preserve-space).
    pub strip: bool,
}

impl SpaceRule {
    fn matches(&self, uri: &str, local: &str) -> bool {
        self.uri.as_deref().is_none_or(|u| u == uri) && self.local.as_deref().is_none_or(|l| l == local)
    }
}

/// The name tests of a stylesheet's xsl:strip-space and xsl:preserve-space declarations, in declaration order.
#[derive(Default)]
pub(crate) struct SpaceRules {
    pub rules: Vec<SpaceRule>,
}

impl SpaceRules {
    /// Whether any element's whitespace text nodes may be stripped.
    pub(crate) fn strips_any(&self) -> bool {
        self.rules.iter().any(|r| r.strip)
    }

    /// Whether the whitespace text nodes of an element named {uri}local are stripped: the best matching test is an
    /// xsl:strip-space's - the highest import precedence, then priority, then the last declared.
    pub(crate) fn strips(&self, uri: &str, local: &str) -> bool {
        let mut best: Option<&SpaceRule> = None;
        for r in self.rules.iter().filter(|r| r.matches(uri, local)) {
            best = match best {
                Some(b) if b.precedence > r.precedence || (b.precedence == r.precedence && b.priority > r.priority) => Some(b),
                _ => Some(r),
            };
        }
        best.is_some_and(|r| r.strip)
    }
}

/// A document stripped of whitespace text nodes, and where each node of the original went (NONE: stripped).
pub(crate) type Stripped = (Arc<Document>, Vec<u32>);

/// doc with its whitespace text nodes stripped as rules say (a text node is kept when an xml:space="preserve" is in
/// effect for it, section 4.4.2), and where each of its nodes went; None when nothing is stripped. One pass in
/// document order, the elements open at each node on a list of our own: no tree is too deep.
pub(crate) fn strip(doc: &Arc<Document>, rules: &SpaceRules) -> Option<Stripped> {
    let space = doc.find_name(XML_NAMESPACE, "space");
    let mut keep = vec![true; doc.node_count()];
    let mut stripped = false;
    // The open elements: depth, whether xml:space="preserve" is in effect, whether their name is stripped.
    let mut open: Vec<(u32, bool, bool)> = Vec::new();
    let mut decided: HashMap<u32, bool> = HashMap::new();
    for i in 0..doc.node_count() as u32 {
        let depth = doc.depth_of(i);
        while open.last().is_some_and(|o| o.0 >= depth) {
            open.pop();
        }
        match doc.kind_of(i) {
            NodeKind::Element => {
                let inherited = open.last().is_some_and(|o| o.1);
                let first = doc.first_attribute_of(i);
                let own = (first..first + doc.attribute_count_of(i)).find(|&a| space.is_some_and(|s| doc.attribute_name(a).fp == s)).map(|a| doc.attribute_value(a).trim());
                let preserve = match own {
                    Some("preserve") => true,
                    Some("default") => false,
                    _ => inherited,
                };
                let name = doc.name_of(i);
                let strips = *decided.entry(name.fp).or_insert_with(|| rules.strips(doc.names().uri(name.fp), doc.names().local(name.fp)));
                open.push((depth, preserve, strips));
            }
            NodeKind::Text => {
                if let Some(&(_, preserve, strips)) = open.last()
                    && strips
                    && !preserve
                    && doc.text_of(i).bytes().all(|b| matches!(b, b' ' | b'\t' | b'\n' | b'\r'))
                {
                    keep[i as usize] = false;
                    stripped = true;
                }
            }
            _ => {}
        }
    }
    stripped.then(|| {
        let (copy, place) = doc.without(&keep);
        (Arc::new(copy), place)
    })
}

/// The whitespace stripping of the documents library package instance reads (section 4.4: the rules are a package's,
/// for what a call or an instruction that stands in it reads); None where it strips nothing.
pub(crate) fn library_filter(libraries: &[super::instructions::LibraryLocal], instance: usize) -> Option<crate::xpath::context::DocumentFilter> {
    let space = libraries.iter().find(|l| l.instance == instance)?.space.clone();
    space.strips_any().then(|| Arc::new(move |d: Arc<Document>| strip(&d, &space).map_or(d, |(stripped, _)| stripped)) as _)
}
