//! Before a schema is translated: its inclusions read in (sch:include, sch:extends with href), its abstract patterns
//! and abstract rules expanded, and the patterns the phase makes active chosen. What is not a schema the translation
//! can trust is an error here, with the file and line it is in.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use super::model::{El, Kid, XML_NAMESPACE, document_element};
use super::{Files, SCHEMATRON_NAMESPACE as SCH};
use crate::core::error::XPathError;
use crate::core::uri::resolve_reference;
use crate::core::xmlchars::is_name_char;
use crate::tree::Document;

/// How deep inclusions may nest, and how many files one schema may read: past either is an error.
pub(crate) const MAX_INCLUSION_DEPTH: usize = 32;
pub(crate) const MAX_FILES: usize = 1000;

/// Reads the document at an absolute URI (a schema module).
pub(crate) type Load<'a> = dyn FnMut(&str) -> Result<Arc<Document>, XPathError> + 'a;

/// An error in the schema at e: KXSC0001, placed at its file and line.
pub(crate) fn schema_error(files: &Files, e: &El, message: impl Into<String>) -> XPathError {
    at(files, e, "KXSC0001", message)
}

pub(crate) fn at(files: &Files, e: &El, code: &str, message: impl Into<String>) -> XPathError {
    let mut error = XPathError::new(code, message);
    error.source = Some(Box::new(crate::core::error::SourcePlace { module: Arc::from(files.uri(e.file)), line: e.line }));
    error
}

/// The inclusions under e read in, in place: each sch:include replaced by the element its href names, each
/// sch:extends with href by the children of the element it names (which is to be an element of the same name as
/// extends' parent). stack: the URIs being read, outermost first, for cycles.
pub(crate) fn include(e: &mut El, files: &mut Files, load: &mut Load<'_>, stack: &mut Vec<String>) -> Result<(), XPathError> {
    let mut i = 0;
    while i < e.kids.len() {
        let replacement = match &e.kids[i] {
            Kid::El(k) if k.is(SCH, "include") => Some(vec![Kid::El(included(k, files, load, stack)?)]),
            Kid::El(k) if k.is(SCH, "extends") && k.attr("href").is_some() => {
                let named = included(k, files, load, stack)?;
                if !(named.uri == SCH && named.local == e.local && e.uri == SCH) {
                    return Err(schema_error(files, k, format!("sch:extends names {}, which is not an sch:{} as its parent is", named.qname(), e.local)));
                }
                Some(named.kids)
            }
            _ => None,
        };
        match replacement {
            Some(kids) => {
                // What came in is read in turn by the loop (its own inclusions were read in already).
                let n = kids.len();
                e.kids.splice(i..i + 1, kids);
                i += n;
            }
            None => {
                if let Kid::El(k) = &mut e.kids[i] {
                    include(k, files, load, stack)?;
                }
                i += 1;
            }
        }
    }
    Ok(())
}

/// The element sch:include or sch:extends k names, its own inclusions read in.
fn included(k: &El, files: &mut Files, load: &mut Load<'_>, stack: &mut Vec<String>) -> Result<El, XPathError> {
    let Some(href) = k.attr("href") else {
        return Err(schema_error(files, k, format!("sch:{} has no href", k.local)));
    };
    let Some(uri) = resolve_reference(href.trim(), &k.base) else {
        return Err(at(files, k, "KXSC0004", format!("sch:{} href=\"{href}\" cannot be made an absolute URI (the base URI is \"{}\")", k.local, k.base)));
    };
    let (document_uri, fragment) = match uri.split_once('#') {
        Some((d, f)) => (d.to_owned(), Some(f.to_owned())),
        None => (uri.clone(), None),
    };
    if stack.contains(&document_uri) {
        return Err(at(files, k, "KXSC0004", format!("sch:{} href=\"{href}\" includes {document_uri}, which is being included already (a cycle)", k.local)));
    }
    if stack.len() >= MAX_INCLUSION_DEPTH {
        return Err(at(files, k, "KXSC0004", format!("inclusions nest more than {MAX_INCLUSION_DEPTH} deep")));
    }
    if files.uris.len() >= MAX_FILES {
        return Err(at(files, k, "KXSC0004", format!("a schema reads at most {MAX_FILES} files")));
    }
    let doc = load(&document_uri).map_err(|e| {
        let mut e = e;
        if e.source.is_none() {
            e = at(files, k, &e.code, format!("sch:{} href=\"{href}\": {}", k.local, e.message));
        }
        e
    })?;
    let file = files.add(&document_uri);
    let Some(root) = document_element(&doc, file)? else {
        return Err(at(files, k, "KXSC0004", format!("{document_uri} holds no element")));
    };
    let mut named = match fragment {
        None => root,
        Some(id) => match find_id(root, &id) {
            Some(e) => e,
            None => return Err(at(files, k, "KXSC0004", format!("{document_uri} has no element whose id is \"{id}\""))),
        },
    };
    stack.push(document_uri);
    // An sch:include named is replaced in turn by what it names.
    let read = if named.is(SCH, "include") {
        included(&named, files, load, stack).map(|e| named = e)
    } else {
        include(&mut named, files, load, stack)
    };
    stack.pop();
    read?;
    Ok(named)
}

/// The element under root (root itself included) whose id or xml:id is id.
fn find_id(root: El, id: &str) -> Option<El> {
    let mut stack = vec![root];
    while let Some(e) = stack.pop() {
        if e.attr("id") == Some(id) || e.attr_ns(XML_NAMESPACE, "id") == Some(id) {
            return Some(e);
        }
        for k in e.kids.into_iter().rev() {
            if let Kid::El(c) = k {
                stack.push(c);
            }
        }
    }
    None
}

/// The attributes of an abstract pattern's elements its parameters are put in (ISO Schematron: in the expressions a
/// pattern instance's rules hold): (element, attribute).
const PARAMETER_PLACES: &[(&str, &str)] = &[
    ("rule", "context"),
    ("rule", "subject"),
    ("assert", "test"),
    ("assert", "subject"),
    ("report", "test"),
    ("report", "subject"),
    ("value-of", "select"),
    ("name", "path"),
    ("let", "value"),
    ("pattern", "documents"),
];

/// text with each $name a parameter names replaced by the parameter's value: a $ followed by the whole name (the
/// next character is no name character), so that $a is not taken for the start of $ab. What a value brings in is
/// not looked at again.
pub(crate) fn substitute(text: &str, params: &[(String, String)]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('$') {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let end = after.char_indices().find(|&(_, c)| !is_name_char(c) || c == ':').map_or(after.len(), |(i, _)| i);
        let name = &after[..end];
        match params.iter().find(|(n, _)| n == name) {
            Some((_, value)) if !name.is_empty() => out.push_str(value),
            _ => {
                out.push('$');
                out.push_str(name);
            }
        }
        rest = &after[end..];
    }
    out.push_str(rest);
    out
}

fn substitute_in(e: &mut El, params: &[(String, String)]) {
    if e.uri == SCH {
        for (element, attribute) in PARAMETER_PLACES {
            if e.local == *element
                && let Some(a) = e.attrs.iter_mut().find(|a| a.uri.is_empty() && a.local == *attribute)
            {
                a.value = substitute(&a.value, params);
            }
        }
    }
    for k in &mut e.kids {
        if let Kid::El(c) = k {
            substitute_in(c, params);
        }
    }
}

/// The schema's abstract patterns expanded: each pattern with is-a made the abstract pattern it names, its
/// parameters put in; the abstract patterns removed.
pub(crate) fn expand_patterns(schema: &mut El, files: &Files) -> Result<(), XPathError> {
    let mut abstracts: HashMap<String, El> = HashMap::new();
    for p in schema.children(SCH, "pattern") {
        if p.attr("abstract") == Some("true") {
            let Some(id) = p.attr("id") else {
                return Err(schema_error(files, p, "an abstract pattern needs an id"));
            };
            if p.attr("is-a").is_some() {
                return Err(schema_error(files, p, "an abstract pattern cannot itself be an instance (is-a)"));
            }
            if abstracts.insert(id.to_owned(), p.clone()).is_some() {
                return Err(schema_error(files, p, format!("two abstract patterns have the id \"{id}\"")));
            }
        }
    }
    let mut kids = Vec::with_capacity(schema.kids.len());
    for k in std::mem::take(&mut schema.kids) {
        match k {
            Kid::El(p) if p.is(SCH, "pattern") && p.attr("abstract") == Some("true") => {}
            Kid::El(p) if p.is(SCH, "pattern") && p.attr("is-a").is_some() => kids.push(Kid::El(instance(p, &abstracts, files)?)),
            other => kids.push(other),
        }
    }
    schema.kids = kids;
    Ok(())
}

/// The pattern instance p (with is-a) as a pattern: the abstract pattern's title, paragraphs, variables and rules,
/// the parameters put in; p's own id, role and documents (the abstract pattern's documents when p has none).
fn instance(p: El, abstracts: &HashMap<String, El>, files: &Files) -> Result<El, XPathError> {
    let is_a = p.attr("is-a").unwrap_or_default().to_owned();
    let Some(model) = abstracts.get(&is_a) else {
        return Err(schema_error(files, &p, format!("is-a=\"{is_a}\" names no abstract pattern")));
    };
    let mut params: Vec<(String, String)> = Vec::new();
    for param in p.children(SCH, "param") {
        let (Some(name), Some(value)) = (param.attr("name"), param.attr("value")) else {
            return Err(schema_error(files, param, "sch:param needs a name and a value"));
        };
        let name = name.trim().trim_start_matches('$').to_owned();
        if params.iter().any(|(n, _)| *n == name) {
            return Err(schema_error(files, param, format!("two parameters are named \"{name}\"")));
        }
        params.push((name, value.to_owned()));
    }
    for k in p.elements() {
        if k.uri == SCH && !matches!(k.local.as_str(), "param" | "title" | "p") {
            return Err(schema_error(files, k, format!("a pattern instance (is-a) holds sch:param, sch:title and sch:p, not sch:{}", k.local)));
        }
    }
    let mut out = model.clone();
    out.attrs.retain(|a| !(a.uri.is_empty() && matches!(a.local.as_str(), "abstract" | "id" | "is-a")));
    for a in &p.attrs {
        if a.uri.is_empty() && a.local == "is-a" {
            continue;
        }
        match out.attrs.iter_mut().find(|b| b.uri == a.uri && b.local == a.local) {
            Some(b) => b.value = a.value.clone(),
            None => out.attrs.push(a.clone()),
        }
    }
    // Where the instance is written, for its errors; its base stays the abstract pattern's for the expressions.
    out.file = p.file;
    out.line = p.line;
    let own: Vec<Kid> = p.kids.iter().filter(|k| matches!(k, Kid::El(e) if e.is(SCH, "title") || e.is(SCH, "p"))).cloned().collect();
    if !own.is_empty() {
        out.kids.retain(|k| !matches!(k, Kid::El(e) if e.is(SCH, "title") || e.is(SCH, "p")));
        let mut kids = own;
        kids.append(&mut out.kids);
        out.kids = kids;
    }
    substitute_in(&mut out, &params);
    // documents was put in above with the abstract pattern's; the instance's own is written as it is.
    if let Some(d) = p.attr("documents") {
        out.set_attr("documents", d.to_owned());
    }
    Ok(out)
}

/// The schema's abstract rules expanded: each sch:extends with rule in a rule replaced by the abstract rule's
/// children (in turn expanded); the abstract rules removed. Abstract rules are found in any pattern, and in
/// sch:rules.
pub(crate) fn expand_rules(schema: &mut El, files: &Files) -> Result<(), XPathError> {
    let mut abstracts: HashMap<String, El> = HashMap::new();
    let mut found = Vec::new();
    for c in schema.elements() {
        if c.is(SCH, "pattern") || c.is(SCH, "rules") {
            found.extend(c.children(SCH, "rule").filter(|r| r.attr("abstract") == Some("true")));
        }
    }
    for r in found {
        let Some(id) = r.attr("id") else {
            return Err(schema_error(files, r, "an abstract rule needs an id"));
        };
        if r.attr("context").is_some() {
            return Err(schema_error(files, r, "an abstract rule has no context"));
        }
        if abstracts.insert(id.to_owned(), r.clone()).is_some() {
            return Err(schema_error(files, r, format!("two abstract rules have the id \"{id}\"")));
        }
    }
    for c in &mut schema.kids {
        let Kid::El(p) = c else { continue };
        if !p.is(SCH, "pattern") {
            continue;
        }
        p.kids.retain(|k| !matches!(k, Kid::El(r) if r.is(SCH, "rule") && r.attr("abstract") == Some("true")));
        for k in &mut p.kids {
            if let Kid::El(r) = k
                && r.is(SCH, "rule")
            {
                let mut seen = HashSet::new();
                extend(r, &abstracts, files, &mut seen)?;
            }
        }
    }
    schema.kids.retain(|k| !matches!(k, Kid::El(e) if e.is(SCH, "rules")));
    Ok(())
}

fn extend(r: &mut El, abstracts: &HashMap<String, El>, files: &Files, seen: &mut HashSet<String>) -> Result<(), XPathError> {
    let mut kids = Vec::with_capacity(r.kids.len());
    for k in std::mem::take(&mut r.kids) {
        match k {
            Kid::El(x) if x.is(SCH, "extends") => {
                let Some(id) = x.attr("rule") else {
                    return Err(schema_error(files, &x, "sch:extends needs a rule (or an href)"));
                };
                let Some(model) = abstracts.get(id) else {
                    return Err(schema_error(files, &x, format!("sch:extends rule=\"{id}\" names no abstract rule")));
                };
                if !seen.insert(id.to_owned()) {
                    return Err(schema_error(files, &x, format!("the abstract rule \"{id}\" extends itself (a cycle)")));
                }
                let mut copy = model.clone();
                extend(&mut copy, abstracts, files, seen)?;
                seen.remove(id);
                kids.extend(copy.kids);
            }
            other => kids.push(other),
        }
    }
    r.kids = kids;
    Ok(())
}

/// The phase in effect and the patterns active in it (their places among the schema's patterns): phase None or
/// "#DEFAULT" is the schema's defaultPhase, or "#ALL" when it has none; "#ALL" makes every pattern active.
pub(crate) fn active_patterns<'a>(schema: &'a El, phase: Option<&str>, files: &Files) -> Result<(String, Option<&'a El>, Vec<usize>), XPathError> {
    let patterns: Vec<&El> = schema.children(SCH, "pattern").collect();
    let mut name = phase.unwrap_or("#DEFAULT").trim().to_owned();
    if name == "#DEFAULT" {
        name = schema.attr("defaultPhase").map_or_else(|| "#ALL".to_owned(), |p| p.trim().to_owned());
    }
    if name == "#ALL" {
        return Ok((name, None, (0..patterns.len()).collect()));
    }
    let Some(chosen) = schema.children(SCH, "phase").find(|p| p.attr("id") == Some(name.as_str())) else {
        let mut error = schema_error(files, schema, format!("the schema has no phase \"{name}\""));
        error.code = "KXSC0003".into();
        return Err(error);
    };
    let mut active = Vec::new();
    for a in chosen.children(SCH, "active") {
        let Some(id) = a.attr("pattern") else {
            return Err(schema_error(files, a, "sch:active needs a pattern"));
        };
        let Some(at) = patterns.iter().position(|p| p.attr("id") == Some(id)) else {
            return Err(schema_error(files, a, format!("sch:active pattern=\"{id}\" names no pattern")));
        };
        if !active.contains(&at) {
            active.push(at);
        }
    }
    active.sort_unstable();
    Ok((name, Some(chosen), active))
}
