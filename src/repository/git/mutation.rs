//! Immutable preview identities and off-thread, bounded command execution.
//! A cache generation is never treated as a file-content version.
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Arc,
};

use crate::repository::diff::preview::{FileContent, PreviewSnapshot};
impl PreviewSnapshot {
    pub(crate) fn preview_text(&self) -> Result<String, String> {
        match &self.content {
            FileContent::Missing => Err("File no longer exists; refresh".into()),
            FileContent::Symlink(target) => Ok(format!("Symlink → {}", target.to_string_lossy())),
            FileContent::File { bytes, .. } if bytes.contains(&0) => {
                Err("Binary file; text preview unavailable. Add file remains available".into())
            }
            FileContent::File { bytes, .. } => String::from_utf8(bytes.to_vec()).map_err(|_| {
                "Non-UTF-8 file; text preview unavailable. Add file remains available".into()
            }),
        }
    }

    pub(crate) fn capture(dir: &Path, path: &Path, limit: usize) -> Result<Self, String> {
        let repo = git2::Repository::open(dir).map_err(|e| e.to_string())?;
        let head = match repo.head() {
            Ok(reference) => Some(reference.peel_to_commit().map_err(|e| e.to_string())?.id()),
            Err(e)
                if matches!(
                    e.code(),
                    git2::ErrorCode::UnbornBranch | git2::ErrorCode::NotFound
                ) =>
            {
                None
            }
            Err(e) => return Err(e.to_string()),
        };
        let mut index = repo.index().map_err(|e| e.to_string())?;
        index.read(true).map_err(|e| e.to_string())?;
        let index = (0..=3)
            .filter_map(|stage| {
                index
                    .get_path(path, stage)
                    .map(|entry| (stage as u8, entry.id, entry.mode))
            })
            .collect();
        let file = dir.join(path);
        let content = match fs::symlink_metadata(&file) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => FileContent::Missing,
            Err(e) => return Err(e.to_string()),
            Ok(meta) if meta.file_type().is_symlink() => {
                FileContent::Symlink(fs::read_link(&file).map_err(|e| e.to_string())?)
            }
            Ok(meta) if meta.is_file() => {
                if meta.len() > limit as u64 {
                    return Err("Source exceeds snapshot budget; use an external editor or whole-file operation".into());
                }
                let mut bytes = Vec::new();
                fs::File::open(&file)
                    .map_err(|e| e.to_string())?
                    .take(limit as u64 + 1)
                    .read_to_end(&mut bytes)
                    .map_err(|e| e.to_string())?;
                if bytes.len() > limit {
                    return Err("Source changed beyond snapshot budget; refresh".into());
                }
                #[cfg(unix)]
                let executable = {
                    use std::os::unix::fs::PermissionsExt;
                    meta.permissions().mode() & 0o111 != 0
                };
                #[cfg(not(unix))]
                let executable = false;
                FileContent::File {
                    bytes: bytes.into(),
                    executable,
                }
            }
            Ok(_) => return Err("Inline patches require a regular file or symlink".into()),
        };
        Ok(Self {
            dir: dir.to_owned(),
            path: path.to_owned(),
            head,
            index,
            content,
        })
    }

    pub(crate) fn estimated_bytes(&self) -> usize {
        match &self.content {
            FileContent::File { bytes, .. } => bytes.len(),
            _ => 0,
        }
    }

    pub(crate) fn validate(&self) -> Result<(), String> {
        let current = Self::capture(&self.dir, &self.path, self.estimated_bytes().max(1)).map_err(
            |error| {
                format!("Preview no longer matches ({error}); refresh and review before retrying")
            },
        )?;
        if current != *self {
            return Err(
                "Preview changed in worktree, index, or HEAD; refresh and review before retrying"
                    .into(),
            );
        }
        Ok(())
    }
}

#[derive(Clone)]
pub(crate) enum WriteGuard {
    Checkout {
        dir: PathBuf,
        name: Vec<u8>,
        target: Option<git2::Oid>,
    },
    Snapshot(Arc<PreviewSnapshot>),
    CanonicalPatch {
        dir: PathBuf,
        paths: Vec<PathBuf>,
        staged: bool,
        expected: String,
    },
}
impl WriteGuard {
    pub(crate) fn checkout(repo: &git2::Repository) -> Result<Self, String> {
        let head = repo
            .find_reference("HEAD")
            .map_err(|error| error.to_string())?;
        let target = match head.resolve() {
            Ok(reference) => reference.target(),
            Err(error)
                if matches!(
                    error.code(),
                    git2::ErrorCode::NotFound | git2::ErrorCode::UnbornBranch
                ) =>
            {
                None
            }
            Err(error) => return Err(error.to_string()),
        };
        Ok(Self::Checkout {
            dir: repo.path().to_owned(),
            name: head
                .symbolic_target_bytes()
                .unwrap_or(head.name_bytes())
                .to_vec(),
            target,
        })
    }

    pub(crate) fn for_diff(
        dir: &Path,
        diff: &crate::repository::diff::SourceDiff,
        file_i: usize,
    ) -> Option<Self> {
        if let Some(snapshot) = &diff.snapshot {
            return Some(Self::Snapshot(snapshot.clone()));
        }
        if diff.commit.is_some()
            || matches!(
                diff.diff_type,
                crate::repository::diff::DiffType::TreeToTree
            )
        {
            return None;
        }
        let header = &diff.file_diffs[file_i].header;
        let path = if matches!(
            header.status,
            crate::repository::diff::patch::Status::Deleted
        ) {
            &header.old_file
        } else {
            &header.new_file
        };
        let mut paths = vec![PathBuf::from(path.fmt(&diff.text).as_ref())];
        if matches!(
            header.status,
            crate::repository::diff::patch::Status::Renamed
                | crate::repository::diff::patch::Status::Copied
        ) {
            let old = PathBuf::from(header.old_file.fmt(&diff.text).as_ref());
            if !paths.contains(&old) {
                paths.push(old);
            }
        }
        Some(Self::CanonicalPatch {
            dir: dir.to_owned(),
            paths,
            staged: matches!(
                diff.diff_type,
                crate::repository::diff::DiffType::IndexToTree
            ),
            expected: diff.format_file_patch(file_i),
        })
    }

    fn validate(&self) -> Result<(), String> {
        match self {
            Self::Checkout { dir, name, target } => {
                let repo = git2::Repository::open(dir).map_err(|error| error.to_string())?;
                let current = Self::checkout(&repo)?;
                if let Self::Checkout {
                    name: current_name,
                    target: current_target,
                    ..
                } = current
                    && current_name == *name
                    && current_target == *target
                {
                    return Ok(());
                }
                Err("Checkout or HEAD changed; review the current branch before retrying".into())
            }
            Self::Snapshot(snapshot) => snapshot.validate(),
            Self::CanonicalPatch {
                dir,
                paths,
                staged,
                expected,
            } => {
                let mut cmd = super::status_query::git(dir);
                cmd.args([
                    "--no-optional-locks",
                    "--literal-pathspecs",
                    "diff",
                    "--no-ext-diff",
                    "--full-index",
                    "--no-color",
                ]);
                if *staged {
                    cmd.arg("--cached");
                }
                cmd.arg("--").args(paths);
                let bytes = crate::repository::git::process::run(
                    cmd,
                    &std::sync::atomic::AtomicBool::new(false),
                    2 * 1024 * 1024,
                )?;
                if bytes != expected.as_bytes() {
                    return Err("Preview changed; refresh and review before retrying".into());
                }
                Ok(())
            }
        }
    }
}

#[derive(Debug)]
pub struct CommandStep {
    pub command: String,
    pub status: std::process::ExitStatus,
}
#[derive(Debug)]
pub struct CommandOutput {
    pub steps: Vec<CommandStep>,
    pub status: std::process::ExitStatus,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub truncated: bool,
}
fn drain(mut input: impl Read, limit: usize) -> std::io::Result<(Vec<u8>, bool)> {
    let mut bytes = Vec::new();
    let mut truncated = false;
    let mut buffer = [0; 8192];
    loop {
        let count = input.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        let keep = count.min(limit.saturating_sub(bytes.len()));
        bytes.extend_from_slice(&buffer[..keep]);
        truncated |= keep != count;
    }
    Ok((bytes, truncated))
}

/// Execute a captured plan serially; stop on failure, preserving bounded output.
pub(crate) fn execute_batch(
    commands: Vec<(Command, Vec<u8>)>,
    guard: Option<WriteGuard>,
    limit: usize,
) -> Result<CommandOutput, String> {
    if let Some(guard) = guard {
        guard.validate()?;
    }
    let count = commands.len();
    let mut result: Option<CommandOutput> = None;
    for (index, (cmd, input)) in commands.into_iter().enumerate() {
        let command = command_text(&cmd);
        let mut next = execute(cmd, input, None, limit).map_err(|error| format!("Operation {}/{} ({command}) failed: {error}. {index} earlier operation(s) completed and were not rolled back", index + 1, count))?;
        if let Some(mut previous) = result.take() {
            previous.steps.append(&mut next.steps);
            next.steps = previous.steps;
            let keep = next
                .stdout
                .len()
                .min(limit.saturating_sub(previous.stdout.len()));
            previous.stdout.extend_from_slice(&next.stdout[..keep]);
            let keep_err = next
                .stderr
                .len()
                .min(limit.saturating_sub(previous.stderr.len()));
            previous.stderr.extend_from_slice(&next.stderr[..keep_err]);
            next.truncated |=
                previous.truncated || keep < next.stdout.len() || keep_err < next.stderr.len();
            next.stdout = previous.stdout;
            next.stderr = previous.stderr;
        }
        if !next.status.success() {
            if index > 0 {
                let message =
                    format!("\n{index} earlier operation(s) completed and were not rolled back.\n");
                let keep = message.len().min(limit.saturating_sub(next.stderr.len()));
                next.stderr.extend_from_slice(&message.as_bytes()[..keep]);
                next.truncated |= keep < message.len();
            }
            return Ok(next);
        }
        result = Some(next);
    }
    result.ok_or_else(|| "Empty Git operation".into())
}

/// The content comparison runs immediately before spawning Git, on the worker.
/// This rejects relocated stale patches; it is optimistic validation, not an
/// operating-system lock against arbitrary non-cooperating external editors.
pub(crate) fn execute(
    mut cmd: Command,
    input: Vec<u8>,
    snapshot: Option<WriteGuard>,
    output_limit: usize,
) -> Result<CommandOutput, String> {
    if let Some(snapshot) = snapshot {
        snapshot.validate()?;
    }
    let command = command_text(&cmd);
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let out = std::thread::spawn(move || drain(stdout, output_limit));
    let err = std::thread::spawn(move || drain(stderr, output_limit));
    let written = child.stdin.take().unwrap().write_all(&input);
    let status = child.wait().map_err(|e| e.to_string())?;
    let (stdout, out_truncated) = out
        .join()
        .map_err(|_| "Output reader stopped")?
        .map_err(|e| e.to_string())?;
    let (stderr, err_truncated) = err
        .join()
        .map_err(|_| "Error reader stopped")?
        .map_err(|e| e.to_string())?;
    if status.success() {
        written.map_err(|e| e.to_string())?;
    }
    Ok(CommandOutput {
        steps: vec![CommandStep { command, status }],
        status,
        stdout,
        stderr,
        truncated: out_truncated || err_truncated,
    })
}

fn command_text(command: &Command) -> String {
    std::iter::once(command.get_program())
        .chain(command.get_args())
        .map(|s| s.to_string_lossy())
        .collect::<Vec<_>>()
        .join(" ")
}
