//! Incremental reference candidates; no eager peel/sort on the interaction thread.
use super::{PickerData, PickerItem};
use crate::repository::{
    RefsService,
    query::QueryEvent,
    refs::{HeadRelation, RefGroup, Reference, RefsQuery},
};
use crate::view_model::query_retry::QueryRetry;

pub(super) struct ReferenceSource {
    service: RefsService,
    branches_only: bool,
    exclude_current: bool,
    query: Option<RefsQuery>,
    started: bool,
    retry: QueryRetry,
    pub loading: bool,
    pub error: Option<String>,
}
impl ReferenceSource {
    pub fn new(service: RefsService, branches_only: bool, exclude_current: bool) -> Self {
        Self {
            service,
            branches_only,
            exclude_current,
            query: None,
            started: false,
            retry: Default::default(),
            loading: true,
            error: None,
        }
    }

    pub fn poll(&mut self) -> (bool, Vec<PickerItem>) {
        let starting = !self.started || self.retry.ready();
        if starting {
            self.started = true;
            match self.service.query_picker(self.branches_only) {
                Ok(query) => self.query = Some(query),
                Err(error) if self.retry.defer(&error) => (),
                Err(error) => {
                    self.error = Some(error.to_string());
                    self.loading = false;
                }
            }
        }
        let mut changed = starting;
        let mut items = Vec::new();
        for _ in 0..4 {
            let Some(query) = &mut self.query else {
                break;
            };
            match query.try_next() {
                Ok(Some(QueryEvent::Batch(batch))) => {
                    changed = true;
                    items.extend(
                        batch
                            .rows
                            .into_iter()
                            .filter(|row| {
                                !(self.exclude_current
                                    && matches!(row.head_relation, HeadRelation::Current))
                            })
                            .map(|row| item(&row.kind)),
                    );
                    if batch.more {
                        let group =
                            [RefGroup::Branches, RefGroup::Remotes, RefGroup::Tags][batch.group];
                        if let Err(error) = query.request_more(group) {
                            self.error = Some(error.to_string());
                            self.loading = false;
                            self.query = None;
                            break;
                        }
                    }
                }
                Ok(Some(QueryEvent::Finished)) => {
                    self.loading = false;
                    self.query = None;
                    changed = true;
                    break;
                }
                Err(error) => {
                    self.error = Some(error.to_string());
                    self.loading = false;
                    self.query = None;
                    changed = true;
                    break;
                }
                Ok(None) => break,
            }
        }
        (changed, items)
    }
}

fn item(reference: &Reference) -> PickerItem {
    let (display, value) = match reference {
        Reference::Tag(name) => (format!("tag: {name}"), reference.to_full_refname()),
        _ => (
            reference.shorthand().to_owned(),
            reference.shorthand().to_owned(),
        ),
    };
    PickerItem::new(display, PickerData::Item(value))
}
