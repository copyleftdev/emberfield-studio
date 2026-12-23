//! Timestamps: seconds and nanoseconds since the Unix epoch in UTC, and their RFC 3339 text.
//!
//! The range is `0001-01-01T00:00:00Z` to `9999-12-31T23:59:59.999999999Z` [P]
//! (google.protobuf.Timestamp). Firestore stores microseconds; this type keeps whatever arrived.

use core::fmt;

/// Seconds at `0001-01-01T00:00:00Z`.
const MIN_SECONDS: i64 = -62_135_596_800;
/// Seconds at `9999-12-31T23:59:59Z`.
const MAX_SECONDS: i64 = 253_402_300_799;
const NANOS_PER_SECOND: u32 = 1_000_000_000;
const SECONDS_PER_DAY: i64 = 86_400;

/// An instant in UTC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Timestamp {
    seconds: i64,
    nanos: u32,
}

/// Why a timestamp was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TimeError {
    /// Outside years 1 to 9999, or nanoseconds of a second or more.
    OutOfRange,
    /// Not RFC 3339 text; the string says what was expected.
    Syntax(&'static str),
}

impl fmt::Display for TimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OutOfRange => f.write_str("the timestamp is outside years 0001 to 9999"),
            Self::Syntax(expected) => write!(f, "not an RFC 3339 timestamp: expected {expected}"),
        }
    }
}

impl core::error::Error for TimeError {}

impl Timestamp {
    /// A timestamp from seconds since the epoch and nanoseconds within the second.
    ///
    /// # Errors
    /// The instant is outside the representable range.
    pub const fn new(seconds: i64, nanos: u32) -> Result<Self, TimeError> {
        if seconds < MIN_SECONDS || seconds > MAX_SECONDS || nanos >= NANOS_PER_SECOND {
            return Err(TimeError::OutOfRange);
        }
        Ok(Self { seconds, nanos })
    }

    /// Seconds since the Unix epoch.
    #[must_use]
    pub const fn seconds(self) -> i64 {
        self.seconds
    }

    /// Nanoseconds within the second, below one billion.
    #[must_use]
    pub const fn nanos(self) -> u32 {
        self.nanos
    }

    /// Parse RFC 3339 text with a `Z` or numeric offset. Up to nine fraction digits.
    ///
    /// # Errors
    /// The text is not RFC 3339 or names an instant outside the range.
    pub fn parse(text: &str) -> Result<Self, TimeError> {
        let mut cursor = Cursor {
            bytes: text.as_bytes(),
            at: 0,
        };
        let year = cursor.digits(4, "a four-digit year")?;
        cursor.expect(b'-', "`-` after the year")?;
        let month = cursor.digits(2, "a two-digit month")?;
        cursor.expect(b'-', "`-` after the month")?;
        let day = cursor.digits(2, "a two-digit day")?;
        if !(cursor.eat(b'T') || cursor.eat(b't')) {
            return Err(TimeError::Syntax("`T` between the date and the time"));
        }
        let hour = cursor.digits(2, "a two-digit hour")?;
        cursor.expect(b':', "`:` after the hour")?;
        let minute = cursor.digits(2, "a two-digit minute")?;
        cursor.expect(b':', "`:` after the minute")?;
        let second = cursor.digits(2, "a two-digit second")?;
        let nanos = cursor.fraction()?;
        let offset = cursor.offset()?;
        if !cursor.done() {
            return Err(TimeError::Syntax("nothing after the offset"));
        }
        if !(1..=12).contains(&month) || day < 1 || day > days_in_month(year, month) {
            return Err(TimeError::Syntax("a real calendar date"));
        }
        if hour > 23 || minute > 59 || second > 59 {
            return Err(TimeError::Syntax("a time of day up to 23:59:59"));
        }
        let local = days_from_civil(year, month, day) * SECONDS_PER_DAY
            + hour * 3600
            + minute * 60
            + second;
        Self::new(local - offset, nanos)
    }
}

/// RFC 3339 in UTC with 0, 3, 6 or 9 fraction digits, the shortest that loses nothing.
impl fmt::Display for Timestamp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let days = self.seconds.div_euclid(SECONDS_PER_DAY);
        let of_day = self.seconds.rem_euclid(SECONDS_PER_DAY);
        let (year, month, day) = civil_from_days(days);
        let (hour, minute, second) = (of_day / 3600, of_day % 3600 / 60, of_day % 60);
        write!(
            f,
            "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}"
        )?;
        let nanos = self.nanos;
        if nanos == 0 {
            f.write_str("Z")
        } else if nanos.is_multiple_of(1_000_000) {
            write!(f, ".{:03}Z", nanos / 1_000_000)
        } else if nanos.is_multiple_of(1_000) {
            write!(f, ".{:06}Z", nanos / 1_000)
        } else {
            write!(f, ".{nanos:09}Z")
        }
    }
}

fn is_leap(year: i64) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}

fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        4 | 6 | 9 | 11 => 30,
        2 if is_leap(year) => 29,
        2 => 28,
        _ => 31,
    }
}

/// Days from 1970-01-01 to a proleptic Gregorian date (Hinnant, "chrono-Compatible Low-Level Date
/// Algorithms", `days_from_civil`).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let year_of_era = y.rem_euclid(400);
    let shifted_month = if month > 2 { month - 3 } else { month + 9 };
    let day_of_year = (153 * shifted_month + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// The inverse of [`days_from_civil`] (Hinnant, `civil_from_days`).
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

struct Cursor<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Cursor<'_> {
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }

    fn done(&self) -> bool {
        self.at == self.bytes.len()
    }

    fn eat(&mut self, byte: u8) -> bool {
        let hit = self.peek() == Some(byte);
        if hit {
            self.at += 1;
        }
        hit
    }

    fn expect(&mut self, byte: u8, what: &'static str) -> Result<(), TimeError> {
        if self.eat(byte) {
            Ok(())
        } else {
            Err(TimeError::Syntax(what))
        }
    }

    fn digit(&mut self) -> Option<u8> {
        let digit = self.peek().filter(u8::is_ascii_digit)? - b'0';
        self.at += 1;
        Some(digit)
    }

    fn digits(&mut self, count: u32, what: &'static str) -> Result<i64, TimeError> {
        let mut value = 0_i64;
        for _ in 0..count {
            let digit = self.digit().ok_or(TimeError::Syntax(what))?;
            value = value * 10 + i64::from(digit);
        }
        Ok(value)
    }

    /// An optional `.` and one to nine digits, as nanoseconds.
    fn fraction(&mut self) -> Result<u32, TimeError> {
        if !self.eat(b'.') {
            return Ok(0);
        }
        let mut nanos = 0_u32;
        let mut scale = NANOS_PER_SECOND / 10;
        let mut seen = 0_u32;
        while let Some(digit) = self.digit() {
            if seen == 9 {
                return Err(TimeError::Syntax("at most nine fraction digits"));
            }
            nanos += u32::from(digit) * scale;
            scale /= 10;
            seen += 1;
        }
        if seen == 0 {
            return Err(TimeError::Syntax("a digit after `.`"));
        }
        Ok(nanos)
    }

    /// `Z`, or `+hh:mm` / `-hh:mm`, as seconds east of UTC.
    fn offset(&mut self) -> Result<i64, TimeError> {
        if self.eat(b'Z') || self.eat(b'z') {
            return Ok(0);
        }
        let sign = if self.eat(b'+') {
            1
        } else if self.eat(b'-') {
            -1
        } else {
            return Err(TimeError::Syntax("`Z` or a numeric offset"));
        };
        let hours = self.digits(2, "a two-digit offset hour")?;
        self.expect(b':', "`:` in the offset")?;
        let minutes = self.digits(2, "a two-digit offset minute")?;
        if hours > 23 || minutes > 59 {
            return Err(TimeError::Syntax("an offset up to 23:59"));
        }
        Ok(sign * (hours * 3600 + minutes * 60))
    }
}
