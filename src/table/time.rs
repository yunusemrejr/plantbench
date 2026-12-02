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
/// Unix milliseconds start where seconds would be past the year 5000.
const UNIX_MS_MIN: f64 = 1.0e11;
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
/// * 12-hour clocks: `08:00:00 AM`, `11:59:59 PM`
///
/// A bare number is read by size: 12 or more digits is Unix milliseconds,
/// 1980 to 2100 as seconds is Unix seconds, 25 569 to 80 000 is Excel serial
/// days, and any other non-negative number is elapsed seconds. A decimal comma
/// is not understood here; use `read_series` for such files.
///
/// ```
/// use plantbench::table::parse_timestamp;
/// assert_eq!(parse_timestamp("2024-03-05T08:00:00Z", true), Some(1_709_625_600.0));
/// assert_eq!(parse_timestamp("05.03.2024 08:00:00", true), Some(1_709_625_600.0));
/// assert_eq!(parse_timestamp("25/03/2024 08:00:00 AM", true), Some(1_711_353_600.0));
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
    parse_iso(s).or_else(|| {
        let d = split_date(s)?;
        let (day, month) = match d.order {
            Order::YearFirst => (d.second, d.first),
            _ if d.first > 12 || d.dotted => (d.first, d.second),
            _ if d.second > 12 => (d.second, d.first),
            _ if day_first => (d.first, d.second),
            _ => (d.second, d.first),
        };
        let date = NaiveDate::from_ymd_opt(d.year, month, day)?;
        Some(date_seconds(date) + parse_time_of_day(d.time)?)
    })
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
        let yy = num(parts[2])?;
        (
            if yy < 70 { 2000 + yy } else { 1900 + yy },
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
    let (clock, offset) = split_zone(rest)?;
    Some(date_seconds(date) + parse_time_of_day(clock)? - offset)
}

/// Split a trailing `Z`, `+hh:mm`, `+hhmm` or `+hh` zone off a clock; the
/// zone comes back as seconds east of UTC.
fn split_zone(rest: &str) -> Option<(&str, f64)> {
    if let Some(clock) = rest.strip_suffix(['Z', 'z']) {
        return Some((clock.trim_end(), 0.0));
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
    Some((rest[..i].trim_end(), sign * (h * 3600.0 + m * 60.0)))
}

/// Seconds since midnight from `HH:MM[:SS[.fff]]`, optionally `AM`/`PM`.
/// Empty text is midnight.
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
    UnixMilliseconds,
    UnixSeconds,
    ExcelDays,
    ElapsedSeconds,
}

impl NumericTime {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::UnixMilliseconds => "Unix milliseconds",
            Self::UnixSeconds => "Unix seconds",
            Self::ExcelDays => "Excel serial days",
            Self::ElapsedSeconds => "elapsed seconds, not calendar time",
        }
    }

    pub(crate) fn seconds(self, v: f64) -> f64 {
        match self {
            Self::UnixMilliseconds => v / 1000.0,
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
    if lo > hi {
        NumericTime::ElapsedSeconds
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
    fn rejects_nonsense_without_panicking() {
        for s in [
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
