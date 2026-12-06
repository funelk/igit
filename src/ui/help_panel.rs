//! Read-only help; its input is isolated from repository actions.
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::{
    Result,
    config::style::{Modifier, Style},
    ops::command::Op,
    ui::term::TermBackend,
    view_model::TuiViewModel,
};

pub(crate) fn render(
    term: &mut TermBackend,
    state: &mut TuiViewModel,
    surface: &mut super::FrameState,
    width: u16,
    height: u16,
) -> Result<()> {
    surface.key_hint_hits.clear();
    surface.key_hint_bounds = None;
    let key = |op| {
        state
            .config()
            .bindings
            .shortcut(&op)
            .unwrap_or_else(|| "unbound".into())
    };
    let lines = vec![
        "iGit Help".into(),
        "".into(),
        "File status: M modified · A added · D deleted · R renamed · C copied · U unmerged · ? untracked".into(),
        format!(
            "{} / {}  Next / previous status group (including empty/loading groups)",
            key(Op::NextGroup),
            key(Op::PrevGroup)
        ),
        format!(
            "{}  Stage / unstage the selected file, hunk, block or line",
            key(Op::ToggleStage)
        ),
        format!(
            "{}  Collapse; repeat to fold enclosing block, hunk, file, then group",
            key(Op::CollapseNode)
        ),
        format!(
            "{}  Expand the selected section without loading every hidden diff",
            key(Op::ExpandNode)
        ),
        "Click a header to toggle; click a diff line to select it.".into(),
        "".into(),
        format!(
            "{}  View: {} Tree, {} List, {} Collapse group, {} Expand group, {} Files only",
            key(Op::ViewMenu),
            key(Op::TreeMode),
            key(Op::ListMode),
            key(Op::CollapseGroup),
            key(Op::ExpandGroup),
            key(Op::GroupFilesOnly)
        ),
        "View choices apply to the current file-status group and are saved per group.".into(),
        format!(
            "{} / {}: Hunk / full-file diff; full context preserves original patch hunks.",
            key(Op::DiffHunks),
            key(Op::DiffFull)
        ),
        format!(
            "{} / {}: Unified (default) / Side-by-side; independent of hunk/full-file context.",
            key(Op::DiffUnified),
            key(Op::DiffSideBySide)
        ),
        format!(
            "Side-by-side: click a pane or {} / {} to select Old/New; actions use that source line.",
            key(Op::DiffOldSide),
            key(Op::DiffNewSide)
        ),
        format!(
            "{} toggles Old/New line numbers in Unified review.",
            key(Op::ToggleLineNumbers)
        ),
        format!(
            "{} toggles Wrap / Ellipsis for diff text; wrapped continuations share one logical line.",
            key(Op::ToggleWrap)
        ),
        format!(
            "{} / {} previous / next change block; {} / {} previous / next file in this group.",
            key(Op::PreviousBlock),
            key(Op::NextBlock),
            key(Op::PreviousFile),
            key(Op::NextFile)
        ),
        format!(
            "{} / {} act on the selected line, block, hunk, or file; footer states the scope.",
            key(Op::ToggleStage),
            key(Op::Discard)
        ),
        format!(
            "{} stages/unstages the enclosing block; {} confirms its exact file/range.",
            key(Op::ToggleStageBlock),
            key(Op::DiscardBlock)
        ),
        format!(
            "{} returns directly to Status (changes, staged changes, stashes, graph), preserving its state.",
            key(Op::ShowStatus)
        ),
        format!(
            "{} opens Refs; Enter / Right / click loads the next refs page.",
            key(Op::ShowRefs)
        ),
        format!(
            "{} opens Graph for the selected branch/commit (otherwise HEAD); {} graphs all branches.",
            key(Op::Graph),
            key(Op::GraphAll)
        ),
        "Graph loads bounded pages; Load more appends another page. Esc returns.".into(),
        format!(
            "{} copies the selected full commit hash or branch name (including a remote prefix).",
            key(Op::CopyHash)
        ),
        format!("Push: {} {} sends selected/current branch; Fetch: {} {} updates selected remote branch or local upstream. Neither checks out the selection.", key(Op::OpenMenu(crate::ops::command::Menu::Push)), state.config().bindings.shortcut_in(&crate::ops::command::Menu::Push, &Op::PushBranch).unwrap_or_else(|| "unbound".into()), key(Op::OpenMenu(crate::ops::command::Menu::Fetch)), state.config().bindings.shortcut_in(&crate::ops::command::Menu::Fetch, &Op::FetchBranch).unwrap_or_else(|| "unbound".into())),
        "Push uses branch pushRemote / remote.pushDefault / upstream remote; otherwise choose a remote. Upstream destination names are respected.".into(),
        "Stash scope and all-group view actions are available in Commands / View.".into(),
        format!(
            "{}  Group: {} Refresh current, {} Next, {} Previous",
            key(Op::GroupMenu),
            key(Op::Refresh),
            key(Op::NextGroup),
            key(Op::PrevGroup)
        ),
        [Op::FocusGroup1, Op::FocusGroup2, Op::FocusGroup3, Op::FocusGroup4, Op::FocusGroup5]
            .into_iter().enumerate()
            .filter_map(|(index, op)| state.page().focus_group_name(index).map(|name| format!("{} {}", key(op), name)))
            .collect::<Vec<_>>().join(" / "),
        format!(
            "{} refreshes all groups. Shared Git reads may be reused across queries.",
            key(Op::RefreshAll)
        ),
        format!(
            "{}  Commands: discover business workflows and view/group modes",
            key(Op::KeyMenu)
        ),
        "".into(),
        "Commit writes the actual index, not just the selected file.".into(),
        "Reset moves HEAD. Revert creates the inverse of a chosen commit.".into(),
        "Discard changes the selected target; inspect its confirmation and scope.".into(),
        "Stash scope is chosen explicitly: index, worktree, or all changes.".into(),
        "Loading/refreshing previews remain readable; stale patch writes are blocked.".into(),
        "".into(),
        "Letters ignore case in commands. Search uses n / Shift+N for next / previous.".into(),
        "Search badge marks active highlights; Esc cancels. Text entry preserves case.".into(),
        format!(
            "{} quits the application. Esc returns from secondary pages and never quits Status.",
            key(Op::Quit)
        ),
        "Esc cancels a mode; Backspace goes back one prefix. Invalid keys stay in mode.".into(),
        format!(
            "Help is read-only: j/k or arrows scroll, PgUp/PgDn page, Esc closes, {} Commands.",
            key(Op::KeyMenu)
        ),
    ];
    let body = wrapped_lines(&lines[2..], width as usize);
    let body_height = page_rows(height);
    let max_scroll = body.len().saturating_sub(body_height);
    state.clamp_help_scroll(max_scroll);
    for row in 0..height {
        term.queue_move_cursor(0, row)?;
        term.queue_print(&" ".repeat(width as usize), &Style::new())?;
    }
    if height == 0 || width == 0 {
        return Ok(());
    }
    let mut heading = Style::from(&state.config().style.menu.heading);
    heading.add_modifier.insert(Modifier::BOLD);
    term.queue_move_cursor(0, 0)?;
    term.queue_print(
        super::clip("iGit Help · read-only", width as usize),
        &heading,
    )?;
    let top = if height >= 3 { 2 } else { 1 };
    for (row, line) in body
        .iter()
        .skip(state.help_scroll())
        .take(body_height)
        .enumerate()
    {
        term.queue_move_cursor(0, top + row as u16)?;
        term.queue_print(line, &Style::new())?;
    }
    if height >= 2 {
        let position = if body.is_empty() {
            "0/0".into()
        } else {
            format!(
                "{}–{}/{}",
                state.help_scroll() + 1,
                (state.help_scroll() + body_height).min(body.len()),
                body.len()
            )
        };
        let controls = if state.config().general.status_bar {
            format!("Help Panel · {position}")
        } else {
            format!("Esc Close · ↑/↓ Scroll · PgUp/PgDn Page · {position}")
        };
        term.queue_move_cursor(0, height - 1)?;
        term.queue_print(
            super::clip(&controls, width as usize),
            &Style::from(&state.config().style.menu.heading),
        )?;
    }
    Ok(())
}

/// Help scroll offsets count wrapped visual rows, not unwrapped paragraphs.
pub(crate) fn page_rows(height: u16) -> usize {
    height.saturating_sub(if height >= 3 { 3 } else { 2 }) as usize
}

fn wrapped_lines(lines: &[String], width: usize) -> Vec<String> {
    if width == 0 {
        return vec![];
    }
    let mut output = Vec::new();
    for line in lines {
        let mut row = String::new();
        let mut columns = 0;
        for word in line.split_word_bounds() {
            let word_width = word.width();
            if columns + word_width > width && !row.is_empty() {
                output.push(row.trim_end().to_string());
                row.clear();
                columns = 0;
            }
            if row.is_empty() && word.chars().all(char::is_whitespace) {
                continue;
            }
            // Long paths/key sequences must remain readable too. Split them at
            // grapheme boundaries; never index UTF-8 by terminal columns.
            for glyph in word.graphemes(true) {
                let glyph_width = glyph.width();
                if columns + glyph_width > width && !row.is_empty() {
                    output.push(std::mem::take(&mut row));
                    columns = 0;
                }
                if glyph_width > width {
                    row.push('…');
                    columns += 1;
                } else {
                    row.push_str(glyph);
                    columns += glyph_width;
                }
            }
        }
        output.push(row.trim_end().to_string());
    }
    output
}

#[cfg(test)]
mod tests {
    use super::{UnicodeWidthStr, page_rows, wrapped_lines};

    #[test]
    fn help_wrap_preserves_long_words_and_unicode_at_terminal_columns() {
        let source = vec![
            "Use a_very_long_key_sequence_then_continue 中文 e\u{301} 👩‍💻".to_string(),
            "".into(),
            "Esc closes Help.".into(),
        ];
        for width in [4, 12, 40, 120] {
            let rows = wrapped_lines(&source, width);
            assert!(rows.iter().all(|row| row.width() <= width), "{rows:?}");
            let compact = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
            assert_eq!(compact(&rows.concat()), compact(&source.concat()));
            assert!(rows.iter().any(String::is_empty));
        }
        assert!(wrapped_lines(&source, 0).is_empty());
    }

    #[test]
    fn help_page_reserves_fixed_heading_and_controls() {
        assert_eq!(page_rows(20), 17);
        assert_eq!(page_rows(5), 2);
        assert_eq!(page_rows(0), 0);
        assert_eq!(page_rows(1), 0);
        assert_eq!(page_rows(2), 0);
    }
}
