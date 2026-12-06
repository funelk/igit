use std::collections::BTreeMap;

use super::keys as key_parser;
use crate::{
    error::Error,
    ops::command::{Menu, Op, arg::Arg},
};
use crossterm::event::{KeyCode, KeyModifiers};
use std::borrow::Cow;

pub struct Bindings {
    vec: Vec<Binding>,
}

// Used to parse the bindings coming out of `figment`. If there are any issues,
// these are collected so the user can be informed.
impl TryFrom<BTreeMap<Menu, BTreeMap<Op, Vec<String>>>> for Bindings {
    type Error = crate::error::Error;

    fn try_from(value: BTreeMap<Menu, BTreeMap<Op, Vec<String>>>) -> Result<Self, Self::Error> {
        let mut bindings = Vec::new();
        let mut bad_bindings = Vec::new();
        for (menu, ops) in value {
            for (op, binds) in ops {
                for keys in binds {
                    if let Some(binding) = Binding::parse(menu, &keys, op.clone()) {
                        bindings.push(binding);
                    } else {
                        // Format bad key bindings like " - {menu}.{op} = {keys}"
                        bad_bindings.push(format!(
                            "- {}.{} = {}",
                            menu.as_ref(),
                            op.as_ref(),
                            keys
                        ));
                    }
                }
            }
        }

        // If any bindings are bad, present them all to the user as an error.
        if !bad_bindings.is_empty() {
            return Err(Error::Bindings {
                bad_key_bindings: bad_bindings,
            });
        }

        Ok(Self { vec: bindings })
    }
}

impl Bindings {
    /// A mode is identified by its entry operation; its configured sequences
    /// are ordinary command-tree nodes, including multi-key entries and aliases.
    pub(crate) fn mode_entry(&self, op: &Op) -> Vec<(KeyModifiers, KeyCode)> {
        self.first_keys(&Menu::Root, op).unwrap_or_default()
    }

    pub(crate) fn is_mode_root(&self, keys: &[(KeyModifiers, KeyCode)], op: &Op) -> bool {
        !keys.is_empty()
            && self
                .list(&Menu::Root)
                .any(|b| &b.op == op && b.keys == keys)
    }

    /// Recover the entry node from a completed descendant command, preserving
    /// the alias used to enter it for workflow Backspace navigation.
    pub(crate) fn mode_ancestor(
        &self,
        keys: &[(KeyModifiers, KeyCode)],
        op: &Op,
    ) -> Option<Vec<(KeyModifiers, KeyCode)>> {
        self.list(&Menu::Root)
            .filter(|b| &b.op == op && !b.keys.is_empty() && keys.starts_with(&b.keys))
            .max_by_key(|b| b.keys.len())
            .map(|b| b.keys.clone())
    }

    pub(crate) fn mode_for_prefix(&self, keys: &[(KeyModifiers, KeyCode)]) -> Option<Op> {
        self.list(&Menu::Root)
            .filter(|b| matches!(b.op, Op::KeyMenu | Op::ViewMenu | Op::GroupMenu))
            .filter(|b| !b.keys.is_empty() && keys.starts_with(&b.keys))
            .max_by_key(|b| b.keys.len())
            .map(|b| b.op.clone())
    }

    pub(crate) fn match_bindings<'a>(
        &'a self,
        pending: &'a Menu,
        events: &'a [(KeyModifiers, KeyCode)],
    ) -> impl Iterator<Item = &'a Binding> + 'a {
        self.vec
            .iter()
            .filter(move |binding| &binding.menu == pending)
            .filter(|binding| binding.keys.starts_with(events))
    }

    pub(crate) fn list<'a>(&'a self, pending: &Menu) -> impl Iterator<Item = &'a Binding> {
        let expected = if pending == &Menu::Help {
            Menu::Root
        } else {
            *pending
        };

        self.vec
            .iter()
            .filter(|keybind| !matches!(keybind.op, Op::ToggleArg(_)))
            .filter(move |keybind| keybind.menu == expected)
    }

    pub(crate) fn make_case_insensitive(&mut self) -> Result<(), Error> {
        let mut unique: Vec<Binding> = Vec::new();
        let mut conflicts = Vec::new();
        for mut binding in self.vec.drain(..) {
            for (mods, key) in &mut binding.keys {
                if let KeyCode::Char(ch) = key {
                    *ch = ch.to_ascii_lowercase();
                }
                mods.remove(KeyModifiers::SHIFT);
            }
            if let Some(existing) = unique
                .iter()
                .find(|b| b.menu == binding.menu && b.keys == binding.keys)
            {
                if existing.op != binding.op {
                    conflicts.push(format!(
                        "{}: {} ({:?}) conflicts with {} ({:?})",
                        binding.menu, binding.raw, binding.op, existing.raw, existing.op
                    ));
                }
            } else {
                unique.push(binding);
            }
        }
        self.vec = unique;
        if conflicts.is_empty() {
            Ok(())
        } else {
            Err(Error::Bindings {
                bad_key_bindings: conflicts,
            })
        }
    }

    #[cfg(test)]
    pub(crate) fn replace_op(&mut self, menu: Menu, op: Op, raw: &[&str]) {
        self.vec.retain(|b| b.menu != menu || b.op != op);
        self.vec.extend(
            raw.iter()
                .map(|raw| Binding::parse(menu, raw, op.clone()).unwrap()),
        );
    }

    pub(crate) fn shortcut(&self, op: &Op) -> Option<String> {
        self.shortcut_in(&Menu::Root, op)
    }

    pub(crate) fn shortcut_in(&self, menu: &Menu, op: &Op) -> Option<String> {
        self.list(menu)
            .filter(|b| &b.op == op)
            .min_by_key(|b| b.keys.len())
            .map(|b| {
                b.keys
                    .iter()
                    .map(|&(mods, key)| format_key(mods, key))
                    .collect::<Vec<_>>()
                    .join(" ")
            })
    }

    pub(crate) fn first_keys(&self, menu: &Menu, op: &Op) -> Option<Vec<(KeyModifiers, KeyCode)>> {
        self.list(menu)
            .filter(|b| &b.op == op)
            .min_by_key(|b| b.keys.len())
            .map(|b| b.keys.clone())
    }

    pub(crate) fn arg_list<'a>(
        &'a self,
        menu: Menu,
        args: &'a BTreeMap<Cow<'static, str>, Arg>,
    ) -> impl Iterator<Item = &'a Binding> {
        let expected = if menu == Menu::Help { Menu::Root } else { menu };

        self.vec
            .iter()
            .filter(|keybind| {
                if let Op::ToggleArg(ref arg) = keybind.op {
                    args.contains_key(arg.as_str())
                } else {
                    false
                }
            })
            .filter(move |keybind| keybind.menu == expected)
    }
}

pub(crate) struct Binding {
    pub menu: Menu,
    pub raw: String,
    pub keys: Vec<(KeyModifiers, KeyCode)>,
    pub op: Op,
}

impl Binding {
    /// Attempt to parse the key combination passed in. If it fails, `None` is
    /// returned; the caller should report this to the user.
    pub fn parse(menu: Menu, raw_keys: &str, op: Op) -> Option<Self> {
        if let Ok(("", keys)) = key_parser::parse_config_keys(raw_keys) {
            Some(Self {
                menu,
                raw: raw_keys.to_string(),
                keys,
                op,
            })
        } else {
            None
        }
    }
}

pub(crate) fn format_key(mods: KeyModifiers, key: KeyCode) -> String {
    let mut text = String::new();
    if mods.contains(KeyModifiers::CONTROL) {
        text.push_str("Ctrl-");
    }
    if mods.contains(KeyModifiers::ALT) {
        text.push_str("Alt-");
    }
    if mods.contains(KeyModifiers::SUPER) {
        text.push_str("Super-");
    }
    text.push_str(&match key {
        KeyCode::Char(' ') => "Space".into(),
        KeyCode::Esc => "Esc".into(),
        KeyCode::Backspace => "Backspace".into(),
        KeyCode::Tab => "Tab".into(),
        KeyCode::BackTab => "Shift-Tab".into(),
        KeyCode::Left => "←".into(),
        KeyCode::Right => "→".into(),
        KeyCode::Up => "↑".into(),
        KeyCode::Down => "↓".into(),
        _ => key.to_string(),
    });
    text
}

#[cfg(test)]
mod mode_tests {
    use super::{Binding, Bindings, KeyCode, KeyModifiers, Menu, Op};

    fn remapped() -> Bindings {
        let definitions = [
            ("ctrl+x+k", Op::KeyMenu),
            ("ctrl+x+v", Op::ViewMenu),
            ("ctrl+x+g", Op::GroupMenu),
            ("ctrl+x+k+v", Op::ViewMenu),
            ("ctrl+x+v+t", Op::TreeMode),
            ("ctrl+x+g+r", Op::Refresh),
        ];
        Bindings {
            vec: definitions
                .into_iter()
                .map(|(raw, op)| Binding::parse(Menu::Root, raw, op).unwrap())
                .collect(),
        }
    }

    #[test]
    fn mode_entries_follow_entire_remapped_multi_key_tree() {
        let bindings = remapped();
        for op in [Op::KeyMenu, Op::ViewMenu, Op::GroupMenu] {
            let entry = bindings.mode_entry(&op);
            assert_eq!(entry.len(), 2);
            assert!(bindings.is_mode_root(&entry, &op));
            assert_eq!(bindings.mode_for_prefix(&entry), Some(op));
        }
        let mut view = bindings.mode_entry(&Op::ViewMenu);
        view.push((KeyModifiers::CONTROL, KeyCode::Char('t')));
        assert!(bindings.mode_ancestor(&view, &Op::ViewMenu).is_some());
        assert!(!bindings.is_mode_root(&view, &Op::ViewMenu));
        assert_eq!(
            bindings
                .match_bindings(&Menu::Root, &view)
                .next()
                .unwrap()
                .op,
            Op::TreeMode
        );
        for ch in ['?', 'v', 'g'] {
            assert!(
                bindings
                    .mode_for_prefix(&[(KeyModifiers::NONE, KeyCode::Char(ch))])
                    .is_none()
            );
        }
    }

    #[test]
    fn nested_alias_uses_most_specific_mode_and_preserves_command_ancestry() {
        let bindings = remapped();
        let mut alias = bindings.mode_entry(&Op::KeyMenu);
        alias.push((KeyModifiers::CONTROL, KeyCode::Char('v')));
        assert!(bindings.is_mode_root(&alias, &Op::ViewMenu));
        assert!(bindings.mode_ancestor(&alias, &Op::KeyMenu).is_some());
        assert_eq!(
            bindings.mode_ancestor(&alias, &Op::KeyMenu),
            Some(bindings.mode_entry(&Op::KeyMenu))
        );
        assert_eq!(bindings.mode_for_prefix(&alias), Some(Op::ViewMenu));
        assert!(!bindings.is_mode_root(&[], &Op::KeyMenu));
        assert!(bindings.mode_entry(&Op::Search).is_empty());
    }
}
