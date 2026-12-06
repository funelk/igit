//! Retry only transient admission failures without blocking the interaction thread.
use crate::repository::query::QueryError;
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct QueryRetry(Option<Instant>);
impl QueryRetry {
    pub fn reset(&mut self) {
        self.0 = None;
    }

    pub fn defer(&mut self, error: &QueryError) -> bool {
        if *error != QueryError::Busy {
            return false;
        }
        self.0 = Some(Instant::now() + Duration::from_millis(50));
        true
    }

    pub fn ready(&mut self) -> bool {
        if self.0.is_some_and(|at| Instant::now() >= at) {
            self.0 = None;
            return true;
        }
        false
    }
}
