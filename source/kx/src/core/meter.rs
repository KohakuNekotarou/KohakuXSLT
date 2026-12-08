//! The count of the bytes an evaluation makes (KXLM0003): a handle on it for what builds or writes without the
//! dynamic context at hand.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use super::error::XPathError;

/// A count of the bytes the calling thread holds - what it has allocated less what it has freed - that the program
/// around keeps (the kx-alloc crate's `held`).
pub type HeldBytes = fn() -> i64;

/// How many times Limits::max_bytes the thread of an evaluation may come to hold over what it held when the scope
/// began, where the program counts what its threads hold (Limits::held). More than once: what is counted as made
/// is counted at what its values take, and the memory that holds them has more to it - the room a growing sequence
/// has not filled yet, the indexes of a tree, what was made on the way to a value and is not let go yet.
pub const HELD_TIMES: u64 = 2;

/// The KXLM0003 error: the thread of an evaluation holds more than HELD_TIMES times its limit of max_bytes.
pub(crate) fn held_limit_error(max_bytes: u64) -> XPathError {
    XPathError::new("KXLM0003", format!("the evaluation holds more than {HELD_TIMES} times the limit of {max_bytes} bytes"))
}

/// The KXLM0003 error: what an evaluation would make passes its limit of max_bytes.
pub(crate) fn bytes_limit_error(max_bytes: u64) -> XPathError {
    XPathError::new("KXLM0003", format!("the evaluation would make more than the limit of {max_bytes} bytes"))
}

/// A handle on an evaluation's count of the bytes it makes: what it counts, the evaluation's dynamic context has
/// counted, and the other way round.
#[derive(Clone, Debug)]
pub struct Meter {
    made: Arc<AtomicU64>,
    max_bytes: u64,
}

impl Meter {
    /// A meter that counts nothing.
    pub fn none() -> Self {
        Self { made: Arc::default(), max_bytes: 0 }
    }

    /// A meter on the count made, under a limit of max_bytes (0: nothing is counted).
    pub(crate) fn new(made: Arc<AtomicU64>, max_bytes: u64) -> Self {
        Self { made, max_bytes }
    }

    /// A meter that starts at this one's count and counts apart from it: for what is made and thrown away before
    /// anything else is kept. It may not pass the limit, and it adds nothing to the count - so what several of
    /// them count at once, one begun inside another, no count of bytes made bounds: the look at what the thread
    /// holds does (Limits::held).
    pub fn apart(&self) -> Self {
        Self { made: Arc::new(AtomicU64::new(self.made.load(Ordering::Relaxed))), max_bytes: self.max_bytes }
    }

    /// Whether anything is counted.
    pub fn counts(&self) -> bool {
        self.max_bytes != 0
    }

    /// Counts bytes made: KXLM0003, counting nothing, when they would pass the limit (0: nothing is counted).
    pub fn charge(&self, bytes: u64) -> Result<(), XPathError> {
        if self.max_bytes == 0 {
            return Ok(());
        }
        let made = self.made.load(Ordering::Relaxed);
        if bytes > self.max_bytes.saturating_sub(made) {
            return Err(bytes_limit_error(self.max_bytes));
        }
        self.made.store(made + bytes, Ordering::Relaxed);
        Ok(())
    }
}
