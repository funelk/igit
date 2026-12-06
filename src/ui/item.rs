use crate::repository::refs::Reference as Ref;
use std::borrow::Cow;

use crate::config::style::Style;

use crate::config::Config;
use crate::repository::diff::patch::Status;
use crate::ui::layout::{Opts, opts};
use crate::ui::{UiTree, layout_span};
use crate::view_model::document::Item;
use crate::view_model::document::item::{ItemData, SectionHeader};
use crate::view_model::syntax as highlight;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

/// Options for a row holding an item, honouring `general.wrap_lines`.
pub(crate) fn row_opts(config: &Config) -> Opts<u16> {
    if config.general.wrap_lines {
        opts().fill_x()
    } else {
        opts().fill_x().no_wrap()
    }
}

/// Lays out an [`Item`] as spans in the caller's container, which is expected to
/// be a single row.
///
/// Every span is patched onto `base`, letting the caller supply a background
/// style such as the selection highlight.
pub(crate) fn layout_item<'a>(
    layout: &mut UiTree<'a>,
    item: &'a Item,
    config: &Config,
    base: Style,
) {
    let style = &config.style;
    if !config.general.legacy_ui {
        // Synchronous CLI pages retain their existing five-group document.
        let synchronous_group = matches!(
            item.data,
            ItemData::AllUnstaged(_)
                | ItemData::AllUntracked(_)
                | ItemData::Header(SectionHeader::Stashes | SectionHeader::RecentCommits)
        );
        let groups: &[_] = if synchronous_group {
            &crate::view_model::groups::StatusGroup::LEGACY
        } else {
            &crate::view_model::groups::StatusGroup::MODERN
        };
        for (index, group) in groups.iter().enumerate() {
            if item.id == group.id() {
                layout_span(
                    layout,
                    (
                        format!("#{} ", index + 1).into(),
                        base.patch(Style::from(&style.section_header)),
                    ),
                );
                break;
            }
        }
    }

    if !config.general.legacy_ui {
        for index in 0..3usize {
            if item.id == crate::view_model::document::hash(("refs-group", index)) {
                layout_span(
                    layout,
                    (
                        format!("#{} ", index + 1).into(),
                        base.patch(Style::from(&style.section_header)),
                    ),
                );
                break;
            }
        }
    }
    if !config.general.legacy_ui && item.id == crate::view_model::document::hash("commit-graph") {
        layout_span(
            layout,
            ("#1 ".into(), base.patch(Style::from(&style.section_header))),
        );
    }
    match &item.data {
        ItemData::LazyFile { key, code } => {
            let status = match code {
                'A' => "added",
                'D' => "deleted",
                'U' => "unmerged",
                'R' => "renamed",
                'C' => "copied",
                _ => "modified",
            };
            layout_file_header(
                layout,
                status,
                display_node_path(&key.path, item.depth, config),
                config,
                base,
            );
        }
        ItemData::Directory { path, .. }
        | ItemData::ChangesDirectory { path, .. }
        | ItemData::ReviewDirectory { path } => {
            layout_span(
                layout,
                (
                    format!("{}/", display_node_path(path, item.depth, config)).into(),
                    base.patch(Style::from(&style.section_header)),
                ),
            );
        }
        ItemData::UntrackedDirectory { path, .. } => {
            layout_span(
                layout,
                (
                    format!(
                        "{}/",
                        path.file_name()
                            .unwrap_or(path.as_os_str())
                            .to_string_lossy()
                    )
                    .into(),
                    base.patch(Style::from(&style.section_header)),
                ),
            );
        }
        ItemData::GroupTitle { name, count } => {
            let suffix = count.map_or_else(|| " (loading...)".into(), |n| format!(" ({n})"));
            layout_span(
                layout,
                (
                    format!("{name}{suffix}").into(),
                    base.patch(Style::from(&style.section_header)),
                ),
            );
        }
        ItemData::PagedGroupTitle {
            name,
            loaded,
            more,
            loading,
        } => {
            layout_span(
                layout,
                (
                    format!(
                        "{name} ({loaded} loaded{}){}",
                        if *more { " · more available" } else { "" },
                        if *loading { " · loading…" } else { "" }
                    )
                    .into(),
                    base.patch(Style::from(&style.section_header)),
                ),
            );
        }
        ItemData::GraphMore => {
            layout_span(
                layout,
                (
                    "Load more commits… (Enter / → / click)".into(),
                    base.patch(Style::from(&style.menu.key)),
                ),
            );
        }
        ItemData::RefsMore { .. } => {
            layout_span(
                layout,
                (
                    "Load more refs… (Enter / → / click)".into(),
                    base.patch(Style::from(&style.menu.key)),
                ),
            );
        }
        ItemData::ScopeLabel(scope) => {
            layout_span(
                layout,
                (
                    format!("Scope: {scope}").into(),
                    base.patch(Style::from(&style.separator)),
                ),
            );
        }
        ItemData::Raw(content) => {
            layout_span(layout, (content.as_str().into(), base));
        }
        ItemData::AllChanges(paths) => {
            layout_span(
                layout,
                (
                    "Changes".into(),
                    base.patch(Style::from(&style.section_header)),
                ),
            );
            layout_span(layout, (format!(" ({})", paths.len()).into(), base));
        }
        ItemData::AllUnstaged(count) => {
            layout_span(
                layout,
                (
                    "Unstaged changes".into(),
                    base.patch(Style::from(&style.section_header)),
                ),
            );
            layout_span(layout, (format!(" ({count})").into(), base));
        }
        ItemData::AllStaged(count) => {
            layout_span(
                layout,
                (
                    "Staged changes".into(),
                    base.patch(Style::from(&style.section_header)),
                ),
            );
            layout_span(layout, (format!(" ({count})").into(), base));
        }
        ItemData::AllUntracked(paths) => {
            layout_span(
                layout,
                (
                    if !config.general.legacy_ui {
                        format!("Untracked files ({})", paths.len()).into()
                    } else {
                        "Untracked files".into()
                    },
                    base.patch(Style::from(&style.section_header)),
                ),
            );
        }
        ItemData::Reference { kind, prefix } => {
            layout_span(layout, ((*prefix).into(), base));
            layout_reference(layout, kind, config, base);
        }
        ItemData::Commit {
            graph,
            short_id,
            associated_references,
            summary,
            author,
            age,
            ..
        } => {
            if !config.general.legacy_ui && !graph.is_empty() {
                layout_compact_commit(
                    layout,
                    graph,
                    short_id,
                    associated_references,
                    summary,
                    author,
                    age,
                    config,
                    base,
                );
                return;
            }
            if !graph.is_empty() {
                layout_span(layout, (graph.as_str().into(), base));
            }

            layout_span(
                layout,
                (
                    short_id.as_str().into(),
                    base.patch(Style::from(&style.hash)),
                ),
            );

            layout.row(row_opts(config), |layout| {
                for reference in associated_references {
                    layout_span(layout, (" ".into(), base));
                    layout_reference(layout, reference, config, base);
                }

                layout_span(layout, (" ".into(), base));
                layout_span(layout, (summary.as_str().into(), base));
            });

            layout_span(layout, (" ".into(), base));
            layout_span(
                layout,
                (
                    truncate(author, config.general.log_author_width),
                    base.patch(Style::from(&style.author)),
                ),
            );
            layout_span(layout, (" ".into(), base));
            layout_span(
                layout,
                (age.as_str().into(), base.patch(Style::from(&style.age))),
            );
            layout_span(layout, (" ".into(), base));
        }
        ItemData::UntrackedLine { preview, line_i } => {
            let text = &preview.file.text[preview.lines[*line_i].clone()];
            if let Some(highlights) = &preview.highlights {
                for (range, tint) in highlights.get_line_highlights(*line_i) {
                    layout_span(
                        layout,
                        (
                            text[range.clone()].replace('\t', "    ").into(),
                            base.patch(*tint),
                        ),
                    );
                }
            } else {
                layout_span(layout, (text.replace('\t', "    ").into(), base));
            }
        }
        ItemData::Untracked(path) => {
            if !config.general.legacy_ui {
                let name = if item.depth > 1 {
                    let basename =
                        std::path::Path::new(path.file_name().unwrap_or(path.as_os_str()));
                    let mut name = crate::utils::display::display_path(basename);
                    if crate::repository::status::is_directory_hint(path) {
                        name.push('/');
                    }
                    name
                } else {
                    crate::utils::display::display_path(path)
                };
                layout_file_header(layout, "untracked", name, config, base);
            } else {
                layout_span(
                    layout,
                    (
                        if item.depth > 1 {
                            let name = path
                                .file_name()
                                .unwrap_or(path.as_os_str())
                                .to_string_lossy();
                            if crate::repository::status::is_directory_hint(path) {
                                format!("{name}/").into()
                            } else {
                                name
                            }
                        } else {
                            path.to_string_lossy()
                        },
                        base.patch(Style::from(&style.file_header)),
                    ),
                );
            }
        }
        ItemData::Delta { diff, file_i, .. } => {
            let file_diff = &diff.file_diffs[*file_i];

            let status = format!("{:?}", file_diff.header.status).to_lowercase();
            let display =
                |path: &str| display_node_path(std::path::Path::new(path), item.depth, config);
            let path = match file_diff.header.status {
                Status::Renamed | Status::Copied => format!(
                    "{} -> {}",
                    display(&file_diff.header.old_file.fmt(&diff.text)),
                    display(&file_diff.header.new_file.fmt(&diff.text))
                ),
                Status::Deleted => display(&file_diff.header.old_file.fmt(&diff.text)),
                _ => display(&file_diff.header.new_file.fmt(&diff.text)),
            };
            layout_file_header(layout, &status, path, config, base);
        }
        ItemData::ChangeBlock {
            diff,
            file_i,
            block,
        } => {
            let header = &diff.file_diffs[*file_i].header;
            let path = if matches!(header.status, Status::Deleted) {
                header.old_file.fmt(&diff.text)
            } else {
                header.new_file.fmt(&diff.text)
            };
            layout_span(
                layout,
                (
                    format!(
                        "{} · {}",
                        block.label(),
                        crate::utils::display::display_text(&path)
                    )
                    .into(),
                    base.patch(Style::from(&style.block_header)),
                ),
            );
        }
        ItemData::Hunk {
            diff,
            file_i,
            hunk_i,
        } => {
            let hunk = &diff.file_diffs[*file_i].hunks[*hunk_i];
            let content: Cow<'_, str> = if let Some(canonical) = &diff.canonical {
                let original = &canonical.file_diffs[*file_i].hunks[*hunk_i];
                format!(
                    "{} [full context]",
                    canonical.text[original.header.range.clone()].trim_end()
                )
                .into()
            } else {
                diff.text[hunk.header.range.clone()].into()
            };
            layout_span(
                layout,
                (content, base.patch(Style::from(&style.hunk_header))),
            );
        }
        ItemData::DetailFile { path, .. } => {
            layout_span(
                layout,
                (
                    display_node_path(path, item.depth, config).into(),
                    base.patch(Style::from(&style.file_header)),
                ),
            );
        }
        ItemData::SplitLine(row) => {
            for item in [row.old.as_deref(), row.new.as_deref()]
                .into_iter()
                .flatten()
            {
                layout_item(layout, item, config, base);
            }
        }
        ItemData::HunkLine {
            diff,
            file_i,
            hunk_i,
            line_range,
            line_i,
            ..
        } => {
            let hunk_line = &diff.hunk_content(*file_i, *hunk_i)[line_range.clone()];
            let hunk_highlights = if let Some(prepared) = diff.syntax.prepared() {
                prepared.get(&(*file_i, *hunk_i)).cloned()
            } else {
                Some(highlight::highlight_hunk(config, diff, *file_i, *hunk_i))
            };
            let Some(hunk_highlights) = hunk_highlights else {
                let tint = if hunk_line.starts_with('+') {
                    &style.diff_highlight.tag_new
                } else if hunk_line.starts_with('-') {
                    &style.diff_highlight.tag_old
                } else {
                    &style.diff_highlight.unchanged_old
                };
                layout_span(
                    layout,
                    (
                        hunk_line.replace('\t', "    ").into(),
                        base.patch(Style::from(tint)),
                    ),
                );
                return;
            };

            for (highlight_range, highlight_style) in hunk_highlights.get_line_highlights(*line_i) {
                layout_span(
                    layout,
                    (
                        hunk_line[highlight_range.clone()]
                            .replace('\t', "    ")
                            .into(),
                        base.patch(*highlight_style),
                    ),
                );
            }
        }
        ItemData::Stash { message, id, .. } => {
            layout_span(
                layout,
                (
                    format!("stash@{id}").into(),
                    base.patch(Style::from(&style.hash)),
                ),
            );
            layout_span(layout, (format!(" {message}").into(), base));
        }
        ItemData::Header(header) => {
            let content: Cow<str> = match header {
                SectionHeader::Remote(remote) => format!("Remote {remote}").into(),
                SectionHeader::Tags => "Tags".into(),
                SectionHeader::Branches => "Branches".into(),
                SectionHeader::NoBranch => "No branch".into(),
                SectionHeader::OnBranch(branch) => format!("On branch {branch}").into(),
                SectionHeader::Rebase(head, onto) => format!("Rebasing {head} onto {onto}").into(),
                SectionHeader::Merge(head) => format!("Merging {head}").into(),
                SectionHeader::Revert(head) => format!("Reverting {head}").into(),
                SectionHeader::CherryPick(head) => format!("Cherry-picking {head}").into(),
                SectionHeader::Stashes => "Stashes".into(),
                SectionHeader::RecentCommits => "Recent commits".into(),
                SectionHeader::Commit(oid) => format!("commit {oid}").into(),
                SectionHeader::StashRef(stash_ref) => stash_ref.as_str().into(),
                SectionHeader::StagedChanges(count) => format!("Staged changes ({count})").into(),
                SectionHeader::UnstagedChanges(count) => {
                    format!("Unstaged changes ({count})").into()
                }
                SectionHeader::UntrackedFiles(count) => format!("Untracked files ({count})").into(),
                SectionHeader::Blame(file, commit) => format!("Blame {file} @ {commit}").into(),
            };

            layout_span(
                layout,
                (content, base.patch(Style::from(&style.section_header))),
            );
        }
        ItemData::BranchStatus(upstream, ahead, behind) => {
            let content = if *ahead == 0 && *behind == 0 {
                format!("Your branch is up to date with '{upstream}'.")
            } else if *ahead > 0 && *behind == 0 {
                format!("Your branch is ahead of '{upstream}' by {ahead} commit(s).")
            } else if *ahead == 0 && *behind > 0 {
                format!("Your branch is behind '{upstream}' by {behind} commit(s).")
            } else {
                format!(
                    "Your branch and '{upstream}' have diverged,\nand have {ahead} and {behind} different commits each, respectively."
                )
            };

            layout_span(layout, (content.into(), base));
        }
        ItemData::Error(err) => {
            layout_span(layout, (err.as_str().into(), base));
        }
        ItemData::BlameHeader {
            short_hash,
            summary,
            ..
        } => {
            layout_span(
                layout,
                (
                    format!("{short_hash:<8}").into(),
                    base.patch(Style::from(&style.hash)),
                ),
            );
            layout_span(layout, (" ".into(), base));
            layout_span(layout, (summary.as_str().into(), base));
        }
        ItemData::BlameCodeLine {
            blame_file,
            line_i,
            line_num,
            content,
            ..
        } => {
            let base = base.patch(Style::from(&style.blame.code_line));

            layout_span(
                layout,
                (
                    format!("{line_num:>4} ").into(),
                    base.patch(Style::from(&style.blame.line_num)),
                ),
            );

            if let Some(highlights) = &blame_file.highlights {
                for (range, highlight_style) in highlights.get_line_highlights(*line_i) {
                    if !range.is_empty() && range.end <= content.len() {
                        layout_span(
                            layout,
                            (
                                content[range.clone()].replace('\t', "    ").into(),
                                base.patch(*highlight_style),
                            ),
                        );
                    }
                }
            } else {
                layout_span(layout, (content.replace('\t', "    ").into(), base));
            }
        }
    }
}

/// Cuts `text` down to `width` columns, the last of which is an ellipsis.
pub(super) fn truncate(text: &str, width: usize) -> Cow<'_, str> {
    if text.width() <= width {
        return Cow::Borrowed(text);
    }

    // The ellipsis takes a column of its own, leaving nothing to show at width 0.
    if width == 0 {
        return Cow::Borrowed("");
    }

    let mut truncated = String::new();
    let mut taken = 0;

    for grapheme in text.graphemes(true) {
        if taken + grapheme.width() > width - 1 {
            break;
        }

        truncated.push_str(grapheme);
        taken += grapheme.width();
    }

    truncated.push('…');
    Cow::Owned(truncated)
}

fn layout_reference<'a>(layout: &mut UiTree<'a>, reference: &'a Ref, config: &Config, base: Style) {
    let (name, style) = match reference {
        Ref::Tag(tag) => (tag.as_str(), Some(&config.style.tag)),
        Ref::Head(branch) => (branch.as_str(), Some(&config.style.branch)),
        Ref::Remote(remote) => (remote.as_str(), Some(&config.style.remote)),
        // Other refs (e.g. stashes) have no dedicated style.
        Ref::Other(other) => (other.as_str(), None),
    };

    if let Some(style) = style {
        layout_span(layout, (name.into(), base.patch(Style::from(style))));
    } else {
        layout_span(layout, (name.into(), base));
    }
}

fn display_node_path(path: &std::path::Path, depth: usize, config: &Config) -> String {
    let path = if !config.general.legacy_ui && depth > 1 {
        std::path::Path::new(path.file_name().unwrap_or(path.as_os_str()))
    } else {
        path
    };
    crate::utils::display::display_path(path)
}

fn layout_file_header(
    layout: &mut UiTree<'_>,
    status: &str,
    path: String,
    config: &Config,
    base: Style,
) {
    let status_style = if !config.general.legacy_ui {
        match status {
            "added" | "untracked" => &config.style.file_status.added,
            "deleted" => &config.style.file_status.deleted,
            "modified" => &config.style.file_status.modified,
            "renamed" | "copied" => &config.style.file_status.renamed,
            "unmerged" => &config.style.file_status.unmerged,
            _ => &config.style.separator,
        }
    } else {
        &config.style.file_header
    };
    let prefix = if config.general.legacy_ui {
        format!("{status:8}   ")
    } else {
        let code = match status {
            "modified" => 'M',
            "added" => 'A',
            "deleted" => 'D',
            "renamed" => 'R',
            "copied" => 'C',
            "unmerged" => 'U',
            "untracked" => '?',
            _ => '?',
        };
        format!("{code} ")
    };
    layout_span(
        layout,
        (prefix.into(), base.patch(Style::from(status_style))),
    );
    layout_span(
        layout,
        (
            path.into(),
            base.patch(Style::from(&config.style.file_header)),
        ),
    );
}

#[allow(clippy::too_many_arguments)]
fn layout_compact_commit(
    layout: &mut UiTree<'_>,
    graph: &str,
    short_id: &str,
    refs: &[Ref],
    summary: &str,
    author: &str,
    age: &str,
    config: &Config,
    base: Style,
) {
    use crate::config::style::Color;
    const COLORS: [Color; 6] = [
        Color::Yellow,
        Color::Magenta,
        Color::LightBlue,
        Color::Green,
        Color::Cyan,
        Color::Red,
    ];
    // Metadata remains aligned even as the number of graph lanes changes.
    let hash = truncate(short_id, 8).into_owned();
    layout_span(
        layout,
        (
            format!("{hash:8} ").into(),
            base.patch(Style::from(&config.style.hash)),
        ),
    );
    let name = truncate(author, config.general.log_author_width.min(10));
    let pad = config
        .general
        .log_author_width
        .min(10)
        .saturating_sub(name.width());
    layout_span(
        layout,
        (
            format!("{name}{} ", " ".repeat(pad)).into(),
            base.patch(Style {
                fg: Some(COLORS[crate::view_model::document::hash(author) as usize % COLORS.len()]),
                ..Style::new()
            }),
        ),
    );
    for (column, glyph) in graph.chars().enumerate() {
        layout_span(
            layout,
            (
                glyph.to_string().into(),
                base.patch(Style {
                    fg: Some(COLORS[(column / 2) % COLORS.len()]),
                    ..Style::new()
                }),
            ),
        );
    }
    layout_span(layout, (format!(" {summary}").into(), base));
    if let Some(reference) = refs.first() {
        let name = truncate(reference.shorthand(), 28);
        let more = if refs.len() > 1 {
            format!(" +{}", refs.len() - 1)
        } else {
            String::new()
        };
        layout_span(
            layout,
            (
                format!("  [{name}{more}]").into(),
                base.patch(Style::from(&config.style.branch)),
            ),
        );
    }
    layout_span(
        layout,
        (
            format!("  {age}").into(),
            base.patch(Style::from(&config.style.separator)),
        ),
    );
}
