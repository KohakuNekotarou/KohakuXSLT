//! Stylesheet modules (XSLT 3.0 section 3.11): the main module and the ones xsl:include and xsl:import bring in,
//! walked without recursion into stylesheet levels. An included module's declarations go into the including level,
//! in place of the xsl:include (declaration order); an imported module's level is a child of the importing one.
//! Import precedence is the levels' post-order number (a level after its children): a level's descendants have the
//! numbers low..precedence, which is what xsl:apply-imports looks in.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use super::XSLT_NAMESPACE;
use super::compile::{Compiler, child_nodes, static_error};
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
    /// Whether forwards compatible behavior is in effect at the module's outermost element.
    forwards: bool,
}

struct Level {
    low: u32,
    precedence: u32,
    /// (module, node, simplified)
    decls: Vec<(usize, u32, bool)>,
}

impl Compiler {
    /// The input-type-annotations of the module whose outermost element is root (sections 3.7, 4.4.1): strip, preserve
    /// or unspecified (XTSE0020); XTSE0265 when one module says strip and another preserve (seen: the one said
    /// before). Without type annotations, neither changes anything here.
    fn input_type_annotations(&self, root: u32, seen: &mut Option<String>) -> Result<(), XPathError> {
        match self.attribute(root, "input-type-annotations").map(str::trim) {
            None | Some("unspecified") => Ok(()),
            Some(value @ ("strip" | "preserve")) => match seen {
                Some(earlier) if earlier != value => Err(static_error("XTSE0265", "one stylesheet module says input-type-annotations=\"strip\" and another \"preserve\"")),
                _ => {
                    *seen = Some(value.to_owned());
                    Ok(())
                }
            },
            Some(other) => Err(static_error("XTSE0020", format!("input-type-annotations=\"{other}\" is not strip, preserve or unspecified"))),
        }
    }

    /// Makes module m the one being read.
    pub(super) fn enter(&mut self, m: usize) {
        if self.module != m || !Arc::ptr_eq(&self.doc, &self.modules[m].doc) {
            self.module = m;
            self.module_name = Arc::from(self.modules[m].base_uri.as_str());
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

    /// The top-level nodes of a module whose outermost element is root (none when its use-when excludes it).
    fn top_level(&self, root: u32) -> Vec<u32> {
        if self.excluded[self.module].contains(&root) { Vec::new() } else { child_nodes(&self.doc, root) }
    }

    /// The declarations of the stylesheet whose main module (module 0) has the root element root, in the order they
    /// compile: the levels by import precedence, lowest first; each level's in declaration order. The modules are
    /// walked in stylesheet tree order (section 9.6), each element checked when the walk reaches it - its use-when, its
    /// shadow attributes - and each static variable evaluated there, so a static expression sees the ones before it.
    /// XTSE0180 for a module that includes itself, XTSE0210 for one that imports itself, XTSE0165 for one that cannot
    /// be read; XTSE3450 for static variables of one name, at different import precedences, that are not consistent.
    pub(super) fn collect(&mut self, root: u32, resources: &Resources) -> Result<Vec<Decl>, XPathError> {
        let collected = self.collect_modules(root, resources);
        self.at_declaration(collected)
    }

    fn collect_modules(&mut self, root: u32, resources: &Resources) -> Result<Vec<Decl>, XPathError> {
        self.enter(0);
        self.declaring = Some(self.place_of(root));
        let forwards = self.check_root(root)?;
        if self.attribute(root, "version").is_none() {
            return Err(static_error("XTSE0010", format!("xsl:{} needs a version attribute", self.name(root).1)));
        }
        let mut annotations = None;
        self.input_type_annotations(root, &mut annotations)?;
        let mut levels = vec![Level { low: 0, precedence: 0, decls: Vec::new() }];
        self.level_precedence = vec![None];
        let mut counter = 0;
        let mut stack = vec![Frame { module: 0, nodes: self.top_level(root), next: 0, level: 0, begins_level: true, uri: self.modules[0].base_uri.clone(), forwards }];
        while let Some(top) = stack.last_mut() {
            if top.next >= top.nodes.len() {
                if top.begins_level {
                    levels[top.level].precedence = counter;
                    self.level_precedence[top.level] = Some(counter);
                    counter += 1;
                }
                stack.pop();
                continue;
            }
            let (m, node, level, forwards) = (top.module, top.nodes[top.next], top.level, top.forwards);
            top.next += 1;
            self.enter(m);
            // An xsl:include's or xsl:import's place stays the one for what is wrong with the module it names.
            self.declaring = Some(self.place_of(node));
            if self.doc.kind_of(node) == NodeKind::Element {
                self.check_from(node, forwards)?;
                if self.excluded[m].contains(&node) {
                    continue;
                }
                if self.is_static_declaration(node)? {
                    self.declare_static(node, level)?;
                }
            }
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
            // A fragment identifier names a module embedded in the document (section 3.12); an empty one, nothing.
            let uri = uri.strip_suffix('#').map_or(uri.clone(), str::to_owned);
            let embedded = uri.contains('#');
            if stack.iter().any(|f| f.uri == uri) {
                return Err(if kind == "include" {
                    static_error("XTSE0180", format!("{uri} includes itself"))
                } else {
                    static_error("XTSE0210", format!("{uri} imports itself"))
                });
            }
            let doc = super::embedded::stylesheet_module_at(&uri, &base, resources)?;
            // A module read is made by the compilation.
            self.static_dc.charge(doc.bytes())?;
            let base_uri = if embedded { doc.base_uri().to_owned() } else { uri.clone() };
            self.modules.push(Module { doc, base_uri });
            self.excluded.push(HashSet::new());
            self.shadows.push(HashMap::new());
            self.extensions.push(false);
            let n = self.modules.len() - 1;
            self.enter(n);
            let (module_root, simplified) = self.module_root(n)?;
            if simplified {
                // The module is one template rule (section 3.8): it goes into its level as a declaration.
                self.check_attributes(module_root)?;
                if !self.excluded[n].contains(&module_root) {
                    if kind == "import" {
                        levels.push(Level { low: counter, precedence: counter, decls: vec![(n, module_root, true)] });
                        self.level_precedence.push(Some(counter));
                        counter += 1;
                    } else {
                        levels[level].decls.push((n, module_root, true));
                    }
                } else if kind == "import" {
                    levels.push(Level { low: counter, precedence: counter, decls: Vec::new() });
                    self.level_precedence.push(Some(counter));
                    counter += 1;
                }
                continue;
            }
            let forwards = self.check_root(module_root)?;
            if self.attribute(module_root, "version").is_none() {
                return Err(static_error("XTSE0010", format!("the module {uri} needs a version attribute")));
            }
            self.input_type_annotations(module_root, &mut annotations)?;
            let nodes = self.top_level(module_root);
            let (level, begins_level) = if kind == "include" {
                (level, false)
            } else {
                levels.push(Level { low: counter, precedence: 0, decls: Vec::new() });
                self.level_precedence.push(None);
                (levels.len() - 1, true)
            };
            stack.push(Frame { module: n, nodes, next: 0, level, begins_level, uri, forwards });
        }
        // A static variable declared after one of its name with a lower import precedence is consistent with it
        // (section 9.6): the value used before it is the one used after.
        let mut by_name: HashMap<(String, String), Vec<usize>> = HashMap::new();
        for (i, v) in self.statics.iter().enumerate() {
            let earlier = by_name.entry((v.name.uri.clone(), v.name.local.clone())).or_default();
            for &j in earlier.iter() {
                let w = &self.statics[j];
                if levels[w.level].precedence < levels[v.level].precedence && !Compiler::consistent(w, v)? {
                    return Err(static_error("XTSE3450", format!("the static variables named {} are not consistent", v.name.local)));
                }
            }
            earlier.push(i);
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
