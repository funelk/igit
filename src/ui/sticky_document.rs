//! Render the viewport projection without changing source coordinates or patches.
use super::{
    Highlight, Result, Style, TermBackend, TuiViewModel, UiTree, document, layout_span, opts,
    print_spans, search_matches,
};
use crate::view_model::page::ItemView;

pub(super) fn render(term: &mut TermBackend, state: &TuiViewModel, size: (u16, u16)) -> Result<()> {
    let page = state.page();
    let rows: Vec<_> = page.viewport_rows().collect();
    let mut layout = UiTree::new();
    let mut placements = Vec::new();
    let caption = page.sticky_commit_caption();
    for ((position, &(index, row)), view) in rows.iter().enumerate().zip(page.item_views()) {
        let start = layout.node_count();
        if index == 0
            && row == 0
            && let Some(caption) = caption.as_ref()
        {
            let surface = Style::from(&state.config().style.sticky_header);
            layout.row_with(surface, opts().fill_x().no_wrap(), |layout| {
                layout_span(
                    layout,
                    (
                        caption.as_str().into(),
                        surface.patch(Style::from(&state.config().style.section_header)),
                    ),
                );
            });
        } else {
            document::layout_item(
                &mut layout,
                page,
                state.picker().is_some(),
                ItemView {
                    item_index: index,
                    highlighted: view.highlighted,
                },
            );
        }
        let end = layout.node_count();
        let skip = if index == page.scroll_anchor() {
            page.wrapped_offset()
        } else {
            0
        };
        let limit = rows
            .get(position + 1)
            .map_or(size.1 as usize, |&(_, at)| at)
            .min(size.1 as usize);
        placements.push((start..end, row, skip, limit));
    }
    let highlight = Highlight {
        matches: search_matches(&layout, state, 0..layout.node_count()),
        style: Style::from(&state.config().style.search_match),
    };
    let computed = layout.compute([size.0, u16::MAX]);
    let mut items = Vec::new();
    let mut nodes = computed.iter().peekable();
    for (range, target, skip, limit) in placements {
        let mut group = Vec::new();
        while nodes.peek().is_some_and(|item| item.index < range.end) {
            let item = nodes.next().unwrap();
            if range.contains(&item.index) {
                group.push(item);
            }
        }
        let origin = group
            .iter()
            .map(|item| item.pos[1] as usize)
            .min()
            .unwrap_or(0);
        for mut item in group {
            let from = (item.pos[1] as usize).max(origin + skip);
            let to = (item.pos[1] as usize + item.size[1] as usize)
                .min(origin + skip + limit.saturating_sub(target));
            if from >= to {
                continue;
            }
            item.pos[1] = (target + from - origin - skip) as u16;
            item.size[1] = (to - from) as u16;
            items.push(item);
        }
    }
    items.sort_by_key(|item| [item.pos[1], item.pos[0]]);
    print_spans(term, size, items, &highlight)?;
    // Continuation and active-block gutter positions use this same projection.
    if page.wrap_lines {
        for row in page.continuation_rows(size.1 as usize) {
            term.queue_move_cursor(0, row as u16)?;
            let mut style = Style::from(&state.config().style.separator);
            if let TermBackend::Test { buffer, .. } = term {
                style.bg = Some(buffer.cells[row * buffer.width as usize].bg);
            }
            term.queue_print("↪", &style)?;
        }
        for (row, glyph) in page.wrapped_block_gutters(size.1 as usize) {
            term.queue_move_cursor(0, row as u16)?;
            let mut style = Style::from(&state.config().style.active_block);
            if let TermBackend::Test { buffer, .. } = term {
                style.bg = Some(buffer.cells[row * buffer.width as usize].bg);
            }
            term.queue_print(glyph, &style)?;
        }
    }
    Ok(())
}
