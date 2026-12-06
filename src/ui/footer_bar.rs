//! One fixed row: themed key hints on the left, operation/loading status on the right.
use crate::{
    Result,
    config::style::{Color, Modifier, Style},
    ops::command::Menu,
    ops::command::Op,
    ui::term::TermBackend,
    view_model::TuiViewModel,
};
use crossterm::event::{KeyCode, KeyModifiers};
use unicode_width::UnicodeWidthStr;

pub(crate) fn render(
    term: &mut TermBackend,
    state: &TuiViewModel,
    surface: &mut super::FrameState,
    width: u16,
    row: Option<u16>,
) -> Result<()> {
    surface.footer_hits.clear();
    surface.footer_key_hits.clear();
    surface.footer_row = row;
    let Some(row) = row else {
        return Ok(());
    };
    let interaction_active = state.help_open()
        || !state.pending_keys().is_empty()
        || state.workflow_panel_open()
        || state.picker().is_some()
        || state.prompt().state.focused;
    let status = if state.command_running() {
        "Git operation in progress".into()
    } else if interaction_active {
        String::new()
    } else {
        let label = state.page().status_label();
        if label == "Ready" {
            if state.page().side_by_side {
                let mut label = state.page().review_layout_label();
                if state.page().wrap_lines {
                    label.push_str(" · Wrap");
                }
                label
            } else if state.page().wrap_lines && state.page().wrap_supported() {
                "Wrap".into()
            } else {
                String::new()
            }
        } else {
            label
        }
    };
    // Reserve a stable status area even when idle. A loading message must not
    // make action hints disappear and then reappear on the next frame.
    let (status, mut status_width) =
        status_area(&status, &state.page().review_layout_label(), width);
    let mode = !state.pending_keys().is_empty();
    let workflow = state.workflow_panel_open();
    let input = state.prompt().state.focused || state.picker().is_some();
    if (mode || workflow || input || state.help_open()) && status.is_empty() {
        status_width = 0;
    }
    let branch_width;
    let status_x;
    if !state.config().general.legacy_ui {
        // One stable right-hand budget: transient status cannot move the branch.
        let right = (width / 3).min(64);
        let status_budget = if width >= 80 {
            13.min(right)
        } else if width >= 40 {
            6.min(right)
        } else if width >= 24 && state.page().side_by_side {
            4.min(right)
        } else {
            0
        };
        branch_width = right.saturating_sub(status_budget);
        status_width = status_budget.saturating_sub(1);
        status_x = width.saturating_sub(right);
    } else {
        branch_width = 0;
        status_x = width.saturating_sub(status_width);
    }
    let available = status_x.saturating_sub(1);
    let mut actions: Vec<(String, String, Op, bool)> = Vec::new();
    let mut controls = Vec::new();
    if input {
        controls.push(("Cancel", "Esc", KeyCode::Esc));
        if state
            .prompt()
            .data
            .as_ref()
            .is_some_and(|p| p.kind == crate::view_model::prompt::PromptKind::Confirmation)
        {
            controls.push(("Confirm", "y", KeyCode::Char('y')));
        } else {
            controls.push(("Submit", "Enter", KeyCode::Enter));
        }
        if state.picker().is_some() {
            controls.push(("Previous", "↑", KeyCode::Up));
            controls.push(("Next", "↓", KeyCode::Down));
        }
    } else if state.help_open() {
        controls.push(("Close", "Esc", KeyCode::Esc));
        controls.push(("Scroll", "↓", KeyCode::Down));
        controls.push(("Page", "PgDn", KeyCode::PageDown));
    } else if mode || workflow {
        controls.push((
            if workflow { "Cancel" } else { "Close" },
            "Esc",
            KeyCode::Esc,
        ));
        if state.pending_keys().len() > 1
            || (workflow && (!state.pending_keys().is_empty() || state.workflow_has_parent()))
        {
            controls.push((
                "Back",
                if width < 80 { "BS" } else { "Backspace" },
                KeyCode::Backspace,
            ));
        }
        if workflow {
            if surface.workflow_panel().target_overflow() || surface.workflow_panel().details() {
                controls.push(("Details", "F2", KeyCode::F(2)));
            }
            if surface.workflow_panel().scroll() < surface.workflow_panel().max_scroll() {
                controls.push(("Scroll", "PgDn", KeyCode::PageDown));
            }
            if surface.workflow_panel().scroll() > 0 {
                controls.push(("Previous", "PgUp", KeyCode::PageUp));
            }
        } else if surface.key_hint_pages() > 1 {
            controls.push(("Page", "PgDn", KeyCode::PageDown));
        }
    } else {
        actions.extend(
            state
                .commands()
                .context_actions
                .clone()
                .into_iter()
                .map(|hint| (hint.title, hint.key, hint.op, hint.enabled)),
        );
        if actions.is_empty()
            || actions
                .iter()
                .all(|(_, _, op, _)| matches!(op, Op::OpenMenu(Menu::Push | Menu::Fetch)))
        {
            let transfers = std::mem::take(&mut actions);
            for (title, op) in [
                ("Search", Op::Search),
                ("Toggle", Op::ToggleSection),
                ("View", Op::ViewMenu),
                ("Group", Op::GroupMenu),
                ("Commands", Op::KeyMenu),
                ("Help", Op::OpenMenu(Menu::Help)),
            ] {
                let key = if op == Op::ToggleSection {
                    state
                        .config()
                        .bindings
                        .shortcut(&Op::CollapseNode)
                        .zip(state.config().bindings.shortcut(&Op::ExpandNode))
                        .map(|(left, right)| format!("{left}/{right}"))
                } else {
                    state.config().bindings.shortcut(&op)
                };
                if let Some(key) = key {
                    actions.push((title.into(), key, op, true));
                }
            }
            actions.extend(transfers);
        }
    }
    if !mode
        && !workflow
        && !input
        && !state.help_open()
        && state.pages().len() > 1
        && state.page().get_search_matcher().is_none()
    {
        controls.push(("Back", "Esc", KeyCode::Esc));
    }
    let search_active = state.page().get_search_matcher().is_some()
        && !state.help_open()
        && !mode
        && !input
        && !workflow
        && state
            .pending_menu()
            .as_ref()
            .is_none_or(|m| m.menu == Menu::Help);
    if !state.help_open()
        && !mode
        && !input
        && !workflow
        && state
            .pending_menu()
            .as_ref()
            .is_none_or(|m| m.menu == Menu::Help)
        && let Some(key) = state.config().bindings.shortcut(&Op::Quit)
    {
        actions.push((
            state.commands().get(&Op::Quit).label.clone(),
            key,
            Op::Quit,
            true,
        ));
    }
    if search_active {
        actions.splice(
            0..0,
            [
                ("Next".into(), "n".into(), Op::SearchNext, true),
                (
                    "Previous".into(),
                    "Shift+N".into(),
                    Op::SearchPrevious,
                    true,
                ),
                ("Cancel".into(), "Esc".into(), Op::SearchClear, true),
            ],
        );
    }
    let mut key_style = Style::from(&state.config().style.menu.key);
    key_style.add_modifier.insert(Modifier::BOLD);
    let description_style = Style::new();
    let mut x = 0;
    if search_active && available >= 8 {
        let badge = Style {
            fg: Some(key_style.bg.unwrap_or(Color::Black)),
            bg: Some(key_style.fg.unwrap_or(Color::Magenta)),
            add_modifier: Modifier::BOLD,
            ..Style::new()
        };
        term.queue_move_cursor(0, row)?;
        term.queue_print(" Search ", &badge)?;
        surface.footer_hits.push((0, 8, Op::SearchClear));
        x = 9;
    }
    if !mode
        && !input
        && !workflow
        && !state.help_open()
        && let Some(label) = state.page().block_badge()
    {
        let badge = format!(" {label} ");
        let badge_width = UnicodeWidthStr::width(badge.as_str()) as u16;
        if x + badge_width <= available {
            let mut style = Style::from(&state.config().style.active_block);
            style.fg = Style::from(&state.config().style.block_header).fg;
            style.add_modifier.insert(Modifier::BOLD);
            term.queue_move_cursor(x, row)?;
            term.queue_print(&badge, &style)?;
            x += badge_width + 1;
        }
    }
    if width < 12 {
        for (title, _, _) in &mut controls {
            *title = "";
        }
    }
    // Navigation controls synthesize real input events, preserving focus ownership.
    for (title, key, code) in controls {
        let label_width = (key.width() + title.width() + 1) as u16;
        if x + label_width > available {
            continue;
        }
        term.queue_move_cursor(x, row)?;
        term.queue_print(key, &key_style)?;
        term.queue_print(&format!(" {title}"), &description_style)?;
        surface
            .footer_key_hits
            .push((x, x + label_width, KeyModifiers::NONE, code));
        x += label_width + 2;
    }
    for (title, key, op, enabled) in actions {
        let key_width = UnicodeWidthStr::width(key.as_str()) as u16;
        let label_width = key_width + 1 + UnicodeWidthStr::width(title.as_str()) as u16;
        if x + label_width > available {
            continue;
        }
        term.queue_move_cursor(x, row)?;
        let mut key_style = key_style;
        let mut description_style = description_style;
        if !enabled {
            key_style.add_modifier.insert(Modifier::DIM);
            description_style.add_modifier.insert(Modifier::DIM);
        }
        term.queue_print(&key, &key_style)?;
        term.queue_print(&format!(" {title}"), &description_style)?;
        if enabled {
            surface.footer_hits.push((x, x + label_width, op));
        }
        x += label_width + 2;
    }
    term.queue_move_cursor(status_x, row)?;
    term.queue_print(
        super::clip(&status, status_width as usize),
        &Style::from(&state.config().style.separator),
    )?;
    if branch_width > 0 {
        let label = if let Some(info) = &state.repository_info().value {
            let counts = info.ahead_behind.map_or(String::new(), |(a, b)| {
                let mut label = String::new();
                if a > 0 {
                    label.push_str(&format!(" ↑{a}"));
                }
                if b > 0 {
                    label.push_str(&format!(" ↓{b}"));
                }
                label
            });
            format!("⎇ {}{counts}", info.label())
        } else if state.repository_info().error.is_some() {
            "Repository ?".into()
        } else {
            "Repository…".into()
        };
        let label = super::interaction_panel::middle_clip(&label, branch_width as usize);
        let left = width.saturating_sub(label.width() as u16);
        let mut style = Style::from(&state.config().style.branch);
        style.add_modifier.insert(Modifier::BOLD);
        term.queue_move_cursor(left, row)?;
        term.queue_print(&label, &style)?;
        surface.footer_hits.push((left, width, Op::FocusRepository));
    }
    Ok(())
}

/// The selected source side is operation scope, so it takes precedence over
/// layout/loading prose even when only a few terminal columns are available.
fn status_area(status: &str, layout: &str, width: u16) -> (String, u16) {
    let side = layout
        .rsplit_once(" · ")
        .map(|(_, side)| side)
        .filter(|side| matches!(*side, "Old" | "New"));
    let text = if let Some(side) = side {
        if status.is_empty() || status == layout || status.starts_with("Side-by-side") {
            side.to_string()
        } else {
            format!("{side} · {status}")
        }
    } else {
        status.to_string()
    };
    let reserved = (width / 3).min(30);
    let reserved = if side.is_some() {
        reserved.max(3).min(width)
    } else {
        reserved
    };
    (text, reserved)
}

#[cfg(test)]
mod tests {
    use super::status_area;

    #[test]
    fn active_side_survives_narrow_status_and_loading() {
        for width in [3, 9, 24, 80] {
            for side in ["Old", "New"] {
                let (status, reserved) = status_area(
                    "Refreshing file preview",
                    &format!("Side-by-side · {side}"),
                    width,
                );
                assert_eq!(&status[..3], side);
                assert!(reserved >= 3 && reserved <= width);
            }
        }
        assert_eq!(
            status_area("Side-by-side · Old · Wrap", "Side-by-side · Old", 24).0,
            "Old"
        );
    }
}
