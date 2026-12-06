use std::sync::{Arc, RwLock};

use crate::config::style::Style;

use crate::config::Config;
use crate::ui::layout::opts;
use crate::ui::{DASHES, UiTree, layout_line, layout_span, repeat_chars};
use crate::view_model::feedback::{CmdLog, CmdLogEntry};

pub(crate) fn layout_cmd_log<'a>(
    layout: &mut UiTree<'a>,
    log: &CmdLog,
    config: &Config,
    width: usize,
) {
    if log.is_empty() {
        return;
    }

    repeat_chars(layout, width, DASHES, Style::from(&config.style.separator));

    layout.col(opts(), |layout| {
        for entry in &log.entries {
            layout_entry(layout, entry, config);
        }
    });
}

/// Bounded feedback for modern pages: newest command plus the latest output.
/// Lines are clipped horizontally so a single long diagnostic cannot consume
/// the document through wrapping. The retained command result is not modified.
pub(crate) fn layout_compact_cmd_log<'a>(
    layout: &mut UiTree<'a>,
    log: &CmdLog,
    config: &Config,
    width: usize,
    height: usize,
) {
    if log.is_empty() || height < 2 {
        return;
    }
    let command = log
        .entries
        .iter()
        .rposition(|entry| matches!(&*entry.read().unwrap(), CmdLogEntry::Cmd { .. }));
    let budget = height - 1 - usize::from(command.is_some());
    let mut tail = Vec::new();
    for (index, entry) in log.entries.iter().enumerate().rev() {
        let entry = entry.read().unwrap();
        let (text, style) = match &*entry {
            CmdLogEntry::Cmd { out, .. } => (out.as_deref().unwrap_or(""), Style::new()),
            CmdLogEntry::Error(error) => (error.as_str(), Style::from(&config.style.error_msg)),
            CmdLogEntry::Info(info) => (info.as_str(), Style::from(&config.style.info_msg)),
        };
        for line in text
            .lines()
            .rev()
            .take((budget + 1).saturating_sub(tail.len()))
        {
            tail.push((line.to_owned(), style));
        }
        if tail.len() > budget {
            break;
        }
        if Some(index) != command
            && let CmdLogEntry::Cmd { args, .. } = &*entry
        {
            tail.push((format!("$ {args}"), Style::from(&config.style.command)));
        }
        if tail.len() > budget {
            break;
        }
    }
    let omitted = tail.len() > budget;
    if omitted {
        tail.truncate(budget.saturating_sub(1));
    }
    repeat_chars(layout, width, DASHES, Style::from(&config.style.separator));
    if let Some(index) = command {
        let entry = log.entries[index].read().unwrap();
        if let CmdLogEntry::Cmd { args, out } = &*entry {
            layout.row(opts().no_wrap(), |layout| {
                layout_span(
                    layout,
                    (
                        if out.is_some() { "$ " } else { "Running: " }.into(),
                        Style::from(&config.style.info_msg),
                    ),
                );
                layout_span(
                    layout,
                    (args.to_string().into(), Style::from(&config.style.command)),
                );
            });
        }
    }
    if omitted && budget > 0 {
        layout.row(opts().no_wrap(), |layout| {
            layout_span(
                layout,
                (
                    "… earlier output hidden".into(),
                    Style::from(&config.style.info_msg),
                ),
            )
        });
    }
    for (text, style) in tail.into_iter().rev() {
        layout.row(opts().no_wrap(), |layout| {
            layout_span(layout, (text.into(), style))
        });
    }
}

/// The entry is read under a lock, so its spans have to be owned.
fn layout_entry<'a>(layout: &mut UiTree<'a>, entry: &Arc<RwLock<CmdLogEntry>>, config: &Config) {
    match &*entry.read().unwrap() {
        CmdLogEntry::Cmd { args, out } => {
            layout.row(opts(), |layout| {
                layout_span(
                    layout,
                    (
                        if out.is_some() { "$ " } else { "Running: " }.into(),
                        Style::from(&config.style.info_msg),
                    ),
                );
                layout_span(
                    layout,
                    (args.to_string().into(), Style::from(&config.style.command)),
                );
            });

            for line in out.iter().flat_map(|out| out.lines()) {
                layout_line(layout, line.to_string().into(), Style::new());
            }
        }
        CmdLogEntry::Error(err) => layout_line(
            layout,
            format!("! {err}").into(),
            Style::from(&config.style.error_msg),
        ),
        CmdLogEntry::Info(msg) => layout_line(
            layout,
            format!("> {msg}").into(),
            Style::from(&config.style.info_msg),
        ),
    }
}
