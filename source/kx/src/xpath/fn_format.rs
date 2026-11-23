//! The formatting functions of F&O 3.1 called from XPath: fn:format-integer (section 4.6.1). Their arguments come
//! from here - the empty value, the language, the error names - and the writing from kx::format.

use super::context::FN_NAMESPACE;
use super::functions::{CallContext, FunctionLibrary, define, optional_atomic, string_of};
use crate::core::error::XPathError;
use crate::format::integer::{format_integer, parse_integer_picture};
use crate::format::{Language, PictureError, language};
use crate::xdm::item::{Atomic, Sequence};
use crate::xdm::types::Type;

type R = Result<Sequence, XPathError>;

/// The string argument at index when there is one (absent, or an empty sequence, gives None).
fn string_arg(args: &[Sequence], index: usize) -> Option<&str> {
    args.get(index).and_then(|a| optional_atomic(a)).and_then(Atomic::as_str)
}

fn picture_error(code: &str, e: PictureError) -> XPathError {
    XPathError::new(code, e.0)
}

/// fn:format-integer($value, $picture, $lang?): "" for an empty value (the picture is not looked at); a language
/// this processor does not write, or an invalid one, gives the default language.
fn format_integer_call(_: &mut CallContext<'_>, args: &mut [Sequence]) -> R {
    let Some(value) = optional_atomic(&args[0]).and_then(Atomic::as_integer) else {
        return Ok(string_of("", Type::String));
    };
    let picture = parse_integer_picture(string_arg(args, 1).unwrap_or_default()).map_err(|e| picture_error("FODF1310", e))?;
    let language = language(string_arg(args, 2)).unwrap_or(Language::En);
    Ok(string_of(format_integer(value, &picture, language), Type::String))
}

pub fn register_format_functions(lib: &mut FunctionLibrary) {
    define(lib, FN_NAMESPACE, "format-integer", &["xs:integer?", "xs:string"], format_integer_call);
    define(lib, FN_NAMESPACE, "format-integer", &["xs:integer?", "xs:string", "xs:string?"], format_integer_call);
}
