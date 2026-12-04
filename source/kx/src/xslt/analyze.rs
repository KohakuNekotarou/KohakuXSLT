//! xsl:analyze-string (XSLT 3.0 section 17.1): a string cut into the substrings a regular expression matches and
//! the ones between, each the context item in turn - a match with its captured substrings (section 17.2). A match of
//! the zero-length string moves on by one character, which joins the next non-matching substring.

use std::sync::Arc;

use super::XSLT_NAMESPACE;
use super::compile::{Compiler, static_error};
use super::eval::{Ctx, Transformer};
use super::group::Dynamic;
use super::instructions::{Avt, Body, Expr, Instr};
use super::out::Out;
use super::sort::fixed;
use crate::core::error::XPathError;
use crate::core::xmlchars;
use crate::regex::Regex;
use crate::tree::NodeKind;
use crate::xdm::item::{Atomic, Item};
use crate::xpath::functions::signature_type;
use crate::xpath::sequence_types::coerce_argument;

/// An xsl:analyze-string instruction: the content of xsl:matching-substring and xsl:non-matching-substring, when
/// there.
pub(crate) struct AnalyzeC {
    pub select: Expr,
    pub regex: Avt,
    pub flags: Option<Avt>,
    /// The regular expression, made when the stylesheet is compiled if regex and flags have no expression.
    pub compiled: Option<Arc<Regex>>,
    pub matching: Option<Body>,
    pub non_matching: Option<Body>,
}

/// A piece of the string: where it starts and ends (byte offsets), and for a match its captured substrings (0: the
/// whole match).
type Piece = (usize, usize, Option<Arc<[String]>>);

/// F&O's errors for a regular expression (FORX0002) and its flags (FORX0001) as section 17.1's: XTDE1140, XTDE1145.
fn regex_error(e: XPathError) -> XPathError {
    if e.code == "FORX0001" {
        XPathError::new("XTDE1145", e.message)
    } else if e.code == "FORX0002" {
        XPathError::new("XTDE1140", e.message)
    } else {
        e
    }
}

impl Compiler {
    /// xsl:analyze-string (section 17.1): select, regex and flags, then xsl:matching-substring?,
    /// xsl:non-matching-substring? and xsl:fallback* (XTSE0010 for another order), one of the first two at least
    /// (XTSE1130).
    pub(super) fn analyze_string(&mut self, e: u32) -> Result<Instr, XPathError> {
        let select = self.required_xpath(e, "select")?;
        let regex = self.required_avt(e, "regex")?;
        let flags = self.optional_avt(e, "flags")?;
        let (mut matching, mut non_matching, mut fallback) = (None, None, false);
        for c in self.children(e) {
            match self.doc.kind_of(c) {
                NodeKind::Element => match self.name(c) {
                    (XSLT_NAMESPACE, "matching-substring") if matching.is_none() && non_matching.is_none() && !fallback => matching = Some(self.body(c)?),
                    (XSLT_NAMESPACE, "non-matching-substring") if non_matching.is_none() && !fallback => non_matching = Some(self.body(c)?),
                    (XSLT_NAMESPACE, "fallback") => fallback = true,
                    (_, local) => return Err(static_error("XTSE0010", format!("{local} cannot be a child of xsl:analyze-string there"))),
                },
                NodeKind::Text if !self.doc.text_of(c).chars().all(xmlchars::is_whitespace) => {
                    return Err(static_error("XTSE0010", "xsl:analyze-string holds no text"));
                }
                _ => {}
            }
        }
        if matching.is_none() && non_matching.is_none() {
            return Err(static_error("XTSE1130", "xsl:analyze-string has neither xsl:matching-substring nor xsl:non-matching-substring"));
        }
        // Without expressions the regular expression is made now, and its errors are static (section 17.1 allows it).
        let compiled = match (fixed(&regex), flags.as_ref().map_or(Some(String::new()), fixed)) {
            (Some(pattern), Some(flags)) => Some(Arc::new(Regex::new(&pattern, &flags).map_err(regex_error)?)),
            _ => None,
        };
        Ok(Instr::AnalyzeString(Box::new(AnalyzeC { select, regex, flags, compiled, matching, non_matching })))
    }
}

impl Transformer {
    /// xsl:analyze-string (section 17.1): select's value as an xs:string? ("" for the empty sequence), cut by the
    /// regular expression (XTDE1140) with the flags (XTDE1145); each piece the context item, its place among them
    /// all the context position. A match's content sees its captured substrings, a non-match's none. There is no
    /// current template rule inside (section 6.8).
    pub(super) fn analyze_string(&self, a: &AnalyzeC, ctx: &mut Ctx<'_>, out: &mut dyn Out) -> Result<(), XPathError> {
        let value = coerce_argument(self.eval(&a.select, ctx)?, &signature_type("xs:string?"))?;
        let input = match value.first() {
            Some(Item::Atomic(v)) => v.as_str().unwrap_or("").to_owned(),
            _ => String::new(),
        };
        let regex = match &a.compiled {
            Some(regex) => regex.clone(),
            None => {
                let pattern = self.avt(&a.regex, ctx)?;
                let flags = match &a.flags {
                    Some(f) => self.avt(f, ctx)?,
                    None => String::new(),
                };
                ctx.dc.regex(&pattern, &flags).map_err(regex_error)?
            }
        };
        let mut pieces: Vec<Piece> = Vec::new();
        // from: where the next match is looked for; unmatched: where the current non-matching substring starts.
        let (mut from, mut unmatched) = (0, 0);
        while let Some(m) = regex.search(&input, from, &mut *ctx.dc)? {
            ctx.dc.tick()?;
            if m.start > unmatched {
                pieces.push((unmatched, m.start, None));
            }
            let captures: Arc<[String]> = (0..=regex.group_count()).map(|g| m.group(g).map_or_else(String::new, |(s, e)| input[s..e].to_owned())).collect();
            pieces.push((m.start, m.end, Some(captures)));
            if m.end > m.start {
                (from, unmatched) = (m.end, m.end);
            } else {
                match input[m.end..].chars().next() {
                    Some(c) => (from, unmatched) = (m.end + c.len_utf8(), m.end),
                    None => {
                        unmatched = input.len();
                        break;
                    }
                }
            }
        }
        if unmatched < input.len() {
            pieces.push((unmatched, input.len(), None));
        }
        let size = pieces.len();
        let saved = (ctx.item.take(), ctx.position, ctx.size, ctx.rule.take());
        let mut result = Ok(());
        for (i, (start, end, captures)) in pieces.into_iter().enumerate() {
            let body = if captures.is_some() { &a.matching } else { &a.non_matching };
            let Some(body) = body else {
                continue;
            };
            ctx.item = Some(Item::Atomic(Atomic::string(&input[start..end])));
            ctx.position = i + 1;
            ctx.size = size;
            result = ctx.dc.tick().and_then(|()| {
                let d = Dynamic { captures, ..ctx.state.dynamic() };
                self.with_dynamic(d, ctx, |t, ctx| t.body(body, ctx, out))
            });
            if result.is_err() {
                break;
            }
        }
        (ctx.item, ctx.position, ctx.size, ctx.rule) = saved;
        result
    }
}
