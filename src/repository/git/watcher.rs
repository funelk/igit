use crate::{Result, error::Error};
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

pub struct FileWatcher {
    pending_updates: Arc<AtomicBool>,
    stop: std::sync::mpsc::Sender<()>,
    failure: Arc<std::sync::Mutex<Option<String>>>,
}

impl FileWatcher {
    pub(crate) fn with_cancel(repo_dir: &Path, cancel: Arc<AtomicBool>) -> Result<Self> {
        let (stop, stopped) = std::sync::mpsc::channel();
        let pending_updates = Arc::new(AtomicBool::new(false));
        let pending_updates_w = pending_updates.clone();
        let repo_dir_clone = repo_dir.to_path_buf();

        let failure = Arc::new(std::sync::Mutex::new(None));
        let worker_failure = failure.clone();
        std::thread::spawn(move || {
            if let Err(e) = watch(&repo_dir_clone, pending_updates_w, stopped, cancel) {
                *worker_failure.lock().unwrap() = Some(e.to_string());
            }
        });

        Ok(Self {
            pending_updates,
            stop,
            failure,
        })
    }

    pub(crate) fn take_error(&self) -> Option<String> {
        self.failure.lock().unwrap().take()
    }

    pub fn pending_updates(&self) -> bool {
        self.pending_updates.swap(false, Ordering::Relaxed)
    }
}

impl Drop for FileWatcher {
    fn drop(&mut self) {
        let _ = self.stop.send(());
    }
}
fn watch(
    repo_dir: &Path,
    pending_updates_w: Arc<AtomicBool>,
    stopped: std::sync::mpsc::Receiver<()>,
    cancel: Arc<AtomicBool>,
) -> Result<()> {
    let repo = git2::Repository::open(repo_dir).map_err(Error::OpenRepo)?;
    let mut watcher = notify::recommended_watcher(move |res: Result<Event, notify::Error>| {
        if let Ok(event) = res {
            if !is_changed(&event) {
                return;
            }

            for path in event.paths {
                if !repo.status_should_ignore(&path).unwrap_or(false) {
                    pending_updates_w.store(true, Ordering::Relaxed);
                    break;
                }
            }
        }
    })
    .map_err(Error::FileWatcher)?;

    let path_buf = repo_dir.to_owned();
    watcher
        .watch(&path_buf, RecursiveMode::Recursive)
        .map_err(Error::FileWatcher)?;

    log::info!(
        "File watcher started (kind: {:?})",
        RecommendedWatcher::kind()
    );

    while !cancel.load(Ordering::Relaxed) {
        match stopped.recv_timeout(std::time::Duration::from_millis(50)) {
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => (),
            _ => break,
        }
    }
    drop(watcher);
    Ok(())
}

fn is_changed(event: &Event) -> bool {
    matches!(
        event.kind,
        EventKind::Create(_) | EventKind::Modify(_) | EventKind::Remove(_)
    )
}
