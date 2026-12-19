//! Job: a piece of work on a thread of its own, which the host waits for a little at a time (a timer, a progress
//! bar) and may cancel; dropping it stops the work and waits for its thread to end.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread::JoinHandle;
use std::time::Duration;

use super::{JobError, TransformOutcome, TransformRequest, XPathOutcome, XPathRequest, XQueryOutcome, XQueryRequest, transform, xpath, xquery};

/// The stack a job's thread has: room for the deepest nesting the limits allow, of templates and functions calling
/// one another and of expressions.
pub const JOB_STACK: usize = 64 << 20;

/// How a job ended.
pub enum Finished {
    Transform(Result<TransformOutcome, JobError>),
    XPath(Result<XPathOutcome, JobError>),
    XQuery(Result<XQueryOutcome, JobError>),
}

/// A piece of work under way, or ended.
pub struct Job {
    cancel: Arc<AtomicBool>,
    /// Where the job's thread sends how it ended; None once it has (or when no thread started).
    receiver: Option<Receiver<Finished>>,
    thread: Option<JoinHandle<()>>,
    outcome: Option<Finished>,
    /// The kind of job's way to end with an error.
    failed: fn(JobError) -> Finished,
}

impl Job {
    /// Starts the transformation on a thread of its own with JOB_STACK; returns at once. The job's own flag takes
    /// the place of the request's Limits::cancel.
    pub fn start_transform(mut request: TransformRequest) -> Job {
        let cancel = Arc::new(AtomicBool::new(false));
        request.limits.cancel = Some(cancel.clone());
        Self::start(cancel, move || Finished::Transform(transform(&request)), |e| Finished::Transform(Err(e)))
    }

    /// Starts the evaluation on a thread of its own with JOB_STACK; returns at once. The job's own flag takes the
    /// place of the request's Limits::cancel.
    pub fn start_xpath(mut request: XPathRequest) -> Job {
        let cancel = Arc::new(AtomicBool::new(false));
        request.limits.cancel = Some(cancel.clone());
        Self::start(cancel, move || Finished::XPath(xpath(&request)), |e| Finished::XPath(Err(e)))
    }

    /// Starts the query on a thread of its own with JOB_STACK; returns at once. The job's own flag takes the place of
    /// the request's Limits::cancel.
    pub fn start_xquery(mut request: XQueryRequest) -> Job {
        let cancel = Arc::new(AtomicBool::new(false));
        request.limits.cancel = Some(cancel.clone());
        Self::start(cancel, move || Finished::XQuery(xquery(&request)), |e| Finished::XQuery(Err(e)))
    }

    /// work on a thread of its own; failed makes an error how the job ended. A panic is KXIE0001, a thread that
    /// could not start KXIE0002.
    fn start(cancel: Arc<AtomicBool>, work: impl FnOnce() -> Finished + Send + 'static, failed: fn(JobError) -> Finished) -> Job {
        let (sender, receiver) = mpsc::channel();
        let spawned = std::thread::Builder::new().stack_size(JOB_STACK).spawn(move || {
            let outcome = catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(|_| failed(internal("KXIE0001", "the job panicked")));
            // The host may have stopped waiting: then nobody needs the outcome.
            let _ = sender.send(outcome);
        });
        match spawned {
            Ok(thread) => Job { cancel, receiver: Some(receiver), thread: Some(thread), outcome: None, failed },
            Err(e) => Job { cancel, receiver: None, thread: None, outcome: Some(failed(internal("KXIE0002", &format!("no thread could be started for the job: {e}")))), failed },
        }
    }

    /// How the job ended, waiting at most timeout for it (Duration::ZERO: only a look); None while it runs on. Once
    /// it has ended, the same every time.
    pub fn wait(&mut self, timeout: Duration) -> Option<&Finished> {
        if self.outcome.is_none() {
            let outcome = match self.receiver.as_ref()?.recv_timeout(timeout) {
                Ok(outcome) => outcome,
                Err(RecvTimeoutError::Timeout) => return None,
                Err(RecvTimeoutError::Disconnected) => (self.failed)(internal("KXIE0001", "the job ended without an outcome")),
            };
            self.outcome = Some(outcome);
            self.receiver = None;
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
        self.outcome.as_ref()
    }

    /// How the job ended, once a wait has seen it end; None before.
    pub fn ended(&self) -> Option<&Finished> {
        self.outcome.as_ref()
    }

    /// Asks the job to stop: it ends with KXLM0002 soon after (nothing changes once it has ended).
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

fn internal(code: &str, message: &str) -> JobError {
    JobError { code: code.to_owned(), text: format!("{code}: {message}"), file: String::new(), line: 0, messages: Vec::new() }
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancel();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
