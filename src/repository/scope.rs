use std::sync::{
    Arc, Mutex, Weak,
    atomic::{AtomicBool, Ordering},
};
#[derive(Clone)]
pub(crate) struct ReadScope(Arc<Mutex<State>>, Arc<dyn super::executor::QueryExecutor>);
#[derive(Default)]
struct State {
    closed: bool,
    writes: usize,
    reads: Vec<Weak<AtomicBool>>,
}
impl ReadScope {
    #[cfg(test)]
    pub fn new() -> Self {
        Self::with_executor(Arc::new(super::executor::ThreadExecutor::default()))
    }

    pub fn with_executor(executor: Arc<dyn super::executor::QueryExecutor>) -> Self {
        Self(Arc::new(Mutex::new(State::default())), executor)
    }

    pub fn spawn(
        &self,
        job: impl FnOnce() + Send + 'static,
    ) -> Result<(), super::query::QueryError> {
        if self.is_closed() {
            return Err(super::query::QueryError::Closed);
        }
        self.1.spawn(Box::new(job))
    }

    pub fn token(&self) -> Arc<AtomicBool> {
        let mut state = self.0.lock().unwrap();
        let token = Arc::new(AtomicBool::new(state.closed));
        state.reads.retain(|token| token.strong_count() != 0);
        state.reads.push(Arc::downgrade(&token));
        token
    }

    pub fn is_closed(&self) -> bool {
        self.0.lock().unwrap().closed
    }

    pub fn close(&self) -> Result<(), String> {
        let mut state = self.0.lock().unwrap();
        if state.writes != 0 {
            return Err("Git operation in progress; drain it before closing the repository".into());
        }
        state.closed = true;
        for token in state.reads.drain(..).filter_map(|token| token.upgrade()) {
            token.store(true, Ordering::Relaxed);
        }
        Ok(())
    }

    /// Drop cannot wait for writes. Close admission/cancel reads while already
    /// issued write permits remain valid until their worker drains completion.
    pub fn close_on_drop(&self) {
        let mut state = self.0.lock().unwrap();
        state.closed = true;
        for token in state.reads.drain(..).filter_map(|token| token.upgrade()) {
            token.store(true, Ordering::Relaxed);
        }
    }

    pub fn has_write(&self) -> bool {
        self.0.lock().unwrap().writes != 0
    }

    pub fn begin_write(&self) -> Result<WritePermit, String> {
        let mut state = self.0.lock().unwrap();
        if state.closed {
            return Err("Repository context is closed".into());
        }
        if state.writes != 0 {
            return Err("Git operation already running".into());
        }
        state.writes += 1;
        Ok(WritePermit(self.clone()))
    }
}
pub(crate) struct WritePermit(ReadScope);
impl Drop for WritePermit {
    fn drop(&mut self) {
        self.0.0.lock().unwrap().writes -= 1;
    }
}

#[cfg(test)]
mod tests {
    use super::{Ordering, ReadScope};
    #[test]
    fn drop_closes_admission_without_invalidating_an_existing_write() {
        let scope = ReadScope::new();
        let read = scope.token();
        let permit = scope.begin_write().unwrap();
        assert!(scope.close().is_err());
        scope.close_on_drop();
        assert!(read.load(Ordering::Relaxed));
        assert!(scope.begin_write().is_err());
        assert_eq!(scope.0.lock().unwrap().writes, 1);
        drop(permit);
        assert_eq!(scope.0.lock().unwrap().writes, 0);
    }
}
