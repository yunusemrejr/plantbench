//! Time series from a plant CSV: one time axis, several named signals.

use std::borrow::Cow;
use std::path::Path;

use super::raw::{
    is_missing_marker, parse_number, read_grid, Decimal, Grid, Notes, RawOptions, Result,
    TableError,
};
use super::time::{
    classify_numbers, date_order, format_timestamp, parse_calendar, parse_compact_date,
    parse_time_of_day, DateOrder, NumericTime,
};

/// Largest grid [`Table::resample`] will build.
const MAX_GRID_POINTS: f64 = 10_000_000.0;
/// Smallest share of a column that must parse as times for it to be the time
/// column; a few damaged rows must not hide it.
const TIME_COLUMN_SHARE: f64 = 0.5;
/// Share of a column's values that must be numbers for it to be a signal; a
/// few unreadable cells must not drop a whole signal.
const SIGNAL_SHARE: f64 = 0.5;

/// How a date such as `03/04/2024` is read when the text does not say.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DayMonth {
    /// Decide from the column: a day above 12 settles it; if every date is
    /// ambiguous, the order that makes the shorter span of time wins (a plant
    /// logs continuously), day-first on a tie. Ambiguity is noted.
    #[default]
    Infer,
    /// `03/04/2024` is 3 April.
    DayFirst,
    /// `03/04/2024` is 4 March.
    MonthFirst,
}

/// What the numbers in a quality column mean. Historians disagree: 0 is bad in
/// OPC DA and good in OPC UA. Words such as `Good` or `BadNoData` are read the
/// same way under every setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum QualityCodes {
    /// Decide from the column: its name and the numbers in it. See
    /// `docs/table.md` for the order of the rules. A choice that the numbers
    /// leave open is noted.
    #[default]
    Infer,
    /// OPC DA: bits 6 and 7 are the quality, so 192 to 255 is good. A vendor
    /// byte above them is ignored.
    OpcDa,
    /// OPC UA StatusCode: the top two of 32 bits are the severity, so 0 is good
    /// and 0x80000000 (also written as a negative number) is bad.
    OpcUa,
    /// Share of the interval that was good, as in GE Proficy: 100 is good.
    Percent,
    /// A flag where 1 is good and 0 is bad.
    OneIsGood,
    /// A code where 0 is good and anything else is not, as in the `Quality`
    /// column of AVEVA Historian.
    ZeroIsGood,
}

/// Settings for [`read_series`]. Everything left at its default is detected.
#[derive(Debug, Clone, Default)]
pub struct SeriesOptions {
    /// Settings for the text reader underneath.
    pub raw: RawOptions,
    /// Signals to return, in this order (wide layout only). Empty means every
    /// numeric column that is not the time or a quality column.
    pub columns: Vec<String>,
    /// Time column by name. Otherwise the first column whose cells are
    /// mostly timestamps (or a bare-number column named like a time).
    pub time_column: Option<String>,
    /// A date column and a time-of-day column to join, used together.
    pub date_column: Option<String>,
    pub time_of_day_column: Option<String>,
    /// How ambiguous day/month dates are read.
    pub day_month: DayMonth,
    /// One quality column for every signal. Otherwise a column named
    /// `quality`, `status` or `flag`, or `<signal>_quality`, is used.
    pub quality_column: Option<String>,
    /// What the numbers in a quality column mean.
    pub quality_codes: QualityCodes,
    /// Long layout: the column naming the signal and the column with its
    /// value. Detected from names like `tag`, `name` and `value` when unset.
    pub tag_column: Option<String>,
    pub value_column: Option<String>,
    /// Wide layout: also return named columns that hold no value at all, as
    /// signals of only `NaN`. They are left out otherwise, although a tag that
    /// recorded nothing may be just what a check of the file is after.
    pub keep_empty: bool,
}

/// One signal on the table's time axis.
#[derive(Debug, Clone, PartialEq)]
pub struct Series {
    /// Signal name, without a trailing `[unit]` or `(unit)`.
    pub name: String,
    /// Engineering unit from the header or a unit column; empty if unknown.
    pub unit: String,
    /// One value per entry of [`Table::time`]; `NaN` where the file had no
    /// usable value (empty, `NA`, not a number, or bad quality).
    pub values: Vec<f64>,
}

/// Signals sharing one time axis, as `read_series` returns them.
#[derive(Debug, Clone, PartialEq)]
pub struct Table {
    /// Unix seconds, strictly ascending (see the notes for how sorting and
    /// duplicates were handled). Naive file times are UTC; a time axis of
    /// elapsed seconds starts near 0 instead of near 1.7e9.
    pub time: Vec<f64>,
    pub series: Vec<Series>,
    /// Plain-English remarks about what the reader decided or repaired.
    pub notes: Vec<String>,
}

impl Table {
    /// Number of time points.
    pub fn len(&self) -> usize {
        self.time.len()
    }

    pub fn is_empty(&self) -> bool {
        self.time.is_empty()
    }

    /// Signal names in table order.
    pub fn names(&self) -> Vec<&str> {
        self.series.iter().map(|s| s.name.as_str()).collect()
    }

    /// The signal called `name`, ignoring case and surrounding spaces.
    pub fn column(&self, name: &str) -> Option<&Series> {
        let name = name.trim();
        self.series
            .iter()
            .find(|s| s.name.eq_ignore_ascii_case(name))
    }

    /// Median gap between neighbouring time points, in seconds; `None` with
    /// fewer than two points.
    pub fn median_step(&self) -> Option<f64> {
        let mut gaps: Vec<f64> = self
            .time
            .windows(2)
            .map(|w| w[1] - w[0])
            .filter(|g| *g > 0.0)
            .collect();
        if gaps.is_empty() {
            return None;
        }
        let n = gaps.len();
        let (lower, middle, _) = gaps.select_nth_unstable_by(n / 2, f64::total_cmp);
        Some(if n % 2 == 1 {
            *middle
        } else {
            let left = *lower.iter().max_by(|a, b| a.total_cmp(b))?;
            left + (*middle - left) / 2.0
        })
    }

    /// The same signals on an even grid `step` seconds apart, starting at the
    /// first time. Each grid point holds the last finite value that fell in
    /// `[point, point + step)`; a step with no value is `NaN`. Nothing is
    /// interpolated, so no number appears that the file did not contain.
    pub fn resample(&self, step: f64) -> std::result::Result<Table, TableError> {
        if !(step.is_finite() && step > 0.0) {
            return Err(TableError::new(
                "",
                0,
                0,
                "a positive, finite step in seconds",
                format!("{step}"),
            ));
        }
        let (Some(&t0), Some(&t1)) = (self.time.first(), self.time.last()) else {
            return Ok(self.clone());
        };
        // Count and assign slots with the same tolerance. 0.3 / 0.1
        // rounds just below 3 and otherwise collapses the last two readings.
        let index = |t: f64| ((t - t0) / step + 1e-9).floor();
        let points = index(t1) + 1.0;
        if !(1.0..=MAX_GRID_POINTS).contains(&points) {
            return Err(TableError::new(
                "",
                0,
                0,
                format!("at most {MAX_GRID_POINTS} grid points"),
                format!("{points:e} points for a step of {step} s"),
            ));
        }
        let n = points as usize;
        let slot = |t: f64| (index(t) as usize).min(n - 1);
        let series = self
            .series
            .iter()
            .map(|s| {
                let mut values = vec![f64::NAN; n];
                for (&t, &v) in self.time.iter().zip(&s.values) {
                    if v.is_finite() {
                        values[slot(t)] = v;
                    }
                }
                Series {
                    name: s.name.clone(),
                    unit: s.unit.clone(),
                    values,
                }
            })
            .collect();
        let mut notes = self.notes.clone();
        notes.push(format!(
            "resampled to {step} s steps: last value in each step, gaps left empty"
        ));
        Ok(Table {
            time: (0..n).map(|k| t0 + k as f64 * step).collect(),
            series,
            notes,
        })
    }

    /// The part of the table with `t0 <= time < t1`.
    pub fn slice(&self, t0: f64, t1: f64) -> Table {
        let start = self.time.partition_point(|&t| t < t0);
        let end = if t1 > t0 {
            self.time.partition_point(|&t| t < t1)
        } else {
            start
        };
        let keep = start..end;
        Table {
            time: self.time[keep.clone()].to_vec(),
            series: self
                .series
                .iter()
                .map(|s| Series {
                    name: s.name.clone(),
                    unit: s.unit.clone(),
                    values: s.values[keep.clone()].to_vec(),
                })
                .collect(),
            notes: self.notes.clone(),
        }
    }
}

/// Read a CSV of plant signals into a [`Table`].
///
/// Wide files (one column per signal) and long files (one row per reading,
/// with a tag column and a value column) are told apart from the header
/// names. The time column may hold ISO 8601 text, `dd.mm.yyyy HH:MM:SS`,
/// `dd/mm/yyyy` or `mm/dd/yyyy` (read per column, see [`DayMonth`]),
/// `yyyy/mm/dd`, month names (`05-Mar-24`), 12-hour times with AM/PM, Unix
/// seconds down to nanoseconds, Windows FILETIME, Excel serial days or elapsed
/// seconds, or a Date and a Time column that are joined; see
/// [`parse_timestamp`](crate::table::parse_timestamp). Rows are sorted by time
/// and rows sharing a time keep the last one;
/// both are noted. Cells that are not numbers become `NaN` and are counted in
/// the notes. A quality column turns bad readings into `NaN`; OPC DA quality,
/// OPC UA status codes, flags and words such as `Good (192)` are told apart,
/// see [`QualityCodes`].
///
/// An empty, binary or header-only file, or one with no time column or no
/// numeric column, is a [`TableError`] saying what was expected and found.
/// Never panics on any input.
///
/// ```no_run
/// use plantbench::table::{read_series, SeriesOptions};
/// let table = read_series("export.csv", &SeriesOptions::default())?;
/// for s in &table.series {
///     println!("{}: {} values", s.name, s.values.len());
/// }
/// # Ok::<(), plantbench::table::TableError>(())
/// ```
pub fn read_series(
    path: impl AsRef<Path>,
    opts: &SeriesOptions,
) -> std::result::Result<Table, TableError> {
    let path = path.as_ref();
    read_grid(path, &opts.raw)
        .and_then(|raw| table_from_grid(&path.display().to_string(), &raw, opts))
}

#[cfg(test)]
pub(crate) fn read_series_bytes(bytes: &[u8], opts: &SeriesOptions) -> Result<Table> {
    super::raw::grid_from_bytes("memory", bytes.to_vec(), &opts.raw)
        .and_then(|raw| table_from_grid("memory", &raw, opts))
}

fn table_from_grid(label: &str, raw: &Grid, opts: &SeriesOptions) -> Result<Table> {
    if raw.height() == 0 {
        return Err(TableError::new(
            label,
            1,
            1,
            "at least one data row",
            "only a header line",
        ));
    }
    let ctx = Ctx {
        label,
        raw,
        comma: raw.decimal == Decimal::Comma,
    };
    let mut notes = Notes::new();
    notes.add_all(&raw.notes);
    let table = match find_layout(&ctx, opts)? {
        Layout::Long { tag, value } => build_long(&ctx, opts, tag, value, &mut notes)?,
        Layout::Wide => build_wide(&ctx, opts, &mut notes)?,
    };
    Ok(Table {
        notes: notes.finish(),
        ..table
    })
}

struct Ctx<'a> {
    label: &'a str,
    raw: &'a Grid,
    comma: bool,
}

impl Ctx<'_> {
    fn column(&self, i: usize) -> Vec<&str> {
        (0..self.raw.height())
            .map(|r| self.raw.cell(r, i))
            .collect()
    }

    fn find(&self, name: &str) -> Result<usize> {
        self.raw
            .headers
            .iter()
            .position(|h| h.eq_ignore_ascii_case(name.trim()))
            .ok_or_else(|| {
                TableError::new(
                    self.label,
                    1,
                    0,
                    format!("a column named {name:?}"),
                    format!("the columns {}", self.raw.headers.join(", ")),
                )
            })
    }

    fn find_any(&self, names: &[&str]) -> Option<usize> {
        self.raw
            .headers
            .iter()
            .position(|h| names.contains(&normalise(h).as_str()))
    }

    fn line(&self, row: usize) -> usize {
        self.raw.line(row)
    }
}

fn normalise(name: &str) -> String {
    name.trim().to_lowercase().replace([' ', '-'], "_")
}

enum Layout {
    Wide,
    Long { tag: usize, value: usize },
}

fn find_layout(ctx: &Ctx, opts: &SeriesOptions) -> Result<Layout> {
    match (&opts.tag_column, &opts.value_column) {
        (Some(t), Some(v)) => {
            return Ok(Layout::Long {
                tag: ctx.find(t)?,
                value: ctx.find(v)?,
            })
        }
        (Some(_), None) | (None, Some(_)) => {
            return Err(TableError::new(
                ctx.label,
                0,
                0,
                "tag_column and value_column set together",
                "only one of them",
            ));
        }
        (None, None) => {}
    }
    let tag = ctx.find_any(&[
        "tag",
        "tagname",
        "tag_name",
        "name",
        "signal",
        "variable",
        "point",
        "item",
        "parameter",
    ]);
    let value = ctx.find_any(&["value", "val", "reading", "result", "wert", "messwert"]);
    Ok(match (tag, value) {
        (Some(tag), Some(value)) if tag != value => Layout::Long { tag, value },
        _ => Layout::Wide,
    })
}

// ----- the time axis --------------------------------------------------------

enum TimeSource {
    Single(usize),
    Split { date: usize, clock: usize },
}

impl TimeSource {
    fn columns(&self) -> Vec<usize> {
        match *self {
            Self::Single(i) => vec![i],
            Self::Split { date, clock } => vec![date, clock],
        }
    }
}

fn find_time_source(ctx: &Ctx, opts: &SeriesOptions) -> Result<TimeSource> {
    match (
        &opts.date_column,
        &opts.time_of_day_column,
        &opts.time_column,
    ) {
        (Some(d), Some(c), _) => {
            return Ok(TimeSource::Split {
                date: ctx.find(d)?,
                clock: ctx.find(c)?,
            })
        }
        (_, _, Some(t)) | (Some(t), None, None) => return Ok(TimeSource::Single(ctx.find(t)?)),
        _ => {}
    }
    let date = ctx.find_any(&["date", "datum", "tarih", "day"]);
    let clock = ctx.find_any(&["time", "uhrzeit", "zeit", "saat", "time_of_day"]);
    if let (Some(date), Some(clock)) = (date, clock) {
        // A damaged row must not hide the pair: without the clock, every
        // reading of a day would land on the same time.
        let share = |cells: &[&str], fits: fn(&str) -> bool| {
            let filled = cells.iter().filter(|c| !c.is_empty()).count();
            let hits = cells.iter().filter(|c| !c.is_empty() && fits(c)).count();
            filled > 0 && hits as f64 >= TIME_COLUMN_SHARE * filled as f64
        };
        let dates = ctx.column(date);
        let is_clock = |c: &str| c.contains(':') && parse_time_of_day(c).is_some();
        // Eight digits are a date here, because the column is named as one.
        let is_compact = |c: &str| parse_compact_date(c).is_some();
        if share(&ctx.column(clock), is_clock)
            && (is_calendar_column(&dates) || share(&dates, is_compact))
        {
            return Ok(TimeSource::Split { date, clock });
        }
    }
    let mut calendar: Option<(usize, f64)> = None;
    for i in 0..ctx.raw.headers.len() {
        let share = calendar_share(&ctx.column(i));
        if share >= TIME_COLUMN_SHARE && calendar.is_none_or(|(_, best)| share > best) {
            calendar = Some((i, share));
        }
    }
    let calendar = calendar.map(|(i, _)| i);
    let numeric = || {
        (0..ctx.raw.headers.len()).find(|&i| {
            let name = normalise(&ctx.raw.headers[i]);
            let named_like_time = [
                "time", "date", "zeit", "datum", "epoch", "unix", "elapsed", "stamp",
            ]
            .iter()
            .any(|w| name.contains(w))
                || ["t", "ts", "s", "sec", "seconds"].contains(&name.as_str());
            named_like_time && numeric_share(&ctx.column(i), ctx.comma) >= TIME_COLUMN_SHARE
        })
    };
    calendar
        .or_else(numeric)
        .map(TimeSource::Single)
        .ok_or_else(|| {
            TableError::new(
                ctx.label,
                1,
                0,
                "a time column (timestamps, Unix time, Excel days or elapsed seconds)",
                format!("the columns {}", ctx.raw.headers.join(", ")),
            )
        })
}

/// Share of the cells that hold a value (not empty, `NA`, ...) and parse as numbers.
fn numeric_share(cells: &[&str], comma: bool) -> f64 {
    let (mut numbers, mut others) = (0usize, 0usize);
    for cell in cells {
        if parse_number(cell, comma).is_some() {
            numbers += 1;
        } else if !is_missing_marker(cell) {
            others += 1;
        }
    }
    if numbers == 0 {
        return 0.0;
    }
    numbers as f64 / (numbers + others) as f64
}

/// Whether a cell is a plain number too short to spell a date and a time. It
/// saves trying every date form on every reading of every signal.
fn is_short_number(cell: &str) -> bool {
    let mut marks = 0;
    cell.len() < 12
        && cell.bytes().enumerate().all(|(i, b)| match b {
            b'0'..=b'9' => true,
            b'-' | b'+' => i == 0,
            b'.' | b',' => {
                marks += 1;
                marks == 1
            }
            _ => false,
        })
}

/// Share of the non-empty cells that parse as calendar dates in some order.
fn calendar_share(cells: &[&str]) -> f64 {
    let filled = cells.iter().filter(|c| !c.is_empty()).count();
    if filled == 0 {
        return 0.0;
    }
    let hits = cells
        .iter()
        .filter(|c| !is_short_number(c))
        .filter(|c| parse_calendar(c, true).is_some() || parse_calendar(c, false).is_some())
        .count();
    hits as f64 / filled as f64
}

fn is_calendar_column(cells: &[&str]) -> bool {
    calendar_share(cells) >= TIME_COLUMN_SHARE
}

/// One entry per row: its time in Unix seconds, or `None` if the row has no
/// readable time.
fn row_times(
    ctx: &Ctx,
    source: &TimeSource,
    opts: &SeriesOptions,
    notes: &mut Notes,
) -> Result<Vec<Option<f64>>> {
    let cells: Vec<Cow<str>> = match *source {
        TimeSource::Single(i) => ctx.column(i).into_iter().map(Cow::Borrowed).collect(),
        TimeSource::Split { date, clock } => ctx
            .column(date)
            .iter()
            .zip(ctx.column(clock))
            .map(|(d, c)| {
                if d.is_empty() || c.is_empty() {
                    Cow::Borrowed("")
                } else {
                    Cow::Owned(format!("{d} {c}"))
                }
            })
            .collect(),
    };
    let refs: Vec<&str> = cells.iter().map(AsRef::as_ref).collect();
    let first_col = source.columns()[0] + 1;
    if is_calendar_column(&refs) {
        let day_first = decide_day_first(&refs, opts.day_month, notes);
        return Ok(refs.iter().map(|c| parse_calendar(c, day_first)).collect());
    }
    if matches!(source, TimeSource::Single(_))
        && numeric_share(&refs, ctx.comma) >= TIME_COLUMN_SHARE
    {
        let numbers: Vec<Option<f64>> = refs.iter().map(|c| parse_number(c, ctx.comma)).collect();
        let finite: Vec<f64> = numbers.iter().flatten().copied().collect();
        let kind: NumericTime = classify_numbers(&finite);
        notes.add(format!("the time column holds {}", kind.label()));
        return Ok(numbers.iter().map(|n| n.map(|v| kind.seconds(v))).collect());
    }
    let (row, bad) = refs
        .iter()
        .enumerate()
        .find(|(_, c)| !c.is_empty())
        .map_or((0, ""), |(i, c)| (i, *c));
    Err(TableError::new(
        ctx.label,
        ctx.line(row),
        first_col,
        "timestamps such as 2024-03-05 08:00:00, 05.03.2024 08:00:00 or Unix seconds",
        format!("{bad:?}"),
    ))
}

/// Day-first or month-first for one column of dates; see [`DayMonth`].
fn decide_day_first(cells: &[&str], forced: DayMonth, notes: &mut Notes) -> bool {
    match forced {
        DayMonth::DayFirst => return true,
        DayMonth::MonthFirst => return false,
        DayMonth::Infer => {}
    }
    let count = |want: DateOrder| cells.iter().filter(|c| date_order(c) == want).count();
    let (day, month, ambiguous) = (
        count(DateOrder::DayFirst),
        count(DateOrder::MonthFirst),
        count(DateOrder::Ambiguous),
    );
    if day > 0 && month == 0 {
        return true;
    }
    if month > 0 && day == 0 {
        return false;
    }
    if day > 0 {
        notes.add(
            "the date column mixes day/month and month/day dates; read as the more common order",
        );
        return day >= month;
    }
    if ambiguous == 0 {
        return true;
    }
    let span = |hint: bool| {
        let times: Vec<f64> = cells
            .iter()
            .filter_map(|c| parse_calendar(c, hint))
            .collect();
        let lo = times.iter().copied().fold(f64::INFINITY, f64::min);
        let hi = times.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        hi - lo
    };
    let day_first = span(true) <= span(false);
    notes.add(format!(
        "dates like {:?} could be day/month or month/day; read as {} because it keeps the data closer together (set day_month to override)",
        cells.iter().find(|c| date_order(c) == DateOrder::Ambiguous).copied().unwrap_or(""),
        if day_first { "day/month" } else { "month/day" }
    ));
    day_first
}

/// The time at which a local clock was set back one hour, if the rows show it:
/// time runs forward except for one step (two in a recording that spans two
/// autumns) back to an hour that was already recorded. `times` is in file order.
fn clock_set_back(times: &[f64]) -> Option<f64> {
    const HOUR: f64 = 3600.0;
    let mut forward: Vec<f64> = Vec::new();
    // Index of the first reading after each backward step.
    let mut back: Vec<usize> = Vec::new();
    for (i, w) in times.windows(2).enumerate() {
        if w[1] > w[0] {
            forward.push(w[1] - w[0]);
        } else if w[1] < w[0] {
            back.push(i + 1);
        }
    }
    if back.is_empty() || back.len() > 2 || forward.is_empty() || times[0] < 0.0 {
        return None;
    }
    let mid = forward.len() / 2;
    let step = *forward.select_nth_unstable_by(mid, f64::total_cmp).1;
    let hour_twice = |&i: &usize| {
        let (from, to) = (times[i - 1], times[i]);
        // 02:59 is followed by 02:00: with the usual step the jump is one hour.
        let one_hour = step < HOUR && (from - to + step - HOUR).abs() <= step.max(1.0);
        // Two swapped rows also step back. A repeated hour has a run of
        // readings on both sides of the step.
        let first_pass = times[..i].iter().rev().take_while(|&&t| t >= to);
        let second_pass = times[i..].iter().take_while(|&&t| t <= from);
        one_hour && first_pass.take(2).count() == 2 && second_pass.take(2).count() == 2
    };
    back.iter().all(hour_twice).then(|| times[back[0]])
}

fn note_clock_set_back(times: &[Option<f64>], notes: &mut Notes) {
    let times: Vec<f64> = times
        .iter()
        .flatten()
        .copied()
        .filter(|t| t.is_finite())
        .collect();
    if let Some(from) = clock_set_back(&times) {
        notes.add(format!(
            "the clock goes back one hour at {} (end of daylight saving time?); that hour was recorded twice and only its second pass is kept where times repeat. Export in UTC to keep both",
            format_timestamp(from)
        ));
    }
}

/// Rows with a time, stably sorted by it; of rows sharing a time the last
/// wins. Returns the row indices in order and their times.
fn order_rows(times: &[Option<f64>], notes: &mut Notes) -> (Vec<usize>, Vec<f64>) {
    let mut valid: Vec<(f64, usize)> = times
        .iter()
        .enumerate()
        .filter_map(|(i, t)| t.filter(|t| t.is_finite()).map(|t| (t, i)))
        .collect();
    let dropped = times.len() - valid.len();
    if dropped > 0 {
        notes.add(format!(
            "{dropped} of {} rows skipped: no readable time",
            times.len()
        ));
    }
    let unsorted = valid.windows(2).filter(|w| w[1].0 < w[0].0).count();
    if unsorted > 0 {
        notes.add(format!(
            "{unsorted} rows were out of time order; sorted by time"
        ));
        note_clock_set_back(times, notes);
        valid.sort_by(|a, b| a.0.total_cmp(&b.0));
    }
    let mut rows: Vec<usize> = Vec::with_capacity(valid.len());
    let mut axis: Vec<f64> = Vec::with_capacity(valid.len());
    let mut repeated = 0usize;
    for (t, i) in valid {
        if axis.last() == Some(&t) {
            repeated += 1;
            *rows.last_mut().expect("axis and rows grow together") = i;
        } else {
            axis.push(t);
            rows.push(i);
        }
    }
    if repeated > 0 {
        notes.add(format!(
            "{repeated} rows shared a time with another row; kept the last of each"
        ));
    }
    (rows, axis)
}

// ----- signals ----------------------------------------------------------------

/// A cell read as a signal value.
enum Reading {
    Value(f64),
    Missing,
    NotANumber,
}

fn read_cell(cell: &str, comma: bool) -> Reading {
    if let Some(v) = parse_number(cell, comma) {
        Reading::Value(v)
    } else if is_missing_marker(cell) {
        Reading::Missing
    } else {
        Reading::NotANumber
    }
}

/// Counts what went wrong in one signal so one note can say it.
#[derive(Default)]
struct Tally {
    not_numbers: usize,
    first_bad: Option<(usize, String)>,
    bad_quality: usize,
}

impl Tally {
    fn report(&self, name: &str, notes: &mut Notes) {
        if let Some((line, text)) = &self.first_bad {
            notes.add(format!(
                "{name}: {} cells are not numbers (first at line {line}: {text:?}); left empty",
                self.not_numbers
            ));
        }
        if self.bad_quality > 0 {
            notes.add(format!(
                "{name}: {} values have bad quality; left empty",
                self.bad_quality
            ));
        }
    }
}

/// How one quality column is read.
struct QualityRule {
    /// Never [`QualityCodes::Infer`].
    codes: QualityCodes,
    /// Said once per column when the choice needs an explanation.
    note: Option<String>,
}

impl QualityRule {
    fn for_column(name: &str, cells: &[&str], comma: bool, wanted: QualityCodes) -> Self {
        if wanted != QualityCodes::Infer {
            return Self {
                codes: wanted,
                note: None,
            };
        }
        let numbers: Vec<f64> = cells
            .iter()
            .filter_map(|c| quality_number(c, comma))
            .collect();
        let any = |f: fn(f64) -> bool| numbers.iter().any(|&n| f(n));
        let all = |f: fn(f64) -> bool| !numbers.is_empty() && numbers.iter().all(|&n| f(n));
        let plain = normalise(name);
        // OPC DA quality has 16 bits. Anything wider is an OPC UA StatusCode.
        let wide = any(|n| n.abs() >= 65_536.0);
        let (codes, note) = if wide || STATUS_CODE_NAMES.iter().any(|n| plain.ends_with(n)) {
            let note = wide.then(|| format!("{name}: read as OPC UA status codes, 0 is good"));
            (QualityCodes::OpcUa, note)
        } else if OPC_DA_NAMES.contains(&plain.as_str()) {
            (QualityCodes::OpcDa, None)
        } else if all(|n| n == 0.0) {
            let note = format!(
                "{name}: every reading is marked 0; read as good, as OPC UA and AVEVA Historian write it (set quality_codes if 0 means bad here)"
            );
            (QualityCodes::ZeroIsGood, Some(note))
        } else if all(|n| n == 0.0 || n == 1.0) {
            let zeros = numbers.iter().filter(|&&n| n == 0.0).count();
            let note = (zeros * 2 > numbers.len()).then(|| {
                format!(
                    "{name}: {zeros} of {} readings are marked 0 and read as bad (set quality_codes if 0 means good here, as in AVEVA Historian)",
                    numbers.len()
                )
            });
            (QualityCodes::OneIsGood, note)
        } else if any(|n| n == 100.0) && all(|n| (0.0..=100.0).contains(&n)) {
            // 100 is no defined OPC DA quality, so this is a percentage.
            let note = format!("{name}: read as percent good, only 100 is good");
            (QualityCodes::Percent, Some(note))
        } else {
            (QualityCodes::OpcDa, None)
        };
        Self { codes, note }
    }

    fn is_good(&self, cell: &str, comma: bool) -> bool {
        let Some(q) = quality_number(cell, comma) else {
            return is_good_word(cell);
        };
        match self.codes {
            QualityCodes::OpcUa => {
                // Bad codes appear as negative numbers when a tool prints the
                // 32 bits as signed.
                let q = if q < 0.0 { q + 4_294_967_296.0 } else { q };
                (0.0..1_073_741_824.0).contains(&q)
            }
            QualityCodes::Percent => q >= 100.0,
            QualityCodes::OneIsGood => q >= 1.0,
            QualityCodes::ZeroIsGood => q == 0.0,
            QualityCodes::OpcDa | QualityCodes::Infer => q >= 0.0 && q as u64 & 0xC0 == 0xC0,
        }
    }
}

/// The number of a quality cell: `192`, `0x80310000`, or either followed by its
/// name as in `192 (Good)`.
fn quality_number(cell: &str, comma: bool) -> Option<f64> {
    if let Some(n) = parse_number(cell, comma) {
        return Some(n);
    }
    let cell = cell.trim();
    let first = cell.split([' ', '(', '[', ':']).next()?;
    match first.strip_prefix("0x").or(first.strip_prefix("0X")) {
        Some(hex) => u32::from_str_radix(hex, 16).ok().map(f64::from),
        None => parse_number(first, comma),
    }
}

/// `Good`, `GOOD (192)`, `Good, non-specific`, `GoodClamped`, `ok`, `true`...
fn is_good_word(cell: &str) -> bool {
    let cell = cell.trim();
    let end = cell
        .find(|c: char| !c.is_alphabetic())
        .unwrap_or(cell.len());
    let word = cell[..end].to_lowercase();
    word.starts_with("good") || ["ok", "true", "valid", "g"].contains(&word.as_str())
}

const QUALITY_NAMES: [&str; 6] = ["quality", "quality_code", "status", "flag", "qc", "q"];
/// Names that say which codes the column holds. They win over the plain names:
/// AVEVA Historian exports `Quality` (0 is good) beside `OPCQuality` (192 is).
const OPC_DA_NAMES: [&str; 2] = ["opcquality", "opc_quality"];
const STATUS_CODE_NAMES: [&str; 2] = ["statuscode", "status_code"];
const QUALITY_SUFFIXES: [&str; 7] = [
    "_quality",
    "_q",
    "_status",
    "_flag",
    "_qc",
    "_statuscode",
    "_status_code",
];

/// Split `Temperature [degC]` or `Flow (m3/h)` into name and unit.
fn split_unit(header: &str) -> (String, String) {
    for (open, close) in [('[', ']'), ('(', ')')] {
        if let Some(rest) = header.strip_suffix(close) {
            if let Some(i) = rest.rfind(open) {
                let name = rest[..i].trim();
                if !name.is_empty() {
                    return (name.to_string(), rest[i + 1..].trim().to_string());
                }
            }
        }
    }
    (header.to_string(), String::new())
}

/// Which quality column (if any) belongs to each column.
fn quality_columns(ctx: &Ctx, opts: &SeriesOptions) -> Result<(Option<usize>, Vec<Option<usize>>)> {
    let headers = &ctx.raw.headers;
    let global = match &opts.quality_column {
        Some(name) => Some(ctx.find(name)?),
        None => ctx
            .find_any(&OPC_DA_NAMES)
            .or_else(|| ctx.find_any(&STATUS_CODE_NAMES))
            .or_else(|| ctx.find_any(&QUALITY_NAMES)),
    };
    let mut own: Vec<Option<usize>> = vec![None; headers.len()];
    for (q, h) in headers.iter().enumerate() {
        let n = normalise(h);
        let Some(base) = QUALITY_SUFFIXES.iter().find_map(|s| n.strip_suffix(s)) else {
            continue;
        };
        if let Some(signal) = (0..headers.len()).find(|&i| {
            i != q
                && (normalise(&headers[i]) == base || normalise(&split_unit(&headers[i]).0) == base)
        }) {
            own[signal] = Some(q);
        }
    }
    Ok((global, own))
}

/// A column with a header of its own and no value. A trailing delimiter makes a
/// column too, but the reader had to name that one.
fn is_named_and_empty(ctx: &Ctx, i: usize) -> bool {
    ctx.raw.headers[i] != format!("column {}", i + 1)
        && ctx.column(i).iter().all(|c| is_missing_marker(c))
}

fn build_wide(ctx: &Ctx, opts: &SeriesOptions, notes: &mut Notes) -> Result<Table> {
    let source = find_time_source(ctx, opts)?;
    let times = row_times(ctx, &source, opts, notes)?;
    let (rows, axis) = order_rows(&times, notes);
    if rows.is_empty() {
        return Err(TableError::new(
            ctx.label,
            1,
            0,
            "at least one row with a readable time",
            "none",
        ));
    }
    let (global_quality, own_quality) = quality_columns(ctx, opts)?;
    let quality_cols: Vec<usize> = own_quality
        .iter()
        .flatten()
        .copied()
        .chain(global_quality)
        .collect();
    let mut taken = source.columns();
    let signals: Vec<usize> = if opts.columns.is_empty() {
        taken.extend(&quality_cols);
        (0..ctx.raw.headers.len())
            .filter(|i| {
                !taken.contains(i)
                    && (numeric_share(&ctx.column(*i), ctx.comma) >= SIGNAL_SHARE
                        || (opts.keep_empty && is_named_and_empty(ctx, *i)))
            })
            .collect()
    } else {
        opts.columns
            .iter()
            .map(|n| ctx.find(n))
            .collect::<Result<_>>()?
    };
    if signals.is_empty() {
        return Err(TableError::new(
            ctx.label,
            1,
            0,
            "at least one numeric column besides the time",
            format!("the columns {}", ctx.raw.headers.join(", ")),
        ));
    }
    let mut series = Vec::with_capacity(signals.len());
    let mut noted: Vec<usize> = Vec::new();
    for &col in &signals {
        let (name, unit) = split_unit(&ctx.raw.headers[col]);
        let quality = own_quality[col].or(global_quality).filter(|&q| q != col);
        let rule = quality.map(|q| {
            let header = &ctx.raw.headers[q];
            QualityRule::for_column(header, &ctx.column(q), ctx.comma, opts.quality_codes)
        });
        if let (Some(q), Some(QualityRule { note: Some(n), .. })) = (quality, &rule) {
            // One column can grade every signal: explain it once.
            if !noted.contains(&q) {
                noted.push(q);
                notes.add(n.clone());
            }
        }
        let mut tally = Tally::default();
        let values = rows
            .iter()
            .map(|&row| {
                let good = match (quality, &rule) {
                    (Some(q), Some(rule)) => rule.is_good(ctx.raw.cell(row, q), ctx.comma),
                    _ => true,
                };
                let cell = ctx.raw.cell(row, col);
                match read_cell(cell, ctx.comma) {
                    Reading::Value(_) if !good => {
                        tally.bad_quality += 1;
                        f64::NAN
                    }
                    Reading::Value(v) => v,
                    Reading::Missing => f64::NAN,
                    Reading::NotANumber => {
                        tally.not_numbers += 1;
                        tally
                            .first_bad
                            .get_or_insert_with(|| (ctx.line(row), cell.to_string()));
                        f64::NAN
                    }
                }
            })
            .collect();
        tally.report(&name, notes);
        series.push(Series { name, unit, values });
    }
    Ok(Table {
        time: axis,
        series,
        notes: Vec::new(),
    })
}

fn build_long(
    ctx: &Ctx,
    opts: &SeriesOptions,
    tag: usize,
    value: usize,
    notes: &mut Notes,
) -> Result<Table> {
    let source = find_time_source(ctx, opts)?;
    let times = row_times(ctx, &source, opts, notes)?;
    let unit_col = ctx.find_any(&[
        "unit",
        "units",
        "eu",
        "einheit",
        "engineering_unit",
        "birim",
    ]);
    let (global_quality, _) = quality_columns(ctx, opts)?;
    let rule = global_quality.map(|q| {
        let header = &ctx.raw.headers[q];
        QualityRule::for_column(header, &ctx.column(q), ctx.comma, opts.quality_codes)
    });
    if let Some(QualityRule { note: Some(n), .. }) = &rule {
        notes.add(n.clone());
    }

    let mut axis: Vec<f64> = times
        .iter()
        .flatten()
        .copied()
        .filter(|t| t.is_finite())
        .collect();
    if axis.is_empty() {
        return Err(TableError::new(
            ctx.label,
            1,
            0,
            "at least one row with a readable time",
            "none",
        ));
    }
    let skipped = times.len() - axis.len();
    if skipped > 0 {
        notes.add(format!(
            "{skipped} of {} rows skipped: no readable time",
            times.len()
        ));
    }
    if axis.windows(2).any(|w| w[1] < w[0]) {
        notes.add("rows were out of time order; sorted by time");
        note_clock_set_back(&times, notes);
    }
    axis.sort_by(f64::total_cmp);
    axis.dedup();

    // Keys borrow the CSV cells. The vector preserves first-seen order.
    let mut indices = std::collections::HashMap::new();
    let mut series: Vec<Series> = Vec::new();
    let mut seen: Vec<Vec<bool>> = Vec::new();
    let mut tallies: Vec<Tally> = Vec::new();
    let mut repeated = 0usize;
    for (row, t) in times.iter().enumerate() {
        let Some(t) = t.filter(|t| t.is_finite()) else {
            continue;
        };
        let name = ctx.raw.cell(row, tag);
        if name.is_empty() {
            continue;
        }
        let k = match indices.get(name).copied() {
            Some(k) => k,
            None => {
                series.push(Series {
                    name: name.to_string(),
                    unit: String::new(),
                    values: vec![f64::NAN; axis.len()],
                });
                seen.push(vec![false; axis.len()]);
                tallies.push(Tally::default());
                indices.insert(name, series.len() - 1);
                series.len() - 1
            }
        };
        if let Some(u) = unit_col
            .map(|u| ctx.raw.cell(row, u))
            .filter(|u| !u.is_empty())
        {
            if series[k].unit.is_empty() {
                series[k].unit = u.to_string();
            }
        }
        let i = axis
            .binary_search_by(|a| a.total_cmp(&t))
            .unwrap_or_else(|i| i.min(axis.len() - 1));
        if seen[k][i] {
            repeated += 1;
        }
        seen[k][i] = true;
        let good = match (global_quality, &rule) {
            (Some(q), Some(rule)) => rule.is_good(ctx.raw.cell(row, q), ctx.comma),
            _ => true,
        };
        let cell = ctx.raw.cell(row, value);
        series[k].values[i] = match read_cell(cell, ctx.comma) {
            Reading::Value(_) if !good => {
                tallies[k].bad_quality += 1;
                f64::NAN
            }
            Reading::Value(v) => v,
            Reading::Missing => f64::NAN,
            Reading::NotANumber => {
                tallies[k].not_numbers += 1;
                tallies[k]
                    .first_bad
                    .get_or_insert_with(|| (ctx.line(row), cell.to_string()));
                f64::NAN
            }
        };
    }
    if repeated > 0 {
        notes.add(format!(
            "{repeated} readings repeated a signal at the same time; kept the last of each"
        ));
    }
    for (s, tally) in series.iter().zip(&tallies) {
        tally.report(&s.name, notes);
    }
    if series.is_empty() {
        return Err(TableError::new(
            ctx.label,
            1,
            0,
            "at least one row with a signal name",
            "none",
        ));
    }
    Ok(Table {
        time: axis,
        series,
        notes: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Result<Table> {
        read_series_bytes(text.as_bytes(), &SeriesOptions::default())
    }

    #[test]
    fn fractional_grid_preserves_endpoint_and_slicing_is_half_open() {
        let t = read("time,a\n0,1\n0.1,2\n0.2,3\n0.3,4\n").unwrap();
        let even = t.resample(0.1).unwrap();
        assert_eq!(even.series[0].values, [1., 2., 3., 4.]);
        assert_eq!(t.slice(0.1, 0.3).series[0].values, [2., 3.]);
        assert!(t.slice(0.2, 0.1).is_empty());
        assert!(t.slice(f64::NAN, 1.).is_empty());
        let t = read("time,a\n0,1\n8,2\n9,3\n12,4\n17,5\n").unwrap();
        assert_eq!(t.median_step(), Some(4.));
    }

    #[test]
    fn wide_basic() {
        let t = read(
            "time,TT101 [degC],FT201\n2024-03-05 08:00:00,71.5,10\n2024-03-05 08:01:00,71.9,11\n",
        )
        .unwrap();
        assert_eq!(t.time, vec![1_709_625_600.0, 1_709_625_660.0]);
        assert_eq!(t.series[0].name, "TT101");
        assert_eq!(t.series[0].unit, "degC");
        assert_eq!(t.series[1].values, vec![10.0, 11.0]);
        assert_eq!(t.median_step(), Some(60.0));
        assert!(t.notes.is_empty(), "{:?}", t.notes);
    }

    #[test]
    fn long_matches_wide() {
        let wide = read("time,a,b\n2024-03-05 08:00:00,1,2\n2024-03-05 08:01:00,3,4\n").unwrap();
        let long = read("time,tag,value\n2024-03-05 08:00:00,a,1\n2024-03-05 08:00:00,b,2\n2024-03-05 08:01:00,a,3\n2024-03-05 08:01:00,b,4\n").unwrap();
        assert_eq!(wide, long);
    }

    #[test]
    fn long_with_gaps_and_units() {
        let t = read(
            "time,tag,value,unit\n2024-03-05 08:00:00,a,1,bar\n2024-03-05 08:01:00,b,2,degC\n",
        )
        .unwrap();
        assert_eq!(t.time.len(), 2);
        assert!(t.series[0].values[1].is_nan() && t.series[1].values[0].is_nan());
        assert_eq!(
            (t.series[0].unit.as_str(), t.series[1].unit.as_str()),
            ("bar", "degC")
        );
    }

    #[test]
    fn ambiguous_dates_follow_the_tighter_span() {
        let t =
            read("time,v\n03/04/2024 08:00:00,1\n04/04/2024 08:00:00,2\n05/04/2024 08:00:00,3\n")
                .unwrap();
        assert_eq!(t.time[1] - t.time[0], 86_400.0);
        assert!(
            t.notes.iter().any(|n| n.contains("day/month")),
            "{:?}",
            t.notes
        );
        let t =
            read("time,v\n03/04/2024 08:00:00,1\n03/04/2024 09:00:00,2\n03/04/2024 10:00:00,3\n")
                .unwrap();
        assert_eq!(t.median_step(), Some(3600.0));
        let forced = SeriesOptions {
            day_month: DayMonth::MonthFirst,
            ..Default::default()
        };
        let t = read_series_bytes(b"time,v\n03/04/2024 08:00:00,1\n", &forced).unwrap();
        assert_eq!(
            t.time[0],
            super::super::parse_timestamp("2024-03-04 08:00:00", true).unwrap()
        );
    }

    #[test]
    fn sorting_duplicates_and_bad_cells_are_noted() {
        let t = read("time,v\n2024-03-05 08:02:00,3\n2024-03-05 08:00:00,1\n2024-03-05 08:01:00,2\n2024-03-05 08:01:00,2.5\nbad time,9\n2024-03-05 08:03:00,x\n2024-03-05 08:04:00,NA\n").unwrap();
        assert_eq!(t.series[0].values[..3], [1.0, 2.5, 3.0]);
        assert!(t.series[0].values[3].is_nan() && t.series[0].values[4].is_nan());
        let all = t.notes.join(" | ");
        for part in [
            "out of time order",
            "shared a time",
            "no readable time",
            "not numbers",
        ] {
            assert!(all.contains(part), "{part} missing from {all}");
        }
    }

    #[test]
    fn quality_turns_bad_values_into_gaps() {
        let t = read("time,TT101,TT101_quality\n2024-03-05 08:00:00,71.5,192\n2024-03-05 08:01:00,71.9,0\n2024-03-05 08:02:00,72.4,192\n").unwrap();
        assert_eq!(t.series.len(), 1);
        assert_eq!(t.series[0].values[0], 71.5);
        assert!(t.series[0].values[1].is_nan());
        assert!(t.notes.iter().any(|n| n.contains("bad quality")));
        let flags =
            read("time,v,status\n2024-03-05 08:00:00,1,1\n2024-03-05 08:01:00,2,0\n").unwrap();
        assert!(flags.series[0].values[0] == 1.0 && flags.series[0].values[1].is_nan());
    }

    /// Values of the first signal, with `None` for a gap.
    fn graded(text: &str, codes: QualityCodes) -> (Vec<Option<f64>>, String) {
        let opts = SeriesOptions {
            quality_codes: codes,
            ..Default::default()
        };
        let t = read_series_bytes(text.as_bytes(), &opts).unwrap();
        let values = t.series[0].values.iter();
        let kept = values.map(|v| v.is_finite().then_some(*v)).collect();
        (kept, t.notes.join(" | "))
    }

    /// Three readings 1, 2, 3 with these quality cells.
    fn three(header: &str, q: [&str; 3]) -> String {
        format!(
            "time_s,v,{header}\n0,1,\"{}\"\n1,2,\"{}\"\n2,3,\"{}\"\n",
            q[0], q[1], q[2]
        )
    }

    #[test]
    fn quality_codes_of_each_historian() {
        use QualityCodes::Infer;
        let all = vec![Some(1.0), Some(2.0), Some(3.0)];
        let first = vec![Some(1.0), None, None];
        for (header, cells, want, note) in [
            // OPC UA: 0 is good. Uncertain and bad are not, whatever the size.
            (
                "status",
                ["0", "2147483648", "1073741824"],
                &first,
                "OPC UA",
            ),
            (
                "status",
                ["0", "-2147483648", "-2144010240"],
                &first,
                "OPC UA",
            ),
            (
                "status",
                ["0x00000000", "0x80310000 (BadNoData)", "0x40000000"],
                &first,
                "OPC UA",
            ),
            ("StatusCode", ["0", "9830400", "3145728"], &all, "OPC UA"),
            ("Status Code", ["0", "0", "0"], &all, ""),
            // All 0 is a healthy OPC UA or AVEVA recording, not an all-bad one.
            (
                "quality",
                ["0", "0", "0"],
                &all,
                "every reading is marked 0",
            ),
            ("OPCQuality", ["0", "0", "1"], &vec![None; 3], "bad quality"),
            // OPC DA with a limit bit, uncertain, and a vendor byte.
            ("quality", ["195", "64", "24"], &first, "bad quality"),
            ("quality", ["448", "256", "0"], &first, "bad quality"),
            // GE Proficy percent good.
            ("quality", ["100", "50", "0"], &first, "percent good"),
            (
                "quality",
                ["1", "0", "0"],
                &first,
                "2 of 3 readings are marked 0",
            ),
            // Words, with and without the code behind them.
            (
                "quality",
                ["Good (192)", "Good, Non-Specific", "GOOD_LOCAL_OVERRIDE"],
                &all,
                "",
            ),
            (
                "quality",
                ["GoodClamped", "BadNoData", "UncertainLastUsableValue"],
                &first,
                "bad quality",
            ),
            (
                "quality",
                ["192 (Good)", "0 (Bad)", ""],
                &first,
                "bad quality",
            ),
            (
                "quality",
                ["ok", "not good", "goofy"],
                &first,
                "bad quality",
            ),
        ] {
            let (got, notes) = graded(&three(header, cells), Infer);
            assert_eq!(&got, want, "{header} {cells:?}: {notes}");
            assert!(notes.contains(note), "{header} {cells:?}: {notes}");
        }
    }

    #[test]
    fn quality_codes_can_be_forced() {
        use QualityCodes::*;
        let flags = three("quality", ["0", "1", "0"]);
        for (codes, want) in [
            (OneIsGood, [None, Some(2.0), None]),
            (ZeroIsGood, [Some(1.0), None, Some(3.0)]),
            (OpcDa, [None, None, None]),
            (OpcUa, [Some(1.0), Some(2.0), Some(3.0)]),
            (Percent, [None, None, None]),
        ] {
            assert_eq!(graded(&flags, codes).0, want, "{codes:?}");
        }
    }

    #[test]
    fn a_named_code_column_wins_and_is_explained_once() {
        // The columns AVEVA Historian returns: Quality 0 is good, 1 is bad.
        let t = read("DateTime,TagName,Value,Quality,QualityDetail,OPCQuality\n2024-03-05 08:00:00,a,1,0,192,192\n2024-03-05 08:01:00,a,2,1,24,24\n").unwrap();
        assert_eq!(t.series[0].values[0], 1.0);
        assert!(t.series[0].values[1].is_nan());
        let t = read("time_s,a,b,status\n0,1,2,0\n1,3,4,2147483648\n").unwrap();
        let said = t.notes.iter().filter(|n| n.contains("OPC UA")).count();
        assert_eq!((t.series.len(), said), (2, 1), "{:?}", t.notes);
        let t = read("time_s,a,a_status_code\n0,1,0\n1,3,2147483648\n").unwrap();
        assert_eq!(t.series.len(), 1);
        assert!(t.series[0].values[0] == 1.0 && t.series[0].values[1].is_nan());
    }

    #[test]
    fn empty_columns_are_returned_on_request() {
        let text = b"time,a,b [bar],\n2024-03-05 08:00:00,1,,\n2024-03-05 08:01:00,2,NA,\n";
        let names = |keep_empty| {
            let opts = SeriesOptions {
                keep_empty,
                ..Default::default()
            };
            let t = read_series_bytes(text, &opts).unwrap();
            let names: Vec<String> = t.series.iter().map(|s| s.name.clone()).collect();
            (names, t)
        };
        assert_eq!(names(false).0, ["a"]);
        let (names, t) = names(true);
        assert_eq!(names, ["a", "b"], "the unnamed last column is no signal");
        assert_eq!(t.series[1].unit, "bar");
        assert!(t.series[1].values.iter().all(|v| v.is_nan()));
    }

    #[test]
    fn date_and_time_columns_are_joined() {
        let t = read("Date,Time,v\n05.03.2024,08:00:00,1\n05.03.2024,08:01:00,2\n").unwrap();
        assert_eq!(t.time, vec![1_709_625_600.0, 1_709_625_660.0]);
        assert_eq!(t.series.len(), 1);
    }

    #[test]
    fn numeric_time_axes() {
        let t = read("time_s,v\n0,1\n10,2\n20,3\n").unwrap();
        assert_eq!(t.time, vec![0.0, 10.0, 20.0]);
        assert!(t.notes.iter().any(|n| n.contains("elapsed")));
        let t = read("time;v\n45356,3333333333;1\n45356,3340277778;2\n").unwrap();
        assert!((t.time[0] - 1_709_625_600.0).abs() < 1e-3);
        let t = read("timestamp,v\n1709625600000,1\n1709625610000,2\n").unwrap();
        assert_eq!(t.time[1] - t.time[0], 10.0);
    }

    #[test]
    fn eight_digit_dates_need_a_date_column() {
        let t = read("Date,Time,v\n20240305,08:00:00,1\n20240305,08:01:00,2\n").unwrap();
        assert_eq!(t.time, vec![1_709_625_600.0, 1_709_625_660.0]);
        // Damaged cells in either column cost their own rows and no others.
        for damaged in [
            "NA,08:01:00",
            "20240305,NA",
            "20249999,08:01:00",
            ",08:01:00",
        ] {
            let text = format!(
                "Date,Time,v\n20240305,08:00:00,1\n{damaged},9\n20240305,08:02:00,3\n20240305,08:03:00,4\n"
            );
            for text in [text.clone(), text.replace("20240305", "05.03.2024")] {
                let t = read(&text).unwrap();
                assert_eq!(
                    t.series[0].values,
                    [1.0, 3.0, 4.0],
                    "{damaged}: {:?}",
                    t.notes
                );
                assert_eq!(t.time[2] - t.time[0], 180.0, "{damaged}");
            }
        }
        // The same digits in a counter do not turn it into the time axis.
        let t = read("time_s,total\n0,20240305\n10,20240306\n").unwrap();
        assert_eq!(t.time, vec![0.0, 10.0]);
        assert_eq!(t.series[0].values, vec![20_240_305.0, 20_240_306.0]);
    }

    #[test]
    fn a_repeated_autumn_hour_is_explained() {
        let quarter = |h: u32, m: u32| format!("2024-10-27 {h:02}:{m:02}:00");
        let mut wide = String::from("time,v\n");
        let mut long = String::from("time,tag,value\n");
        let hours = [(1, 0), (2, 100), (2, 200), (3, 300)];
        for (h, base) in hours {
            for q in 0..4 {
                wide += &format!("{},{}\n", quarter(h, q * 15), base + q);
                for tag in ["a", "b"] {
                    long += &format!("{},{tag},{}\n", quarter(h, q * 15), base + q);
                }
            }
        }
        for text in [wide, long] {
            let t = read(&text).unwrap();
            assert_eq!(t.len(), 12);
            assert_eq!(t.series[0].values[4], 200.0, "second pass kept");
            let note = t.notes.iter().find(|n| n.contains("daylight saving"));
            assert!(
                note.unwrap().contains("2024-10-27 02:00:00"),
                "{:?}",
                t.notes
            );
        }
        // Rows that are merely shuffled, or go back by another amount, are not.
        for text in [
            "time,v\n2024-10-27 02:00:00,1\n2024-10-27 04:00:00,2\n2024-10-27 01:00:00,3\n",
            "time,v\n0,1\n60,2\n30,3\n90,4\n",
            "time,v\n0,1\n1800,2\n5400,3\n3600,4\n7200,5\n9000,6\n",
        ] {
            let t = read(text).unwrap();
            assert!(
                !t.notes.iter().any(|n| n.contains("daylight")),
                "{:?}",
                t.notes
            );
        }
    }

    #[test]
    fn helpers_resample_slice_and_column() {
        let t =
            read("time,a\n2024-03-05 08:00:00,1\n2024-03-05 08:00:10,2\n2024-03-05 08:00:50,3\n")
                .unwrap();
        let r = t.resample(20.0).unwrap();
        assert_eq!(r.time.len(), 3);
        assert_eq!(r.series[0].values[0], 2.0);
        assert!(r.series[0].values[1].is_nan());
        assert_eq!(r.series[0].values[2], 3.0);
        assert!(
            t.resample(0.0).is_err() && t.resample(f64::NAN).is_err() && t.resample(1e-9).is_err()
        );
        let s = t.slice(t.time[0] + 5.0, t.time[2]);
        assert_eq!((s.time.len(), s.series[0].values.clone()), (1, vec![2.0]));
        assert!(t.column(" A ").is_some() && t.column("zz").is_none());
        assert_eq!(
            Table {
                time: vec![],
                series: vec![],
                notes: vec![]
            }
            .median_step(),
            None
        );
    }

    /// Damage real files a few bytes at a time. Whatever is left must be read
    /// into consistent tables or refused; the reader may never panic.
    #[test]
    fn damaged_files_never_panic_or_break_the_table() {
        let files: [&[u8]; 8] = [
            include_bytes!("../../tests/data/quality.csv"),
            include_bytes!("../../tests/data/long_two_tags.csv"),
            include_bytes!("../../tests/data/junk_above_header.csv"),
            include_bytes!("../../tests/data/enc_utf16le.csv"),
            include_bytes!("../../tests/data/enc_cp1252.csv"),
            include_bytes!("../../tests/data/delim_semicolon.csv"),
            include_bytes!("../../tests/data/date_time_split.csv"),
            b"sep=;\r\ntime;\"a \"\"x\"\"\";b\r\n0;1,5;\"q\r\nr\"\r\n1;2,5;  \" z \" \r\n",
        ];
        let bits: [&[u8]; 12] = [
            b"\"",
            b"\"\"",
            b",",
            b";",
            b"\n",
            b"\r\n",
            b"\r",
            b"\xc2\xa0",
            b"\xff",
            b"\0",
            b"1e5",
            b"\xc3\xa9",
        ];
        // xorshift: the same damage on every run.
        let mut state = 0x9E37_79B9_7F4A_7C15u64;
        let mut below = |n: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % n as u64) as usize
        };
        for round in 0..20_000 {
            let mut bytes = files[round % files.len()].to_vec();
            for _ in 0..1 + below(6) {
                let at = below(bytes.len() + 1);
                match below(3) {
                    0 => drop(bytes.drain(at..(at + below(12)).min(bytes.len()))),
                    1 if at < bytes.len() => bytes[at] = below(256) as u8,
                    _ => drop(bytes.splice(at..at, bits[below(bits.len())].iter().copied())),
                }
            }
            let opts = SeriesOptions::default();
            let Ok(t) = read_series_bytes(&bytes, &opts) else {
                continue;
            };
            let ascending = t.time.windows(2).all(|w| w[0] < w[1]);
            let aligned = t.series.iter().all(|s| s.values.len() == t.time.len());
            assert!(ascending && aligned && !t.is_empty(), "round {round}");
        }
    }

    #[test]
    fn short_numbers_are_never_dates() {
        for text in [
            "0",
            "-12.5",
            "+3",
            "12,5",
            "1234567.891",
            "12345678901",
            ".",
            "20240305",
        ] {
            assert!(is_short_number(text), "{text}");
            assert_eq!(parse_calendar(text, true), None, "{text}");
            assert_eq!(parse_calendar(text, false), None, "{text}");
        }
        for text in [
            "05.03.24",
            "2024-3-5",
            "1-2",
            "5/3/24",
            "202403050800",
            "1e5",
            "é",
        ] {
            assert!(!is_short_number(text), "{text}");
        }
    }

    #[test]
    fn unusable_inputs_are_errors_not_panics() {
        for text in [
            "",
            "\n",
            "time,v\n",
            "a,b\nx,y\n",
            "time,v\nnever,1\n",
            "only one column\n1\n2\n",
            "\"unclosed,quote\n1,2\n",
        ] {
            assert!(read(text).is_err(), "{text:?}");
        }
        let one = read("time,v\n2024-03-05 08:00:00,1\n").unwrap();
        assert_eq!((one.time.len(), one.median_step()), (1, None));
        let named = SeriesOptions {
            time_column: Some("nope".into()),
            ..Default::default()
        };
        let e = read_series_bytes(b"time,v\n2024-03-05 08:00:00,1\n", &named).unwrap_err();
        assert!(
            e.to_string().contains("nope") && e.to_string().contains("time, v"),
            "{e}"
        );
    }
}
