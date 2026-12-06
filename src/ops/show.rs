use super::OpTrait;
use crate::repository::refs::Reference as Ref;
use crate::{Action, error::Error, ops::CommandContext, view_model::document::item::ItemData};
use core::str;
use std::{path::Path, process::Command};

pub(crate) struct Show;
impl OpTrait for Show {
    fn get_action(&self, target: &ItemData) -> Option<Action> {
        match target {
            ItemData::GraphMore => Some(Action::page(|page| {
                page.load_more_graph();
                Ok(())
            })),
            ItemData::RefsMore { group } => {
                let group = *group;
                Some(Action::page(move |page| {
                    page.load_more_refs(group);
                    Ok(())
                }))
            }
            ItemData::Commit { oid, .. }
            | ItemData::Reference {
                kind: Ref::Tag(oid),
                ..
            }
            | ItemData::Reference {
                kind: Ref::Head(oid),
                ..
            } => goto_show_page(oid.clone(), None),
            ItemData::BlameHeader {
                commit_hash,
                file_path,
                line_num,
                ..
            } if !is_null_oid(commit_hash) => {
                goto_show_page(commit_hash.clone(), Some((file_path.clone(), *line_num)))
            }
            ItemData::BlameCodeLine {
                commit_hash,
                file_path,
                orig_line_num,
                ..
            } if !is_null_oid(commit_hash) => goto_show_page(
                commit_hash.clone(),
                Some((file_path.clone(), *orig_line_num)),
            ),
            ItemData::LazyFile { key, .. } => editor(&key.path, None),
            ItemData::DetailFile { path, .. } => editor(path, None),
            ItemData::UntrackedLine { preview, .. } => editor(&preview.file.path, None),
            ItemData::Untracked(u) => Some(Action::EditFile {
                file: u.to_str()?.to_owned(),
                line: None,
                preview: true,
            }),
            ItemData::Delta { diff, file_i, .. } => {
                let file_path = &diff.file_diffs[*file_i].header.new_file;
                let path: &str = &file_path.fmt(&diff.text);
                editor(Path::new(path), None)
            }
            ItemData::Hunk {
                diff,
                file_i,
                hunk_i,
            } => {
                let file_path = &diff.file_diffs[*file_i].header.new_file;
                let path: &str = &file_path.fmt(&diff.text);
                editor(
                    Path::new(path),
                    Some(diff.file_line_of_first_diff(*file_i, *hunk_i) as u32),
                )
            }
            ItemData::HunkLine {
                diff,
                file_i,
                hunk_i,
                line_i,
                ..
            } => {
                let file_path = &diff.file_diffs[*file_i].header.new_file;
                let path: &str = &file_path.fmt(&diff.text);
                editor(
                    Path::new(path),
                    Some(diff.hunk_line_new_file_num(*file_i, *hunk_i, *line_i)),
                )
            }
            ItemData::Stash { stash_ref, .. } => goto_show_stash_page(stash_ref.clone()),
            _ => None,
        }
    }

    fn is_target_op(&self) -> bool {
        true
    }

    fn display(&self, _state: &CommandContext<'_>) -> String {
        "Show".into()
    }
}

fn goto_show_page(r: String, target: Option<(String, u32)>) -> Option<Action> {
    Some(Action::ShowCommit {
        reference: r,
        target,
    })
}

fn goto_show_stash_page(stash_ref: String) -> Option<Action> {
    Some(Action::ShowStash(stash_ref))
}

fn is_null_oid(hash: &str) -> bool {
    hash.chars().all(|c| c == '0')
}

pub(crate) const EDITOR_VARS: [&str; 4] = ["IGIT_SHOW_EDITOR", "VISUAL", "EDITOR", "GIT_EDITOR"];
fn editor(file: &Path, line: Option<u32>) -> Option<Action> {
    Some(Action::EditFile {
        file: file.to_str()?.to_owned(),
        line,
        preview: false,
    })
}

pub(crate) fn editor_command(file: &str, line: Option<u32>) -> crate::Result<Command> {
    let editor = EDITOR_VARS
        .into_iter()
        .find_map(|var| std::env::var(var).ok())
        .ok_or(Error::NoEditorSet)?;
    if cfg!(windows) {
        parse_editor_command_windows(&editor, file, line)
    } else {
        parse_editor_command(&editor, file, line)
    }
}

fn parse_editor_command(editor: &str, file: &str, line: Option<u32>) -> crate::Result<Command> {
    let args = shlex::split(editor).ok_or(Error::InvalidEditorCommand)?;
    let program = args
        .first()
        .filter(|program| !program.is_empty())
        .ok_or(Error::InvalidEditorCommand)?;
    let mut command = Command::new(program);
    command
        .args(&args[1..])
        .args(line_args(file, line, program.to_lowercase()));
    Ok(command)
}

fn parse_editor_command_windows(
    editor: &str,
    file: &str,
    line: Option<u32>,
) -> crate::Result<Command> {
    let args = windows_editor_args(editor)?;
    let program = args
        .first()
        .filter(|program| !program.is_empty())
        .ok_or(Error::InvalidEditorCommand)?;
    let mut command = Command::new("cmd");
    command
        .args(["/C", program])
        .args(&args[1..])
        .args(line_args(file, line, program.to_lowercase()));
    Ok(command)
}

/// Windows argv quoting: backslashes are literal except immediately before a
/// double quote. Single quotes are ordinary characters, unlike POSIX shlex.
fn windows_editor_args(editor: &str) -> crate::Result<Vec<String>> {
    let mut chars = editor.chars().peekable();
    let mut args = Vec::new();
    while chars.peek().is_some() {
        while chars.peek().is_some_and(|ch| ch.is_whitespace()) {
            chars.next();
        }
        if chars.peek().is_none() {
            break;
        }
        let mut arg = String::new();
        let mut quoted = false;
        while let Some(ch) = chars.peek().copied() {
            if ch.is_whitespace() && !quoted {
                break;
            }
            let mut slashes = 0;
            while chars.peek() == Some(&'\\') {
                chars.next();
                slashes += 1;
            }
            if chars.peek() == Some(&'"') {
                chars.next();
                arg.extend(std::iter::repeat_n('\\', slashes / 2));
                if slashes % 2 == 1 {
                    arg.push('"');
                } else if quoted && chars.peek() == Some(&'"') {
                    chars.next();
                    arg.push('"');
                } else {
                    quoted = !quoted;
                }
            } else {
                arg.extend(std::iter::repeat_n('\\', slashes));
                if chars.peek().is_some_and(|ch| ch.is_whitespace()) && !quoted {
                    break;
                }
                if let Some(ch) = chars.next() {
                    arg.push(ch);
                }
            }
        }
        if quoted {
            return Err(Error::InvalidEditorCommand);
        }
        args.push(arg);
    }
    Ok(args)
}

fn line_args(file: &str, maybe_line: Option<u32>, lower: String) -> Vec<String> {
    if let Some(line) = maybe_line {
        if lower.ends_with("vi")
            || lower.ends_with("vim")
            || lower.ends_with("nvim")
            || lower.ends_with("nano")
            || lower.ends_with("micro")
            || lower.ends_with("nvr")
            || lower.ends_with("kak")
        {
            vec![format!("+{line}"), file.to_string()]
        } else {
            vec![format!("{file}:{line}")]
        }
    } else {
        vec![file.to_string()]
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    #[test]
    fn parse_editor_command_test() {
        let cmd = super::parse_editor_command("/bin/nAnO -f", "README.md", Some(42)).unwrap();
        assert_eq!(cmd.get_program(), OsStr::new("/bin/nAnO"));
        assert_eq!(
            &cmd.get_args().collect::<Vec<_>>(),
            &["-f", "+42", "README.md"]
        );
    }

    #[test]
    fn parse_editor_command_test_windows() {
        let cmd =
            super::parse_editor_command_windows("/bin/nAnO -f", "README.md", Some(42)).unwrap();
        assert_eq!(cmd.get_program(), OsStr::new("cmd"));
        assert_eq!(
            &cmd.get_args().collect::<Vec<_>>(),
            &["/C", "/bin/nAnO", "-f", "+42", "README.md"]
        );
    }
    #[test]
    fn editor_configuration_rejects_empty_or_unbalanced_argv() {
        for invalid in ["", "  ", "\"\"", "\"unclosed"] {
            assert!(super::parse_editor_command(invalid, "file", None).is_err());
            assert!(super::parse_editor_command_windows(invalid, "file", None).is_err());
        }
    }

    #[test]
    fn editor_argv_preserves_quoted_program_and_file_paths() {
        let command =
            super::parse_editor_command("\"/tmp/editor with spaces\" --wait", "a b.rs", None)
                .unwrap();
        assert_eq!(command.get_program(), "/tmp/editor with spaces");
        assert_eq!(command.get_args().collect::<Vec<_>>(), ["--wait", "a b.rs"]);
        let command = super::parse_editor_command_windows(
            r#""C:\Program Files\Editor\code.exe" --wait"#,
            "a b.rs",
            None,
        )
        .unwrap();
        assert_eq!(
            command.get_args().collect::<Vec<_>>(),
            [
                "/C",
                r"C:\Program Files\Editor\code.exe",
                "--wait",
                "a b.rs"
            ]
        );
    }
}
