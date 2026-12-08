//! Sorting (XSLT 3.0 section 13): a sort key specification compiled (SortKey), its attribute value templates
//! evaluated once for a sort in the outer focus (KeyOrder), each item's sort key values computed once, and the items
//! put in a stable order by comparing those values only. xsl:for-each, xsl:apply-templates and xsl:perform-sort sort
//! their items here; xsl:for-each-group sorts its groups and xsl:merge compares its keys with the same parts.

use std::cmp::Ordering;
use std::sync::Arc;

use super::XSLT_NAMESPACE;
use super::compile::{Compiler, static_error};
use super::eval::{Ctx, Transformer};
use super::instructions::{Avt, AvtPart, Body, Expr};
use super::out::SequenceOut;
use crate::collation::{Collation, UCA};
use crate::core::error::XPathError;
use crate::core::xmlchars;
use crate::tree::NodeKind;
use crate::xdm::cast::{cast, is_language};
use crate::xdm::deep_equal::is_nan;
use crate::xdm::item::{Atomic, Item, Sequence, atomize};
use crate::xdm::operators::{CompareOp, compare_as_strings, value_compare};
use crate::xdm::types::Type;
use crate::xpath::DynamicContext;
use crate::xpath::fn_hof::stable_order;

/// One xsl:sort element: a sort key component (section 13.1).
pub(crate) struct SortKey {
    /// select, or "." when there is neither select nor content.
    pub select: Option<Expr>,
    pub body: Body,
    pub order: Option<Avt>,
    pub lang: Option<Avt>,
    pub collation: Option<Avt>,
    pub case_order: Option<Avt>,
    pub data_type: Option<Avt>,
    pub stable: Option<Avt>,
    /// XSLT 1.0 behavior: a sort key value of more than one item is its first item (section 13.1.2).
    pub first: bool,
    /// The element's base URI (a relative collation URI is resolved against it) and the default collation in effect
    /// there.
    pub base_uri: String,
    pub default_collation: String,
    /// The namespaces in scope, for a data-type that is a QName.
    pub bindings: Vec<(String, String)>,
}

/// How a data-type converts the sort key values before they are compared (section 13.1.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DataType {
    /// No data-type (or one in a namespace, whose effect is implementation-defined: none here): xs:untypedAtomic as
    /// xs:string, the rest as they are.
    Typed,
    /// fn:string.
    Text,
    /// fn:number.
    Number,
}

/// A sort key component's attribute value templates evaluated: how its values are compared.
pub(crate) struct KeyOrder {
    pub descending: bool,
    pub collation: Arc<Collation>,
    pub data_type: DataType,
}

/// One item's sort key values, a component's each: None for the empty sequence.
pub(crate) type SortValues = Vec<Option<Atomic>>;

/// Whether value is one an xsl:sort attribute takes (the effective value, trimmed): XTSE0020 when the value is fixed
/// in the stylesheet, XTDE0030 when an attribute value template gives it.
fn valid(attribute: &str, value: &str, bindings: &[(String, String)]) -> bool {
    match attribute {
        "order" => matches!(value, "ascending" | "descending"),
        "stable" => matches!(value, "yes" | "no" | "true" | "false" | "1" | "0"),
        "case-order" => matches!(value, "upper-first" | "lower-first"),
        "lang" => value.is_empty() || is_language(value),
        // text, number, or an EQName in a namespace (whose effect is implementation-defined).
        "data-type" => {
            if matches!(value, "text" | "number") {
                return true;
            }
            if let Some(rest) = value.strip_prefix("Q{")
                && let Some((uri, local)) = rest.split_once('}')
            {
                return !uri.is_empty() && xmlchars::is_ncname(local);
            }
            match value.split_once(':') {
                Some((prefix, local)) => xmlchars::is_ncname(prefix) && xmlchars::is_ncname(local) && bindings.iter().any(|(p, u)| p == prefix && !u.is_empty()),
                None => false,
            }
        }
        _ => true,
    }
}

/// The text of a value template that has no expressions.
pub(super) fn fixed(avt: &Avt) -> Option<String> {
    let mut out = String::new();
    for part in &avt.0 {
        match part {
            AvtPart::Text(t) => out.push_str(t),
            AvtPart::Expr(_) | AvtPart::First(_) => return None,
        }
    }
    Some(out)
}

impl Compiler {
    /// The xsl:sort children of e that come first, before anything else of its content - the comments, processing
    /// instructions and whitespace text before each set aside (whitespace text right before an xsl:sort goes
    /// whatever xml:space says, section 4.3) - and the children after the last of them.
    pub(super) fn leading_sorts(&self, e: u32) -> (Vec<u32>, Vec<u32>) {
        let children = self.children(e);
        let mut sorts = Vec::new();
        let mut end = 0;
        for (i, &child) in children.iter().enumerate() {
            match self.doc.kind_of(child) {
                NodeKind::Element if self.name(child) == (XSLT_NAMESPACE, "sort") => {
                    sorts.push(child);
                    end = i + 1;
                }
                NodeKind::Comment | NodeKind::ProcessingInstruction => {}
                NodeKind::Text if self.doc.text_of(child).chars().all(xmlchars::is_whitespace) => {}
                _ => break,
            }
        }
        (sorts, children[end..].to_vec())
    }

    /// A sort key specification (section 13.1): the xsl:sort elements sorts, in order. XTSE1015 for select with
    /// content, XTSE1017 for stable past the first; XTSE0020 for an attribute's fixed value it does not take.
    pub(super) fn sort_keys(&mut self, sorts: &[u32]) -> Result<Vec<SortKey>, XPathError> {
        self.key_specification(sorts, "XTSE1015")
    }

    /// The xsl:sort or xsl:merge-key elements (section 15.5: the rules of xsl:sort, without stable) as sort key
    /// components; with_content the error for one with a select attribute and content (XTSE1015, XTSE3200).
    pub(super) fn key_specification(&mut self, sorts: &[u32], with_content: &'static str) -> Result<Vec<SortKey>, XPathError> {
        let mut keys = Vec::with_capacity(sorts.len());
        for (i, &s) in sorts.iter().enumerate() {
            if i > 0 && self.attribute(s, "stable").is_some() {
                return Err(static_error("XTSE1017", "only the first xsl:sort of a sort key specification has a stable attribute"));
            }
            let select = self.optional_xpath(s, "select")?;
            let body = self.body(s)?;
            if select.is_some() && !body.is_empty() {
                return Err(static_error(with_content, format!("xsl:{} has both a select attribute and content", self.name(s).1)));
            }
            let select = match select {
                None if body.is_empty() => Some(self.xpath(s, ".")?),
                other => other,
            };
            let bindings = self.bindings(s);
            let mut avts = Vec::new();
            for attribute in ["order", "lang", "collation", "case-order", "data-type", "stable"] {
                let avt = self.optional_avt(s, attribute)?;
                if let Some(text) = avt.as_ref().and_then(fixed)
                    && !valid(attribute, text.trim_matches(xmlchars::is_whitespace), &bindings)
                {
                    return Err(static_error("XTSE0020", format!("{attribute}=\"{text}\" is not a value xsl:{} takes", self.name(s).1)));
                }
                avts.push(avt);
            }
            let mut avts = avts.into_iter();
            let mut next = || avts.next().flatten();
            let (order, lang, collation, case_order, data_type, stable) = (next(), next(), next(), next(), next(), next());
            let default_collation = self.static_context(s)?.default_collation;
            keys.push(SortKey { select, body, order, lang, collation, case_order, data_type, stable, first: self.version_1_0(s), base_uri: self.element_base_uri(s), default_collation, bindings });
        }
        Ok(keys)
    }
}

/// The order of two sort key values of one component (section 13.1.2): the empty sequence first, then NaN (NaN
/// values equal), strings by the collation, the rest by lt; descending reverses it. The values are those
/// prepare_column made comparable: an error of lt is XTDE1030.
pub(crate) fn compare_values(a: &Option<Atomic>, b: &Option<Atomic>, order: &KeyOrder, implicit_timezone: i16) -> Result<Ordering, XPathError> {
    let ascending = match (a, b) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Less,
        (Some(_), None) => Ordering::Greater,
        (Some(x), Some(y)) => match (is_nan(x), is_nan(y)) {
            (true, true) => Ordering::Equal,
            (true, false) => Ordering::Less,
            (false, true) => Ordering::Greater,
            (false, false) if compare_as_strings(x, y) => order.collation.compare(x.as_str().unwrap_or_default(), y.as_str().unwrap_or_default()),
            (false, false) => {
                let less = |p: &Atomic, q: &Atomic| value_compare(CompareOp::Lt, p, q, implicit_timezone, &order.collation).map_err(|e| XPathError::new("XTDE1030", e.message));
                if less(x, y)? {
                    Ordering::Less
                } else if less(y, x)? {
                    Ordering::Greater
                } else {
                    Ordering::Equal
                }
            }
        },
    };
    Ok(if order.descending { ascending.reverse() } else { ascending })
}

/// The values of component k made comparable by one lt (section 13.1.2): numbers promoted to the type they all
/// can be (xs:double if one is, else xs:float if one is); then XTDE1030 when two ordinary values do not compare
/// (each with the first: values lt compares fall into classes, and a value of a type without an order compares
/// with none).
pub(crate) fn prepare_column(values: &mut [SortValues], k: usize, implicit_timezone: i16) -> Result<(), XPathError> {
    let (mut double, mut float) = (false, false);
    for v in values.iter() {
        match v[k].as_ref().map(Atomic::ty) {
            Some(Type::Double) => double = true,
            Some(Type::Float) => float = true,
            _ => {}
        }
    }
    let target = if double { Some(Type::Double) } else if float { Some(Type::Float) } else { None };
    if let Some(target) = target {
        for v in values.iter_mut() {
            if let Some(a) = &mut v[k]
                && a.ty().is_numeric()
                && a.ty() != target
            {
                *a = cast(a, target, None)?;
            }
        }
    }
    let codepoint = Collation::codepoint();
    let mut first: Option<&Atomic> = None;
    for v in values.iter() {
        let Some(a) = &v[k] else {
            continue;
        };
        match first {
            None => first = Some(a),
            Some(r) => {
                if let Err(e) = value_compare(CompareOp::Lt, r, a, implicit_timezone, &codepoint) {
                    return Err(XPathError::new("XTDE1030", format!("the sort key values cannot be compared: {}", e.message)));
                }
            }
        }
    }
    Ok(())
}

/// The positions 0..values.len() in the order of their sort key values (section 13.1.1), stable.
pub(crate) fn sorted_order(values: &mut [SortValues], orders: &[KeyOrder], dc: &mut DynamicContext) -> Result<Vec<usize>, XPathError> {
    let tz = dc.implicit_timezone;
    for k in 0..orders.len() {
        prepare_column(values, k, tz)?;
        dc.tick()?;
    }
    let values: &[SortValues] = values;
    stable_order(values.len(), dc, |a, b| {
        for (k, order) in orders.iter().enumerate() {
            match compare_values(&values[a][k], &values[b][k], order, tz)? {
                Ordering::Equal => {}
                c => return Ok(c == Ordering::Less),
            }
        }
        Ok(false)
    })
}

impl Transformer {
    /// The attribute value templates of keys evaluated in the current focus (the instruction's): how each component
    /// compares (section 13.1). XTDE0030 for a value an attribute does not take, XTDE1035 for a collation this
    /// processor does not know; without collation, lang and case-order choose a UCA collation, and without those the
    /// default collation is used.
    pub(super) fn key_orders(&self, keys: &[SortKey], ctx: &mut Ctx<'_>) -> Result<Vec<KeyOrder>, XPathError> {
        let mut orders = Vec::with_capacity(keys.len());
        for key in keys {
            let value = |avt: &Option<Avt>, attribute: &str, ctx: &mut Ctx<'_>| -> Result<Option<String>, XPathError> {
                let Some(avt) = avt else {
                    return Ok(None);
                };
                let text = self.avt(avt, ctx)?.trim_matches(xmlchars::is_whitespace).to_owned();
                if !valid(attribute, &text, &key.bindings) {
                    return Err(XPathError::new("XTDE0030", format!("{attribute}=\"{text}\" is not a value xsl:sort takes")));
                }
                Ok(Some(text))
            };
            let descending = value(&key.order, "order", ctx)?.as_deref() == Some("descending");
            value(&key.stable, "stable", ctx)?;
            let data_type = match value(&key.data_type, "data-type", ctx)?.as_deref() {
                Some("text") => DataType::Text,
                Some("number") => DataType::Number,
                _ => DataType::Typed,
            };
            let lang = value(&key.lang, "lang", ctx)?.unwrap_or_default();
            let case_order = value(&key.case_order, "case-order", ctx)?;
            let uri = match &key.collation {
                Some(avt) => self.collation_uri(avt, &key.base_uri, ctx)?,
                None if !lang.is_empty() || case_order.is_some() => {
                    let mut parameters = Vec::new();
                    if !lang.is_empty() {
                        parameters.push(format!("lang={lang}"));
                    }
                    if let Some(c) = &case_order {
                        parameters.push(format!("caseFirst={}", if c == "upper-first" { "upper" } else { "lower" }));
                    }
                    format!("{UCA}?{}", parameters.join(";"))
                }
                None => key.default_collation.clone(),
            };
            let collation = ctx.dc.collation(&uri).map_err(|e| XPathError::new("XTDE1035", format!("xsl:sort names a collation this processor does not know ({})", e.message)))?;
            orders.push(KeyOrder { descending, collation, data_type });
        }
        Ok(orders)
    }

    /// The URI of the collation a collation attribute's value template gives, made absolute against base_uri.
    pub(super) fn collation_uri(&self, avt: &Avt, base_uri: &str, ctx: &mut Ctx<'_>) -> Result<String, XPathError> {
        let text = self.avt(avt, ctx)?.trim_matches(xmlchars::is_whitespace).to_owned();
        Ok(if crate::core::uri::is_absolute(&text) || base_uri.is_empty() { text } else { crate::core::uri::resolve_reference(&text, base_uri).unwrap_or(text) })
    }

    /// The sort key values of the context item (section 13.1.1): each component's select (or content) atomized,
    /// converted as its data-type says (XTTE1020 for more than one item - the first of them with XSLT 1.0 behavior).
    pub(super) fn sort_values(&self, keys: &[SortKey], orders: &[KeyOrder], ctx: &mut Ctx<'_>) -> Result<SortValues, XPathError> {
        let mut out = Vec::with_capacity(keys.len());
        for (key, order) in keys.iter().zip(orders) {
            ctx.dc.tick()?;
            let value = match &key.select {
                Some(select) => self.eval(select, ctx)?,
                // The content is evaluated in temporary output state (section 25.2).
                None => self.temporary(ctx, |s, ctx| {
                    let mut items = SequenceOut::new(&ctx.dc.meter());
                    s.body(&key.body, ctx, &mut items)?;
                    Ok(items.items)
                })?,
            };
            let mut atoms = Sequence::new();
            for item in &value {
                atomize(item, &mut atoms)?;
            }
            if atoms.len() > 1 {
                if !key.first {
                    return Err(XPathError::new("XTTE1020", format!("a sort key value is a sequence of {} items", atoms.len())));
                }
                atoms.truncate(1);
            }
            let atom = match atoms.pop() {
                Some(Item::Atomic(a)) => Some(a),
                _ => None,
            };
            out.push(match order.data_type {
                DataType::Text => Some(Atomic::string(atom.map(|a| a.canonical()).unwrap_or_default())),
                DataType::Number => Some(atom.and_then(|a| cast(&a, Type::Double, None).ok()).unwrap_or_else(|| Atomic::double(f64::NAN))),
                DataType::Typed => atom.map(|a| if a.ty() == Type::UntypedAtomic { Atomic::string(a.canonical()) } else { a }),
            });
        }
        // The values are kept, one list an item, until the items are in order.
        let kept = std::mem::size_of::<SortValues>() + out.iter().map(|v| std::mem::size_of::<Option<Atomic>>() + v.as_ref().and_then(Atomic::as_str).map_or(0, str::len)).sum::<usize>();
        ctx.dc.charge(kept as u64)?;
        Ok(out)
    }

    /// items in the order the sort key specification keys gives (section 13.1.1): each item's values computed once
    /// with it as the context item (its position in items, there is no current template rule), then a stable sort.
    pub(super) fn sort_items(&self, items: Sequence, keys: &[SortKey], ctx: &mut Ctx<'_>) -> Result<Sequence, XPathError> {
        let orders = self.key_orders(keys, ctx)?;
        let size = items.len();
        let mut values = Vec::with_capacity(size);
        let saved = (ctx.item.take(), ctx.position, ctx.size, ctx.rule.take());
        let mut result = Ok(());
        for (i, item) in items.iter().enumerate() {
            (ctx.item, ctx.position, ctx.size) = (Some(item.clone()), i + 1, size);
            match self.sort_values(keys, &orders, ctx) {
                Ok(v) => values.push(v),
                Err(e) => {
                    result = Err(e);
                    break;
                }
            }
        }
        (ctx.item, ctx.position, ctx.size, ctx.rule) = saved;
        result?;
        let order = sorted_order(&mut values, &orders, ctx.dc)?;
        let mut items: Vec<Option<Item>> = items.into_iter().map(Some).collect();
        Ok(order.into_iter().filter_map(|i| items[i].take()).collect())
    }
}
