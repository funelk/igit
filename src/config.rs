pub mod style;

use std::{collections::BTreeMap, path::PathBuf};

use self::style::{Color, Modifier, Style};
use crate::{
    Result,
    error::Error,
    ops::command::{Menu, Op, bindings::Bindings, keys as key_parser},
};
use crossterm::event::{KeyCode, KeyModifiers};
use etcetera::{BaseStrategy, choose_base_strategy};
use figment::{
    Figment,
    providers::{Format, Serialized, Toml},
};
use serde::Deserialize;

const DEFAULT_CONFIG: &str = include_str!("config/default_config.toml");

pub struct Config {
    pub general: GeneralConfig,
    pub style: StyleConfig,
    pub bindings: Bindings,
    pub picker_bindings: PickerBindings,
}

#[derive(Default, Deserialize)]
pub(crate) struct PickerBindingsConfig {
    #[serde(default)]
    pub next: Vec<String>,
    #[serde(default)]
    pub previous: Vec<String>,
    #[serde(default)]
    pub done: Vec<String>,
    #[serde(default)]
    pub cancel: Vec<String>,
}

#[derive(Default, Deserialize)]
pub(crate) struct BindingsConfig {
    #[serde(flatten)]
    pub menus: BTreeMap<Menu, BTreeMap<Op, Vec<String>>>,
    #[serde(default)]
    pub picker: PickerBindingsConfig,
}

#[derive(Default, Deserialize)]
/// Only used to deserialise configurations with `figment`. This should be
/// parsed to be turned into a useful [`Config`].
pub(crate) struct FigmentConfig {
    pub general: GeneralConfig,
    pub style: StyleConfig,
    pub bindings: BindingsConfig,
}

#[derive(Default, Debug, Deserialize)]
pub struct GeneralConfig {
    pub always_show_help: BoolConfigEntry,
    pub confirm_quit: BoolConfigEntry,
    pub refresh_on_file_change: BoolConfigEntry,
    pub confirm_discard: ConfirmDiscardOption,
    pub collapsed_sections: Vec<String>,
    pub stash_list_limit: usize,
    pub recent_commits_limit: usize,
    pub log_author_width: usize,
    pub mouse_support: bool,
    pub status_bar: bool,
    pub case_insensitive_bindings: bool,
    pub background_loading: bool,
    /// Explicit compatibility presentation, independent of the repository backend.
    #[serde(default)]
    pub legacy_ui: bool,
    pub mouse_scroll_lines: usize,
    pub wrap_lines: bool,
    pub unified_line_numbers: bool,
}

#[derive(Default, Debug, Deserialize)]
pub struct BoolConfigEntry {
    #[serde(default)]
    pub enabled: bool,
}

#[derive(Default, Debug, Clone, Copy, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum ConfirmDiscardOption {
    #[default]
    Line,
    Hunk,
    File,
    Never,
}

#[derive(Default, Debug, Deserialize)]
pub struct StyleConfig {
    pub separator: StyleConfigEntry,

    pub info_msg: StyleConfigEntry,
    pub error_msg: StyleConfigEntry,
    pub command: StyleConfigEntry,

    #[serde(default)]
    pub menu: MenuStyleConfig,

    pub prompt: StyleConfigEntry,

    pub section_header: StyleConfigEntry,
    #[serde(default)]
    pub sticky_header: StyleConfigEntry,
    pub file_header: StyleConfigEntry,
    pub hunk_header: StyleConfigEntry,
    #[serde(default)]
    pub block_header: StyleConfigEntry,
    #[serde(default)]
    pub active_block: StyleConfigEntry,
    #[serde(default)]
    pub file_status: FileStatusStyle,

    #[serde(default)]
    pub diff_highlight: DiffHighlightConfig,

    #[serde(default)]
    pub syntax_highlight: SyntaxHighlightConfig,

    #[serde(default)]
    pub picker: PickerStyleConfig,

    pub cursor: SymbolStyleConfigEntry,
    pub selection_bar: SymbolStyleConfigEntry,
    pub selection_line: StyleConfigEntry,
    pub selection_area: StyleConfigEntry,

    #[serde(default)]
    pub search_match: StyleConfigEntry,

    pub hash: StyleConfigEntry,
    pub branch: StyleConfigEntry,
    pub remote: StyleConfigEntry,
    pub tag: StyleConfigEntry,
    pub author: StyleConfigEntry,
    pub age: StyleConfigEntry,

    #[serde(default)]
    pub blame: BlameStyleConfig,
}

#[derive(Default, Debug, Deserialize)]
pub struct BlameStyleConfig {
    #[serde(default)]
    pub metadata: StyleConfigEntry,
    #[serde(default)]
    pub line_num: StyleConfigEntry,
    #[serde(default)]
    pub code_line: StyleConfigEntry,
}

#[derive(Default, Debug, Deserialize)]
pub struct MenuStyleConfig {
    #[serde(default)]
    pub heading: StyleConfigEntry,
    #[serde(default)]
    pub key: StyleConfigEntry,
    /// Active argument value display (e.g., "--interactive")
    #[serde(default)]
    pub active_arg: StyleConfigEntry,
    /// Inactive argument value display
    #[serde(default)]
    pub inactive_arg: StyleConfigEntry,
}

#[derive(Default, Debug, Deserialize, Hash)]
pub struct DiffHighlightConfig {
    #[serde(default)]
    pub line_old: StyleConfigEntry,
    #[serde(default)]
    pub line_new: StyleConfigEntry,
    #[serde(default)]
    pub tag_old: StyleConfigEntry,
    #[serde(default)]
    pub tag_new: StyleConfigEntry,
    #[serde(default)]
    pub unchanged_old: StyleConfigEntry,
    #[serde(default)]
    pub unchanged_new: StyleConfigEntry,
    #[serde(default)]
    pub changed_old: StyleConfigEntry,
    #[serde(default)]
    pub changed_new: StyleConfigEntry,
}

#[derive(Default, Debug, Deserialize, Hash)]
pub struct SyntaxHighlightConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub attribute: StyleConfigEntry,
    #[serde(default)]
    pub comment: StyleConfigEntry,
    #[serde(default)]
    pub boolean: StyleConfigEntry,
    #[serde(default)]
    pub constant_builtin: StyleConfigEntry,
    #[serde(default)]
    pub constant: StyleConfigEntry,
    #[serde(default)]
    pub constructor: StyleConfigEntry,
    #[serde(default)]
    pub embedded: StyleConfigEntry,
    #[serde(default)]
    pub function_builtin: StyleConfigEntry,
    #[serde(default)]
    pub function: StyleConfigEntry,
    #[serde(default)]
    pub keyword: StyleConfigEntry,
    #[serde(default)]
    pub number: StyleConfigEntry,
    #[serde(default)]
    pub module: StyleConfigEntry,
    #[serde(default)]
    pub property: StyleConfigEntry,
    #[serde(default)]
    pub operator: StyleConfigEntry,
    #[serde(default)]
    pub punctuation_bracket: StyleConfigEntry,
    #[serde(default)]
    pub punctuation_delimiter: StyleConfigEntry,
    #[serde(default)]
    pub string_special: StyleConfigEntry,
    #[serde(default)]
    pub string: StyleConfigEntry,
    #[serde(default)]
    pub tag: StyleConfigEntry,
    #[serde(default)]
    #[serde(rename = "type")]
    pub type_regular: StyleConfigEntry,
    #[serde(default)]
    pub type_builtin: StyleConfigEntry,
    #[serde(default)]
    pub variable_builtin: StyleConfigEntry,
    #[serde(default)]
    pub variable_parameter: StyleConfigEntry,
}

#[derive(Default, Debug, Deserialize)]
pub struct PickerStyleConfig {
    #[serde(default)]
    pub prompt: StyleConfigEntry,
    #[serde(default)]
    pub info: StyleConfigEntry,
    #[serde(default)]
    pub selection_line: StyleConfigEntry,
    #[serde(default)]
    pub matched: StyleConfigEntry,
}

#[derive(Default, Debug, Deserialize)]
pub struct FileStatusStyle {
    #[serde(default)]
    pub modified: StyleConfigEntry,
    #[serde(default)]
    pub added: StyleConfigEntry,
    #[serde(default)]
    pub deleted: StyleConfigEntry,
    #[serde(default)]
    pub renamed: StyleConfigEntry,
    #[serde(default)]
    pub unmerged: StyleConfigEntry,
}

#[derive(Default, Debug, Deserialize, Hash)]
pub struct StyleConfigEntry {
    #[serde(default)]
    fg: Option<Color>,
    #[serde(default)]
    bg: Option<Color>,
    #[serde(default)]
    mods: Option<Modifier>,
}

#[derive(Default, Debug, Deserialize)]
pub struct SymbolStyleConfigEntry {
    #[serde(default)]
    pub symbol: char,
    #[serde(default)]
    fg: Option<Color>,
    #[serde(default)]
    bg: Option<Color>,
    #[serde(default)]
    mods: Option<Modifier>,
}

impl From<&StyleConfigEntry> for Style {
    fn from(val: &StyleConfigEntry) -> Self {
        Style {
            fg: val.fg,
            bg: val.bg,
            add_modifier: val.mods.unwrap_or(Modifier::empty()),
            sub_modifier: Modifier::empty(),
        }
    }
}

impl From<&SymbolStyleConfigEntry> for Style {
    fn from(val: &SymbolStyleConfigEntry) -> Self {
        Style {
            fg: val.fg,
            bg: val.bg,
            add_modifier: val.mods.unwrap_or(Modifier::empty()),
            sub_modifier: Modifier::empty(),
        }
    }
}

pub struct PickerBindings {
    pub next: Vec<Vec<(KeyModifiers, KeyCode)>>,
    pub previous: Vec<Vec<(KeyModifiers, KeyCode)>>,
    pub done: Vec<Vec<(KeyModifiers, KeyCode)>>,
    pub cancel: Vec<Vec<(KeyModifiers, KeyCode)>>,
}

impl TryFrom<PickerBindingsConfig> for PickerBindings {
    type Error = crate::error::Error;

    fn try_from(config: PickerBindingsConfig) -> Result<Self, Self::Error> {
        let mut bad_bindings = Vec::new();

        let next = parse_picker_keys(&config.next, "picker.next", &mut bad_bindings);
        let previous = parse_picker_keys(&config.previous, "picker.previous", &mut bad_bindings);
        let done = parse_picker_keys(&config.done, "picker.done", &mut bad_bindings);
        let cancel = parse_picker_keys(&config.cancel, "picker.cancel", &mut bad_bindings);

        if !bad_bindings.is_empty() {
            return Err(Error::Bindings {
                bad_key_bindings: bad_bindings,
            });
        }

        Ok(Self {
            next,
            previous,
            done,
            cancel,
        })
    }
}

fn parse_picker_keys(
    raw_keys: &[String],
    action_name: &str,
    bad_bindings: &mut Vec<String>,
) -> Vec<Vec<(KeyModifiers, KeyCode)>> {
    raw_keys
        .iter()
        .filter_map(|keys| {
            if let Ok(("", parsed)) = key_parser::parse_config_keys(keys) {
                Some(parsed)
            } else {
                bad_bindings.push(format!("- {} = {}", action_name, keys));
                None
            }
        })
        .collect()
}

pub fn init_config(path: Option<PathBuf>) -> Result<Config> {
    let config_path = path.unwrap_or_else(config_path);

    if config_path.exists() {
        log::info!("Loading config file at {config_path:?}");
    } else {
        log::info!("No config file at {config_path:?}");
    }

    let user: toml::Table = Figment::from(Toml::file(config_path))
        .extract()
        .map_err(Box::new)
        .map_err(Error::Config)?;
    let FigmentConfig {
        general,
        style,
        bindings: bindings_config,
    } = Figment::new()
        .merge(Toml::string(DEFAULT_CONFIG))
        .merge(Serialized::defaults(user))
        .extract()
        .map_err(Box::new)
        .map_err(Error::Config)?;
    let mut bindings = Bindings::try_from(bindings_config.menus)?;
    if general.case_insensitive_bindings {
        bindings.make_case_insensitive()?;
    }
    let picker_bindings = PickerBindings::try_from(bindings_config.picker)?;

    Ok(Config {
        general,
        style,
        bindings,
        picker_bindings,
    })
}

pub fn config_path() -> PathBuf {
    let base = choose_base_strategy()
        .expect("Unable to find the config directory!")
        .config_dir();
    base.join("igit/config.toml")
}

#[cfg(test)]
pub(crate) const TEST_SEARCH_HIGHLIGHT_BG: Color = Color::LightYellow;

#[cfg(test)]
pub(crate) fn init_test_config() -> Result<Config> {
    let FigmentConfig {
        mut general,
        mut style,
        bindings: bindings_config,
    } = Figment::new()
        .merge(Toml::string(DEFAULT_CONFIG))
        .merge(Toml::string(include_str!("tests/legacy_keybindings.toml")))
        .extract()
        .map_err(Box::new)
        .map_err(Error::Config)?;

    #[derive(Deserialize)]
    struct LegacyStyle {
        style: LegacyDiffStyle,
    }
    #[derive(Deserialize)]
    struct LegacyDiffStyle {
        diff_highlight: DiffHighlightConfig,
    }
    let legacy: LegacyStyle =
        toml::from_str(include_str!("tests/legacy_keybindings.toml")).unwrap();
    style.diff_highlight = legacy.style.diff_highlight;
    // Operation snapshots retain their original palette; responsive fixtures
    // restore the current shipping theme below.
    style.file_header = StyleConfigEntry {
        fg: Some(Color::Magenta),
        ..Default::default()
    };
    style.branch = StyleConfigEntry {
        fg: Some(Color::Green),
        ..Default::default()
    };
    style.remote = StyleConfigEntry {
        fg: Some(Color::Red),
        ..Default::default()
    };
    style.syntax_highlight.boolean = Default::default();
    style.syntax_highlight.property = Default::default();
    style.syntax_highlight.constant_builtin = Default::default();
    style.syntax_highlight.constant = Default::default();
    style.syntax_highlight.constructor = Default::default();
    style.syntax_highlight.number = Default::default();
    general.always_show_help.enabled = false;
    general.status_bar = false;
    general.case_insensitive_bindings = false;
    general.background_loading = false;
    general.legacy_ui = true;
    // Keep the upstream snapshot suite on its original wrapping configuration.
    general.wrap_lines = true;
    general.refresh_on_file_change.enabled = false;

    style.search_match = StyleConfigEntry {
        fg: None,
        bg: Some(TEST_SEARCH_HIGHLIGHT_BG),
        mods: None,
    };

    Ok(Config {
        general,
        style,
        // Keep the original operation scenarios on their explicit legacy preset.
        bindings: {
            #[derive(Deserialize)]
            struct Legacy {
                bindings: BindingsConfig,
            }
            let legacy: Legacy =
                toml::from_str(include_str!("tests/legacy_keybindings.toml")).unwrap();
            Bindings::try_from(legacy.bindings.menus).unwrap()
        },
        picker_bindings: PickerBindings::try_from(bindings_config.picker).unwrap(),
    })
}

#[cfg(test)]
pub(crate) fn background_test_style() -> StyleConfig {
    let defaults: FigmentConfig = Figment::new()
        .merge(Toml::string(DEFAULT_CONFIG))
        .extract()
        .unwrap();
    defaults.style
}

#[cfg(test)]
pub(crate) fn background_test_bindings(current: &Bindings) -> Bindings {
    let defaults: FigmentConfig = Figment::new()
        .merge(Toml::string(DEFAULT_CONFIG))
        .extract()
        .unwrap();
    let mut result = Bindings::try_from(defaults.bindings.menus).unwrap();
    let legacy = init_test_config().unwrap();
    let mut overrides = BTreeMap::<Op, Vec<String>>::new();
    for binding in current.list(&Menu::Root) {
        overrides
            .entry(binding.op.clone())
            .or_default()
            .push(binding.raw.clone());
    }
    for (op, keys) in overrides {
        let original: Vec<_> = legacy
            .bindings
            .list(&Menu::Root)
            .filter(|b| b.op == op)
            .map(|b| b.raw.clone())
            .collect();
        if keys != original {
            result.replace_op(
                Menu::Root,
                op,
                &keys.iter().map(String::as_str).collect::<Vec<_>>(),
            );
        }
    }
    result.make_case_insensitive().unwrap();
    result
}

impl Config {
    pub(crate) fn root_menu(&self) -> Option<Menu> {
        self.general.always_show_help.enabled.then_some(Menu::Help)
    }
}

#[cfg(test)]
mod tests {
    use crate::config::style::Color;
    use figment::{
        Figment,
        providers::{Format, Toml},
    };

    use super::{DEFAULT_CONFIG, FigmentConfig};

    #[test]
    fn default_keymap_uses_no_uppercase_or_shift_distinctions() {
        let config: FigmentConfig = Figment::new()
            .merge(Toml::string(DEFAULT_CONFIG))
            .extract()
            .unwrap();
        let mut bindings =
            crate::ops::command::bindings::Bindings::try_from(config.bindings.menus).unwrap();
        bindings.make_case_insensitive().unwrap();
        for menu in [
            crate::ops::command::Menu::Root,
            crate::ops::command::Menu::Branch,
            crate::ops::command::Menu::Commit,
            crate::ops::command::Menu::Fetch,
            crate::ops::command::Menu::Log,
            crate::ops::command::Menu::Push,
            crate::ops::command::Menu::Pull,
            crate::ops::command::Menu::Rebase,
            crate::ops::command::Menu::Remote,
            crate::ops::command::Menu::Reset,
            crate::ops::command::Menu::Revert,
            crate::ops::command::Menu::CherryPick,
            crate::ops::command::Menu::Stash,
        ] {
            for binding in bindings.list(&menu) {
                assert!(
                    !binding.raw.chars().any(|c| c.is_ascii_uppercase()),
                    "{}",
                    binding.raw
                );
                assert!(
                    binding.keys.iter().all(|(mods, _)| mods.is_empty()),
                    "{}",
                    binding.raw
                );
            }
        }
    }

    #[test]
    fn config_merges() {
        let config: FigmentConfig = Figment::new()
            .merge(Toml::string(DEFAULT_CONFIG))
            .merge(Toml::string(
                r#"
                [style]
                hunk_header.bg = "light green"
                "#,
            ))
            .extract()
            .unwrap();

        assert_eq!(config.style.hunk_header.bg, Some(Color::LightGreen));
        assert_eq!(config.style.hunk_header.fg, Some(Color::Cyan));
    }
}
