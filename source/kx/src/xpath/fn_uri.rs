//! The functions on URIs of F&O 3.1 section 6: fn:resolve-uri, fn:encode-for-uri, fn:iri-to-uri and
//! fn:escape-html-uri. Each goes over its string once; escapes are a UTF-8 octet each, as %HH in upper case.

use super::context::FN_NAMESPACE;
use super::functions::{CallContext, FunctionLibrary, define, optional_atomic, string_of};
use crate::core::error::XPathError;
use crate::core::uri::{check_reference, is_absolute, is_hierarchical, resolve_reference};
use crate::xdm::item::{Atomic, Item, Sequence};
use crate::xdm::types::Type;

type Args = [Sequence];

fn text(arg: &[Item]) -> Option<&str> {
    optional_atomic(arg).and_then(Atomic::as_str)
}

/// c written as %HH escapes, one per octet of its UTF-8 form.
fn push_escaped(out: &mut String, c: char) {
    let mut buffer = [0u8; 4];
    for b in c.encode_utf8(&mut buffer).bytes() {
        out.push_str(&format!("%{b:02X}"));
    }
}

/// s with the characters keep refuses escaped.
fn escape(s: &str, keep: impl Fn(char) -> bool) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if keep(c) {
            out.push(c);
        } else {
            push_escaped(&mut out, c);
        }
    }
    out
}

fn invalid(what: &str, uri: &str, why: String) -> XPathError {
    XPathError::new("FORG0002", format!("the {what} \"{uri}\" is not a valid IRI reference: {why}"))
}

/// fn:resolve-uri (6.1): an absolute reference unchanged; otherwise resolved (RFC 3986) against the base - the
/// second argument, or the static base URI (FONS0005 without one) - which must be absolute and hierarchical, without
/// a fragment. FORG0002 for either one not of the form of an IRI reference.
fn resolve_uri(call: &CallContext<'_>, a: &Args) -> Result<Sequence, XPathError> {
    let Some(relative) = text(&a[0]) else {
        return Ok(Sequence::new());
    };
    check_reference(relative).map_err(|why| invalid("relative reference", relative, why))?;
    if is_absolute(relative) {
        return Ok(string_of(relative, Type::AnyUri));
    }
    let base = match a.get(1) {
        Some(arg) => text(arg).unwrap_or_default().to_owned(),
        None if call.site.base_uri.is_empty() => return Err(XPathError::new("FONS0005", "there is no static base URI to resolve against")),
        None => call.site.base_uri.clone(),
    };
    check_reference(&base).map_err(|why| invalid("base URI", &base, why))?;
    if !is_absolute(&base) || !is_hierarchical(&base) || base.contains('#') {
        return Err(invalid("base URI", &base, "it must be absolute and hierarchical, without a fragment".into()));
    }
    match resolve_reference(relative, &base) {
        Some(resolved) => Ok(string_of(resolved, Type::AnyUri)),
        None => Err(XPathError::new("FORG0009", format!("\"{relative}\" cannot be resolved against \"{base}\""))),
    }
}

pub fn register_uri_functions(lib: &mut FunctionLibrary) {
    let fn_ = FN_NAMESPACE;
    define(lib, fn_, "resolve-uri", &["xs:string?"], |call, a| resolve_uri(call, a));
    define(lib, fn_, "resolve-uri", &["xs:string?", "xs:string"], |call, a| resolve_uri(call, a));
    // 6.2: all but RFC 3986's unreserved characters.
    define(lib, fn_, "encode-for-uri", &["xs:string?"], |_, a| {
        Ok(string_of(escape(text(&a[0]).unwrap_or_default(), |c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '~')), Type::String))
    });
    // 6.3: what a URI does not allow - outside x20-x7E, and < > " space { } | \ ^ ` - the percent sign kept.
    define(lib, fn_, "iri-to-uri", &["xs:string?"], |_, a| {
        let keep = |c: char| matches!(c, '\u{21}'..='\u{7E}') && !matches!(c, '<' | '>' | '"' | '{' | '}' | '|' | '\\' | '^' | '`');
        Ok(string_of(escape(text(&a[0]).unwrap_or_default(), keep), Type::String))
    });
    // 6.4: all but the printable ASCII characters, x20-x7E.
    define(lib, fn_, "escape-html-uri", &["xs:string?"], |_, a| {
        Ok(string_of(escape(text(&a[0]).unwrap_or_default(), |c| matches!(c, '\u{20}'..='\u{7E}')), Type::String))
    });
}
