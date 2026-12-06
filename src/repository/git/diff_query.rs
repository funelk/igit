use super::{process::run, status_query::git};
use crate::{
    repository::diff::patch,
    repository::{
        diff::{DiffType, SourceDiff},
        status::FileKey,
    },
};
use std::{
    path::Path,
    sync::{Arc, atomic::AtomicBool},
};
const PATCH_LIMIT: usize = 2 * 1024 * 1024;
pub(crate) fn diff(
    dir: &Path,
    key: &FileKey,
    full: bool,
    token: &AtomicBool,
) -> Result<SourceDiff, String> {
    let snapshot = crate::repository::diff::preview::PreviewSnapshot::capture(
        dir,
        &key.path,
        32 * 1024 * 1024,
    )?;
    let mut cmd = git(dir);
    cmd.args([
        "diff",
        "--no-color",
        "--no-ext-diff",
        "--no-textconv",
        "--no-renames",
        "--full-index",
        "--src-prefix=a/",
        "--dst-prefix=b/",
    ]);
    cmd.arg(if full {
        "--unified=20000"
    } else {
        "--unified=3"
    });
    if key.is_staged() {
        cmd.arg("--cached");
    }
    cmd.arg("--").arg(&key.path);
    let bytes = run(cmd, token, PATCH_LIMIT)?;
    let text = String::from_utf8(bytes).map_err(|_| "Non-UTF-8 diff; use an external viewer")?;
    if text.lines().count() > 20_000 {
        return Err("SourceDiff exceeds 20,000 lines; use an external viewer".into());
    }
    // iGit's patch parser expects textual paths. Do not risk a lossy mutation target.
    if key.path.to_str().is_none() {
        return Err("Non-UTF-8 path: file staging is available; inline diff is unavailable".into());
    }
    let file_diffs = patch::Parser::new(&text)
        .parse_diff()
        .map_err(|e| e.to_string())?;
    let current = crate::repository::diff::preview::PreviewSnapshot::capture(
        dir,
        &key.path,
        32 * 1024 * 1024,
    )?;
    if snapshot != current {
        return Err("Source changed while loading preview; refresh".into());
    }
    let result = SourceDiff {
        snapshot: Some(Arc::new(snapshot)),
        canonical: None,
        text,
        file_diffs,
        diff_type: if key.is_staged() {
            DiffType::IndexToTree
        } else {
            DiffType::WorkdirToIndex
        },
        commit: None,
    };
    if full {
        let mut canonical = diff(dir, key, false, token)?;
        if result.snapshot != canonical.snapshot {
            return Err("Source changed while loading full context; refresh".into());
        }
        canonical.snapshot = result.snapshot.clone();
        result.with_full_context(canonical)
    } else {
        Ok(result)
    }
}
