//! The Unicode Collation Algorithm's family of collation URIs (F&O 3.1 section 5.3.3): read here into a UcaRequest,
//! which a host's UcaProvider turns into a collator.

use std::sync::Arc;

use super::{Collator, UCA};
use crate::xdm::cast::is_language;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Strength {
    Primary,
    Secondary,
    Tertiary,
    Quaternary,
    Identical,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Alternate {
    NonIgnorable,
    Shifted,
    /// UTS #10's blanked: the variable characters are ignored at every level but the identical one.
    Blanked,
}

/// The last group of characters the alternate parameter treats as variable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MaxVariable {
    Space,
    Punct,
    Symbol,
    Currency,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaseFirst {
    Upper,
    Lower,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReorderCode {
    Space,
    Punct,
    Symbol,
    Currency,
    Digit,
    /// A four-letter script code of ISO 15924 (whether it is one is the provider's to say).
    Script(String),
}

/// What a UCA collation URI asks for; a parameter it does not give has the default F&O states, or else this
/// implementation's (case_first None: the tailoring's own).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UcaRequest {
    pub fallback: bool,
    pub lang: Option<String>,
    pub version: Option<String>,
    pub strength: Strength,
    pub max_variable: MaxVariable,
    pub alternate: Alternate,
    pub backwards: bool,
    pub normalization: bool,
    pub case_level: bool,
    pub case_first: Option<CaseFirst>,
    pub numeric: bool,
    pub reorder: Vec<ReorderCode>,
}

impl Default for UcaRequest {
    fn default() -> Self {
        Self {
            fallback: true,
            lang: None,
            version: None,
            strength: Strength::Tertiary,
            max_variable: MaxVariable::Punct,
            alternate: Alternate::NonIgnorable,
            backwards: false,
            normalization: false,
            case_level: false,
            case_first: None,
            numeric: false,
            reorder: Vec::new(),
        }
    }
}

/// A host's implementation of the UCA.
pub trait UcaProvider: Send + Sync {
    /// A collator for request. With request.fallback it leaves out what it cannot do; an error is what it cannot do
    /// with fallback=no (or cannot do at all).
    fn open(&self, request: &UcaRequest) -> Result<Arc<dyn Collator>, String>;
    /// What it is ("ICU 77.1 ..."), for the tools to tell.
    fn description(&self) -> String;
}

fn yes_no(value: &str) -> Option<bool> {
    match value {
        "yes" => Some(true),
        "no" => Some(false),
        _ => None,
    }
}

fn reorder_codes(value: &str) -> Option<Vec<ReorderCode>> {
    value
        .split(',')
        .map(|code| match code {
            "space" => Some(ReorderCode::Space),
            "punct" => Some(ReorderCode::Punct),
            "symbol" => Some(ReorderCode::Symbol),
            "currency" => Some(ReorderCode::Currency),
            "digit" => Some(ReorderCode::Digit),
            c if c.len() == 4 && c.bytes().all(|b| b.is_ascii_alphabetic()) => Some(ReorderCode::Script(c.to_owned())),
            _ => None,
        })
        .collect()
}

/// Sets the parameter keyword of request to value; false when the keyword or the value is not one section 5.3.3
/// defines.
fn set(request: &mut UcaRequest, keyword: &str, value: &str) -> bool {
    match keyword {
        // Read before the others (an unknown value is yes).
        "fallback" => {}
        "lang" if is_language(value) => request.lang = Some(value.to_owned()),
        "version" => request.version = Some(value.to_owned()),
        "strength" => {
            request.strength = match value {
                "primary" | "1" => Strength::Primary,
                "secondary" | "2" => Strength::Secondary,
                "tertiary" | "3" => Strength::Tertiary,
                "quaternary" | "4" => Strength::Quaternary,
                "identical" | "5" => Strength::Identical,
                _ => return false,
            }
        }
        "maxVariable" => {
            request.max_variable = match value {
                "space" => MaxVariable::Space,
                "punct" => MaxVariable::Punct,
                "symbol" => MaxVariable::Symbol,
                "currency" => MaxVariable::Currency,
                _ => return false,
            }
        }
        "alternate" => {
            request.alternate = match value {
                "non-ignorable" => Alternate::NonIgnorable,
                "shifted" => Alternate::Shifted,
                "blanked" => Alternate::Blanked,
                _ => return false,
            }
        }
        "caseFirst" => {
            request.case_first = match value {
                "upper" => Some(CaseFirst::Upper),
                "lower" => Some(CaseFirst::Lower),
                _ => return false,
            }
        }
        "backwards" | "normalization" | "caseLevel" | "numeric" => {
            let Some(on) = yes_no(value) else { return false };
            match keyword {
                "backwards" => request.backwards = on,
                "normalization" => request.normalization = on,
                "caseLevel" => request.case_level = on,
                _ => request.numeric = on,
            }
        }
        "reorder" => match reorder_codes(value) {
            Some(codes) => request.reorder = codes,
            None => return false,
        },
        _ => return false,
    }
    true
}

/// The request uri makes, when it is one of the UCA family (the UCA path, then nothing or a query: "?" and
/// semicolon-separated keyword=value parameters, the last of a keyword winning; an empty one is skipped). An error -
/// why - when fallback=no and a keyword or value is not one section 5.3.3 defines; with fallback (yes, absent, or a
/// value other than no) such a parameter is left out.
pub fn parse_uca_uri(uri: &str) -> Option<Result<UcaRequest, String>> {
    let rest = uri.strip_prefix(UCA)?;
    let query = if rest.is_empty() { "" } else { rest.strip_prefix('?')? };
    let parameters: Vec<(&str, Option<&str>)> = query.split(';').filter(|p| !p.is_empty()).map(|p| p.split_once('=').map_or((p, None), |(k, v)| (k, Some(v)))).collect();
    let mut request = UcaRequest { fallback: parameters.iter().rev().find(|(k, _)| *k == "fallback").is_none_or(|(_, v)| *v != Some("no")), ..UcaRequest::default() };
    for (keyword, value) in parameters {
        let known = value.is_some_and(|v| set(&mut request, keyword, v));
        if !known && !request.fallback {
            return Some(Err(format!("the parameter {keyword}{} is not one this implementation knows", value.map(|v| format!("={v}")).unwrap_or_default())));
        }
    }
    Some(Ok(request))
}
