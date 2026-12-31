//! [`Layout`]: opens a clause that is too long for one line.
//!
//! The renderer marks where lines may start while it makes the text. One pass
//! measures what is between the marks, and a second one writes it, so the time
//! is proportional to the length of the text before and after. Neither pass
//! recurses.

use super::RenderError;

/// Parts of a text that get lines of their own together.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Group {
    /// Between two brackets, of which the second has its own line too.
    Bracket,
    /// Behind a keyword.
    Body,
    /// `and` within `or`, or either within a list: the first part stays on
    /// the line, and the others are below it, one step further in.
    Hanging,
    /// An annotation behind its own annotations.
    Flat,
    /// Behind the keyword of a frame: one step further in than its clauses.
    Header,
}

impl Group {
    /// How far the parts are from the line that the group starts on.
    const fn steps(self) -> usize {
        match self {
            Self::Flat => 0,
            Self::Bracket | Self::Body | Self::Hanging => 1,
            Self::Header => 2,
        }
    }
}

#[derive(Clone, Copy)]
enum Kind {
    /// A group starts, and its first part.
    Start(Group),
    /// The next part of a group.
    Part,
    End,
}

/// A place in the text.
struct Mark {
    at: usize,
    kind: Kind,
    /// The characters of the part that starts here, with the comma behind
    /// it; [`Self::TOO_WIDE`] if there is a line break in it.
    width: u32,
    /// The group that starts here has several parts, or a group in it has.
    is_divisible: bool,
}

/// Where the lines of one event may start, and how wide they may be.
pub(crate) struct Layout {
    /// The characters of a line, with its indentation.
    width: usize,
    // bounded: by the text of one event, with two for an operand or fewer.
    marks: Vec<Mark>,
}

/// A group that is being measured.
struct Measured {
    /// Its mark.
    start: usize,
    /// The mark of its current part, and what comes before that.
    part: usize,
    before: Extent,
    is_divisible: bool,
}

/// A group that is being written.
struct Written {
    group: Group,
    is_open: bool,
    /// The current part fits on its line, so nothing in it is opened.
    is_whole: bool,
    /// The indentation of the current line, and of the lines below it.
    line: usize,
    below: usize,
}

/// The size of a text.
#[derive(Clone, Copy, Default)]
struct Extent {
    characters: usize,
    breaks: usize,
}

/// The opened text of one event.
struct Opened {
    text: String,
    limit: usize,
}

impl Mark {
    const TOO_WIDE: u32 = u32::MAX;
}

impl Extent {
    fn of(text: &str) -> Self {
        let mut extent = Self::default();
        extent.add(text);
        extent
    }

    fn add(&mut self, text: &str) {
        self.characters += text.chars().count();
        let is_break = |byte: &&u8| matches!(byte, b'\n' | b'\r');
        self.breaks += text.as_bytes().iter().filter(is_break).count();
    }

    /// The width of what is between `before` and this, and of `more`
    /// characters.
    fn since(self, before: Self, more: usize) -> u32 {
        if self.breaks > before.breaks {
            return Mark::TOO_WIDE;
        }
        u32::try_from(self.characters - before.characters + more).unwrap_or(Mark::TOO_WIDE)
    }
}

impl Layout {
    const INDENT: &'static str = "    ";

    pub(crate) const fn new(width: usize) -> Self {
        Self {
            width,
            marks: Vec::new(),
        }
    }

    /// Forget the marks of the last event.
    pub(super) fn clear(&mut self) {
        self.marks.clear();
    }

    pub(super) fn start(&mut self, at: usize, group: Group) {
        self.mark(at, Kind::Start(group));
    }

    pub(super) fn part(&mut self, at: usize) {
        self.mark(at, Kind::Part);
    }

    pub(super) fn end(&mut self, at: usize) {
        self.mark(at, Kind::End);
    }

    fn mark(&mut self, at: usize, kind: Kind) {
        self.marks.push(Mark {
            at,
            kind,
            width: Mark::TOO_WIDE,
            is_divisible: false,
        });
    }

    /// Lay out the text of an event: its last line, but for the line breaks
    /// in literals, has all the marks.
    pub(super) fn apply(&mut self, text: String, limit: usize) -> Result<String, RenderError> {
        let Some(first) = self.marks.first() else {
            return Ok(text);
        };
        let start = text[..first.at].rfind('\n').map_or(0, |at| at + 1);
        let line = text[start..].strip_suffix('\n').unwrap_or(&text[start..]);
        if self.fits(Extent::of(line).since(Extent::default(), 0), 0) {
            return Ok(text);
        }
        self.measure(&text);
        if !self.marks[0].is_divisible {
            return Ok(text);
        }
        let spaces = line.len() - line.trim_start_matches(' ').len();
        let opened = Opened {
            text: String::with_capacity(text.len()),
            limit,
        };
        self.write(&text, spaces / Self::INDENT.len(), opened)
    }

    /// Whether a part of `width` characters fits at this depth.
    const fn fits(&self, width: u32, depth: usize) -> bool {
        width != Mark::TOO_WIDE && width as usize + depth * Self::INDENT.len() <= self.width
    }

    /// Find the width of every part, and the groups that can be opened.
    fn measure(&mut self, text: &str) {
        // bounded: by the depth limits of the renderer.
        let mut open: Vec<Measured> = Vec::new();
        let mut passed = Extent::default();
        let mut from = 0;
        for index in 0..self.marks.len() {
            let Mark { at, kind, .. } = self.marks[index];
            // A line ends before the space, or behind the comma.
            let before = text[from..at].strip_suffix(' ');
            passed.add(before.unwrap_or(&text[from..at]));
            let ended = passed;
            passed.characters += usize::from(before.is_some());
            from = at;
            if let Kind::Start(_) = kind {
                open.push(Measured {
                    start: index,
                    part: index,
                    before: passed,
                    is_divisible: false,
                });
                continue;
            }
            let Some(group) = open.last_mut() else {
                continue;
            };
            let comma = matches!(kind, Kind::End) && text[at..].starts_with(',');
            self.marks[group.part].width = ended.since(group.before, usize::from(comma));
            if let Kind::Part = kind {
                group.part = index;
                group.before = passed;
                group.is_divisible = true;
                continue;
            }
            let is_divisible = group.is_divisible;
            self.marks[group.start].is_divisible = is_divisible;
            open.pop();
            if let Some(around) = open.last_mut() {
                around.is_divisible |= is_divisible;
            }
        }
    }

    /// Write the text with every part opened that does not fit, from a line
    /// at `depth`.
    fn write(&self, text: &str, depth: usize, mut opened: Opened) -> Result<String, RenderError> {
        // bounded: by the depth limits of the renderer.
        let mut open: Vec<Written> = Vec::new();
        // The text that is written, and the start of the line in it.
        let (mut from, mut line_start) = (0, 0);
        for mark in &self.marks {
            let at = mark.at;
            match mark.kind {
                Kind::Start(group) => {
                    let (is_whole, line) = open
                        .last()
                        .map_or((false, depth), |around| (around.is_whole, around.line));
                    let is_open = !is_whole && mark.is_divisible;
                    let mut written = Written {
                        group,
                        is_open,
                        is_whole: true,
                        line,
                        below: line + group.steps(),
                    };
                    if is_open {
                        if matches!(group, Group::Bracket | Group::Body | Group::Header) {
                            opened.push(&text[from..at])?;
                            opened.start_line(written.below)?;
                            (from, line_start) = (at, at);
                            written.line = written.below;
                        }
                        // Such as the `or` before it.
                        let before = Extent::of(&text[line_start..at]).characters;
                        let width = mark.width.saturating_add(before as u32);
                        written.is_whole = self.fits(width, written.line);
                    }
                    open.push(written);
                }
                Kind::Part => {
                    if let Some(group) = open.last_mut().filter(|group| group.is_open) {
                        opened.push(&text[from..at])?;
                        opened.start_line(group.below)?;
                        (from, line_start) = (at, at);
                        group.line = group.below;
                        group.is_whole = self.fits(mark.width, group.line);
                    }
                }
                Kind::End => {
                    let closed = open.pop().filter(|group| group.is_open);
                    if let Some(closed) = closed.filter(|group| group.group == Group::Bracket) {
                        opened.push(&text[from..at])?;
                        opened.start_line(closed.below - 1)?;
                        (from, line_start) = (at, at);
                    }
                }
            }
        }
        opened.push(&text[from..])?;
        Ok(opened.text)
    }
}

impl Opened {
    /// Start a line. The space before it is dropped.
    fn start_line(&mut self, depth: usize) -> Result<(), RenderError> {
        if self.text.ends_with(' ') {
            self.text.pop();
        }
        self.push("\n")?;
        for _ in 0..depth {
            self.push(Layout::INDENT)?;
        }
        Ok(())
    }

    fn push(&mut self, text: &str) -> Result<(), RenderError> {
        if text.len() > self.limit - self.text.len() {
            return Err(RenderError::OutputLimit { limit: self.limit });
        }
        self.text.push_str(text);
        Ok(())
    }
}
