use crate::config::style::{Color, Modifier, Style};
use crate::{Result, config::Config, error::Error};
use crossterm::{
    QueueableCommand,
    cursor::{self, MoveTo},
    event::{DisableMouseCapture, EnableMouseCapture, Event},
    style::{Attribute, Colors, Print, SetAttribute, SetColors},
    terminal::{
        Clear, ClearType, EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode,
        enable_raw_mode,
    },
};
use std::io::{self, Stdout, Write, stdout};
use std::time::Duration;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

pub type Term = TermBackend;

/// Compatibility names for existing test adapters; production frames use FrameBuffer/FrameCell.
pub type TestBuffer = FrameBuffer;
#[allow(dead_code)]
pub type TestCell = FrameCell;

pub fn backend() -> TermBackend {
    TermBackend::Crossterm(stdout())
}

pub enum TermBackend {
    Crossterm(Stdout),
    #[allow(dead_code)]
    Test {
        buffer: FrameBuffer,
        events: Vec<Event>,
    },
}

#[derive(Clone, PartialEq)]
pub struct FrameCell {
    pub symbol: String,
    pub fg: Color,
    pub bg: Color,
    pub modifier: Modifier,
    pub(crate) continuation: bool,
}

impl Default for FrameCell {
    fn default() -> Self {
        FrameCell {
            symbol: " ".to_string(),
            fg: Color::Reset,
            bg: Color::Reset,
            modifier: Modifier::empty(),
            continuation: false,
        }
    }
}

impl FrameCell {
    fn set(&mut self, symbol: &str, style: &Style) {
        self.symbol.clear();
        self.symbol.push_str(symbol);

        if let Some(fg) = style.fg {
            self.fg = fg;
        }
        if let Some(bg) = style.bg {
            self.bg = bg;
        }
        self.modifier.insert(style.add_modifier);
        self.modifier.remove(style.sub_modifier);
    }
}

#[derive(Clone)]
pub struct FrameBuffer {
    pub cells: Vec<FrameCell>,
    pub width: u16,
    pub height: u16,
    cursor: (u16, u16),
}

impl FrameBuffer {
    pub fn new(width: u16, height: u16) -> Self {
        FrameBuffer {
            cells: vec![FrameCell::default(); width as usize * height as usize],
            width,
            height,
            cursor: (0, 0),
        }
    }

    fn clear(&mut self) {
        self.cells.fill(FrameCell::default());
    }

    fn cell_mut(&mut self, x: u16, y: u16) -> Option<&mut FrameCell> {
        if x >= self.width || y >= self.height {
            return None;
        }

        self.cells
            .get_mut(y as usize * self.width as usize + x as usize)
    }

    fn erase_glyph_at(&mut self, x: u16, y: u16) {
        if x >= self.width || y >= self.height {
            return;
        }
        let row = y as usize * self.width as usize;
        let mut start = x as usize;
        while start > 0 && self.cells[row + start].continuation {
            start -= 1;
        }
        let width = self.cells[row + start].symbol.width().max(1);
        for at in start..(start + width).min(self.width as usize) {
            self.cells[row + at] = FrameCell::default();
        }
    }

    fn print(&mut self, text: &str, style: &Style) {
        let (mut x, y) = self.cursor;

        for grapheme in text.graphemes(true) {
            let grapheme_width = grapheme.width() as u16;
            if grapheme_width == 0 || x >= self.width {
                continue;
            }

            for at in x..x.saturating_add(grapheme_width).min(self.width) {
                self.erase_glyph_at(at, y);
            }
            if let Some(cell) = self.cell_mut(x, y) {
                *cell = FrameCell::default();
                cell.set(grapheme, style);
            }
            x += 1;

            for _ in 1..grapheme_width {
                if x >= self.width {
                    break;
                }

                if let Some(cell) = self.cell_mut(x, y) {
                    *cell = FrameCell {
                        continuation: true,
                        ..FrameCell::default()
                    };
                }
                x += 1;
            }
        }

        self.cursor = (x, y);
    }
}

impl TermBackend {
    pub(crate) fn queue_move_cursor(&mut self, x: u16, y: u16) -> Result<()> {
        match self {
            TermBackend::Crossterm(t) => crossterm::queue!(t, MoveTo(x, y)).map_err(Error::Term),
            TermBackend::Test { buffer, .. } => {
                buffer.cursor = (x, y);
                Ok(())
            }
        }
    }

    pub fn queue_print(&mut self, text: &str, style: &Style) -> Result<()> {
        match self {
            TermBackend::Crossterm(t) => {
                print_crossterm_span(text, style, t).map_err(Error::Term)?;

                Ok(())
            }
            TermBackend::Test { buffer, .. } => {
                buffer.print(text, style);
                Ok(())
            }
        }
    }
}

const ATTRS: &[(Modifier, Attribute)] = &[
    (Modifier::BOLD, Attribute::Bold),
    (Modifier::DIM, Attribute::Dim),
    (Modifier::ITALIC, Attribute::Italic),
    (Modifier::UNDERLINED, Attribute::Underlined),
    (Modifier::SLOW_BLINK, Attribute::SlowBlink),
    (Modifier::RAPID_BLINK, Attribute::RapidBlink),
    (Modifier::REVERSED, Attribute::Reverse),
    (Modifier::HIDDEN, Attribute::Hidden),
    (Modifier::CROSSED_OUT, Attribute::CrossedOut),
];

fn print_crossterm_span(text: &str, style: &Style, t: &mut Stdout) -> Result<(), io::Error> {
    let fg = style.fg.unwrap_or(Color::Reset);
    let bg = style.bg.unwrap_or(Color::Reset);

    crossterm::queue!(t, SetAttribute(Attribute::Reset))?;

    for (modifier, attribute) in ATTRS {
        if style.add_modifier.contains(*modifier) {
            crossterm::queue!(t, SetAttribute(*attribute))?;
        }
    }

    crossterm::queue!(t, SetColors(Colors::new(fg.into(), bg.into())))?;
    crossterm::queue!(t, Print(text))?;
    Ok(())
}

impl TermBackend {
    pub(crate) fn size(&self) -> io::Result<(u16, u16)> {
        match self {
            TermBackend::Crossterm(_) => crossterm::terminal::size(),
            TermBackend::Test { buffer, .. } => Ok((buffer.width, buffer.height)),
        }
    }

    pub(crate) fn clear(&mut self) -> io::Result<()> {
        match self {
            TermBackend::Crossterm(t) => crossterm::queue!(t, Clear(ClearType::All)),
            TermBackend::Test { buffer, .. } => {
                buffer.clear();
                Ok(())
            }
        }
    }

    pub(crate) fn flush(&mut self) -> io::Result<()> {
        match self {
            TermBackend::Crossterm(t) => t.flush(),
            TermBackend::Test { .. } => Ok(()),
        }
    }
}

impl TermBackend {
    pub fn setup_term(&mut self, config: &Config) -> io::Result<()> {
        match self {
            TermBackend::Crossterm(crossterm_backend) => {
                enable_raw_mode()?;
                crossterm_backend.queue(EnterAlternateScreen)?;
                crossterm_backend.queue(cursor::Hide)?;
                if config.general.mouse_support {
                    crossterm_backend.queue(EnableMouseCapture)?;
                }
            }
            TermBackend::Test { .. } => {}
        }

        self.flush()
    }

    pub fn reset_term(&mut self, config: &Config) -> io::Result<()> {
        match self {
            TermBackend::Crossterm(crossterm_backend) => {
                if config.general.mouse_support {
                    crossterm_backend.queue(DisableMouseCapture)?;
                }
                crossterm_backend.queue(cursor::Show)?;
                crossterm_backend.queue(LeaveAlternateScreen)?;
                disable_raw_mode()?;
            }
            TermBackend::Test { .. } => {}
        }

        self.flush()
    }

    pub(crate) fn reset_term_stay_on_alt_screeen(
        &mut self,
        config: &Config,
    ) -> Result<(), io::Error> {
        match self {
            TermBackend::Crossterm(crossterm_backend) => {
                if config.general.mouse_support {
                    crossterm_backend.queue(DisableMouseCapture)?;
                }
                crossterm_backend.queue(cursor::Show)?;
                disable_raw_mode()?;
            }
            TermBackend::Test { .. } => {}
        }

        self.flush()
    }

    pub fn poll_event(&self, timeout: Duration) -> Result<bool> {
        match self {
            TermBackend::Crossterm(_) => crossterm::event::poll(timeout).map_err(Error::Term),
            TermBackend::Test { events, .. } => {
                if events.is_empty() {
                    Err(Error::NoMoreEvents)
                } else {
                    Ok(true)
                }
            }
        }
    }

    /// Read only an already queued event; batching must never wait for input.
    pub(crate) fn try_read_event(&mut self) -> Result<Option<Event>> {
        match self {
            TermBackend::Test { events, .. } => Ok(events.pop()),
            _ if self.poll_event(Duration::ZERO)? => self.read_event().map(Some),
            _ => Ok(None),
        }
    }

    pub fn read_event(&mut self) -> Result<Event> {
        match self {
            TermBackend::Crossterm(_) => crossterm::event::read().map_err(Error::Term),
            TermBackend::Test { events, .. } => events.pop().ok_or(Error::NoMoreEvents),
        }
    }
}

/// A row-local run of changed cells, ready to write without an intermediate clear.
#[derive(Debug)]
pub(crate) struct FrameRun {
    pub x: u16,
    pub y: u16,
    pub text: String,
    pub style: Style,
}

impl FrameBuffer {
    pub(crate) fn changed_runs(&self, previous: Option<&Self>) -> Vec<FrameRun> {
        let previous = previous.filter(|p| (p.width, p.height) == (self.width, self.height));
        let mut runs = Vec::new();
        for y in 0..self.height {
            let mut x = 0;
            while x < self.width {
                let index = y as usize * self.width as usize + x as usize;
                let cell = &self.cells[index];
                if cell.continuation || previous.is_some_and(|p| p.cells[index] == *cell) {
                    x += 1;
                    continue;
                }
                let start = x;
                let style = Style {
                    fg: Some(cell.fg),
                    bg: Some(cell.bg),
                    add_modifier: cell.modifier,
                    ..Style::new()
                };
                let mut text = String::new();
                while x < self.width {
                    let index = y as usize * self.width as usize + x as usize;
                    let next = &self.cells[index];
                    if next.continuation {
                        x += 1;
                        continue;
                    }
                    if (next.fg, next.bg, next.modifier) != (cell.fg, cell.bg, cell.modifier)
                        || previous.is_some_and(|p| p.cells[index] == *next)
                    {
                        break;
                    }
                    text.push_str(&next.symbol);
                    x += 1;
                }
                runs.push(FrameRun {
                    x: start,
                    y,
                    text,
                    style,
                });
            }
        }
        runs
    }
}

impl TermBackend {
    pub(crate) fn present(
        &mut self,
        frame: FrameBuffer,
        previous: &mut Option<FrameBuffer>,
    ) -> Result<()> {
        match self {
            Self::Test { buffer, .. } => *buffer = frame.clone(),
            Self::Crossterm(out) => {
                let runs = frame.changed_runs(previous.as_ref());
                if !runs.is_empty() {
                    crossterm::queue!(out, crossterm::terminal::BeginSynchronizedUpdate)
                        .map_err(Error::Term)?;
                    let result = (|| -> std::io::Result<()> {
                        for run in runs {
                            crossterm::queue!(out, MoveTo(run.x, run.y))?;
                            print_crossterm_span(&run.text, &run.style, out)?;
                        }
                        Ok(())
                    })();
                    // Always release synchronized rendering, even if a write failed.
                    let end = crossterm::queue!(out, crossterm::terminal::EndSynchronizedUpdate);
                    result.map_err(Error::Term)?;
                    end.map_err(Error::Term)?;
                    out.flush().map_err(Error::Term)?;
                }
            }
        }
        *previous = Some(frame);
        Ok(())
    }
}

#[cfg(test)]
mod frame_tests {
    use super::{Color, FrameBuffer, Style, TermBackend};

    #[test]
    fn identical_frames_emit_nothing_and_footer_changes_are_local() {
        let mut previous = FrameBuffer::new(30, 5);
        previous.print("repository content", &Style::new());
        assert!(previous.changed_runs(Some(&previous)).is_empty());
        let mut next = previous.clone();
        next.cursor = (0, 4);
        next.print("Loading", &Style::new());
        let runs = next.changed_runs(Some(&previous));
        assert!(!runs.is_empty());
        assert!(runs.iter().all(|r| r.y == 4));
    }

    #[test]
    fn differential_runs_restore_wide_glyphs_styles_and_shorter_lines() {
        let mut old = FrameBuffer::new(20, 3);
        old.print("你好 old text", &Style::new());
        let mut next = FrameBuffer::new(20, 3);
        next.print(
            "a界",
            &Style {
                fg: Some(Color::Green),
                ..Style::new()
            },
        );
        let mut output = TermBackend::Test {
            buffer: old.clone(),
            events: vec![],
        };
        for run in next.changed_runs(Some(&old)) {
            output.queue_move_cursor(run.x, run.y).unwrap();
            output.queue_print(&run.text, &run.style).unwrap();
        }
        let TermBackend::Test { buffer, .. } = output else {
            unreachable!()
        };
        assert!(buffer.cells == next.cells);
        let mut wide = FrameBuffer::new(20, 3);
        wide.print("你好", &Style::new());
        assert!(
            wide.changed_runs(Some(&next))
                .iter()
                .all(|r| !r.text.is_empty())
        );
        assert!(!FrameBuffer::new(10, 3).changed_runs(Some(&wide)).is_empty());
    }

    #[test]
    fn an_overlay_erases_a_wide_glyph_crossing_its_left_edge() {
        let mut buffer = FrameBuffer::new(10, 2);
        buffer.print("界", &Style::new());
        buffer.cursor = (1, 0);
        buffer.print("│", &Style::new());
        assert_eq!(buffer.cells[0].symbol, " ");
        assert_eq!(buffer.cells[1].symbol, "│");
        assert!(!buffer.cells[1].continuation);
    }
}
