//! Timestamps as plants write them, all converted to Unix seconds.
//!
//! A timestamp with no zone (the usual case in a plant export) is taken as
//! UTC, so nothing is shifted: 08:00:00 in the file is 08:00:00 on the axis.

use chrono::{Datelike, NaiveDate};

/// Seconds from 1970-01-01 to the Excel day-zero, 1899-12-30.
const EXCEL_EPOCH_UNIX: f64 = -2_209_161_600.0;
/// 1980-01-01 and 2100-01-01 in Unix seconds: the range read as a Unix clock.
const UNIX_S_MIN: f64 = 315_532_800.0;
const UNIX_S_MAX: f64 = 4_102_444_800.0;
/// Each finer Unix clock starts where the coarser one would be past the year
/// 5000, so no plausible time can be read as two of them.
const UNIX_MS_MIN: f64 = 1.0e11;
const UNIX_US_MIN: f64 = 1.0e14;
const UNIX_NS_MIN: f64 = 1.0e17;
/// Windows FILETIME (100 ns steps from 1601) and .NET ticks (100 ns steps from
/// year 1), both limited to 1980 to 2100. Read as Unix nanoseconds the first
/// would fall in 1973 to 1975, before any plant logged that way. The second
/// would fall in 1989 to 1991 and does overlap: ticks are the likelier meaning
/// by far, and the label says what the other one would be.
const FILETIME_EPOCH_UNIX: f64 = -11_644_473_600.0;
const FILETIME_RANGE: (f64, f64) = ticks_range(FILETIME_EPOCH_UNIX);
const DOTNET_EPOCH_UNIX: f64 = -62_135_596_800.0;
const DOTNET_RANGE: (f64, f64) = ticks_range(DOTNET_EPOCH_UNIX);

/// 1980 to 2100 in 100 ns steps from an epoch given in Unix seconds.
const fn ticks_range(epoch: f64) -> (f64, f64) {
    ((UNIX_S_MIN - epoch) * 1.0e7, (UNIX_S_MAX - epoch) * 1.0e7)
}
/// Excel serial days from 1970-01-01 up to the year 2118.
const EXCEL_MIN: f64 = 25_569.0;
const EXCEL_MAX: f64 = 80_000.0;

/// Parse one timestamp into Unix seconds (fractional seconds are kept).
///
/// Calendar forms, any of which may carry a time of day:
/// * ISO 8601: `2024-03-05T08:00:00Z`, `2024-03-05 08:00:00.5+03:00`, `2024-03-05`
/// * `dd.mm.yyyy HH:MM:SS` and `yyyy/mm/dd HH:MM:SS`
/// * `dd/mm/yyyy` and `mm/dd/yyyy`, also with `-` and two-digit years. When
///   neither number exceeds 12 the order is not in the text: `day_first`
///   decides. [`read_series`](crate::table::read_series) works it out for a
///   whole column.
/// * Month names: `05-Mar-24 08:00:00` (the AVEVA PI default), `5 March 2024`,
///   `Mar 5, 2024 8:00 AM`, in English, German or Turkish
/// * No separators: `20240305T080000`, `20240305080000`, `202403050800`
/// * 12-hour clocks: `08:00:00 AM`, `11:59:59 PM`
///
/// A time of day may end in `Z`, `UTC`, `GMT` or an offset such as `+03:00`,
/// and `24:00` is midnight at the end of the day.
///
/// Any other bare number is read by size: Unix seconds, milliseconds,
/// microseconds or nanoseconds, Windows FILETIME or .NET ticks when that gives
/// a plausible date, 25 569 to 80 000 is Excel serial days, and any other
/// non-negative number is elapsed seconds. A decimal comma is not understood
/// here; use `read_series` for such files.
///
/// ```
/// use plantbench::table::parse_timestamp;
/// assert_eq!(parse_timestamp("2024-03-05T08:00:00Z", true), Some(1_709_625_600.0));
/// assert_eq!(parse_timestamp("05.03.2024 08:00:00", true), Some(1_709_625_600.0));
/// assert_eq!(parse_timestamp("25/03/2024 08:00:00 AM", true), Some(1_711_353_600.0));
/// assert_eq!(parse_timestamp("05-Mar-24 08:00:00", true), Some(1_709_625_600.0));
/// assert_eq!(parse_timestamp("1709625600000", true), Some(1_709_625_600.0));
/// assert_eq!(parse_timestamp("not a time", true), None);
/// ```
pub fn parse_timestamp(s: &str, day_first: bool) -> Option<f64> {
    let s = s.trim();
    parse_calendar(s, day_first).or_else(|| parse_bare(s))
}

/// Write Unix seconds as `YYYY-MM-DD HH:MM:SS`, with `.mmm` appended only
/// when the value has a fractional second. No time zone: the clock reading
/// is UTC, the inverse of [`parse_timestamp`] for the ISO form. A value that
/// is not a time (`NaN`, infinite, beyond year 9999) gives `n/a`.
///
/// ```
/// use plantbench::table::{format_timestamp, parse_timestamp};
/// assert_eq!(format_timestamp(1_709_625_600.0), "2024-03-05 08:00:00");
/// let t = parse_timestamp("2028-02-29 00:00:00", true).unwrap();
/// assert_eq!(format_timestamp(t), "2028-02-29 00:00:00");
/// assert_eq!(format_timestamp(t + 0.25), "2028-02-29 00:00:00.250");
/// ```
pub fn format_timestamp(unix_seconds: f64) -> String {
    let millis = (unix_seconds * 1000.0).round();
    if !millis.is_finite() || millis.abs() >= 2.0e14 {
        return "n/a".to_string();
    }
    let millis = millis as i64;
    let (secs, ms) = (millis.div_euclid(1000), millis.rem_euclid(1000));
    match chrono::DateTime::from_timestamp(secs, 0).filter(|d| d.year() <= 9999) {
        Some(d) if ms == 0 => d.format("%Y-%m-%d %H:%M:%S").to_string(),
        Some(d) => format!("{}.{ms:03}", d.format("%Y-%m-%d %H:%M:%S")),
        None => "n/a".to_string(),
    }
}

/// Calendar dates only, no bare numbers.
pub(crate) fn parse_calendar(s: &str, day_first: bool) -> Option<f64> {
    let s = s.trim();
    if let Some(t) = parse_iso(s).or_else(|| parse_compact(s)) {
        return Some(t);
    }
    // Most cells of a file are plain numbers: only look for a month name in
    // text that has letters.
    if s.bytes().any(|b| b.is_ascii_alphabetic() || b >= 0x80) {
        if let Some((date, time)) = split_named_date(s) {
            return Some(date_seconds(date) + parse_clock(time)?);
        }
    }
    split_date(s).and_then(|d| {
        let (day, month) = match d.order {
            Order::YearFirst => (d.second, d.first),
            _ if d.first > 12 || d.dotted => (d.first, d.second),
            _ if d.second > 12 => (d.second, d.first),
            _ if day_first => (d.first, d.second),
            _ => (d.second, d.first),
        };
        let date = NaiveDate::from_ymd_opt(d.year, month, day)?;
        Some(date_seconds(date) + parse_clock(d.time)?)
    })
}

/// A time of day with an optional zone, as seconds to add to the date.
fn parse_clock(time: &str) -> Option<f64> {
    let (clock, offset) = split_zone(time)?;
    Some(parse_time_of_day(clock)? - offset)
}

/// Which order the numbers of a date can only be in, if the text says so.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DateOrder {
    /// The first number is above 12, so it is the day.
    DayFirst,
    /// The second number is above 12, so the first is the month.
    MonthFirst,
    /// Both are 12 or below: the text does not say.
    Ambiguous,
    /// Year-first, or no calendar date at all.
    Fixed,
}

pub(crate) fn date_order(s: &str) -> DateOrder {
    match split_date(s.trim()) {
        Some(d) if d.order != Order::YearFirst => {
            if d.first > 12 {
                DateOrder::DayFirst
            } else if d.second > 12 {
                DateOrder::MonthFirst
            } else if d.dotted {
                DateOrder::Fixed // dd.mm.yyyy is day-first by convention
            } else {
                DateOrder::Ambiguous
            }
        }
        _ => DateOrder::Fixed,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Order {
    YearFirst,
    YearLast,
}

struct DateParts<'a> {
    year: i32,
    first: u32,
    second: u32,
    order: Order,
    dotted: bool,
    time: &'a str,
}

/// Split `a/b/yyyy`, `yyyy/a/b` (also with `.` or `-`) from its time of day.
fn split_date(s: &str) -> Option<DateParts<'_>> {
    let (date, time) = s.split_once([' ', 'T']).unwrap_or((s, ""));
    let sep = date.chars().find(|c| matches!(c, '/' | '.' | '-'))?;
    let parts: Vec<&str> = date.split(sep).collect();
    if parts.len() != 3
        || parts
            .iter()
            .any(|p| p.is_empty() || p.len() > 4 || !p.bytes().all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    let num = |p: &str| p.parse::<u32>().ok();
    let (year, first, second, order) = if parts[0].len() == 4 {
        (
            num(parts[0])?,
            num(parts[1])?,
            num(parts[2])?,
            Order::YearFirst,
        )
    } else if parts[2].len() == 4 {
        (
            num(parts[2])?,
            num(parts[0])?,
            num(parts[1])?,
            Order::YearLast,
        )
    } else if parts[2].len() == 2 {
        (
            full_year(num(parts[2])?),
            num(parts[0])?,
            num(parts[1])?,
            Order::YearLast,
        )
    } else {
        return None;
    };
    if !(1900..=2200).contains(&year) {
        return None;
    }
    Some(DateParts {
        year: year as i32,
        first,
        second,
        order,
        dotted: sep == '.',
        time: time.trim(),
    })
}

/// A two-digit year: 70 to 99 is the last century.
fn full_year(yy: u32) -> u32 {
    if yy < 70 {
        2000 + yy
    } else {
        1900 + yy
    }
}

/// `YYYYMMDD` with a time of day after a space, `T` or `_`, or the digits
/// `YYYYMMDDhhmmss` or `YYYYMMDDhhmm` run together. A lone `YYYYMMDD` is not
/// accepted here: a counter can hold the same eight digits.
fn parse_compact(s: &str) -> Option<f64> {
    let digits = s.bytes().take_while(u8::is_ascii_digit).count();
    let (clock, rest) = match digits {
        8 => {
            let time = s[8..].strip_prefix(['T', 't', '_', ' '])?.trim();
            let run = time.bytes().take_while(u8::is_ascii_digit).count();
            if run == 4 || run == 6 {
                time.split_at(run)
            } else {
                // Written with colons: 20240305 08:00:00.
                let (clock, offset) = split_zone(time).filter(|(c, _)| !c.is_empty())?;
                return Some(parse_compact_date(&s[..8])? + parse_time_of_day(clock)? - offset);
            }
        }
        12 | 14 => s[8..].split_at(digits - 8),
        _ => return None,
    };
    let pair = |i: usize| clock.get(i..i + 2)?.parse::<u32>().ok();
    let (hour, minute) = (pair(0)?, pair(2)?);
    let second = if clock.len() == 6 { pair(4)? } else { 0 };
    // A fraction, then a zone, may follow the digits.
    let digits_after = rest
        .strip_prefix(['.', ','])
        .map_or(0, |f| 1 + f.bytes().take_while(u8::is_ascii_digit).count());
    if digits_after == 1 || (digits_after > 0 && clock.len() < 6) {
        return None;
    }
    let (fraction, zone) = rest.split_at(digits_after);
    let fraction: f64 = if fraction.is_empty() {
        0.0
    } else {
        format!("0.{}", &fraction[1..]).parse().ok()?
    };
    let offset = match zone.trim_start() {
        "" => 0.0,
        // split_zone expects a clock before the sign; give it one.
        z => {
            split_zone(&format!("00:00{z}"))
                .filter(|(c, _)| *c == "00:00")?
                .1
        }
    };
    let clock = f64::from(hour * 3600 + minute * 60 + second) + fraction;
    if minute > 59 || second > 59 || (hour > 23 && clock != 86_400.0) {
        return None;
    }
    Some(parse_compact_date(&s[..8])? + clock - offset)
}

/// Midnight of an eight-digit `YYYYMMDD` between 1900 and 2200.
pub(crate) fn parse_compact_date(s: &str) -> Option<f64> {
    if s.len() != 8 || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let year: i32 = s[..4].parse().ok()?;
    let date = NaiveDate::from_ymd_opt(year, s[4..6].parse().ok()?, s[6..].parse().ok()?)?;
    (1900..=2200).contains(&year).then(|| date_seconds(date))
}

/// Month names and their usual short forms in English, German and Turkish,
/// lower case and without accents (see [`fold`]).
const MONTHS: [&[&str]; 12] = [
    &["jan", "january", "januar", "oca", "ocak"],
    &["feb", "february", "februar", "sub", "subat"],
    &["mar", "march", "marz", "mrz", "maerz", "mart"],
    &["apr", "april", "nis", "nisan"],
    &["may", "mai", "mayis"],
    &["jun", "june", "juni", "haz", "haziran"],
    &["jul", "july", "juli", "tem", "temmuz"],
    &["aug", "august", "agu", "agustos"],
    &["sep", "sept", "september", "eyl", "eylul"],
    &["oct", "october", "okt", "oktober", "eki", "ekim"],
    &["nov", "november", "kas", "kasim"],
    &["dec", "december", "dez", "dezember", "ara", "aralik"],
];
/// Weekday names that may stand before a date and carry no information.
const WEEKDAYS: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];

/// Lower case without the accents used in German and Turkish month names.
/// Turkish dotless and dotted i both become `i`; lower-casing `İ` leaves a
/// combining dot, which is dropped.
fn fold(word: &str) -> String {
    word.chars()
        .flat_map(char::to_lowercase)
        .filter(|&c| c != '\u{0307}')
        .map(|c| match c {
            'ı' => 'i',
            'ş' => 's',
            'ğ' => 'g',
            'ü' => 'u',
            'ä' => 'a',
            c => c,
        })
        .collect()
}

fn month_number(word: &str) -> Option<u32> {
    let word = fold(word);
    let i = MONTHS.iter().position(|m| m.contains(&word.as_str()))?;
    Some(i as u32 + 1)
}

/// Split a date that names its month (`05-Mar-24`, `5 March 2024`,
/// `Mar 5, 2024`, `2024-Mar-05`) from its time of day.
fn split_named_date(s: &str) -> Option<(NaiveDate, &str)> {
    // One run of digits or of letters, and what follows it.
    fn token(s: &str) -> Option<(&str, &str)> {
        let digits = s.starts_with(|c: char| c.is_ascii_digit());
        let end = s
            .find(|c: char| {
                if digits {
                    !c.is_ascii_digit()
                } else {
                    !c.is_alphabetic()
                }
            })
            .unwrap_or(s.len());
        (end > 0).then(|| s.split_at(end))
    }
    fn next(s: &str) -> Option<(&str, &str)> {
        token(s.trim_start_matches([' ', '-', '/', '.', ',']))
    }
    let (mut first, mut rest) = token(s)?;
    if WEEKDAYS.iter().any(|d| fold(first).starts_with(d)) && month_number(first).is_none() {
        (first, rest) = next(rest)?;
    }
    let (second, rest) = next(rest)?;
    let (third, rest) = next(rest)?;
    let (day, month, year) = if let Some(month) = month_number(second) {
        if first.len() == 4 {
            (third, month, first)
        } else {
            (first, month, third)
        }
    } else {
        (second, month_number(first)?, third)
    };
    let year = match (year.len(), year.parse::<u32>().ok()?) {
        (4, y) => y,
        (2, yy) => full_year(yy),
        _ => return None,
    };
    if day.len() > 2 || !(1900..=2200).contains(&year) {
        return None;
    }
    let date = NaiveDate::from_ymd_opt(year as i32, month, day.parse().ok()?)?;
    let time = if rest.is_empty() {
        rest
    } else {
        rest.strip_prefix([' ', ',', 'T'])?.trim()
    };
    Some((date, time))
}

fn date_seconds(date: NaiveDate) -> f64 {
    date.and_hms_opt(0, 0, 0)
        .map_or(0.0, |dt| dt.and_utc().timestamp() as f64)
}

/// `YYYY-MM-DD` with an optional time of day and zone.
fn parse_iso(s: &str) -> Option<f64> {
    let head = s.get(..10)?;
    let b = head.as_bytes();
    let shape_ok = b[4] == b'-'
        && b[7] == b'-'
        && b.iter()
            .enumerate()
            .all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit());
    if !shape_ok {
        return None;
    }
    let date = NaiveDate::from_ymd_opt(
        head[..4].parse().ok()?,
        head[5..7].parse().ok()?,
        head[8..].parse().ok()?,
    )?;
    let rest = &s[10..];
    if rest.is_empty() {
        return Some(date_seconds(date));
    }
    let rest = rest.strip_prefix(['T', 't', ' '])?.trim();
    Some(date_seconds(date) + parse_clock(rest)?)
}

/// `08:00:00 UTC` without its `UTC` or `GMT`, if it ends in one.
fn strip_utc_name(clock: &str) -> Option<&str> {
    let cut = clock.len().checked_sub(3)?;
    let name = clock.get(cut..)?;
    (name.eq_ignore_ascii_case("UTC") || name.eq_ignore_ascii_case("GMT"))
        .then(|| clock[..cut].trim_end())
}

/// Split a trailing `Z`, `UTC`, `GMT`, `+hh:mm`, `+hhmm` or `+hh` zone off a
/// clock; the zone comes back as seconds east of UTC.
fn split_zone(rest: &str) -> Option<(&str, f64)> {
    if let Some(clock) = rest.strip_suffix(['Z', 'z']) {
        return Some((clock.trim_end(), 0.0));
    }
    if let Some(clock) = strip_utc_name(rest) {
        return Some((clock, 0.0));
    }
    let Some(i) = rest.rfind(['+', '-']).filter(|&i| i >= 4) else {
        return Some((rest, 0.0));
    };
    let sign = if rest.as_bytes()[i] == b'-' {
        -1.0
    } else {
        1.0
    };
    let zone: String = rest[i + 1..].chars().filter(|&c| c != ':').collect();
    if zone.is_empty() || zone.len() > 4 || !zone.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let (h, m) = match zone.len() {
        1 | 2 => (zone.as_str(), "0"),
        3 => (&zone[..1], &zone[1..]),
        _ => (&zone[..2], &zone[2..]),
    };
    let (h, m): (f64, f64) = (h.parse().ok()?, m.parse().ok()?);
    if h > 14.0 || m > 59.0 {
        return None;
    }
    let clock = rest[..i].trim_end();
    // UTC+03:00 names the zone twice.
    let clock = strip_utc_name(clock).unwrap_or(clock);
    Some((clock, sign * (h * 3600.0 + m * 60.0)))
}

/// Seconds since midnight from `HH:MM[:SS[.fff]]`, optionally `AM`/`PM`.
/// Empty text is midnight; `24:00` is midnight at the end of the day.
pub(crate) fn parse_time_of_day(s: &str) -> Option<f64> {
    let s = s.trim();
    if s.is_empty() {
        return Some(0.0);
    }
    let upper = s.to_ascii_uppercase();
    let (clock, meridiem) = if let Some(c) = upper.strip_suffix("PM") {
        (c, Some(true))
    } else if let Some(c) = upper.strip_suffix("AM") {
        (c, Some(false))
    } else {
        (upper.as_str(), None)
    };
    let mut parts = clock.trim().split(':');
    let hour: u32 = parts.next()?.trim().parse().ok()?;
    let minute: u32 = parts.next()?.trim().parse().ok()?;
    let seconds = parts
        .next()
        .map_or(Some(0.0), |p| parse_seconds(p.trim()))?;
    if parts.next().is_some() || minute > 59 || seconds >= 60.0 {
        return None;
    }
    if hour == 24 && minute == 0 && seconds == 0.0 && meridiem.is_none() {
        return Some(86_400.0);
    }
    let hour = match meridiem {
        None => hour,
        Some(_) if !(1..=12).contains(&hour) => return None,
        Some(pm) => hour % 12 + if pm { 12 } else { 0 },
    };
    (hour <= 23).then(|| f64::from(hour * 3600 + minute * 60) + seconds)
}

fn parse_seconds(p: &str) -> Option<f64> {
    let (whole, frac) = p.split_once(['.', ',']).unwrap_or((p, ""));
    if whole.is_empty()
        || !whole
            .bytes()
            .chain(frac.bytes())
            .all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let whole: f64 = whole.parse().ok()?;
    let frac: f64 = if frac.is_empty() {
        0.0
    } else {
        format!("0.{frac}").parse().ok()?
    };
    Some(whole + frac)
}

// ----- bare numbers -----------------------------------------------------------

/// What a column of bare numbers means as a time axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NumericTime {
    UnixNanoseconds,
    UnixMicroseconds,
    UnixMilliseconds,
    WindowsFileTime,
    DotNetTicks,
    UnixSeconds,
    ExcelDays,
    ElapsedSeconds,
}

impl NumericTime {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::UnixNanoseconds => "Unix nanoseconds",
            Self::UnixMicroseconds => "Unix microseconds",
            Self::UnixMilliseconds => "Unix milliseconds",
            Self::WindowsFileTime => "Windows FILETIME (100 ns steps from 1601)",
            Self::DotNetTicks => {
                ".NET ticks (100 ns steps from year 1); as Unix nanoseconds they would be 1989 to 1991"
            }
            Self::UnixSeconds => "Unix seconds",
            Self::ExcelDays => "Excel serial days",
            Self::ElapsedSeconds => "elapsed seconds, not calendar time",
        }
    }

    pub(crate) fn seconds(self, v: f64) -> f64 {
        match self {
            Self::UnixNanoseconds => v / 1.0e9,
            Self::UnixMicroseconds => v / 1.0e6,
            Self::UnixMilliseconds => v / 1000.0,
            Self::WindowsFileTime => FILETIME_EPOCH_UNIX + v / 1.0e7,
            Self::DotNetTicks => DOTNET_EPOCH_UNIX + v / 1.0e7,
            Self::UnixSeconds | Self::ElapsedSeconds => v,
            Self::ExcelDays => EXCEL_EPOCH_UNIX + v * 86_400.0,
        }
    }
}

/// Decide what a whole column of numbers is, from its smallest and largest.
pub(crate) fn classify_numbers(values: &[f64]) -> NumericTime {
    let (lo, hi) = values
        .iter()
        .filter(|v| v.is_finite())
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), &v| {
            (lo.min(v), hi.max(v))
        });
    let within = |(from, to): (f64, f64)| lo >= from && hi < to;
    if lo > hi {
        NumericTime::ElapsedSeconds
    } else if within(FILETIME_RANGE) {
        NumericTime::WindowsFileTime
    } else if within(DOTNET_RANGE) {
        NumericTime::DotNetTicks
    } else if hi >= UNIX_NS_MIN {
        NumericTime::UnixNanoseconds
    } else if hi >= UNIX_US_MIN {
        NumericTime::UnixMicroseconds
    } else if hi >= UNIX_MS_MIN {
        NumericTime::UnixMilliseconds
    } else if lo >= UNIX_S_MIN && hi < UNIX_S_MAX {
        NumericTime::UnixSeconds
    } else if lo >= EXCEL_MIN && hi < EXCEL_MAX {
        NumericTime::ExcelDays
    } else {
        NumericTime::ElapsedSeconds
    }
}

fn parse_bare(s: &str) -> Option<f64> {
    let v: f64 = s
        .parse()
        .ok()
        .filter(|v: &f64| v.is_finite() && *v >= 0.0)?;
    Some(classify_numbers(&[v]).seconds(v))
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: f64 = 1_709_625_600.0; // 2024-03-05 08:00:00 UTC

    #[test]
    fn iso_forms() {
        assert_eq!(parse_timestamp("2024-03-05T08:00:00Z", true), Some(T));
        assert_eq!(parse_timestamp("2024-03-05 08:00:00", true), Some(T));
        assert_eq!(parse_timestamp("2024-03-05T08:00", true), Some(T));
        assert_eq!(
            parse_timestamp("2024-03-05T08:00:00.5Z", true),
            Some(T + 0.5)
        );
        assert_eq!(parse_timestamp("2024-03-05T11:00:00+03:00", true), Some(T));
        assert_eq!(parse_timestamp("2024-03-05T11:00:00+0300", true), Some(T));
        assert_eq!(parse_timestamp("2024-03-05T05:00:00-03", true), Some(T));
        assert_eq!(parse_timestamp("2024-03-05", true), Some(T - 8.0 * 3600.0));
    }

    #[test]
    fn dotted_slash_and_dash_dates() {
        assert_eq!(parse_timestamp("05.03.2024 08:00:00", true), Some(T));
        assert_eq!(
            parse_timestamp("05.03.2024 08:00:00", false),
            Some(T),
            "dotted order is not a guess"
        );
        assert_eq!(parse_timestamp("2024/03/05 08:00:00", false), Some(T));
        assert_eq!(parse_timestamp("05-03-2024 08:00", true), Some(T));
        assert_eq!(parse_timestamp("05/03/24 08:00", true), Some(T));
    }

    #[test]
    fn day_month_follows_the_text_then_the_hint() {
        let mar25 = T + 20.0 * 86_400.0;
        assert_eq!(parse_timestamp("25/03/2024 08:00:00", false), Some(mar25));
        assert_eq!(parse_timestamp("03/25/2024 08:00:00", true), Some(mar25));
        assert_eq!(
            parse_timestamp("03/04/2024 08:00:00", true),
            parse_timestamp("2024-04-03 08:00:00", true)
        );
        assert_eq!(
            parse_timestamp("03/04/2024 08:00:00", false),
            parse_timestamp("2024-03-04 08:00:00", true)
        );
        assert_eq!(date_order("25/03/2024"), DateOrder::DayFirst);
        assert_eq!(date_order("03/25/2024"), DateOrder::MonthFirst);
        assert_eq!(date_order("03/04/2024"), DateOrder::Ambiguous);
        assert_eq!(date_order("03.04.2024"), DateOrder::Fixed);
        assert_eq!(date_order("2024-03-04"), DateOrder::Fixed);
    }

    #[test]
    fn twelve_hour_clock() {
        let day = parse_timestamp("03/25/2024", false).unwrap();
        assert_eq!(
            parse_timestamp("03/25/2024 08:00:00 AM", false),
            Some(day + 8.0 * 3600.0)
        );
        assert_eq!(
            parse_timestamp("03/25/2024 12:30:00 AM", false),
            Some(day + 1800.0)
        );
        assert_eq!(
            parse_timestamp("03/25/2024 12:30:00 PM", false),
            Some(day + 12.5 * 3600.0)
        );
        assert_eq!(
            parse_timestamp("03/25/2024 11:59:59 PM", false),
            Some(day + 86_399.0)
        );
        assert_eq!(parse_timestamp("03/25/2024 13:00:00 PM", false), None);
    }

    #[test]
    fn bare_numbers_by_size() {
        assert_eq!(parse_timestamp("1709625600", true), Some(T));
        assert_eq!(parse_timestamp("1709625600000", true), Some(T));
        assert_eq!(parse_timestamp("1709625600.5", true), Some(T + 0.5));
        let excel = parse_timestamp("45356.3333333333", true).unwrap();
        assert!((excel - T).abs() < 1e-3, "{excel}");
        assert_eq!(parse_timestamp("20", true), Some(20.0));
        assert_eq!(parse_timestamp("-5", true), None);
    }

    #[test]
    fn month_names_in_three_languages() {
        for text in [
            "05-Mar-24 08:00:00",
            "05-MAR-2024 08:00:00.000",
            "5 March 2024 08:00",
            "05Mar2024 08:00",
            "Mar 5, 2024 08:00:00 AM",
            "March 5 2024, 8:00",
            "2024-Mar-05T08:00:00Z",
            "Tue, 05 Mar 2024 08:00:00 GMT",
            "Tuesday, March 5, 2024 8:00:00 AM",
            "05-Mar-24 11:00:00 +03:00",
            "5. März 2024 08:00",
            "05.Mrz.2024 08:00",
            "5 Mart 2024 08:00",
        ] {
            assert_eq!(parse_timestamp(text, true), Some(T), "{text}");
            assert_eq!(parse_timestamp(text, false), Some(T), "{text}");
        }
        for (text, iso) in [
            ("1 ŞUBAT 2024", "2024-02-01"),
            ("1 KASIM 2024", "2024-11-01"),
            ("1 KASİM 2024", "2024-11-01"),
            ("30-Ağu-24", "2024-08-30"),
            ("31-Dez-99", "1999-12-31"),
            ("1 Aralık 2024", "2024-12-01"),
            ("3-Okt-24", "2024-10-03"),
        ] {
            assert_eq!(
                parse_timestamp(text, true),
                parse_timestamp(iso, true),
                "{text}"
            );
        }
        for bad in [
            "05-Mar",
            "Mar 2024",
            "Mar 5 08:00:00",
            "31-Feb-24",
            "05-Foo-24",
            "05-Mar-024",
            "005-Mar-24",
            "05-Mar-24 25:00",
            "05-Mar-24x",
            "FT-204 Mar 5",
        ] {
            assert_eq!(parse_timestamp(bad, true), None, "{bad}");
        }
        assert_eq!(date_order("05-Mar-24"), DateOrder::Fixed);
    }

    #[test]
    fn every_month_name_is_known_once() {
        let mut all: Vec<&str> = MONTHS.iter().flat_map(|m| m.iter().copied()).collect();
        for name in &all {
            assert_eq!(fold(name), *name, "stored folded");
        }
        let count = all.len();
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), count, "a name belongs to one month only");
    }

    #[test]
    fn dates_without_separators() {
        for text in [
            "20240305T080000",
            "20240305T080000Z",
            "20240305T110000+0300",
            "20240305 080000",
            "20240305_0800",
            "20240305 08:00:00",
            "20240305080000",
            "202403050800",
        ] {
            assert_eq!(parse_timestamp(text, true), Some(T), "{text}");
        }
        assert_eq!(parse_timestamp("20240305T080000.25", true), Some(T + 0.25));
        // Digits that are no calendar date are still read as a number.
        assert_eq!(parse_calendar("20241305080000", true), None);
        assert_eq!(parse_calendar("20240305086100", true), None);
        for bad in [
            "20240305T",
            "20240305T08",
            "20240305T080000.",
            "20240305T0800.5",
            "20240305T080000x",
            "20240305T0800:00",
        ] {
            assert_eq!(parse_timestamp(bad, true), None, "{bad}");
        }
        // A counter may hold these digits: a lone date needs a named column.
        assert_eq!(parse_calendar("20240305", true), None);
        assert_eq!(parse_compact_date("20240305"), Some(T - 8.0 * 3600.0));
    }

    #[test]
    fn zones_on_every_calendar_form_and_midnight_as_24() {
        for text in [
            "2024-03-05 08:00:00 UTC",
            "2024-03-05 08:00:00GMT",
            "2024-03-05 11:00:00 UTC+03:00",
            "05.03.2024 11:00:00 +03:00",
            "2024/03/05 08:00:00Z",
            "05/03/2024 05:00 -0300",
        ] {
            assert_eq!(parse_timestamp(text, true), Some(T), "{text}");
        }
        let next_day = parse_timestamp("2024-03-06", true);
        assert_eq!(parse_timestamp("2024-03-05 24:00:00", true), next_day);
        assert_eq!(parse_timestamp("05.03.2024 24:00", true), next_day);
        assert_eq!(parse_timestamp("20240305T240000", true), next_day);
        for bad in [
            "2024-03-05 24:00:01",
            "2024-03-05 24:01",
            "2024-03-05 24:00 PM",
            "2024-03-05 08:00:00 CET",
        ] {
            assert_eq!(parse_timestamp(bad, true), None, "{bad}");
        }
    }

    #[test]
    fn finer_clocks_are_told_apart_by_size() {
        assert_eq!(parse_timestamp("1709625600000000", true), Some(T));
        assert_eq!(parse_timestamp("1709625600000000000", true), Some(T));
        assert_eq!(parse_timestamp("133540992000000000", true), Some(T));
        assert_eq!(parse_timestamp("638452224000000000", true), Some(T));
        let kind = |v: f64| classify_numbers(&[v]);
        for (year, unix) in [(1980, UNIX_S_MIN), (2099, UNIX_S_MAX - 1.0)] {
            assert_eq!(kind(unix * 1e3), NumericTime::UnixMilliseconds, "{year}");
            assert_eq!(kind(unix * 1e6), NumericTime::UnixMicroseconds, "{year}");
            assert_eq!(kind(unix * 1e9), NumericTime::UnixNanoseconds, "{year}");
            let ticks = |epoch: f64| (unix - epoch) * 1e7;
            assert_eq!(
                kind(ticks(FILETIME_EPOCH_UNIX)),
                NumericTime::WindowsFileTime,
                "{year}"
            );
            assert_eq!(
                kind(ticks(DOTNET_EPOCH_UNIX)),
                NumericTime::DotNetTicks,
                "{year}"
            );
        }
    }

    #[test]
    fn rejects_nonsense_without_panicking() {
        for s in [
            "Mär",
            "5 ",
            "é-Mar-24",
            "20240305T08é0",
            "2024030508000é",
            "UTC",
            "2024-03-05 éUTC",
            "",
            " ",
            "abc",
            "2024-13-45",
            "2024-02-30",
            "32.01.2024",
            "00/00/0000",
            "1/2",
            "a/b/cccc",
            "2024-03-05T25:00:00",
            "2024-03-05T08:61",
            "2024-03-05Tjunk",
            "99999999999999999999",
            "inf",
            "nan",
            "2024-03-05T08:00:00+99:99",
            "é.é.éééé",
            "2024-03-05T08:00:00+",
            "٣/٤/٢٠٢٤",
        ] {
            let _ = parse_timestamp(s, true);
            let _ = parse_timestamp(s, false);
        }
        assert_eq!(parse_timestamp("2024-13-45", true), None);
        assert_eq!(parse_timestamp("2024-02-30", true), None);
        assert_eq!(parse_timestamp("2024-03-05T25:00:00", true), None);
    }

    #[test]
    fn format_is_the_inverse_of_parse() {
        for text in [
            "2026-12-31 23:59:59",
            "2028-02-29 00:00:00",
            "2024-03-05 08:00:00",
            "1999-12-31 23:59:59",
            "2100-03-01 00:00:00",
        ] {
            assert_eq!(format_timestamp(parse_timestamp(text, true).unwrap()), text);
        }
        let t = parse_timestamp("2026-12-31 23:59:59", true).unwrap();
        assert_eq!(format_timestamp(t + 0.001), "2026-12-31 23:59:59.001");
        assert_eq!(format_timestamp(t + 0.9996), "2027-01-01 00:00:00");
        assert_eq!(format_timestamp(t + 1.0), "2027-01-01 00:00:00");
        assert_eq!(format_timestamp(86_399.0), "1970-01-01 23:59:59");
        assert_eq!(format_timestamp(-1.0), "1969-12-31 23:59:59");
        let ms = parse_timestamp("2024-03-05 08:00:00.250", true).unwrap();
        assert_eq!(format_timestamp(ms), "2024-03-05 08:00:00.250");
        for bad in [f64::NAN, f64::INFINITY, -f64::INFINITY, 1e300] {
            assert_eq!(format_timestamp(bad), "n/a");
        }
    }

    #[test]
    fn column_classification() {
        assert_eq!(
            classify_numbers(&[0.0, 10.0, 20.0]),
            NumericTime::ElapsedSeconds
        );
        assert_eq!(
            classify_numbers(&[1.7e9, 1.7e9 + 10.0]),
            NumericTime::UnixSeconds
        );
        assert_eq!(classify_numbers(&[1.7e12]), NumericTime::UnixMilliseconds);
        assert_eq!(
            classify_numbers(&[45356.0, 45357.5]),
            NumericTime::ExcelDays
        );
        assert_eq!(classify_numbers(&[]), NumericTime::ElapsedSeconds);
    }
}
