//! The EXPath modules this version has: their namespaces, the signatures their specifications give (what
//! define_with checks a definition against, as it does F&O's), and their errors, which are in the module's own
//! namespace. Binary: EXPath Binary Module 1.0 (Candidate, 3 December 2013). Archive: EXPath Archive Module 1.0
//! (Draft, 2 October 2015), both its interfaces; its element types are written as EQNames, which need no prefix
//! declared.

use crate::core::error::XPathError;

use super::spec_signatures::SpecSignature;

pub const BIN_NAMESPACE: &str = "http://expath.org/ns/binary";
pub const ARCH_NAMESPACE: &str = "http://expath.org/ns/archive";

/// The prefix a module's specification uses for its namespace.
pub fn prefix_of(uri: &str) -> Option<&'static str> {
    match uri {
        BIN_NAMESPACE => Some("bin"),
        ARCH_NAMESPACE => Some("arch"),
        _ => None,
    }
}

/// The error local in the namespace of the module uri (the module's own error namespace: its function namespace).
pub fn error(uri: &str, local: &str, message: impl Into<String>) -> XPathError {
    let mut e = XPathError::new(local, message);
    e.code_namespace = Some(uri.to_owned());
    e
}

const fn sig(prefix: &'static str, local: &'static str, params: &'static [&'static str], result: &'static str) -> SpecSignature {
    SpecSignature { prefix, local, params, result, variadic: false }
}

const B: &str = "xs:base64Binary";
const B_OPT: &str = "xs:base64Binary?";
const I: &str = "xs:integer";
const S: &str = "xs:string";
const SER: &str = "element(Q{http://www.w3.org/2010/xslt-xquery-serialization}serialization-parameters)?";
const ENTRIES: &str = "map(xs:string,map(xs:string,item()*))";
const ENTRIES_OPT: &str = "map(xs:string,map(xs:string,item()?))";
const ANY_MAP: &str = "map(xs:string,item()*)";

pub const EXPATH_SIGNATURES: &[SpecSignature] = &[
    sig("bin", "hex", &["xs:string?"], B_OPT),
    sig("bin", "bin", &["xs:string?"], B_OPT),
    sig("bin", "octal", &["xs:string?"], B_OPT),
    sig("bin", "to-octets", &[B], "xs:integer*"),
    sig("bin", "from-octets", &["xs:integer*"], B),
    sig("bin", "length", &[B], I),
    sig("bin", "part", &[B_OPT, I], B_OPT),
    sig("bin", "part", &[B_OPT, I, I], B_OPT),
    sig("bin", "join", &["xs:base64Binary*"], B),
    sig("bin", "insert-before", &[B_OPT, I, B_OPT], B_OPT),
    sig("bin", "pad-left", &[B_OPT, I], B_OPT),
    sig("bin", "pad-left", &[B_OPT, I, I], B_OPT),
    sig("bin", "pad-right", &[B_OPT, I], B_OPT),
    sig("bin", "pad-right", &[B_OPT, I, I], B_OPT),
    sig("bin", "find", &[B_OPT, I, B], "xs:integer?"),
    sig("bin", "decode-string", &[B_OPT], "xs:string?"),
    sig("bin", "decode-string", &[B_OPT, S], "xs:string?"),
    sig("bin", "decode-string", &[B_OPT, S, I], "xs:string?"),
    sig("bin", "decode-string", &[B_OPT, S, I, I], "xs:string?"),
    sig("bin", "encode-string", &["xs:string?"], B_OPT),
    sig("bin", "encode-string", &["xs:string?", S], B_OPT),
    sig("bin", "pack-double", &["xs:double"], B),
    sig("bin", "pack-double", &["xs:double", S], B),
    sig("bin", "pack-float", &["xs:float"], B),
    sig("bin", "pack-float", &["xs:float", S], B),
    sig("bin", "pack-integer", &[I, I], B),
    sig("bin", "pack-integer", &[I, I, S], B),
    sig("bin", "unpack-double", &[B, I], "xs:double"),
    sig("bin", "unpack-double", &[B, I, S], "xs:double"),
    sig("bin", "unpack-float", &[B, I], "xs:float"),
    sig("bin", "unpack-float", &[B, I, S], "xs:float"),
    sig("bin", "unpack-integer", &[B, I, I], I),
    sig("bin", "unpack-integer", &[B, I, I, S], I),
    sig("bin", "unpack-unsigned-integer", &[B, I, I], I),
    sig("bin", "unpack-unsigned-integer", &[B, I, I, S], I),
    sig("bin", "or", &[B_OPT, B_OPT], B_OPT),
    sig("bin", "xor", &[B_OPT, B_OPT], B_OPT),
    sig("bin", "and", &[B_OPT, B_OPT], B_OPT),
    sig("bin", "not", &[B_OPT], B_OPT),
    sig("bin", "shift", &[B_OPT, I], B_OPT),
    sig("arch", "options", &[B], "element(Q{http://expath.org/ns/archive}options)*"),
    sig("arch", "entry-names", &[B], "xs:string*"),
    sig("arch", "entries", &[B], "element(Q{http://expath.org/ns/archive}entry)*"),
    sig("arch", "extract-binary", &[B, "xs:string*"], "xs:base64Binary*"),
    sig("arch", "extract-text", &[B, "xs:string*"], "xs:string*"),
    sig("arch", "extract-text", &[B, "xs:string*", S], "xs:string*"),
    sig("arch", "delete", &[B, "xs:string*"], B),
    sig("arch", "update", &[B, "xs:string*", "xs:base64Binary*"], B),
    sig("arch", "update", &[B, "xs:string*", "xs:base64Binary*", "xs:dateTime"], B),
    sig("arch", "create", &["xs:string*", "xs:base64Binary*"], B),
    sig("arch", "create", &["xs:string*", "xs:base64Binary*", "element(Q{http://expath.org/ns/archive}options)"], B),
    sig("arch", "to-files", &[B], "empty-sequence()"),
    sig("arch", "text", &["xs:string*"], B),
    sig("arch", "text", &["xs:string*", S], B),
    sig("arch", "xml", &["item()*"], B),
    sig("arch", "xml", &["item()*", SER], B),
    sig("arch", "xml", &["item()*", SER, S], B),
    sig("arch", "options-map", &[B], "map(xs:string,item()?)"),
    sig("arch", "entries-map", &[B], ENTRIES),
    sig("arch", "entries-map", &[B, "xs:boolean"], ENTRIES),
    sig("arch", "extract-map", &[B, ENTRIES_OPT], ENTRIES_OPT),
    sig("arch", "extract-binary-map", &[B, ANY_MAP], "xs:base64Binary*"),
    sig("arch", "extract-text-map", &[B, ENTRIES_OPT], "xs:string*"),
    sig("arch", "extract-text-map", &[B, ENTRIES_OPT, S], "xs:string*"),
    sig("arch", "create-map", &[ENTRIES], B),
    sig("arch", "create-map", &[ENTRIES, ANY_MAP], B),
    sig("arch", "update-map", &[B, ENTRIES], B),
    sig("arch", "update-map", &[B, ENTRIES, ANY_MAP], B),
    sig("arch", "delete-map", &[B, ANY_MAP], B),
];
