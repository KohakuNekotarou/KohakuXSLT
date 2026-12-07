//! URI references (RFC 3986): resolving a reference against a base URI, as a relative collation URI is resolved
//! against the static base URI (F&O 3.1 section 5.3.5).

/// The five parts of a URI reference (RFC 3986 appendix B).
struct Parts<'a> {
    scheme: Option<&'a str>,
    authority: Option<&'a str>,
    path: &'a str,
    query: Option<&'a str>,
    fragment: Option<&'a str>,
}

/// ^(([^:/?#]+):)?(//([^/?#]*))?([^?#]*)(\?([^#]*))?(#(.*))?
fn split(uri: &str) -> Parts<'_> {
    let (rest, fragment) = match uri.split_once('#') {
        Some((rest, fragment)) => (rest, Some(fragment)),
        None => (uri, None),
    };
    let (rest, query) = match rest.split_once('?') {
        Some((rest, query)) => (rest, Some(query)),
        None => (rest, None),
    };
    let (scheme, rest) = match rest.find([':', '/']) {
        Some(i) if i > 0 && rest.as_bytes()[i] == b':' => (Some(&rest[..i]), &rest[i + 1..]),
        _ => (None, rest),
    };
    let (authority, path) = match rest.strip_prefix("//") {
        Some(after) => match after.find('/') {
            Some(i) => (Some(&after[..i]), &after[i..]),
            None => (Some(after), ""),
        },
        None => (None, rest),
    };
    Parts { scheme, authority, path, query, fragment }
}

/// The "." and ".." segments of path interpreted and removed (RFC 3986 section 5.2.4).
fn remove_dot_segments(path: &str) -> String {
    fn pop_segment(out: &mut String) {
        match out.rfind('/') {
            Some(i) => out.truncate(i),
            None => out.clear(),
        }
    }
    let mut input = path;
    let mut out = String::with_capacity(path.len());
    while !input.is_empty() {
        if let Some(rest) = input.strip_prefix("../") {
            input = rest;
        } else if let Some(rest) = input.strip_prefix("./") {
            input = rest;
        } else if input.starts_with("/./") {
            input = &input[2..];
        } else if input == "/." {
            input = "/";
        } else if input.starts_with("/../") {
            input = &input[3..];
            pop_segment(&mut out);
        } else if input == "/.." {
            input = "/";
            pop_segment(&mut out);
        } else if input == "." || input == ".." {
            input = "";
        } else {
            let from = usize::from(input.starts_with('/'));
            let end = input[from..].find('/').map_or(input.len(), |i| i + from);
            out.push_str(&input[..end]);
            input = &input[end..];
        }
    }
    out
}

/// The reference's path appended to all but the last segment of the base's (RFC 3986 section 5.2.3).
fn merge(base: &Parts<'_>, path: &str) -> String {
    if base.authority.is_some() && base.path.is_empty() {
        return format!("/{path}");
    }
    match base.path.rfind('/') {
        Some(i) => format!("{}{path}", &base.path[..=i]),
        None => path.to_owned(),
    }
}

/// The scheme of reference - ALPHA *( ALPHA / DIGIT / "+" / "-" / "." ) before its first ':', and before any '/',
/// '?' or '#' - when it has one.
pub fn scheme(reference: &str) -> Option<&str> {
    let end = reference.find([':', '/', '?', '#'])?;
    let candidate = &reference[..end];
    let mut chars = candidate.chars();
    let starts_well = chars.next().is_some_and(|c| c.is_ascii_alphabetic());
    (reference.as_bytes()[end] == b':' && starts_well && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))).then_some(candidate)
}

/// Whether reference is an absolute URI (it has a scheme).
pub fn is_absolute(reference: &str) -> bool {
    scheme(reference).is_some()
}

/// Whether reference has the form of an IRI reference, as resolve-uri reads them (RFC 3987, with the characters of
/// Legacy Extended IRIs - spaces, say - taken like unreserved ones): each '%' begins a %HH escape, and a reference
/// without a scheme has no ':' in its first segment. Why not, when it does not.
pub fn check_reference(reference: &str) -> Result<(), String> {
    let bytes = reference.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'%' && !(bytes.get(i + 1).is_some_and(u8::is_ascii_hexdigit) && bytes.get(i + 2).is_some_and(u8::is_ascii_hexdigit)) {
            return Err(format!("'%' at {} does not begin a %HH escape", i + 1));
        }
    }
    if reference.bytes().filter(|&b| b == b'#').count() > 1 {
        return Err("a fragment has no '#' in it".into());
    }
    if scheme(reference).is_none() {
        let first_segment = &reference[..reference.find(['/', '?', '#']).unwrap_or(reference.len())];
        if first_segment.contains(':') {
            return Err("a relative reference has a ':' in its first segment (or a scheme that is not one)".into());
        }
    }
    Ok(())
}

/// fn:escape-html-uri's escaping (F&O 3.1 section 6.4), which the HTML and XHTML output methods also apply to URI
/// attributes: each character outside x20-x7E written as %HH escapes (upper case) of its UTF-8 octets.
pub fn escape_html_uri(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if matches!(c, '\u{20}'..='\u{7E}') {
            out.push(c);
        } else {
            let mut buffer = [0u8; 4];
            for b in c.encode_utf8(&mut buffer).bytes() {
                out.push_str(&format!("%{b:02X}"));
            }
        }
    }
    out
}

/// Whether an absolute URI is hierarchical - an authority, or a path from the root - so that a relative reference
/// can be resolved against it.
pub fn is_hierarchical(uri: &str) -> bool {
    let p = split(uri);
    p.authority.is_some() || p.path.starts_with('/')
}

/// reference resolved against base (RFC 3986 section 5.2.2, the strict parser); None when the reference is relative
/// and base is not an absolute URI.
pub fn resolve_reference(reference: &str, base: &str) -> Option<String> {
    let r = split(reference);
    let (scheme, authority, path, query);
    if let Some(s) = r.scheme {
        (scheme, authority, path, query) = (s, r.authority, remove_dot_segments(r.path), r.query);
    } else {
        let b = split(base);
        scheme = b.scheme?;
        if r.authority.is_some() {
            (authority, path, query) = (r.authority, remove_dot_segments(r.path), r.query);
        } else {
            authority = b.authority;
            if r.path.is_empty() {
                path = b.path.to_owned();
                query = r.query.or(b.query);
            } else {
                path = if r.path.starts_with('/') { remove_dot_segments(r.path) } else { remove_dot_segments(&merge(&b, r.path)) };
                query = r.query;
            }
        }
    }
    let mut out = format!("{scheme}:");
    if let Some(a) = authority {
        out += "//";
        out += a;
    }
    out += &path;
    if let Some(q) = query {
        out.push('?');
        out += q;
    }
    if let Some(f) = r.fragment {
        out.push('#');
        out += f;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::resolve_reference;

    const BASE: &str = "http://a/b/c/d;p?q";

    fn resolved(reference: &str) -> String {
        resolve_reference(reference, BASE).unwrap_or_else(|| "(none)".into())
    }

    #[test]
    fn uri_normal_examples() {
        // RFC 3986 section 5.4.1.
        let cases = [
            ("g:h", "g:h"),
            ("g", "http://a/b/c/g"),
            ("./g", "http://a/b/c/g"),
            ("g/", "http://a/b/c/g/"),
            ("/g", "http://a/g"),
            ("//g", "http://g"),
            ("?y", "http://a/b/c/d;p?y"),
            ("g?y", "http://a/b/c/g?y"),
            ("#s", "http://a/b/c/d;p?q#s"),
            ("g#s", "http://a/b/c/g#s"),
            ("g?y#s", "http://a/b/c/g?y#s"),
            (";x", "http://a/b/c/;x"),
            ("g;x", "http://a/b/c/g;x"),
            ("g;x?y#s", "http://a/b/c/g;x?y#s"),
            ("", "http://a/b/c/d;p?q"),
            (".", "http://a/b/c/"),
            ("./", "http://a/b/c/"),
            ("..", "http://a/b/"),
            ("../", "http://a/b/"),
            ("../g", "http://a/b/g"),
            ("../..", "http://a/"),
            ("../../", "http://a/"),
            ("../../g", "http://a/g"),
        ];
        for (reference, expected) in cases {
            assert_eq!(format!("{reference} -> {}", resolved(reference)), format!("{reference} -> {expected}"));
        }
    }

    #[test]
    fn uri_abnormal_examples() {
        // RFC 3986 section 5.4.2 (the strict reading of "http:g").
        let cases = [
            ("../../../g", "http://a/g"),
            ("../../../../g", "http://a/g"),
            ("/./g", "http://a/g"),
            ("/../g", "http://a/g"),
            ("g.", "http://a/b/c/g."),
            (".g", "http://a/b/c/.g"),
            ("g..", "http://a/b/c/g.."),
            ("..g", "http://a/b/c/..g"),
            ("./../g", "http://a/b/g"),
            ("./g/.", "http://a/b/c/g/"),
            ("g/./h", "http://a/b/c/g/h"),
            ("g/../h", "http://a/b/c/h"),
            ("g;x=1/./y", "http://a/b/c/g;x=1/y"),
            ("g;x=1/../y", "http://a/b/c/y"),
            ("g?y/./x", "http://a/b/c/g?y/./x"),
            ("g?y/../x", "http://a/b/c/g?y/../x"),
            ("g#s/./x", "http://a/b/c/g#s/./x"),
            ("g#s/../x", "http://a/b/c/g#s/../x"),
            ("http:g", "http:g"),
        ];
        for (reference, expected) in cases {
            assert_eq!(format!("{reference} -> {}", resolved(reference)), format!("{reference} -> {expected}"));
        }
    }

    #[test]
    fn uri_needs_an_absolute_base_for_a_relative_reference() {
        assert_eq!(resolve_reference("g", ""), None);
        assert_eq!(resolve_reference("g", "a/b"), None);
        assert_eq!(resolve_reference("http://x/y", "").as_deref(), Some("http://x/y"));
        assert_eq!(resolve_reference("collation/codepoint", "http://www.w3.org/2005/xpath-functions/").as_deref(), Some("http://www.w3.org/2005/xpath-functions/collation/codepoint"));
        assert_eq!(resolve_reference("g", "file:///C:/x/catalog.xml").as_deref(), Some("file:///C:/x/g"));
        // A base with an authority and no path: the reference's path hangs from "/".
        assert_eq!(resolve_reference("g", "http://a").as_deref(), Some("http://a/g"));
    }
}
