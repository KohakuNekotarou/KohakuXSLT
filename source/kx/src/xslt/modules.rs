//! Stylesheet modules (XSLT 3.0 section 3.11): the main module and the ones xsl:include and xsl:import bring in,
//! walked without recursion into stylesheet levels. An included module's declarations go into the including level,
//! in place of the xsl:include (declaration order); an imported module's level is a child of the importing one.
//! Import precedence is the levels' post-order number (a level after its children): a level's descendants have the
//! numbers low..precedence, which is what xsl:apply-imports looks in.

use std::collections::HashSet;
use std::sync::Arc;

use super::XSLT_NAMESPACE;
use super::compile::{Compiler, child_nodes, not_yet, static_error};
use crate::core::error::XPathError;
use crate::tree::{Document, NodeKind};
use crate::xpath::resources::Resources;

/// A stylesheet module: its document and base URI.
pub(crate) struct Module {
    pub(crate) doc: Arc<Document>,
    pub(crate) base_uri: String,
}

/// A declaration to compile (or a top-level text node): its module and node, its level's import precedence and the
/// lowest precedence of the levels below it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Decl {
    pub(crate) module: usize,
    pub(crate) element: u32,
    pub(crate) precedence: u32,
    pub(crate) low: u32,
    /// The element is a simplified stylesheet module's literal result element: a template rule match="/".
    pub(crate) simplified: bool,
}

/// A module being walked: its top-level nodes, the next to look at, its level, whether it began that level, and its
/// URI (the modules on the walk's stack are the ones a cycle would come back to).
struct Frame {
    module: usize,
    nodes: Vec<u32>,
    next: usize,
    level: usize,
    begins_level: bool,
    uri: String,
}

struct Level {
    low: u32,
    precedence: u32,
    /// (module, node, simplified)
    decls: Vec<(usize, u32, bool)>,
}

impl Compiler {
    /// Makes module m the one being read.
    pub(super) fn enter(&mut self, m: usize) {
        if self.module != m || !Arc::ptr_eq(&self.doc, &self.modules[m].doc) {
            self.module = m;
            self.doc = self.modules[m].doc.clone();
            self.base_uri.clone_from(&self.modules[m].base_uri);
        }
    }

    /// The root element of module m, an xsl:stylesheet or xsl:transform, and whether it is rather a simplified
    /// stylesheet module's literal result element (with xsl:version); XTSE0165 for a document that is no stylesheet
    /// module.
    fn module_root(&self, m: usize) -> Result<(u32, bool), XPathError> {
        let doc = &self.modules[m].doc;
        let Some(root) = child_nodes(doc, 0).into_iter().find(|&n| doc.kind_of(n) == NodeKind::Element) else {
            return Err(static_error("XTSE0165", format!("{} holds no stylesheet module", self.modules[m].base_uri)));
        };
        let n = doc.name_of(root);
        let (uri, local) = (doc.names().uri(n.fp), doc.names().local(n.fp));
        if uri == XSLT_NAMESPACE && (local == "stylesheet" || local == "transform") {
            return Ok((root, false));
        }
        let first = doc.first_attribute_of(root);
        let simplified = (first..first + doc.attribute_count_of(root)).any(|a| {
            let an = doc.attribute_name(a);
            doc.names().uri(an.fp) == XSLT_NAMESPACE && doc.names().local(an.fp) == "version"
        });
        if simplified {
            return Ok((root, true));
        }
        Err(static_error("XTSE0165", format!("{} is not a stylesheet module", self.modules[m].base_uri)))
    }

    /// The declarations of the stylesheet whose main module (module 0) has the root element root, in the order they
    /// compile: the levels by import precedence, lowest first; each level's in declaration order. Each module read
    /// has its attributes checked and its [xsl:]use-when applied first. XTSE0180 for a module that includes itself,
    /// XTSE0210 for one that imports itself, XTSE0165 for one that cannot be read.
    pub(super) fn collect(&mut self, root: u32, resources: &Resources) -> Result<Vec<Decl>, XPathError> {
        self.enter(0);
        if self.attribute(root, "version").is_none() {
            return Err(static_error("XTSE0010", format!("xsl:{} needs a version attribute", self.name(root).1)));
        }
        let mut levels = vec![Level { low: 0, precedence: 0, decls: Vec::new() }];
        let mut counter = 0;
        let mut stack = vec![Frame { module: 0, nodes: self.children(root), next: 0, level: 0, begins_level: true, uri: self.modules[0].base_uri.clone() }];
        while let Some(top) = stack.last_mut() {
            if top.next >= top.nodes.len() {
                if top.begins_level {
                    levels[top.level].precedence = counter;
                    counter += 1;
                }
                stack.pop();
                continue;
            }
            let (m, node, level) = (top.module, top.nodes[top.next], top.level);
            top.next += 1;
            self.enter(m);
            let kind = match self.name(node) {
                (XSLT_NAMESPACE, "include") if self.doc.kind_of(node) == NodeKind::Element => "include",
                (XSLT_NAMESPACE, "import") if self.doc.kind_of(node) == NodeKind::Element => "import",
                _ => {
                    levels[level].decls.push((m, node, false));
                    continue;
                }
            };
            let Some(href) = self.owned(node, "href") else {
                return Err(static_error("XTSE0010", format!("xsl:{kind} needs an href attribute")));
            };
            let base = self.element_base_uri(node);
            let href = href.trim();
            let uri = if crate::core::uri::is_absolute(href) || base.is_empty() {
                href.to_owned()
            } else {
                crate::core::uri::resolve_reference(href, &base).unwrap_or_else(|| href.to_owned())
            };
            if uri.contains('#') {
                return Err(not_yet("a module named by a fragment identifier"));
            }
            if stack.iter().any(|f| f.uri == uri) {
                return Err(if kind == "include" {
                    static_error("XTSE0180", format!("{uri} includes itself"))
                } else {
                    static_error("XTSE0210", format!("{uri} imports itself"))
                });
            }
            let doc = resources.load_document(&uri, &base).map_err(|why| static_error("XTSE0165", format!("the module {uri} cannot be read: {why}")))?;
            self.modules.push(Module { doc, base_uri: uri.clone() });
            self.excluded.push(HashSet::new());
            let n = self.modules.len() - 1;
            self.enter(n);
            let (module_root, simplified) = self.module_root(n)?;
            self.check_attributes(module_root)?;
            let nodes = if simplified {
                // The module is one template rule (section 3.8): it goes into its level as a declaration.
                if !self.excluded[n].contains(&module_root) {
                    let target = if kind == "include" { level } else { levels.len() };
                    if kind == "import" {
                        levels.push(Level { low: counter, precedence: counter, decls: vec![(n, module_root, true)] });
                        counter += 1;
                    } else {
                        levels[target].decls.push((n, module_root, true));
                    }
                } else if kind == "import" {
                    levels.push(Level { low: counter, precedence: counter, decls: Vec::new() });
                    counter += 1;
                }
                continue;
            } else {
                if self.attribute(module_root, "version").is_none() {
                    return Err(static_error("XTSE0010", format!("the module {uri} needs a version attribute")));
                }
                self.children(module_root)
            };
            let (level, begins_level) = if kind == "include" {
                (level, false)
            } else {
                levels.push(Level { low: counter, precedence: 0, decls: Vec::new() });
                (levels.len() - 1, true)
            };
            stack.push(Frame { module: n, nodes, next: 0, level, begins_level, uri });
        }
        let mut order: Vec<usize> = (0..levels.len()).collect();
        order.sort_by_key(|&l| levels[l].precedence);
        Ok(order
            .into_iter()
            .flat_map(|l| {
                let (precedence, low) = (levels[l].precedence, levels[l].low);
                levels[l].decls.iter().map(move |&(module, element, simplified)| Decl { module, element, precedence, low, simplified })
            })
            .collect())
    }
}
