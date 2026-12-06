use std::borrow::Cow;

use crate::config::style::Style;
use crate::ops::command::arg::Arg;
use crate::ui::item::layout_item;
use crate::ui::layout::opts;
use crate::ui::{self, UiTree, layout_line, layout_span, repeat_chars};
use crate::{config::Config, ops::command::Op, view_model::TuiViewModel};
use itertools::Itertools;
use unicode_width::UnicodeWidthStr;

/// The value column of a keybind table row.
enum MenuValue<'a> {
    Text(Cow<'a, str>),
    Arg(&'a Arg),
}

pub(crate) fn layout_menu<'a>(layout: &mut UiTree<'a>, state: &'a TuiViewModel, width: usize) {
    let Some(pending) = state.pending_menu() else {
        return;
    };

    if pending.is_hidden {
        return;
    }

    if state.picker().is_some() {
        return;
    }

    let config = state.config();
    let item = state.page().get_selected_item();
    let style = &config.style;

    let arg_binds = config
        .bindings
        .arg_list(pending.menu, &pending.args)
        .collect::<Vec<_>>();
    let (target_binds, non_target_binds): (Vec<_>, Vec<_>) = config
        .bindings
        .list(&pending.menu)
        // The command overlay documents its aliases; keep legacy help compact.
        .filter(|b| {
            config
                .bindings
                .mode_ancestor(&b.keys, &Op::KeyMenu)
                .is_none_or(|entry| b.keys.len() <= entry.len())
        })
        .partition(|keybind| state.commands().get(&keybind.op).targeted);
    let target_binds: Vec<_> = target_binds
        .into_iter()
        .filter(|keybind| state.commands().get(&keybind.op).document_available)
        .collect();
    let (menu_binds, non_menu_binds): (Vec<_>, Vec<_>) = non_target_binds
        .into_iter()
        .chunk_by(|bind| &bind.op)
        .into_iter()
        .map(|(op, binds)| {
            let binds: Vec<_> = binds.collect();
            (op, binds)
        })
        .partition(|(op, _binds)| matches!(op, Op::OpenMenu(_)));

    let separator_style = Style::from(&style.separator);

    layout.col(opts(), |layout| {
        ui::repeat_chars(layout, width, ui::DASHES, separator_style);

        layout.row(opts().gap(3).pad(1), |layout| {
            // Column 1: Main menu commands
            if !non_menu_binds.is_empty() {
                layout.col(opts(), |layout| {
                    layout_line(
                        layout,
                        pending.menu.to_string().into(),
                        Style::from(&style.menu.heading),
                    );

                    layout_keybinds_table(
                        layout,
                        config,
                        non_menu_binds
                            .into_iter()
                            .map(|(op, binds)| {
                                (
                                    binds.iter().map(|bind| bind.raw.as_str()).join("/").into(),
                                    MenuValue::Text(state.commands().get(op).label.clone().into()),
                                )
                            })
                            .collect(),
                    );
                });
            }

            // Column 2: Submenus
            if !menu_binds.is_empty() {
                layout.col(opts(), |layout| {
                    layout_line(layout, "Submenu".into(), Style::from(&style.menu.heading));

                    layout_keybinds_table(
                        layout,
                        config,
                        menu_binds
                            .into_iter()
                            .map(|(op, binds)| {
                                let Op::OpenMenu(menu) = op else {
                                    unreachable!();
                                };

                                (
                                    binds.iter().map(|bind| bind.raw.as_str()).join("/").into(),
                                    MenuValue::Text(menu.to_string().into()),
                                )
                            })
                            .collect(),
                    );
                });
            }

            // Column 3: Target commands and arguments
            layout.col(opts(), |layout| {
                if !target_binds.is_empty() {
                    layout.row(opts(), |layout| {
                        layout_item(layout, item, config, Style::new());
                    });

                    layout_keybinds_table(
                        layout,
                        config,
                        target_binds
                            .into_iter()
                            .map(|bind| {
                                (
                                    bind.raw.as_str().into(),
                                    MenuValue::Text(
                                        state.commands().get(&bind.op).label.clone().into(),
                                    ),
                                )
                            })
                            .collect(),
                    );
                }

                if !arg_binds.is_empty() {
                    layout_line(layout, "Arguments".into(), Style::from(&style.menu.heading));

                    layout_keybinds_table(
                        layout,
                        config,
                        arg_binds
                            .into_iter()
                            .map(|bind| {
                                let Op::ToggleArg(name) = &bind.op else {
                                    unreachable!();
                                };

                                let arg = pending.args.get(name.as_str()).unwrap();

                                (bind.raw.as_str().into(), MenuValue::Arg(arg))
                            })
                            .collect(),
                    );
                }
            });
        });
    });
}

fn layout_keybinds_table<'a>(
    layout: &mut UiTree<'a>,
    config: &Config,
    rows: Vec<(Cow<'a, str>, MenuValue<'a>)>,
) {
    const SPACES: &str = "                                                                ";
    let key_style = Style::from(&config.style.menu.key);
    let max_width = rows
        .iter()
        .map(|(key, _)| UnicodeWidthStr::width(key.as_ref()))
        .max()
        .unwrap_or(0)
        + 1;

    layout.col(opts(), |layout| {
        for (key, value) in rows {
            let padding = max_width - UnicodeWidthStr::width(key.as_ref());

            layout.row(opts(), |layout| {
                layout_line(layout, key, key_style);
                repeat_chars(layout, padding, SPACES, Style::new());

                layout.row(opts(), |layout| match value {
                    MenuValue::Text(text) => layout_span(layout, (text, Style::new())),
                    MenuValue::Arg(arg) => {
                        layout_span(layout, (arg.display.into(), Style::new()));
                        layout_span(layout, (" (".into(), Style::new()));
                        layout_span(
                            layout,
                            (
                                arg.get_cli_token().into(),
                                if arg.is_active() {
                                    Style::from(&config.style.menu.active_arg)
                                } else {
                                    Style::from(&config.style.menu.inactive_arg)
                                },
                            ),
                        );
                        layout_span(layout, (")".into(), Style::new()));
                    }
                });
            });
        }
    });
}

/// Form entries retain complete configured shortcuts, including argument prefixes.
pub(crate) fn sections(state: &TuiViewModel) -> Vec<super::panel_layout::Section> {
    use super::panel_layout::{Entry, Section};
    let pending = state.pending_menu().as_ref().unwrap();
    let mut actions = Section::new("Actions");
    let mut arguments = Section::new("Arguments");
    for binding in state.config().bindings.match_bindings(&pending.menu, &[]) {
        if binding.op == Op::Quit {
            continue;
        }
        let is_arg = matches!(binding.op, Op::ToggleArg(_));
        let section = if is_arg { &mut arguments } else { &mut actions };
        if section
            .entries
            .iter()
            .any(|e| e.op.as_ref() == Some(&binding.op))
        {
            continue;
        }
        let label = if let Op::ToggleArg(name) = &binding.op {
            let Some(arg) = pending.args.get(name.as_str()) else {
                continue;
            };
            if arg.expects_value() {
                format!(
                    "{}: {}",
                    arg.display,
                    arg.value_as_string().unwrap_or_else(|| "unset".into())
                )
            } else {
                format!(
                    "[{}] {}",
                    if arg.is_active() { "x" } else { " " },
                    arg.display
                )
            }
        } else {
            if !state.commands().get(&binding.op).workflow_available {
                continue;
            }
            match binding.op {
                Op::PushBranch => "Push to target".into(),
                Op::FetchBranch => "Fetch target".into(),
                Op::OpenMenu(menu) => menu.to_string(),
                _ => state.commands().get(&binding.op).label.clone(),
            }
        };
        section.entries.push(Entry {
            id: if is_arg {
                1000 + section.entries.len()
            } else {
                100 + section.entries.len()
            },
            key: binding
                .keys
                .iter()
                .map(|&(m, k)| crate::ops::command::bindings::format_key(m, k))
                .collect::<Vec<_>>()
                .join(""),
            label,
            op: Some(binding.op.clone()),
            key_event: None,
            enabled: state.pending_keys().is_empty()
                || binding.keys.starts_with(state.pending_keys()),
            selected: false,
        });
    }
    if pending.menu == crate::ops::command::Menu::Repository {
        actions.entries.sort_by_key(|entry| match entry.op {
            Some(Op::OpenMenu(crate::ops::command::Menu::Push)) => 0,
            Some(Op::OpenMenu(crate::ops::command::Menu::Fetch)) => 1,
            Some(Op::ShowRefs) => 2,
            _ => 3,
        });
    }
    vec![actions, arguments]
        .into_iter()
        .filter(|s| !s.entries.is_empty())
        .collect()
}

pub(crate) fn target_lines(state: &TuiViewModel) -> Vec<String> {
    state.commands().workflow_target.clone()
}

pub(crate) fn selected_arguments(state: &TuiViewModel) -> String {
    let pending = state.pending_menu().as_ref().unwrap();
    let mut args = pending
        .args
        .values()
        .filter(|a| a.is_active())
        .collect::<Vec<_>>();
    args.sort_by_key(|a| (!matches!(a.arg, "--force" | "--force-with-lease"), a.arg));
    if args.is_empty() {
        "Options: default".into()
    } else {
        format!(
            "Selected: {}",
            args.iter().map(|arg| arg.get_cli_token()).join(" · ")
        )
    }
}
