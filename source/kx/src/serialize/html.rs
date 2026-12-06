//! What the HTML and XHTML output methods know of HTML (Serialization 3.1 sections 6, 7 and appendix D). The lists
//! are read from the versions the specification cites - HTML 4.01's DTDs, XHTML 1.0's DTDs and HTML5's (CR
//! 2014-02-04) index, copied into work/xslt3/specs/html - by work/note-scripts/2026-11-25-xslt3-m2h/html_lists.py;
//! the void and EMPTY elements are the specification's own lists. Names are compared in lower case.

pub const XHTML_NAMESPACE: &str = "http://www.w3.org/1999/xhtml";
pub const SVG_NAMESPACE: &str = "http://www.w3.org/2000/svg";
pub const MATHML_NAMESPACE: &str = "http://www.w3.org/1998/Math/MathML";

/// The elements of HTML5 (its index's list of elements).
pub const HTML5_ELEMENTS: [&str; 111] = [
    "a", "abbr", "address", "area", "article", "aside", "audio", "b", "base", "bdi", "bdo", "blockquote", "body", "br", "button", "canvas", "caption", "cite", "code", "col",
    "colgroup", "data", "datalist", "dd", "del", "details", "dfn", "dialog", "div", "dl", "dt", "em", "embed", "fieldset", "figcaption", "figure", "footer", "form", "h1", "h2",
    "h3", "h4", "h5", "h6", "head", "header", "hr", "html", "i", "iframe", "img", "input", "ins", "kbd", "keygen", "label", "legend", "li", "link", "main", "map", "mark",
    "meta", "meter", "nav", "noscript", "object", "ol", "optgroup", "option", "output", "p", "param", "pre", "progress", "q", "rb", "rp", "rt", "rtc", "ruby", "s", "samp",
    "script", "section", "select", "small", "source", "span", "strong", "style", "sub", "summary", "sup", "table", "tbody", "td", "template", "textarea", "tfoot", "th",
    "thead", "time", "title", "tr", "track", "u", "ul", "var", "video", "wbr",
];

/// HTML5's phrasing content (its list of element content categories, the elements and the elements with
/// exceptions; "Text" left out).
pub const HTML5_PHRASING: [&str; 53] = [
    "a", "abbr", "area", "audio", "b", "bdi", "bdo", "br", "button", "canvas", "cite", "code", "data", "datalist", "del", "dfn", "em", "embed", "i", "iframe", "img",
    "input", "ins", "kbd", "keygen", "label", "map", "mark", "math", "meter", "noscript", "object", "output", "progress", "q", "ruby", "s", "samp", "script", "select",
    "small", "span", "strong", "sub", "sup", "svg", "template", "textarea", "time", "u", "var", "video", "wbr",
];

/// %inline of the HTML 4.01 DTDs (strict, loose, frameset; #PCDATA left out).
pub const HTML4_INLINE: [&str; 38] = [
    "a", "abbr", "acronym", "applet", "b", "basefont", "bdo", "big", "br", "button", "cite", "code", "dfn", "em", "font", "i", "iframe", "img", "input", "kbd", "label",
    "map", "object", "q", "s", "samp", "script", "select", "small", "span", "strike", "strong", "sub", "sup", "textarea", "tt", "u", "var",
];

/// %inline of the XHTML 1.0 DTDs (strict, transitional, frameset).
pub const XHTML1_INLINE: [&str; 37] = [
    "a", "abbr", "acronym", "applet", "b", "basefont", "bdo", "big", "br", "button", "cite", "code", "dfn", "em", "font", "i", "iframe", "img", "input", "kbd", "label",
    "map", "object", "q", "s", "samp", "select", "small", "span", "strike", "strong", "sub", "sup", "textarea", "tt", "u", "var",
];

/// The void elements of HTML5 (section 7.1).
pub const HTML5_VOID: [&str; 15] = ["area", "base", "br", "col", "embed", "hr", "img", "input", "keygen", "link", "meta", "param", "source", "track", "wbr"];

/// The elements with an empty content model in HTML 4.0 (section 7.1) and XHTML (section 6).
pub const HTML4_EMPTY: [&str; 14] = ["area", "base", "basefont", "br", "col", "embed", "frame", "hr", "img", "input", "isindex", "link", "meta", "param"];

/// The formatted elements, inside which no white space is added or removed (sections 6.1.4, 7.4.3).
pub const FORMATTED: [&str; 5] = ["pre", "script", "style", "title", "textarea"];

/// HTML5's boolean attributes and their elements ("*": every element).
pub const HTML5_BOOLEAN: [(&str, &[&str]); 23] = [
    ("async", &["script"]),
    ("autofocus", &["button", "input", "keygen", "select", "textarea"]),
    ("autoplay", &["audio", "video"]),
    ("checked", &["input"]),
    ("controls", &["audio", "video"]),
    ("default", &["track"]),
    ("defer", &["script"]),
    ("disabled", &["button", "fieldset", "input", "keygen", "optgroup", "option", "select", "textarea"]),
    ("formnovalidate", &["button", "input"]),
    ("hidden", &["*"]),
    ("ismap", &["img"]),
    ("loop", &["audio", "video"]),
    ("multiple", &["input", "select"]),
    ("muted", &["audio", "video"]),
    ("novalidate", &["form"]),
    ("open", &["details", "dialog"]),
    ("readonly", &["input", "textarea"]),
    ("required", &["input", "select", "textarea"]),
    ("reversed", &["ol"]),
    ("scoped", &["style"]),
    ("seamless", &["iframe"]),
    ("selected", &["option"]),
    ("typemustmatch", &["object"]),
];

/// The HTML 4.01 DTDs' attributes whose one allowed value is their name, and their elements.
pub const HTML4_BOOLEAN: [(&str, &[&str]); 13] = [
    ("checked", &["input"]),
    ("compact", &["dir", "dl", "menu", "ol", "ul"]),
    ("declare", &["object"]),
    ("defer", &["script"]),
    ("disabled", &["button", "input", "optgroup", "option", "select", "textarea"]),
    ("ismap", &["img", "input"]),
    ("multiple", &["select"]),
    ("nohref", &["area"]),
    ("noresize", &["frame"]),
    ("noshade", &["hr"]),
    ("nowrap", &["td", "th"]),
    ("readonly", &["input", "textarea"]),
    ("selected", &["option"]),
];

/// The URI attributes (appendix D) and their elements - not input's value, which HTML 4.01 declares CDATA where the
/// appendix lists the attributes declared %URI or %UriList.
pub const URI_ATTRIBUTES: [(&str, &[&str]); 19] = [
    ("action", &["form"]),
    ("archive", &["object"]),
    ("background", &["body"]),
    ("cite", &["blockquote", "del", "ins", "q"]),
    ("classid", &["object"]),
    ("codebase", &["applet", "object"]),
    ("data", &["object"]),
    ("datasrc", &["button", "div", "input", "object", "select", "span", "table", "textarea"]),
    ("for", &["script"]),
    ("formaction", &["button", "input"]),
    ("href", &["a", "area", "base", "link"]),
    ("icon", &["command"]),
    ("longdesc", &["frame", "iframe", "img"]),
    ("manifest", &["html"]),
    ("name", &["a"]),
    ("poster", &["video"]),
    ("profile", &["head"]),
    ("src", &["audio", "embed", "frame", "iframe", "img", "input", "script", "source", "track", "video"]),
    ("usemap", &["img", "input", "object"]),
];

fn lower(name: &str) -> String {
    name.to_ascii_lowercase()
}

fn has(list: &[&str], name: &str) -> bool {
    list.contains(&lower(name).as_str())
}

fn in_pairs(pairs: &[(&str, &[&str])], element: &str, attribute: &str) -> bool {
    let (e, a) = (lower(element), lower(attribute));
    pairs.iter().any(|(name, elements)| *name == a && elements.iter().any(|x| *x == "*" || *x == e))
}

/// Whether an element of that name has no end tag: a void element (HTML5) or one with an empty content model.
pub fn is_void(local: &str, version: f64) -> bool {
    if version >= 5.0 { has(&HTML5_VOID, local) } else { has(&HTML4_EMPTY, local) }
}

pub fn is_html5_element(local: &str) -> bool {
    has(&HTML5_ELEMENTS, local)
}

/// Whether the element is inline (phrasing in HTML5, %inline in HTML 4.01 and XHTML 1.0, and ins and del).
pub fn is_inline(local: &str) -> bool {
    has(&HTML5_PHRASING, local) || has(&HTML4_INLINE, local) || has(&XHTML1_INLINE, local)
}

pub fn is_formatted(local: &str) -> bool {
    has(&FORMATTED, local)
}

/// script and style, whose text the HTML output method does not escape.
pub fn is_raw_text(local: &str) -> bool {
    matches!(lower(local).as_str(), "script" | "style")
}

pub fn is_boolean_attribute(element: &str, attribute: &str) -> bool {
    in_pairs(&HTML5_BOOLEAN, element, attribute) || in_pairs(&HTML4_BOOLEAN, element, attribute)
}

pub fn is_uri_attribute(element: &str, attribute: &str) -> bool {
    in_pairs(&URI_ATTRIBUTES, element, attribute)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_tables() {
        // The counts html_lists.py printed (phrasing without "Text"; %inline without #PCDATA).
        assert_eq!((HTML5_ELEMENTS.len(), HTML5_PHRASING.len(), HTML5_BOOLEAN.len()), (111, 53, 23));
        assert_eq!((HTML4_INLINE.len(), HTML4_BOOLEAN.len(), XHTML1_INLINE.len()), (38, 13, 37));
        for list in [&HTML5_ELEMENTS[..], &HTML5_PHRASING, &HTML4_INLINE, &XHTML1_INLINE, &HTML5_VOID, &HTML4_EMPTY] {
            assert!(list.windows(2).all(|w| w[0] < w[1]), "sorted and without repeats: {list:?}");
        }
        assert!(is_void("BR", 5.0) && is_void("wbr", 5.0) && !is_void("wbr", 4.01) && is_void("isindex", 4.0));
        assert!(is_inline("Span") && is_inline("ins") && !is_inline("div") && !is_inline("p"));
        assert!(is_boolean_attribute("OPTION", "Selected") && is_boolean_attribute("p", "hidden") && !is_boolean_attribute("p", "selected"));
        assert!(is_uri_attribute("A", "HREF") && !is_uri_attribute("p", "href"));
    }
}
