//! Running work on a thread of a chosen stack size: an expression nested as deeply as the limits allow needs a
//! known amount of stack, wherever the caller's own thread stands.

/// The value of work, run on a new thread whose stack is stack_bytes (the calling thread waits for it); the error
/// when the thread could not start or the work panicked. Running out of that stack ends the process, as it would
/// on any thread.
pub fn run_with_stack<T: Send>(stack_bytes: usize, work: impl FnOnce() -> T + Send) -> Result<T, String> {
    std::thread::scope(|scope| {
        let handle = std::thread::Builder::new()
            .stack_size(stack_bytes)
            .spawn_scoped(scope, work)
            .map_err(|e| format!("no thread could be started: {e}"))?;
        handle.join().map_err(|_| "the work panicked".to_owned())
    })
}
