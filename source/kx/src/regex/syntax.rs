//! Reading a regular expression into a tree (F&O 3.1 section 5.6.1: XSD's grammar, appendix G of XSD 1.1, with the
//! anchors, reluctant quantifiers, non-capturing groups and back-references added) under the flags (5.6.2). The i
//! flag is applied here: a character, a range and a single-character escape stand for the set with their case
//! variants added; the other escapes (\p, \d, \s, \i, \c, \w) and the wildcard stay as they are.

use std::collections::HashMap;

use super::charset::{self, CharSet};
use crate::core::error::XPathError;

type R<T> = Result<T, XPathError>;

/// The most groups and character class expressions one may nest inside another (reading recurses once a level).
pub const MAX_NESTING: u32 = 256;

/// The most ranges the different class escapes and character class expressions of one expression may hold (8
/// bytes each; KXLM0005 beyond). A class holding \w holds some thousand: without a limit a long expression of
/// different classes would take memory without end. The same escape or class written again is held once.
pub const MAX_CLASS_RANGES: usize = 4_000_000;

/// A quantifier's maximum when it has none; a count past u64::MAX is u64::MAX too (no string is that long).
pub const UNBOUNDED: u64 = u64::MAX;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Flags {
    /// s: the wildcard matches every character (newline and carriage return too).
    pub dot_all: bool,
    /// m: ^ and $ match at the starts and ends of lines.
    pub multi_line: bool,
    /// i: characters match their case variants.
    pub case_insensitive: bool,
    /// x: white space outside character classes is not part of the expression.
    pub extended: bool,
    /// q: every character stands for itself.
    pub literal: bool,
}

impl Flags {
    /// The flags a string sets: its letters, in any order, any number of times (FORX0001 for any other).
    pub fn parse(flags: &str) -> R<Flags> {
        let mut f = Flags::default();
        for c in flags.chars() {
            match c {
                's' => f.dot_all = true,
                'm' => f.multi_line = true,
                'i' => f.case_insensitive = true,
                'x' => f.extended = true,
                'q' => f.literal = true,
                _ => return Err(XPathError::new("FORX0001", format!("'{c}' is not a flag of a regular expression (s, m, i, x and q are)"))),
            }
        }
        Ok(f)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Node {
    Empty,
    Char(char),
    Set(CharSet),
    /// ^: the start of the string (of a line, under m).
    Start,
    /// $: the end of the string (of a line, under m).
    End,
    BackRef(usize),
    /// A parenthesized expression; capture: its group number, None for (?:...).
    Group { capture: Option<usize>, body: Box<Node> },
    Concat(Vec<Node>),
    /// The alternatives, in the order they are tried.
    Alt(Vec<Node>),
    /// body min to max times (max UNBOUNDED: no limit); greedy: as many as can be, else as few.
    Repeat { body: Box<Node>, min: u64, max: u64, greedy: bool },
}

pub struct Parsed {
    pub root: Node,
    /// The capturing groups, numbered from 1 by their opening parentheses.
    pub groups: usize,
    /// For each group, the number of the last group that opens inside it (itself when none does); entry 0 is
    /// the whole expression's, the last group. Group numbers are in pre-order, so a is an ancestor of g exactly
    /// when a < g <= last_descendant[a].
    pub last_descendant: Vec<usize>,
}

/// The tree of pattern under flags; FORX0002 when it is not a regular expression.
pub fn parse(pattern: &str, flags: &Flags) -> R<Parsed> {
    if flags.literal {
        let items = pattern.chars().map(|c| literal(c, flags.case_insensitive)).collect();
        return Ok(Parsed { root: concat(items), groups: 0, last_descendant: vec![0] });
    }
    let chars = if flags.extended { strip_white_space(pattern) } else { pattern.chars().collect() };
    let mut p = Parser {
        chars,
        at: 0,
        flags,
        depth: 0,
        groups: 0,
        closed: vec![true],
        last_descendant: vec![0],
        escapes: HashMap::new(),
        classes: HashMap::new(),
        held: 0,
    };
    let root = p.reg_exp()?;
    if p.at < p.chars.len() {
        return Err(p.fail("a ')' closes no group"));
    }
    p.last_descendant[0] = p.groups;
    Ok(Parsed { root, groups: p.groups, last_descendant: p.last_descendant })
}

fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r')
}

/// The x flag: the pattern without the white space outside character class expressions (escaped white space
/// too: "hello\ sworld" is "hello\sworld").
fn strip_white_space(pattern: &str) -> Vec<char> {
    let mut out = Vec::with_capacity(pattern.len());
    let mut depth = 0u32;
    let mut chars = pattern.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                out.push(c);
                let escaped = if depth == 0 { chars.by_ref().find(|c| !is_space(*c)) } else { chars.next() };
                out.extend(escaped);
            }
            '[' => {
                depth += 1;
                out.push(c);
            }
            ']' => {
                depth = depth.saturating_sub(1);
                out.push(c);
            }
            _ if depth == 0 && is_space(c) => {}
            _ => out.push(c),
        }
    }
    out
}

/// A character as an atom: itself, or under i the set of it and its case variants.
fn literal(c: char, case_insensitive: bool) -> Node {
    if case_insensitive {
        let set = CharSet::single(c).case_closure();
        if set != CharSet::single(c) {
            return Node::Set(set);
        }
    }
    Node::Char(c)
}

fn concat(mut items: Vec<Node>) -> Node {
    match items.len() {
        0 => Node::Empty,
        1 => items.pop().unwrap_or(Node::Empty),
        _ => Node::Concat(items),
    }
}

/// The character a single-character escape \c stands for (XSD 1.1 [84] with F&O's \$).
fn single_escape(c: char) -> Option<char> {
    match c {
        'n' => Some('\n'),
        'r' => Some('\r'),
        't' => Some('\t'),
        '\\' | '|' | '.' | '?' | '*' | '+' | '(' | ')' | '{' | '}' | '$' | '-' | '[' | ']' | '^' => Some(c),
        _ => None,
    }
}

fn point(c: char) -> (u32, u32) {
    (c as u32, c as u32)
}

/// A digit string's value, u64::MAX past it.
fn saturate(digits: &str) -> u64 {
    digits.bytes().try_fold(0u64, |n, d| n.checked_mul(10)?.checked_add(u64::from(d - b'0'))).unwrap_or(u64::MAX)
}

/// a < b, for strings of digits of any length.
fn less(a: &str, b: &str) -> bool {
    let (a, b) = (a.trim_start_matches('0'), b.trim_start_matches('0'));
    (a.len(), a) < (b.len(), b)
}

/// A character inside a class: one written as itself (plain) or escaped, or a class escape's set.
enum Single {
    Char { c: char, plain: bool },
    Class(CharSet),
}

struct Parser<'a> {
    chars: Vec<char>,
    at: usize,
    flags: &'a Flags,
    depth: u32,
    groups: usize,
    /// closed[g]: group g's ')' has been read.
    closed: Vec<bool>,
    last_descendant: Vec<usize>,
    /// The sets of the class escapes read so far, by the escape's letter and property name.
    escapes: HashMap<(char, String), CharSet>,
    /// The sets of the character class expressions read so far, by their text.
    classes: HashMap<Vec<char>, CharSet>,
    /// The ranges those sets hold.
    held: usize,
}

// Reading recurses once a level of nesting through reg_exp, branch, piece, atom and group, or through class_expr:
// what only those call stays out of line (#[inline(never)]) so as not to enlarge their frames, which a level of
// nesting costs.
impl Parser<'_> {
    #[inline(never)]
    fn fail(&self, what: &str) -> XPathError {
        XPathError::new("FORX0002", format!("the regular expression is invalid at character {}: {what}", self.at + 1))
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.at).copied()
    }

    fn peek_at(&self, ahead: usize) -> Option<char> {
        self.chars.get(self.at + ahead).copied()
    }

    fn next(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.at += 1;
        Some(c)
    }

    #[inline(never)]
    fn enter(&mut self) -> R<()> {
        self.depth += 1;
        if self.depth > MAX_NESTING {
            return Err(self.fail(&format!("groups and character classes nest more than {MAX_NESTING} deep")));
        }
        Ok(())
    }

    fn reg_exp(&mut self) -> R<Node> {
        let mut branches = vec![self.branch()?];
        while self.peek() == Some('|') {
            self.at += 1;
            branches.push(self.branch()?);
        }
        Ok(if branches.len() == 1 { branches.pop().unwrap_or(Node::Empty) } else { Node::Alt(branches) })
    }

    fn branch(&mut self) -> R<Node> {
        let mut pieces = Vec::new();
        while let Some(c) = self.peek() {
            if c == '|' || c == ')' {
                break;
            }
            pieces.push(self.piece()?);
        }
        Ok(concat(pieces))
    }

    fn piece(&mut self) -> R<Node> {
        let atom = self.atom()?;
        let (min, max) = match self.peek() {
            Some(c @ ('?' | '*' | '+')) => {
                self.at += 1;
                match c {
                    '?' => (0, 1),
                    '*' => (0, UNBOUNDED),
                    _ => (1, UNBOUNDED),
                }
            }
            Some('{') => {
                self.at += 1;
                self.quantity()?
            }
            _ => return Ok(atom),
        };
        let greedy = self.peek() != Some('?');
        if !greedy {
            self.at += 1;
        }
        Ok(Node::Repeat { body: Box::new(atom), min, max, greedy })
    }

    /// After '{': n}, n,} or n,m} (n <= m).
    #[inline(never)]
    fn quantity(&mut self) -> R<(u64, u64)> {
        let min = self.digits().ok_or_else(|| self.fail("'{' is followed by a number in a quantifier"))?;
        let max = if self.peek() == Some(',') {
            self.at += 1;
            self.digits()
        } else {
            Some(min.clone())
        };
        if self.next() != Some('}') {
            return Err(self.fail("a quantifier ends with '}'"));
        }
        if max.as_deref().is_some_and(|max| less(max, &min)) {
            return Err(self.fail("a quantifier {n,m} needs n <= m"));
        }
        Ok((saturate(&min), max.map_or(UNBOUNDED, |max| saturate(&max))))
    }

    fn digits(&mut self) -> Option<String> {
        let start = self.at;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.at += 1;
        }
        (self.at > start).then(|| self.chars[start..self.at].iter().collect())
    }

    fn atom(&mut self) -> R<Node> {
        let Some(c) = self.next() else {
            return Err(self.fail("an atom is missing"));
        };
        match c {
            '(' => self.group(),
            '[' => Ok(Node::Set(self.class_expr()?)),
            '\\' => self.escape(),
            '.' => Ok(Node::Set(self.wildcard())),
            '^' => Ok(Node::Start),
            '$' => Ok(Node::End),
            '?' | '*' | '+' | '{' | '}' | ']' | ')' | '|' => Err(self.misplaced(c)),
            _ => Ok(literal(c, self.flags.case_insensitive)),
        }
    }

    /// The error for a metacharacter, just read, where an atom should be.
    #[inline(never)]
    fn misplaced(&mut self, c: char) -> XPathError {
        self.at -= 1;
        self.fail(&format!("'{c}' cannot stand here (written as itself it is \\{c})"))
    }

    /// After '(': a capturing group, or (?:...).
    fn group(&mut self) -> R<Node> {
        self.enter()?;
        let capture = if self.peek() == Some('?') {
            if self.peek_at(1) != Some(':') {
                return Err(self.fail("'(?' is followed by ':' (XPath has no other kind of group)"));
            }
            self.at += 2;
            None
        } else {
            self.groups += 1;
            self.closed.push(false);
            self.last_descendant.push(0);
            Some(self.groups)
        };
        let body = self.reg_exp()?;
        if self.next() != Some(')') {
            return Err(self.fail("a '(' is not closed with ')'"));
        }
        if let Some(g) = capture {
            self.closed[g] = true;
            self.last_descendant[g] = self.groups;
        }
        self.depth -= 1;
        Ok(Node::Group { capture, body: Box::new(body) })
    }

    #[inline(never)]
    fn wildcard(&self) -> CharSet {
        if self.flags.dot_all { CharSet::all() } else { CharSet::from_ranges(vec![point('\n'), point('\r')]).complement() }
    }

    /// After '\' outside a class: a single-character escape, a back-reference or a class escape.
    #[inline(never)]
    fn escape(&mut self) -> R<Node> {
        let Some(c) = self.next() else {
            return Err(self.fail("the regular expression ends with '\\'"));
        };
        if let Some(single) = single_escape(c) {
            return Ok(literal(single, self.flags.case_insensitive));
        }
        if ('1'..='9').contains(&c) {
            return self.back_reference(c);
        }
        Ok(Node::Set(self.class_escape(c)?))
    }

    /// \N (first: its first digit): the digits after it belong to it while the group they number has opened
    /// before it (F&O 5.6.1.4); the group must have closed before it too.
    fn back_reference(&mut self, first: char) -> R<Node> {
        let mut n = first as usize - '0' as usize;
        while let Some(d) = self.peek().and_then(|c| c.to_digit(10)) {
            match n.checked_mul(10).and_then(|v| v.checked_add(d as usize)) {
                Some(more) if more <= self.groups => {
                    n = more;
                    self.at += 1;
                }
                _ => break,
            }
        }
        if n > self.groups || !self.closed[n] {
            return Err(self.fail(&format!("\\{n} refers to a group that does not close before it")));
        }
        Ok(Node::BackRef(n))
    }

    /// The set of a multi-character escape (\s \i \c \d \w and their complements) or a category escape, c the
    /// character after '\'.
    #[inline(never)]
    fn class_escape(&mut self, c: char) -> R<CharSet> {
        let name = match c {
            's' | 'S' | 'i' | 'I' | 'c' | 'C' | 'd' | 'D' | 'w' | 'W' => String::new(),
            'p' | 'P' => self.property_name()?,
            _ => {
                self.at -= 2;
                return Err(self.fail(&format!("'\\{c}' is not an escape of XPath's regular expressions")));
            }
        };
        let key = (c, name);
        if let Some(set) = self.escapes.get(&key) {
            return Ok(set.clone());
        }
        let set = match c {
            's' => charset::space_chars(),
            'S' => charset::space_chars().complement(),
            'i' => charset::name_start_chars(),
            'I' => charset::name_start_chars().complement(),
            'c' => charset::name_chars(),
            'C' => charset::name_chars().complement(),
            'd' => charset::digit_chars(),
            'D' => charset::digit_chars().complement(),
            'w' => charset::word_chars(),
            'W' => charset::word_chars().complement(),
            'p' => self.property(&key.1)?,
            _ => self.property(&key.1)?.complement(),
        };
        self.hold(&set)?;
        self.escapes.insert(key, set.clone());
        Ok(set)
    }

    /// After \p or \P: {name}; the name.
    fn property_name(&mut self) -> R<String> {
        if self.next() != Some('{') {
            return Err(self.fail("\\p and \\P are followed by '{'"));
        }
        let start = self.at;
        while self.peek().is_some_and(|c| c != '}') {
            self.at += 1;
        }
        if self.peek() != Some('}') {
            return Err(self.fail("a '\\p{' is not closed with '}'"));
        }
        let name: String = self.chars[start..self.at].iter().collect();
        self.at += 1;
        Ok(name)
    }

    /// The set a property name names: a category (IsCategory) or Is and a block name (IsBlock).
    fn property(&self, name: &str) -> R<CharSet> {
        let set = match name.strip_prefix("Is") {
            Some(block) if !block.is_empty() && block.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') => charset::block(block),
            Some(_) => None,
            None => charset::category(name),
        };
        set.ok_or_else(|| self.fail(&format!("'{name}' is not a category or a block this processor knows")))
    }

    /// Counts the ranges of a set this expression keeps against MAX_CLASS_RANGES (KXLM0005).
    fn hold(&mut self, set: &CharSet) -> R<()> {
        self.held += set.ranges().len();
        if self.held > MAX_CLASS_RANGES {
            return Err(XPathError::new("KXLM0005", format!("the character classes of a regular expression hold more than the limit of {MAX_CLASS_RANGES} ranges")));
        }
        Ok(())
    }

    /// After '[': a character group, perhaps with a subtraction, and its ']' (XSD 1.1 [75]-[78]).
    fn class_expr(&mut self) -> R<CharSet> {
        self.enter()?;
        let start = self.at - 1;
        let negated = self.peek() == Some('^');
        if negated {
            self.at += 1;
        }
        let mut ranges: Vec<(u32, u32)> = Vec::new();
        let mut escapes = CharSet::empty();
        let mut parts = 0;
        loop {
            match self.peek() {
                None => return Err(self.fail("a '[' is not closed with ']'")),
                Some(']') if parts > 0 => break,
                Some('-') if parts > 0 && self.peek_at(1) == Some('[') => break,
                Some(']') => return Err(self.fail("a character class holds at least one character")),
                Some('[') => return Err(self.fail("'[' is escaped inside a character class (\\[)")),
                Some(_) => {
                    self.group_part(&mut ranges, &mut escapes)?;
                    parts += 1;
                }
            }
        }
        let mut set = self.group_set(ranges, &escapes, negated);
        if self.peek() == Some('-') {
            self.at += 2;
            set = set.subtract(&self.class_expr()?);
        }
        if self.next() != Some(']') {
            return Err(self.fail("a character class ends with ']' (after a subtraction, too)"));
        }
        self.depth -= 1;
        self.keep_class(start, set)
    }

    /// The set of the class written from start to here: the one kept for the same text before, or this one, kept.
    #[inline(never)]
    fn keep_class(&mut self, start: usize, set: CharSet) -> R<CharSet> {
        let text = self.chars[start..self.at].to_vec();
        if let Some(kept) = self.classes.get(&text) {
            return Ok(kept.clone());
        }
        self.hold(&set)?;
        self.classes.insert(text, set.clone());
        Ok(set)
    }

    /// A character group's set: its ranges and single characters (with their case variants under i), its class
    /// escapes, all complemented when it is negative.
    #[inline(never)]
    fn group_set(&self, ranges: Vec<(u32, u32)>, escapes: &CharSet, negated: bool) -> CharSet {
        let mut set = CharSet::from_ranges(ranges);
        if self.flags.case_insensitive {
            set = set.case_closure();
        }
        set = set.union(escapes);
        if negated { set.complement() } else { set }
    }

    /// One part of a character group: a single character, a range or a class escape, with XSD 1.1's rules for a
    /// '-' after a single character ([79]-[82]).
    #[inline(never)]
    fn group_part(&mut self, ranges: &mut Vec<(u32, u32)>, escapes: &mut CharSet) -> R<()> {
        let start = self.at;
        let (first, plain_hyphen) = match self.single()? {
            Single::Char { c, plain } => (c, plain && c == '-'),
            Single::Class(set) => {
                *escapes = escapes.union(&set);
                return Ok(());
            }
        };
        if self.peek() != Some('-') {
            ranges.push(point(first));
            return Ok(());
        }
        match (self.peek_at(1), self.peek_at(2)) {
            // "-[": the subtraction follows.
            (Some('['), _) => ranges.push(point(first)),
            // "-]", and "--[": this hyphen is a character.
            (Some(']'), _) | (Some('-'), Some('[')) => {
                self.at += 1;
                ranges.push(point(first));
                ranges.push(point('-'));
            }
            _ => {
                self.at += 1;
                let last = match self.single()? {
                    Single::Char { c, plain } if !(plain && c == '-') => c,
                    _ => {
                        self.at = start;
                        return Err(self.fail("a range ends with a single character, not an unescaped '-'"));
                    }
                };
                if plain_hyphen || first > last {
                    self.at = start;
                    return Err(self.fail("a range cannot begin with an unescaped '-' or run backwards"));
                }
                ranges.push((first as u32, last as u32));
            }
        }
        Ok(())
    }

    /// A single character inside a class, as written or escaped, or a class escape.
    fn single(&mut self) -> R<Single> {
        match self.next() {
            None => Err(self.fail("a '[' is not closed with ']'")),
            Some('\\') => {
                let Some(c) = self.next() else {
                    return Err(self.fail("the regular expression ends with '\\'"));
                };
                match single_escape(c) {
                    Some(single) => Ok(Single::Char { c: single, plain: false }),
                    None => Ok(Single::Class(self.class_escape(c)?)),
                }
            }
            Some(c @ ('[' | ']')) => {
                self.at -= 1;
                Err(self.fail(&format!("'{c}' is escaped inside a character class (\\{c})")))
            }
            Some(c) => Ok(Single::Char { c, plain: true }),
        }
    }
}
