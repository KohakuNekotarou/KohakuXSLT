//! The allocator of a program that runs Kohaku XSLT: the system's, with a count for each thread of the bytes it
//! holds - what it has allocated less what it has freed. The limit on a job's bytes is measured against that count
//! (kx::xpath::Limits::held), so that everything the job holds is counted, whatever part of the processor made it
//! and whether or not the processor counted it as made.
//!
//! A program that links this crate has it as its allocator: naming `held` is enough.
//!
//! A count is the thread's own. Memory one thread allocates and another frees leaves the first thread's count up and
//! takes the second's down, below zero when it must: a count means something as the difference between two readings
//! by one thread, not by itself.
//!
//! The unsafe code is the allocator's own contract: each request goes to the system's allocator as it came.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

thread_local! {
    /// The bytes this thread has allocated less the bytes it has freed. A cell with nothing to drop, set when the
    /// thread is made: reading it allocates nothing.
    static HELD: Cell<i64> = const { Cell::new(0) };
    /// The most HELD has been since the thread began, or since it last called start_most.
    static MOST: Cell<i64> = const { Cell::new(0) };
}

fn bytes(size: usize) -> i64 {
    i64::try_from(size).unwrap_or(i64::MAX)
}

/// Counts bytes more (or, below zero, fewer) held by the calling thread. A thread that is ending may have no cells
/// any more: what it frees then is not counted.
fn count(more: i64) {
    let _ = HELD.try_with(|held| {
        let now = held.get().wrapping_add(more);
        held.set(now);
        if more > 0 {
            let _ = MOST.try_with(|most| most.set(most.get().max(now)));
        }
    });
}

/// The bytes the calling thread holds: what it has allocated less what it has freed, since it began.
pub fn held() -> i64 {
    HELD.try_with(Cell::get).unwrap_or(0)
}

/// The most the calling thread has held at once since it began, or since it last called start_most.
pub fn most() -> i64 {
    MOST.try_with(Cell::get).unwrap_or(0)
}

/// Starts `most` again from what the calling thread holds now.
pub fn start_most() {
    let now = held();
    let _ = MOST.try_with(|most| most.set(now));
}

struct Counting;

#[global_allocator]
static ALLOCATOR: Counting = Counting;

// SAFETY: every request goes to the system's allocator unchanged, and its answer comes back unchanged. Counting
// touches two cells of the thread, which allocates nothing and cannot unwind.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller's contract is the system allocator's.
        let block = unsafe { System.alloc(layout) };
        if !block.is_null() {
            count(bytes(layout.size()));
        }
        block
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller's contract is the system allocator's.
        let block = unsafe { System.alloc_zeroed(layout) };
        if !block.is_null() {
            count(bytes(layout.size()));
        }
        block
    }

    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        // SAFETY: the caller's contract is the system allocator's.
        unsafe { System.dealloc(block, layout) };
        count(-bytes(layout.size()));
    }

    unsafe fn realloc(&self, block: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        // SAFETY: the caller's contract is the system allocator's.
        let moved = unsafe { System.realloc(block, layout, new_size) };
        if !moved.is_null() {
            count(bytes(new_size) - bytes(layout.size()));
        }
        moved
    }
}

#[cfg(test)]
mod tests {
    use super::{held, most, start_most};

    const MB: i64 = 1 << 20;

    #[test]
    fn a_thread_counts_what_it_holds() {
        let before = held();
        let mut block = vec![0u8; 1 << 20];
        assert_eq!(held() - before, MB);
        // Grown where it is, or moved: the count follows its size.
        block.reserve_exact(2 << 20);
        assert_eq!(held() - before, 3 * MB);
        block.shrink_to(1 << 20);
        assert_eq!(held() - before, MB);
        let zeroed = vec![0u64; 1 << 17];
        assert_eq!(held() - before, 2 * MB);
        drop((block, zeroed));
        assert_eq!(held(), before);
    }

    #[test]
    fn the_most_it_held_is_remembered() {
        start_most();
        let before = held();
        assert_eq!(most(), before);
        drop(vec![0u8; 1 << 20]);
        drop(vec![0u8; 1 << 18]);
        assert_eq!((held(), most()), (before, before + MB));
        start_most();
        assert_eq!(most(), before);
    }

    #[test]
    fn each_thread_has_its_own_count() {
        let (there, block) = std::thread::spawn(|| {
            let before = held();
            let block = vec![0u8; 1 << 20];
            (held() - before, block)
        })
        .join()
        .expect("the thread ends");
        assert_eq!(there, MB);
        // Allocated there and freed here: this thread's count goes down by what it never went up by.
        let before = held();
        drop(block);
        assert_eq!(held() - before, -MB);
    }
}
