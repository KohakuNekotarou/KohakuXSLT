//! A regular expression's tree compiled into the program the backtracking matcher runs (backtrack.rs): tests of
//! the character at the position, the anchors, branches that are tried in order, the group positions saved, and
//! the repetitions.

use super::charset::CharSet;
use super::syntax::{Flags, Node, UNBOUNDED};

/// What a repetition of one character tests.
#[derive(Clone, Copy, Debug)]
pub enum Matcher {
    Char(char),
    Set(usize),
}

#[derive(Clone, Debug)]
pub enum Inst {
    /// The character at the position is this one.
    Char(char),
    /// The character at the position is in the program's set.
    Set(usize),
    /// ^ and $ without m: the start and the end of the string.
    TextStart,
    TextEnd,
    /// ^ and $ under m (F&O 3.1 section 5.6.2): the start, or after a newline that is not the last character; before
    /// a newline, or the end of a string that does not end with one.
    LineStart,
    LineEnd,
    /// The text the group captured, again (nothing when it has captured nothing); fold: case variants match.
    BackRef { group: usize, fold: bool },
    /// The position goes into the slot (2g and 2g + 1: where group g starts and ends).
    Save(usize),
    /// Go on at first; should that fail, at second.
    Split { first: usize, second: usize },
    Jump(usize),
    /// A counted repetition begins: no iterations yet.
    RepeatStart(usize),
    /// Whether the repetition's next iteration is tried: before min, it must be; at max, it cannot be; between,
    /// it is tried first (greedy) or last.
    RepeatTest { repeat: usize, body: usize, exit: usize },
    /// An iteration begins here (what RepeatEnd compares the position with).
    RepeatMark(usize),
    /// An iteration ends: it is counted, or fails when it matched nothing past min.
    RepeatEnd { repeat: usize, test: usize },
    /// One character's test, min to max times, as many as can be (greedy) or as few; the characters given back or
    /// taken one at a time on backtracking.
    RepeatChars { matcher: Matcher, min: u64, max: u64, greedy: bool },
    Match,
}

#[derive(Clone, Copy, Debug)]
pub struct Repeat {
    pub min: u64,
    pub max: u64,
    pub greedy: bool,
}

#[derive(Clone, Debug)]
pub struct Program {
    pub insts: Vec<Inst>,
    pub sets: Vec<CharSet>,
    pub repeats: Vec<Repeat>,
    /// Two for each group, the whole match's (group 0) first.
    pub slots: usize,
}

/// The program for a tree with groups capturing groups. Compiling recurses once a level of the tree, which reading
/// limited to syntax::MAX_NESTING levels of groups and classes.
pub fn compile(root: &Node, groups: usize, flags: &Flags) -> Program {
    let mut c = Compiler { program: Program { insts: Vec::new(), sets: Vec::new(), repeats: Vec::new(), slots: 2 * (groups + 1) }, flags: *flags };
    c.emit(Inst::Save(0));
    c.node(root);
    c.emit(Inst::Save(1));
    c.emit(Inst::Match);
    c.program
}

/// The fewest characters node can match (saturating).
fn min_length(node: &Node) -> u64 {
    match node {
        Node::Empty | Node::Start | Node::End | Node::BackRef(_) => 0,
        Node::Char(_) | Node::Set(_) => 1,
        Node::Group { body, .. } => min_length(body),
        Node::Concat(items) => items.iter().fold(0u64, |n, item| n.saturating_add(min_length(item))),
        Node::Alt(branches) => branches.iter().map(min_length).min().unwrap_or(0),
        Node::Repeat { body, min, .. } => min.saturating_mul(min_length(body)),
    }
}

struct Compiler {
    program: Program,
    flags: Flags,
}

impl Compiler {
    fn here(&self) -> usize {
        self.program.insts.len()
    }

    fn emit(&mut self, inst: Inst) -> usize {
        self.program.insts.push(inst);
        self.program.insts.len() - 1
    }

    fn set(&mut self, set: &CharSet) -> usize {
        self.program.sets.push(set.clone());
        self.program.sets.len() - 1
    }

    fn node(&mut self, node: &Node) {
        match node {
            Node::Empty => {}
            Node::Char(c) => {
                self.emit(Inst::Char(*c));
            }
            Node::Set(set) => {
                let i = self.set(set);
                self.emit(Inst::Set(i));
            }
            Node::Start => {
                self.emit(if self.flags.multi_line { Inst::LineStart } else { Inst::TextStart });
            }
            Node::End => {
                self.emit(if self.flags.multi_line { Inst::LineEnd } else { Inst::TextEnd });
            }
            Node::BackRef(group) => {
                self.emit(Inst::BackRef { group: *group, fold: self.flags.case_insensitive });
            }
            Node::Group { capture: Some(g), body } => {
                self.emit(Inst::Save(2 * g));
                self.node(body);
                self.emit(Inst::Save(2 * g + 1));
            }
            Node::Group { capture: None, body } => self.node(body),
            Node::Concat(items) => items.iter().for_each(|item| self.node(item)),
            Node::Alt(branches) => self.alternatives(branches),
            Node::Repeat { body, min, max, greedy } => self.repeat(body, *min, *max, *greedy),
        }
    }

    /// Each branch but the last behind a Split that tries it first; all of them jumping past the last.
    fn alternatives(&mut self, branches: &[Node]) {
        let mut jumps = Vec::with_capacity(branches.len());
        for (i, branch) in branches.iter().enumerate() {
            if i + 1 == branches.len() {
                self.node(branch);
                break;
            }
            let split = self.emit(Inst::Jump(0));
            self.node(branch);
            jumps.push(self.emit(Inst::Jump(0)));
            let next = self.here();
            self.program.insts[split] = Inst::Split { first: split + 1, second: next };
        }
        let end = self.here();
        for jump in jumps {
            self.program.insts[jump] = Inst::Jump(end);
        }
    }

    /// A Split that goes on at body first when greedy, at exit first when not.
    fn choice(greedy: bool, body: usize, exit: usize) -> Inst {
        if greedy { Inst::Split { first: body, second: exit } } else { Inst::Split { first: exit, second: body } }
    }

    fn repeat(&mut self, body: &Node, min: u64, max: u64, greedy: bool) {
        if max == 0 {
            return;
        }
        let mut single = body;
        while let Node::Group { capture: None, body } = single {
            single = body;
        }
        let matcher = match single {
            Node::Char(c) => Some(Matcher::Char(*c)),
            Node::Set(set) => Some(Matcher::Set(self.set(set))),
            _ => None,
        };
        if let Some(matcher) = matcher {
            self.emit(Inst::RepeatChars { matcher, min, max, greedy });
            return;
        }
        let empty_body = min_length(body) == 0;
        match (min, max) {
            (0, 1) => {
                // body? : no loop, so no empty iteration to stop.
                let split = self.emit(Inst::Jump(0));
                self.node(body);
                let exit = self.here();
                self.program.insts[split] = Self::choice(greedy, split + 1, exit);
            }
            (0, UNBOUNDED) if !empty_body => {
                let test = self.emit(Inst::Jump(0));
                self.node(body);
                self.emit(Inst::Jump(test));
                let exit = self.here();
                self.program.insts[test] = Self::choice(greedy, test + 1, exit);
            }
            (1, UNBOUNDED) if !empty_body => {
                let start = self.here();
                self.node(body);
                let test = self.emit(Inst::Jump(0));
                self.program.insts[test] = Self::choice(greedy, start, test + 1);
            }
            _ => {
                let repeat = self.program.repeats.len();
                self.program.repeats.push(Repeat { min, max, greedy });
                self.emit(Inst::RepeatStart(repeat));
                let test = self.emit(Inst::RepeatTest { repeat, body: 0, exit: 0 });
                self.emit(Inst::RepeatMark(repeat));
                self.node(body);
                self.emit(Inst::RepeatEnd { repeat, test });
                let exit = self.here();
                self.program.insts[test] = Inst::RepeatTest { repeat, body: test + 1, exit };
            }
        }
    }
}
