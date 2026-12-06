//! Running: an evaluation on a thread of its own, which the host waits for a little at a time (a panel's timer, a
//! progress bar) and may cancel; dropping it stops the evaluation and waits for its thread to end.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread::JoinHandle;
use std::time::Duration;

use super::run::{EVALUATION_STACK, Hit, Query, QueryError, RunOptions, run_here};
use super::tree::HostTree;

type Outcome = Result<Vec<Hit>, QueryError>;

/// An evaluation under way, or ended.
pub struct Running {
    cancel: Arc<AtomicBool>,
    /// Where the evaluation's thread sends its outcome; None once it has (or when no thread started).
    receiver: Option<Receiver<Outcome>>,
    thread: Option<JoinHandle<()>>,
    outcome: Option<Outcome>,
}

impl Query {
    /// Starts the evaluation of the expression over tree on a thread of its own with EVALUATION_STACK, which holds
    /// its own references to the expression and the tree: the host may drop its own at once.
    pub fn start(&self, tree: &HostTree, options: &RunOptions) -> Running {
        let cancel = Arc::new(AtomicBool::new(false));
        let (sender, receiver) = mpsc::channel();
        let (query, tree, options, flag) = (self.clone(), tree.clone(), options.clone(), cancel.clone());
        let spawned = std::thread::Builder::new().stack_size(EVALUATION_STACK).spawn(move || {
            let outcome = catch_unwind(AssertUnwindSafe(|| run_here(&query, &tree, &options, flag)))
                .unwrap_or_else(|_| Err(QueryError::new("KXIE0001", "the evaluation panicked")));
            // The host may have stopped waiting: then nobody needs the outcome.
            let _ = sender.send(outcome);
        });
        match spawned {
            Ok(thread) => Running { cancel, receiver: Some(receiver), thread: Some(thread), outcome: None },
            Err(e) => Running {
                cancel,
                receiver: None,
                thread: None,
                outcome: Some(Err(QueryError::new("KXIE0002", format!("no thread could be started for the evaluation: {e}")))),
            },
        }
    }

    /// The outcome of the expression over tree, the calling thread waiting for it to end.
    pub fn evaluate(&self, tree: &HostTree, options: &RunOptions) -> Outcome {
        let mut running = self.start(tree, options);
        loop {
            if let Some(outcome) = running.wait(Duration::from_secs(3600)) {
                return outcome;
            }
        }
    }
}

impl Running {
    /// The outcome, waiting at most timeout for it (Duration::ZERO: only a look); None while the evaluation runs on.
    /// Once it has ended, the same outcome every time.
    pub fn wait(&mut self, timeout: Duration) -> Option<Outcome> {
        if self.outcome.is_none() {
            let received = self.receiver.as_ref()?.recv_timeout(timeout);
            let outcome = match received {
                Ok(outcome) => outcome,
                Err(RecvTimeoutError::Timeout) => return None,
                Err(RecvTimeoutError::Disconnected) => Err(QueryError::new("KXIE0001", "the evaluation ended without an outcome")),
            };
            self.outcome = Some(outcome);
            self.receiver = None;
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
        self.outcome.clone()
    }

    /// Asks the evaluation to stop: it ends with KXLM0002 soon after (nothing changes once it has ended).
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.cancel();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
