//! Blame keeps attribution in a fixed gutter and source text in one continuous column.
use super::{UiTree, layout::opts, layout_span};
use crate::{
    config::style::Style,
    repository::blame::BlameCommit,
    utils::display::display_text,
    view_model::{
        document::item::{BlameFile, ItemData},
        page::PageViewModel,
    },
};
use unicode_width::UnicodeWidthStr;

struct Columns {
    hash: usize,
    author: usize,
    date: bool,
}
impl From<u16> for Columns {
    fn from(width: u16) -> Self {
        match width {
            120.. => Self {
                hash: 8,
                author: 18,
                date: true,
            },
            80.. => Self {
                hash: 8,
                author: 14,
                date: false,
            },
            56.. => Self {
                hash: 8,
                author: 10,
                date: false,
            },
            32.. => Self {
                hash: 0,
                author: 10,
                date: false,
            },
            20.. => Self {
                hash: 0,
                author: 6,
                date: false,
            },
            _ => Self {
                hash: 0,
                author: 0,
                date: false,
            },
        }
    }
}

pub(super) fn header<'a>(
    layout: &mut UiTree<'a>,
    page: &'a PageViewModel,
    file: &str,
    revision: &str,
) {
    let config = page.config();
    let base = Style::from(&config.style.sticky_header);
    layout.row_with(base, opts().fill_x().no_wrap(), |layout| {
        layout_span(
            layout,
            (
                format!(" Blame {file} @ {revision}").into(),
                base.patch(Style::from(&config.style.section_header)),
            ),
        );
    });
    layout.row_with(base, opts().fill_x().no_wrap(), |layout| {
        if let ItemData::BlameCodeLine { attribution, .. } = &page.get_selected_item().data {
            let worktree = is_worktree(attribution);
            let hash = if worktree {
                "Worktree"
            } else {
                super::clip(&attribution.oid, 8)
            };
            layout_span(
                layout,
                (
                    format!(" {hash}  ").into(),
                    base.patch(Style::from(&config.style.hash)),
                ),
            );
            let author = if worktree {
                "You".into()
            } else {
                readable(&attribution.author, page.size().0 as usize)
            };
            layout_span(
                layout,
                (author.into(), base.patch(Style::from(&config.style.author))),
            );
            let date = date(attribution);
            layout_span(
                layout,
                (
                    format!("  {date}  ").into(),
                    base.patch(Style::from(&config.style.age)),
                ),
            );
            let summary = if worktree {
                "Uncommitted changes".into()
            } else {
                readable(&attribution.summary, page.size().0 as usize)
            };
            layout_span(layout, (summary.into(), base));
        } else {
            layout_span(
                layout,
                (
                    " Select a line to inspect its author and commit".into(),
                    base,
                ),
            );
        }
    });
}

pub(super) fn row<'a>(
    layout: &mut UiTree<'a>,
    page: &'a PageViewModel,
    item: &'a ItemData,
    gutter: (String, Style),
    base: Style,
) {
    let ItemData::BlameCodeLine {
        attribution,
        blame_file,
        line_i,
        line_num,
        content,
        ..
    } = item
    else {
        return;
    };
    let columns = Columns::from(page.size().0);
    let config = page.config();
    let metadata = base.patch(Style::from(&config.style.blame.metadata));
    let code = base.patch(Style::from(&config.style.blame.code_line));
    layout.row_with(code, opts().fill_x().no_wrap(), |layout| {
        layout_span(layout, (gutter.0.into(), gutter.1));
        if columns.hash > 0 {
            let hash = if is_worktree(attribution) {
                "Worktree"
            } else {
                super::clip(&attribution.oid, columns.hash)
            };
            field(
                layout,
                hash,
                columns.hash,
                metadata.patch(Style::from(&config.style.hash)),
            );
            layout_span(layout, (" ".into(), metadata));
        }
        if columns.author > 0 {
            let author = if is_worktree(attribution) {
                "You"
            } else {
                &attribution.author
            };
            field(
                layout,
                author,
                columns.author,
                metadata.patch(Style::from(&config.style.author)),
            );
            if columns.date {
                layout_span(layout, (" ".into(), metadata));
                field(
                    layout,
                    &date(attribution),
                    10,
                    metadata.patch(Style::from(&config.style.age)),
                );
            }
            layout_span(
                layout,
                (
                    " │ ".into(),
                    base.patch(Style::from(&config.style.separator)),
                ),
            );
        }
        // Fixed width covers the 20,000-line source budget, so batches never
        // shift the source column as the number of loaded lines grows.
        layout_span(
            layout,
            (
                format!("{line_num:>5} ").into(),
                code.patch(Style::from(&config.style.blame.line_num)),
            ),
        );
        source(layout, blame_file, *line_i, content, code);
    });
}

pub(super) fn source<'a>(
    layout: &mut UiTree<'a>,
    file: &BlameFile,
    index: usize,
    content: &str,
    base: Style,
) {
    let text = content.trim_end_matches(['\n', '\r']);
    if let Some(highlights) = &file.highlights {
        for (range, style) in highlights.get_line_highlights(index) {
            let end = range.end.min(text.len());
            if range.start < end {
                layout_span(
                    layout,
                    (
                        text[range.start..end].replace('\t', "    ").into(),
                        base.patch(*style),
                    ),
                );
            }
        }
    } else {
        layout_span(layout, (text.replace('\t', "    ").into(), base));
    }
}

fn field<'a>(layout: &mut UiTree<'a>, text: &str, width: usize, style: Style) {
    let text = readable(text, width + 1);
    let clipped = super::item::truncate(&text, width);
    let padding = width.saturating_sub(clipped.width());
    layout_span(
        layout,
        (format!("{clipped}{}", " ".repeat(padding)).into(), style),
    );
}

fn readable(text: &str, width: usize) -> String {
    display_text(super::clip(text, width))
}

fn is_worktree(commit: &BlameCommit) -> bool {
    commit.oid.bytes().all(|ch| ch == b'0')
}

fn date(commit: &BlameCommit) -> String {
    if is_worktree(commit) {
        return "—".into();
    }
    chrono::DateTime::from_timestamp(commit.authored_at, 0)
        .map(|time| time.format("%Y-%m-%d").to_string())
        .unwrap_or_else(|| "—".into())
}
