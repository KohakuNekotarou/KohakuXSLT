//! The backtracking matcher: runs a program from one position of a string, trying the ways it can match in the
//! order its branches give them, and stops at the first way that reaches Match. It does not recurse: what it has
//! to come back to - the other way at a branch, the old value of a slot, counter or mark it changed, characters a
//! repetition may give back or take - is a frame on a stack of its own, at most Budget::max_states of them
//! (KXLM0005); every 4,096 steps it asks the budget whether to go on.

use super::Budget;
use super::case::case_variants;
use super::program::{Inst, Matcher, Program};
use crate::core::error::XPathError;

/// A slot or mark that holds no position.
pub const UNSET: usize = usize::MAX;

const STEPS_PER_CHECK: u32 = 4096;

/// The most checks one piece of work makes (each is a look at the clock): enough for a budget that counts work by
/// its checks, few enough to stay cheap.
const CHECKS_PER_WORK: usize = 1024;

enum Frame {
    /// Another way: go on at pc from pos.
    Retry { pc: usize, pos: usize },
    Slot { slot: usize, old: usize },
    Counter { repeat: usize, old: u64 },
    Mark { repeat: usize, old: usize },
    /// The greedy RepeatChars at inst, which ended at end, may give characters back down to min_end.
    GiveBack { inst: usize, min_end: usize, end: usize },
    /// The reluctant RepeatChars at inst, which has taken count characters up to pos, may take one more.
    TakeMore { inst: usize, pos: usize, count: u64 },
}

/// What a search keeps from one position it tries to the next (allocated once a search).
pub struct State {
    pub slots: Vec<usize>,
    counters: Vec<u64>,
    marks: Vec<usize>,
    stack: Vec<Frame>,
    steps: u32,
}

impl State {
    pub fn new(program: &Program) -> Self {
        let repeats = program.repeats.len();
        Self { slots: vec![UNSET; program.slots], counters: vec![0; repeats], marks: vec![UNSET; repeats], stack: Vec::new(), steps: 0 }
    }

    fn step(&mut self, budget: &mut dyn Budget) -> Result<(), XPathError> {
        self.work(1, budget)
    }

    /// Counts work worth steps steps (comparing a back-reference costs its length).
    fn work(&mut self, steps: usize, budget: &mut dyn Budget) -> Result<(), XPathError> {
        let total = (self.steps as usize).saturating_add(steps);
        if total >= STEPS_PER_CHECK as usize {
            self.steps = (total % STEPS_PER_CHECK as usize) as u32;
            for _ in 0..(total / STEPS_PER_CHECK as usize).min(CHECKS_PER_WORK) {
                budget.check()?;
            }
        } else {
            self.steps = total as u32;
        }
        Ok(())
    }

    fn push(&mut self, frame: Frame, max_states: usize) -> Result<(), XPathError> {
        if self.stack.len() >= max_states {
            return Err(XPathError::new("KXLM0005", format!("a regular expression's search came to hold more than the limit of {max_states} states")));
        }
        self.stack.push(frame);
        Ok(())
    }
}

fn char_at(text: &str, pos: usize) -> Option<char> {
    text.get(pos..)?.chars().next()
}

fn test(program: &Program, matcher: Matcher, c: char) -> bool {
    match matcher {
        Matcher::Char(m) => m == c,
        Matcher::Set(i) => program.sets[i].contains(c),
    }
}

/// Where a back-reference to group ends when it begins at pos: None when the text there is not what the group
/// captured (under fold, character by character or a case variant of it); pos when it has captured nothing.
fn back_reference(text: &str, pos: usize, slots: &[usize], group: usize, fold: bool) -> Option<usize> {
    let (start, end) = (slots[2 * group], slots[2 * group + 1]);
    let Some(captured) = text.get(start..end) else {
        return Some(pos);
    };
    let rest = text.get(pos..)?;
    if !fold {
        return rest.starts_with(captured).then(|| pos + captured.len());
    }
    let mut taken = 0;
    let mut chars = rest.chars();
    for a in captured.chars() {
        let b = chars.next()?;
        if a != b && !case_variants(a).contains(&b) {
            return None;
        }
        taken += b.len_utf8();
    }
    Some(pos + taken)
}

/// Runs program from position start of text: true when it reaches Match, the slots then holding the groups.
pub fn run(program: &Program, text: &str, start: usize, budget: &mut dyn Budget, s: &mut State) -> Result<bool, XPathError> {
    s.slots.fill(UNSET);
    s.stack.clear();
    let max_states = budget.max_states();
    let (mut pc, mut pos) = (0, start);
    loop {
        s.step(budget)?;
        let went_on = match program.insts[pc] {
            Inst::Char(c) => match char_at(text, pos) {
                Some(x) if x == c => {
                    pos += x.len_utf8();
                    true
                }
                _ => false,
            },
            Inst::Set(i) => match char_at(text, pos) {
                Some(x) if program.sets[i].contains(x) => {
                    pos += x.len_utf8();
                    true
                }
                _ => false,
            },
            Inst::TextStart => pos == 0,
            Inst::TextEnd => pos == text.len(),
            Inst::LineStart => pos == 0 || (pos < text.len() && text.as_bytes()[pos - 1] == b'\n'),
            Inst::LineEnd => (pos < text.len() && text.as_bytes()[pos] == b'\n') || (pos == text.len() && !text.ends_with('\n')),
            Inst::BackRef { group, fold } => {
                let (start, end) = (s.slots[2 * group], s.slots[2 * group + 1]);
                if start != UNSET && end != UNSET {
                    s.work(end.saturating_sub(start), budget)?;
                }
                match back_reference(text, pos, &s.slots, group, fold) {
                    Some(end) => {
                        pos = end;
                        true
                    }
                    None => false,
                }
            }
            Inst::Save(slot) => {
                s.push(Frame::Slot { slot, old: s.slots[slot] }, max_states)?;
                s.slots[slot] = pos;
                true
            }
            Inst::Split { first, second } => {
                s.push(Frame::Retry { pc: second, pos }, max_states)?;
                pc = first;
                continue;
            }
            Inst::Jump(target) => {
                pc = target;
                continue;
            }
            Inst::RepeatStart(repeat) => {
                s.push(Frame::Counter { repeat, old: s.counters[repeat] }, max_states)?;
                s.counters[repeat] = 0;
                true
            }
            Inst::RepeatTest { repeat, body, exit } => {
                let (r, count) = (program.repeats[repeat], s.counters[repeat]);
                pc = if count < r.min {
                    body
                } else if count >= r.max {
                    exit
                } else if r.greedy {
                    s.push(Frame::Retry { pc: exit, pos }, max_states)?;
                    body
                } else {
                    s.push(Frame::Retry { pc: body, pos }, max_states)?;
                    exit
                };
                continue;
            }
            Inst::RepeatMark(repeat) => {
                s.push(Frame::Mark { repeat, old: s.marks[repeat] }, max_states)?;
                s.marks[repeat] = pos;
                true
            }
            Inst::RepeatEnd { repeat, test } => {
                let (r, count) = (program.repeats[repeat], s.counters[repeat]);
                // An iteration that matched nothing: before min, the rest of the iterations min asks for would match
                // nothing too, so min is reached; past it, the iteration fails (and so the repetition stops).
                let next = if pos != s.marks[repeat] {
                    Some(count.saturating_add(1))
                } else if count < r.min {
                    Some(r.min)
                } else {
                    None
                };
                match next {
                    Some(next) => {
                        s.push(Frame::Counter { repeat, old: count }, max_states)?;
                        s.counters[repeat] = next;
                        pc = test;
                        continue;
                    }
                    None => false,
                }
            }
            Inst::RepeatChars { matcher, min, max, greedy } => match repeat_chars(program, text, pc, pos, s, budget, (matcher, min, max, greedy))? {
                Some((end, frame)) => {
                    if let Some(frame) = frame {
                        s.push(frame, max_states)?;
                    }
                    pos = end;
                    true
                }
                None => false,
            },
            Inst::Match => return Ok(true),
        };
        if went_on {
            pc += 1;
            continue;
        }
        match backtrack(program, text, s) {
            Some((next_pc, next_pos)) => (pc, pos) = (next_pc, next_pos),
            None => return Ok(false),
        }
    }
}

/// The RepeatChars at inst from pos: where it ends, and the frame that lets it give back or take more characters;
/// None when fewer than min characters pass the test.
fn repeat_chars(
    program: &Program,
    text: &str,
    inst: usize,
    pos: usize,
    s: &mut State,
    budget: &mut dyn Budget,
    (matcher, min, max, greedy): (Matcher, u64, u64, bool),
) -> Result<Option<(usize, Option<Frame>)>, XPathError> {
    let limit = if greedy { max } else { min };
    let (mut end, mut count) = (pos, 0u64);
    let mut min_end = if min == 0 { pos } else { UNSET };
    while count < limit {
        let Some(c) = char_at(text, end).filter(|&c| test(program, matcher, c)) else {
            break;
        };
        end += c.len_utf8();
        count += 1;
        if count == min {
            min_end = end;
        }
        s.step(budget)?;
    }
    if count < min {
        return Ok(None);
    }
    let frame = if greedy {
        (end > min_end).then_some(Frame::GiveBack { inst, min_end, end })
    } else {
        (count < max).then_some(Frame::TakeMore { inst, pos: end, count })
    };
    Ok(Some((end, frame)))
}

/// Pops frames, putting back what they record, to the next way to try: Some((pc, pos)), or None when no way is
/// left.
fn backtrack(program: &Program, text: &str, s: &mut State) -> Option<(usize, usize)> {
    while let Some(frame) = s.stack.pop() {
        match frame {
            Frame::Retry { pc, pos } => return Some((pc, pos)),
            Frame::Slot { slot, old } => s.slots[slot] = old,
            Frame::Counter { repeat, old } => s.counters[repeat] = old,
            Frame::Mark { repeat, old } => s.marks[repeat] = old,
            Frame::GiveBack { inst, min_end, end } => {
                let previous = end - text[..end].chars().next_back().map_or(0, char::len_utf8);
                if previous > min_end {
                    s.stack.push(Frame::GiveBack { inst, min_end, end: previous });
                }
                return Some((inst + 1, previous));
            }
            Frame::TakeMore { inst, pos, count } => {
                let Inst::RepeatChars { matcher, max, .. } = program.insts[inst] else {
                    continue;
                };
                if let Some(c) = char_at(text, pos).filter(|&c| test(program, matcher, c)) {
                    let next = pos + c.len_utf8();
                    if count + 1 < max {
                        s.stack.push(Frame::TakeMore { inst, pos: next, count: count + 1 });
                    }
                    return Some((inst + 1, next));
                }
            }
        }
    }
    None
}
