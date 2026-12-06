//! Bounded, cancellable Git subprocess reads, independent of presentation.
use crate::utils::display::display_text;
use std::{
    io::Read,
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
/// No shell, inherited pager, external diff, or unbounded output. stdout and stderr
/// are drained concurrently so neither pipe can deadlock the worker.
pub(crate) fn run(mut cmd: Command, cancel: &AtomicBool, limit: usize) -> Result<Vec<u8>, String> {
    if cancel.load(Ordering::Relaxed) {
        return Err("Cancelled".into());
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let (mut child, group) = super::child::spawn(&mut cmd).map_err(|error| error.to_string())?;
    let oversized = Arc::new(AtomicBool::new(false));
    fn drain(
        mut input: impl Read,
        limit: usize,
        exceeded: Arc<AtomicBool>,
    ) -> std::io::Result<Vec<u8>> {
        let mut output = Vec::new();
        let mut buf = [0; 8192];
        loop {
            let n = input.read(&mut buf)?;
            if n == 0 {
                return Ok(output);
            }
            let keep = n.min(limit.saturating_sub(output.len()));
            output.extend_from_slice(&buf[..keep]);
            if keep != n {
                exceeded.store(true, Ordering::Relaxed);
            }
        }
    }

    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let out_limit = oversized.clone();
    let err_limit = oversized.clone();
    let out = thread::spawn(move || drain(stdout, limit, out_limit));
    let err = thread::spawn(move || drain(stderr, 64 * 1024, err_limit));
    let started = Instant::now();
    let mut status = None;
    loop {
        if cancel.load(Ordering::Relaxed)
            || oversized.load(Ordering::Relaxed)
            || started.elapsed() > Duration::from_secs(60)
        {
            group.stop(&mut child);
            if status.is_none() {
                status = Some(child.wait());
            }
            break;
        }
        if status.is_none() {
            match child.try_wait() {
                Ok(Some(exit)) => status = Some(Ok(exit)),
                Ok(None) => (),
                Err(error) => {
                    group.stop(&mut child);
                    let _ = child.wait();
                    status = Some(Err(error));
                    break;
                }
            }
        }
        if status.is_some() && out.is_finished() && err.is_finished() {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    let status = status.expect("supervisor records the leader exit");
    let stdout = out
        .join()
        .map_err(|_| "Git output reader failed")?
        .map_err(|e| e.to_string())?;
    let stderr = err
        .join()
        .map_err(|_| "Git error reader failed")?
        .map_err(|e| e.to_string())?;
    if cancel.load(Ordering::Relaxed) {
        return Err("Cancelled".into());
    }
    if oversized.load(Ordering::Relaxed) {
        return Err("Preview limit exceeded; use an external diff for this file".into());
    }
    if started.elapsed() > Duration::from_secs(60) {
        return Err("Git query timed out; Refresh to retry".into());
    }
    if !status.map_err(|e| e.to_string())?.success() {
        return Err(display_text(&String::from_utf8_lossy(&stderr)));
    }
    Ok(stdout)
}

/// Streaming, bounded line reads. Parsing/backpressure happen on the stdout
/// worker; the supervisor can still cancel/kill Git while a consumer is slow.
pub(crate) fn stream_lines(
    mut cmd: Command,
    cancel: Arc<AtomicBool>,
    limit: usize,
    mut consume: impl FnMut(&[u8], &AtomicBool) -> Result<(), crate::repository::query::QueryError>
    + Send
    + 'static,
) -> Result<(), crate::repository::query::QueryError> {
    use crate::repository::query::QueryError;
    use std::io::BufRead;
    if cancel.load(Ordering::Relaxed) {
        return Err(QueryError::Cancelled);
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let (mut child, group) =
        super::child::spawn(&mut cmd).map_err(|error| QueryError::Failed(error.to_string()))?;
    let stop = Arc::new(AtomicBool::new(false));
    let out_stop = stop.clone();
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let out = thread::spawn(move || {
        let result = (|| {
            let mut reader = std::io::BufReader::new(stdout);
            let mut line = Vec::new();
            let mut bytes = 0usize;
            loop {
                if out_stop.load(Ordering::Relaxed) {
                    return Err(QueryError::Cancelled);
                }
                line.clear();
                let count = reader
                    .by_ref()
                    .take(64 * 1024 + 1)
                    .read_until(b'\n', &mut line)
                    .map_err(|e| QueryError::Failed(e.to_string()))?;
                if count == 0 {
                    return consume(&[], &out_stop);
                }
                bytes = bytes.saturating_add(count);
                if bytes > limit || count > 64 * 1024 {
                    return Err(QueryError::LimitExceeded(
                        "Blame output exceeds 32 MiB or a 64 KiB record; use external Git".into(),
                    ));
                }
                consume(&line, &out_stop)?;
            }
        })();
        if result.is_err() {
            out_stop.store(true, Ordering::Relaxed);
        }
        result
    });
    let err_stop = stop.clone();
    let diagnostic_overflow = Arc::new(AtomicBool::new(false));
    let err_overflow = diagnostic_overflow.clone();
    let err = thread::spawn(move || {
        let mut reader = std::io::BufReader::new(stderr);
        let mut retained = Vec::new();
        let mut buf = [0u8; 8192];
        loop {
            let n = reader.read(&mut buf)?;
            if n == 0 {
                return Ok::<_, std::io::Error>(retained);
            }
            let keep = n.min((64 * 1024usize).saturating_sub(retained.len()));
            retained.extend_from_slice(&buf[..keep]);
            if keep != n {
                err_overflow.store(true, Ordering::Relaxed);
                err_stop.store(true, Ordering::Relaxed);
            }
        }
    });
    let started = Instant::now();
    let mut timed_out = false;
    let mut status = None;
    loop {
        timed_out |= started.elapsed() > Duration::from_secs(60);
        if cancel.load(Ordering::Relaxed) || stop.load(Ordering::Relaxed) || timed_out {
            stop.store(true, Ordering::Relaxed);
            group.stop(&mut child);
            if status.is_none() {
                status = Some(child.wait());
            }
            break;
        }
        if status.is_none() {
            match child.try_wait() {
                Ok(Some(exit)) => status = Some(Ok(exit)),
                Ok(None) => (),
                Err(error) => {
                    stop.store(true, Ordering::Relaxed);
                    group.stop(&mut child);
                    let _ = child.wait();
                    status = Some(Err(error));
                    break;
                }
            }
        }
        // A leader can exit while descendants keep a pipe open. Continue
        // supervising both drains so cancellation/deadline still kill the group.
        if status.is_some() && out.is_finished() && err.is_finished() {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    let status = status.expect("supervisor either reaps or records a wait error");
    let parsed = out.join().map_err(|_| QueryError::WorkerStopped)?;
    let stderr = err
        .join()
        .map_err(|_| QueryError::WorkerStopped)?
        .map_err(|e| QueryError::Failed(e.to_string()))?;
    if cancel.load(Ordering::Relaxed) {
        return Err(QueryError::Cancelled);
    }
    if timed_out {
        return Err(QueryError::TimedOut);
    }
    if diagnostic_overflow.load(Ordering::Relaxed) {
        return Err(QueryError::LimitExceeded(
            "Git diagnostic output exceeds 64 KiB".into(),
        ));
    }
    let status = status.map_err(|e| QueryError::Failed(e.to_string()))?;
    parsed?;
    if !status.success() {
        return Err(QueryError::Failed(display_text(&String::from_utf8_lossy(
            &stderr,
        ))));
    }
    if stop.load(Ordering::Relaxed) {
        return Err(QueryError::LimitExceeded(
            "Git diagnostic output exceeds 64 KiB".into(),
        ));
    }
    Ok(())
}

#[cfg(all(test, unix))]
mod streaming_tests {
    use super::{Arc, AtomicBool, Command, Duration, Instant, Ordering, stream_lines, thread};
    use crate::repository::{
        ReadScope,
        query::{QueryError, QueryEvent, QueryHandle},
    };
    #[test]
    fn streaming_cancellation_terminates_git_process_group_after_first_record() {
        let scope = ReadScope::new();
        let stopped = Arc::new(AtomicBool::new(false));
        let done = stopped.clone();
        let mut query = QueryHandle::once(&scope, move |out| {
            let mut command = Command::new("sh");
            command.args(["-c", "printf 'ready\\n'; sleep 30"]);
            let result = stream_lines(command, out.cancel.clone(), 1024, move |line, stop| {
                if !line.is_empty() {
                    out.batch_until(line.to_vec(), stop)?;
                }
                Ok(())
            });
            done.store(true, Ordering::Relaxed);
            result
        })
        .unwrap();
        assert!(matches!(
            query.next(Duration::from_secs(5)).unwrap(),
            Some(QueryEvent::Batch(_))
        ));
        query.cancel();
        assert!(matches!(query.try_next(), Err(QueryError::Cancelled)));
        let deadline = Instant::now() + Duration::from_secs(5);
        while !stopped.load(Ordering::Relaxed) {
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(5));
        }
    }
}

#[cfg(all(test, unix))]
mod exited_leader_tests {
    use super::{Arc, AtomicBool, Command, Duration, Instant, Ordering, stream_lines, thread};
    use crate::repository::{
        ReadScope,
        query::{QueryEvent, QueryHandle},
    };
    #[test]
    fn cancellation_still_supervises_pipes_after_the_process_leader_exits() {
        let scope = ReadScope::new();
        let done = Arc::new(AtomicBool::new(false));
        let stopped = done.clone();
        let mut query = QueryHandle::once(&scope, move |out| {
            let mut command = Command::new("sh");
            command.args(["-c", "sleep 30 & printf 'ready\\n'"]);
            let result = stream_lines(command, out.cancel.clone(), 1024, move |line, stop| {
                if !line.is_empty() {
                    out.batch_until(line.to_vec(), stop)?;
                }
                Ok(())
            });
            stopped.store(true, Ordering::Relaxed);
            result
        })
        .unwrap();
        assert!(matches!(
            query.next(Duration::from_secs(5)).unwrap(),
            Some(QueryEvent::Batch(_))
        ));
        thread::sleep(Duration::from_millis(30));
        query.cancel();
        let deadline = Instant::now() + Duration::from_secs(5);
        while !done.load(Ordering::Relaxed) {
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(5));
        }
    }
}

#[cfg(all(test, unix))]
mod buffered_exit_tests {
    use super::{Arc, AtomicBool, Command, Duration, Instant, Ordering, run, thread};
    #[test]
    fn cancelled_buffered_query_supervises_pipes_after_leader_exit() {
        let token = Arc::new(AtomicBool::new(false));
        let worker_token = token.clone();
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "sleep 30 & printf ready"]);
        let worker = thread::spawn(move || run(cmd, &worker_token, 1024));
        thread::sleep(Duration::from_millis(100));
        token.store(true, Ordering::Relaxed);
        let deadline = Instant::now() + Duration::from_secs(3);
        while !worker.is_finished() {
            assert!(
                Instant::now() < deadline,
                "cancelled pipe owner was not terminated"
            );
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(worker.join().unwrap().unwrap_err(), "Cancelled");
    }
}
