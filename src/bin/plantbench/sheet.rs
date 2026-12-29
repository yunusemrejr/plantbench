//! Turns a review into sentences, an HTML report and JSON.

use crate::review::{Check, Evidence, Issue, Kind, Review, Signal};
use crate::words::{
    count, duration, estimate, is_calendar, list, number, percent, time, with_unit,
};
use plantbench::report::{
    Block, Cell, Chart, Finding, Heatmap, LineChart, LineSeries, Report, Section, Severity, Span,
    Table, XAxis,
};
use std::fmt::Write as _;

/// Findings that get a chart; each one holds the whole recording.
const MAX_CHARTS: usize = 16;
/// Spans drawn on one chart, names listed in one fact, rows in the coverage map.
const MAX_SPANS: usize = 40;
const MAX_NAMES: usize = 12;
/// Readings a gap may add to a chart as missing.
const MAX_MISSING: usize = 100_000;
const MAX_COVERAGE_ROWS: usize = 60;
const COVERAGE_COLUMNS: usize = 24;

/// Where the data came from.
pub struct Source {
    pub file: String,
    pub sha256: String,
    pub notes: Vec<String>,
}

/// One issue in words, shared by the terminal, the report and the JSON.
pub struct Text {
    pub title: String,
    pub facts: Vec<(String, String)>,
    pub meaning: String,
}

fn fact(label: &str, value: String) -> (String, String) {
    (label.into(), value)
}

pub fn describe(r: &Review, issue: &Issue) -> Text {
    let calendar = is_calendar(r.from);
    let at = |t: f64| time(t, calendar);
    let first = &r.signals[issue.signals[0]];
    let name = first.name.as_str();
    let unit = first.unit.as_str();
    match &issue.evidence {
        Evidence::Empty => Text {
            title: format!("{name} has no values"),
            facts: Vec::new(),
            meaning: "The column exists but no reading in it is a usable number. The export may have failed for this tag, or every reading may be marked bad.".into(),
        },
        Evidence::Gaps(gaps) => {
            let total: f64 = gaps.iter().map(|g| g.length()).sum();
            let longest = gaps
                .iter()
                .copied()
                .max_by(|a, b| a.length().total_cmp(&b.length()))
                .unwrap_or(gaps[0]);
            let all = r.concerns_all(issue);
            let names: Vec<&str> = issue.signals.iter().map(|&i| r.signals[i].name.as_str()).collect();
            let (who, verb) = match (all, names.len()) {
                (true, n) if n == r.signals.len() => (format!("All {n} signals"), "have"),
                (true, n) => (format!("All {n} evenly sampled signals"), "have"),
                (_, 1) => (names[0].to_string(), "has"),
                _ => (list(&names), "have"),
            };
            let (starts, ends) = (longest.from <= r.from, longest.to >= r.to);
            let title = if gaps.len() > 1 {
                format!("{who} {verb} {} gaps, {} in total", gaps.len(), duration(total))
            } else if ends {
                format!("{who} stopped {} before the end", duration(total))
            } else if starts {
                format!("{who} started {} late", duration(total))
            } else {
                format!("{who} {verb} no readings for {}", duration(total))
            };
            let mut facts = Vec::new();
            if gaps.len() > 1 {
                facts.push(fact("Longest", duration(longest.length())));
            }
            if !starts {
                facts.push(fact("Last reading before", at(longest.from)));
            }
            if !ends {
                facts.push(fact("First reading after", at(longest.to)));
            }
            if let Some(interval) = first.interval {
                facts.push(fact("Usual interval", duration(interval)));
            }
            if names.len() > 1 && !all {
                let mut listed = names[..names.len().min(MAX_NAMES)].join(", ");
                if names.len() > MAX_NAMES {
                    let _ = write!(listed, " and {} more", names.len() - MAX_NAMES);
                }
                facts.push(fact("Signals", listed));
            }
            Text {
                title,
                facts,
                meaning: if names.len() > 1 {
                    "These signals went missing together, which points to what they share: the logger, the network or the export. What the process did in this time is not in the file.".into()
                } else {
                    "Other signals kept recording, which points to this transmitter, its channel or its tag. What it would have shown in this time is not in the file.".into()
                },
            }
        }
        Evidence::Stuck { runs, usual } => {
            let longest = runs
                .iter()
                .copied()
                .max_by(|a, b| a.0.length().total_cmp(&b.0.length()))
                .unwrap_or(runs[0]);
            let mut facts = vec![
                fact("Value", with_unit(longest.1, unit)),
                fact("From", at(longest.0.from)),
                fact("To", at(longest.0.to)),
                fact("Usually changes after", duration(*usual)),
            ];
            if runs.len() > 1 {
                facts.push(fact("Times in the recording", runs.len().to_string()));
            }
            Text {
                title: format!(
                    "{name} held exactly {} for {}",
                    with_unit(longest.1, unit),
                    duration(longest.0.length())
                ),
                facts,
                meaning: "A live measurement varies in its last digit. A frozen one usually means a stalled transmitter, a value held by the PLC after a fault, or a forced input. Averages over this time rest on one old reading.".into(),
            }
        }
        Evidence::Limit {
            value,
            highest,
            share,
        } => {
            let end = if *highest { "highest" } else { "lowest" };
            Text {
                title: format!(
                    "{name} sits at its {end} value, {}, for {} of its readings",
                    with_unit(*value, unit),
                    percent(*share)
                ),
                facts: vec![
                    fact("Value", with_unit(*value, unit)),
                    fact("Readings there", percent(*share)),
                    fact("Median", with_unit(first.median, unit)),
                ],
                meaning: "Readings pile up where a transmitter range, a scaling or an alarm clamp ends. The true value was at or beyond this point, so averages and extremes are not reliable. Compare with the configured range.".into(),
            }
        }
        Evidence::Spikes { points, usual } => {
            let far = |v: f64| (v - first.median).abs();
            let largest = points
                .iter()
                .copied()
                .max_by(|a, b| far(a.1).total_cmp(&far(b.1)))
                .unwrap_or(points[0]);
            Text {
                title: format!(
                    "{name} has {}, up to {}",
                    count(points.len(), "isolated spike"),
                    with_unit(largest.1, unit)
                ),
                facts: vec![
                    fact("Largest", with_unit(largest.1, unit)),
                    fact("At", at(largest.0)),
                    fact("Usual step between readings", format!("under {}", estimate(*usual, unit))),
                ],
                meaning: "One or two readings jump away and the next ones are back where they were. Few processes do that; loose wiring, interference and communication errors do. Decide whether to leave them out before taking a maximum or an average.".into(),
            }
        }
        Evidence::Drift {
            change, scatter, ..
        } => {
            let period = duration(r.period().length());
            let word = if *change > 0.0 { "rises" } else { "falls" };
            Text {
                title: format!(
                    "{name} {word} steadily, by about {} over {period}",
                    estimate(change.abs(), unit)
                ),
                facts: vec![
                    fact("Change", estimate(*change, unit)),
                    fact("Usual scatter", estimate(*scatter, unit)),
                    fact("Median", with_unit(first.median, unit)),
                ],
                meaning: "The process may have moved, or the instrument did: fouling, a leaking impulse line and a failing reference all look like this. Compare with a second instrument or a sample taken at the start and at the end.".into(),
            }
        }
    }
}

pub fn verdict(r: &Review) -> (Severity, String) {
    let signals = count(r.signals.len(), "signal");
    if r.issues.is_empty() {
        return (
            Severity::Normal,
            format!("Nothing to review in {signals}: no gaps, stuck values, range limits, spikes or steady drift."),
        );
    }
    // "2 gaps, 1 drift", in the order of the findings.
    let mut kinds: Vec<(Check, usize)> = Vec::new();
    for issue in &r.issues {
        match kinds.iter_mut().find(|(c, _)| *c == issue.check) {
            Some((_, n)) => *n += 1,
            None => kinds.push((issue.check, 1)),
        }
    }
    let kinds: Vec<String> = kinds.iter().map(|&(check, n)| check.counted(n)).collect();
    let worst = r.issues.iter().map(|i| i.check.severity()).min();
    (
        worst.unwrap_or_default(),
        format!(
            "{} to review in {signals}: {}.",
            count(r.issues.len(), "thing"),
            kinds.join(", ")
        ),
    )
}

fn x_axis(r: &Review) -> XAxis {
    if is_calendar(r.from) {
        XAxis::Time
    } else {
        XAxis::Number("Seconds".into())
    }
}

/// The readings as a line, with the ones that a gap swallowed as missing. They
/// also hold the place of a gap before the first or after the last reading.
fn line(r: &Review, signal: usize) -> LineSeries {
    let s = &r.signals[signal];
    let (mut x, mut y) = (Vec::new(), Vec::new());
    let mut gaps = r.gaps_of(signal).into_iter().peekable();
    let mut room = MAX_MISSING;
    let mut lose = |gap: crate::review::Stretch, x: &mut Vec<f64>, y: &mut Vec<f64>| {
        let interval = s.interval.unwrap_or(gap.length());
        let steps = ((gap.length() / interval).round() as usize).clamp(2, room.max(2));
        room = room.saturating_sub(steps);
        let first = usize::from(!x.is_empty()); // the reading at 0 is there
        let end = if gap.to >= r.to && s.time.last() != Some(&gap.to) {
            steps + 1
        } else {
            steps
        };
        for k in first..end {
            x.push(gap.from + gap.length() * k as f64 / steps as f64);
            y.push(f64::NAN);
        }
    };
    for (&t, &v) in s.time.iter().zip(&s.value) {
        while let Some(gap) = gaps.next_if(|g| g.to <= t) {
            lose(gap, &mut x, &mut y);
        }
        x.push(t);
        y.push(v);
    }
    for gap in gaps {
        lose(gap, &mut x, &mut y);
    }
    LineSeries {
        name: s.name.clone(),
        x,
        y,
        ..Default::default()
    }
}

fn chart(r: &Review, issue: &Issue) -> Option<Chart> {
    let s = &r.signals[issue.signals[0]];
    let severity = issue.check.severity();
    let mut chart = LineChart {
        title: if issue.signals.len() > 1 {
            format!("{}, the first of these signals", s.name)
        } else {
            s.name.clone()
        },
        y_label: s.unit.clone(),
        x_axis: x_axis(r),
        series: vec![line(r, issue.signals[0])],
        ..Default::default()
    };
    let span = |x0: f64, x1: f64| Span {
        x0,
        x1,
        label: String::new(),
        severity,
    };
    match &issue.evidence {
        Evidence::Empty => return None,
        Evidence::Gaps(gaps) => {
            chart.spans = gaps
                .iter()
                .take(MAX_SPANS)
                .map(|g| span(g.from, g.to))
                .collect();
        }
        Evidence::Stuck { runs, .. } => {
            chart.spans = runs
                .iter()
                .take(MAX_SPANS)
                .map(|(g, _)| span(g.from, g.to))
                .collect();
        }
        Evidence::Limit { value, highest, .. } => {
            let end = if *highest { "Highest" } else { "Lowest" };
            chart
                .levels
                .push((*value, format!("{end}: {}", with_unit(*value, &s.unit))));
        }
        Evidence::Spikes { .. } => {} // they stand out by themselves
        Evidence::Drift {
            slope, intercept, ..
        } => {
            let (a, b) = (s.time[0], s.time[s.time.len() - 1]);
            chart.series.push(LineSeries {
                name: "Steady change".into(),
                x: vec![a, b],
                y: vec![*intercept, intercept + slope * (b - a)],
                emphasis: severity,
                ..Default::default()
            });
        }
    }
    Some(Chart::Line(chart))
}

/// Share of the expected readings per signal and slice of time.
fn coverage(r: &Review) -> Option<Heatmap> {
    let length = r.period().length();
    let rows: Vec<&Signal> = r.signals.iter().take(MAX_COVERAGE_ROWS).collect();
    if length <= 0.0 || rows.is_empty() {
        return None;
    }
    let width = length / COVERAGE_COLUMNS as f64;
    let calendar = is_calendar(r.from);
    let col_labels = (0..COVERAGE_COLUMNS)
        .map(|c| {
            let start = r.from + c as f64 * width;
            // A slice begins at 00:59:59 when the last reading is at 23:59:40.
            let start = if calendar {
                (start / 60.0).round() * 60.0
            } else {
                start
            };
            let t = time(start, calendar);
            // The clock is enough here: the period is in the title block.
            if calendar && length <= 172_800.0 {
                t.get(11..16).unwrap_or(&t).to_string()
            } else {
                t.get(5..10).filter(|_| calendar).unwrap_or(&t).to_string()
            }
        })
        .collect();
    let values = rows
        .iter()
        .map(|s| {
            let mut seen = [0usize; COVERAGE_COLUMNS];
            for t in &s.time {
                seen[(((t - r.from) / width) as usize).min(COVERAGE_COLUMNS - 1)] += 1;
            }
            let expected = match s.interval {
                Some(i) if s.regular && i > 0.0 => (width / i).max(1.0),
                _ => 1.0, // recorded on change: any reading will do
            };
            seen.iter()
                .map(|&n| (n as f64 / expected * 100.0).min(100.0))
                .collect()
        })
        .collect();
    Some(Heatmap {
        title: "Share of the expected readings".into(),
        row_labels: rows.iter().map(|s| s.name.clone()).collect(),
        col_labels,
        values,
        lo: Some(0.0),
        hi: Some(100.0),
        value_label: "% present".into(),
        show_values: false,
    })
}

fn signal_table(r: &Review) -> Table {
    let headers = [
        "Signal",
        "Unit",
        "Readings",
        "Interval",
        "Lowest",
        "Median",
        "Highest",
        "Behaves as",
        "To review",
    ];
    let rows = r
        .signals
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let checks: Vec<Check> = r
                .issues
                .iter()
                .filter(|x| x.signals.contains(&i) && !r.concerns_all(x))
                .map(|x| x.check)
                .collect();
            let mut words: Vec<&str> = checks.iter().map(|c| c.word()).collect();
            words.dedup();
            let review = match checks.iter().map(|c| c.severity()).min() {
                Some(worst) => Cell::Mark(worst, words.join(", ")),
                None => Cell::Text(String::new()),
            };
            vec![
                Cell::Text(s.name.clone()),
                Cell::Text(s.unit.clone()),
                Cell::Num(s.value.len() as f64, 0),
                Cell::Text(match s.interval {
                    Some(i) if s.regular => duration(i),
                    Some(i) => format!("on change, median {}", duration(i)),
                    None => String::new(),
                }),
                Cell::Text(number(s.min)),
                Cell::Text(number(s.median)),
                Cell::Text(number(s.max)),
                Cell::Text(s.kind.word().into()),
                review,
            ]
        })
        .collect();
    Table {
        headers: headers.map(String::from).to_vec(),
        rows,
    }
}

pub fn report(r: &Review, source: &Source) -> Report {
    let calendar = is_calendar(r.from);
    let (severity, text) = verdict(r);
    let mut report = Report::new("plantbench", env!("CARGO_PKG_VERSION"))
        .title(&format!("First look at {}", source.file))
        .meta("Input", &source.file)
        .meta(
            "Period",
            &format!("{} to {}", time(r.from, calendar), time(r.to, calendar)),
        )
        .meta("Length", &duration(r.period().length()))
        .meta("Signals", &r.signals.len().to_string())
        .meta("Points in time", &r.rows.to_string())
        .meta("SHA-256", &source.sha256)
        .verdict(severity, &text);
    for (n, issue) in r.issues.iter().enumerate() {
        let text = describe(r, issue);
        report = report.finding(Finding {
            severity: issue.check.severity(),
            title: text.title,
            facts: text.facts,
            meaning: text.meaning,
            charts: chart(r, issue)
                .filter(|_| n < MAX_CHARTS)
                .into_iter()
                .collect(),
        });
    }
    if let Some(map) = coverage(r) {
        let mut blocks = vec![Block::Text("Dark is complete, white is empty. A signal recorded on change counts as present where it has any reading.".into())];
        if r.signals.len() > MAX_COVERAGE_ROWS {
            blocks.push(Block::Text(format!(
                "The first {MAX_COVERAGE_ROWS} of {} signals.",
                r.signals.len()
            )));
        }
        blocks.push(Block::Chart(Chart::Heatmap(map)));
        report = report.section(Section {
            title: "Where the data is".into(),
            blocks,
        });
    }
    let constant: Vec<&str> = r
        .signals
        .iter()
        .filter(|s| s.kind == Kind::Constant)
        .map(|s| s.name.as_str())
        .collect();
    let mut blocks = vec![Block::Table(signal_table(r))];
    if r.issues.iter().any(|i| r.concerns_all(i)) {
        blocks.push(Block::Text(
            "Gaps in the whole recording are among the findings and not repeated for each signal."
                .into(),
        ));
    }
    if !constant.is_empty() {
        blocks.push(Block::Text(format!(
            "{} never changed: {}. That is normal for a setpoint and not for a measurement.",
            count(constant.len(), "signal"),
            constant.join(", ")
        )));
    }
    report = report.section(Section {
        title: "Signals".into(),
        blocks,
    });
    let notes = if source.notes.is_empty() {
        "The file was read without repairs or guesses.".to_string()
    } else {
        "What the reader decided or repaired:".to_string()
    };
    let mut blocks = vec![Block::Text(notes)];
    blocks.extend(source.notes.iter().map(|n| Block::Text(format!("• {n}"))));
    report = report.section(Section {
        title: "How the file was read".into(),
        blocks,
    });
    report = report.section(Section {
        title: "What was looked for".into(),
        blocks: vec![Block::Facts(vec![
            fact("Gap", "Longer than 3 usual intervals, for signals sampled evenly".into()),
            fact("Stuck", "One value 30 times or more, and 20 times longer than usual".into()),
            fact("Range limit", "1 % or more of the readings on the last value, 10 times more than on the next, reached gradually; resting at 0 is not counted".into()),
            fact("Spike", "One or two readings, 10 times further from their neighbours than 95 % of readings".into()),
            fact("Drift", "Medians of 48 blocks rise or fall almost without exception (tau 0.85), along a straight line, by 3 times the scatter".into()),
        ]), Block::Text("Signals with fewer than 20 different values are treated as states or setpoints, and totalisers as counters: both are only checked for gaps. A clean result means that these patterns are absent, not that the readings are right.".into())],
    });
    report
        .check("Confirm each finding with someone who knows the instrument.")
        .check("Compare the period and the signal count with what you asked the historian for.")
        .check("Decide which stretches to leave out before calculating with this file.")
        .glossary("Interval", "Time from one reading of a signal to the next; the median over the recording.")
        .glossary("Scatter", "How far readings usually lie from the straight line through the recording (1.4826 times the median distance, like a standard deviation that ignores outliers).")
        .glossary("Counter", "A signal that only rises, apart from resets, such as a totaliser or running hours.")
}

// ----- JSON -------------------------------------------------------------------

fn string(out: &mut String, text: &str) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn value(out: &mut String, v: f64) {
    if v.is_finite() {
        let _ = write!(out, "{v}");
    } else {
        out.push_str("null");
    }
}

/// Writes `[a, b, ...]`.
fn array<T>(out: &mut String, items: &[T], mut each: impl FnMut(&mut String, &T)) {
    out.push('[');
    for (i, item) in items.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        each(out, item);
    }
    out.push(']');
}

/// The whole review as one JSON object. Times are in seconds, Unix time for a
/// calendar axis; `null` stands for a number that does not exist.
pub fn json(r: &Review, source: &Source) -> String {
    let mut o = String::from("{\"tool\":\"plantbench\",\"version\":");
    string(&mut o, env!("CARGO_PKG_VERSION"));
    o.push_str(",\"input\":");
    string(&mut o, &source.file);
    o.push_str(",\"sha256\":");
    string(&mut o, &source.sha256);
    let _ = write!(
        o,
        ",\"from\":{},\"to\":{},\"rows\":{}",
        r.from, r.to, r.rows
    );
    o.push_str(",\"signals\":");
    array(&mut o, &r.signals, |o, s| {
        o.push_str("{\"name\":");
        string(o, &s.name);
        o.push_str(",\"unit\":");
        string(o, &s.unit);
        let _ = write!(o, ",\"readings\":{},\"kind\":", s.value.len());
        string(o, s.kind.word());
        for (key, v) in [
            ("interval", s.interval.unwrap_or(f64::NAN)),
            ("min", s.min),
            ("median", s.median),
            ("max", s.max),
        ] {
            let _ = write!(o, ",\"{key}\":");
            value(o, v);
        }
        let _ = write!(o, ",\"regular\":{}}}", s.regular);
    });
    o.push_str(",\"findings\":");
    array(&mut o, &r.issues, |o, issue| {
        o.push_str("{\"check\":");
        string(o, issue.check.word());
        o.push_str(",\"severity\":");
        string(
            o,
            if issue.check.severity() == Severity::Warning {
                "warning"
            } else {
                "note"
            },
        );
        o.push_str(",\"signals\":");
        array(o, &issue.signals, |o, &i| string(o, &r.signals[i].name));
        o.push_str(",\"title\":");
        string(o, &describe(r, issue).title);
        // Where to look: stretches for gaps and stuck values, instants for
        // spikes, the whole recording otherwise.
        let whole = vec![(r.from, r.to)];
        let places: Vec<(f64, f64)> = match &issue.evidence {
            Evidence::Gaps(g) => g.iter().map(|g| (g.from, g.to)).collect(),
            Evidence::Stuck { runs, .. } => runs.iter().map(|(g, _)| (g.from, g.to)).collect(),
            Evidence::Spikes { points, .. } => points.iter().map(|p| (p.0, p.0)).collect(),
            _ => whole,
        };
        o.push_str(",\"places\":");
        array(o, &places, |o, (a, b)| {
            let _ = write!(o, "{{\"from\":{a},\"to\":{b}}}");
        });
        o.push('}');
    });
    o.push_str(",\"notes\":");
    array(&mut o, &source.notes, |o, n| string(o, n));
    o.push_str("}\n");
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    use plantbench::table::{Series, Table as Data};

    #[test]
    fn charts_keep_the_place_of_a_gap_at_either_end() {
        let n = 1000;
        let part = |from: usize, to: usize| {
            let v = |i: usize| (i as f64 / 9.0).sin() + (i * 7919 % 101) as f64 / 100.0;
            (0..n)
                .map(|i| if i >= from && i < to { v(i) } else { f64::NAN })
                .collect()
        };
        let series = |name: &str, values| Series {
            name: name.into(),
            unit: String::new(),
            values,
        };
        let review = crate::review::review(&Data {
            time: (0..n).map(|i| i as f64 * 10.0).collect(),
            series: vec![
                series("whole", part(0, n)),
                series("late", part(300, n)),
                series("early", part(0, 600)),
                series(
                    "middle",
                    [part(0, 400), part(500, n)].iter().fold(
                        vec![f64::NAN; n],
                        |all: Vec<f64>, p: &Vec<f64>| {
                            all.iter()
                                .zip(p)
                                .map(|(a, b)| if a.is_finite() { *a } else { *b })
                                .collect()
                        },
                    ),
                ),
            ],
            notes: Vec::new(),
        });
        for (signal, missing) in [(0, 0), (1, 300), (2, 400), (3, 100)] {
            let line = line(&review, signal);
            assert_eq!(line.x.len(), n, "{}", line.name);
            assert_eq!((line.x[0], line.x[n - 1]), (0.0, 9990.0), "{}", line.name);
            assert_eq!(line.y.iter().filter(|v| v.is_nan()).count(), missing);
            assert!(line.x.windows(2).all(|w| w[0] < w[1]));
        }
    }

    #[test]
    fn json_text_is_escaped() {
        let mut out = String::new();
        string(&mut out, "a\"b\\c\n\u{1}é");
        assert_eq!(out, "\"a\\\"b\\\\c\\u000a\\u0001é\"");
        let mut out = String::new();
        array(&mut out, &[1.5, f64::NAN], |o, v| value(o, *v));
        assert_eq!(out, "[1.5,null]");
    }
}
