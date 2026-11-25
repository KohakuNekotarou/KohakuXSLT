//! The formatting functions of F&O 3.1 called from XPath: fn:format-integer (section 4.6.1) and fn:format-number
//! (4.7.2). Their arguments come from here - the empty value, the language, the decimal format the static context
//! names, the error names - and the writing from kx::format.

use super::context::FN_NAMESPACE;
use super::expr::StaticNamespaces;
use super::functions::{CallContext, FunctionLibrary, define, optional_atomic, string_of};
use crate::core::error::XPathError;
use crate::core::xmlchars::is_ncname;
use crate::format::datetime::{CalendarRequest, DateKind, format_date_time};
use crate::format::integer::{format_integer, parse_integer_picture};
use crate::format::number::{DecimalFormat, Numeric, format_number, parse_number_picture};
use crate::format::{Language, PictureError, language};
use crate::xdm::item::{Atomic, AtomicValue, Sequence};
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

/// An EQName's (namespace URI, local name), its leading and trailing white space removed: Q{uri}local, or a lexical
/// QName whose prefix the static context's namespaces bind (no prefix is no namespace - the default namespace is
/// not used). None for anything else, and for a prefix not bound.
fn eqname(name: &str, namespaces: &StaticNamespaces) -> Option<(String, String)> {
    let name = name.trim();
    if let Some(rest) = name.strip_prefix("Q{") {
        let (uri, local) = rest.split_once('}')?;
        return (!uri.contains('{') && is_ncname(local)).then(|| (uri.to_owned(), local.to_owned()));
    }
    match name.split_once(':') {
        Some((prefix, local)) if is_ncname(prefix) && is_ncname(local) => Some((namespaces.resolve(prefix)?, local.to_owned())),
        Some(_) => None,
        None => is_ncname(name).then(|| (String::new(), name.to_owned())),
    }
}

/// A decimal format's name (F&O 3.1 section 4.7.2): FODF1280 when it is not an EQName or its prefix is not bound.
fn decimal_format_name(name: &str, namespaces: &StaticNamespaces) -> Result<(String, String), XPathError> {
    eqname(name, namespaces).ok_or_else(|| XPathError::new("FODF1280", format!("{name} is not the name of a decimal format")))
}

/// fn:format-number($value, $picture, $decimal-format-name?): the decimal format is found first (FODF1280), then
/// the picture analyzed with its characters (FODF1310); an empty value is NaN.
fn format_number_call(call: &mut CallContext<'_>, args: &mut [Sequence]) -> R {
    let default_format = DecimalFormat::default();
    let formats = call.site.decimal_formats.as_deref();
    let format = match string_arg(args, 2).map(str::trim).filter(|name| !name.is_empty()) {
        None => formats.map_or(&default_format, |f| &f.unnamed),
        Some(name) => {
            let key = decimal_format_name(name, &call.site.namespaces)?;
            formats
                .and_then(|f| f.named.get(&key))
                .ok_or_else(|| XPathError::new("FODF1280", format!("the static context has no decimal format {name}")))?
        }
    };
    let picture = parse_number_picture(string_arg(args, 1).unwrap_or_default(), format).map_err(|e| picture_error("FODF1310", e))?;
    let not_numeric = || XPathError::new("XPTY0004", "the value of fn:format-number is not numeric");
    let value = match optional_atomic(&args[0]).map(Atomic::value) {
        None => Numeric::Double(f64::NAN),
        Some(AtomicValue::Integer(i)) => Numeric::Integer(i),
        Some(AtomicValue::Decimal(d)) => Numeric::Decimal(d),
        Some(AtomicValue::Double(v)) => Numeric::Double(*v),
        Some(AtomicValue::Float(v)) => Numeric::Float(*v),
        Some(
            AtomicValue::String(_)
            | AtomicValue::Boolean(_)
            | AtomicValue::QName(_)
            | AtomicValue::DateTime(_)
            | AtomicValue::Duration(_)
            | AtomicValue::Binary(_),
        ) => {
            return Err(not_numeric());
        }
    };
    Ok(string_of(format_number(value, &picture, format), Type::String))
}

/// fn:format-dateTime, fn:format-date and fn:format-time ($value, $picture, $language?, $calendar?, $place?): the
/// empty sequence for an empty value (the picture is not looked at); the calendar an EQName (FOFD1340 when it is
/// not one, or its prefix is not bound).
fn format_date_call(call: &mut CallContext<'_>, args: &mut [Sequence], kind: DateKind) -> R {
    let Some(value) = optional_atomic(&args[0]).and_then(Atomic::as_date_time) else {
        return Ok(Sequence::new());
    };
    let calendar_name = match string_arg(args, 3) {
        None => None,
        Some(name) => Some(
            eqname(name, &call.site.namespaces).ok_or_else(|| XPathError::new("FOFD1340", format!("the calendar {name} is not an EQName with a bound prefix")))?,
        ),
    };
    let calendar = match &calendar_name {
        None => CalendarRequest::Default,
        Some((uri, local)) if uri.is_empty() => CalendarRequest::Designator(local),
        Some(_) => CalendarRequest::Other,
    };
    let text = format_date_time(value, kind, string_arg(args, 1).unwrap_or_default(), string_arg(args, 2), calendar, string_arg(args, 4))
        .map_err(|e| XPathError::new(e.code, e.message))?;
    Ok(string_of(text, Type::String))
}

pub fn register_format_functions(lib: &mut FunctionLibrary) {
    for (local, param, kind) in [("format-dateTime", "xs:dateTime?", DateKind::DateTime), ("format-date", "xs:date?", DateKind::Date), ("format-time", "xs:time?", DateKind::Time)] {
        define(lib, FN_NAMESPACE, local, &[param, "xs:string"], move |call, args| format_date_call(call, args, kind));
        define(lib, FN_NAMESPACE, local, &[param, "xs:string", "xs:string?", "xs:string?", "xs:string?"], move |call, args| format_date_call(call, args, kind));
    }
    define(lib, FN_NAMESPACE, "format-integer", &["xs:integer?", "xs:string"], format_integer_call);
    define(lib, FN_NAMESPACE, "format-integer", &["xs:integer?", "xs:string", "xs:string?"], format_integer_call);
    define(lib, FN_NAMESPACE, "format-number", &["xs:numeric?", "xs:string"], format_number_call);
    define(lib, FN_NAMESPACE, "format-number", &["xs:numeric?", "xs:string", "xs:string?"], format_number_call);
}
