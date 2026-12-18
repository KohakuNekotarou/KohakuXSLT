//! Numbering (XSLT 3.0 section 12) and decimal formats (section 5.4). xsl:number's place marker comes from its value,
//! or from the selected node's place among the nodes it counts - read from tables made once for each parent
//! (level="single" and "multiple") or each tree (level="any") when its patterns give one answer for a node - and is
//! written by its format tokens. The xsl:decimal-format declarations become the statically known decimal formats.

use std::collections::BTreeMap;
use std::sync::Arc;

use super::compile::{Compiler, static_error};
use super::eval::{Ctx, Transformer};
use super::instructions::{Avt, Expr, Instr};
use super::out::Out;
use super::patterns::Pattern;
use super::sort::fixed;
use crate::core::error::XPathError;
use crate::core::integer::Integer;
use crate::core::xmlchars;
use crate::format::number::DecimalFormat;
use crate::format::numbering::{numbering, write as write_numbering};
use crate::format::words::ordinal_mark;
use crate::format::{Language, is_language_tag, language};
use crate::regex::charset::{digit_zero, general_category};
use crate::regex::unicode_tables::Gc;
use crate::tree::{Axis, NodeKind, NodeRef, iterate_axis};
use crate::xdm::cast::cast;
use crate::xdm::item::{Item, Sequence, atomize};
use crate::xdm::types::Type;
use crate::xpath::context::DecimalFormats;
use crate::xpath::expr_path::tree_node_key;
use crate::xpath::fn_core::round_half_up;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Level {
    Single,
    Multiple,
    Any,
}

/// An xsl:number instruction (section 12).
pub(crate) struct NumberC {
    /// The instruction's number among the stylesheet's xsl:number instructions: its tables' key.
    pub id: usize,
    pub value: Option<Expr>,
    /// XSLT 1.0 behavior of value (section 12.2): its first item only, and NaN written for none or for one that is
    /// no integer.
    pub first: bool,
    pub select: Option<Expr>,
    pub level: Level,
    pub count: Option<Vec<Pattern>>,
    pub from: Option<Vec<Pattern>>,
    /// The count and from patterns see no local variable, so give one answer for a node: tables can be kept.
    pub tables: bool,
    pub format: Option<Avt>,
    pub lang: Option<Avt>,
    pub letter_value: Option<Avt>,
    pub ordinal: Option<Avt>,
    pub start_at: Option<Avt>,
    pub grouping_separator: Option<Avt>,
    pub grouping_size: Option<Avt>,
}

/// A table of numbers: (node index, number) in increasing order of index.
pub(crate) type NumberTable = Arc<Vec<(u32, u32)>>;

/// What a table is kept by: the instruction, what it counts without a count pattern (the kind and name of the node
/// numbered), and the parent (level="single", "multiple") or root (level="any") of the nodes it numbers.
pub(crate) type NumberTableKey = (usize, Option<(u8, String, String)>, super::functions::NodeKey);

/// Whether value (trimmed) is one the attribute takes: XTSE0020 when the value is fixed in the stylesheet, XTDE0030
/// when an attribute value template gives it.
fn valid(attribute: &str, value: &str) -> bool {
    let v = value.trim_matches(xmlchars::is_whitespace);
    match attribute {
        "lang" => v.is_empty() || is_language_tag(v),
        "letter-value" => matches!(v, "alphabetic" | "traditional"),
        "start-at" => start_at(v).is_some(),
        "grouping-size" => is_integer(v),
        _ => true,
    }
}

/// Whether s is in xs:integer's lexical space.
fn is_integer(s: &str) -> bool {
    let digits = s.strip_prefix(['+', '-']).unwrap_or(s);
    !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
}

/// A start-at value's integers (section 12.1: -?[0-9]+(\s+-?[0-9]+)*); None when it is not one.
fn start_at(text: &str) -> Option<Vec<Integer>> {
    let parts: Vec<&str> = text.split(xmlchars::is_whitespace).filter(|p| !p.is_empty()).collect();
    if parts.is_empty() {
        return None;
    }
    parts
        .iter()
        .map(|p| {
            let digits = p.strip_prefix('-').unwrap_or(p);
            if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            Integer::parse(p)
        })
        .collect()
}

impl Compiler {
    /// xsl:number (section 12): value, or select, level, count and from (XTSE0975 for both); the attributes that
    /// take a few values checked when they are fixed (XTSE0020).
    pub(super) fn number(&mut self, e: u32) -> Result<Instr, XPathError> {
        let value = self.optional_xpath(e, "value")?;
        let select = self.optional_xpath(e, "select")?;
        let level_text = self.owned(e, "level");
        let count_text = self.owned(e, "count");
        let from_text = self.owned(e, "from");
        if value.is_some() && (select.is_some() || level_text.is_some() || count_text.is_some() || from_text.is_some()) {
            return Err(static_error("XTSE0975", "xsl:number has a value attribute and select, level, count or from"));
        }
        let level = match level_text.as_deref().map(|t| t.trim_matches(xmlchars::is_whitespace)) {
            None | Some("single") => Level::Single,
            Some("multiple") => Level::Multiple,
            Some("any") => Level::Any,
            Some(other) => return Err(static_error("XTSE0020", format!("level=\"{other}\" is not single, multiple or any"))),
        };
        let mut tables = true;
        let mut patterns = |c: &mut Compiler, text: Option<String>| -> Result<Option<Vec<Pattern>>, XPathError> {
            let Some(text) = text else {
                return Ok(None);
            };
            let (patterns, sees_local) = c.pattern_seeing(e, &text)?;
            tables &= !sees_local;
            Ok(Some(patterns))
        };
        let count = patterns(self, count_text)?;
        let from = patterns(self, from_text)?;
        let number = NumberC {
            id: self.numbers,
            value,
            first: self.version_1_0(e),
            select,
            level,
            count,
            from,
            tables,
            format: self.optional_avt(e, "format")?,
            lang: self.optional_avt(e, "lang")?,
            letter_value: self.optional_avt(e, "letter-value")?,
            ordinal: self.optional_avt(e, "ordinal")?,
            start_at: self.optional_avt(e, "start-at")?,
            grouping_separator: self.optional_avt(e, "grouping-separator")?,
            grouping_size: self.optional_avt(e, "grouping-size")?,
        };
        self.numbers += 1;
        for (attribute, avt) in [("lang", &number.lang), ("letter-value", &number.letter_value), ("start-at", &number.start_at), ("grouping-size", &number.grouping_size)] {
            if let Some(text) = avt.as_ref().and_then(fixed)
                && !valid(attribute, &text)
            {
                return Err(static_error("XTSE0020", format!("{attribute}=\"{text}\" is not a value xsl:number takes")));
            }
        }
        Ok(Instr::Number(Box::new(number)))
    }

    /// The decimal formats the xsl:decimal-format declarations (module, element, import precedence) make (section 5.4): of
    /// each name's (the unnamed one's too) each attribute, the value given at the highest import precedence - two
    /// different values there are XTSE1290 - over the default; each format then checked (XTSE1295, XTSE1300).
    pub(super) fn decimal_format_declarations(&mut self, declarations: &[(usize, u32, u32)]) -> Result<DecimalFormats, XPathError> {
        type Name = Option<(String, String)>;
        let mut given: BTreeMap<(Name, &'static str), Vec<(u32, String)>> = BTreeMap::new();
        let mut names: Vec<Name> = vec![None];
        for &(module, e, precedence) in declarations {
            self.enter(module);
            let name = match self.owned(e, "name") {
                Some(text) => {
                    let q = self.qname(e, text.trim_matches(xmlchars::is_whitespace))?;
                    Some((q.uri.to_string(), q.local.to_string()))
                }
                None => None,
            };
            if !names.contains(&name) {
                names.push(name.clone());
            }
            for attribute in CHARACTERS.iter().chain(STRINGS.iter()) {
                let Some(value) = self.owned(e, attribute) else {
                    continue;
                };
                if CHARACTERS.contains(attribute) && value.chars().count() != 1 {
                    return Err(static_error("XTSE0020", format!("{attribute}=\"{value}\" is not one character")));
                }
                given.entry((name.clone(), *attribute)).or_default().push((precedence, value));
            }
        }
        let mut formats = DecimalFormats::default();
        for name in names {
            let mut format = DecimalFormat::default();
            for attribute in CHARACTERS.iter().chain(STRINGS.iter()) {
                let Some(values) = given.get(&(name.clone(), *attribute)) else {
                    continue;
                };
                let highest = values.iter().map(|(p, _)| *p).max().unwrap_or_default();
                let mut at_highest = values.iter().filter(|(p, _)| *p == highest).map(|(_, v)| v);
                let value = at_highest.next().cloned().unwrap_or_default();
                if at_highest.any(|v| *v != value) {
                    let which = name.as_ref().map_or_else(|| "the unnamed decimal format".to_owned(), |(_, local)| format!("the decimal format {local}"));
                    return Err(static_error("XTSE1290", format!("{which} has two values of {attribute} at one import precedence")));
                }
                set_property(&mut format, attribute, &value);
            }
            if digit_zero(format.zero_digit) != Some(format.zero_digit) {
                return Err(static_error("XTSE1295", format!("zero-digit {} is not a digit with the value zero", format.zero_digit)));
            }
            format.check().map_err(|why| static_error("XTSE1300", why))?;
            match name {
                Some(key) => {
                    formats.named.insert(key, format);
                }
                None => formats.unnamed = format,
            }
        }
        Ok(formats)
    }
}

/// The attributes of xsl:decimal-format that are one character, and the others (section 5.4).
const CHARACTERS: [&str; 9] = ["decimal-separator", "grouping-separator", "minus-sign", "exponent-separator", "percent", "per-mille", "zero-digit", "digit", "pattern-separator"];
const STRINGS: [&str; 2] = ["infinity", "NaN"];

fn set_property(format: &mut DecimalFormat, attribute: &str, value: &str) {
    let c = value.chars().next().unwrap_or_default();
    match attribute {
        "decimal-separator" => format.decimal_separator = c,
        "grouping-separator" => format.grouping_separator = c,
        "minus-sign" => format.minus_sign = c,
        "exponent-separator" => format.exponent_separator = c,
        "percent" => format.percent = c,
        "per-mille" => format.per_mille = c,
        "zero-digit" => format.zero_digit = c,
        "digit" => format.digit = c,
        "pattern-separator" => format.pattern_separator = c,
        "infinity" => format.infinity = value.to_owned(),
        "NaN" => format.nan = value.to_owned(),
        _ => {}
    }
}

/// What xsl:number counts: the nodes its count pattern matches, or without one the nodes of the numbered node's kind
/// and name (section 12.3).
enum Counter<'a> {
    Pattern(&'a [Pattern]),
    Like(NodeKind, String, String),
}

impl Counter<'_> {
    fn counts(&self, t: &Transformer, x: &NodeRef, ctx: &mut Ctx<'_>) -> Result<bool, XPathError> {
        match self {
            Counter::Pattern(patterns) => t.patterns_match(patterns, &Item::Node(x.clone()), ctx),
            Counter::Like(kind, uri, local) => Ok(x.kind() == *kind && x.local_name() == local.as_str() && x.namespace_uri() == uri.as_str()),
        }
    }

    /// What a table of this counter is kept by, besides the instruction and the node.
    fn key(&self) -> Option<(u8, String, String)> {
        match self {
            Counter::Pattern(_) => None,
            Counter::Like(kind, uri, local) => Some((*kind as u8, uri.clone(), local.clone())),
        }
    }
}

/// The number for node in a table (rows in increasing order of index).
fn looked_up(table: &[(u32, u32)], index: u32) -> u32 {
    table.binary_search_by_key(&index, |&(i, _)| i).map_or(0, |k| table[k].1)
}

/// The integer of a value of xsl:number's value attribute (section 12.2): xs:integer(round(number($V))) - an
/// xs:integer as it is; None for one that is no integer.
fn integer_of(item: &Item) -> Option<Integer> {
    let Item::Atomic(a) = item else {
        return None;
    };
    if let Some(i) = a.as_integer() {
        return Some(i.clone());
    }
    let d = cast(a, Type::Double, None).ok().and_then(|d| d.as_double()).unwrap_or(f64::NAN);
    let r = round_half_up(d);
    r.is_finite().then(|| Integer::from_f64(r))
}

/// integer_of, and XTDE0980 for a value that is no integer, or below zero. lenient (XSLT 1.0 behavior): one that
/// is no integer is None, to be written NaN.
fn place(item: &Item, lenient: bool) -> Result<Option<Integer>, XPathError> {
    let refused = || XPathError::new("XTDE0980", "a value of xsl:number's value attribute is no integer of 0 or more");
    match integer_of(item) {
        Some(i) if i.sign() < 0 => Err(refused()),
        Some(i) => Ok(Some(i)),
        None if lenient => Ok(None),
        None => Err(refused()),
    }
}

impl Transformer {
    /// xsl:number (section 12): the place marker - from value, or the selected node's place - rebased by start-at and
    /// written by the format attributes, as a text node.
    pub(super) fn number(&self, n: &NumberC, ctx: &mut Ctx<'_>, out: &mut dyn Out) -> Result<(), XPathError> {
        let mut not_a_number = false;
        let mut numbers: Vec<Integer> = match &n.value {
            Some(value) => {
                let value = self.eval(value, ctx)?;
                let mut atoms = Sequence::new();
                for item in &value {
                    atomize(item, &mut atoms)?;
                }
                if n.first {
                    atoms.truncate(1);
                    not_a_number = atoms.is_empty();
                }
                let mut numbers = Vec::with_capacity(atoms.len());
                for atom in &atoms {
                    match place(atom, n.first)? {
                        Some(i) => numbers.push(i),
                        None => not_a_number = true,
                    }
                }
                numbers
            }
            None => {
                let node = match &n.select {
                    Some(select) => match self.eval(select, ctx)?.as_slice() {
                        [Item::Node(node)] => node.clone(),
                        _ => return Err(XPathError::new("XTTE1000", "xsl:number's select attribute gives no single node")),
                    },
                    None => match &ctx.item {
                        Some(Item::Node(node)) => node.clone(),
                        _ => return Err(XPathError::new("XTTE0990", "xsl:number numbers the context item, and that is no node")),
                    },
                };
                self.outside(ctx, |s, ctx| s.place_marker(n, &node, ctx))?
            }
        };
        let attribute = |s: &Self, avt: &Option<Avt>, name: &str, ctx: &mut Ctx<'_>| -> Result<Option<String>, XPathError> {
            let Some(avt) = avt else {
                return Ok(None);
            };
            let text = s.avt(avt, ctx)?;
            if !valid(name, &text) {
                return Err(XPathError::new("XTDE0030", format!("{name}=\"{text}\" is not a value xsl:number takes")));
            }
            Ok(Some(text))
        };
        if let Some(text) = attribute(self, &n.start_at, "start-at", ctx)? {
            let starts = start_at(&text).unwrap_or_default();
            let one = Integer::from(1);
            for (i, number) in numbers.iter_mut().enumerate() {
                if let Some(s) = starts.get(i).or(starts.last()) {
                    *number = &(&*number + s) - &one;
                }
            }
        }
        let format = attribute(self, &n.format, "format", ctx)?.unwrap_or_else(|| "1".to_owned());
        let lang = attribute(self, &n.lang, "lang", ctx)?;
        attribute(self, &n.letter_value, "letter-value", ctx)?;
        // The variation asked of the ordinals: none for yes, 1 and true; any other value is one (section 12.4).
        let ordinal = attribute(self, &n.ordinal, "ordinal", ctx)?.and_then(|o| match o.trim_matches(xmlchars::is_whitespace) {
            "" | "no" | "0" | "false" => None,
            "yes" | "1" | "true" => Some(String::new()),
            variation => Some(variation.to_owned()),
        });
        let separator = attribute(self, &n.grouping_separator, "grouping-separator", ctx)?;
        let size = attribute(self, &n.grouping_size, "grouping-size", ctx)?;
        let grouping = match (separator, size) {
            (Some(separator), Some(size)) => {
                let size = size.trim_matches(xmlchars::is_whitespace);
                let size = size.parse::<i64>().unwrap_or(if size.starts_with('-') { 0 } else { i64::MAX });
                usize::try_from(size).ok().filter(|&s| s > 0).map(|s| (separator, s))
            }
            _ => None,
        };
        let language = lang.as_deref().and_then(|l| language(Some(l.trim_matches(xmlchars::is_whitespace)))).unwrap_or(Language::En);
        if not_a_number {
            // The one value XSLT 1.0 behavior keeps, where its number would be: after the prefix, before the suffix.
            let (prefix, suffix) = affixes(&format);
            return out.text(&format!("{prefix}NaN{suffix}"));
        }
        out.text(&format_place_marker(&numbers, &format, language, ordinal.as_deref(), grouping.as_ref()))
    }

    /// The place marker of node (section 12.3), with no current group, merge group or captured substrings.
    fn place_marker(&self, n: &NumberC, node: &NodeRef, ctx: &mut Ctx<'_>) -> Result<Vec<Integer>, XPathError> {
        let counter = match &n.count {
            Some(patterns) => Counter::Pattern(patterns),
            None => Counter::Like(node.kind(), node.namespace_uri().to_owned(), node.local_name().to_owned()),
        };
        if n.level == Level::Any {
            return Ok(self.any_number(n, &counter, node, ctx)?.into_iter().map(|c| Integer::from(i64::from(c))).collect());
        }
        // The ancestors-or-self up to the innermost one from matches: the innermost counted (level="single"), or
        // all counted (level="multiple").
        let mut counted = Vec::new();
        let mut x = Some(node.clone());
        while let Some(y) = x {
            if (n.level == Level::Multiple || counted.is_empty()) && counter.counts(self, &y, ctx)? {
                counted.push(y.clone());
            }
            if self.matches_from(n, &y, ctx)? {
                break;
            }
            x = y.parent();
        }
        counted.reverse();
        counted.iter().map(|a| Ok(Integer::from(i64::from(self.sibling_number(n, &counter, a, ctx)?)))).collect()
    }

    /// Whether x matches the from pattern, or is the root of its tree (section 12.3).
    fn matches_from(&self, n: &NumberC, x: &NodeRef, ctx: &mut Ctx<'_>) -> Result<bool, XPathError> {
        if x.parent().is_none() {
            return Ok(true);
        }
        match &n.from {
            Some(patterns) => self.patterns_match(patterns, &Item::Node(x.clone()), ctx),
            None => Ok(false),
        }
    }

    /// 1 + the count of a's preceding siblings counted: from the table of a's parent when n keeps tables.
    fn sibling_number(&self, n: &NumberC, counter: &Counter<'_>, a: &NodeRef, ctx: &mut Ctx<'_>) -> Result<u32, XPathError> {
        let Some(parent) = a.parent().filter(|_| a.slot == -1) else {
            // An attribute, a namespace node or a root: no siblings.
            return Ok(1);
        };
        if !n.tables {
            let mut k = 1;
            for x in iterate_axis(a, Axis::PrecedingSibling) {
                ctx.dc.tick()?;
                if counter.counts(self, &x, ctx)? {
                    k += 1;
                }
            }
            return Ok(k);
        }
        let key = (n.id, counter.key(), tree_node_key(&parent));
        let table = match ctx.state.number_table(&key) {
            Some(table) => table,
            None => {
                let mut rows = Vec::new();
                let mut k = 0;
                for x in iterate_axis(&parent, Axis::Child) {
                    ctx.dc.tick()?;
                    if counter.counts(self, &x, ctx)? {
                        k += 1;
                        rows.push((x.index, k));
                    }
                }
                let table = Arc::new(rows);
                ctx.state.keep_number_table(key, table.clone());
                table
            }
        };
        Ok(looked_up(&table, a.index).max(1))
    }

    /// level="any": the count of the nodes counted from the last one from matches up to node, in document order
    /// (attributes and namespace nodes other than node left out); None for none.
    fn any_number(&self, n: &NumberC, counter: &Counter<'_>, node: &NodeRef, ctx: &mut Ctx<'_>) -> Result<Option<u32>, XPathError> {
        if node.slot != -1 {
            let own = u32::from(counter.counts(self, node, ctx)?);
            let before = match node.parent() {
                Some(parent) if !self.matches_from(n, node, ctx)? => self.any_count(n, counter, &parent, ctx)?,
                _ => 0,
            };
            return Ok(Some(before + own).filter(|&c| c > 0));
        }
        Ok(Some(self.any_count(n, counter, node, ctx)?).filter(|&c| c > 0))
    }

    /// any_number for a node that is no attribute or namespace node: from the table of its tree when n keeps tables
    /// (one walk in document order), else counted walking back from it (its tree's nodes before it are the ones
    /// before it in the arena, back to the root).
    fn any_count(&self, n: &NumberC, counter: &Counter<'_>, node: &NodeRef, ctx: &mut Ctx<'_>) -> Result<u32, XPathError> {
        let mut root = node.clone();
        while let Some(parent) = root.parent() {
            root = parent;
        }
        if !n.tables {
            let mut c = 0;
            for i in (root.index..=node.index).rev() {
                ctx.dc.tick()?;
                let x = NodeRef::node(&node.doc, i);
                if counter.counts(self, &x, ctx)? {
                    c += 1;
                }
                if self.matches_from(n, &x, ctx)? {
                    break;
                }
            }
            return Ok(c);
        }
        let key = (n.id, counter.key(), tree_node_key(&root));
        let table = match ctx.state.number_table(&key) {
            Some(table) => table,
            None => {
                let mut rows = Vec::new();
                let mut k = 0;
                for x in iterate_axis(&root, Axis::DescendantOrSelf) {
                    ctx.dc.tick()?;
                    if self.matches_from(n, &x, ctx)? {
                        k = 0;
                    }
                    if counter.counts(self, &x, ctx)? {
                        k += 1;
                    }
                    rows.push((x.index, k));
                }
                let table = Arc::new(rows);
                ctx.state.keep_number_table(key, table.clone());
                table
            }
        };
        Ok(looked_up(&table, node.index))
    }
}

/// Whether c is alphanumeric for a format attribute (section 12.4): of the Unicode categories Nd, Nl, No, Lu, Ll, Lt,
/// Lm or Lo.
fn is_alphanumeric(c: char) -> bool {
    use Gc::*;
    matches!(general_category(c), Some(Lu | Ll | Lt | Lm | Lo | Nd | Nl | No))
}

/// A format attribute split (section 12.4) into its non-alphanumeric prefix, its alphanumeric format tokens - each
/// with the separator before it ("" before the first) - and its suffix. One with no format token is a prefix that
/// is the suffix too, around the token "1".
fn format_tokens(format: &str) -> (&str, Vec<(&str, &str)>, &str) {
    let mut runs: Vec<(bool, &str)> = Vec::new();
    let mut start = 0;
    let mut kind = None;
    for (i, c) in format.char_indices() {
        let alphanumeric = is_alphanumeric(c);
        if kind != Some(alphanumeric) {
            if let Some(k) = kind {
                runs.push((k, &format[start..i]));
            }
            start = i;
            kind = Some(alphanumeric);
        }
    }
    if let Some(k) = kind {
        runs.push((k, &format[start..]));
    }
    let mut prefix = "";
    let mut pending = "";
    let mut tokens: Vec<(&str, &str)> = Vec::new();
    for (alphanumeric, text) in runs {
        if alphanumeric {
            tokens.push((pending, text));
            pending = "";
        } else if tokens.is_empty() {
            prefix = text;
        } else {
            pending = text;
        }
    }
    let mut suffix = pending;
    if tokens.is_empty() {
        // A lone non-alphanumeric token is the prefix and the suffix.
        suffix = prefix;
        tokens.push(("", "1"));
    }
    (prefix, tokens, suffix)
}

/// The prefix and the suffix of a format attribute.
fn affixes(format: &str) -> (&str, &str) {
    let (prefix, _, suffix) = format_tokens(format);
    (prefix, suffix)
}

/// The place marker written by the format attribute (section 12.4): the nth number written by the nth format token
/// (the last for the ones after), after the separator before that token ("." before the first), between the prefix
/// and the suffix.
pub(crate) fn format_place_marker(numbers: &[Integer], format: &str, language: Language, ordinal: Option<&str>, grouping: Option<&(String, usize)>) -> String {
    let (prefix, tokens, suffix) = format_tokens(format);
    let mut out = String::from(prefix);
    for (i, number) in numbers.iter().enumerate() {
        let k = i.min(tokens.len() - 1);
        if i > 0 {
            out.push_str(if k == 0 { "." } else { tokens[k].0 });
        }
        out.push_str(&format_number_with(number, tokens[k].1, language, ordinal, grouping));
    }
    out.push_str(suffix);
    out
}

/// A token of decimal digits of one family (section 12.4's zeros then a one, and any other such token read as
/// fn:format-integer reads a decimal digit pattern): the family's zero and the width.
fn decimal_token(token: &str) -> Option<(char, usize)> {
    let mut zero = None;
    let mut width = 0;
    for c in token.chars() {
        let family = digit_zero(c)?;
        if zero.is_some_and(|z| z != family) {
            return None;
        }
        zero = Some(family);
        width += 1;
    }
    zero.map(|z| (z, width))
}

/// number written by token: a decimal digit token, a numbering sequence this processor has (the token 1 outside its
/// range), or else the token 1; a negative number (start-at makes them) as its magnitude after a minus sign.
fn format_number_with(number: &Integer, token: &str, language: Language, ordinal: Option<&str>, grouping: Option<&(String, usize)>) -> String {
    let negative = number.sign() < 0;
    let magnitude = if negative { -number } else { number.clone() };
    let body = match decimal_token(token) {
        Some((zero, width)) => decimal(&magnitude, zero, width, ordinal, language, grouping),
        None => numbering(token)
            .and_then(|sequence| write_numbering(&magnitude, sequence, ordinal, language))
            .unwrap_or_else(|| decimal(&magnitude, '0', 1, ordinal, language, grouping)),
    };
    if negative { format!("-{body}") } else { body }
}

/// magnitude in the digits from zero, at least width of them, with the grouping separator before each group of
/// size digits (counted from the right), and the language's mark of an ordinal when one is asked for.
fn decimal(magnitude: &Integer, zero: char, width: usize, ordinal: Option<&str>, language: Language, grouping: Option<&(String, usize)>) -> String {
    let digits = magnitude.to_string();
    let count = digits.len().max(width);
    let mut out = String::with_capacity(count * 2);
    for (i, d) in std::iter::repeat_n(b'0', count - digits.len()).chain(digits.bytes()).enumerate() {
        if i > 0
            && let Some((separator, size)) = grouping
            && (count - i).is_multiple_of(*size)
        {
            out.push_str(separator);
        }
        out.push(char::from_u32(zero as u32 + u32::from(d.wrapping_sub(b'0'))).unwrap_or(zero));
    }
    if let Some(variation) = ordinal {
        out.push_str(ordinal_mark(&digits, language, variation));
    }
    out
}
