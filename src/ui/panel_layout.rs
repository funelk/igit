//! Terminal-column layout shared by command directories and workflow forms.
use crate::{
    Result,
    config::style::{Modifier, Style},
    ops::command::Op,
    ui::term::TermBackend,
};
use crossterm::event::{KeyCode, KeyModifiers};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

#[derive(Clone)]
pub(super) struct Entry {
    pub id: usize,
    pub key: String,
    pub label: String,
    pub op: Option<Op>,
    pub key_event: Option<(KeyModifiers, KeyCode)>,
    pub enabled: bool,
    pub selected: bool,
}
pub(super) struct Section {
    pub title: &'static str,
    pub entries: Vec<Entry>,
}
impl Section {
    pub fn new(title: &'static str) -> Self {
        Self {
            title,
            entries: vec![],
        }
    }

    pub fn natural_width(&self) -> usize {
        self.entries
            .iter()
            .map(|e| e.key.width() + e.label.width() + 6)
            .max()
            .unwrap_or(0)
            .max(self.title.width())
    }
}
pub(super) struct Cell {
    pub x: u16,
    pub width: u16,
    pub key: String,
    pub text: String,
    pub entry: Option<Entry>,
}
pub(super) struct Row {
    pub id: usize,
    pub cells: Vec<Cell>,
}

/// Wrap at grapheme boundaries. No UTF-8 byte indexing or dropped long tokens.
pub(super) fn wrap(text: &str, width: usize) -> Vec<String> {
    if width == 0 {
        return vec![];
    }
    let safe = text
        .chars()
        .flat_map(|c| {
            if c.is_control() {
                c.escape_default().collect::<Vec<_>>()
            } else {
                vec![c]
            }
        })
        .collect::<String>();
    let mut lines = vec![];
    let mut line = String::new();
    for glyph in safe.graphemes(true) {
        if line.width() + glyph.width() > width && !line.is_empty() {
            lines.push(std::mem::take(&mut line));
        }
        if glyph.width() > width {
            line.push('…');
        } else {
            line.push_str(glyph);
        }
    }
    lines.push(line);
    lines
}

pub(super) fn sections(sections: &[Section], columns: usize, width: u16) -> Vec<Row> {
    let columns = columns.max(1);
    let cell_width = (width as usize / columns).max(1) as u16;
    let usable_width = cell_width
        .saturating_sub(if columns > 1 { 2 } else { 0 })
        .max(1);
    let mut output = vec![];
    for (band, chunk) in sections.chunks(columns).enumerate() {
        let mut band_rows: Vec<Row> = vec![];
        for (column, section) in chunk.iter().enumerate() {
            let mut cells = vec![(
                match section.title {
                    "Actions" => 1,
                    "Arguments" => 2,
                    "Target details" => 3,
                    _ => 10 + band * columns + column,
                },
                Cell {
                    x: column as u16 * cell_width,
                    width: usable_width,
                    key: String::new(),
                    text: section.title.into(),
                    entry: None,
                },
            )];
            if section.title.is_empty() {
                cells.clear();
            }
            for entry in &section.entries {
                let key = if entry.key.is_empty() {
                    String::new()
                } else {
                    format!("<{}> ", entry.key)
                };
                // Keep a readable body even when a remapped shortcut is long.
                let key_width = key.width().min(usable_width.saturating_sub(2) as usize);
                let label = format!(
                    "{}{}",
                    entry.label,
                    if entry.selected && !entry.label.trim_end().ends_with('✓') {
                        " ✓"
                    } else {
                        ""
                    }
                );
                for (line, text) in wrap(
                    &label,
                    (usable_width as usize).saturating_sub(key_width).max(1),
                )
                .into_iter()
                .enumerate()
                {
                    cells.push((
                        entry.id,
                        Cell {
                            x: column as u16 * cell_width,
                            width: usable_width,
                            key: if line == 0 {
                                super::clip(&key, key_width).into()
                            } else {
                                " ".repeat(key_width)
                            },
                            text,
                            entry: Some(entry.clone()),
                        },
                    ));
                }
            }
            for (index, (id, cell)) in cells.into_iter().enumerate() {
                if band_rows.len() <= index {
                    band_rows.push(Row { id, cells: vec![] });
                }
                band_rows[index].cells.push(cell);
            }
        }
        if !output.is_empty() {
            output.push(Row {
                id: 0,
                cells: vec![],
            });
        }
        output.extend(band_rows);
    }
    output
}

pub(super) fn paint_cell(
    term: &mut TermBackend,
    cell: &Cell,
    y: u16,
    heading: Style,
    mut key_style: Style,
) -> Result<()> {
    let mut text_style = Style::new();
    key_style.add_modifier.insert(Modifier::BOLD);
    if cell.entry.as_ref().is_some_and(|e| !e.enabled) {
        key_style.add_modifier.insert(Modifier::DIM);
        text_style.add_modifier.insert(Modifier::DIM);
    }
    term.queue_move_cursor(cell.x + 1, y)?;
    if cell.entry.is_none() {
        term.queue_print(super::clip(&cell.text, cell.width as usize), &heading)?;
    } else {
        term.queue_print(&cell.key, &key_style)?;
        term.queue_print(
            super::clip(
                &cell.text,
                (cell.width as usize).saturating_sub(cell.key.width()),
            ),
            &text_style,
        )?;
    }
    Ok(())
}

/// Keep a semantic section/band together whenever it fits on a directory page.
pub(super) fn pages(rows: &[Row], capacity: usize) -> Vec<std::ops::Range<usize>> {
    let capacity = capacity.max(1);
    let is_heading = |r: &Row| {
        r.cells
            .iter()
            .any(|c| c.entry.is_none() && !c.text.is_empty())
    };
    let mut pages = vec![];
    let mut start = 0;
    while start < rows.len() {
        let mut end = (start + capacity).min(rows.len());
        if end < rows.len() {
            for header in (start + 1..end).rev().filter(|&i| is_heading(&rows[i])) {
                let next = (header + 1..rows.len())
                    .find(|&i| is_heading(&rows[i]))
                    .unwrap_or(rows.len());
                let band_end = if next > header && rows[next - 1].cells.is_empty() {
                    next - 1
                } else {
                    next
                };
                if band_end > end && band_end - header <= capacity {
                    end = header;
                    break;
                }
            }
        }
        let mut visible_end = end;
        while visible_end > start + 1 && rows[visible_end - 1].cells.is_empty() {
            visible_end -= 1;
        }
        pages.push(start..visible_end);
        start = end;
        while start < rows.len() && rows[start].cells.is_empty() {
            start += 1;
        }
    }
    if pages.is_empty() {
        pages.push(0..0);
    }
    pages
}

#[cfg(test)]
mod tests {
    use super::{Entry, Section, UnicodeWidthStr, sections, wrap};
    #[test]
    fn wrapping_and_columns_preserve_all_text_and_unicode() {
        let label = "long/path/中文/👩‍💻/e\u{301}/complete-destination with arguments";
        for width in [1, 4, 16, 48, 106] {
            let wrapped = wrap(label, width);
            assert!(wrapped.iter().all(|s| s.width() <= width));
            if width >= 2 {
                assert_eq!(wrapped.concat(), label);
            }
        }
        for width in [6, 30, 78, 108] {
            let groups = ["Actions", "Arguments"]
                .into_iter()
                .enumerate()
                .map(|(index, title)| Section {
                    title,
                    entries: vec![Entry {
                        id: 100 + index,
                        key: "-n".into(),
                        label: label.into(),
                        op: None,
                        key_event: None,
                        enabled: true,
                        selected: false,
                    }],
                })
                .collect::<Vec<_>>();
            for columns in [1, 2] {
                let rows = sections(&groups, columns, width);
                for section_index in 0..2 {
                    let cells = rows
                        .iter()
                        .flat_map(|r| &r.cells)
                        .filter(|c| {
                            c.entry
                                .as_ref()
                                .is_some_and(|e| e.id == 100 + section_index)
                        })
                        .collect::<Vec<_>>();
                    let text = cells.iter().map(|c| c.text.as_str()).collect::<String>();
                    if !cells.is_empty() && width / columns as u16 >= 4 {
                        assert_eq!(text, label);
                    }
                    for cell in cells {
                        assert!(cell.x + cell.width <= width);
                        assert!(cell.key.width() + cell.text.width() <= cell.width as usize);
                    }
                }
            }
        }
    }
}
