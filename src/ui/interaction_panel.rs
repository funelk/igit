//! Bottom-attached overlays. Layout adapts independently to terminal columns and rows.
use super::panel_layout::{self, Entry, Section};
use crate::{
    Result,
    config::style::{Color, Modifier, Style},
    ops::command::Op,
    ops::command::bindings::format_key,
    ui::term::TermBackend,
    view_model::TuiViewModel,
};
use unicode_width::UnicodeWidthStr;

const CONTENT_WIDTH: u16 = 108;

pub(crate) fn render(
    term: &mut TermBackend,
    state: &TuiViewModel,
    surface: &mut super::FrameState,
    width: u16,
    bottom: u16,
) -> Result<()> {
    let previous_key = surface.key_hint_hits().first().map(|h| (h.3, h.4));
    let resized = surface.key_hint_bounds().is_some_and(|b| b.2 != width)
        || surface
            .previous_frame()
            .as_ref()
            .is_some_and(|f| f.height != bottom + u16::from(state.config().general.status_bar));
    surface.key_hint_hits.clear();
    surface.workflow_panel.hits.clear();
    surface.key_hint_bounds = None;
    surface.key_hint_pages = 1;
    if !state.config().general.legacy_ui
        && (state.picker().is_some() || state.prompt().state.focused)
    {
        return render_input(term, state, surface, width, bottom);
    }
    if width < 8 || bottom < 3 || (state.pending_keys().is_empty() && !state.workflow_panel_open())
    {
        return Ok(());
    }
    if state.workflow_panel_open() {
        return render_workflow(term, state, surface, width, bottom);
    }

    let hints = super::command_panel::hints(state);
    let mut sections = vec![];
    for section in super::command_panel::CommandSection::ALL {
        let title = section.label();
        let entries = hints
            .iter()
            .enumerate()
            .filter(|(_, h)| h.section == section)
            .map(|(i, h)| Entry {
                id: 100 + i,
                key: format_key(h.key.0, h.key.1),
                label: format!("{}{}", h.label, if h.group { " ›" } else { "" }),
                op: None,
                key_event: Some(h.key),
                enabled: h.enabled,
                selected: h.selected,
            })
            .collect::<Vec<_>>();
        if !entries.is_empty() {
            let title = if section == super::command_panel::CommandSection::Groups
                && state
                    .config()
                    .bindings
                    .mode_for_prefix(state.pending_keys())
                    == Some(Op::GroupMenu)
            {
                ""
            } else {
                title
            };
            sections.push(Section { title, entries });
        }
    }
    let content_width = width.saturating_sub(2).min(CONTENT_WIDTH);
    let columns = if width >= 120 {
        3
    } else if width >= 80 {
        2
    } else {
        1
    };
    let rows = panel_layout::sections(&sections, columns, content_width);
    let page_rows = (bottom / 2).max(3).min(bottom - 2) as usize;
    let ranges = panel_layout::pages(&rows, page_rows);
    let pages = ranges.len();
    if resized
        && let Some(key) = previous_key
        && let Some(index) = rows.iter().position(|r| {
            r.cells
                .iter()
                .any(|c| c.entry.as_ref().is_some_and(|e| e.key_event == Some(key)))
        })
    {
        surface.key_hint_page = ranges
            .iter()
            .position(|range| range.contains(&index))
            .unwrap_or(0);
    }
    surface.key_hint_pages = pages;
    surface.key_hint_page = surface.key_hint_page().min(pages - 1);
    let visible = &rows[ranges[surface.key_hint_page()].clone()];
    let y = bottom - visible.len() as u16 - 2;
    let kind = match state
        .config()
        .bindings
        .mode_for_prefix(state.pending_keys())
    {
        Some(Op::ViewMenu) => "View",
        Some(Op::GroupMenu) => "Group",
        _ => "Commands",
    };
    let prefix = state
        .pending_keys()
        .iter()
        .map(|&(m, k)| format_key(m, k))
        .collect::<Vec<_>>()
        .join(" ");
    let scope = if kind == "View" || kind == "Group" {
        format!(" · {}", state.page().current_group_name())
    } else {
        String::new()
    };
    frame(
        term,
        state,
        surface,
        width,
        y,
        bottom,
        &format!(" {kind}{scope} · {prefix} "),
    )?;
    let heading = heading(state);
    let key_style = Style::from(&state.config().style.menu.key);
    for (index, row) in visible.iter().enumerate() {
        let top = y + 1 + index as u16;
        for cell in &row.cells {
            panel_layout::paint_cell(term, cell, top, heading, key_style)?;
            if let Some(entry) = &cell.entry
                && entry.enabled
                && let Some(key) = entry.key_event
            {
                surface.key_hint_hits.push((
                    cell.x + 1,
                    cell.x
                        + 1
                        + (cell.key.width() + cell.text.width()).min(cell.width as usize) as u16,
                    top,
                    key.0,
                    key.1,
                ));
            }
        }
    }
    let position = if pages > 1 {
        format!(" {}/{} ", surface.key_hint_page() + 1, pages)
    } else {
        String::new()
    };
    bottom_label(term, state, surface, width, bottom, &position)
}

fn heading(state: &TuiViewModel) -> Style {
    let mut style = Style::from(&state.config().style.menu.heading);
    style.add_modifier.insert(Modifier::BOLD);
    style
}

fn frame(
    term: &mut TermBackend,
    state: &TuiViewModel,
    surface: &mut super::FrameState,
    width: u16,
    y: u16,
    bottom: u16,
    title: &str,
) -> Result<()> {
    let border = Style {
        fg: Some(Color::Gray),
        ..Style::new()
    };
    surface.key_hint_bounds = Some((0, y, width, bottom - y));
    for row in y..bottom {
        term.queue_move_cursor(0, row)?;
        term.queue_print(&" ".repeat(width as usize), &Style::new())?;
        term.queue_move_cursor(0, row)?;
        term.queue_print("│", &border)?;
        term.queue_move_cursor(width - 1, row)?;
        term.queue_print("│", &border)?;
    }
    for (row, left, right) in [(y, "╭", "╮"), (bottom - 1, "╰", "╯")] {
        term.queue_move_cursor(0, row)?;
        term.queue_print(
            &format!("{left}{}{right}", "─".repeat(width as usize - 2)),
            &border,
        )?;
    }
    term.queue_move_cursor(1, y)?;
    term.queue_print(super::clip(title, width as usize - 2), &heading(state))
}

fn bottom_label(
    term: &mut TermBackend,
    state: &TuiViewModel,
    surface: &super::FrameState,
    width: u16,
    bottom: u16,
    label: &str,
) -> Result<()> {
    let label = if state.config().general.status_bar {
        label.into()
    } else {
        let close = if state.workflow_panel_open() {
            "Cancel"
        } else {
            "Close"
        };
        let details = if state.workflow_panel_open() && surface.workflow_panel().target_overflow() {
            " · F2 Details"
        } else {
            ""
        };
        format!(" Esc {close}{details} · Backspace Back · PgUp/PgDn · {label}")
    };
    term.queue_move_cursor(1, bottom - 1)?;
    term.queue_print(
        super::clip(&label, width as usize - 2),
        &Style::from(&state.config().style.separator),
    )
}

fn render_workflow(
    term: &mut TermBackend,
    state: &TuiViewModel,
    surface: &mut super::FrameState,
    width: u16,
    bottom: u16,
) -> Result<()> {
    let mut sections = super::workflow_panel::sections(state);
    let summaries = super::workflow_panel::target_lines(state);
    let summary = summaries.join(" · ");
    let selected = super::workflow_panel::selected_arguments(state);
    let content_width = width.saturating_sub(2).min(CONTENT_WIDTH);
    let natural = sections.iter().map(Section::natural_width).sum::<usize>() + 4;
    let columns = if width >= 120 || (width >= 80 && natural <= content_width as usize) {
        2
    } else {
        1
    };
    if surface.workflow_panel().details() {
        sections.insert(
            0,
            Section {
                title: "Target details",
                entries: vec![Entry {
                    id: 9000,
                    key: String::new(),
                    label: format!("{summary} · {selected}"),
                    op: None,
                    key_event: None,
                    enabled: true,
                    selected: false,
                }],
            },
        );
    }
    // Details are full-width; the Actions/Arguments form keeps its own columns.
    let rows = if surface.workflow_panel().details() {
        let mut rows = panel_layout::sections(&sections[..1], 1, content_width);
        rows.extend(panel_layout::sections(
            &sections[1..],
            columns,
            content_width,
        ));
        rows
    } else {
        panel_layout::sections(&sections, columns, content_width)
    };
    let summary_rows = if bottom >= 8 {
        summaries.len() as u16
    } else if bottom >= 6 {
        1
    } else {
        0
    };
    let pin_selected = bottom >= 5
        && state.pending_menu().as_ref().unwrap().menu != crate::ops::command::Menu::Repository;
    let summary_gap = u16::from(bottom >= 18 && summary_rows > 0);
    let overhead = 2 + summary_rows + summary_gap + u16::from(pin_selected);
    let budget = if bottom >= 29 { bottom / 2 } else { bottom };
    let visible_rows = budget.saturating_sub(overhead).max(1) as usize;
    let height = rows.len().max(1).min(visible_rows) as u16 + overhead;
    let max_scroll = rows.len().saturating_sub(visible_rows);
    let viewport = &mut surface.workflow_panel;
    if viewport.width != width
        && let Some(anchor) = viewport.anchor
        && let Some(offset) = rows.iter().position(|r| r.id == anchor)
    {
        viewport.scroll = offset;
    }
    viewport.width = width;
    viewport.scroll = viewport.scroll.min(max_scroll);
    viewport.max_scroll = max_scroll;
    viewport.visible_rows = visible_rows;
    viewport.target_overflow = summaries
        .iter()
        .any(|line| line.width() > content_width as usize)
        || summary_rows < summaries.len() as u16
        || selected.width() > content_width as usize;
    let start = viewport.scroll;
    viewport.anchor = rows.get(start).map(|r| r.id);
    let y = bottom - height;
    let title = format!(" {} ", state.pending_menu().as_ref().unwrap().menu);
    frame(term, state, surface, width, y, bottom, &title)?;
    let mut top = y + 1;
    for line in summaries.iter().take(summary_rows as usize) {
        term.queue_move_cursor(1, top)?;
        term.queue_print(&middle_clip(line, content_width as usize), &Style::new())?;
        top += 1;
    }
    top += summary_gap;
    let heading = heading(state);
    let key_style = Style::from(&state.config().style.menu.key);
    for (index, row) in rows.iter().skip(start).take(visible_rows).enumerate() {
        let row_y = top + index as u16;
        for cell in &row.cells {
            panel_layout::paint_cell(term, cell, row_y, heading, key_style)?;
            if let Some(entry) = &cell.entry
                && let Some(op) = &entry.op
            {
                // A click selects the complete configured action, independent of an incomplete prefix.
                surface.workflow_panel.hits.push((
                    cell.x + 1,
                    cell.x
                        + 1
                        + (cell.key.width() + cell.text.width()).min(cell.width as usize) as u16,
                    row_y,
                    op.clone(),
                ));
            }
        }
    }
    if pin_selected {
        term.queue_move_cursor(1, bottom - 2)?;
        let mut style = heading;
        if selected.contains("--force") {
            style.fg = Some(Color::Yellow);
        }
        term.queue_print(super::clip(&selected, content_width as usize), &style)?;
    }
    let position = if max_scroll > 0 {
        format!(
            " {}–{}/{} ",
            start + 1,
            (start + visible_rows).min(rows.len()),
            rows.len()
        )
    } else {
        String::new()
    };
    bottom_label(term, state, surface, width, bottom, &position)
}

pub(super) fn middle_clip(text: &str, width: usize) -> String {
    use unicode_segmentation::UnicodeSegmentation;
    if text.width() <= width {
        return text.into();
    }
    if width <= 1 {
        return "…".repeat(width);
    }
    let left = super::clip(text, (width - 1) / 2);
    let mut right = String::new();
    for glyph in text.graphemes(true).rev() {
        if right.width() + glyph.width() > width - 1 - left.width() {
            break;
        }
        right.insert_str(0, glyph);
    }
    format!("{left}…{right}")
}

/// Reuse input editors in an independent layout, then composite over the document.
fn render_input(
    term: &mut TermBackend,
    state: &TuiViewModel,
    surface: &mut super::FrameState,
    width: u16,
    bottom: u16,
) -> Result<()> {
    if width < 3 || bottom < 3 {
        return Ok(());
    }
    let inner_width = width - 2;
    let mut layout = super::UiTree::new();
    let title = if let Some(picker) = state.picker() {
        super::picker::layout_picker_rows(
            &mut layout,
            picker,
            state.config(),
            inner_width as usize,
            bottom.saturating_sub(4).clamp(1, 10) as usize,
        );
        "Select"
    } else {
        super::layout_prompt(&mut layout, state, inner_width as usize);
        if state
            .prompt()
            .data
            .as_ref()
            .is_some_and(|p| p.kind == crate::view_model::prompt::PromptKind::Confirmation)
        {
            "Confirm"
        } else {
            "Input"
        }
    };
    let computed = layout.compute([inner_width, u16::MAX]);
    let height = computed
        .iter()
        .map(|i| i.pos[1].saturating_add(i.size[1]))
        .max()
        .unwrap_or(0)
        .min(bottom - 1);
    let mut items = computed
        .iter()
        .filter(|i| i.pos[1] < height)
        .collect::<Vec<_>>();
    items.sort_by_key(|i| [i.pos[1], i.pos[0]]);
    let mut layer = TermBackend::Test {
        buffer: crate::ui::term::FrameBuffer::new(inner_width, height),
        events: vec![],
    };
    super::print_spans(
        &mut layer,
        (inner_width, height),
        items,
        &super::Highlight {
            matches: vec![],
            style: Style::new(),
        },
    )?;
    let top = bottom - height - 1;
    frame(
        term,
        state,
        surface,
        width,
        top,
        bottom,
        &format!(" {title} "),
    )?;
    if let (
        TermBackend::Test { buffer: source, .. },
        TermBackend::Test {
            buffer: destination,
            ..
        },
    ) = (&layer, term)
    {
        // The reused editor's first separator becomes the shared rounded heading.
        for row in 1..height {
            let source_start = row as usize * inner_width as usize;
            let destination_start = (top + row) as usize * width as usize + 1;
            destination.cells[destination_start..destination_start + inner_width as usize]
                .clone_from_slice(&source.cells[source_start..source_start + inner_width as usize]);
        }
    }
    Ok(())
}
