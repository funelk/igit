//! Cached identity survives page switches; repository reads stay off the render path.
use crate::repository::{
    RepositoryActivity,
    query::{QueryEvent, QueryHandle},
    summary::{RepositorySummary, SummaryService},
};
use std::time::{Duration, Instant};

pub(crate) struct RepositoryInfo {
    pub value: Option<RepositorySummary>,
    pub error: Option<String>,
    service: SummaryService,
    activity: RepositoryActivity,
    query: Option<QueryHandle<RepositorySummary>>,
    next_refresh: Instant,
    enabled: bool,
}
impl RepositoryInfo {
    pub fn new(service: SummaryService, activity: RepositoryActivity, enabled: bool) -> Self {
        let mut this = Self {
            service,
            activity,
            value: None,
            error: None,
            query: None,
            next_refresh: Instant::now(),
            enabled,
        };
        if enabled {
            this.refresh();
        }
        this
    }

    pub fn cancel(&mut self) {
        self.enabled = false;
        self.query = None;
    }

    pub fn refresh(&mut self) {
        if !self.enabled {
            return;
        }
        self.query = None;
        self.error = None;
        match self.service.query(self.value.clone()) {
            Ok(query) => self.query = Some(query),
            Err(error) => self.error = Some(error.to_string()),
        }
        self.next_refresh = Instant::now() + Duration::from_secs(5);
    }

    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        if let Some(query) = &mut self.query {
            // At most identity + divergence + terminal event per tick.
            for _ in 0..3 {
                match query.try_next() {
                    Ok(Some(QueryEvent::Batch(value))) => {
                        self.value = Some(value);
                        self.error = None;
                        changed = true;
                    }
                    Ok(Some(QueryEvent::Finished)) => {
                        self.query = None;
                        break;
                    }
                    Ok(None) => break,
                    Err(error) => {
                        self.error = Some(error.to_string());
                        self.query = None;
                        changed = true;
                        break;
                    }
                }
            }
        }
        if self.enabled
            && self.query.is_none()
            && !self.activity.is_closed()
            && Instant::now() >= self.next_refresh
            && !self.activity.is_busy()
        {
            self.refresh();
        }
        changed
    }

    pub fn lines(&self) -> Vec<String> {
        let Some(value) = &self.value else {
            return vec![
                "Branch: loading…".into(),
                "Upstream: loading…".into(),
                format!("Sync: {}", self.error.as_deref().unwrap_or("loading…")),
            ];
        };
        let sync = self.error.clone().unwrap_or_else(|| {
            value.ahead_behind.map_or_else(
                || {
                    if value.upstream.is_some() {
                        if value.upstream_head.is_none() {
                            "upstream unavailable".into()
                        } else {
                            "pending".into()
                        }
                    } else {
                        "no upstream".into()
                    }
                },
                |(a, b)| format!("↑{a} ↓{b}"),
            )
        });
        vec![
            format!("Branch: {}", value.label()),
            format!("Upstream: {}", value.upstream.as_deref().unwrap_or("none")),
            format!("Sync: {sync}"),
        ]
    }
}
