//! The map instructions (XSLT 3.0 section 21.3): xsl:map, the maps its content gives merged, and xsl:map-entry, a
//! map of one entry.

use std::sync::{Arc, LazyLock};

use super::compile::{Compiler, static_error};
use super::eval::{Ctx, Transformer};
use super::instructions::{Expr, Instr};
use super::iterate::Ending;
use super::out::{Out, SequenceOut};
use crate::core::error::XPathError;
use crate::xdm::item::{Atomic, Item};
use crate::xdm::map::MapItem;
use crate::xdm::types::Type;
use crate::xpath::functions::signature_type;
use crate::xpath::sequence_types::{SeqTypeC, coerce_argument};

/// An xsl:map-entry: its key, and its value (select's or the content's, as it is).
pub(crate) struct MapEntryC {
    pub key: Expr,
    pub value: Ending,
}

impl Compiler {
    /// xsl:map or xsl:map-entry (local): select or the content of xsl:map-entry, not both (XTSE3280; xsl:fallback
    /// is no content).
    pub(super) fn map_instruction(&mut self, e: u32, local: &str) -> Result<Instr, XPathError> {
        if local == "map" {
            return Ok(Instr::Map(self.body(e)?));
        }
        let key = self.required_xpath(e, "key")?;
        let select = self.optional_xpath(e, "select")?;
        let body = self.body(e)?;
        if select.is_some() && !body.is_empty() {
            return Err(static_error("XTSE3280", "xsl:map-entry has both a select attribute and content"));
        }
        Ok(Instr::MapEntry(Box::new(MapEntryC { key, value: Ending { select, body } })))
    }
}

impl Transformer {
    /// xsl:map: the maps the content gives, merged - XTTE3375 for an item that is no map, XTDE3365 for a key in two
    /// of them.
    pub(super) fn xsl_map(&self, body: &[Instr], ctx: &mut Ctx<'_>, out: &mut dyn Out) -> Result<(), XPathError> {
        let mut items = SequenceOut::new(&ctx.dc.meter());
        self.body(body, ctx, &mut items)?;
        let mut merged = MapItem::new();
        for item in &items.items {
            let Item::Map(map) = item else {
                return Err(XPathError::new("XTTE3375", "the content of xsl:map gives an item that is not a map"));
            };
            for entry in map.shared_entries() {
                if merged.get(&entry.0).is_some() {
                    return Err(XPathError::new("XTDE3365", format!("the key {} is in two of the maps xsl:map merges", entry.0.canonical())));
                }
                merged.insert_shared(entry.clone());
                ctx.dc.check_length(merged.size())?;
                ctx.dc.tick()?;
            }
        }
        out.item(&Item::Map(Arc::new(merged)))
    }

    /// xsl:map-entry: the key converted to xs:anyAtomicType by the function conversion rules (an xs:untypedAtomic
    /// one then made an xs:string), the value as it is.
    pub(super) fn xsl_map_entry(&self, m: &MapEntryC, ctx: &mut Ctx<'_>, out: &mut dyn Out) -> Result<(), XPathError> {
        static KEY: LazyLock<SeqTypeC> = LazyLock::new(|| signature_type("xs:anyAtomicType"));
        let key = coerce_argument(self.eval(&m.key, ctx)?, &KEY)?;
        let Some(Item::Atomic(key)) = key.into_iter().next() else {
            return Err(XPathError::new("XPTY0004", "the key of xsl:map-entry is not one atomic value"));
        };
        let key = if key.ty() == Type::UntypedAtomic { Atomic::string(key.canonical()) } else { key };
        let value = match &m.value.select {
            Some(select) => self.eval(select, ctx)?,
            None => {
                let mut items = SequenceOut::new(&ctx.dc.meter());
                self.body(&m.value.body, ctx, &mut items)?;
                items.items
            }
        };
        let mut map = MapItem::new();
        map.insert(key, value);
        out.item(&Item::Map(Arc::new(map)))
    }
}
