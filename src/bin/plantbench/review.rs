//! The checks. Each one looks for something that is wrong with the *data*, not
//! with the process, and says what it saw so an engineer can confirm it.

use plantbench::num;
use plantbench::report::Severity;
use plantbench::table::Table;

/// A signal with fewer distinct values is a state or a setpoint. Holding one
/// value is what those do, so only gaps are looked for.
const MIN_DISTINCT: usize = 20;
/// Fewer readings than this say nothing about what is usual for a signal.
const MIN_READINGS: usize = 50;
/// A gap is longer than this many usual intervals.
const GAP_INTERVALS: f64 = 3.0;
/// Sampling is regular when nine in ten intervals are at most this many times
/// the median one. Otherwise the signal is recorded on change, and a long
/// interval is no gap.
const REGULAR_SPREAD: f64 = 1.5;
/// A stuck value repeats for at least this many readings...
const STUCK_READINGS: usize = 30;
/// ...and this many times longer than the signal usually holds a value.
const STUCK_RATIO: f64 = 20.0;
/// A spike leaves its neighbours by this many times what all but 5 % of the
/// readings do.
const SPIKE_RATIO: f64 = 10.0;
/// Share of the readings at the very lowest or highest value that suggests the
/// end of a range...
const LIMIT_SHARE: f64 = 0.01;
/// ...if the next value inside occurs this many times less often, and the
/// signal reaches the end through readings this close to it, as a share of the
/// range of the others. A pump that stops jumps to its resting value instead.
const LIMIT_RATIO: f64 = 10.0;
const LIMIT_APPROACH: f64 = 0.1;
/// Kendall's tau of the block medians above which a change is steady...
const DRIFT_TAU: f64 = 0.85;
/// ...how many times the usual scatter it must amount to...
const DRIFT_RATIO: f64 = 3.0;
/// ...and how far, as a share of the change, the block medians may usually lie
/// from a straight line. Part of a slow swing bends more than that.
const DRIFT_BEND: f64 = 0.025;
const DRIFT_BLOCKS: usize = 48;

/// What was looked for, in the order it is reported within a severity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Check {
    Empty,
    Gap,
    Stuck,
    Limit,
    Spike,
    Drift,
}

impl Check {
    pub fn word(self) -> &'static str {
        match self {
            Self::Empty => "no values",
            Self::Gap => "gap",
            Self::Stuck => "stuck",
            Self::Limit => "range limit",
            Self::Spike => "spikes",
            Self::Drift => "drift",
        }
    }

    /// `2 gaps`, `1 stuck value`: how many findings of this kind.
    pub fn counted(self, n: usize) -> String {
        let one = match self {
            Self::Empty => "empty signal",
            Self::Gap => "gap",
            Self::Stuck => "stuck value",
            Self::Limit => "range limit",
            Self::Spike => "signal with spikes",
            Self::Drift => "drift",
        };
        match (self, n) {
            (_, 1) => format!("1 {one}"),
            (Self::Spike, _) => format!("{n} signals with spikes"),
            _ => format!("{n} {one}s"),
        }
    }

    pub fn severity(self) -> Severity {
        match self {
            Self::Empty | Self::Gap | Self::Stuck | Self::Limit => Severity::Warning,
            Self::Spike | Self::Drift => Severity::Note,
        }
    }
}

/// How a signal behaves, which decides what can be wrong with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Empty,
    Constant,
    /// Few distinct values: a state, a setpoint, a mode.
    State,
    /// Never falls, apart from resets: a totaliser.
    Counter,
    Measurement,
}

impl Kind {
    pub fn word(self) -> &'static str {
        match self {
            Self::Empty => "no values",
            Self::Constant => "constant",
            Self::State => "state",
            Self::Counter => "counter",
            Self::Measurement => "measurement",
        }
    }
}

/// One signal with its own readings: missing values are left out, because in a
/// long export every other signal's time is missing here.
pub struct Signal {
    pub name: String,
    pub unit: String,
    pub time: Vec<f64>,
    pub value: Vec<f64>,
    pub kind: Kind,
    /// Median time between readings.
    pub interval: Option<f64>,
    /// Sampled at an even interval, as opposed to on change.
    pub regular: bool,
    pub min: f64,
    pub median: f64,
    pub max: f64,
}

/// A stretch of time, in the units of [`Table::time`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stretch {
    pub from: f64,
    pub to: f64,
}

impl Stretch {
    pub fn length(self) -> f64 {
        self.to - self.from
    }
}

/// The numbers behind an issue.
#[derive(Debug)]
pub enum Evidence {
    Empty,
    Gaps(Vec<Stretch>),
    /// Runs of one value: where, which, and how long the signal usually holds.
    Stuck {
        runs: Vec<(Stretch, f64)>,
        usual: f64,
    },
    Limit {
        value: f64,
        highest: bool,
        share: f64,
    },
    /// Times and values, and the distance most readings keep from neighbours.
    Spikes {
        points: Vec<(f64, f64)>,
        usual: f64,
    },
    /// Straight line `value = intercept + slope * (time - first time)`.
    Drift {
        slope: f64,
        intercept: f64,
        change: f64,
        scatter: f64,
    },
}

pub struct Issue {
    pub check: Check,
    /// Indices of the signals it concerns; several only for a shared gap.
    pub signals: Vec<usize>,
    pub evidence: Evidence,
}

pub struct Review {
    pub signals: Vec<Signal>,
    pub issues: Vec<Issue>,
    pub from: f64,
    pub to: f64,
    /// Rows on the shared time axis.
    pub rows: usize,
}

impl Review {
    pub fn period(&self) -> Stretch {
        Stretch {
            from: self.from,
            to: self.to,
        }
    }

    /// A gap in every evenly sampled signal at once belongs to the recording,
    /// not to one of its signals.
    pub fn concerns_all(&self, issue: &Issue) -> bool {
        let regular = self.signals.iter().filter(|s| s.regular).count();
        issue.check == Check::Gap && regular > 1 && issue.signals.len() == regular
    }

    /// Every gap of one signal, in order of time.
    pub fn gaps_of(&self, signal: usize) -> Vec<Stretch> {
        let mut all: Vec<Stretch> = self
            .issues
            .iter()
            .filter(|i| i.signals.contains(&signal))
            .filter_map(|i| match &i.evidence {
                Evidence::Gaps(gaps) => Some(gaps.iter().copied()),
                _ => None,
            })
            .flatten()
            .collect();
        all.sort_by(|a, b| a.from.total_cmp(&b.from));
        all
    }
}

pub fn review(table: &Table) -> Review {
    let (from, to) = (
        table.time.first().copied().unwrap_or(0.0),
        table.time.last().copied().unwrap_or(0.0),
    );
    let signals: Vec<Signal> = table
        .series
        .iter()
        .map(|s| describe(&s.name, &s.unit, &table.time, &s.values))
        .collect();
    let mut issues = Vec::new();
    for (i, s) in signals.iter().enumerate() {
        let mut found = |check, evidence| {
            issues.push(Issue {
                check,
                signals: vec![i],
                evidence,
            })
        };
        if s.kind == Kind::Empty {
            found(Check::Empty, Evidence::Empty);
        }
        if s.kind != Kind::Measurement {
            continue;
        }
        let limit = limit(s);
        let covered = match &limit {
            Some(Evidence::Limit { value, .. }) => Some(*value),
            _ => None,
        };
        if let Some(e) = stuck(s, covered) {
            found(Check::Stuck, e);
        }
        if let Some(e) = limit {
            found(Check::Limit, e);
        }
        if let Some(e) = spikes(s) {
            found(Check::Spike, e);
        }
        if let Some(e) = drift(s) {
            found(Check::Drift, e);
        }
    }
    issues.extend(shared_gaps(&signals, from, to));
    // What concerns most signals comes first: a stopped logger before one tag.
    issues.sort_by_key(|i| {
        let breadth = std::cmp::Reverse(i.signals.len());
        (i.check.severity(), i.check, breadth, i.signals[0])
    });
    Review {
        signals,
        issues,
        from,
        to,
        rows: table.len(),
    }
}

fn describe(name: &str, unit: &str, time: &[f64], values: &[f64]) -> Signal {
    let (time, value): (Vec<f64>, Vec<f64>) = time
        .iter()
        .zip(values)
        .filter(|(_, v)| v.is_finite())
        .map(|(&t, &v)| (t, v))
        .unzip();
    let intervals: Vec<f64> = time.windows(2).map(|w| w[1] - w[0]).collect();
    let interval = num::median(&intervals).ok();
    let regular = interval.is_some_and(|usual| {
        num::quantile(&intervals, 0.9).is_ok_and(|long| long <= REGULAR_SPREAD * usual)
    });
    let quantile = |q: f64| num::quantile(&value, q).unwrap_or(f64::NAN);
    let (min, median, max) = (quantile(0.0), quantile(0.5), quantile(1.0));
    let kind = if value.is_empty() {
        Kind::Empty
    } else if min == max {
        Kind::Constant
    } else if few_values(&value) {
        Kind::State
    } else if is_counter(&value) {
        Kind::Counter
    } else {
        Kind::Measurement
    };
    Signal {
        name: name.to_string(),
        unit: unit.to_string(),
        time,
        value,
        kind,
        interval,
        regular,
        min,
        median,
        max,
    }
}

fn few_values(value: &[f64]) -> bool {
    let mut seen: Vec<f64> = Vec::with_capacity(MIN_DISTINCT);
    for &v in value {
        if !seen.contains(&v) {
            seen.push(v);
            if seen.len() >= MIN_DISTINCT {
                return false;
            }
        }
    }
    true
}

/// Rises or holds in all but one in a hundred steps, and those are resets:
/// they fall most of the way back.
fn is_counter(value: &[f64]) -> bool {
    let mut top = f64::NEG_INFINITY;
    let mut bottom = f64::INFINITY;
    let mut resets = 0usize;
    for w in value.windows(2) {
        top = top.max(w[0]);
        bottom = bottom.min(w[0]);
        if w[1] < w[0] {
            if w[0] - w[1] < 0.5 * (top - bottom) {
                return false;
            }
            resets += 1;
        }
    }
    resets * 100 <= value.len()
}

// ----- gaps -------------------------------------------------------------------

/// Where a regularly sampled signal has no readings, including before its
/// first and after its last one.
fn gaps(s: &Signal, from: f64, to: f64) -> Vec<Stretch> {
    let (Some(interval), true, Some(&first), Some(&last)) =
        (s.interval, s.regular, s.time.first(), s.time.last())
    else {
        return Vec::new();
    };
    let edges = [Stretch { from, to: first }, Stretch { from: last, to }];
    let inside = s.time.windows(2).map(|w| Stretch {
        from: w[0],
        to: w[1],
    });
    let long = |g: &Stretch| g.length() > GAP_INTERVALS * interval;
    let mut found: Vec<Stretch> = inside.chain(edges).filter(long).collect();
    found.sort_by(|a, b| a.from.total_cmp(&b.from));
    found
}

/// One issue for every set of signals that went missing together: a stopped
/// logger is one event, not one per tag.
fn shared_gaps(signals: &[Signal], from: f64, to: f64) -> Vec<Issue> {
    let mut all: Vec<(Stretch, usize, f64)> = Vec::new();
    for (i, s) in signals.iter().enumerate() {
        let interval = s.interval.unwrap_or(0.0);
        all.extend(gaps(s, from, to).into_iter().map(|g| (g, i, interval)));
    }
    all.sort_by(|a, b| a.0.from.total_cmp(&b.0.from).then(a.1.cmp(&b.1)));

    // Gaps that begin and end within one interval of each other are the same.
    let mut events: Vec<(Stretch, f64, Vec<usize>)> = Vec::new();
    for (gap, signal, interval) in all {
        let same = events.iter_mut().rev().take(64).find(|(g, step, members)| {
            let near = |a: f64, b: f64| (a - b).abs() <= step.max(interval);
            near(g.from, gap.from) && near(g.to, gap.to) && members.last() != Some(&signal)
        });
        match same {
            Some((g, step, members)) => {
                // What nobody recorded.
                g.from = g.from.max(gap.from);
                g.to = g.to.min(gap.to);
                *step = step.max(interval);
                members.push(signal);
            }
            None => events.push((gap, interval, vec![signal])),
        }
    }
    let mut issues: Vec<(Vec<usize>, Vec<Stretch>)> = Vec::new();
    for (gap, _, mut members) in events {
        members.sort_unstable();
        match issues.iter_mut().find(|(m, _)| *m == members) {
            Some((_, list)) => list.push(gap),
            None => issues.push((members, vec![gap])),
        }
    }
    issues
        .into_iter()
        .map(|(signals, list)| Issue {
            check: Check::Gap,
            signals,
            evidence: Evidence::Gaps(list),
        })
        .collect()
}

// ----- stuck, limits, spikes, drift -------------------------------------------

/// Runs of one repeated value that are far longer than the others. `limit` is
/// a value that is already reported as the end of the range.
fn stuck(s: &Signal, limit: Option<f64>) -> Option<Evidence> {
    // (first index, length)
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for (i, v) in s.value.iter().enumerate() {
        match runs.last_mut() {
            Some((start, length)) if s.value[*start] == *v => *length += 1,
            _ => runs.push((i, 1)),
        }
    }
    let mut by_length = runs.clone();
    by_length.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let mut rest = s.value.len();
    let mut found = 0;
    let mut usual = 1.0;
    // Judge each long run by the runs that are left once it is taken out.
    for (k, &(_, length)) in by_length.iter().enumerate() {
        rest -= length;
        let others = by_length.len() - k - 1;
        if others < MIN_DISTINCT {
            break;
        }
        usual = rest as f64 / others as f64;
        if length < STUCK_READINGS || (length as f64) < STUCK_RATIO * usual {
            break;
        }
        found = k + 1;
    }
    if found == 0 {
        return None;
    }
    let mut stuck: Vec<(Stretch, f64)> = by_length[..found]
        .iter()
        .map(|&(start, length)| {
            let stretch = Stretch {
                from: s.time[start],
                to: s.time[start + length - 1],
            };
            (stretch, s.value[start])
        })
        .collect();
    // The lowest or highest value is also where a machine rests: at zero, or at
    // the same live zero every time it stops. Held once, it is a freeze.
    let visits = |v: f64| stuck.iter().filter(|(_, w)| *w == v).count();
    let rests = |v: f64| (v == s.min || v == s.max) && ((v == 0.0 && v == s.min) || visits(v) > 1);
    let keep: Vec<bool> = stuck
        .iter()
        .map(|&(_, v)| limit != Some(v) && !rests(v))
        .collect();
    let mut keep = keep.into_iter();
    stuck.retain(|_| keep.next().unwrap_or(false));
    stuck.sort_by(|a, b| a.0.from.total_cmp(&b.0.from));
    let usual = usual * s.interval.unwrap_or(0.0);
    (!stuck.is_empty()).then_some(Evidence::Stuck { runs: stuck, usual })
}

/// Readings piled up on the lowest or highest value of the recording.
fn limit(s: &Signal) -> Option<Evidence> {
    let n = s.value.len();
    if n < MIN_READINGS {
        return None;
    }
    let count = |v: f64| s.value.iter().filter(|&&x| x == v).count();
    let highest_below = |v: f64| {
        s.value
            .iter()
            .copied()
            .filter(|&x| x < v)
            .fold(f64::NEG_INFINITY, f64::max)
    };
    let lowest_above = |v: f64| {
        s.value
            .iter()
            .copied()
            .filter(|&x| x > v)
            .fold(f64::INFINITY, f64::min)
    };
    [
        (s.max, highest_below(s.max), true),
        (s.min, lowest_above(s.min), false),
    ]
    .into_iter()
    .filter_map(|(end, next, highest)| {
        let at_end = count(end);
        let share = at_end as f64 / n as f64;
        let piled = at_end >= 10 && at_end as f64 >= LIMIT_RATIO * count(next) as f64;
        // Resting at zero is what a flow or a current does when it is off.
        let off = end == 0.0 && !highest;
        (piled && share >= LIMIT_SHARE && !off && approaches(&s.value, end, next))
            .then_some((share, end, highest))
    })
    .max_by(|a, b| a.0.total_cmp(&b.0))
    .map(|(share, value, highest)| Evidence::Limit {
        value,
        highest,
        share,
    })
}

/// Whether most visits to `end` begin and finish close to it. `next` is the
/// value nearest to `end`.
fn approaches(value: &[f64], end: f64, next: f64) -> bool {
    let others = value.iter().copied().filter(|&v| v != end);
    let far = others.fold(next, |far, v| {
        if (v - end).abs() > (far - end).abs() {
            v
        } else {
            far
        }
    });
    let near = |v: f64| (v - end).abs() <= LIMIT_APPROACH * (far - next).abs();
    let (mut close, mut sides) = (0usize, 0usize);
    for w in value.windows(2) {
        let outside = match (w[0] == end, w[1] == end) {
            (true, false) => w[1],
            (false, true) => w[0],
            _ => continue,
        };
        sides += 1;
        close += usize::from(near(outside));
    }
    close * 2 > sides
}

/// One or two readings far from both sides, where the signal then returns.
fn spikes(s: &Signal) -> Option<Evidence> {
    let v = &s.value;
    if v.len() < MIN_READINGS {
        return None;
    }
    let away: Vec<f64> = (0..v.len())
        .map(|i| {
            let around = &v[i.saturating_sub(2)..(i + 3).min(v.len())];
            let mut sorted = [0.0; 5];
            let sorted = &mut sorted[..around.len()];
            sorted.copy_from_slice(around);
            sorted.sort_by(f64::total_cmp);
            v[i] - sorted[around.len() / 2]
        })
        .collect();
    let size: Vec<f64> = away.iter().map(|d| d.abs()).collect();
    // Most readings of a coarse signal equal the median around them; a tenth
    // of a percent of the range stands in for a scatter of zero.
    let usual = num::quantile(&size, 0.95).ok()?.max((s.max - s.min) * 1e-3);
    let mut points: Vec<(f64, f64)> = Vec::new();
    for i in 2..v.len() - 2 {
        let returns = (v[i - 2] - v[i + 2]).abs() < 0.25 * size[i];
        if size[i] > SPIKE_RATIO * usual && returns {
            points.push((s.time[i], v[i]));
        }
    }
    (!points.is_empty()).then_some(Evidence::Spikes { points, usual })
}

/// A steady change over the whole recording, judged on medians of equal blocks
/// of time so that noise and single events do not count.
fn drift(s: &Signal) -> Option<Evidence> {
    let (first, last) = (*s.time.first()?, *s.time.last()?);
    let blocks = (s.value.len() / 5).min(DRIFT_BLOCKS);
    if blocks < 12 || last <= first {
        return None;
    }
    let width = (last - first) / blocks as f64;
    let (mut at, mut level) = (Vec::new(), Vec::new());
    let mut start = 0;
    for b in 0..blocks {
        let end = if b + 1 == blocks {
            s.time.len()
        } else {
            s.time
                .partition_point(|&t| t < first + (b + 1) as f64 * width)
        };
        if end > start {
            at.push(num::median(&s.time[start..end]).ok()? - first);
            level.push(num::median(&s.value[start..end]).ok()?);
        }
        start = end;
    }
    if at.len() < 12 || num::mann_kendall(&level).ok()?.tau.abs() < DRIFT_TAU {
        return None;
    }
    let fit = num::theil_sen_xy(&at, &level).ok()?;
    let change = fit.slope * (last - first);
    let bends: Vec<f64> = at
        .iter()
        .zip(&level)
        .map(|(t, v)| (v - fit.intercept - fit.slope * t).abs())
        .collect();
    if num::median(&bends).ok()? > DRIFT_BEND * change.abs() {
        return None;
    }
    let residuals: Vec<f64> = s
        .time
        .iter()
        .zip(&s.value)
        .map(|(t, v)| v - fit.intercept - fit.slope * (t - first))
        .collect();
    let scatter = 1.4826 * num::mad(&residuals).ok()?;
    (change.abs() >= DRIFT_RATIO * scatter && change != 0.0).then_some(Evidence::Drift {
        slope: fit.slope,
        intercept: fit.intercept,
        change,
        scatter,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use plantbench::table::Series;

    /// Uniform noise in -0.5..0.5, the same on every run.
    pub struct Noise(pub u64);
    impl Noise {
        pub fn next(&mut self) -> f64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 11) as f64 / 9_007_199_254_740_992.0 - 0.5
        }
    }

    const N: usize = 3000;

    fn round(v: f64) -> f64 {
        (v * 100.0).round() / 100.0
    }

    /// A process signal with nothing wrong: slow swing, noise, two decimals.
    fn healthy(seed: u64) -> Vec<f64> {
        let mut noise = Noise(seed);
        (0..N)
            .map(|i| round(50.0 + 8.0 * (i as f64 / 180.0).sin() + noise.next()))
            .collect()
    }

    fn table(signals: Vec<Vec<f64>>) -> Table {
        Table {
            time: (0..N).map(|i| 1.7e9 + 10.0 * i as f64).collect(),
            series: signals
                .into_iter()
                .enumerate()
                .map(|(i, values)| Series {
                    name: format!("S{i}"),
                    unit: String::new(),
                    values,
                })
                .collect(),
            notes: Vec::new(),
        }
    }

    fn found(values: Vec<f64>) -> Vec<Check> {
        let r = review(&table(vec![values]));
        r.issues.iter().map(|i| i.check).collect()
    }

    #[test]
    fn healthy_signals_raise_nothing() {
        for seed in 1..40 {
            assert_eq!(found(healthy(seed)), [], "seed {seed}");
        }
        // Coarse, slow, stepped, on/off, constant, and a counter with a reset.
        let slow = (0..N)
            .map(|i| (40.0 * (i as f64 / 400.0).sin()).round())
            .collect();
        let sine = (0..N).map(|i| round((i as f64 / 50.0).sin())).collect();
        let setpoint = (0..N).map(|i| if i < 900 { 40.0 } else { 45.0 }).collect();
        let pump = (0..N).map(|i| f64::from(u8::from(i % 700 < 500))).collect();
        let counter = (0..N).map(|i| ((i % 2500) / 3) as f64).collect();
        let mut noise = Noise(5);
        let mut stopping = |rest: f64| -> Vec<f64> {
            let mut flow = || round(80.0 + 9.0 * noise.next());
            (0..N)
                .map(|i| if i % 600 < 450 { flow() } else { rest })
                .collect()
        };
        let (stopped, idling) = (stopping(0.0), stopping(4.0));
        // Half a cycle of something slow: a rise, but not a steady one.
        let swing = healthy(6)
            .iter()
            .enumerate()
            .map(|(i, v)| {
                (v - 50.0) / 40.0 - 20.0 * (i as f64 / N as f64 * std::f64::consts::PI).cos()
            })
            .collect();
        for (name, values) in [
            ("slow", slow),
            ("sine", sine),
            ("setpoint", setpoint),
            ("pump", pump),
            ("constant", vec![7.0; N]),
            ("counter", counter),
            ("stopped at zero", stopped),
            ("stopped at live zero", idling),
            ("slow swing", swing),
        ] {
            assert_eq!(found(values), [], "{name}");
        }
    }

    #[test]
    fn a_gap_shared_by_signals_is_one_issue() {
        let mut a = healthy(1);
        let mut b = healthy(2);
        let mut c = healthy(3);
        for s in [&mut a, &mut b, &mut c] {
            s[1000..1050].fill(f64::NAN);
        }
        b[2000..2010].fill(f64::NAN);
        c[2900..].fill(f64::NAN);
        let r = review(&table(vec![a, b, c]));
        let gaps: Vec<(Vec<usize>, Vec<f64>)> = r
            .issues
            .iter()
            .map(|i| match &i.evidence {
                Evidence::Gaps(g) => (i.signals.clone(), g.iter().map(|g| g.length()).collect()),
                other => panic!("{other:?}"),
            })
            .collect();
        // From the last reading before to the first one after.
        assert_eq!(gaps[0], (vec![0, 1, 2], vec![510.0]));
        assert_eq!(gaps[1], (vec![1], vec![110.0]));
        assert_eq!(gaps[2], (vec![2], vec![1000.0]), "stopped before the end");
        assert_eq!(gaps.len(), 3);
        assert!(r.concerns_all(&r.issues[0]) && !r.concerns_all(&r.issues[1]));
        assert_eq!(r.gaps_of(1).len(), 2);
    }

    #[test]
    fn signals_recorded_on_change_have_no_gaps() {
        let mut values = healthy(1);
        let mut noise = Noise(9);
        for v in &mut values {
            if noise.next() > -0.3 {
                *v = f64::NAN;
            }
        }
        values[1000..1200].fill(f64::NAN);
        let r = review(&table(vec![values]));
        assert!(!r.signals[0].regular);
        assert!(r.issues.is_empty());
    }

    #[test]
    fn each_fault_is_found_and_only_that() {
        let mut stuck = healthy(1);
        let held = stuck[1200];
        stuck[1200..1500].fill(held);
        assert_eq!(found(stuck.clone()), [Check::Stuck]);
        let r = review(&table(vec![stuck]));
        let Evidence::Stuck { runs, usual } = &r.issues[0].evidence else {
            panic!()
        };
        assert_eq!(runs.len(), 1);
        assert_eq!((runs[0].0.length(), runs[0].1), (2990.0, held));
        assert!(*usual < 15.0);

        // Frozen at a value the signal never had before or after.
        for (from, to) in [(1200, 1300), (2900, N)] {
            let mut extreme = healthy(1);
            extreme[from..to].fill(100.0);
            assert_eq!(found(extreme), [Check::Stuck], "{from}..{to}");
        }

        let mut spiky = healthy(2);
        for i in [500, 1700, 1701, 2600] {
            spiky[i] = 95.0;
        }
        assert_eq!(found(spiky.clone()), [Check::Spike]);
        let r = review(&table(vec![spiky]));
        let Evidence::Spikes { points, .. } = &r.issues[0].evidence else {
            panic!()
        };
        assert_eq!(points.len(), 4);

        let clipped: Vec<f64> = healthy(3).iter().map(|v| v.min(56.0)).collect();
        assert_eq!(found(clipped), [Check::Limit]);

        let drifting = healthy(4)
            .iter()
            .enumerate()
            .map(|(i, v)| 50.0 + (v - 50.0) / 40.0 + 6.0 * i as f64 / N as f64)
            .collect::<Vec<_>>();
        assert_eq!(found(drifting.clone()), [Check::Drift]);
        let r = review(&table(vec![drifting]));
        let Evidence::Drift { change, .. } = r.issues[0].evidence else {
            panic!()
        };
        assert!((change - 6.0).abs() < 0.3, "{change}");

        assert_eq!(found(vec![f64::NAN; N]), [Check::Empty]);
    }

    #[test]
    fn tiny_tables_are_reviewed_without_a_panic() {
        for n in 0..8 {
            let t = Table {
                time: (0..n).map(f64::from).collect(),
                series: vec![Series {
                    name: "a".into(),
                    unit: String::new(),
                    values: (0..n).map(|i| f64::from(i * i % 5)).collect(),
                }],
                notes: Vec::new(),
            };
            let _ = review(&t);
        }
    }
}
