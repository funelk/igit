//! Bounded-argv Git writes over an exact, NUL-delimited set of literal paths.
use crate::{Result, error::Error};
use std::{io, path::PathBuf, process::Command, sync::OnceLock};

static ADD_SUPPORT: OnceLock<Result<(), String>> = OnceLock::new();
static RM_SUPPORT: OnceLock<Result<(), String>> = OnceLock::new();
static RESTORE_SUPPORT: OnceLock<Result<(), String>> = OnceLock::new();

/// No argv fallback: unsupported Git versions fail before the write starts.
/// Empty selections are rejected so they cannot become a repository-wide write.
pub(crate) fn command(
    operation: &str,
    options: &[&str],
    paths: &[PathBuf],
) -> Result<(Command, Vec<u8>)> {
    let input = encode(paths).map_err(Error::SpawnCmd)?;
    let support = match operation {
        "add" => &ADD_SUPPORT,
        "restore" => &RESTORE_SUPPORT,
        "rm" => &RM_SUPPORT,
        _ => return Err(invalid("Unsupported pathspec write operation")),
    };
    support
        .get_or_init(|| check_support(operation))
        .as_ref()
        .map_err(|message| invalid(message))?;
    let mut cmd = Command::new("git");
    cmd.args(["--literal-pathspecs", operation]);
    cmd.args(options);
    cmd.args(["--pathspec-from-file=-", "--pathspec-file-nul"]);
    Ok((cmd, input))
}

fn invalid(message: &str) -> Error {
    Error::SpawnCmd(io::Error::new(
        io::ErrorKind::InvalidInput,
        message.to_string(),
    ))
}

fn encode(paths: &[PathBuf]) -> io::Result<Vec<u8>> {
    if paths.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "No paths selected; refusing Git write",
        ));
    }
    let mut input = Vec::new();
    for path in paths {
        #[cfg(unix)]
        let bytes = {
            use std::os::unix::ffi::OsStrExt;
            path.as_os_str().as_bytes()
        };
        #[cfg(not(unix))]
        let bytes = path
            .to_str()
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "Git pathspec input requires a valid Unicode path on this platform",
                )
            })?
            .as_bytes();
        if bytes.is_empty() || bytes.contains(&0) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Git pathspec contains an empty path or NUL",
            ));
        }
        input.extend_from_slice(bytes);
        input.push(0);
    }
    Ok(input)
}

fn supports_nul_pathspec(help: &[u8]) -> bool {
    [
        b"pathspec-from-file".as_slice(),
        b"pathspec-file-nul".as_slice(),
    ]
    .iter()
    .all(|option| help.windows(option.len()).any(|window| window == *option))
}

fn check_support(operation: &str) -> Result<(), String> {
    let message = || {
        format!(
            "Git {operation} must support --pathspec-from-file and --pathspec-file-nul; upgrade Git. No write was started"
        )
    };
    // Git help exits nonzero by design. Inspect advertised options rather than
    // vendor-specific version strings; never probe support via a write.
    let output = Command::new("git")
        .args([operation, "-h"])
        .env("LC_ALL", "C")
        .output()
        .map_err(|error| format!("{}: {error}", message()))?;
    let mut help = output.stdout;
    help.extend_from_slice(&output.stderr);
    if supports_nul_pathspec(&help) {
        Ok(())
    } else {
        Err(message())
    }
}

#[cfg(test)]
mod tests {
    use super::{Command, PathBuf, command, encode, supports_nul_pathspec};
    use std::{fs, io::Write, process::Stdio};

    #[test]
    fn nul_framing_preserves_special_paths_and_rejects_empty_selection() {
        let paths = [
            PathBuf::from("-option"),
            PathBuf::from(":(glob)*"),
            PathBuf::from("line\nbreak\tquote\""),
        ];
        assert_eq!(
            encode(&paths).unwrap(),
            b"-option\0:(glob)*\0line\nbreak\tquote\"\0"
        );
        assert!(encode(&[]).is_err());
        assert!(encode(&[PathBuf::new()]).is_err());
        assert!(!supports_nul_pathspec(b"--pathspec-from-file"));
        assert!(supports_nul_pathspec(
            b"--pathspec-from-file=<file> --pathspec-file-nul"
        ));
        assert!(supports_nul_pathspec(
            b"--[no-]pathspec-from-file <file> --[no-]pathspec-file-nul"
        ));
    }

    #[test]
    fn large_selection_stays_out_of_argv() {
        let paths: Vec<_> = (0..40_000)
            .map(|index| PathBuf::from(format!("{index}-{}", "x".repeat(256))))
            .collect();
        let (cmd, input) = command("add", &[], &paths).unwrap();
        assert!(input.len() > 10 * 1024 * 1024);
        assert_eq!(
            cmd.get_args().collect::<Vec<_>>(),
            [
                "--literal-pathspecs",
                "add",
                "--pathspec-from-file=-",
                "--pathspec-file-nul"
            ]
        );
        assert_eq!(input.iter().filter(|&&byte| byte == 0).count(), paths.len());
    }

    #[cfg(unix)]
    #[test]
    fn literal_paths_are_exact_for_add_and_restore_stdin() {
        use std::{ffi::OsString, os::unix::ffi::OsStringExt};
        let dir = temp_dir::TempDir::new().unwrap();
        let git = |args: &[&str]| {
            let output = Command::new("git")
                .args(args)
                .current_dir(dir.path())
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            output.stdout
        };
        git(&["init", "--quiet"]);
        let raw = PathBuf::from(OsString::from_vec(b"raw-\xff".to_vec()));
        assert_eq!(encode(&[raw]).unwrap(), b"raw-\xff\0");
        // APFS rejects non-UTF-8 filenames; raw Unix framing is verified above.
        let paths = vec![PathBuf::from(":(glob)*"), PathBuf::from("line\nbreak")];
        for path in &paths {
            fs::write(dir.path().join(path), "before\n").unwrap();
        }
        fs::write(dir.path().join("unrelated"), "before\n").unwrap();
        git(&["add", "."]);
        git(&[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.com",
            "commit",
            "--quiet",
            "-m",
            "initial",
        ]);
        for path in &paths {
            fs::write(dir.path().join(path), "after\n").unwrap();
        }
        fs::write(dir.path().join("unrelated"), "after\n").unwrap();
        let execute = |operation, options: &[&str]| {
            let (mut cmd, input) = command(operation, options, &paths).unwrap();
            let mut child = cmd
                .current_dir(dir.path())
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            child.stdin.take().unwrap().write_all(&input).unwrap();
            let result = child.wait_with_output().unwrap();
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
        };
        execute("add", &[]);
        assert_eq!(git(&["diff", "--name-only"]), b"unrelated\n");
        execute("restore", &["--staged"]);
        assert!(git(&["diff", "--cached", "--name-only"]).is_empty());
        execute("restore", &["--worktree"]);
        for path in &paths {
            assert_eq!(fs::read(dir.path().join(path)).unwrap(), b"before\n");
        }
        assert_eq!(fs::read(dir.path().join("unrelated")).unwrap(), b"after\n");
    }
}
