//! The XML 1.0 / 1.1 parser (well-formedness only - it does not validate).
//!
//! It reads the whole document from memory with one loop and an explicit stack of open elements, so a deep
//! document costs heap, not stack. The replacement text of an entity, an external entity and the external DTD
//! subset are read by pushing an input, not by recursion. Every error names the first character of what is wrong,
//! in the document or in the external entity it is in (for an error inside an internal entity's replacement text:
//! the reference that brought it in); the line and column are worked out only when an error is made.

use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher, RandomState};
use std::io::Read;
use std::rc::Rc;

use super::decoder::{BadBytes, StreamDecoder, decode_xml_text, line_and_column};
use super::pull::{EventQueue, XmlEvent};
use super::dtd::{AttributeDecl, AttributeType, DtdInfo, DtdModel, EntityDecl, UnparsedEntity, normalize_tokenized};
use super::receiver::{ATTR_IS_ID, ATTR_IS_IDREFS, Name, NamespaceDecl, Receiver};
use super::{Fetched, ParseOptions, XML_NAMESPACE, XMLNS_NAMESPACE};
use crate::core::error::XmlError;
use crate::core::xmlchars;

/// A start tag with more attributes than this finds one named twice by a table of hashes, not by comparing every pair.
const MANY_ATTRIBUTES: usize = 16;

const WF: &str = "XML-WF";
const NS: &str = "XML-NS";
const LIMIT: &str = "XML-LIMIT";
const IO: &str = "XML-IO";

/// How deeply entity references may nest inside each other's replacement text.
const MAX_ENTITY_DEPTH: usize = 64;

type R<T> = Result<T, XmlError>;

struct PendingAttribute {
    qname: String,
    value: String,
    /// Where the attribute's name starts, for error positions.
    at: usize,
    flags: u8,
    /// xmlns or xmlns:prefix
    declaration: bool,
    /// Once resolved.
    uri: String,
}

/// The replacement of a predefined entity.
fn predefined_entity(name: &str) -> Option<&'static str> {
    match name {
        "lt" => Some("<"),
        "gt" => Some(">"),
        "amp" => Some("&"),
        "apos" => Some("'"),
        "quot" => Some("\""),
        _ => None,
    }
}

/// A character reference "&#...;" starting at `*p` in `text`; on success moves `*p` past it. Nothing for a malformed
/// reference or one to a character XML does not allow (XML 1.1 allows the control characters).
fn read_char_ref(text: &[u8], p: &mut usize, xml11: bool) -> Option<char> {
    let mut q = *p + 2; // "&#"
    let hex = text.get(q) == Some(&b'x');
    if hex {
        q += 1;
    }
    let mut value: u32 = 0;
    let mut digits = 0;
    while q < text.len() && text[q] != b';' {
        let d = match text[q] {
            c @ b'0'..=b'9' => u32::from(c - b'0'),
            c @ b'a'..=b'f' if hex => u32::from(c - b'a' + 10),
            c @ b'A'..=b'F' if hex => u32::from(c - b'A' + 10),
            _ => return None,
        };
        value = value.saturating_mul(if hex { 16 } else { 10 }).saturating_add(d).min(0x11_0000); // stays out of range
        digits += 1;
        q += 1;
    }
    if q >= text.len() || digits == 0 {
        return None;
    }
    let c = char::from_u32(value)?;
    let allowed = if xml11 { xmlchars::is_char11(c) } else { xmlchars::is_char(c) };
    if !allowed {
        return None;
    }
    *p = q + 1;
    Some(c)
}

fn is_pubid_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || " \r\n-'()+,./:=?;!*#@$_%".contains(c)
}

/// VersionNum: 1.x (XML 1.0 Fifth Edition reads any 1.x as 1.0).
fn is_xml_version(version: &str) -> bool {
    version.len() >= 3 && version.starts_with("1.") && version[2..].bytes().all(|c| c.is_ascii_digit())
}

fn is_whitespace_byte(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | b'\r')
}

/// What an input is, and so what may end it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    Document,
    ExternalSubset,
    /// A general entity referenced in content.
    Content,
    /// A parameter entity referenced where a declaration may begin.
    BetweenDeclarations,
    /// A parameter entity referenced inside a declaration: its ends count as spaces.
    InDeclaration,
    /// A parameter entity referenced in an entity value.
    InLiteral,
}

/// An external entity's text, fetched once.
struct ExternalText {
    text: Rc<str>,
    /// Where it was read from.
    uri: String,
    /// Bytes in it that are not UTF-8 (where its text stops).
    bad: Option<Rc<BadBytes>>,
}

/// Something being read: the document, the external DTD subset, an external entity's text or an internal entity's
/// replacement text. The last of `inputs` is the one being read (its text and position are `s` and `pos`).
struct Input {
    text: Rc<str>,
    /// Where reading stopped when another input was pushed over this one.
    pos: usize,
    /// The document or an external text: errors are placed by its own lines.
    positional: bool,
    /// A positional input's URI: the base for relative system identifiers in it.
    uri: String,
    /// "e" for &e;, "%p" for %p;, "[dtd]" for the external subset, "" for the document.
    key: String,
    role: Role,
    /// Where the reference that brought it in is, in the input under it.
    ref_at: usize,
    /// open.len() when it began.
    open_depth: usize,
    /// include_depth when it began.
    include_depth: usize,
    /// Bytes in a positional input that are not UTF-8: its text stops where they begin (see DecodedText).
    bad: Option<Rc<BadBytes>>,
}

/// How many steps of reading pass between two askings of ParseOptions::stop, and how many bytes of one text count
/// as a step.
const STOP_STEPS: u32 = 4096;
const TEXT_BYTES_A_STEP: usize = 16;

/// Where the events go: to a receiver as they are made, or into a queue a puller takes them from.
enum Sink<'a> {
    Push(&'a mut dyn Receiver),
    Queue(EventQueue),
}

/// The receiver the events go to (a macro, not a method, so that the other fields stay free to borrow).
macro_rules! out {
    ($p:expr) => {
        match &mut $p.sink {
            Sink::Push(r) => &mut **r as &mut dyn Receiver,
            Sink::Queue(q) => q as &mut dyn Receiver,
        }
    };
}

/// How far reading has got through the document.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    /// Nothing read yet: the XML declaration, the prolog.
    Prolog,
    /// Before the root element's start tag.
    Root,
    /// Inside the root element.
    Content,
    /// After it.
    Epilog,
    Done,
}

/// The document being read a piece at a time (only the window of it still needed is kept as text).
struct Feed<'a> {
    reader: Box<dyn Read + 'a>,
    decoder: StreamDecoder,
    /// Nothing more to read.
    eof: bool,
    /// Bytes asked for in one read.
    read_size: usize,
    /// How far into the window reading may get before what is behind it is let go.
    trim_at: usize,
}

/// Bytes asked for in one read of a document read a piece at a time, and how far into its window reading gets before
/// the text behind is let go.
const READ_SIZE: usize = 64 * 1024;
const TRIM_AT: usize = 256 * 1024;
/// A puller is given a long run of character data in pieces of about this many bytes.
const TEXT_CHUNK: usize = 64 * 1024;

struct Parser<'a> {
    s: Rc<str>,
    pos: usize,
    opt: &'a ParseOptions,
    sink: Sink<'a>,
    stage: Stage,
    /// For a document read a piece at a time.
    feed: Option<Feed<'a>>,
    /// For a document read a piece at a time: the text in memory (its address and length) and the place of the last
    /// '<' in it, so ensure_next need not scan a tag twice.
    last_lt: (usize, usize, Option<usize>),
    /// The line and column of the document where its text in memory begins (1, 1 but for a document read a piece at
    /// a time).
    origin: (u32, u32),
    /// Character data is read no further than this before it is given out (a piece of a long run): the end of the
    /// text read so far, or TEXT_CHUNK for a puller.
    text_limit: usize,
    /// Where the window of a document read a piece at a time ends for character data, when it has no '<' or '&'.
    stream_text_limit: usize,
    /// For a puller: the size of the pieces a long run of character data comes in (0: whole).
    text_chunk: usize,
    /// A piece of the current run of character data has been given out as characters: the rest is characters too.
    text_chunked: bool,
    /// The qualified names of the open elements.
    open: Vec<String>,
    /// For each open element, the positional input its start tag is in.
    open_entity: Vec<usize>,
    /// Character data not yet delivered.
    text: String,
    /// A character or predefined-entity reference gave some of it: no white space of the grammar then.
    text_referenced: bool,
    attributes: Vec<PendingAttribute>,
    /// The namespace declarations in scope (prefix, uri), innermost last.
    bindings: Vec<(String, String)>,
    /// bindings.len() when each open element started.
    scope_starts: Vec<usize>,
    dtd: DtdModel,
    info: DtdInfo,
    /// The XML declaration said version="1.1".
    xml11: bool,
    saw_doctype: bool,
    /// What external DTD or parameter entity was not read, for later errors.
    not_read_note: String,
    /// After an unread external parameter entity (XML 1.0 section 5.1).
    stop_declarations: bool,
    /// INCLUDE sections open.
    include_depth: usize,
    inputs: Vec<Input>,
    /// By input key.
    externals: HashMap<String, Rc<ExternalText>>,
    /// Every entity being expanded, inputs and attribute values alike.
    expanding: Vec<String>,
    expanded: u64,
    /// How far the document's lines are counted, and the line there (ParseOptions::element_lines).
    counted: (usize, u32),
    /// The steps of reading since ParseOptions::stop was last asked.
    steps: u32,
}

impl<'a> Parser<'a> {
    fn new(text: Rc<str>, opt: &'a ParseOptions, sink: Sink<'a>) -> Self {
        let document = Input {
            text: text.clone(),
            pos: 0,
            positional: true,
            uri: opt.base_uri.clone(),
            key: String::new(),
            role: Role::Document,
            ref_at: 0,
            open_depth: 0,
            include_depth: 0,
            bad: None,
        };
        Self {
            s: text,
            pos: 0,
            opt,
            sink,
            stage: Stage::Prolog,
            feed: None,
            last_lt: (0, 0, None),
            origin: (1, 1),
            text_limit: usize::MAX,
            stream_text_limit: usize::MAX,
            text_chunk: 0,
            text_chunked: false,
            open: Vec::new(),
            open_entity: Vec::new(),
            text: String::new(),
            text_referenced: false,
            attributes: Vec::new(),
            bindings: Vec::new(),
            scope_starts: Vec::new(),
            dtd: DtdModel::default(),
            info: DtdInfo::default(),
            xml11: false,
            saw_doctype: false,
            not_read_note: String::new(),
            stop_declarations: false,
            include_depth: 0,
            inputs: vec![document],
            externals: HashMap::new(),
            expanding: Vec::new(),
            expanded: 0,
            counted: (0, 1),
            steps: 0,
        }
    }

    fn run(&mut self) -> R<DtdInfo> {
        while self.stage != Stage::Done {
            self.advance()?;
        }
        Ok(std::mem::take(&mut self.info))
    }

    /// Reads on by one step: the prolog, the root element's start tag, one piece of its content (a tag, a run of
    /// character data, a reference, a comment, ...), or the rest after it.
    fn advance(&mut self) -> R<()> {
        match self.stage {
            Stage::Prolog => {
                self.ensure_next(true)?;
                out!(self).start_document(&self.opt.base_uri.clone());
                if self.starts_with("\u{FEFF}") {
                    self.pos += 3;
                }
                if self.starts_with("<?xml") && self.byte_at(self.pos + 5).is_some_and(is_whitespace_byte) {
                    self.parse_xml_declaration()?;
                }
                self.parse_misc(true)?;
                if self.at_end() || !self.starts_with("<") || self.starts_with("<!") || self.starts_with("<?") || self.starts_with("</") {
                    return Err(self.fail(self.pos, WF, "the document has no root element"));
                }
                self.stage = Stage::Root;
            }
            Stage::Root => {
                self.parse_start_tag()?;
                self.stage = Stage::Content;
            }
            Stage::Content => {
                if self.open.is_empty() {
                    if self.inputs.len() > 1 {
                        return Err(self.fail(self.pos, WF, "the root element ended inside an entity's replacement text"));
                    }
                    self.stage = Stage::Epilog;
                } else {
                    self.content_step()?;
                }
            }
            Stage::Epilog => {
                self.parse_misc(false)?;
                if !self.at_end() {
                    if self.starts_with("<") {
                        return Err(self.fail(self.pos, WF, "a document has only one root element"));
                    }
                    return Err(self.fail(self.pos, WF, "text is not allowed after the root element"));
                }
                out!(self).end_document();
                self.stage = Stage::Done;
            }
            Stage::Done => {}
        }
        Ok(())
    }

    /// Counts steps of reading - an element is one, and so is an attribute - and, every STOP_STEPS of them, asks ParseOptions::stop
    /// whether to go on: KXLM0002 when not.
    fn step(&mut self, steps: u32) -> R<()> {
        self.steps += steps;
        if self.steps >= STOP_STEPS {
            self.steps = 0;
            if self.opt.stop.as_ref().is_some_and(|stop| stop()) {
                return Err(self.fail(self.pos, "KXLM0002", "reading the document was stopped"));
            }
        }
        Ok(())
    }

    // ---- errors and positions

    /// Inside a text, a comment, a CDATA section or a processing instruction read from since on: a long one counts
    /// as the elements its bytes would hold.
    fn long_text(&mut self, since: &mut usize) -> R<()> {
        if self.pos.saturating_sub(*since) >= TEXT_BYTES_A_STEP * STOP_STEPS as usize {
            *since = self.pos;
            self.step(STOP_STEPS)?;
        }
        Ok(())
    }

    fn fail(&self, at: usize, code: &'static str, message: impl Into<String>) -> XmlError {
        let mut message = message.into();
        // Out from the current input to the nearest one with positions of its own.
        let mut i = self.inputs.len() - 1;
        let mut p = at;
        if !self.inputs[i].positional {
            let key = &self.inputs[i].key;
            message += &if key.starts_with('%') {
                format!(" (in the replacement text of {key};)")
            } else {
                format!(" (in the replacement text of &{key};)")
            };
            while !self.inputs[i].positional {
                p = self.inputs[i].ref_at;
                i -= 1;
            }
        }
        // Bytes that are not UTF-8 stop the text where they begin: an error there is theirs, and so is any error once
        // reading has gone past them (which only reading that does not check the characters could do).
        if let Some(bad) = &self.inputs[i].bad {
            let reached = if i + 1 == self.inputs.len() { self.pos } else { self.inputs[i].pos };
            if p >= bad.at || reached > bad.at {
                return bad.error.clone();
            }
        }
        let (line, column) = line_and_column(self.inputs[i].text.as_bytes(), p);
        let (line, column) = if i == 0 { after_origin(self.origin, line, column) } else { (line, column) };
        XmlError::new(code, message, self.inputs[i].uri.clone(), line, column)
    }

    /// The line of the document that position at of the current input is in: for another input than the document,
    /// the line of the reference that brought it in. Counted on from the last one asked (line_and_column's lines).
    fn document_line(&mut self, at: usize) -> u32 {
        let mut p = at;
        for input in self.inputs[1..].iter().rev() {
            p = input.ref_at;
        }
        let text = self.inputs[0].text.as_bytes();
        let p = p.min(text.len());
        let (mut from, mut line) = self.counted;
        if p < from {
            (from, line) = (0, 1);
        }
        for k in from..p {
            if text[k] == b'\n' || (text[k] == b'\r' && text.get(k + 1) != Some(&b'\n')) {
                line += 1;
            }
        }
        self.counted = (p, line);
        line
    }

    // ---- inputs

    /// Starts reading `text` in place of the current input; `ref_at` is where the reference is in the current input.
    fn push_input(&mut self, ref_at: usize, key: String, text: Rc<str>, uri: Option<String>, role: Role) {
        if let Some(top) = self.inputs.last_mut() {
            top.pos = self.pos;
        }
        self.inputs.push(Input {
            text: text.clone(),
            pos: 0,
            positional: uri.is_some(),
            uri: uri.unwrap_or_default(),
            key: key.clone(),
            role,
            ref_at,
            open_depth: self.open.len(),
            include_depth: self.include_depth,
            bad: None,
        });
        self.expanding.push(key);
        self.s = text;
        self.pos = 0;
    }

    /// Starts reading an external text in place of the current input.
    fn push_external(&mut self, ref_at: usize, key: String, text: &ExternalText, role: Role) {
        self.push_input(ref_at, key, text.text.clone(), Some(text.uri.clone()), role);
        if let Some(top) = self.inputs.last_mut() {
            top.bad = text.bad.clone();
        }
    }

    /// Ends the current input at its end. An input that holds bytes that are not UTF-8 cannot end well: reading stops
    /// at them before its end.
    fn pop_input(&mut self) -> R<()> {
        if let Some(bad) = self.inputs.last().and_then(|i| i.bad.clone()) {
            return Err(bad.error.clone());
        }
        self.inputs.pop();
        self.expanding.pop();
        let top = self.inputs.last().expect("the document input stays");
        self.s = top.text.clone();
        self.pos = top.pos;
        Ok(())
    }

    /// The index of the nearest input with positions of its own: the document, or the external text being read.
    fn positional_input(&self) -> usize {
        self.inputs.iter().rposition(|i| i.positional).unwrap_or(0)
    }

    /// In the external subset or an external parameter entity, where parameter-entity references may stand inside
    /// declarations and conditional sections may be (XML 1.0 sections 2.8 and 3.4).
    fn in_external_context(&self) -> bool {
        self.positional_input() != 0
    }

    /// The text of the external entity `key` names, fetched once and decoded. Nothing when it is not read: there is
    /// no resolver, or it refused (the second value then says why) - which only `allow_not_read` permits; otherwise
    /// that is an error.
    fn fetch(&mut self, at: usize, key: &str, system_id: &str, base_uri: &str, shown: &str, allow_not_read: bool) -> R<(Option<Rc<ExternalText>>, String)> {
        if let Some(known) = self.externals.get(key) {
            return Ok((Some(known.clone()), String::new()));
        }
        let Some(resolver) = self.opt.resolver.clone() else {
            if !allow_not_read {
                return Err(self.fail(at, WF, format!("{shown} is not read")));
            }
            return Ok((None, String::new()));
        };
        match resolver.fetch(system_id, base_uri) {
            Fetched::Refused(why) => {
                if !allow_not_read {
                    return Err(self.fail(at, IO, format!("{shown} ({system_id}) is not read: {why}")));
                }
                Ok((None, why))
            }
            Fetched::Failed(why) => Err(self.fail(at, IO, format!("cannot read {shown} ({system_id}): {why}"))),
            Fetched::Read { bytes, resolved_uri } => {
                let decoding = ParseOptions { base_uri: resolved_uri.clone(), decoder: self.opt.decoder.clone(), ..ParseOptions::default() };
                let decoded = decode_xml_text(&bytes, &decoding)?;
                let stored = Rc::new(ExternalText { text: Rc::from(decoded.text), uri: resolved_uri, bad: decoded.bad });
                self.externals.insert(key.to_owned(), stored.clone());
                Ok((Some(stored), String::new()))
            }
        }
    }

    /// Remembers the first external DTD or parameter entity that was not read, for the errors it may explain.
    fn note_not_read(&mut self, what: &str, why: &str) {
        if self.not_read_note.is_empty() {
            self.not_read_note = format!(" (it may be declared in {what}, which is not read{})", if why.is_empty() { String::new() } else { format!(": {why}") });
        }
    }

    /// The text declaration an external text may start with (XML 1.0 section 4.3.1); its encoding was used to decode it.
    fn skip_text_declaration(&mut self) -> R<()> {
        if !(self.starts_with("<?xml") && self.byte_at(self.pos + 5).is_some_and(is_whitespace_byte)) {
            return Ok(());
        }
        self.pos += 5;
        self.skip_whitespace();
        if self.starts_with("version") {
            self.pos += 7;
            let version = self.read_quoted_after_equals()?;
            if !is_xml_version(&version) {
                return Err(self.fail(self.pos, WF, "the XML version must be 1.x"));
            }
            if !self.skip_whitespace() {
                return Err(self.fail(self.pos, WF, "white space must come before encoding in the text declaration"));
            }
        }
        if !self.starts_with("encoding") {
            return Err(self.fail(self.pos, WF, "a text declaration must give the encoding"));
        }
        self.pos += 8;
        let encoding = self.read_quoted_after_equals()?;
        if !encoding.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) {
            return Err(self.fail(self.pos, WF, "a malformed encoding name"));
        }
        self.skip_whitespace();
        if !self.starts_with("?>") {
            return Err(self.fail(self.pos, WF, "the text declaration is malformed"));
        }
        self.pos += 2;
        Ok(())
    }

    // ---- low-level reading

    fn at_end(&self) -> bool {
        self.pos >= self.s.len()
    }

    fn byte_at(&self, i: usize) -> Option<u8> {
        self.s.as_bytes().get(i).copied()
    }

    /// The byte at pos (which must not be at the end).
    fn cur(&self) -> u8 {
        self.s.as_bytes()[self.pos]
    }

    fn starts_with(&self, literal: &str) -> bool {
        self.s.as_bytes().get(self.pos..).is_some_and(|rest| rest.starts_with(literal.as_bytes()))
    }

    /// The character at pos (which must not be at the end).
    fn peek_char(&self) -> char {
        self.s[self.pos..].chars().next().expect("not at the end")
    }

    /// Skips S; true when there was any.
    fn skip_whitespace(&mut self) -> bool {
        let start = self.pos;
        while !self.at_end() && is_whitespace_byte(self.cur()) {
            self.pos += 1;
        }
        self.pos != start
    }

    fn require_whitespace(&mut self, after: &str) -> R<()> {
        if !self.skip_whitespace() {
            return Err(self.fail(self.pos, WF, format!("white space must follow {after}")));
        }
        Ok(())
    }

    /// True when a parameter-entity reference ('%' and a name) starts at pos.
    fn at_parameter_reference(&self) -> bool {
        !self.at_end() && self.cur() == b'%' && self.s[self.pos + 1..].chars().next().is_some_and(xmlchars::is_name_start_char)
    }

    /// White space inside a markup declaration. In the external subset or an external parameter entity a
    /// parameter-entity reference here is read in place, with a space before and after it (XML 1.0 section 4.4.8):
    /// reaching the end of its text goes back to where it was referenced. True when there was any.
    fn skip_decl_space(&mut self) -> R<bool> {
        let mut any = false;
        loop {
            if self.skip_whitespace() {
                any = true;
            }
            if self.at_end() {
                if self.inputs.last().map(|i| i.role) != Some(Role::InDeclaration) {
                    return Ok(any);
                }
                self.pop_input()?;
                any = true;
                continue;
            }
            if !self.at_parameter_reference() {
                return Ok(any);
            }
            if !self.in_external_context() {
                return Err(self.fail(self.pos, WF, "a parameter-entity reference is not allowed inside a declaration in the internal DTD subset"));
            }
            self.take_parameter_reference(Role::InDeclaration)?;
            any = true;
        }
    }

    fn require_decl_space(&mut self, after: &str) -> R<()> {
        if !self.skip_decl_space()? {
            return Err(self.fail(self.pos, WF, format!("white space must follow {after}")));
        }
        Ok(())
    }

    /// Moves past `keyword` when it stands here as a whole token (no name character follows it).
    fn take_keyword(&mut self, keyword: &str) -> bool {
        if !self.starts_with(keyword) {
            return false;
        }
        let p = self.pos + keyword.len();
        if self.s[p..].chars().next().is_some_and(xmlchars::is_name_char) {
            return false;
        }
        self.pos = p;
        true
    }

    fn expect(&mut self, c: u8, what: &str) -> R<()> {
        if self.at_end() || self.cur() != c {
            return Err(self.fail(self.pos, WF, format!("expected {what}")));
        }
        self.pos += 1;
        Ok(())
    }

    /// Name (production [5]).
    fn read_name(&mut self) -> R<String> {
        let start = self.pos;
        if self.at_end() || !xmlchars::is_name_start_char(self.peek_char()) {
            return Err(self.fail(self.pos, WF, "a name was expected"));
        }
        self.pos += self.peek_char().len_utf8();
        self.read_name_chars();
        Ok(self.s[start..self.pos].to_owned())
    }

    /// Nmtoken (production [7]).
    fn read_nmtoken(&mut self) -> R<()> {
        let start = self.pos;
        self.read_name_chars();
        if self.pos == start {
            return Err(self.fail(self.pos, WF, "a name token was expected"));
        }
        Ok(())
    }

    fn read_name_chars(&mut self) {
        while !self.at_end() {
            let c = self.peek_char();
            if !xmlchars::is_name_char(c) {
                break;
            }
            self.pos += c.len_utf8();
        }
    }

    /// The character at pos after checking it is a Char, pos moved past it. Line ends become LF: CRLF and CR, and in
    /// XML 1.1 also NEL, CR NEL and LSEP (XML 1.1 section 2.11).
    fn take_char(&mut self) -> R<char> {
        let c = self.cur();
        if c == b'\r' {
            self.pos += 1;
            if !self.at_end() && self.cur() == b'\n' {
                self.pos += 1;
            } else if self.xml11 && self.starts_with("\u{85}") {
                self.pos += 2;
            }
            return Ok('\n');
        }
        if c < 0x80 {
            if c < 0x20 && c != b'\t' && c != b'\n' {
                return Err(self.fail(self.pos, WF, "this character is not allowed in XML"));
            }
            if self.xml11 && c == 0x7F {
                return Err(self.fail(self.pos, WF, "in XML 1.1 this character may only be written as a character reference"));
            }
            self.pos += 1;
            return Ok(char::from(c));
        }
        let ch = self.peek_char();
        if self.xml11 {
            if ch == '\u{85}' || ch == '\u{2028}' {
                self.pos += ch.len_utf8();
                return Ok('\n');
            }
            if xmlchars::is_restricted_char11(ch) {
                return Err(self.fail(self.pos, WF, "in XML 1.1 this character may only be written as a character reference"));
            }
        }
        if !xmlchars::is_char(ch) {
            return Err(self.fail(self.pos, WF, "this character is not allowed in XML"));
        }
        self.pos += ch.len_utf8();
        Ok(ch)
    }

    /// A quoted string with no references in it (system and public literals).
    fn read_quoted_literal(&mut self) -> R<String> {
        if self.at_end() || (self.cur() != b'"' && self.cur() != b'\'') {
            return Err(self.fail(self.pos, WF, "a quoted literal was expected"));
        }
        let quote = self.cur();
        self.pos += 1;
        let mut value = String::new();
        loop {
            if self.at_end() {
                return Err(self.fail(self.pos, WF, "the quoted literal is not closed"));
            }
            if self.cur() == quote {
                self.pos += 1;
                return Ok(value);
            }
            value.push(self.take_char()?);
        }
    }

    /// ExternalID: SYSTEM "sys" | PUBLIC "pub" "sys". `public_id_alone`: a NOTATION may name a public ID only.
    /// Returns (system ID, public ID).
    fn read_external_id(&mut self, public_id_alone: bool) -> R<(String, String)> {
        if self.starts_with("SYSTEM") {
            self.pos += 6;
            self.require_decl_space("SYSTEM")?;
            return Ok((self.read_quoted_literal()?, String::new()));
        }
        self.pos += 6; // "PUBLIC"
        self.require_decl_space("PUBLIC")?;
        let at = self.pos;
        let public_id = self.read_quoted_literal()?;
        if !public_id.chars().all(is_pubid_char) {
            return Err(self.fail(at, WF, "this character is not allowed in a public identifier"));
        }
        let space = self.skip_decl_space()?;
        if public_id_alone && (self.at_end() || (self.cur() != b'"' && self.cur() != b'\'')) {
            return Ok((String::new(), public_id));
        }
        if !space {
            return Err(self.fail(self.pos, WF, "white space must follow the public identifier"));
        }
        Ok((self.read_quoted_literal()?, public_id))
    }

    // ---- entities

    fn count_expansion(&mut self, at: usize, length: usize) -> R<()> {
        self.expanded += length as u64;
        if self.expanded > self.opt.max_entity_expansion {
            return Err(self.fail(at, LIMIT, format!("entity references expand to more than {} characters", self.opt.max_entity_expansion)));
        }
        Ok(())
    }

    fn check_not_expanding(&self, at: usize, key: &str) -> R<()> {
        if self.expanding.iter().any(|k| k == key) {
            let shown = if key.starts_with('%') { format!("{key};") } else { format!("&{key};") };
            return Err(self.fail(at, WF, format!("the entity {shown} refers to itself")));
        }
        if self.expanding.len() >= MAX_ENTITY_DEPTH {
            return Err(self.fail(at, LIMIT, "entity references are nested too deeply"));
        }
        Ok(())
    }

    fn find_general_entity(&self, at: usize, name: &str) -> R<EntityDecl> {
        match self.dtd.general_entities.get(name) {
            Some(e) => Ok(e.clone()),
            None => Err(self.fail(at, WF, format!("the entity &{name}; is not declared{}", self.not_read_note))),
        }
    }

    fn find_parameter_entity(&self, at: usize, name: &str) -> R<EntityDecl> {
        match self.dtd.parameter_entities.get(name) {
            Some(e) => Ok(e.clone()),
            None => Err(self.fail(at, WF, format!("the parameter entity %{name}; is not declared{}", self.not_read_note))),
        }
    }

    /// A parameter-entity reference at pos inside a declaration or an entity value: its text is read next.
    fn take_parameter_reference(&mut self, role: Role) -> R<()> {
        let at = self.pos;
        self.pos += 1; // '%'
        let name = self.read_name()?;
        if self.at_end() || self.cur() != b';' {
            return Err(self.fail(at, WF, "a parameter-entity reference must end with ';'"));
        }
        self.pos += 1;
        let entity = self.find_parameter_entity(at, &name)?;
        let key = format!("%{name}");
        self.check_not_expanding(at, &key)?;
        if entity.external {
            let (text, _) = self.fetch(at, &key, &entity.system_id, &entity.base_uri, &format!("the external parameter entity %{name};"), false)?;
            let text = text.expect("fetched, not allowed to be unread");
            self.count_expansion(at, text.text.len())?;
            self.push_external(at, key, &text, role);
            return self.skip_text_declaration();
        }
        self.count_expansion(at, entity.value.len())?;
        self.push_input(at, key, entity.value.clone(), None, role);
        Ok(())
    }

    /// A reference at pos ("&..."): its name, with pos moved past the ';'.
    fn read_entity_reference_name(&mut self, at: usize) -> R<String> {
        self.pos += 1; // '&'
        let name = self.read_name()?;
        if self.at_end() || self.cur() != b';' {
            return Err(self.fail(at, WF, "an entity reference must end with ';'"));
        }
        self.pos += 1;
        Ok(name)
    }

    fn take_character_reference(&mut self) -> R<char> {
        let at = self.pos;
        let mut p = self.pos;
        match read_char_ref(self.s.as_bytes(), &mut p, self.xml11) {
            Some(c) => {
                self.pos = p;
                Ok(c)
            }
            None => Err(self.fail(at, WF, "a malformed character reference, or one to a character that is not allowed in XML")),
        }
    }

    /// A reference in content: characters go to the pending text; an internal entity's replacement is read next.
    fn take_content_reference(&mut self) -> R<()> {
        let at = self.pos;
        if self.byte_at(self.pos + 1) == Some(b'#') {
            let c = self.take_character_reference()?;
            self.text.push(c);
            self.text_referenced = true;
            return Ok(());
        }
        let name = self.read_entity_reference_name(at)?;
        if let Some(predefined) = predefined_entity(&name) {
            self.text.push_str(predefined);
            self.text_referenced = true;
            return Ok(());
        }
        let entity = self.find_general_entity(at, &name)?;
        if entity.unparsed {
            return Err(self.fail(at, WF, format!("the unparsed entity &{name}; cannot be referenced in content")));
        }
        self.check_not_expanding(at, &name)?;
        if entity.external {
            let (text, _) = self.fetch(at, &name, &entity.system_id, &entity.base_uri, &format!("the external entity &{name};"), false)?;
            let text = text.expect("fetched, not allowed to be unread");
            self.count_expansion(at, text.text.len())?;
            self.push_external(at, name, &text, Role::Content);
            return self.skip_text_declaration();
        }
        self.count_expansion(at, entity.value.len())?;
        self.push_input(at, name, entity.value.clone(), None, Role::Content);
        Ok(())
    }

    /// The replacement text of an entity referenced from an attribute value, normalized as CDATA, appended to `out`.
    fn expand_in_attribute(&mut self, at: usize, name: &str, entity: &EntityDecl, out: &mut String) -> R<()> {
        if entity.external || entity.unparsed {
            return Err(self.fail(at, WF, format!("an attribute value cannot refer to the external entity &{name};")));
        }
        self.check_not_expanding(at, name)?;
        self.count_expansion(at, entity.value.len())?;
        self.expanding.push(name.to_owned());
        let r = entity.value.clone();
        let bytes = r.as_bytes();
        let mut p = 0;
        while p < bytes.len() {
            match bytes[p] {
                b'<' => return Err(self.fail(at, WF, format!("'<' is not allowed in an attribute value (it comes from the entity &{name};)"))),
                b'&' => {
                    if bytes.get(p + 1) == Some(&b'#') {
                        let Some(c) = read_char_ref(bytes, &mut p, self.xml11) else {
                            return Err(self.fail(at, WF, format!("a malformed character reference in the entity &{name};")));
                        };
                        out.push(c);
                        continue;
                    }
                    // A general entity reference: its syntax was checked when the entity was declared.
                    let semi = p + r[p..].find(';').unwrap_or(r.len() - p);
                    let inner = r[p + 1..semi].to_owned();
                    p = semi + 1;
                    if let Some(predefined) = predefined_entity(&inner) {
                        out.push_str(predefined);
                        continue;
                    }
                    let nested = self.find_general_entity(at, &inner)?;
                    self.expand_in_attribute(at, &inner, &nested, out)?;
                }
                b' ' | b'\t' | b'\n' | b'\r' => {
                    out.push(' ');
                    p += 1;
                }
                _ => {
                    let c = r[p..].chars().next().expect("inside the text");
                    out.push(c);
                    p += c.len_utf8();
                }
            }
        }
        self.expanding.pop();
        Ok(())
    }

    // ---- prolog and epilog

    fn parse_xml_declaration(&mut self) -> R<()> {
        self.pos += 5; // "<?xml"
        self.skip_whitespace();
        if !self.starts_with("version") {
            return Err(self.fail(self.pos, WF, "the XML declaration must start with version"));
        }
        self.pos += 7;
        let version = self.read_quoted_after_equals()?;
        if !is_xml_version(&version) {
            return Err(self.fail(self.pos, WF, "the XML version must be 1.x"));
        }
        self.xml11 = version == "1.1"; // any other 1.x is read as 1.0 (XML 1.0 Fifth Edition, section 2.8)
        let mut space = self.skip_whitespace();
        if space && self.starts_with("encoding") {
            self.pos += 8;
            let encoding = self.read_quoted_after_equals()?;
            if !encoding.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) {
                return Err(self.fail(self.pos, WF, "a malformed encoding name"));
            }
            space = self.skip_whitespace();
        }
        if space && self.starts_with("standalone") {
            self.pos += 10;
            let standalone = self.read_quoted_after_equals()?;
            if standalone != "yes" && standalone != "no" {
                return Err(self.fail(self.pos, WF, "standalone must be yes or no"));
            }
            self.skip_whitespace();
        }
        if !self.starts_with("?>") {
            return Err(self.fail(self.pos, WF, "the XML declaration is malformed"));
        }
        self.pos += 2;
        Ok(())
    }

    /// Eq and a quoted value with no references (the XML declaration's pseudo-attributes).
    fn read_quoted_after_equals(&mut self) -> R<String> {
        self.skip_whitespace();
        self.expect(b'=', "'='")?;
        self.skip_whitespace();
        if self.at_end() || (self.cur() != b'"' && self.cur() != b'\'') {
            return Err(self.fail(self.pos, WF, "a quoted value was expected"));
        }
        let quote = self.cur();
        self.pos += 1;
        let start = self.pos;
        while !self.at_end() && self.cur() != quote {
            self.pos += 1;
        }
        if self.at_end() {
            return Err(self.fail(start, WF, "the quoted value is not closed"));
        }
        let value = self.s[start..self.pos].to_owned();
        self.pos += 1;
        Ok(value)
    }

    /// Misc*: comments, processing instructions and white space - and, in the prolog, the DOCTYPE.
    fn parse_misc(&mut self, prolog: bool) -> R<()> {
        loop {
            self.ensure_next(true)?;
            self.skip_whitespace();
            if self.at_end() {
                return Ok(());
            }
            if self.starts_with("<!--") {
                self.parse_comment(true)?;
            } else if self.starts_with("<?") {
                self.parse_processing_instruction(true)?;
            } else if self.starts_with("<!DOCTYPE") {
                if !prolog {
                    return Err(self.fail(self.pos, WF, "the document type declaration must come before the root element"));
                }
                if self.saw_doctype {
                    return Err(self.fail(self.pos, WF, "a document has only one document type declaration"));
                }
                self.parse_doctype()?;
            } else if self.starts_with("<") {
                return Ok(());
            } else {
                return Err(self.fail(self.pos, WF, "text is not allowed outside the root element"));
            }
        }
    }

    // ---- the document type declaration

    fn parse_doctype(&mut self) -> R<()> {
        self.pos += 9; // "<!DOCTYPE"
        self.require_whitespace("<!DOCTYPE")?;
        self.saw_doctype = true;
        self.info.has_doctype = true;
        self.info.root_name = self.read_name()?;
        let space = self.skip_whitespace();
        let mut external_at = 0;
        if space && (self.starts_with("SYSTEM") || self.starts_with("PUBLIC")) {
            external_at = self.pos;
            let (system_id, public_id) = self.read_external_id(false)?;
            self.info.system_id = system_id;
            self.info.public_id = public_id;
            self.info.has_external_subset = true;
            self.skip_whitespace();
        }
        if !self.at_end() && self.cur() == b'[' {
            self.pos += 1;
            self.parse_subset(true)?;
            self.skip_whitespace();
        }
        self.expect(b'>', "'>' at the end of the document type declaration")?;
        if self.info.has_external_subset {
            self.read_external_subset(external_at)?;
        }
        Ok(())
    }

    /// The external subset is read after the internal one, whose declarations so come first and win (XML 1.0
    /// section 2.8).
    fn read_external_subset(&mut self, at: usize) -> R<()> {
        let what = format!("the external DTD {}", self.info.system_id);
        if !self.opt.load_external_dtd || self.stop_declarations {
            self.note_not_read(&what, "");
            return Ok(());
        }
        let base = self.inputs[self.positional_input()].uri.clone();
        let system_id = self.info.system_id.clone();
        let (text, why) = self.fetch(at, "[dtd]", &system_id, &base, "the external DTD", true)?;
        let Some(text) = text else {
            self.note_not_read(&what, &why);
            return Ok(());
        };
        self.count_expansion(at, text.text.len())?; // a DTD read from elsewhere counts like any external text
        self.push_external(at, "[dtd]".to_owned(), &text, Role::ExternalSubset);
        self.skip_text_declaration()?;
        self.parse_subset(false)?;
        self.pop_input()?;
        Ok(())
    }

    /// Declarations to the end of a DTD subset: for the internal subset the ']' that closes it, for the external
    /// subset the end of its text.
    fn parse_subset(&mut self, internal: bool) -> R<()> {
        let base = self.inputs.len();
        loop {
            if self.at_end() {
                if self.inputs.len() > base {
                    let top = self.inputs.last().expect("an input above the base");
                    if top.role == Role::BetweenDeclarations && self.include_depth != top.include_depth {
                        return Err(self.fail(self.pos, WF, "a conditional section that begins in a parameter entity must end in it"));
                    }
                    self.pop_input()?;
                    continue;
                }
                if internal {
                    return Err(self.fail(self.pos, WF, "the internal DTD subset is not closed"));
                }
                if self.include_depth != 0 {
                    return Err(self.fail(self.pos, WF, "a conditional section is not closed"));
                }
                return Ok(());
            }
            if self.skip_whitespace() {
                continue;
            }
            // A declaration of the DTD is a step of the reading.
            self.step(1)?;
            let c = self.cur();
            if c == b']' {
                if self.include_depth > 0 && self.starts_with("]]>") {
                    self.pos += 3;
                    self.include_depth -= 1;
                    continue;
                }
                if internal && self.inputs.len() == base {
                    self.pos += 1;
                    return Ok(());
                }
                let message = if self.inputs.len() > base { "']' is not allowed in the replacement text of a parameter entity" } else { "']' is not allowed here" };
                return Err(self.fail(self.pos, WF, message));
            }
            if c == b'%' {
                self.take_declaration_separator_reference()?;
            } else if self.starts_with("<![") {
                self.parse_conditional_section()?;
            } else if self.starts_with("<!--") {
                self.parse_comment(false)?;
            } else if self.starts_with("<?") {
                self.parse_processing_instruction(false)?;
            } else if self.starts_with("<!ENTITY") {
                self.parse_entity_declaration()?;
            } else if self.starts_with("<!ATTLIST") {
                self.parse_attribute_list_declaration()?;
            } else if self.starts_with("<!ELEMENT") {
                self.parse_element_declaration()?;
            } else if self.starts_with("<!NOTATION") {
                self.skip_declaration()?;
            } else {
                return Err(self.fail(self.pos, WF, "a markup declaration was expected in the DTD"));
            }
        }
    }

    /// <![INCLUDE[ declarations ]]> or <![IGNORE[ anything ]]> (XML 1.0 section 3.4). The keyword may come from a
    /// parameter entity. An INCLUDE section's declarations are read by parse_subset, which counts its "]]>".
    fn parse_conditional_section(&mut self) -> R<()> {
        if !self.in_external_context() {
            return Err(self.fail(self.pos, WF, "a conditional section is allowed only in the external DTD subset or an external parameter entity"));
        }
        self.pos += 3; // "<!["
        self.skip_decl_space()?;
        if self.take_keyword("INCLUDE") {
            self.skip_decl_space()?;
            self.expect(b'[', "'[' after INCLUDE")?;
            self.include_depth += 1;
            return Ok(());
        }
        if !self.take_keyword("IGNORE") {
            return Err(self.fail(self.pos, WF, "INCLUDE or IGNORE was expected"));
        }
        self.skip_decl_space()?;
        self.expect(b'[', "'[' after IGNORE")?;
        // Nothing in it is recognized but other sections' "<![" and "]]>", which nest.
        let mut depth = 1;
        while depth > 0 {
            if self.at_end() {
                return Err(self.fail(self.pos, WF, "the ignored section is not closed"));
            }
            if self.starts_with("<![") {
                self.pos += 3;
                depth += 1;
            } else if self.starts_with("]]>") {
                self.pos += 3;
                depth -= 1;
            } else {
                self.take_char()?;
            }
        }
        Ok(())
    }

    /// A parameter-entity reference between declarations: its text is read as declarations.
    fn take_declaration_separator_reference(&mut self) -> R<()> {
        let at = self.pos;
        self.pos += 1; // '%'
        let name = self.read_name()?;
        self.expect(b';', "';' at the end of the parameter-entity reference")?;
        let entity = self.find_parameter_entity(at, &name)?;
        let key = format!("%{name}");
        self.check_not_expanding(at, &key)?;
        if entity.external {
            let (text, why) = self.fetch(at, &key, &entity.system_id, &entity.base_uri, &format!("the external parameter entity %{name};"), true)?;
            let Some(text) = text else {
                // Not read: and so no later entity or attribute-list declaration may be used (XML 1.0 section 5.1).
                self.note_not_read(&format!("the external parameter entity %{name}; ({})", entity.system_id), &why);
                self.stop_declarations = true;
                return Ok(());
            };
            self.count_expansion(at, text.text.len())?;
            self.push_external(at, key, &text, Role::BetweenDeclarations);
            return self.skip_text_declaration();
        }
        self.count_expansion(at, entity.value.len())?;
        self.push_input(at, key, entity.value.clone(), None, Role::BetweenDeclarations);
        Ok(())
    }

    /// EntityValue: character references are expanded now, general entity references are kept as written, and in
    /// the external subset or an external parameter entity a parameter-entity reference's text is read in place,
    /// its quotes as data (XML 1.0 section 4.4.5).
    fn read_entity_value(&mut self) -> R<String> {
        let depth = self.inputs.len();
        let quote = self.cur();
        self.pos += 1;
        let mut value = String::new();
        loop {
            if self.at_end() {
                if self.inputs.len() > depth {
                    self.pop_input()?;
                    continue;
                }
                return Err(self.fail(self.pos, WF, "the entity value is not closed"));
            }
            let c = self.cur();
            if c == quote && self.inputs.len() == depth {
                self.pos += 1;
                return Ok(value);
            }
            if c == b'%' {
                if !self.in_external_context() {
                    return Err(self.fail(self.pos, WF, "a parameter-entity reference is not allowed inside a declaration in the internal DTD subset"));
                }
                self.take_parameter_reference(Role::InLiteral)?;
                continue;
            }
            if c == b'&' {
                if self.byte_at(self.pos + 1) == Some(b'#') {
                    value.push(self.take_character_reference()?);
                    continue;
                }
                let start = self.pos;
                self.read_entity_reference_name(start)?;
                value.push_str(&self.s[start..self.pos]);
                continue;
            }
            value.push(self.take_char()?);
        }
    }

    fn parse_entity_declaration(&mut self) -> R<()> {
        self.pos += 8; // "<!ENTITY"
        self.require_decl_space("<!ENTITY")?;
        let mut parameter = false;
        if !self.at_end() && self.cur() == b'%' {
            self.pos += 1;
            self.require_decl_space("'%'")?;
            parameter = true;
        }
        let name = self.read_name()?;
        self.require_decl_space("the entity name")?;
        // A relative system identifier is taken from where it is declared.
        let mut decl = EntityDecl { base_uri: self.inputs[self.positional_input()].uri.clone(), ..EntityDecl::default() };
        if !self.at_end() && (self.cur() == b'"' || self.cur() == b'\'') {
            decl.value = Rc::from(self.read_entity_value()?);
        } else if self.starts_with("SYSTEM") || self.starts_with("PUBLIC") {
            let (system_id, public_id) = self.read_external_id(false)?;
            decl.system_id = system_id;
            decl.public_id = public_id;
            decl.external = true;
            let space = self.skip_decl_space()?;
            if space && self.starts_with("NDATA") {
                if parameter {
                    return Err(self.fail(self.pos, WF, "a parameter entity cannot be unparsed (NDATA)"));
                }
                self.pos += 5;
                self.require_decl_space("NDATA")?;
                decl.notation = self.read_name()?;
                decl.unparsed = true;
            }
        } else {
            return Err(self.fail(self.pos, WF, "an entity value or an external identifier was expected"));
        }
        self.skip_decl_space()?;
        self.expect(b'>', "'>' at the end of the entity declaration")?;
        if self.stop_declarations || (!parameter && predefined_entity(&name).is_some()) {
            return Ok(());
        }
        let table = if parameter { &mut self.dtd.parameter_entities } else { &mut self.dtd.general_entities };
        if table.contains_key(&name) {
            return Ok(()); // the first declaration binds
        }
        if !parameter && decl.unparsed {
            self.info.unparsed_entities.push(UnparsedEntity {
                name: name.clone(),
                system_id: decl.system_id.clone(),
                public_id: decl.public_id.clone(),
                notation: decl.notation.clone(),
                uri: crate::core::uri::resolve_reference(&decl.system_id, &decl.base_uri).unwrap_or_else(|| decl.system_id.clone()),
            });
        }
        let table = if parameter { &mut self.dtd.parameter_entities } else { &mut self.dtd.general_entities };
        table.insert(name, decl);
        Ok(())
    }

    /// '(' token ('|' token)* ')' with optional white space; names (NOTATION) or name tokens.
    fn read_enumeration(&mut self, names: bool) -> R<()> {
        self.expect(b'(', "'('")?;
        loop {
            self.skip_decl_space()?;
            if names {
                self.read_name()?;
            } else {
                self.read_nmtoken()?;
            }
            self.skip_decl_space()?;
            if !self.at_end() && self.cur() == b')' {
                self.pos += 1;
                return Ok(());
            }
            self.expect(b'|', "'|' or ')'")?;
        }
    }

    fn read_attribute_type(&mut self) -> R<AttributeType> {
        // A keyword is a whole token, so ID does not match the start of IDREFS. (It may end a parameter entity's text.)
        const KEYWORDS: [(&str, AttributeType); 8] = [
            ("CDATA", AttributeType::CData),
            ("IDREFS", AttributeType::IdRefs),
            ("IDREF", AttributeType::IdRef),
            ("ID", AttributeType::Id),
            ("ENTITIES", AttributeType::Tokenized),
            ("ENTITY", AttributeType::Tokenized),
            ("NMTOKENS", AttributeType::Tokenized),
            ("NMTOKEN", AttributeType::Tokenized),
        ];
        for (text, kind) in KEYWORDS {
            if self.take_keyword(text) {
                return Ok(kind);
            }
        }
        if self.take_keyword("NOTATION") {
            self.require_decl_space("NOTATION")?;
            self.read_enumeration(true)?;
            return Ok(AttributeType::Tokenized);
        }
        if !self.at_end() && self.cur() == b'(' {
            self.read_enumeration(false)?;
            return Ok(AttributeType::Tokenized);
        }
        Err(self.fail(self.pos, WF, "an attribute type was expected"))
    }

    fn parse_attribute_list_declaration(&mut self) -> R<()> {
        self.pos += 9; // "<!ATTLIST"
        self.require_decl_space("<!ATTLIST")?;
        let element = self.read_name()?;
        loop {
            let space = self.skip_decl_space()?;
            if self.at_end() {
                return Err(self.fail(self.pos, WF, "the attribute-list declaration is not closed"));
            }
            if self.cur() == b'>' {
                self.pos += 1;
                return Ok(());
            }
            if !space {
                return Err(self.fail(self.pos, WF, "white space must separate attribute definitions"));
            }
            let name = self.read_name()?;
            self.require_decl_space("the attribute name")?;
            let kind = self.read_attribute_type()?;
            self.require_decl_space("the attribute type")?;
            let mut decl = AttributeDecl { name, kind, has_default: false, default_value: String::new() };
            if self.starts_with("#REQUIRED") {
                self.pos += 9;
            } else if self.starts_with("#IMPLIED") {
                self.pos += 8;
            } else {
                if self.starts_with("#FIXED") {
                    self.pos += 6;
                    self.require_decl_space("#FIXED")?;
                }
                decl.default_value = self.read_attribute_value()?;
                decl.has_default = true;
            }
            if self.stop_declarations {
                continue;
            }
            let list = self.dtd.attribute_lists.entry(element.clone()).or_default();
            if !list.iter().any(|d| d.name == decl.name) {
                list.push(decl); // the first declaration binds
            }
        }
    }

    /// An element declaration (XML 1.0 section 3.2): its name, and whether its content is children only - what
    /// follows the '(' that is not #PCDATA. The content model itself is not read.
    fn parse_element_declaration(&mut self) -> R<()> {
        self.pos += 9; // "<!ELEMENT"
        self.require_decl_space("<!ELEMENT")?;
        let name = self.read_name()?;
        self.skip_decl_space()?;
        let mut children = false;
        if !self.at_end() && self.cur() == b'(' {
            self.pos += 1;
            self.skip_decl_space()?;
            children = !self.starts_with("#PCDATA");
        }
        if !self.stop_declarations {
            self.dtd.elements.entry(name).or_insert(children);
        }
        self.skip_to_declaration_end()
    }

    /// A notation declaration: read to its '>' (parameter-entity references in it read in place) and dropped.
    fn skip_declaration(&mut self) -> R<()> {
        self.pos += 2; // "<!"
        self.skip_to_declaration_end()
    }

    fn skip_to_declaration_end(&mut self) -> R<()> {
        loop {
            self.skip_decl_space()?;
            if self.at_end() {
                return Err(self.fail(self.pos, WF, "the declaration is not closed"));
            }
            let c = self.cur();
            if c == b'>' {
                self.pos += 1;
                return Ok(());
            }
            if c == b'"' || c == b'\'' {
                self.read_quoted_literal()?;
                continue;
            }
            self.take_char()?;
        }
    }

    // ---- markup

    fn parse_comment(&mut self, report: bool) -> R<()> {
        self.step(1)?;
        self.pos += 4; // "<!--"
        let mut text = String::new();
        let mut since = self.pos;
        loop {
            if self.at_end() {
                return Err(self.fail(self.pos, WF, "the comment is not closed"));
            }
            self.long_text(&mut since)?;
            if self.starts_with("--") {
                if self.byte_at(self.pos + 2) == Some(b'>') {
                    self.pos += 3;
                    break;
                }
                return Err(self.fail(self.pos, WF, "'--' is not allowed inside a comment"));
            }
            text.push(self.take_char()?);
        }
        if report {
            self.flush_text();
            out!(self).comment(&text);
        }
        Ok(())
    }

    fn parse_processing_instruction(&mut self, report: bool) -> R<()> {
        self.step(1)?;
        let at = self.pos;
        let entity = self.positional_input();
        self.pos += 2; // "<?"
        let target = self.read_name()?;
        if target.eq_ignore_ascii_case("xml") {
            return Err(self.fail(at, WF, "the processing-instruction target 'xml' is reserved"));
        }
        let mut data = String::new();
        if !self.starts_with("?>") {
            if !self.skip_whitespace() {
                return Err(self.fail(self.pos, WF, "white space must follow the processing-instruction target"));
            }
            let mut since = self.pos;
            loop {
                if self.at_end() {
                    return Err(self.fail(at, WF, "the processing instruction is not closed"));
                }
                self.long_text(&mut since)?;
                if self.starts_with("?>") {
                    break;
                }
                data.push(self.take_char()?);
            }
        }
        self.pos += 2; // "?>"
        if report {
            self.flush_text();
            out!(self).processing_instruction(&target, &data);
            if entity != self.open_entity.last().copied().unwrap_or(0) && !self.inputs[entity].uri.is_empty() {
                out!(self).instruction_entity_base(&self.inputs[entity].uri);
            }
        }
        Ok(())
    }

    fn parse_cdata(&mut self) -> R<()> {
        self.step(1)?;
        self.pos += 9; // "<![CDATA["
        let mut text = String::new();
        let mut since = self.pos;
        loop {
            if self.at_end() {
                return Err(self.fail(self.pos, WF, "the CDATA section is not closed"));
            }
            self.long_text(&mut since)?;
            if self.starts_with("]]>") {
                self.pos += 3;
                break;
            }
            text.push(self.take_char()?);
        }
        self.flush_text();
        out!(self).characters(&text);
        Ok(())
    }

    /// The pending character data, delivered: as white space in element content when it is all white space as
    /// written and the element it is in is declared to hold elements only.
    fn flush_text(&mut self) {
        if self.text.is_empty() {
            self.text_chunked = false;
            return;
        }
        let in_element_content = !self.text_chunked
            && !self.dtd.elements.is_empty()
            && !self.text_referenced
            && !self.opt.keep_element_content_whitespace
            && self.open.last().is_some_and(|name| self.dtd.elements.get(name) == Some(&true))
            && self.text.bytes().all(|b| matches!(b, b' ' | b'\t' | b'\n' | b'\r'));
        if in_element_content {
            out!(self).element_content_whitespace(&self.text);
        } else {
            out!(self).characters(&self.text);
        }
        self.text.clear();
        self.text_referenced = false;
        self.text_chunked = false;
    }

    /// An attribute value at pos (the opening quote), normalized as CDATA (XML 1.0 section 3.3.3).
    fn read_attribute_value(&mut self) -> R<String> {
        if self.at_end() || (self.cur() != b'"' && self.cur() != b'\'') {
            return Err(self.fail(self.pos, WF, "a quoted attribute value was expected"));
        }
        let quote = self.cur();
        self.pos += 1;
        let mut value = String::new();
        loop {
            if self.at_end() {
                return Err(self.fail(self.pos, WF, "the attribute value is not closed"));
            }
            let c = self.cur();
            if c == quote {
                self.pos += 1;
                return Ok(value);
            }
            if c == b'<' {
                return Err(self.fail(self.pos, WF, "'<' is not allowed in an attribute value"));
            }
            if c == b'&' {
                let at = self.pos;
                if self.byte_at(self.pos + 1) == Some(b'#') {
                    value.push(self.take_character_reference()?);
                    continue;
                }
                let name = self.read_entity_reference_name(at)?;
                if let Some(predefined) = predefined_entity(&name) {
                    value.push_str(predefined);
                } else {
                    let entity = self.find_general_entity(at, &name)?;
                    self.expand_in_attribute(at, &name, &entity, &mut value)?;
                }
                continue;
            }
            if c == b'\t' || c == b'\n' || c == b'\r' {
                self.take_char()?; // CRLF counts once
                value.push(' ');
                continue;
            }
            let taken = self.take_char()?;
            // NEL or LSEP: a line end, so a space (XML 1.1 section 3.3.3).
            value.push(if self.xml11 && taken == '\n' { ' ' } else { taken });
        }
    }

    fn flags_of(kind: AttributeType) -> u8 {
        match kind {
            AttributeType::Id => ATTR_IS_ID,
            AttributeType::IdRef | AttributeType::IdRefs => ATTR_IS_IDREFS,
            _ => 0,
        }
    }

    /// Applies the DTD to the attributes just read: declared types (normalization, ID flags) and defaults.
    fn apply_attribute_declarations(&mut self, element: &str) {
        for a in &mut self.attributes {
            if a.qname == "xml:id" {
                a.value = normalize_tokenized(&a.value);
                a.flags = ATTR_IS_ID;
                continue;
            }
            if let Some(decl) = self.dtd.find_attribute(element, &a.qname)
                && decl.kind != AttributeType::CData {
                    a.value = normalize_tokenized(&a.value);
                    a.flags = Self::flags_of(decl.kind);
                }
        }
        let Some(list) = self.dtd.attribute_lists.get(element) else { return };
        for decl in list {
            if !decl.has_default || self.attributes.iter().any(|a| a.qname == decl.name) {
                continue;
            }
            self.attributes.push(PendingAttribute {
                qname: decl.name.clone(),
                value: if decl.kind == AttributeType::CData { decl.default_value.clone() } else { normalize_tokenized(&decl.default_value) },
                at: self.pos,
                flags: Self::flags_of(decl.kind),
                declaration: false,
                uri: String::new(),
            });
        }
    }

    /// The URI a prefix is bound to in scope ("" is the default namespace); nothing when it is not declared.
    fn look_up(&self, prefix: &str) -> Option<String> {
        if prefix == "xml" {
            return Some(XML_NAMESPACE.to_owned());
        }
        for (p, uri) in self.bindings.iter().rev() {
            if p == prefix {
                if !prefix.is_empty() && uri.is_empty() {
                    return None; // undeclared (Namespaces in XML 1.1)
                }
                return Some(uri.clone());
            }
        }
        prefix.is_empty().then(String::new) // no default namespace means "no namespace"
    }

    /// The namespace URI of an element's or attribute's QName (Namespaces in XML 1.0); the prefix and local name are
    /// the QName's own parts.
    fn resolve(&self, qname: &str, at: usize, is_element: bool) -> R<String> {
        let (prefix, local) = match qname.find(':') {
            Some(colon) => (&qname[..colon], &qname[colon + 1..]),
            None => ("", qname),
        };
        if !xmlchars::is_ncname(local) || (qname.contains(':') && !xmlchars::is_ncname(prefix)) {
            return Err(self.fail(at, NS, format!("{qname} is not a qualified name")));
        }
        if prefix == "xmlns" {
            return Err(self.fail(at, NS, "the prefix xmlns is reserved for namespace declarations"));
        }
        if prefix.is_empty() && !is_element {
            return Ok(String::new());
        }
        self.look_up(prefix).ok_or_else(|| self.fail(at, NS, format!("the prefix {prefix} is not declared")))
    }

    /// The xmlns and xmlns:prefix attributes among the attributes become bindings in scope.
    fn take_namespace_declarations(&mut self) -> R<Vec<NamespaceDecl>> {
        let mut declared = Vec::new();
        for i in 0..self.attributes.len() {
            let (qname, value, at) = {
                let a = &self.attributes[i];
                if a.qname != "xmlns" && !a.qname.starts_with("xmlns:") {
                    continue;
                }
                (a.qname.clone(), a.value.clone(), a.at)
            };
            self.attributes[i].declaration = true;
            let prefix = if qname == "xmlns" { String::new() } else { qname[6..].to_owned() };
            if !prefix.is_empty() && !xmlchars::is_ncname(&prefix) {
                return Err(self.fail(at, NS, format!("{qname} is not a valid namespace declaration")));
            }
            if prefix == "xmlns" {
                return Err(self.fail(at, NS, "the prefix xmlns cannot be declared"));
            }
            if prefix == "xml" {
                if value != XML_NAMESPACE {
                    return Err(self.fail(at, NS, format!("the prefix xml can only be bound to {XML_NAMESPACE}")));
                }
                continue; // it always is: nothing changes
            }
            if value == XML_NAMESPACE {
                return Err(self.fail(at, NS, format!("only the prefix xml can be bound to {XML_NAMESPACE}")));
            }
            if value == XMLNS_NAMESPACE {
                return Err(self.fail(at, NS, format!("no prefix can be bound to {XMLNS_NAMESPACE}")));
            }
            if !prefix.is_empty() && value.is_empty() && !self.xml11 {
                return Err(self.fail(at, NS, "a prefix cannot be undeclared in XML 1.0"));
            }
            self.bindings.push((prefix.clone(), value.clone()));
            declared.push(NamespaceDecl { prefix, uri: value });
        }
        Ok(declared)
    }

    fn parse_start_tag(&mut self) -> R<()> {
        self.step(1)?;
        self.pos += 1; // '<'
        let element_at = self.pos;
        let qname = self.read_name()?;
        self.attributes.clear();
        let mut empty = false;
        // Hashes of the names of a start tag with many attributes: only a name whose hash was seen is compared.
        let hashes = RandomState::new();
        let mut names = HashSet::new();
        loop {
            let space = self.skip_whitespace();
            if self.at_end() {
                return Err(self.fail(self.pos, WF, "the start tag is not closed"));
            }
            if self.starts_with("/>") {
                self.pos += 2;
                empty = true;
                break;
            }
            if self.cur() == b'>' {
                self.pos += 1;
                break;
            }
            if !space {
                return Err(self.fail(self.pos, WF, "white space must separate attributes"));
            }
            self.step(1)?;
            let at = self.pos;
            let name = self.read_name()?;
            self.skip_whitespace();
            self.expect(b'=', "'=' after the attribute name")?;
            self.skip_whitespace();
            let value = self.read_attribute_value()?;
            if self.attributes.len() >= MANY_ATTRIBUTES && names.is_empty() {
                names.extend(self.attributes.iter().map(|a| hashes.hash_one(&a.qname)));
            }
            let seen = self.attributes.len() < MANY_ATTRIBUTES || !names.insert(hashes.hash_one(&name));
            if seen && self.attributes.iter().any(|a| a.qname == name) {
                return Err(self.fail(at, WF, format!("the attribute {name} appears twice")));
            }
            self.attributes.push(PendingAttribute { qname: name, value, at, flags: 0, declaration: false, uri: String::new() });
        }
        self.apply_attribute_declarations(&qname);
        let scope_start = self.bindings.len();
        let declared = self.take_namespace_declarations()?;
        let element_uri = self.resolve(&qname, element_at, true)?;
        let many = self.attributes.len() > MANY_ATTRIBUTES;
        let mut expanded = HashSet::new();
        for i in 0..self.attributes.len() {
            if self.attributes[i].declaration {
                continue;
            }
            let uri = self.resolve(&self.attributes[i].qname, self.attributes[i].at, false)?;
            self.attributes[i].uri = uri;
            let local_i = local_part(&self.attributes[i].qname);
            let seen = !many || !expanded.insert(hashes.hash_one((self.attributes[i].uri.as_str(), local_i)));
            if let Some(j) = (0..i).filter(|_| seen).find(|&j| !self.attributes[j].declaration && self.attributes[j].uri == self.attributes[i].uri && local_part(&self.attributes[j].qname) == local_i) {
                let (a, b) = (&self.attributes[j], &self.attributes[i]);
                return Err(self.fail(b.at, NS, format!("the attributes {} and {} have the same expanded name", a.qname, b.qname)));
            }
        }
        let (prefix, local) = split_qname(&qname);
        if self.opt.element_lines {
            let line = self.document_line(element_at);
            out!(self).element_line(line);
        }
        out!(self).start_element(Name { prefix, uri: &element_uri, local }, &declared);
        let entity = self.positional_input();
        if entity != self.open_entity.last().copied().unwrap_or(0) && !self.inputs[entity].uri.is_empty() {
            out!(self).entity_base(&self.inputs[entity].uri);
        }
        for a in &self.attributes {
            if !a.declaration {
                let (prefix, local) = split_qname(&a.qname);
                out!(self).attribute(Name { prefix, uri: &a.uri, local }, &a.value, a.flags);
            }
        }
        out!(self).end_start_tag();
        if empty {
            out!(self).end_element();
            self.bindings.truncate(scope_start);
        } else {
            self.open.push(qname);
            self.open_entity.push(entity);
            self.scope_starts.push(scope_start);
        }
        Ok(())
    }

    fn parse_end_tag(&mut self) -> R<()> {
        let at = self.pos;
        self.pos += 2; // "</"
        let name = self.read_name()?;
        self.skip_whitespace();
        self.expect(b'>', "'>' at the end of the end tag")?;
        if self.inputs.len() > 1 && self.open.len() <= self.inputs.last().map_or(0, |i| i.open_depth) {
            return Err(self.fail(at, WF, "an end tag in an entity's replacement text cannot close an element started outside it"));
        }
        let open = self.open.last().cloned().unwrap_or_default();
        if name != open {
            return Err(self.fail(at, WF, format!("the end tag </{name}> does not match <{open}>")));
        }
        self.open.pop();
        self.open_entity.pop();
        let start = self.scope_starts.pop().unwrap_or(0);
        self.bindings.truncate(start);
        out!(self).end_element();
        Ok(())
    }

    /// Character data up to the next '<' or '&'.
    fn parse_char_data(&mut self) -> R<()> {
        let mut since = self.pos;
        while !self.at_end() && self.pos < self.text_limit {
            let c = self.cur();
            if c == b'<' || c == b'&' {
                return Ok(());
            }
            self.long_text(&mut since)?;
            if c == b']' && self.starts_with("]]>") {
                return Err(self.fail(self.pos, WF, "']]>' is not allowed in content"));
            }
            let taken = self.take_char()?;
            self.text.push(taken);
        }
        Ok(())
    }

    /// One piece of the root element's content.
    fn content_step(&mut self) -> R<()> {
        self.ensure_next(false)?;
        if self.at_end() {
            if self.inputs.len() > 1 {
                if self.open.len() != self.inputs.last().map_or(0, |i| i.open_depth) {
                    return Err(self.fail(self.pos, WF, "an element started in an entity's replacement text must end there"));
                }
                return self.pop_input();
            }
            let open = self.open.last().cloned().unwrap_or_default();
            return Err(self.fail(self.pos, WF, format!("the element <{open}> is not closed")));
        }
        let c = self.cur();
        if c == b'<' {
            if self.starts_with("</") {
                self.flush_text();
                self.parse_end_tag()?;
            } else if self.starts_with("<!--") {
                self.parse_comment(true)?;
            } else if self.starts_with("<![CDATA[") {
                self.parse_cdata()?;
            } else if self.starts_with("<?") {
                self.parse_processing_instruction(true)?;
            } else if self.starts_with("<!") {
                return Err(self.fail(self.pos, WF, "a markup declaration is not allowed in content"));
            } else {
                self.flush_text();
                self.parse_start_tag()?;
            }
        } else if c == b'&' {
            self.take_content_reference()?;
        } else {
            let chunk = if self.text_chunk == 0 { usize::MAX } else { self.pos.saturating_add(self.text_chunk) };
            self.text_limit = chunk.min(self.stream_text_limit);
            let read = self.parse_char_data();
            self.text_limit = usize::MAX;
            read?;
            if self.text_chunk != 0 && self.text.len() >= self.text_chunk && !self.text.bytes().all(|b| matches!(b, b' ' | b'\t' | b'\n' | b'\r')) {
                // A long run of character data goes out in pieces; the rest of it is characters too.
                self.flush_text();
                self.text_chunked = true;
            }
        }
        Ok(())
    }

    // ---- reading a document a piece at a time

    /// For a document read a piece at a time, with the document's own text being read: reads on until the text in
    /// memory holds the whole of what comes next - the next piece of markup (after white space, outside the root
    /// element), a reference, or character data up to the next markup or for TEXT_CHUNK bytes - or the document has
    /// ended. What is behind the reading is let go first. Nothing for a document read whole.
    fn ensure_next(&mut self, outside: bool) -> R<()> {
        if self.feed.is_none() || self.inputs.len() > 1 {
            return Ok(());
        }
        self.stream_text_limit = usize::MAX;
        self.trim();
        loop {
            let (bytes, eof) = (self.s.as_bytes(), self.feed.as_ref().is_some_and(|f| f.eof));
            let mut p = self.pos;
            if outside {
                while p < bytes.len() && is_whitespace_byte(bytes[p]) {
                    p += 1;
                }
            }
            let found = if p >= bytes.len() {
                Scan::More
            } else if !outside && before_last_lt(&mut self.last_lt, bytes, p) {
                // A '<' further on ends character data and a reference, and a tag (not "<!" or "<?") too: no '<'
                // may stand inside one, so a tag that runs past it is an error found at that '<' all the same.
                Scan::Complete
            } else if bytes[p] == b'<' || bytes[p] == b'&' || outside {
                markup_end(bytes, p)
            } else {
                // Character data: up to the next markup, or a piece of it with room for "]]>" and a CR LF behind.
                match bytes[p..].iter().position(|&b| b == b'<' || b == b'&') {
                    Some(_) => Scan::Complete,
                    None if bytes.len() >= p + TEXT_CHUNK.max(self.text_chunk) + 4 => {
                        self.stream_text_limit = bytes.len() - 4;
                        Scan::Complete
                    }
                    None => Scan::More,
                }
            };
            if found == Scan::Complete || eof {
                return Ok(());
            }
            self.read_more()?;
        }
    }

    /// Lets go of the text behind the reading, once it is far enough in.
    fn trim(&mut self) {
        let Some(trim_at) = self.feed.as_ref().map(|f| f.trim_at) else {
            return;
        };
        let shift = self.pos;
        // Never between the CR and LF of one line end: the place of what follows would be counted wrong.
        if shift < trim_at || self.s.as_bytes().get(shift.wrapping_sub(1)) == Some(&b'\r') {
            return;
        }
        if self.opt.element_lines && self.counted.0 < shift {
            self.document_line(shift);
        }
        self.counted.0 = self.counted.0.saturating_sub(shift);
        let (line, column) = line_and_column(self.s.as_bytes(), shift);
        self.origin = after_origin(self.origin, line, column);
        let kept: Rc<str> = Rc::from(&self.s[shift..]);
        self.s = kept.clone();
        self.last_lt = (0, 0, None);
        self.inputs[0].text = kept;
        self.pos = 0;
        if let Some(bad) = self.inputs[0].bad.take() {
            self.inputs[0].bad = Some(Rc::new(BadBytes { at: bad.at - shift, error: bad.error.clone() }));
        }
    }

    /// Reads the next piece of the document onto the end of its text.
    fn read_more(&mut self) -> R<()> {
        let Some(feed) = self.feed.as_mut() else {
            return Ok(());
        };
        let mut buffer = vec![0u8; feed.read_size];
        let read = loop {
            match feed.reader.read(&mut buffer) {
                Ok(n) => break Ok(n),
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => break Err(format!("cannot read the document: {e}")),
            }
        };
        let read = match read {
            Ok(n) => n,
            Err(message) => return Err(self.fail(self.s.len(), IO, message)),
        };
        feed.eof = read == 0;
        let piece = feed.decoder.decode(&buffer[..read], read == 0)?;
        if piece.bad.is_some() {
            feed.eof = true;
        }
        let mut text = String::with_capacity(self.s.len() + piece.text.len());
        text.push_str(&self.s);
        text.push_str(&piece.text);
        let at = self.s.len() + piece.text.len().saturating_sub('\u{FFFF}'.len_utf8());
        let text: Rc<str> = Rc::from(text);
        self.s = text.clone();
        self.inputs[0].text = text;
        self.last_lt = (0, 0, None);
        if let Some(error) = piece.bad {
            self.inputs[0].bad = Some(Rc::new(BadBytes { at, error }));
        }
        Ok(())
    }
}

/// Whether a '<' stands in `bytes` after `p` and what starts at `p` ends before it: character data, a reference,
/// or a start or end tag. `cache` keeps the text's address and length with the place of its last '<'.
fn before_last_lt(cache: &mut (usize, usize, Option<usize>), bytes: &[u8], p: usize) -> bool {
    let key = (bytes.as_ptr() as usize, bytes.len());
    if (cache.0, cache.1) != key {
        *cache = (key.0, key.1, bytes.iter().rposition(|&b| b == b'<'));
    }
    let Some(last) = cache.2 else {
        return false;
    };
    last > p && (bytes[p] != b'<' || !matches!(bytes[p + 1], b'!' | b'?'))
}

/// Whether the text in memory holds the whole of what comes next.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Scan {
    Complete,
    More,
}

/// The index just after `pattern` at or after `from`.
fn find_after(bytes: &[u8], from: usize, pattern: &[u8]) -> Option<usize> {
    bytes.get(from..)?.windows(pattern.len()).position(|w| w == pattern).map(|i| from + i + pattern.len())
}

/// Whether the markup (or reference) at p is all in bytes. Malformed markup counts as there once a few bytes of it
/// are: reading then makes the error. Markup with an unclosed quote is there only once the document has ended.
fn markup_end(bytes: &[u8], p: usize) -> Scan {
    let found = |end: Option<usize>| if end.is_some() { Scan::Complete } else { Scan::More };
    let rest = &bytes[p..];
    if rest[0] == b'&' {
        return found(rest.iter().position(|&b| b == b';' || b == b'<'));
    }
    if rest[0] != b'<' {
        return Scan::Complete;
    }
    if rest.len() < 9 {
        return Scan::More;
    }
    if rest.starts_with(b"<!--") {
        found(find_after(bytes, p + 4, b"-->"))
    } else if rest.starts_with(b"<![CDATA[") {
        found(find_after(bytes, p + 9, b"]]>"))
    } else if rest.starts_with(b"<?") {
        found(find_after(bytes, p + 2, b"?>"))
    } else if rest.starts_with(b"<!DOCTYPE") {
        doctype_end(bytes, p + 9)
    } else if rest.starts_with(b"<!") || rest.starts_with(b"</") {
        found(rest.iter().position(|&b| b == b'>'))
    } else {
        // A start tag: its end is the first '>' outside the quotes of its attribute values.
        let mut quote = 0u8;
        for &b in &rest[1..] {
            if quote != 0 {
                if b == quote {
                    quote = 0;
                }
            } else if b == b'"' || b == b'\'' {
                quote = b;
            } else if b == b'>' {
                return Scan::Complete;
            }
        }
        Scan::More
    }
}

/// Whether the rest of a document type declaration (from just after "<!DOCTYPE") is all in bytes: its internal
/// subset's literals, comments and processing instructions passed over whole.
fn doctype_end(bytes: &[u8], from: usize) -> Scan {
    let mut i = from;
    let mut subset = false;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'"' || b == b'\'' {
            match bytes[i + 1..].iter().position(|&c| c == b) {
                Some(k) => i += k + 2,
                None => return Scan::More,
            }
            continue;
        }
        if subset && b == b'<' {
            if bytes.len() < i + 4 {
                return Scan::More;
            }
            let end = if bytes[i..].starts_with(b"<!--") {
                Some(find_after(bytes, i + 4, b"-->"))
            } else if bytes[i..].starts_with(b"<?") {
                Some(find_after(bytes, i + 2, b"?>"))
            } else {
                None
            };
            match end {
                Some(Some(e)) => {
                    i = e;
                    continue;
                }
                Some(None) => return Scan::More,
                None => {}
            }
        }
        if b == b'[' && !subset {
            subset = true;
        } else if b == b']' && subset {
            subset = false;
        } else if b == b'>' && !subset {
            return Scan::Complete;
        }
        i += 1;
    }
    Scan::More
}

/// A line and column counted in a text that begins at `origin` of the document, as a line and column of the
/// document.
fn after_origin(origin: (u32, u32), line: u32, column: u32) -> (u32, u32) {
    if line == 1 { (origin.0, origin.1 + column - 1) } else { (origin.0 + line - 1, column) }
}

fn split_qname(qname: &str) -> (&str, &str) {
    match qname.find(':') {
        Some(colon) => (&qname[..colon], &qname[colon + 1..]),
        None => ("", qname),
    }
}

fn local_part(qname: &str) -> &str {
    split_qname(qname).1
}

/// Parses a whole document that is already UTF-8 and delivers it to `out` (Namespaces in XML 1.0 applied; XML 1.1
/// and Namespaces in XML 1.1 when it declares version 1.1). The error names what is wrong and where; the DTD's
/// facts come back on success.
pub fn parse_xml(utf8: &str, options: &ParseOptions, out: &mut dyn Receiver) -> Result<DtdInfo, XmlError> {
    Parser::new(Rc::from(utf8), options, Sink::Push(out)).run()
}

/// Parses a whole document as bytes: the encoding comes from the byte-order mark, the first four bytes and the XML
/// declaration (XML 1.0 Appendix F).
pub fn parse_xml_bytes(bytes: &[u8], options: &ParseOptions, out: &mut dyn Receiver) -> Result<DtdInfo, XmlError> {
    let decoded = decode_xml_text(bytes, options)?;
    let mut parser = Parser::new(Rc::from(decoded.text), options, Sink::Push(out));
    parser.inputs[0].bad = decoded.bad.clone();
    let info = parser.run()?;
    // Reading stops at bytes that are not UTF-8 before the document's end; a document that ended well has none.
    match decoded.bad {
        Some(bad) => Err(bad.error.clone()),
        None => Ok(info),
    }
}

/// Parses a document as it is read from `reader`, keeping in memory only what is still to be read of it (but for
/// the largest piece of markup in it, and an encoding only a DecodeHook knows, which is read whole first). The same
/// events and the same errors as parse_xml_bytes on all its bytes, but for where an encoding error is met: here,
/// once the reading gets there.
pub fn parse_xml_reader<'a>(reader: impl Read + 'a, options: &'a ParseOptions, out: &'a mut dyn Receiver) -> Result<DtdInfo, XmlError> {
    let mut parser = reading_parser(Box::new(reader), options, Sink::Push(out), READ_SIZE, TRIM_AT)?;
    let info = parser.run()?;
    // As parse_xml_bytes: a document that ended well has no bytes that are not UTF-8.
    match &parser.inputs[0].bad {
        Some(bad) => Err(bad.error.clone()),
        None => Ok(info),
    }
}

/// A parser for a document read from `reader`: the start of it read for its encoding.
fn reading_parser<'a>(mut reader: Box<dyn Read + 'a>, options: &'a ParseOptions, sink: Sink<'a>, read_size: usize, trim_at: usize) -> Result<Parser<'a>, XmlError> {
    let io = |e: std::io::Error| XmlError::new(IO, format!("cannot read the document: {e}"), options.base_uri.clone(), 1, 1);
    // Enough of the start for the byte-order mark and the XML declaration.
    let mut head = Vec::new();
    let mut buffer = vec![0u8; read_size.max(4)];
    let mut eof = false;
    let declared = |h: &[u8]| h.windows(2).any(|w| w == b"?>") || h.windows(4).any(|w| w == b"?\0>\0" || w == b"\0?\0>");
    while !eof && head.len() < 4096 && !declared(&head) {
        let n = loop {
            match reader.read(&mut buffer) {
                Ok(n) => break n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => return Err(io(e)),
            }
        };
        eof = n == 0;
        head.extend_from_slice(&buffer[..n]);
    }
    let Some((mut decoder, skip)) = StreamDecoder::for_head(&head, options) else {
        // Decoded whole: read the rest, then as parse_xml_bytes.
        reader.read_to_end(&mut head).map_err(io)?;
        let decoded = decode_xml_text(&head, options)?;
        let mut parser = Parser::new(Rc::from(decoded.text), options, sink);
        parser.inputs[0].bad = decoded.bad;
        return Ok(parser);
    };
    let piece = decoder.decode(&head[skip..], eof)?;
    let at = piece.text.len().saturating_sub('\u{FFFF}'.len_utf8());
    let bad = piece.bad.is_some();
    let mut parser = Parser::new(Rc::from(piece.text), options, sink);
    if let Some(error) = piece.bad {
        parser.inputs[0].bad = Some(Rc::new(BadBytes { at, error }));
    }
    parser.feed = Some(Feed { reader, decoder, eof: eof || bad, read_size: read_size.max(1), trim_at });
    Ok(parser)
}

/// A document read one event at a time: from text in memory, or from a reader a piece at a time (see
/// parse_xml_reader). A long run of character data comes in pieces of about 64 KiB. The events and errors are
/// parse_xml's.
pub struct XmlPull<'a> {
    parser: Parser<'a>,
    /// Bytes in the document that are not UTF-8: an error once the reading has ended, if it gets that far.
    bad: Option<XmlError>,
}

impl<'a> XmlPull<'a> {
    /// A document that is already UTF-8.
    pub fn from_str(text: &str, options: &'a ParseOptions) -> Self {
        let mut parser = Parser::new(Rc::from(text), options, Sink::Queue(EventQueue::default()));
        parser.text_chunk = TEXT_CHUNK;
        Self { parser, bad: None }
    }

    /// A document read from `reader` as the events are taken. The start of it is read now (for its encoding).
    pub fn from_reader(reader: impl Read + 'a, options: &'a ParseOptions) -> Result<Self, XmlError> {
        Self::reading(Box::new(reader), options, READ_SIZE, TRIM_AT, TEXT_CHUNK)
    }

    /// from_reader with the sizes of its reads, of its window and of the pieces of character data given.
    pub(crate) fn reading(reader: Box<dyn Read + 'a>, options: &'a ParseOptions, read_size: usize, trim_at: usize, text_chunk: usize) -> Result<Self, XmlError> {
        let mut parser = reading_parser(reader, options, Sink::Queue(EventQueue::default()), read_size, trim_at)?;
        parser.text_chunk = text_chunk.max(1);
        let bad = parser.inputs[0].bad.as_ref().map(|b| b.error.clone());
        Ok(Self { parser, bad })
    }

    /// The next event; nothing once the document has ended (after EndDocument).
    pub fn next_event(&mut self) -> Result<Option<XmlEvent>, XmlError> {
        loop {
            if let Sink::Queue(queue) = &mut self.parser.sink
                && let Some(event) = queue.events.pop_front()
            {
                return Ok(Some(event));
            }
            if self.parser.stage == Stage::Done {
                let bad = self.parser.inputs[0].bad.as_ref().map(|b| b.error.clone());
                return match bad.or(self.bad.take()) {
                    Some(error) => Err(error),
                    None => Ok(None),
                };
            }
            self.parser.advance()?;
        }
    }

    /// A string of an event given back, done with: its room is used for a later event's characters.
    pub fn recycle(&mut self, text: String) {
        if let Sink::Queue(queue) = &mut self.parser.sink {
            queue.recycle(text);
        }
    }

    /// The facts of the document's DTD: whole once the document type declaration has been read.
    pub fn dtd_info(&self) -> &DtdInfo {
        &self.parser.info
    }

    /// How many bytes of the document's text are in memory now.
    pub fn text_in_memory(&self) -> usize {
        self.parser.inputs[0].text.len()
    }
}
