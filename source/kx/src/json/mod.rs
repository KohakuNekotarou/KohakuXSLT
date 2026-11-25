//! JSON (RFC 7159), independent of XPath: a reader that hands out one event at a time, and the characters of JSON
//! strings (string.rs). The reader does not recurse - what it is inside of is a stack of its own - so JSON nested
//! any number of levels deep is read in the space of that stack. It checks the grammar strictly: one value, white
//! space (space, tab, line feed, carriage return) around tokens, an optional byte order mark first.

pub mod string;
#[cfg(test)]
mod tests;

pub use string::{Escaping, InvalidEscape, RawString, is_xml_char, normalized_key, write_string};

#[derive(Clone, Debug, PartialEq)]
pub struct JsonError {
    pub message: String,
    /// Where in the text, in bytes.
    pub offset: usize,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event<'a> {
    StartObject,
    EndObject,
    StartArray,
    EndArray,
    /// The name of the object's next entry, as written between its quotation marks.
    Key(RawString<'a>),
    /// A string, as written between its quotation marks (its escapes checked, not decoded).
    String(RawString<'a>),
    /// A number, as written.
    Number(&'a str),
    Boolean(bool),
    Null,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Container {
    Object,
    Array,
}

/// What the reader expects next.
#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    /// The one value of the text.
    Top,
    /// After '[': a value or ']'.
    FirstMember,
    /// After ',' in an array, or ':' in an object: a value.
    Value,
    /// After '{': a key or '}'.
    FirstKey,
    /// After ',' in an object: a key.
    Key,
    /// After a key: ':'.
    Colon,
    /// After a value: ',' or the end of its container (or of the text).
    AfterValue,
}

pub struct Reader<'a> {
    text: &'a str,
    pos: usize,
    stack: Vec<Container>,
    state: State,
}

fn is_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r')
}

impl<'a> Reader<'a> {
    pub fn new(text: &'a str) -> Self {
        let pos = if text.starts_with('\u{FEFF}') { '\u{FEFF}'.len_utf8() } else { 0 };
        Self { text, pos, stack: Vec::new(), state: State::Top }
    }

    fn error(&self, message: impl Into<String>) -> JsonError {
        JsonError { message: message.into(), offset: self.pos }
    }

    fn peek(&self) -> Option<u8> {
        self.text.as_bytes().get(self.pos).copied()
    }

    fn skip_space(&mut self) {
        while self.peek().is_some_and(is_space) {
            self.pos += 1;
        }
    }

    /// The next event; None once the text's one value has been read and only white space follows it.
    pub fn next_event(&mut self) -> Result<Option<Event<'a>>, JsonError> {
        loop {
            self.skip_space();
            let b = self.peek();
            match self.state {
                State::Top | State::Value => return self.value().map(Some),
                State::FirstMember if b == Some(b']') => return Ok(Some(self.close(Container::Array))),
                State::FirstMember => return self.value().map(Some),
                State::FirstKey if b == Some(b'}') => return Ok(Some(self.close(Container::Object))),
                State::FirstKey | State::Key => {
                    if b != Some(b'"') {
                        return Err(self.error("a key, in quotation marks, is expected"));
                    }
                    let key = self.string()?;
                    self.state = State::Colon;
                    return Ok(Some(Event::Key(key)));
                }
                State::Colon => {
                    if b != Some(b':') {
                        return Err(self.error("':' is expected after a key"));
                    }
                    self.pos += 1;
                    self.state = State::Value;
                }
                State::AfterValue => match (self.stack.last(), b) {
                    (None, None) => return Ok(None),
                    (None, Some(_)) => return Err(self.error("only white space may follow the value")),
                    (Some(Container::Array), Some(b',')) => {
                        self.pos += 1;
                        self.state = State::Value;
                    }
                    (Some(Container::Array), Some(b']')) => return Ok(Some(self.close(Container::Array))),
                    (Some(Container::Object), Some(b',')) => {
                        self.pos += 1;
                        self.state = State::Key;
                    }
                    (Some(Container::Object), Some(b'}')) => return Ok(Some(self.close(Container::Object))),
                    (Some(Container::Array), _) => return Err(self.error("',' or ']' is expected")),
                    (Some(Container::Object), _) => return Err(self.error("',' or '}' is expected")),
                },
            }
        }
    }

    fn close(&mut self, container: Container) -> Event<'a> {
        self.pos += 1;
        self.stack.pop();
        self.state = State::AfterValue;
        if container == Container::Array { Event::EndArray } else { Event::EndObject }
    }

    /// A value at pos (white space skipped): a container's start, or a whole string, number or literal.
    fn value(&mut self) -> Result<Event<'a>, JsonError> {
        let event = match self.peek() {
            None => return Err(self.error("a value is expected")),
            Some(b'{') => {
                self.pos += 1;
                self.stack.push(Container::Object);
                self.state = State::FirstKey;
                return Ok(Event::StartObject);
            }
            Some(b'[') => {
                self.pos += 1;
                self.stack.push(Container::Array);
                self.state = State::FirstMember;
                return Ok(Event::StartArray);
            }
            Some(b'"') => Event::String(self.string()?),
            Some(b'-' | b'0'..=b'9') => Event::Number(self.number()?),
            Some(_) if self.literal("true") => Event::Boolean(true),
            Some(_) if self.literal("false") => Event::Boolean(false),
            Some(_) if self.literal("null") => Event::Null,
            Some(_) => return Err(self.error("a value is expected")),
        };
        self.state = State::AfterValue;
        Ok(event)
    }

    fn literal(&mut self, word: &str) -> bool {
        if self.text[self.pos..].starts_with(word) {
            self.pos += word.len();
            true
        } else {
            false
        }
    }

    fn digits(&mut self) -> usize {
        let start = self.pos;
        while self.peek().is_some_and(|b| b.is_ascii_digit()) {
            self.pos += 1;
        }
        self.pos - start
    }

    /// -?(0|[1-9][0-9]*)(\.[0-9]+)?([eE][+-]?[0-9]+)?
    fn number(&mut self) -> Result<&'a str, JsonError> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        match self.peek() {
            Some(b'0') => self.pos += 1,
            Some(b'1'..=b'9') => {
                self.digits();
            }
            _ => return Err(self.error("a digit is expected")),
        }
        if self.peek() == Some(b'.') {
            self.pos += 1;
            if self.digits() == 0 {
                return Err(self.error("a digit is expected after '.'"));
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            if self.digits() == 0 {
                return Err(self.error("a digit is expected in the exponent"));
            }
        }
        Ok(&self.text[start..self.pos])
    }

    /// A string at pos (its opening quotation mark): what is between the quotation marks, its escapes checked.
    fn string(&mut self) -> Result<RawString<'a>, JsonError> {
        let bytes = self.text.as_bytes();
        self.pos += 1;
        let start = self.pos;
        loop {
            match bytes.get(self.pos) {
                None => return Err(self.error("the string is not closed")),
                Some(b'"') => {
                    let raw = RawString(&self.text[start..self.pos]);
                    self.pos += 1;
                    return Ok(raw);
                }
                Some(b'\\') => {
                    match bytes.get(self.pos + 1) {
                        Some(b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't') => self.pos += 2,
                        Some(b'u') if bytes.get(self.pos + 2..self.pos + 6).is_some_and(|h| h.iter().all(u8::is_ascii_hexdigit)) => self.pos += 6,
                        _ => return Err(self.error("not a JSON escape sequence")),
                    }
                }
                Some(&b) if b < 0x20 => return Err(self.error("a control character must be escaped")),
                Some(_) => self.pos += 1,
            }
        }
    }
}
