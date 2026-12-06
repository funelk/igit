#[derive(Debug)]
pub(crate) struct CommitDetails {
    pub hash: String,
    pub details: String,
    pub summary: String,
}

#[derive(Clone, Debug)]
pub struct CommitSummary {
    pub oid: String,
    pub short_id: String,
    pub summary: String,
    pub author: String,
    pub authored_at: git2::Time,
}
