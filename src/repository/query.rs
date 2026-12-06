//! Bounded query ownership. A handle owns its result stream and cancellation;
//! dropping it never joins a worker on the caller's thread.
use super::ReadScope;
use std::{
    fmt,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender, TrySendError},
    },
    time::Duration,
};
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QueryError {
    Closed,
    Cancelled,
    Busy,
    InvalidRequest(String),
    Failed(String),
    LimitExceeded(String),
    TimedOut,
    WorkerStopped,
}
impl fmt::Display for QueryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Closed => f.write_str("Repository context is closed"),
            Self::Cancelled => f.write_str("Query cancelled"),
            Self::Busy => f.write_str("Query queue or worker capacity is full; consume a batch or release a query before retrying"),
            Self::InvalidRequest(s) | Self::Failed(s) | Self::LimitExceeded(s) => f.write_str(s),
            Self::TimedOut => f.write_str("Git query timed out"),
            Self::WorkerStopped => f.write_str("Query worker stopped before completion"),
        }
    }
}
impl std::error::Error for QueryError {}
impl From<String> for QueryError {
    fn from(message: String) -> Self {
        Self::Failed(message)
    }
}
impl From<&str> for QueryError {
    fn from(message: &str) -> Self {
        Self::Failed(message.into())
    }
}
impl From<git2::Error> for QueryError {
    fn from(error: git2::Error) -> Self {
        Self::Failed(error.to_string())
    }
}

#[derive(Debug)]
pub enum QueryEvent<T> {
    Batch(T),
    Finished,
}
/// Single consumer; no global result slot. `Finished` means successful exhaustion,
/// while a terminal error can follow useful partial batches.
pub struct QueryHandle<T, R = ()> {
    receiver: Receiver<Result<QueryEvent<T>, QueryError>>,
    requests: Option<SyncSender<R>>,
    cancel: Arc<AtomicBool>,
    finished: bool,
}
impl<T, R> Drop for QueryHandle<T, R> {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}
impl<T, R> QueryHandle<T, R> {
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn is_finished(&self) -> bool {
        self.finished
    }

    pub fn request(&self, request: R) -> Result<(), QueryError> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err(QueryError::Cancelled);
        }
        if self.finished {
            return Err(QueryError::InvalidRequest(
                "Query has already finished".into(),
            ));
        }
        self.requests
            .as_ref()
            .ok_or_else(|| QueryError::InvalidRequest("This query is not demand-driven".into()))?
            .try_send(request)
            .map_err(|e| match e {
                TrySendError::Full(_) => QueryError::Busy,
                TrySendError::Disconnected(_) => QueryError::WorkerStopped,
            })
    }

    pub fn try_next(&mut self) -> Result<Option<QueryEvent<T>>, QueryError> {
        self.next(Duration::ZERO)
    }

    /// Blocking adapter for headless/worker callers. UI callers use `try_next`.
    pub fn next(&mut self, timeout: Duration) -> Result<Option<QueryEvent<T>>, QueryError> {
        if self.finished {
            return Ok(None);
        }
        if self.cancel.load(Ordering::Relaxed) {
            self.finished = true;
            return Err(QueryError::Cancelled);
        }
        match self.receiver.recv_timeout(timeout) {
            Ok(Ok(event)) => {
                if matches!(event, QueryEvent::Finished) {
                    self.finished = true;
                }
                Ok(Some(event))
            }
            Ok(Err(error)) => {
                self.finished = true;
                Err(error)
            }
            Err(mpsc::RecvTimeoutError::Timeout) => Ok(None),
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                self.finished = true;
                Err(if self.cancel.load(Ordering::Relaxed) {
                    QueryError::Cancelled
                } else {
                    QueryError::WorkerStopped
                })
            }
        }
    }
}
impl<T: Send + 'static, R: Send + 'static> QueryHandle<T, R> {
    pub(crate) fn spawn(
        scope: &ReadScope,
        job: impl FnOnce(QueryEmitter<T>, Receiver<R>) -> Result<(), QueryError> + Send + 'static,
    ) -> Result<Self, QueryError> {
        if scope.is_closed() {
            return Err(QueryError::Closed);
        }
        let cancel = scope.token();
        let (tx, receiver) = mpsc::sync_channel(2);
        let (requests, rx) = mpsc::sync_channel(8);
        let emitter = QueryEmitter {
            tx,
            cancel: cancel.clone(),
            terminal: Arc::new(AtomicBool::new(false)),
        };
        scope.spawn(move || {
            let result = job(emitter.clone(), rx);
            emitter.complete(result);
        })?;
        Ok(Self {
            receiver,
            requests: Some(requests),
            cancel,
            finished: false,
        })
    }
}
impl<T: Send + 'static> QueryHandle<T> {
    pub(crate) fn once(
        scope: &ReadScope,
        job: impl FnOnce(QueryEmitter<T>) -> Result<(), QueryError> + Send + 'static,
    ) -> Result<Self, QueryError> {
        let mut handle = Self::spawn(scope, move |out, _| job(out))?;
        handle.requests = None;
        Ok(handle)
    }
}
pub(crate) struct QueryEmitter<T> {
    tx: SyncSender<Result<QueryEvent<T>, QueryError>>,
    pub cancel: Arc<AtomicBool>,
    terminal: Arc<AtomicBool>,
}
impl<T> Clone for QueryEmitter<T> {
    fn clone(&self) -> Self {
        Self {
            tx: self.tx.clone(),
            cancel: self.cancel.clone(),
            terminal: self.terminal.clone(),
        }
    }
}
impl<T> QueryEmitter<T> {
    fn emit(
        &self,
        mut event: Result<QueryEvent<T>, QueryError>,
        stop: Option<&AtomicBool>,
    ) -> Result<(), QueryError> {
        loop {
            if self.cancel.load(Ordering::Relaxed)
                || stop.is_some_and(|s| s.load(Ordering::Relaxed))
            {
                return Err(QueryError::Cancelled);
            }
            match self.tx.try_send(event) {
                Ok(()) => return Ok(()),
                Err(TrySendError::Full(next)) => {
                    event = next;
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(TrySendError::Disconnected(_)) => return Err(QueryError::Cancelled),
            }
        }
    }

    pub fn batch(&self, batch: T) -> Result<(), QueryError> {
        self.emit(Ok(QueryEvent::Batch(batch)), None)
    }

    pub fn batch_until(&self, batch: T, stop: &AtomicBool) -> Result<(), QueryError> {
        self.emit(Ok(QueryEvent::Batch(batch)), Some(stop))
    }

    fn complete(&self, result: Result<(), QueryError>) {
        if !self.terminal.swap(true, Ordering::Relaxed) {
            let _ = self.emit(result.map(|_| QueryEvent::Finished), None);
        }
    }
}
/// Existing internal stream producers and public query handles share one worker
/// implementation. The adapter does not create a forwarding thread.
pub(crate) trait BatchSink<T> {
    fn publish(&self, batch: Result<T, QueryError>, cancel: &AtomicBool) -> Result<(), QueryError>;
}
impl<T> BatchSink<T> for QueryEmitter<T> {
    fn publish(
        &self,
        batch: Result<T, QueryError>,
        _cancel: &AtomicBool,
    ) -> Result<(), QueryError> {
        match batch {
            Ok(batch) => self.batch(batch),
            Err(error) => {
                self.terminal.store(true, Ordering::Relaxed);
                self.emit(Err(error), None)
            }
        }
    }
}
pub(crate) struct MapSink<F>(pub F);
impl<T, F: Fn(Result<T, QueryError>, &AtomicBool) -> Result<(), QueryError>> BatchSink<T>
    for MapSink<F>
{
    fn publish(&self, batch: Result<T, QueryError>, cancel: &AtomicBool) -> Result<(), QueryError> {
        (self.0)(batch, cancel)
    }
}

#[cfg(test)]
mod tests {
    use super::{Arc, AtomicBool, Duration, Ordering, QueryError, QueryHandle, ReadScope};
    #[test]
    fn context_close_releases_a_producer_blocked_by_backpressure() {
        let scope = ReadScope::new();
        let stopped = Arc::new(AtomicBool::new(false));
        let worker_stopped = stopped.clone();
        let mut query = QueryHandle::once(&scope, move |out| {
            let result = (0..100).try_for_each(|row| out.batch(row));
            worker_stopped.store(true, Ordering::Relaxed);
            result
        })
        .unwrap();
        std::thread::sleep(Duration::from_millis(20));
        scope.close().unwrap();
        assert!(matches!(query.try_next(), Err(QueryError::Cancelled)));
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while !stopped.load(Ordering::Relaxed) {
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}
