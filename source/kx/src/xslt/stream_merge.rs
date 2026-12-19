//! xsl:merge with merge sources read as a stream (XSLT 3.0 section 15.4). A merge source with streamable="yes",
//! for-each-source, only streamable accumulators, no sort-before-merge and a select that is a plain path down from the document
//! node (source_document::downward_path) reads each of its documents a step at a time: each element the path
//! selects is cut from the stream with its ancestors when its start has been read, and the select (inside
//! fn:snapshot, as section 15.4 has it) evaluated on that cut gives its items. The inputs are then merged a group at
//! a time: the smallest merge key among the items each input has ready, and every item with that key, by source,
//! input sequence and arrival, so that the groups and their order are those the inputs read whole give. Only the
//! items each input has ready are kept, and the group being processed.
//!
//! Errors that the inputs read whole would raise before any output (an input out of order, keys that do not
//! compare) come when the stream reaches them, after the output for the groups before.

use std::cmp::Ordering;
use std::collections::VecDeque;
use std::sync::Arc;

use super::accumulators::{end_stream, stream_applicable};
use super::eval::{Ctx, Transformer};
use super::group::{Anchors, Dynamic, Merge, MergeFrame, MergeSource, compare_keys, incomparable};
use super::out::Out;
use super::sort::{KeyOrder, SortValues, prepare_column};
use crate::xpath::fn_hof::stable_order;
use crate::collation::Collation;
use crate::core::error::XPathError;
use crate::tree::NodeRef;
use crate::tree::stream::{StreamCursor, StreamStep};
use crate::xdm::item::{Atomic, Item, Sequence, string_value};
use crate::xdm::operators::{CompareOp, value_compare};
use crate::xml::{ParseOptions, XmlPull};
use crate::xpath::functions::signature_type;
use crate::xpath::sequence_types::coerce_argument;

#[cfg(test)]
thread_local! {
    /// How many xsl:merge instructions this thread has evaluated with an input read as a stream.
    pub(super) static MERGES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The most documents one xsl:merge reads as a stream at once; those after are read whole. A stream holds little
/// (its reader's buffer), but an open file: this stays under the 1,024 a Linux process may have open by default.
const MAX_STREAMED: usize = 1000;

/// An input sequence of an xsl:merge, before it is merged: read whole, or the octets of a document to be read as a
/// stream. source: its merge source.
pub(crate) enum Fed {
    Whole { source: usize, items: Sequence },
    Stream { source: usize, absolute: String, reader: Box<dyn std::io::Read + Send>, accumulators: Vec<usize> },
}

/// An input sequence being merged: what is left of it (read whole, or the stream and the items of the last cut not
/// yet taken), the item it has ready with its merge key values, and the key values of the item before.
struct Feed<'a> {
    source: usize,
    whole: std::vec::IntoIter<Item>,
    stream: Option<(StreamCursor<'a>, String)>,
    pending: VecDeque<Item>,
    head: Option<(Item, SortValues)>,
    previous: Option<SortValues>,
}

impl Transformer {
    /// The input sequences of m's merge sources, in order: each document of a source that may be read as a stream
    /// opened (when no document of that URI has been read, a resolver reads it, and fewer than MAX_STREAMED are
    /// streamed), the others read whole as merge_inputs reads them.
    pub(super) fn merge_feeds(&self, m: &Merge, ctx: &mut Ctx<'_>) -> Result<Vec<Fed>, XPathError> {
        let mut fed = Vec::new();
        let mut streamed = 0;
        for (k, source) in m.sources.iter().enumerate() {
            let (Some(_), Anchors::Sources(uris)) = (&source.path, &source.anchors) else {
                for items in self.merge_inputs(source, ctx)? {
                    fed.push(Fed::Whole { source: k, items });
                }
                continue;
            };
            let uris = coerce_argument(self.eval(uris, ctx)?, &signature_type("xs:string*"))?;
            let size = uris.len();
            for (i, uri) in uris.iter().enumerate() {
                let text = string_value(uri)?;
                let absolute = if crate::core::uri::is_absolute(&text) || source.base_uri.is_empty() { text.clone() } else { crate::core::uri::resolve_reference(&text, &source.base_uri).unwrap_or(text) };
                let resolver = ctx.dc.resources.resolver.clone();
                // The accumulators applicable to it streamed (section 18.2.2): each declared streamable, or it is read whole.
                let accumulators = (self.stylesheet.accumulators.is_empty() || self.all_streamable(&source.accumulators)).then(|| self.streamed_list(&source.accumulators));
                if let Some(accumulators) = accumulators
                    && streamed < MAX_STREAMED
                    && !absolute.contains('#')
                    && !ctx.dc.resources.documents.contains_key(&absolute)
                    && let Some(resolver) = resolver
                {
                    ctx.dc.check_readable(&absolute)?;
                    let reader = match resolver.open(&absolute, &source.base_uri) {
                        crate::xml::Opened::Read { reader, .. } => reader,
                        crate::xml::Opened::Refused(why) | crate::xml::Opened::Failed(why) => return Err(XPathError::new("FODC0002", format!("cannot read {absolute}: {why}"))),
                    };
                    streamed += 1;
                    fed.push(Fed::Stream { source: k, absolute, reader, accumulators });
                    continue;
                }
                let doc = self.read_source(ctx, &absolute, &source.base_uri, &source.accumulators, source.streamable, source.instance)?;
                let saved = (ctx.item.replace(Item::Node(NodeRef::root(&doc))), ctx.position, ctx.size);
                (ctx.position, ctx.size) = (i + 1, size);
                let items = self.eval(&source.select, ctx);
                (ctx.item, ctx.position, ctx.size) = saved;
                fed.push(Fed::Whole { source: k, items: items? });
            }
        }
        Ok(fed)
    }

    /// xsl:merge with inputs read as a stream: each input's first item made ready, then group after group - the
    /// smallest key ready, the items with that key taken from each input in turn (each input making its next item
    /// ready), and the action evaluated with the first of them as the context item. last() is not asked for in the
    /// action (Compiler::merge); the number of groups is not known until the end.
    pub(super) fn merge_streamed(&self, m: &Merge, orders: &[Vec<KeyOrder>], fed: Vec<Fed>, ctx: &mut Ctx<'_>, out: &mut dyn Out) -> Result<(), XPathError> {
        #[cfg(test)]
        MERGES.with(|n| n.set(n.get() + 1));
        let resources = ctx.dc.resources.clone();
        let options: Vec<ParseOptions> = fed
            .iter()
            .map(|f| match f {
                Fed::Stream { absolute, .. } => ParseOptions { base_uri: absolute.clone(), decoder: resources.decoder.clone(), resolver: resources.resolver.clone(), stop: ctx.dc.stop_hook(), ..ParseOptions::default() },
                Fed::Whole { .. } => ParseOptions::default(),
            })
            .collect();
        let mut feeds = Vec::with_capacity(fed.len());
        let mut accumulated = Vec::new();
        for (f, options) in fed.into_iter().zip(&options) {
            feeds.push(match f {
                Fed::Whole { source, items } if m.sources[source].sort_before_merge => {
                    let items = self.sorted_input(m, orders, source, items, ctx)?;
                    Feed { source, whole: items.into_iter(), stream: None, pending: VecDeque::new(), head: None, previous: None }
                }
                Fed::Whole { source, items } => Feed { source, whole: items.into_iter(), stream: None, pending: VecDeque::new(), head: None, previous: None },
                Fed::Stream { source, absolute, reader, accumulators } => {
                    let pull = XmlPull::from_reader(reader, options).map_err(|e| XPathError::new("FODC0002", format!("cannot read {absolute}: {}", e.describe())))?;
                    let mut cursor = StreamCursor::new(pull);
                    if self.stylesheet.looks_ahead {
                        cursor.look_ahead();
                        cursor.strip_with(ctx.dc.document_filter());
                    }
                    if !accumulators.is_empty() {
                        stream_applicable(&ctx.state, cursor.stream_number(), &accumulators);
                        accumulated.push(cursor.stream_number());
                    }
                    Feed { source, whole: Vec::new().into_iter(), stream: Some((cursor, absolute)), pending: VecDeque::new(), head: None, previous: None }
                }
            });
        }
        let saved = (ctx.item.take(), ctx.position, ctx.size);
        let result = self.merging(m, orders, &mut feeds, ctx, out);
        (ctx.item, ctx.position, ctx.size) = saved;
        for stream in accumulated {
            end_stream(&ctx.state, stream);
        }
        if result.is_err() {
            // A reading the scope stopped (KXLM0002, KXLM0003) is not a document that cannot be read.
            ctx.dc.check_stopped()?;
        }
        result
    }

    /// An input sequence of a source with sort-before-merge, sorted by its merge keys (stably) as merge_whole sorts.
    fn sorted_input(&self, m: &Merge, orders: &[Vec<KeyOrder>], source: usize, items: Sequence, ctx: &mut Ctx<'_>) -> Result<Sequence, XPathError> {
        let tz = ctx.dc.implicit_timezone;
        let mut values = Vec::with_capacity(items.len());
        for item in &items {
            values.push(self.with_focus(item.clone(), ctx, |s, ctx| s.sort_values(&m.sources[source].keys, &orders[source], ctx))?);
        }
        let order = orders.first().map(Vec::as_slice).unwrap_or_default();
        for k in 0..order.len() {
            prepare_column(&mut values, k, tz).map_err(incomparable)?;
        }
        let sorted = stable_order(values.len(), ctx.dc, |a, b| Ok(compare_keys(&values[a], &values[b], order, tz)? == Ordering::Less))?;
        Ok(sorted.into_iter().map(|i| items[i].clone()).collect())
    }

    fn merging(&self, m: &Merge, orders: &[Vec<KeyOrder>], feeds: &mut [Feed<'_>], ctx: &mut Ctx<'_>, out: &mut dyn Out) -> Result<(), XPathError> {
        let tz = ctx.dc.implicit_timezone;
        let order = orders.first().map(Vec::as_slice).unwrap_or_default();
        let mut firsts: Vec<Option<Atomic>> = vec![None; order.len()];
        for feed in feeds.iter_mut() {
            self.advance(m, orders, feed, &mut firsts, ctx)?;
        }
        // The inputs with an item ready, the least key at the end and, among equal keys, the first input nearest it.
        let mut ready = Vec::with_capacity(feeds.len());
        for i in 0..feeds.len() {
            place(&mut ready, feeds, i, order, tz)?;
        }
        let mut position = 0;
        while let Some(&least) = ready.last() {
            let key = feeds[least].head.as_ref().expect("ready").1.clone();
            // The inputs whose ready item has the key, in input order.
            let mut taking = Vec::new();
            while let Some(&i) = ready.last()
                && compare_keys(&feeds[i].head.as_ref().expect("ready").1, &key, order, tz)? == Ordering::Equal
            {
                taking.push(i);
                ready.pop();
            }
            let mut items = vec![Sequence::new(); m.sources.len()];
            let mut first = None;
            for i in taking {
                let feed = &mut feeds[i];
                while let Some((_, v)) = &feed.head
                    && compare_keys(v, &key, order, tz)? == Ordering::Equal
                {
                    let (item, v) = feed.head.take().expect("ready");
                    if first.is_none() {
                        first = Some((item.clone(), v.iter().flatten().cloned().map(Item::Atomic).collect::<Sequence>()));
                    }
                    items[feed.source].push(item);
                    self.advance(m, orders, feed, &mut firsts, ctx)?;
                }
                place(&mut ready, feeds, i, order, tz)?;
            }
            let (item, key) = first.expect("the least input's item is in its group");
            position += 1;
            let frame = Arc::new(MergeFrame { names: m.names.clone(), items, key });
            (ctx.item, ctx.position, ctx.size) = (Some(item), position, 0);
            ctx.dc.tick()?;
            let d = Dynamic { merge: Some(frame), ..ctx.state.dynamic() };
            self.with_dynamic(d, ctx, |s, ctx| s.body(&m.action, ctx, out))?;
        }
        Ok(())
    }

    /// feed's next item made ready with its merge key values (none at its end): each value comparable with the
    /// first of its component (XTTE2230), the values not before the item's before (XTDE2220).
    fn advance(&self, m: &Merge, orders: &[Vec<KeyOrder>], feed: &mut Feed<'_>, firsts: &mut [Option<Atomic>], ctx: &mut Ctx<'_>) -> Result<(), XPathError> {
        let source = &m.sources[feed.source];
        let Some(item) = self.next_item(source, feed, ctx)? else {
            feed.head = None;
            return Ok(());
        };
        ctx.dc.tick()?;
        let tz = ctx.dc.implicit_timezone;
        let v = self.with_focus(item.clone(), ctx, |s, ctx| s.sort_values(&source.keys, &orders[feed.source], ctx))?;
        let codepoint = Collation::codepoint();
        for (first, a) in firsts.iter_mut().zip(&v) {
            let Some(a) = a else {
                continue;
            };
            match first {
                None => *first = Some(a.clone()),
                Some(r) => {
                    if let Err(e) = value_compare(CompareOp::Lt, r, a, tz, &codepoint) {
                        return Err(XPathError::new("XTTE2230", format!("merge key values cannot be compared: {}", e.message)));
                    }
                }
            }
        }
        let order = orders.first().map(Vec::as_slice).unwrap_or_default();
        if let Some(p) = &feed.previous
            && compare_keys(p, &v, order, tz)? == Ordering::Greater
        {
            return Err(XPathError::new("XTDE2220", "an input sequence of xsl:merge is not in the order of its merge keys"));
        }
        feed.previous = Some(v.clone());
        feed.head = Some((item, v));
        Ok(())
    }

    /// feed's next item: from what it has left, or for a stream, from the next cut its source's path selects - the
    /// select (or for a shallow path, the path) evaluated on the cut, stripped as the whole document is
    /// (Transformer::bursting).
    fn next_item(&self, source: &MergeSource, feed: &mut Feed<'_>, ctx: &mut Ctx<'_>) -> Result<Option<Item>, XPathError> {
        loop {
            if let Some(item) = feed.pending.pop_front() {
                return Ok(Some(item));
            }
            let Some((cursor, absolute)) = &mut feed.stream else {
                return Ok(feed.whole.next());
            };
            let unreadable = |why: String| XPathError::new("FODC0002", format!("cannot read {absolute}: {why}"));
            match self.stream_step(cursor, ctx, &unreadable)? {
                None => {
                    feed.stream = None;
                    continue;
                }
                Some(StreamStep::StartElement) => {}
                Some(_) => continue,
            }
            let Some(path) = &source.path else {
                return Err(XPathError::new("XPST0003", "a merge source read as a stream has no path"));
            };
            let spine = cursor.spine().map_err(|e| unreadable(e.describe()))?;
            (ctx.item, ctx.position, ctx.size) = (Some(Item::Node(NodeRef::root(&spine.doc))), 1, 1);
            if self.eval(path, ctx)?.is_empty() {
                continue;
            }
            let (window, _) = self.stream_cut_of(cursor, true, ctx, &unreadable)?;
            (ctx.item, ctx.position, ctx.size) = (Some(Item::Node(NodeRef::root(&window))), 1, 1);
            let items = self.eval(if source.shallow { path } else { &source.select }, ctx)?;
            feed.pending.extend(items);
        }
    }
}

/// Input i put in ready by the key of its ready item (none: left out), ready kept as merging keeps it - the least key
/// at the end and, among equal keys, the first input nearest it - found by halving, as a merge may have many inputs.
fn place(ready: &mut Vec<usize>, feeds: &[Feed<'_>], i: usize, order: &[KeyOrder], tz: i16) -> Result<(), XPathError> {
    let Some((_, v)) = &feeds[i].head else {
        return Ok(());
    };
    let (mut low, mut high) = (0, ready.len());
    while low < high {
        let middle = (low + high) / 2;
        let j = ready[middle];
        let before = match compare_keys(&feeds[j].head.as_ref().expect("ready").1, v, order, tz)? {
            Ordering::Equal => j > i,
            o => o == Ordering::Greater,
        };
        if before { low = middle + 1 } else { high = middle }
    }
    ready.insert(low, i);
    Ok(())
}
