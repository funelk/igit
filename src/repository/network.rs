//! Explicit branch transfers, independent of UI and the checked-out branch.
use git2::Repository;
use std::process::Command;
#[derive(Clone)]
pub(crate) enum TransferTarget {
    Current,
    Local(String),
    Remote(String),
}
pub(crate) struct BranchTransfer {
    pub branch: String,
    tracking: Option<String>,
    remote: Option<String>,
}
impl TransferTarget {
    pub fn resolve(&self, repo: &Repository) -> Result<BranchTransfer, String> {
        let (branch, tracking, remote) = match self {
            Self::Current => (
                crate::repository::git::get_current_branch_name(repo).map_err(|e| e.to_string())?,
                None,
                None,
            ),
            Self::Local(name) => {
                repo.find_branch(name, git2::BranchType::Local)
                    .map_err(|e| e.to_string())?;
                (name.clone(), None, None)
            }
            Self::Remote(name) => {
                let full = format!("refs/remotes/{name}");
                let reference = repo
                    .find_reference(&full)
                    .and_then(|r| r.resolve())
                    .map_err(|e| e.to_string())?;
                let full = reference.name().map_err(|e| e.to_string())?;
                let remote = repo.branch_remote_name(full).map_err(|e| e.to_string())?;
                let remote = remote.as_str().map_err(|e| e.to_string())?.to_string();
                let configured = repo.find_remote(&remote).map_err(|e| e.to_string())?;
                let source = configured
                    .refspecs()
                    .find(|spec| {
                        spec.direction() == git2::Direction::Fetch && spec.dst_matches(full)
                    })
                    .ok_or("No configured fetch mapping for selected remote reference")?
                    .rtransform(full)
                    .map_err(|e| e.to_string())?;
                let source = source.as_str().map_err(|e| e.to_string())?;
                (
                    source
                        .strip_prefix("refs/heads/")
                        .ok_or("Selected remote reference does not track a branch")?
                        .to_string(),
                    Some(full.into()),
                    Some(remote),
                )
            }
        };
        Ok(BranchTransfer {
            branch,
            tracking,
            remote,
        })
    }
}
impl BranchTransfer {
    pub fn remote(&self, repo: &Repository, push: bool) -> Result<Option<String>, String> {
        if let Some(remote) = &self.remote {
            return Ok(Some(remote.clone()));
        }
        let config = repo.config().map_err(|e| e.to_string())?;
        let mut keys = Vec::new();
        if push {
            keys.extend([
                format!("branch.{}.pushRemote", self.branch),
                "remote.pushDefault".into(),
            ]);
        }
        keys.push(format!("branch.{}.remote", self.branch));
        for key in keys {
            match config.get_string(&key) {
                Ok(value) if value == "." => {
                    return Err("Branch tracks a local branch; select a remote explicitly".into());
                }
                Ok(value) => return Ok(Some(value)),
                Err(e) if e.code() == git2::ErrorCode::NotFound => (),
                Err(e) => return Err(e.to_string()),
            }
        }
        let remotes = repo.remotes().map_err(|e| e.to_string())?;
        Ok(if remotes.len() == 1 {
            remotes
                .get(0)
                .map_err(|e| e.to_string())?
                .map(str::to_owned)
        } else {
            None
        })
    }

    pub fn destination(&self, repo: &Repository, remote: &str) -> Result<String, String> {
        let config = repo.config().map_err(|e| e.to_string())?;
        let upstream_remote = config
            .get_string(&format!("branch.{}.remote", self.branch))
            .ok();
        let destination = if self.tracking.is_none() && upstream_remote.as_deref() == Some(remote) {
            config
                .get_string(&format!("branch.{}.merge", self.branch))
                .unwrap_or_else(|_| format!("refs/heads/{}", self.branch))
        } else {
            format!("refs/heads/{}", self.branch)
        };
        if !destination.starts_with("refs/heads/") || !git2::Reference::is_valid_name(&destination)
        {
            return Err("Branch upstream must be a valid refs/heads reference".into());
        }
        Ok(destination)
    }

    pub fn command(&self, repo: &Repository, remote: &str, push: bool) -> Result<Command, String> {
        let configured = repo.find_remote(remote).map_err(|e| e.to_string())?;
        let destination = self.destination(repo, remote)?;
        let refspec = if push {
            if self.tracking.is_some() {
                return Err("Push requires a local branch".into());
            }
            format!("refs/heads/{}:{destination}", self.branch)
        } else {
            let tracking = if let Some(tracking) = &self.tracking {
                tracking.clone()
            } else {
                let mapping = configured
                    .refspecs()
                    .find(|spec| {
                        spec.direction() == git2::Direction::Fetch && spec.src_matches(&destination)
                    })
                    .ok_or("No configured fetch mapping for this branch; use Fetch elsewhere")?;
                mapping
                    .transform(&destination)
                    .map_err(|e| e.to_string())?
                    .as_str()
                    .map_err(|e| e.to_string())?
                    .to_string()
            };
            format!("+{destination}:{tracking}")
        };
        let mut cmd = Command::new("git");
        cmd.arg(if push { "push" } else { "fetch" })
            .arg("--")
            .arg(remote)
            .arg(refspec);
        Ok(cmd)
    }
}
