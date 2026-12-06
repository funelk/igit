use crate::repository::diff::patch::FileDiff;
use std::ops::Range;

#[derive(Debug, Clone)]
pub(crate) struct SourceDiff {
    pub text: String,
    pub snapshot: Option<std::sync::Arc<crate::repository::diff::preview::PreviewSnapshot>>,
    /// Full context is presentation only; mutations use these original hunks.
    pub canonical: Option<Box<SourceDiff>>,
    pub diff_type: DiffType,
    pub file_diffs: Vec<FileDiff>,
    pub commit: Option<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct ChangeBlock {
    pub hunk: usize,
    pub lines: Range<usize>,
    pub number: usize,
    pub total: usize,
    pub added: usize,
    pub deleted: usize,
    pub old_start: u32,
    pub old_end: u32,
    pub new_start: u32,
    pub new_end: u32,
}
impl ChangeBlock {
    pub fn location(&self) -> String {
        let (start, end, side) = if self.added == 0 {
            (self.old_start, self.old_end, "old")
        } else {
            (self.new_start, self.new_end, "new")
        };
        format!("{side} L{start}–{}", end.saturating_sub(1).max(start))
    }

    pub fn label(&self) -> String {
        format!(
            "Block {}/{} · {} · +{} −{}",
            self.number,
            self.total,
            self.location(),
            self.added,
            self.deleted
        )
    }
}

#[derive(Debug, Clone)]
pub(crate) enum DiffType {
    WorkdirToIndex, // i.e. Unstaged
    IndexToTree,    // i.e. Staged
    TreeToTree,
}

#[derive(Debug)]
pub(crate) enum PatchMode {
    Normal,
    Reverse,
}

impl SourceDiff {
    pub(crate) fn change_blocks(&self, file: usize) -> Vec<ChangeBlock> {
        let mut blocks = Vec::new();
        for (hunk, header) in self.file_diffs[file].hunks.iter().enumerate() {
            let mut old = header.header.old_line_start;
            let mut new = header.header.new_line_start;
            let mut active: Option<ChangeBlock> = None;
            for (line, text) in self
                .hunk_content(file, hunk)
                .split_inclusive('\n')
                .enumerate()
            {
                let added = text.starts_with('+');
                let deleted = text.starts_with('-');
                if added || deleted {
                    let block = active.get_or_insert(ChangeBlock {
                        hunk,
                        lines: line..line,
                        number: 0,
                        total: 0,
                        added: 0,
                        deleted: 0,
                        old_start: old,
                        old_end: old,
                        new_start: new,
                        new_end: new,
                    });
                    block.lines.end = line + 1;
                    block.added += usize::from(added);
                    block.deleted += usize::from(deleted);
                } else if text.starts_with('\\') {
                    if let Some(block) = &mut active {
                        block.lines.end = line + 1;
                    }
                } else if let Some(block) = active.take() {
                    blocks.push(block);
                }
                if deleted || text.starts_with(' ') {
                    old += 1;
                }
                if added || text.starts_with(' ') {
                    new += 1;
                }
                if let Some(block) = &mut active {
                    block.old_end = old;
                    block.new_end = new;
                }
            }
            if let Some(block) = active {
                blocks.push(block);
            }
        }
        let total = blocks.len();
        for (index, block) in blocks.iter_mut().enumerate() {
            block.number = index + 1;
            block.total = total;
        }
        blocks
    }

    pub(crate) fn canonical_line(&self, file: usize, hunk: usize, line: usize) -> Option<usize> {
        let Some(canonical) = &self.canonical else {
            return Some(line);
        };
        let original = &canonical.file_diffs.get(file)?.hunks.get(hunk)?.header;
        let display = &self.file_diffs.get(file)?.hunks.get(hunk)?.header;
        let prefix = original
            .old_line_start
            .checked_sub(display.old_line_start)? as usize;
        let mapped = line.checked_sub(prefix)?;
        (mapped < canonical.hunk_content(file, hunk).lines().count()).then_some(mapped)
    }

    /// Partition full context at original hunk boundaries, keeping one display
    /// hunk per actionable Git hunk. Extended context never widens a mutation.
    pub(crate) fn with_full_context(mut self, canonical: SourceDiff) -> Result<Self, String> {
        if self.file_diffs.len() != canonical.file_diffs.len() {
            return Err("File changed while loading full context; refresh".into());
        }
        let mut text = String::new();
        for (file_i, file) in self.file_diffs.iter().enumerate() {
            let original = &canonical.file_diffs[file_i];
            if file.hunks.is_empty() && original.hunks.is_empty() {
                text.push_str(&self.text[file.range.clone()]);
                continue;
            }
            if file.hunks.len() != 1 || original.hunks.is_empty() {
                return Err("File changed while loading full context; refresh".into());
            }
            text.push_str(self.file_diff_header(file_i));
            let full_hunk = &file.hunks[0];
            let lines: Vec<_> = self.hunk_content(file_i, 0).split_inclusive('\n').collect();
            let mut positions = Vec::with_capacity(lines.len() + 1);
            let (mut old, mut new) = (
                full_hunk.header.old_line_start,
                full_hunk.header.new_line_start,
            );
            for line in &lines {
                positions.push((old, new));
                if line.starts_with(' ') || line.starts_with('-') {
                    old += 1;
                }
                if line.starts_with(' ') || line.starts_with('+') {
                    new += 1;
                }
            }
            positions.push((old, new));
            let display_changes: Vec<_> = lines
                .iter()
                .filter(|l| l.starts_with('+') || l.starts_with('-'))
                .copied()
                .collect();
            let original_changes: Vec<_> = original
                .hunks
                .iter()
                .enumerate()
                .flat_map(|(i, _)| canonical.hunk_content(file_i, i).split_inclusive('\n'))
                .filter(|l| l.starts_with('+') || l.starts_with('-'))
                .collect();
            if display_changes != original_changes {
                return Err("File changed while loading full context; refresh".into());
            }
            let mut boundaries = vec![0];
            for (hunk_i, hunk) in original.hunks.iter().enumerate() {
                let start = positions
                    .iter()
                    .position(|pos| {
                        *pos == (hunk.header.old_line_start, hunk.header.new_line_start)
                    })
                    .ok_or("Cannot map full context to original hunks")?;
                let expected = canonical.hunk_content(file_i, hunk_i);
                let count = expected.split_inclusive('\n').count();
                if lines
                    .get(start..start + count)
                    .is_none_or(|part| part.concat() != expected)
                {
                    return Err("File changed while loading full context; refresh".into());
                }
                if hunk_i != 0 {
                    boundaries.push(start);
                }
            }
            boundaries.push(lines.len());
            for part in boundaries.windows(2) {
                let (start, end) = (part[0], part[1]);
                let (old_start, new_start) = positions[start];
                let (old_end, new_end) = positions[end];
                text.push_str(&format!(
                    "@@ -{old_start},{} +{new_start},{} @@\n",
                    old_end - old_start,
                    new_end - new_start
                ));
                for line in &lines[start..end] {
                    text.push_str(line);
                }
            }
        }
        self.file_diffs = crate::repository::diff::patch::Parser::new(&text)
            .parse_diff()
            .map_err(|e| e.to_string())?;
        self.text = text;
        self.canonical = Some(Box::new(canonical));
        Ok(self)
    }

    pub(crate) fn mask_old_hunk(&self, file_i: usize, hunk_i: usize) -> String {
        let content = &self.text[self.file_diffs[file_i].hunks[hunk_i].content.range.clone()];
        mask_hunk_content(content, '-', '+')
    }

    pub(crate) fn mask_new_hunk(&self, file_i: usize, hunk_i: usize) -> String {
        let content = &self.text[self.file_diffs[file_i].hunks[hunk_i].content.range.clone()];
        mask_hunk_content(content, '+', '-')
    }

    pub(crate) fn format_file_patch(&self, file_i: usize) -> String {
        if let Some(canonical) = &self.canonical {
            return canonical.format_file_patch(file_i);
        }
        let mut patch = String::new();
        patch.push_str(self.file_diff_header(file_i));
        for hunk in &self.file_diffs[file_i].hunks {
            patch.push_str(&self.text[hunk.range.clone()]);
        }
        patch
    }

    pub(crate) fn format_hunk_patch(&self, file_i: usize, hunk_i: usize) -> String {
        if let Some(canonical) = &self.canonical {
            return canonical.format_hunk_patch(file_i, hunk_i);
        }
        let mut patch = String::new();
        patch.push_str(self.file_diff_header(file_i));
        patch.push_str(self.hunk(file_i, hunk_i));
        patch
    }

    pub(crate) fn file_diff_header(&self, file_i: usize) -> &str {
        &self.text[self.file_diffs[file_i].header.range.clone()]
    }

    pub(crate) fn hunk(&self, file_i: usize, hunk_i: usize) -> &str {
        &self.text[self.file_diffs[file_i].hunks[hunk_i].range.clone()]
    }

    pub(crate) fn hunk_content(&self, file_index: usize, hunk_index: usize) -> &str {
        &self.text[self.file_diffs[file_index].hunks[hunk_index]
            .content
            .range
            .clone()]
    }

    pub(crate) fn format_line_patch(
        &self,
        file_i: usize,
        hunk_i: usize,
        line_range: Range<usize>,
        mode: PatchMode,
    ) -> String {
        if let Some(canonical) = &self.canonical {
            let Some(start) = self.canonical_line(file_i, hunk_i, line_range.start) else {
                return String::new();
            };
            let Some(end) = line_range
                .end
                .checked_sub(1)
                .and_then(|i| self.canonical_line(file_i, hunk_i, i))
            else {
                return String::new();
            };
            return canonical.format_line_patch(file_i, hunk_i, start..end + 1, mode);
        }
        let hunk = &self.file_diffs[file_i].hunks[hunk_i];
        let file_header = &self.text[self.file_diffs[file_i].header.range.clone()];
        let hunk_header = &self.text[hunk.header.range.clone()];
        let hunk_content = &self.text[hunk.content.range.clone()];

        let modified_content = hunk_content
            .split_inclusive('\n')
            .enumerate()
            .filter_map(|(i, line)| {
                let add = match mode {
                    PatchMode::Normal => '+',
                    PatchMode::Reverse => '-',
                };

                let remove = match mode {
                    PatchMode::Normal => '-',
                    PatchMode::Reverse => '+',
                };

                if line_range.contains(&i) {
                    Some(line.to_string())
                } else if line.starts_with(add) {
                    None
                } else if let Some(stripped) = line.strip_prefix(remove) {
                    Some(format!(" {stripped}"))
                } else {
                    Some(line.to_string())
                }
            })
            .collect::<String>();

        format!("{file_header}{hunk_header}{modified_content}")
    }

    pub(crate) fn hunk_first_changed_line_num(&self, file_i: usize, hunk_i: usize) -> u32 {
        let new_line_start = self.file_diffs[file_i].hunks[hunk_i].header.new_line_start;
        let mut new_line = new_line_start;
        for line in self.hunk_content(file_i, hunk_i).lines() {
            if line.starts_with('+') {
                return new_line;
            }
            if !line.starts_with('-') {
                new_line += 1;
            }
        }
        new_line_start
    }

    pub(crate) fn hunk_line_new_file_num(
        &self,
        file_i: usize,
        hunk_i: usize,
        line_i: usize,
    ) -> u32 {
        let hunk = &self.file_diffs[file_i].hunks[hunk_i];
        let non_minus_before = self
            .hunk_content(file_i, hunk_i)
            .lines()
            .take(line_i)
            .filter(|l| l.starts_with(' ') || l.starts_with('+'))
            .count() as u32;
        hunk.header.new_line_start + non_minus_before
    }

    pub(crate) fn file_line_of_first_diff(&self, file_i: usize, hunk_i: usize) -> usize {
        let hunk = &self.file_diffs[file_i].hunks[hunk_i];
        let line = hunk.header.new_line_start as usize;

        let hunk_content = &self.text[hunk.content.range.clone()];
        for (i, content_line) in hunk_content.lines().enumerate() {
            if content_line.starts_with('+') || content_line.starts_with('-') {
                return line + i;
            }
        }
        line
    }
}

fn mask_hunk_content(content: &str, keep: char, mask: char) -> String {
    let mut result = String::new();

    content.split_inclusive('\n').for_each(|line| {
        if line.starts_with(mask) {
            if line.ends_with("\r\n") {
                for _ in 0..(line.len() - 2) {
                    result.push(' ');
                }
                result.push_str("\r\n");
            } else if line.ends_with('\n') {
                for _ in 0..(line.len() - 1) {
                    result.push(' ');
                }
                result.push('\n');
            }
        } else if line.starts_with(keep) {
            result.push(' ');
            result.push_str(&line[1..]);
        } else if !line.starts_with('\\') {
            result.push_str(line);
        }
    });

    result
}
