//! The regular expressions of XPath 3.1 (F&O 3.1 section 5.6): XSD's regular expressions with the anchors ^ and $,
//! reluctant quantifiers, captured groups, back-references and the flags s, m, i, x and q. Independent of XPath:
//! XSLT's xsl:analyze-string and XSD's pattern facet use them too.
//!
//! An expression is read into a tree (syntax.rs), compiled into a program (program.rs) and run by a backtracking
//! matcher (backtrack.rs) that tries the ways it can match in the specification's order: from the leftmost
//! position, the first alternative first, a greedy quantifier's most iterations first and a reluctant one's
//! fewest. Its work is counted against a Budget: a search that runs too long (an expression that backtracks
//! exponentially, as (a|aa)*c does) or holds too much stops with an error instead of hanging or failing to
//! allocate.

mod backtrack;
pub mod case;
pub mod charset;
pub mod program;
pub mod syntax;
pub mod unicode_tables;
#[cfg(test)]
mod tests_charset;
#[cfg(test)]
mod tests_match;
#[cfg(test)]
mod tests_syntax;

use crate::core::error::XPathError;
use backtrack::{State, UNSET};
use program::Program;
use syntax::Flags;

/// What a search may spend: the matcher calls check every few thousand steps (an error stops the search), and holds
/// at most max_states frames to come back to (KXLM0005 past them).
pub trait Budget {
    fn check(&mut self) -> Result<(), XPathError>;
    fn max_states(&self) -> usize;
}

/// No limit: for callers that bound their inputs themselves (and tests).
pub struct Unlimited;

impl Budget for Unlimited {
    fn check(&mut self) -> Result<(), XPathError> {
        Ok(())
    }

    fn max_states(&self) -> usize {
        usize::MAX
    }
}

/// A match: where it starts and ends (byte offsets), and where each group's last capture does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Match {
    pub start: usize,
    pub end: usize,
    groups: Vec<Option<(usize, usize)>>,
}

impl Match {
    /// Group n's capture (0: the whole match); None when it captured nothing.
    pub fn group(&self, n: usize) -> Option<(usize, usize)> {
        self.groups.get(n).copied().flatten()
    }
}

/// A compiled regular expression.
pub struct Regex {
    program: Program,
    groups: usize,
    last_descendant: Vec<usize>,
    /// For each group, the group that immediately encloses it in the expression (0: none).
    parents: Vec<usize>,
}

impl Regex {
    /// FORX0001 for flags that are not s, m, i, x and q; FORX0002 for a pattern that is not a regular expression.
    pub fn new(pattern: &str, flags: &str) -> Result<Regex, XPathError> {
        let flags = Flags::parse(flags)?;
        let parsed = syntax::parse(pattern, &flags)?;
        let program = program::compile(&parsed.root, parsed.groups, &flags);
        // Groups are numbered in pre-order: the open ones, innermost last, are the enclosing ones.
        let mut parents = vec![0; parsed.groups + 1];
        let mut open: Vec<usize> = Vec::new();
        for (g, parent) in parents.iter_mut().enumerate().skip(1) {
            while open.last().is_some_and(|&a| parsed.last_descendant[a] < g) {
                open.pop();
            }
            *parent = open.last().copied().unwrap_or(0);
            open.push(g);
        }
        Ok(Regex { program, groups: parsed.groups, last_descendant: parsed.last_descendant, parents })
    }

    /// The capturing groups, numbered 1 to this.
    pub fn group_count(&self) -> usize {
        self.groups
    }

    /// Whether group a encloses group g in the expression (group 0, the whole expression, encloses them all).
    pub fn is_ancestor(&self, a: usize, g: usize) -> bool {
        a < g && self.last_descendant.get(a).is_some_and(|&last| g <= last)
    }

    /// The group that immediately encloses group g in the expression; 0 when none does.
    pub fn parent_group(&self, g: usize) -> usize {
        self.parents.get(g).copied().unwrap_or(0)
    }

    /// The leftmost match at or after from (a byte offset on a character boundary), or None.
    pub fn search(&self, text: &str, from: usize, budget: &mut dyn Budget) -> Result<Option<Match>, XPathError> {
        if !text.is_char_boundary(from) {
            return Ok(None);
        }
        let mut state = State::new(&self.program);
        let mut start = from;
        loop {
            if backtrack::run(&self.program, text, start, budget, &mut state)? {
                let slots = &state.slots;
                let groups: Vec<Option<(usize, usize)>> =
                    (0..=self.groups).map(|g| (slots[2 * g] != UNSET && slots[2 * g + 1] != UNSET).then(|| (slots[2 * g], slots[2 * g + 1]))).collect();
                let (start, end) = groups[0].unwrap_or((start, start));
                return Ok(Some(Match { start, end, groups }));
            }
            match text[start..].chars().next() {
                Some(c) => start += c.len_utf8(),
                None => return Ok(None),
            }
        }
    }

    /// Whether the expression matches the zero-length string (fn:matches("", pattern, flags): FORX0003 for the
    /// functions that would loop on an empty match).
    pub fn matches_empty(&self, budget: &mut dyn Budget) -> Result<bool, XPathError> {
        Ok(self.search("", 0, budget)?.is_some())
    }
}
