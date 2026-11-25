//! The option parameter conventions (F&O 3.1 section 1.5): an option is the entry of the options map whose key is
//! the same key as its name (an xs:string, an xs:untypedAtomic, an xs:anyURI ...); its value is converted to the
//! option's type by the function conversion rules (XPTY0004 or FORG0001 when it does not convert). Entries of other
//! names are not looked at.

use std::sync::LazyLock;

use super::functions::signature_type;
use super::sequence_types::{SeqTypeC, coerce_argument};
use crate::core::error::XPathError;
use crate::xdm::item::{Atomic, Item, Sequence};
use crate::xdm::map::MapItem;
use crate::xdm::types::Type;

/// The value of the option name converted to ty; None when the map has no such entry.
pub fn option_value(options: &MapItem, name: &str, ty: &SeqTypeC) -> Result<Option<Sequence>, XPathError> {
    match options.get(&Atomic::string(name)) {
        Some(value) => Ok(Some(coerce_argument(value.clone(), ty)?)),
        None => Ok(None),
    }
}

/// An option of type xs:boolean.
pub fn boolean_option(options: &MapItem, name: &str) -> Result<Option<bool>, XPathError> {
    static BOOLEAN: LazyLock<SeqTypeC> = LazyLock::new(|| SeqTypeC::atomic(Type::Boolean, false));
    Ok(option_value(options, name, &BOOLEAN)?.map(|v| matches!(v.first(), Some(Item::Atomic(a)) if a.as_bool() == Some(true))))
}

/// An option of type xs:string.
pub fn string_option(options: &MapItem, name: &str) -> Result<Option<String>, XPathError> {
    static STRING: LazyLock<SeqTypeC> = LazyLock::new(|| SeqTypeC::atomic(Type::String, false));
    Ok(option_value(options, name, &STRING)?.map(|v| match v.first() {
        Some(Item::Atomic(a)) => a.as_str().unwrap_or_default().to_owned(),
        _ => String::new(),
    }))
}

/// An option whose type is a function test (ty, as XPath writes it): the function, coerced to it.
pub fn function_option(options: &MapItem, name: &str, ty: &str) -> Result<Option<Item>, XPathError> {
    Ok(option_value(options, name, &signature_type(ty))?.and_then(|v| v.into_iter().next()))
}

/// The map of an options argument (map(*): the conversion made sure of it).
pub fn options_map(arg: &[Item]) -> Result<&MapItem, XPathError> {
    match arg.first() {
        Some(Item::Map(m)) => Ok(m),
        _ => Err(XPathError::new("XPTY0004", "the options argument must be a map")),
    }
}
