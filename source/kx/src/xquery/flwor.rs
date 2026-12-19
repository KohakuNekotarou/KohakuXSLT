//! The FLWOR expression (XQuery 3.1 section 3.12): its clauses in order, each passing every tuple it makes on to the
//! next, the variables of a tuple being the slots its clauses bind. order by and group by need the whole stream before
//! them: the clauses up to one are run with the tuples collected (the slots bound so far, copied), and the clauses
//! after it run once for each tuple the clause makes, the slots put back first.

use std::cmp::Ordering;
use std::collections::HashMap;

use crate::collation::Collation;
use crate::core::error::{Place, XPathError};
use crate::core::integer::Integer;
use crate::xdm::cast::cast;
use crate::xdm::deep_equal::{deep_equal, is_nan};
use crate::xdm::item::{Atomic, Item, Sequence};
use crate::xdm::operators::{CompareOp, value_compare};
use crate::xdm::types::Type;
use crate::xpath::DynamicContext;
use crate::xpath::context::Focus;
use crate::xpath::expr::{Expr, ExprPtr, append_to, atomize_optional, placed};
use crate::xpath::fn_core::{DistinctKey, distinct_key};
use crate::xpath::fn_hof::stable_order;
use crate::xpath::sequence_types::{SeqTypeC, describe_type, matches_sequence};
use crate::xslt::Out;

/// XPTY0004 unless value matches ty (SequenceType matching: no conversion).
pub(crate) fn check_type(value: &[Item], ty: Option<&SeqTypeC>, what: &str) -> Result<(), XPathError> {
    match ty {
        Some(t) if !matches_sequence(value, t) => Err(XPathError::new("XPTY0004", format!("the value of {what} does not match its type {}", describe_type(t)))),
        _ => Ok(()),
    }
}

/// The variables of a window condition: the item, its position, the item before and the item after.
#[derive(Default)]
pub(crate) struct WindowVars {
    pub current: Option<u32>,
    pub position: Option<u32>,
    pub previous: Option<u32>,
    pub next: Option<u32>,
}

impl WindowVars {
    fn bind(&self, items: &[Item], i: usize, dc: &mut DynamicContext) {
        if let Some(s) = self.current {
            *dc.slot(s) = vec![items[i].clone()];
        }
        if let Some(s) = self.position {
            *dc.slot(s) = vec![Item::Atomic(Atomic::integer(Integer::from(i as i64 + 1)))];
        }
        if let Some(s) = self.previous {
            *dc.slot(s) = i.checked_sub(1).map(|p| items[p].clone()).into_iter().collect();
        }
        if let Some(s) = self.next {
            *dc.slot(s) = items.get(i + 1).cloned().into_iter().collect();
        }
    }
}

pub(crate) struct WindowCondition {
    pub vars: WindowVars,
    pub when: ExprPtr,
}

pub(crate) struct Window {
    pub sliding: bool,
    pub slot: u32,
    pub ty: Option<SeqTypeC>,
    pub sequence: ExprPtr,
    pub start: WindowCondition,
    pub end: Option<WindowCondition>,
    /// "only end": a window whose end is never found is not made.
    pub only: bool,
}

pub(crate) struct GroupingSpec {
    /// The grouping variable: the last variable of its name once the binding expressions are bound.
    pub slot: u32,
    /// The binding expression ("$k := E") and the slot it binds in the tuples before grouping, as a let would.
    pub binding: Option<(u32, ExprPtr)>,
    pub ty: Option<SeqTypeC>,
    /// None: the default collation.
    pub collation: Option<String>,
}

pub(crate) struct OrderSpec {
    pub key: ExprPtr,
    pub descending: bool,
    pub empty_greatest: bool,
    pub collation: Option<String>,
}

pub(crate) enum Clause {
    For { slot: u32, position: Option<u32>, sequence: ExprPtr, allowing_empty: bool, ty: Option<SeqTypeC> },
    Let { slot: u32, value: ExprPtr, ty: Option<SeqTypeC> },
    Window(Box<Window>),
    Where(ExprPtr),
    Count(u32),
    /// live: the slots the clauses before bind (what a tuple is), the grouping specs' own among them.
    GroupBy { specs: Vec<GroupingSpec>, live: Vec<u32> },
    OrderBy { specs: Vec<OrderSpec>, live: Vec<u32> },
}

pub(crate) struct Flwor {
    pub clauses: Vec<Clause>,
    pub ret: ExprPtr,
    /// The default collation, for grouping and ordering specs that name none.
    pub default_collation: String,
}

/// A tuple held at an order by or group by: the values of the live slots, and its keys.
struct Tuple {
    values: Vec<Sequence>,
    keys: Vec<Option<Atomic>>,
}

/// Where the tuples that reach the end of a run go: their return values into a sequence or a node being built, or
/// themselves held for a blocking clause.
enum Sink<'s> {
    Return(&'s mut Sequence),
    Write(&'s mut dyn Out),
    Hold(&'s mut Vec<Tuple>),
}

/// The tuples the last blocking clause made, and the slots they bind; None: one tuple, binding nothing.
type Tuples = Option<(Vec<Tuple>, Vec<u32>)>;

impl Expr for Flwor {
    fn evaluate(&self, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Sequence, XPathError> {
        let mut out = Sequence::new();
        self.drive(&mut Sink::Return(&mut out), dc, focus)?;
        Ok(out)
    }

    #[allow(private_interfaces)]
    fn write(&self, dc: &mut DynamicContext, focus: Focus<'_>, out: &mut dyn Out) -> Result<(), XPathError> {
        self.drive(&mut Sink::Write(out), dc, focus)
    }
}

impl Flwor {
    /// The clauses in segments, each ending at a blocking clause, which takes the tuples held and makes those the
    /// next segment runs for; the last segment's tuples go to last.
    fn drive(&self, last: &mut Sink<'_>, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<(), XPathError> {
        let mut counters = vec![0i64; self.clauses.len()];
        let mut tuples: Tuples = None;
        let mut start = 0;
        loop {
            let end = (start..self.clauses.len()).find(|&i| matches!(self.clauses[i], Clause::GroupBy { .. } | Clause::OrderBy { .. })).unwrap_or(self.clauses.len());
            if end == self.clauses.len() {
                return self.segment(&tuples, start, end, &mut counters, last, dc, focus);
            }
            let mut held = Vec::new();
            self.segment(&tuples, start, end, &mut counters, &mut Sink::Hold(&mut held), dc, focus)?;
            tuples = Some(match &self.clauses[end] {
                Clause::GroupBy { specs, live } => self.group(held, specs, live, dc)?,
                Clause::OrderBy { specs, live } => (self.order(held, specs, dc)?, live.clone()),
                _ => unreachable!(),
            });
            start = end + 1;
        }
    }

    /// Clauses start..end, once for each of tuples (their slots restored first).
    #[allow(clippy::too_many_arguments)]
    fn segment(&self, tuples: &Tuples, start: usize, end: usize, counters: &mut [i64], sink: &mut Sink<'_>, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<(), XPathError> {
        let Some((list, slots)) = tuples else {
            return self.run(start, end, counters, sink, dc, focus);
        };
        for t in list {
            for (slot, value) in slots.iter().zip(&t.values) {
                *dc.slot(*slot) = value.clone();
            }
            self.run(start, end, counters, sink, dc, focus)?;
        }
        Ok(())
    }

    /// Clauses i..end for the tuple the slots hold now.
    fn run(&self, i: usize, end: usize, counters: &mut [i64], sink: &mut Sink<'_>, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<(), XPathError> {
        if i == end {
            return match sink {
                Sink::Return(out) => {
                    let more = self.ret.evaluate(dc, focus)?;
                    append_to(out, more, dc)
                }
                Sink::Write(out) => self.ret.write(dc, focus, *out),
                Sink::Hold(held) => {
                    let tuple = self.hold(&self.clauses[end], dc, focus)?;
                    for value in &tuple.values {
                        dc.charge_items(value)?;
                    }
                    held.push(tuple);
                    Ok(())
                }
            };
        }
        match &self.clauses[i] {
            Clause::For { slot, position, sequence, allowing_empty, ty } => {
                let items = sequence.evaluate(dc, focus)?;
                if items.is_empty() && *allowing_empty {
                    check_type(&[], ty.as_ref(), "a for variable")?;
                    dc.slot(*slot).clear();
                    if let Some(p) = position {
                        *dc.slot(*p) = vec![Item::Atomic(Atomic::integer(Integer::from(0)))];
                    }
                    return self.run(i + 1, end, counters, sink, dc, focus);
                }
                for (n, item) in items.into_iter().enumerate() {
                    let value = vec![item];
                    check_type(&value, ty.as_ref(), "a for variable")?;
                    *dc.slot(*slot) = value;
                    if let Some(p) = position {
                        *dc.slot(*p) = vec![Item::Atomic(Atomic::integer(Integer::from(n as i64 + 1)))];
                    }
                    self.run(i + 1, end, counters, sink, dc, focus)?;
                    dc.tick()?;
                }
                Ok(())
            }
            Clause::Let { slot, value, ty } => {
                let value = value.evaluate(dc, focus)?;
                check_type(&value, ty.as_ref(), "a let variable")?;
                *dc.slot(*slot) = value;
                self.run(i + 1, end, counters, sink, dc, focus)
            }
            Clause::Where(condition) => {
                if condition.truth(dc, focus)? {
                    self.run(i + 1, end, counters, sink, dc, focus)?;
                }
                Ok(())
            }
            Clause::Count(slot) => {
                counters[i] += 1;
                *dc.slot(*slot) = vec![Item::Atomic(Atomic::integer(Integer::from(counters[i])))];
                self.run(i + 1, end, counters, sink, dc, focus)
            }
            Clause::Window(w) => {
                let items = w.sequence.evaluate(dc, focus)?;
                for (s, e) in Self::windows(w, &items, dc, focus)? {
                    let value = items[s..=e].to_vec();
                    check_type(&value, w.ty.as_ref(), "a window variable")?;
                    *dc.slot(w.slot) = value;
                    w.start.vars.bind(&items, s, dc);
                    if let Some(end) = &w.end {
                        end.vars.bind(&items, e, dc);
                    }
                    self.run(i + 1, end, counters, sink, dc, focus)?;
                    dc.tick()?;
                }
                Ok(())
            }
            Clause::GroupBy { .. } | Clause::OrderBy { .. } => unreachable!(),
        }
    }

    /// The windows of items, as (first, last) positions, in the order of their first items (section 3.12.4).
    fn windows(w: &Window, items: &[Item], dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Vec<(usize, usize)>, XPathError> {
        let n = items.len();
        let starts = |i: usize, dc: &mut DynamicContext| -> Result<bool, XPathError> {
            w.start.vars.bind(items, i, dc);
            w.start.when.truth(dc, focus)
        };
        // The end of the window starting at s: the first item from s on that ends it, else (None) none does.
        let end_of = |s: usize, dc: &mut DynamicContext| -> Result<Option<usize>, XPathError> {
            let Some(end) = &w.end else {
                return Ok(Some(n - 1));
            };
            for e in s..n {
                w.start.vars.bind(items, s, dc);
                end.vars.bind(items, e, dc);
                if end.when.truth(dc, focus)? {
                    return Ok(Some(e));
                }
                dc.tick()?;
            }
            Ok(None)
        };
        let mut windows = Vec::new();
        let mut i = 0;
        while i < n {
            if !starts(i, dc)? {
                i += 1;
                continue;
            }
            if w.sliding {
                match end_of(i, dc)? {
                    Some(e) => windows.push((i, e)),
                    None if !w.only => windows.push((i, n - 1)),
                    None => {}
                }
                i += 1;
            } else if w.end.is_none() {
                // Up to the item before the next start.
                let mut e = i + 1;
                while e < n && !starts(e, dc)? {
                    e += 1;
                }
                windows.push((i, e - 1));
                i = e;
            } else {
                match end_of(i, dc)? {
                    Some(e) => {
                        windows.push((i, e));
                        i = e + 1;
                    }
                    None => {
                        if !w.only {
                            windows.push((i, n - 1));
                        }
                        i = n;
                    }
                }
            }
            dc.tick()?;
        }
        Ok(windows)
    }

    /// The tuple the slots hold, for the blocking clause: its live slots, and its keys (a group by's binding
    /// expressions bound first, as lets).
    fn hold(&self, clause: &Clause, dc: &mut DynamicContext, focus: Focus<'_>) -> Result<Tuple, XPathError> {
        let mut keys = Vec::new();
        let live = match clause {
            Clause::GroupBy { specs, live } => {
                for (slot, value) in specs.iter().filter_map(|s| s.binding.as_ref()) {
                    *dc.slot(*slot) = value.evaluate(dc, focus)?;
                }
                for spec in specs {
                    let key = atomize_optional(dc.slot_value(spec.slot).clone(), "a grouping key")?;
                    let value: Sequence = key.iter().cloned().map(Item::Atomic).collect();
                    check_type(&value, spec.ty.as_ref(), "a grouping variable")?;
                    keys.push(key);
                }
                live
            }
            Clause::OrderBy { specs, live } => {
                for spec in specs {
                    let key = atomize_optional(spec.key.evaluate(dc, focus)?, "an order by key")?;
                    // Untyped values are ordered as strings.
                    keys.push(match key {
                        Some(a) if a.ty() == Type::UntypedAtomic => Some(Atomic::string(a.as_str().unwrap_or_default().to_owned())),
                        k => k,
                    });
                }
                live
            }
            _ => unreachable!(),
        };
        Ok(Tuple { values: live.iter().map(|s| dc.slot_value(*s).clone()).collect(), keys })
    }

    fn collation(&self, named: Option<&String>, dc: &mut DynamicContext) -> Result<std::sync::Arc<Collation>, XPathError> {
        // An order spec's own collation is XQST0076 when unknown; the default collation's error stands (FOCH0002).
        match named {
            Some(uri) => dc.collation(uri).map_err(|e| XPathError::new("XQST0076", e.message)),
            None => dc.collation(&self.default_collation),
        }
    }

    /// group by: the tuples partitioned by their keys (deep-equal, each spec's collation), in the order the groups
    /// first appear; each group one tuple, its grouping variables the keys and its other variables the
    /// concatenation of the group's values.
    fn group(&self, held: Vec<Tuple>, specs: &[GroupingSpec], live: &[u32], dc: &mut DynamicContext) -> Result<(Vec<Tuple>, Vec<u32>), XPathError> {
        let collations = specs.iter().map(|s| self.collation(s.collation.as_ref(), dc)).collect::<Result<Vec<_>, _>>()?;
        let tz = dc.implicit_timezone;
        let mut buckets: HashMap<Vec<Option<DistinctKey>>, Vec<usize>> = HashMap::new();
        let mut groups: Vec<Tuple> = Vec::new();
        for tuple in held {
            let bucket = tuple.keys.iter().zip(&collations).map(|(k, c)| k.as_ref().map(|a| distinct_key(a, tz, c)).transpose()).collect::<Result<Vec<_>, _>>()?;
            let candidates = buckets.entry(bucket).or_default();
            let mut found = None;
            for &g in candidates.iter() {
                let mut same = true;
                for ((a, b), c) in groups[g].keys.iter().zip(&tuple.keys).zip(&collations) {
                    let (a, b): (Sequence, Sequence) = (a.iter().cloned().map(Item::Atomic).collect(), b.iter().cloned().map(Item::Atomic).collect());
                    if !deep_equal(&a, &b, tz, c)? {
                        same = false;
                        break;
                    }
                }
                if same {
                    found = Some(g);
                    break;
                }
            }
            match found {
                Some(g) => {
                    for (into, more) in groups[g].values.iter_mut().zip(tuple.values) {
                        into.extend(more);
                    }
                }
                None => {
                    candidates.push(groups.len());
                    groups.push(tuple);
                }
            }
            dc.tick()?;
        }
        for group in &mut groups {
            for (spec, key) in specs.iter().zip(&group.keys) {
                if let Some(i) = live.iter().position(|s| *s == spec.slot) {
                    group.values[i] = key.iter().cloned().map(Item::Atomic).collect();
                }
            }
        }
        Ok((groups, live.to_vec()))
    }

    /// order by: the tuples in the order of their keys, stable.
    fn order(&self, mut held: Vec<Tuple>, specs: &[OrderSpec], dc: &mut DynamicContext) -> Result<Vec<Tuple>, XPathError> {
        let collations = specs.iter().map(|s| self.collation(s.collation.as_ref(), dc)).collect::<Result<Vec<_>, _>>()?;
        for k in 0..specs.len() {
            promote_column(&mut held, k)?;
        }
        let tz = dc.implicit_timezone;
        let order = stable_order(held.len(), dc, |a, b| {
            for (k, spec) in specs.iter().enumerate() {
                let c = compare_keys(&held[a].keys[k], &held[b].keys[k], spec, &collations[k], tz)?;
                if c != Ordering::Equal {
                    return Ok(c == Ordering::Less);
                }
            }
            Ok(false)
        })?;
        let mut slots: Vec<Option<Tuple>> = held.into_iter().map(Some).collect();
        Ok(order.into_iter().filter_map(|i| slots[i].take()).collect())
    }
}

/// The values of order by key k brought to one primitive type (section 3.12.8): strings and URIs to xs:string,
/// numbers to xs:float or xs:double where one of those is among them; else XPTY0004 for two primitive types.
fn promote_column(tuples: &mut [Tuple], k: usize) -> Result<(), XPathError> {
    let class = |t: Type| match t.primitive() {
        Type::AnyUri => Type::String,
        p => p,
    };
    let mut kinds: Vec<Type> = Vec::new();
    for t in tuples.iter() {
        if let Some(a) = &t.keys[k] {
            let c = class(a.ty());
            if !kinds.contains(&c) {
                kinds.push(c);
            }
        }
    }
    if kinds.len() < 2 {
        return Ok(());
    }
    let target = if kinds.iter().all(|t| *t == Type::String) {
        Type::String
    } else if kinds.iter().all(|t| matches!(t, Type::Decimal | Type::Float)) {
        Type::Float
    } else if kinds.iter().all(|t| matches!(t, Type::Decimal | Type::Float | Type::Double)) {
        Type::Double
    } else {
        return Err(XPathError::new("XPTY0004", "the order by keys are of types that do not compare"));
    };
    for t in tuples.iter_mut() {
        if let Some(a) = &mut t.keys[k]
            && a.ty() != target
        {
            *a = cast(a, target, None)?;
        }
    }
    Ok(())
}

/// Two keys of one order spec: empty least puts the empty sequence first and NaN next, empty greatest puts NaN
/// after the other values and the empty sequence last; the rest by lt; descending reverses it all.
fn compare_keys(a: &Option<Atomic>, b: &Option<Atomic>, spec: &OrderSpec, collation: &Collation, tz: i16) -> Result<Ordering, XPathError> {
    let rank = |k: &Option<Atomic>| match (k, spec.empty_greatest) {
        (None, false) => 0,
        (None, true) => 3,
        (Some(x), false) if is_nan(x) => 1,
        (Some(x), true) if is_nan(x) => 2,
        (Some(_), false) => 2,
        (Some(_), true) => 1,
    };
    let ascending = match (a, b) {
        (Some(x), Some(y)) if !is_nan(x) && !is_nan(y) => {
            let less = |p: &Atomic, q: &Atomic| value_compare(CompareOp::Lt, p, q, tz, collation).map_err(|e| XPathError::new("XPTY0004", e.message));
            if less(x, y)? {
                Ordering::Less
            } else if less(y, x)? {
                Ordering::Greater
            } else {
                Ordering::Equal
            }
        }
        _ => rank(a).cmp(&rank(b)),
    };
    Ok(if spec.descending { ascending.reverse() } else { ascending })
}

pub(crate) fn make_flwor(flwor: Flwor, at: Place) -> ExprPtr {
    placed(at, flwor)
}
