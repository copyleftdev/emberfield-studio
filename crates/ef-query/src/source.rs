//! The query text, the diagnostics found so far, and the mapping from the parser's line and column
//! positions to byte offsets.

use crate::Diagnostic;
use sqlparser::parser::ParserError;
use sqlparser::tokenizer::{Location, Span};

/// The text being parsed and what is wrong with it so far.
pub(crate) struct Ctx<'a> {
    sql: &'a str,
    /// The byte offset each line starts at.
    line_starts: Vec<usize>,
    diagnostics: Vec<Diagnostic>,
}

impl<'a> Ctx<'a> {
    pub(crate) fn new(sql: &'a str) -> Self {
        let mut line_starts = vec![0];
        for (offset, byte) in sql.bytes().enumerate() {
            if byte == b'\n' {
                line_starts.push(offset + 1);
            }
        }
        Self {
            sql,
            line_starts,
            diagnostics: Vec::new(),
        }
    }

    pub(crate) fn is_clean(&self) -> bool {
        self.diagnostics.is_empty()
    }

    pub(crate) fn finish(self) -> Vec<Diagnostic> {
        self.diagnostics
    }

    /// The byte offset of a parser location; `None` for the parser's "no location".
    fn offset(&self, location: Location) -> Option<usize> {
        let line = usize::try_from(location.line).ok()?.checked_sub(1)?;
        let column = usize::try_from(location.column).ok()?.checked_sub(1)?;
        let start = *self.line_starts.get(line)?;
        let rest = self.sql.get(start..)?;
        let within = rest
            .char_indices()
            .nth(column)
            .map_or(rest.len(), |(index, _)| index);
        Some(start + within)
    }

    /// The extent of the statement: the text without the blank space around it.
    fn whole_range(&self) -> (usize, usize) {
        let start = self.sql.len() - self.sql.trim_start().len();
        let end = self.sql.trim_end().len();
        if end > start {
            (start, end)
        } else {
            (0, self.sql.len())
        }
    }

    fn range(&self, span: Span) -> (usize, usize) {
        match (self.offset(span.start), self.offset(span.end)) {
            (Some(start), Some(end)) if end > start => (start, self.completed(start, end)),
            _ => self.whole_range(),
        }
    }

    /// The parser's spans often stop short of a closing bracket, and cover only the name of a
    /// call. Extend `end` over the brackets left open inside the range, and over the argument
    /// list that follows a lone word.
    fn completed(&self, start: usize, end: usize) -> usize {
        let inside = self.sql.get(start..end).unwrap_or_default();
        let rest = self.sql.get(end..).unwrap_or_default();
        let is_word = |c: char| c.is_ascii_alphanumeric() || c == '_';
        // `NOW ()` when the range is just the name; `.. COUNT(` when it ends in a name.
        let lone_word =
            inside.chars().all(is_word) || (inside.ends_with(is_word) && rest.starts_with('('));
        let mut open = open_brackets(inside);
        let mut quote: Option<char> = None;
        let mut close = end;
        for (index, c) in rest.char_indices() {
            if open == 0 && !(lone_word && close == end && (c == '(' || c.is_whitespace())) {
                break;
            }
            match quote {
                Some(q) if q == c => quote = None,
                Some(_) => {}
                None if c == '\'' || c == '"' || c == '`' => quote = Some(c),
                None if c == '(' || c == '[' => open += 1,
                None if c == ')' || c == ']' => {
                    open = open.saturating_sub(1);
                    close = end + index + 1;
                }
                None if open == 0 && !c.is_whitespace() => break,
                None => {}
            }
        }
        if open == 0 { close } else { end }
    }

    fn push(&mut self, (start, end): (usize, usize), message: &str, hint: Option<&str>) {
        self.diagnostics.push(Diagnostic {
            message: message.to_owned(),
            start,
            end,
            hint: hint.map(str::to_owned),
        });
    }

    /// A problem at a parser span.
    pub(crate) fn error(&mut self, span: Span, message: &str, hint: Option<&str>) {
        self.push(self.range(span), message, hint);
    }

    /// A problem with the statement as a whole.
    pub(crate) fn whole(&mut self, message: &str, hint: Option<&str>) {
        self.push(self.whole_range(), message, hint);
    }

    /// A problem at a clause the parser gives no span for: found by its keywords, outside quotes.
    pub(crate) fn at_keywords(&mut self, keywords: &[&str], message: &str, hint: Option<&str>) {
        let range = self
            .find_keywords(keywords)
            .unwrap_or_else(|| self.whole_range());
        self.push(range, message, hint);
    }

    /// The words of the text that sit outside quotes, as byte ranges.
    fn words(&self) -> Vec<(usize, usize)> {
        let mut words = Vec::new();
        let mut quote: Option<char> = None;
        let mut open: Option<usize> = None;
        for (offset, c) in self.sql.char_indices() {
            let in_word = quote.is_none() && (c.is_ascii_alphanumeric() || c == '_');
            match (open, in_word) {
                (None, true) => open = Some(offset),
                (Some(start), false) => {
                    words.push((start, offset));
                    open = None;
                }
                _ => {}
            }
            quote = match quote {
                Some(q) if q == c => None,
                None if c == '\'' || c == '"' || c == '`' => Some(c),
                other => other,
            };
        }
        if let Some(start) = open {
            words.push((start, self.sql.len()));
        }
        words
    }

    fn find_keywords(&self, keywords: &[&str]) -> Option<(usize, usize)> {
        let words = self.words();
        for window in words.windows(keywords.len().max(1)) {
            let matches = window.iter().zip(keywords).all(|(&(start, end), keyword)| {
                self.sql
                    .get(start..end)
                    .is_some_and(|word| word.eq_ignore_ascii_case(keyword))
            });
            if let (true, Some(first), Some(last)) = (matches, window.first(), window.last()) {
                return Some((first.0, last.1));
            }
        }
        None
    }

    /// The parser refused the text. Its message ends with ` at Line: l, Column: c`.
    pub(crate) fn parser_error(&mut self, error: &ParserError) {
        let text = match error {
            ParserError::TokenizerError(text) | ParserError::ParserError(text) => text.as_str(),
            ParserError::RecursionLimitExceeded => {
                self.whole("The query is nested too deeply.", None);
                return;
            }
        };
        let (message, location) = split_location(text);
        let range = match location.and_then(|location| self.offset(location)) {
            Some(start) => self.token_range(start),
            // The parser gives no place for "found: EOF": it is the end of the text.
            None if message.ends_with("found: EOF") => self.token_range(self.sql.len()),
            None => self.whole_range(),
        };
        let hint = message
            .ends_with("after IS, found: NAN")
            .then_some("Write: field = NAN, or field != NAN.");
        self.push(range, &format!("SQL syntax: {message}."), hint);
    }

    /// From `start` to the end of the run of non-blank characters there; at the end of the text,
    /// the last character.
    fn token_range(&self, start: usize) -> (usize, usize) {
        let rest = self.sql.get(start..).unwrap_or_default();
        let length = rest
            .char_indices()
            .find(|(_, c)| c.is_whitespace())
            .map_or(rest.len(), |(index, _)| index);
        if length > 0 {
            return (start, start + length);
        }
        // Nothing there: the last word of the text.
        let trimmed = self.sql.trim_end();
        let last = trimmed
            .char_indices()
            .rev()
            .take_while(|(_, c)| !c.is_whitespace())
            .last()
            .map_or(0, |(index, _)| index);
        (last, trimmed.len().max(last))
    }
}

/// How many `(` and `[` in `text`, outside quotes, are not closed within it.
fn open_brackets(text: &str) -> usize {
    let mut open = 0_usize;
    let mut quote: Option<char> = None;
    for c in text.chars() {
        match quote {
            Some(q) if q == c => quote = None,
            Some(_) => {}
            None if c == '\'' || c == '"' || c == '`' => quote = Some(c),
            None if c == '(' || c == '[' => open += 1,
            None if c == ')' || c == ']' => open = open.saturating_sub(1),
            None => {}
        }
    }
    open
}

/// Split `message at Line: 1, Column: 5` into the message and the location.
fn split_location(text: &str) -> (&str, Option<Location>) {
    let Some((message, tail)) = text.rsplit_once(" at Line: ") else {
        return (text, None);
    };
    let Some((line, column)) = tail.split_once(", Column: ") else {
        return (text, None);
    };
    match (line.trim().parse(), column.trim().parse()) {
        (Ok(line), Ok(column)) => (message, Some(Location { line, column })),
        _ => (text, None),
    }
}
