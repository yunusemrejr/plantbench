//! Scales, ticks, number and time labels, decimation, escaping.

pub(crate) fn esc(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

pub(crate) fn nice_ticks(lo: f64, hi: f64, max: usize) -> Vec<f64> {
    if !lo.is_finite() || !hi.is_finite() {
        return vec![0.0, 1.0];
    }
    let (mut lo, mut hi) = (lo.min(hi), lo.max(hi));
    if lo == hi {
        let pad = if lo == 0.0 {
            1.0
        } else {
            (lo.abs() * 0.05).max(f64::MIN_POSITIVE)
        };
        lo -= pad;
        hi += pad;
    }
    let max = max.max(2);
    let span = hi - lo;
    if !span.is_finite() || span <= 0.0 {
        return vec![lo, hi];
    }
    let raw = span / (max - 1) as f64;
    let mut power = 10f64.powf(raw.log10().floor());
    if power == 0.0 {
        power = f64::MIN_POSITIVE;
    }
    for _ in 0..320 {
        for factor in [1.0, 2.0, 5.0] {
            let step = power * factor;
            if !step.is_finite() || step <= 0.0 {
                continue;
            }
            let start = (lo / step).floor();
            let end = (hi / step).ceil();
            let count = end - start + 1.0;
            if count.is_finite() && count >= 2.0 && count <= max as f64 {
                return (0..count as usize)
                    .map(|i| (start + i as f64) * step)
                    .collect();
            }
        }
        power *= 10.0;
        if !power.is_finite() {
            break;
        }
    }
    vec![lo, hi]
}

pub(crate) fn fmt_tick(value: f64, step: f64) -> String {
    if !value.is_finite() {
        return value.to_string();
    }
    if value == 0.0 {
        return "0".into();
    }
    let magnitude = value.abs();
    if !(1e-4..1e7).contains(&magnitude) {
        let precision = if step.is_finite() && step != 0.0 {
            (magnitude.log10().floor() - step.abs().log10().floor()).clamp(0.0, 15.0) as usize
        } else {
            6
        };
        return format!("{value:.precision$e}");
    }
    let digits = if step.is_finite() && step != 0.0 {
        (-step.abs().log10().floor()).clamp(0.0, 15.0) as usize
    } else {
        6
    };
    let s = format!("{value:.digits$}");
    if s.parse::<f64>().unwrap_or(value) == 0.0 {
        "0".into()
    } else {
        s
    }
}

// Gregorian calendar, relative to 1970-01-01.
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let mut year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = mp + if mp < 10 { 3 } else { -9 };
    year += i64::from(month <= 2);
    (year, month, day)
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = year - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = month + if month > 2 { -3 } else { 9 };
    let doy = (153 * mp + 2) / 5 + day - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

fn parts(t: f64) -> (i64, i64, i64, i64, i64, i64) {
    // Keep calendar arithmetic safely inside i64 even for pathological input.
    let seconds = if t.is_finite() {
        t.floor().clamp(-8.0e12, 8.0e12) as i64
    } else {
        0
    };
    let days = seconds.div_euclid(86_400);
    let s = seconds.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    (y, m, d, s / 3600, s % 3600 / 60, s % 60)
}

pub(crate) fn fmt_time(t: f64) -> String {
    let (y, m, d, h, min, s) = parts(t);
    format!("{y:04}-{m:02}-{d:02} {h:02}:{min:02}:{s:02}")
}

pub(crate) fn time_ticks(t0: f64, t1: f64, max: usize) -> Vec<(f64, String)> {
    if !t0.is_finite() || !t1.is_finite() {
        return vec![(0.0, "1 Jan 00:00:00".into())];
    }
    let (lo, hi) = (t0.min(t1).max(-8.0e12), t0.max(t1).min(8.0e12));
    if lo > hi {
        return Vec::new();
    }
    let max = max.max(1);
    let months = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let fixed = [
        1_i64, 5, 15, 30, 60, 300, 900, 1800, 3600, 10800, 21600, 43200, 86400, 604800,
    ];
    let mut chosen = 0_i64;
    let mut values = Vec::new();
    for step in fixed {
        let offset = if step == 604800 { 4 * 86400 } else { 0 };
        let first = ((lo as i64 - offset).div_euclid(step)) * step + offset;
        let first = if (first as f64) < lo {
            first + step
        } else {
            first
        };
        let count = if first as f64 > hi {
            0
        } else {
            ((hi - first as f64) / step as f64).floor() as usize + 1
        };
        if count <= max {
            chosen = step;
            values = (0..count)
                .map(|i| (first + i as i64 * step) as f64)
                .collect();
            break;
        }
    }
    let mut month_step = 0_i64;
    if chosen == 0 {
        let (year, month, ..) = parts(lo);
        let index = year * 12 + month - 1;
        for step in [1_i64, 3, 12] {
            let mut m = index.div_euclid(step) * step;
            let timestamp =
                |m: i64| days_from_civil(m.div_euclid(12), m.rem_euclid(12) + 1, 1) * 86400;
            if (timestamp(m) as f64) < lo {
                m += step;
            }
            let (end_year, end_month, ..) = parts(hi);
            let end = end_year * 12 + end_month - 1;
            let count = if m > end {
                0
            } else {
                ((end - m) / step + 1) as usize
            };
            if count <= max {
                month_step = step;
                values = (0..count)
                    .map(|i| timestamp(m + i as i64 * step) as f64)
                    .filter(|v| *v <= hi)
                    .collect();
                break;
            }
        }
        if month_step == 0 {
            let years = ((hi - lo) / (365.2425 * 86400.0) / max as f64)
                .ceil()
                .max(1.0) as i64;
            let mut y = year.div_euclid(years) * years;
            if ((days_from_civil(y, 1, 1) * 86400) as f64) < lo {
                y += years;
            }
            while values.len() < max {
                let t = (days_from_civil(y, 1, 1) * 86400) as f64;
                if t > hi {
                    break;
                }
                values.push(t);
                y += years;
            }
            month_step = 12;
        }
    }
    let mut previous_day = None;
    values
        .into_iter()
        .map(|t| {
            let (y, m, d, h, min, s) = parts(t);
            let mon = months[(m - 1) as usize];
            let label = if month_step >= 12 {
                format!("{y}")
            } else if month_step > 0 {
                format!("{mon} {y}")
            } else if chosen >= 86400 {
                format!("{d} {mon} {y}")
            } else {
                let time = if chosen < 60 {
                    format!("{h:02}:{min:02}:{s:02}")
                } else {
                    format!("{h:02}:{min:02}")
                };
                if previous_day != Some((y, m, d)) {
                    format!("{d} {mon} {time}")
                } else {
                    time
                }
            };
            previous_day = Some((y, m, d));
            (t, label)
        })
        .collect()
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Scale {
    pub d0: f64,
    pub d1: f64,
    pub p0: f64,
    pub p1: f64,
}
impl Scale {
    pub(crate) fn at(&self, v: f64) -> f64 {
        if self.d0 == self.d1 {
            (self.p0 + self.p1) / 2.0
        } else {
            self.p0 + (v - self.d0) / (self.d1 - self.d0) * (self.p1 - self.p0)
        }
    }
}

pub(crate) fn decimate(x: &[f64], y: &[f64], columns: usize) -> (Vec<Vec<(f64, f64)>>, usize) {
    let n = x.len().min(y.len());
    let columns = columns.max(1);
    let mut runs = Vec::new();
    let mut skipped = 0;
    let mut start = 0;
    for i in 0..=n {
        if i < n && x[i].is_finite() && y[i].is_finite() {
            continue;
        }
        if start < i {
            let mut run = Vec::new();
            if i - start <= columns.saturating_mul(4) {
                run.extend((start..i).map(|j| (x[j], y[j])));
            } else {
                let xmin = x[start..i].iter().copied().fold(f64::INFINITY, f64::min);
                let xmax = x[start..i]
                    .iter()
                    .copied()
                    .fold(f64::NEG_INFINITY, f64::max);
                let mut buckets: Vec<Vec<usize>> = vec![Vec::new(); columns];
                for j in start..i {
                    let col = if xmin == xmax {
                        0
                    } else {
                        (((x[j] - xmin) / (xmax - xmin) * columns as f64) as usize).min(columns - 1)
                    };
                    let b = &mut buckets[col];
                    if b.is_empty() {
                        b.extend([j, j, j, j]);
                    } else {
                        if y[j] < y[b[1]] {
                            b[1] = j;
                        }
                        if y[j] > y[b[2]] {
                            b[2] = j;
                        }
                        b[3] = j;
                    }
                }
                let mut indices: Vec<usize> = buckets.into_iter().flatten().collect();
                indices.sort_unstable();
                indices.dedup();
                run.extend(indices.into_iter().map(|j| (x[j], y[j])));
            }
            runs.push(run);
        }
        if i < n {
            skipped += 1;
        }
        start = i + 1;
    }
    (runs, skipped)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn escapes_and_formats() {
        assert_eq!(esc("&<>\"'"), "&amp;&lt;&gt;&quot;&#39;");
        assert_eq!(fmt_tick(-0.0, 1.0), "0");
        assert_eq!(fmt_tick(1234.5, 0.5), "1234.5");
        assert_eq!(fmt_tick(0.0001, 0.0001), "0.0001");
        assert!(fmt_tick(1e-5, 1e-5).contains('e'));
        assert!(fmt_tick(1e7, 1.0).contains('e'));
        assert_ne!(fmt_tick(1.2, 0.1), fmt_tick(1.3, 0.1));
        assert_eq!(fmt_time(0.0), "1970-01-01 00:00:00");
    }
    #[test]
    fn ticks_cover() {
        for (a, b) in [
            (0.1, 9.0),
            (1e-9, 5e-9),
            (1e12, 9e12),
            (3.0, 3.0),
            (10.0, -2.0),
        ] {
            let t = nice_ticks(a, b, 8);
            assert!(t.len() <= 8 && t[0] <= a.min(b) && *t.last().unwrap() >= a.max(b));
        }
    }
    #[test]
    fn calendar_ticks() {
        let start = days_from_civil(2024, 1, 1) as f64 * 86400.0;
        for duration in [
            30.0,
            7200.0,
            3.0 * 86400.0,
            120.0 * 86400.0,
            5.0 * 366.0 * 86400.0,
        ] {
            let t = time_ticks(start, start + duration, 6);
            assert!(!t.is_empty() && t.len() <= 6);
        }
        let end = days_from_civil(2024, 5, 1) as f64 * 86400.0;
        let t = time_ticks(start, end, 5);
        assert!(t
            .iter()
            .any(|(x, _)| *x == days_from_civil(2024, 3, 1) as f64 * 86400.0));
    }
    #[test]
    fn decimation_extremes_and_gaps() {
        let x: Vec<f64> = (0..1_000_000).map(|i| i as f64).collect();
        let mut y: Vec<f64> = x.iter().map(|v| (v / 100.0).sin()).collect();
        y[500_000] = 100.0;
        let (runs, n) = decimate(&x, &y, 720);
        assert_eq!(n, 0);
        assert!(runs[0].len() <= 2880);
        assert!(runs[0].iter().any(|p| p.1 == 100.0));
        y[20] = f64::NAN;
        let (runs, n) = decimate(&x, &y, 720);
        assert_eq!(n, 1);
        assert_eq!(runs.len(), 2);
    }
}
