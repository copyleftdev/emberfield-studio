//! Field paths as literal segments.
//!
//! The text form follows Firestore's: segments joined by `.`, and a segment that is not a plain
//! identifier is quoted in backticks, with `\` escaping a backtick or a backslash. So the map key
//! `a.b` prints as `` `a.b` `` and never turns into `a` then `b`.

use core::fmt;

/// A path to a field: one or more literal segments.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct FieldPath(Vec<String>);

/// Why a field path was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PathError {
    /// The path has no segments.
    Empty,
    /// A segment is the empty string.
    EmptySegment,
    /// A backtick quote was opened and never closed.
    UnclosedQuote,
    /// A quoted segment is followed by something other than `.` or the end.
    AfterQuote,
    /// A `\` is not followed by a backtick or a backslash.
    BadEscape,
    /// An unquoted segment holds a character that needs quoting.
    NeedsQuote(char),
}

impl fmt::Display for PathError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("the field path is empty"),
            Self::EmptySegment => f.write_str("a field path segment is empty"),
            Self::UnclosedQuote => f.write_str("a backtick quote is not closed"),
            Self::AfterQuote => f.write_str("a quoted segment must be followed by `.` or the end"),
            Self::BadEscape => f.write_str("`\\` must be followed by a backtick or a backslash"),
            Self::NeedsQuote(c) => write!(f, "quote the segment in backticks: it contains {c:?}"),
        }
    }
}

impl core::error::Error for PathError {}

impl FieldPath {
    /// A path from literal segments.
    ///
    /// # Errors
    /// The list or one of its segments is empty.
    pub fn new(segments: Vec<String>) -> Result<Self, PathError> {
        if segments.is_empty() {
            return Err(PathError::Empty);
        }
        if segments.iter().any(String::is_empty) {
            return Err(PathError::EmptySegment);
        }
        Ok(Self(segments))
    }

    /// A one-segment path naming a top-level field literally.
    ///
    /// # Errors
    /// The name is empty.
    pub fn field(name: &str) -> Result<Self, PathError> {
        Self::new(vec![name.to_owned()])
    }

    /// The literal segments, outermost first.
    #[must_use]
    pub fn segments(&self) -> &[String] {
        &self.0
    }

    /// This path with one more literal segment.
    ///
    /// # Errors
    /// The segment is empty.
    pub fn child(&self, segment: &str) -> Result<Self, PathError> {
        let mut segments = self.0.clone();
        segments.push(segment.to_owned());
        Self::new(segments)
    }

    /// Parse the text form.
    ///
    /// # Errors
    /// The text is not a valid field path; the error says why.
    pub fn parse(text: &str) -> Result<Self, PathError> {
        let mut parser = Parser {
            segments: Vec::new(),
            current: String::new(),
            state: State::Start,
        };
        for c in text.chars() {
            parser.feed(c)?;
        }
        parser.finish()
    }
}

fn is_plain(segment: &str) -> bool {
    let mut chars = segment.chars();
    chars
        .next()
        .is_some_and(|c| c == '_' || c.is_ascii_alphabetic())
        && chars.all(|c| c == '_' || c.is_ascii_alphanumeric())
}

impl fmt::Display for FieldPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, segment) in self.0.iter().enumerate() {
            if index > 0 {
                f.write_str(".")?;
            }
            f.write_str(&segment_text(segment))?;
        }
        Ok(())
    }
}

/// One segment as it is written in a path: as it is when it is a plain identifier, else quoted
/// in backticks. So a key named `a.b` reads `` `a.b` `` and cannot be taken for `a` then `b`.
#[must_use]
pub fn segment_text(segment: &str) -> String {
    if is_plain(segment) {
        return segment.to_owned();
    }
    let mut out = String::from("`");
    for c in segment.chars() {
        if c == '`' || c == '\\' {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('`');
    out
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    /// At the start of a segment.
    Start,
    /// Inside an unquoted segment.
    Plain,
    /// Inside backticks.
    Quoted,
    /// Just after a `\` inside backticks.
    Escape,
    /// Just after a closing backtick.
    Closed,
}

struct Parser {
    segments: Vec<String>,
    current: String,
    state: State,
}

impl Parser {
    fn feed(&mut self, c: char) -> Result<(), PathError> {
        self.state = match (self.state, c) {
            (State::Start, '`') => State::Quoted,
            (State::Start | State::Plain, '.') => {
                self.close()?;
                State::Start
            }
            (State::Start | State::Plain, c) if c == '_' || c.is_ascii_alphanumeric() => {
                self.current.push(c);
                State::Plain
            }
            (State::Start | State::Plain, c) => return Err(PathError::NeedsQuote(c)),
            (State::Quoted, '\\') => State::Escape,
            (State::Quoted, '`') => State::Closed,
            (State::Quoted, c) => {
                self.current.push(c);
                State::Quoted
            }
            (State::Escape, '`' | '\\') => {
                self.current.push(c);
                State::Quoted
            }
            (State::Escape, _) => return Err(PathError::BadEscape),
            (State::Closed, '.') => {
                self.close()?;
                State::Start
            }
            (State::Closed, _) => return Err(PathError::AfterQuote),
        };
        Ok(())
    }

    fn close(&mut self) -> Result<(), PathError> {
        if self.current.is_empty() {
            return Err(PathError::EmptySegment);
        }
        self.segments.push(core::mem::take(&mut self.current));
        Ok(())
    }

    fn finish(mut self) -> Result<FieldPath, PathError> {
        match self.state {
            State::Quoted | State::Escape => return Err(PathError::UnclosedQuote),
            State::Start if self.segments.is_empty() => return Err(PathError::Empty),
            State::Start | State::Plain | State::Closed => self.close()?,
        }
        FieldPath::new(self.segments)
    }
}
