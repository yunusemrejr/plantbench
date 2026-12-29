//! Numbers, times and durations as an engineer would write them.

use plantbench::table::format_timestamp;

/// Times from 1980 on are calendar times; a smaller axis counts seconds.
const CALENDAR_FROM: f64 = 315_532_800.0;

pub fn is_calendar(first: f64) -> bool {
    first >= CALENDAR_FROM
}

pub fn time(t: f64, calendar: bool) -> String {
    if calendar {
        format_timestamp(t)
    } else {
        format!("{} s", number(t))
    }
}

/// Five significant digits, without trailing zeros: enough for any reading.
pub fn number(v: f64) -> String {
    rounded(v, 5)
}

/// Two significant digits, for a quantity estimated from noisy readings.
pub fn estimate(v: f64, unit: &str) -> String {
    let text = rounded(v, 2);
    if unit.is_empty() {
        text
    } else {
        format!("{text} {unit}")
    }
}

fn rounded(v: f64, significant: i32) -> String {
    if v == 0.0 {
        return "0".into();
    }
    if !v.is_finite() {
        return "n/a".into();
    }
    let size = v.abs();
    if !(1e-4..1e9).contains(&size) {
        return format!("{v:.3e}");
    }
    let digits = (significant - 1 - size.log10().floor() as i32).max(0) as usize;
    let text = format!("{v:.digits$}");
    if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.').into()
    } else {
        text
    }
}

pub fn with_unit(v: f64, unit: &str) -> String {
    if unit.is_empty() {
        number(v)
    } else {
        format!("{} {unit}", number(v))
    }
}

/// The two largest parts: `9 min 40 s`, `2 d 4 h`, `0.5 s`.
pub fn duration(seconds: f64) -> String {
    if seconds < 60.0 {
        return format!("{} s", number(seconds));
    }
    let total = seconds.round() as u64;
    let parts = [
        (total / 86_400, "d"),
        (total % 86_400 / 3600, "h"),
        (total % 3600 / 60, "min"),
        (total % 60, "s"),
    ];
    let first = parts.iter().position(|p| p.0 > 0).unwrap_or(3);
    parts[first..]
        .iter()
        .take(2)
        .filter(|p| p.0 > 0)
        .map(|(n, unit)| format!("{n} {unit}"))
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn percent(share: f64) -> String {
    let p = share * 100.0;
    if p > 0.0 && p < 0.1 {
        "under 0.1 %".into()
    } else if p > 99.9 && p < 100.0 {
        "over 99.9 %".into()
    } else {
        format!("{} %", number((p * 10.0).round() / 10.0))
    }
}

/// `1 gap`, `3 gaps`.
pub fn count(n: usize, one: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {one}s")
    }
}

/// `A`, `A and B`, `A, B and 4 more`.
pub fn list(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [a] => (*a).into(),
        [a, b] => format!("{a} and {b}"),
        [a, b, c] => format!("{a}, {b} and {c}"),
        [a, b, rest @ ..] => format!("{a}, {b} and {} more", rest.len()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words() {
        for (v, text) in [
            (0.0, "0"),
            (100.0, "100"),
            (71.5, "71.5"),
            (-1234.567, "-1234.6"),
            (123_456.7, "123457"),
            (0.012_345_67, "0.012346"),
            (1e12, "1.000e12"),
            (f64::NAN, "n/a"),
        ] {
            assert_eq!(number(v), text);
        }
        assert_eq!(estimate(0.62208, "pH"), "0.62 pH");
        assert_eq!(estimate(-137.4, ""), "-137");
        for (s, text) in [
            (0.5, "0.5 s"),
            (40.0, "40 s"),
            (60.0, "1 min"),
            (580.0, "9 min 40 s"),
            (3600.0, "1 h"),
            (3601.0, "1 h"),
            (187_200.0, "2 d 4 h"),
        ] {
            assert_eq!(duration(s), text);
        }
        assert_eq!(percent(0.1234), "12.3 %");
        assert_eq!(percent(0.0001), "under 0.1 %");
        assert_eq!(percent(1.0), "100 %");
        assert_eq!(list(&["a", "b", "c", "d"]), "a, b and 2 more");
        assert_eq!(
            (count(1, "gap"), count(2, "gap")),
            ("1 gap".into(), "2 gaps".into())
        );
    }
}
