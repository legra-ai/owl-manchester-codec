//! Writing comments around the text of an event.

use owl_structural_model::{Comment, EventComments};

use crate::{RenderError, RenderLimits};

/// What the document has before the next event, as far as empty lines matter.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Space {
    /// An event.
    Any,
    /// An empty line, or nothing: the document starts here.
    Empty,
    /// Comments of the document, without an empty line after them. A header
    /// needs one, or they would be above it.
    Missing,
}

impl Space {
    /// The space after `text`, which is written last.
    pub(super) fn after(text: &str) -> Self {
        if text.ends_with("\n\n") {
            Self::Empty
        } else {
            Self::Any
        }
    }
}

/// Lines of text, within the limit of one event.
pub(super) struct Lines {
    text: String,
    limit: usize,
}

impl Lines {
    pub(super) const fn new(limits: RenderLimits) -> Self {
        Self {
            text: String::new(),
            limit: limits.output_bytes.get(),
        }
    }

    pub(super) fn into_text(self) -> String {
        self.text
    }

    /// The text of one `event` with its comments. A comment above the event
    /// has the indentation of its first line, and is below the empty line
    /// before a frame.
    pub(super) fn event(
        mut self,
        event: String,
        comments: EventComments<'_>,
        before: Space,
    ) -> Result<String, RenderError> {
        if comments.is_empty() && before == Space::Any {
            return Ok(event);
        }
        let mut body = event.trim_start_matches('\n');
        let is_frame = body.len() < event.len();
        if before == Space::Missing || is_frame && before == Space::Any {
            self.push("\n")?;
        }
        let indent = &body[..body.len() - body.trim_start_matches(' ').len()];
        // An event without text has no line to stand beside.
        let beside = comments.at_line_end().filter(|_| !body.is_empty());
        self.comments(comments.on_own_lines(), indent)?;
        if beside.is_some() {
            body = body.strip_suffix('\n').unwrap_or(body);
        }
        self.push(body)?;
        if beside.is_some() {
            self.push(" ")?;
            self.comments(beside, "")?;
        } else {
            self.comments(comments.at_line_end(), "")?;
        }
        Ok(self.text)
    }

    /// Comments that each have lines of their own.
    pub(super) fn comments<'a>(
        &mut self,
        comments: impl IntoIterator<Item = &'a Comment>,
        indent: &str,
    ) -> Result<(), RenderError> {
        for comment in comments {
            for line in comment.lines() {
                for part in [indent, "#", line, "\n"] {
                    self.push(part)?;
                }
            }
            if comment.is_detached() {
                self.push("\n")?;
            }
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
