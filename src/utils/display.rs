//! Shared terminal-safe escaping for strings and paths; no UI or repository state.
use std::path::Path;
pub(crate) fn display_text(value: &str) -> String {
    value
        .chars()
        .flat_map(|ch| {
            if ch.is_control() {
                ch.escape_default().collect::<Vec<_>>()
            } else {
                vec![ch]
            }
        })
        .collect()
}

pub(crate) fn display_path(value: &Path) -> String {
    display_text(&value.to_string_lossy())
}
