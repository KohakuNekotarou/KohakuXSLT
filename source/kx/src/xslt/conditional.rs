//! Conditional content construction (XSLT 3.0 section 8.4): xsl:on-empty and xsl:on-non-empty, the sequence
//! constructor holding either compiled into one Instr::Conditional, and xsl:where-populated. The other instructions'
//! results are recorded first, in turn; whether any of their items is not vacuous then decides which of the two is
//! evaluated - each xsl:on-non-empty in its place among them, or xsl:on-empty instead of them (the outcome of
//! section 8.4.4's algorithm).

use super::compile::{Compiler, static_error};
use super::eval::{Ctx, Transformer, located};
use super::instructions::Instr;
use super::iterate::Ending;
use super::out::Out;
use super::record::RecordingOut;
use crate::core::error::XPathError;

impl Compiler {
    /// xsl:on-empty, xsl:on-non-empty (the content model of xsl:sequence: select or the content, XTSE3185 for both)
    /// or xsl:where-populated (local).
    pub(super) fn conditional_instruction(&mut self, e: u32, local: &str) -> Result<Instr, XPathError> {
        if local == "where-populated" {
            return Ok(Instr::WherePopulated(self.body(e)?));
        }
        let select = self.optional_xpath(e, "select")?;
        let body = self.body(e)?;
        if select.is_some() && !body.is_empty() {
            return Err(static_error("XTSE3185", format!("xsl:{local} has both a select attribute and content")));
        }
        let ending = Box::new(Ending { select, body });
        Ok(if local == "on-empty" { Instr::OnEmpty(ending) } else { Instr::OnNonEmpty(ending) })
    }
}

/// Whether a sequence constructor has an xsl:on-empty or xsl:on-non-empty, so that it is to be an
/// Instr::Conditional; XTSE0010 for a second xsl:on-empty, or one that an instruction, text or a literal result
/// element follows (section 8.4.2: xsl:fallback and stripped whitespace may).
pub(super) fn is_conditional(body: &[Instr]) -> Result<bool, XPathError> {
    let empties = body.iter().filter(|i| matches!(i, Instr::OnEmpty(_))).count();
    if empties > 1 {
        return Err(static_error("XTSE0010", "a sequence constructor has one xsl:on-empty at most"));
    }
    if empties == 1 && !matches!(body.last(), Some(Instr::OnEmpty(_))) {
        return Err(static_error("XTSE0010", "xsl:on-empty is followed by another instruction"));
    }
    Ok(empties == 1 || body.iter().any(|i| matches!(i, Instr::OnNonEmpty(_))))
}

impl Transformer {
    /// A sequence constructor with xsl:on-empty or xsl:on-non-empty (sections 8.4.2 to 8.4.4).
    pub(super) fn conditional(&self, body: &[Instr], ctx: &mut Ctx<'_>, out: &mut dyn Out) -> Result<(), XPathError> {
        let mut recorded: Vec<Option<RecordingOut>> = Vec::with_capacity(body.len());
        let mut filled = false;
        // Each instruction is evaluated apart, so the place the one before it gives is kept here.
        let mut at = None;
        for instruction in body {
            if let Instr::At(module, line) = instruction {
                at = Some((module, *line));
                recorded.push(None);
                continue;
            }
            if matches!(instruction, Instr::OnEmpty(_) | Instr::OnNonEmpty(_)) {
                recorded.push(None);
                continue;
            }
            let mut r = RecordingOut::marking(out.keeps_marks(), &ctx.dc.meter());
            self.body(std::slice::from_ref(instruction), ctx, &mut r).map_err(|e| located(e, at))?;
            filled = filled || r.has_content();
            recorded.push(Some(r));
        }
        if filled {
            let mut at = None;
            for (instruction, r) in body.iter().zip(recorded) {
                match (instruction, r) {
                    (_, Some(r)) => r.replay(out)?,
                    (Instr::At(module, line), None) => at = Some((module, *line)),
                    (Instr::OnNonEmpty(ending), None) => self.ending(ending, ctx, out).map_err(|e| located(e, at))?,
                    _ => {}
                }
            }
            return Ok(());
        }
        match body.last() {
            Some(Instr::OnEmpty(ending)) => self.ending(ending, ctx, out).map_err(|e| located(e, at)),
            _ => recorded.iter().flatten().try_for_each(|r| r.replay(out)),
        }
    }

    /// xsl:where-populated (section 8.4.1): the content's items at the top level that are not deemed empty.
    pub(super) fn where_populated(&self, body: &[Instr], ctx: &mut Ctx<'_>, out: &mut dyn Out) -> Result<(), XPathError> {
        let mut recorded = RecordingOut::building(out.keeps_marks(), &ctx.dc.meter());
        self.body(body, ctx, &mut recorded)?;
        recorded.replay_populated(out)
    }
}
