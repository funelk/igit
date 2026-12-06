//! Injectable query scheduling with explicit per-executor admission limits.
use super::query::QueryError;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
/// Scheduling port for repository reads and presentation preparation.
/// Implementations must return promptly and execute accepted tasks off the
/// caller's thread. Running inline can deadlock bounded result delivery before
/// its QueryHandle reaches the consumer. On error, the task must not execute.
pub trait QueryExecutor: Send + Sync {
    fn spawn(&self, task: Box<dyn FnOnce() + Send>) -> Result<(), QueryError>;
}
pub struct ThreadExecutor {
    active: Arc<AtomicUsize>,
    limit: usize,
}
impl ThreadExecutor {
    /// At least one task is admitted; zero is normalized to one.
    pub fn new(limit: usize) -> Self {
        Self {
            active: Arc::new(AtomicUsize::new(0)),
            limit: limit.max(1),
        }
    }
}
struct Permit(Arc<AtomicUsize>);
impl Drop for Permit {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}
impl QueryExecutor for ThreadExecutor {
    fn spawn(&self, task: Box<dyn FnOnce() + Send>) -> Result<(), QueryError> {
        self.active
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |active| {
                (active < self.limit).then_some(active + 1)
            })
            .map_err(|_| QueryError::Busy)?;
        let permit = Permit(self.active.clone());
        std::thread::Builder::new()
            .name("igit-query".into())
            .spawn(move || {
                let _permit = permit;
                task();
            })
            .map_err(|error| QueryError::Failed(error.to_string()))?;
        Ok(())
    }
}
impl Default for ThreadExecutor {
    fn default() -> Self {
        Self::new(16)
    }
}
