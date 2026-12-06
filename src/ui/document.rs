//! Read-only rendering of a page's document. Layout is also used for viewport measurement.
use super::split;
use crate::{
    config::StyleConfig,
    config::style::Style,
    ui::{self, UiTree, layout::opts, layout_span},
    view_model::document::Item,
    view_model::document::item::ItemData,
    view_model::page::{ItemView, PageViewModel},
};
use std::borrow::Cow;
pub(crate) fn layout_page<'a>(layout: &mut UiTree<'a>, page: &'a PageViewModel, hide_cursor: bool) {
    layout.col(opts().fill_x(), |layout| {
        for view in page.item_views() {
            layout_item(layout, page, hide_cursor, view);
        }
    });
}

pub(crate) fn layout_item<'a>(
    layout: &mut UiTree<'a>,
    page: &'a PageViewModel,
    hide_cursor: bool,
    line: ItemView,
) {
    if let ItemData::SplitLine(row) = &page.document()[line.item_index].data {
        split::layout_row(layout, page, row, &line, hide_cursor);
        return;
    }
    let style = &page.config().style;
    let is_line_sel = page.cursor_index() == line.item_index;

    let area_sel = area_selection_highlight(style, &line);
    let line_sel = line_selection_highlight(style, &line, is_line_sel);
    let mut bg = area_sel.patch(line_sel);
    let item = &page.document()[line.item_index];
    if is_line_sel && matches!(item.data, ItemData::ChangeBlock { .. }) {
        bg = bg.patch(Style::from(&style.active_block));
    }
    if !page.config().general.legacy_ui {
        match &item.data {
            ItemData::Header(crate::view_model::document::item::SectionHeader::Blame(
                file,
                revision,
            )) => {
                super::blame::header(layout, page, file, revision);
                return;
            }
            ItemData::BlameCodeLine { .. } => {
                let gutter = if !hide_cursor && line.highlighted {
                    block_gutter(page, line.item_index, style, is_line_sel, bg)
                } else {
                    (" ".into(), Style::new())
                };
                super::blame::row(
                    layout,
                    page,
                    &item.data,
                    (gutter.0.into_owned(), gutter.1),
                    bg,
                );
                return;
            }
            _ => (),
        }
    }
    if !page.config().general.legacy_ui
        && let ItemData::HunkLine {
            diff,
            file_i,
            hunk_i,
            line_range,
            ..
        } = &item.data
    {
        let content = &diff.hunk_content(*file_i, *hunk_i)[line_range.clone()];
        if content.starts_with('+') {
            bg = bg.patch(Style::from(&style.diff_highlight.line_new));
        } else if content.starts_with('-') {
            bg = bg.patch(Style::from(&style.diff_highlight.line_old));
        }
    }

    if page.wrap_lines
        && !page.config().general.legacy_ui
        && matches!(
            item.data,
            ItemData::HunkLine { .. } | ItemData::UntrackedLine { .. }
        )
    {
        layout.row_with(bg, opts().fill_x().no_wrap(), |layout| {
            let gutter = if !hide_cursor && line.highlighted {
                block_gutter(page, line.item_index, style, is_line_sel, bg)
            } else {
                (" ".into(), Style::new())
            };
            layout_span(layout, gutter);
            layout_line_numbers(layout, page, item, bg, is_line_sel);
            layout.row_with(bg, opts().fill_x().wrap(), |layout| {
                ui::item::layout_item(layout, item, page.config(), bg)
            });
        });
        return;
    }
    let row_opts = if !page.config().general.legacy_ui
        && matches!(&item.data, ItemData::Commit { graph, .. } if !graph.is_empty())
    {
        opts().fill_x().no_wrap()
    } else {
        ui::item::row_opts(page.config())
    };
    layout.row_with(bg, row_opts, |layout| {
        let gutter_char = if !hide_cursor && line.highlighted {
            block_gutter(page, line.item_index, style, is_line_sel, bg)
        } else {
            (" ".into(), Style::new())
        };

        layout_span(layout, gutter_char);

        let item = &page.document()[line.item_index];
        if !page.config().general.legacy_ui {
            // Tree depth describes headers and block ownership, not source
            // columns. Changed lines live one level below context lines; using
            // that depth here shifts their coordinates and code horizontally.
            if !matches!(
                item.data,
                ItemData::HunkLine { .. } | ItemData::UntrackedLine { .. }
            ) && page.tree_at(line.item_index)
            {
                layout_span(layout, ("  ".repeat(item.depth).into(), bg));
            }
            if item.data.is_section() {
                layout_span(
                    layout,
                    (
                        (if page.is_collapsed(item) {
                            "▸ "
                        } else {
                            "▾ "
                        })
                        .into(),
                        bg,
                    ),
                );
            }
        }
        layout_line_numbers(layout, page, item, bg, is_line_sel);
        ui::item::layout_item(layout, item, page.config(), bg);

        // Add ellipsis indicator for collapsed sections
        if page.is_collapsed(item) {
            layout_span(layout, ("…".into(), bg));
        }
    });
    if page.side_by_side && !page.is_collapsed(item) && matches!(item.data, ItemData::Hunk { .. }) {
        split::layout_labels(layout, page, item);
    }
}

/// A fixed sibling of the code container: wrapped continuations keep an empty
/// gutter and never inherit fabricated source coordinates.
fn layout_line_numbers(
    layout: &mut UiTree<'_>,
    page: &PageViewModel,
    item: &Item,
    bg: Style,
    selected: bool,
) {
    if let ItemData::UntrackedLine { line_i, .. } = &item.data {
        layout.row(opts().no_wrap(), |layout| {
            layout_span(
                layout,
                (
                    format!("{:>5} │ ", line_i + 1).into(),
                    bg.patch(Style::from(&page.config().style.separator)),
                ),
            );
        });
        return;
    }
    if !page.line_numbers || page.config().general.legacy_ui {
        return;
    }
    let ItemData::HunkLine { numbers, .. } = &item.data else {
        return;
    };
    let width = numbers.width;
    let old = numbers.old.map(|n| n.to_string()).unwrap_or_default();
    let new = numbers.new.map(|n| n.to_string()).unwrap_or_default();
    let tint = if selected {
        bg.patch(Style::from(&page.config().style.hunk_header))
            .patch(Style {
                add_modifier: crate::config::style::Modifier::BOLD,
                ..Style::new()
            })
    } else {
        bg.patch(Style {
            fg: Some(crate::config::style::Color::DarkGray),
            ..Style::new()
        })
    };
    layout.row(opts().no_wrap(), |layout| {
        layout_span(
            layout,
            (format!("{old:>width$} {new:>width$} │ ").into(), tint),
        );
    });
}

fn block_gutter<'a>(
    page: &PageViewModel,
    index: usize,
    style: &'a StyleConfig,
    selected: bool,
    bg: Style,
) -> (Cow<'a, str>, Style) {
    if let ItemData::ChangeBlock {
        diff,
        file_i,
        block,
    } = &page.get_selected_item().data
    {
        let glyph = match &page.document()[index].data {
            ItemData::ChangeBlock { .. } if index == page.cursor_index() => Some("╭"),
            ItemData::HunkLine {
                diff: source,
                file_i: file,
                hunk_i,
                line_i,
                ..
            } if std::rc::Rc::ptr_eq(source, diff)
                && file == file_i
                && *hunk_i == block.hunk
                && block.lines.contains(line_i) =>
            {
                Some(if *line_i + 1 == block.lines.end {
                    "╰"
                } else {
                    "│"
                })
            }
            _ => None,
        };
        if let Some(glyph) = glyph {
            return (glyph.into(), bg.patch(Style::from(&style.cursor)));
        }
    }
    gutter_char(style, selected, bg)
}

fn gutter_char<'a>(style: &'a StyleConfig, is_line_sel: bool, bg: Style) -> (Cow<'a, str>, Style) {
    if is_line_sel {
        (
            style.cursor.symbol.to_string().into(),
            bg.patch(Style::from(&style.cursor)),
        )
    } else {
        (
            style.selection_bar.symbol.to_string().into(),
            bg.patch(Style::from(&style.selection_bar)),
        )
    }
}

fn line_selection_highlight(style: &StyleConfig, line: &ItemView, selected_line: bool) -> Style {
    if line.highlighted && selected_line {
        Style::from(&style.selection_line)
    } else {
        Style::new()
    }
}

fn area_selection_highlight(style: &StyleConfig, line: &ItemView) -> Style {
    if line.highlighted {
        Style::from(&style.selection_area)
    } else {
        Style::new()
    }
}

/// Uses the exact drawing algorithm for lazy viewport measurement and search.
pub(crate) struct TerminalDocumentLayout;
impl crate::view_model::page::DocumentLayout for TerminalDocumentLayout {
    fn height(&self, page: &PageViewModel, item_i: usize) -> u16 {
        let mut layout = crate::ui::layout::LayoutTree::new();
        let view = ItemView {
            item_index: item_i,
            highlighted: false,
        };
        crate::ui::document::layout_item(&mut layout, page, false, view);

        layout
            .compute([
                page.size().0,
                if page.wrap_lines && !page.config().general.legacy_ui {
                    u16::MAX
                } else {
                    page.size().1
                },
            ])
            .iter()
            .map(|item| item.pos[1] + item.size[1])
            .max()
            .unwrap_or(0)
    }

    fn matches(&self, page: &PageViewModel, item_i: usize, matcher: &regex::Regex) -> bool {
        let mut layout = UiTree::new();
        let view = ItemView {
            item_index: item_i,
            highlighted: false,
        };
        crate::ui::document::layout_item(&mut layout, page, false, view);

        let mut run_text = crate::ui::text_run::RunText::default();

        layout
            .leaf_runs()
            .any(|run| matcher.is_match(run_text.read(run.map(|(leaf, span)| (leaf, span.text())))))
    }
}
