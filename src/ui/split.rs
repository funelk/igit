//! Terminal layout for paired diff lines. Source pairing stays in the page model.
use crate::{
    config::style::Style,
    ui::{UiTree, layout::opts, layout_span},
    view_model::document::Item,
    view_model::document::item::ItemData,
    view_model::page::{
        ItemView, PageViewModel,
        split::{Row, split_width},
    },
};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;
type Spans = Vec<(String, Style)>;
fn pane(
    item: Option<&Item>,
    number: Option<u32>,
    width: usize,
    page: &PageViewModel,
    selected: bool,
) -> Vec<Spans> {
    let style = &page.config().style;
    let Some(item) = item else {
        return vec![vec![(" ".repeat(width), Style::new())]];
    };
    let ItemData::HunkLine {
        diff,
        file_i,
        hunk_i,
        line_i,
        line_range,
        ..
    } = &item.data
    else {
        unreachable!()
    };
    let text = &diff.hunk_content(*file_i, *hunk_i)[line_range.clone()];
    let mut bg = if text.starts_with('-') {
        Style::from(&style.diff_highlight.line_old)
    } else if text.starts_with('+') {
        Style::from(&style.diff_highlight.line_new)
    } else {
        Style::new()
    };
    if selected {
        bg = bg.patch(Style::from(&style.active_block));
    }
    let number = number
        .map(|n| format!("{n:>5} "))
        .unwrap_or_else(|| "      ".into());
    let mut spans = vec![(number, bg.patch(Style::from(&style.hunk_header)))];
    let highlights = if let Some(prepared) = diff.syntax.prepared() {
        prepared.get(&(*file_i, *hunk_i)).cloned()
    } else {
        Some(crate::view_model::syntax::highlight_hunk(
            page.config(),
            diff,
            *file_i,
            *hunk_i,
        ))
    };
    if let Some(highlights) = highlights {
        spans.extend(
            highlights
                .get_line_highlights(*line_i)
                .iter()
                .map(|(range, tint)| {
                    (
                        crate::utils::display::display_text(
                            &text[range.clone()].replace('\t', "    "),
                        ),
                        bg.patch(*tint),
                    )
                }),
        );
    } else {
        spans.push((
            crate::utils::display::display_text(&text.replace('\t', "    ")),
            bg,
        ));
    }
    fit_spans(spans, width, page.wrap_lines, bg)
}

/// Crop/wrap graphemes at pane boundaries before composing the physical row.
/// Mutations continue to use the untouched original item and byte range.
fn fit_spans(spans: Spans, width: usize, wrap: bool, bg: Style) -> Vec<Spans> {
    if width == 0 {
        return vec![vec![]];
    }
    let mut rows: Vec<Spans> = vec![vec![]];
    let mut used = 0;
    for (text, style) in spans {
        for grapheme in text.graphemes(true) {
            let w = UnicodeWidthStr::width(grapheme);
            if used + w > width {
                if !wrap {
                    // Reserve one cell for the ellipsis without splitting UTF-8.
                    while used >= width {
                        let (last, _) = rows.last_mut().unwrap().last_mut().unwrap();
                        let (at, grapheme) = last.grapheme_indices(true).next_back().unwrap();
                        used -= UnicodeWidthStr::width(grapheme);
                        last.truncate(at);
                        if last.is_empty() {
                            rows.last_mut().unwrap().pop();
                        }
                    }
                    rows.last_mut()
                        .unwrap()
                        .push((" ".repeat(width - used - 1), bg));
                    rows.last_mut().unwrap().push(("…".into(), style));
                    return rows;
                }
                rows.last_mut()
                    .unwrap()
                    .push((" ".repeat(width - used), bg));
                rows.push(vec![]);
                used = 0;
            }
            if w > width {
                continue;
            }
            let row = rows.last_mut().unwrap();
            if let Some((text, last_style)) = row.last_mut()
                && *last_style == style
            {
                text.push_str(grapheme);
            } else {
                row.push((grapheme.to_string(), style));
            }
            used += w;
        }
    }
    rows.last_mut()
        .unwrap()
        .push((" ".repeat(width - used), bg));
    rows
}

pub(crate) fn layout_row<'a>(
    layout: &mut UiTree<'a>,
    page: &PageViewModel,
    row: &Row,
    view: &ItemView,
    hide_cursor: bool,
) {
    let (left_width, right_width) = split_width(page.size().0);
    let selected = page.cursor_index() == view.item_index && page.has_selection() && !hide_cursor;
    let active_new = row.target(page.prefers_new_side()).is_some_and(|target| {
        row.new
            .as_deref()
            .is_some_and(|new| std::ptr::eq(target, new))
    });
    let left = pane(
        row.old.as_deref(),
        row.old_number,
        left_width as usize,
        page,
        selected && !active_new,
    );
    let right = pane(
        row.new.as_deref(),
        row.new_number,
        right_width as usize,
        page,
        selected && active_new,
    );
    let count = left.len().max(right.len());
    let last_block = if let ItemData::ChangeBlock {
        diff,
        file_i,
        block,
    } = &page.get_selected_item().data
    {
        [row.old.as_deref(), row.new.as_deref()].into_iter().flatten().any(|item| matches!(&item.data, ItemData::HunkLine { diff: source, file_i: file, hunk_i, line_i, .. } if std::rc::Rc::ptr_eq(source, diff) && file == file_i && *hunk_i == block.hunk && *line_i + 1 == block.lines.end))
    } else {
        false
    };
    layout.col(opts().fill_x(), |layout| {
        for visual in 0..count {
            layout.row(opts().fill_x().no_wrap(), |layout| {
                let glyph = if view.highlighted && !hide_cursor {
                    if last_block && visual + 1 == count {
                        "╰"
                    } else {
                        "│"
                    }
                } else {
                    " "
                };
                layout_span(
                    layout,
                    (glyph.into(), Style::from(&page.config().style.cursor)),
                );
                for (side, width) in [(&left, left_width), (&right, right_width)] {
                    if std::ptr::eq(side, &right) {
                        layout_span(
                            layout,
                            ("│".into(), Style::from(&page.config().style.hunk_header)),
                        );
                    }
                    if let Some(spans) = side.get(visual) {
                        for (text, tint) in spans {
                            layout_span(layout, (text.clone().into(), *tint));
                        }
                    } else {
                        layout_span(layout, (" ".repeat(width as usize).into(), Style::new()));
                    }
                }
            });
        }
    });
}

pub(crate) fn layout_labels<'a>(layout: &mut UiTree<'a>, page: &PageViewModel, item: &Item) {
    let ItemData::Hunk { diff, .. } = &item.data else {
        return;
    };
    let (old, new) = match diff.diff_type {
        crate::repository::diff::DiffType::WorkdirToIndex => ("Old · Index", "New · Worktree"),
        crate::repository::diff::DiffType::IndexToTree => ("Old · HEAD", "New · Index"),
        crate::repository::diff::DiffType::TreeToTree => ("Old", "New"),
    };
    let (left, right) = split_width(page.size().0);
    let style = Style::from(&page.config().style.hunk_header);
    layout.row(opts().fill_x().no_wrap(), |layout| {
        layout_span(layout, (" ".into(), style));
        for (i, (label, width)) in [(old, left), (new, right)].into_iter().enumerate() {
            if i > 0 {
                layout_span(layout, ("│".into(), style));
            }
            for (text, tint) in fit_spans(vec![(label.into(), style)], width as usize, false, style)
                .pop()
                .unwrap()
            {
                layout_span(layout, (text.into(), tint));
            }
        }
    });
}
