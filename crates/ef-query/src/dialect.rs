//! The SQL dialect: backticks quote identifiers, both quote characters make strings.

use sqlparser::dialect::Dialect;

/// The dialect [`crate::parse`] reads.
#[derive(Debug)]
pub(crate) struct FirestoreSql;

impl Dialect for FirestoreSql {
    fn is_delimited_identifier_start(&self, ch: char) -> bool {
        ch == '`'
    }

    fn is_identifier_start(&self, ch: char) -> bool {
        ch.is_ascii_alphabetic() || ch == '_'
    }

    fn is_identifier_part(&self, ch: char) -> bool {
        ch.is_ascii_alphanumeric() || ch == '_'
    }

    fn supports_in_empty_list(&self) -> bool {
        true
    }
}
