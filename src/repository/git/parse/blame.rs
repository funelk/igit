//! Incremental porcelain parser; commit metadata is interned per query.
use crate::repository::{
    blame::{BlameCommit, BlameLine},
    query::QueryError,
};
use std::{collections::HashMap, sync::Arc};
#[derive(Default)]
pub(crate) struct Parser {
    commits: HashMap<String, Arc<BlameCommit>>,
    oid: String,
    author: String,
    time: i64,
    summary: String,
    original: u32,
    final_line: u32,
    count: usize,
}
impl Parser {
    pub(crate) fn finish(&self) -> Result<(), QueryError> {
        if self.oid.is_empty() {
            Ok(())
        } else {
            Err(QueryError::Failed("Incomplete blame record".into()))
        }
    }

    pub(crate) fn line(&mut self, bytes: &[u8]) -> Result<Option<BlameLine>, QueryError> {
        let text = std::str::from_utf8(bytes)
            .map_err(|_| QueryError::Failed("Non-UTF-8 blame output; use external Git".into()))?
            .trim_end_matches('\n');
        if let Some(content) = text.strip_prefix('\t') {
            if self.oid.is_empty() {
                return Err(QueryError::Failed(
                    "Malformed blame record: source without attribution".into(),
                ));
            }
            self.count += 1;
            if self.count > 20_000 {
                return Err(QueryError::LimitExceeded(
                    "Blame limited to 20,000 lines; use external Git for remaining lines".into(),
                ));
            }
            let commit = self
                .commits
                .entry(self.oid.clone())
                .or_insert_with(|| {
                    Arc::new(BlameCommit {
                        oid: self.oid.clone(),
                        author: self.author.clone(),
                        authored_at: self.time,
                        summary: self.summary.clone(),
                    })
                })
                .clone();
            let line = BlameLine {
                commit,
                line: self.final_line,
                original_line: self.original,
                content: format!("{content}\n"),
            };
            self.oid.clear();
            return Ok(Some(line));
        }
        let fields: Vec<_> = text.split_whitespace().collect();
        if fields.len() >= 3
            && fields[0].len() >= 40
            && fields[0].chars().all(|c| c.is_ascii_hexdigit())
        {
            self.oid = fields[0].into();
            self.original = fields[1]
                .parse()
                .map_err(|_| QueryError::Failed("Invalid blame original line".into()))?;
            self.final_line = fields[2]
                .parse()
                .map_err(|_| QueryError::Failed("Invalid blame final line".into()))?;
            self.author.clear();
            self.summary.clear();
            self.time = 0;
        } else if let Some(value) = text.strip_prefix("author ") {
            self.author = value.into();
        } else if let Some(value) = text.strip_prefix("author-time ") {
            self.time = value
                .parse()
                .map_err(|_| QueryError::Failed("Invalid blame author timestamp".into()))?;
        } else if let Some(value) = text.strip_prefix("summary ") {
            self.summary = value.into();
        }
        Ok(None)
    }
}
