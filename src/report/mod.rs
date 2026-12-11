//! Self-contained HTML reports with inline SVG charts.
//!
//! This file is the public contract. Tools build a [`Report`] from plain data;
//! nothing here takes raw HTML, and every string is escaped when rendered.
//! Times on a time axis are seconds since the Unix epoch (naive local time).
//! Non-finite values are drawn as gaps and counted in a note under the chart.

mod axis;
mod charts;
mod downloads;
mod inspection;
mod line;
mod page;
pub mod theme;

use std::path::Path;

/// How much attention something needs. `Normal` carries no colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum Severity {
    Critical,
    Warning,
    Note,
    #[default]
    Normal,
}

/// A whole report. Build it, then [`Report::write`] it.
#[derive(Clone, Debug, Default)]
pub struct Report {
    pub tool: String,
    pub version: String,
    pub title: String,
    /// Title-block cells in order, e.g. ("Input", "line3.csv"), ("Period", ...).
    pub meta: Vec<(String, String)>,
    pub verdict: Option<(Severity, String)>,
    pub findings: Vec<Finding>,
    pub sections: Vec<Section>,
    /// Domain checks for a reviewer. Marks live in the open document only.
    pub checks: Vec<String>,
    /// Terms explained for a reader new to the subject.
    pub glossary: Vec<(String, String)>,
}

impl Report {
    pub fn new(tool: &str, version: &str) -> Self {
        Report {
            tool: tool.into(),
            version: version.into(),
            ..Default::default()
        }
    }
    pub fn title(mut self, text: &str) -> Self {
        self.title = text.into();
        self
    }
    pub fn meta(mut self, key: &str, value: &str) -> Self {
        self.meta.push((key.into(), value.into()));
        self
    }
    pub fn verdict(mut self, severity: Severity, text: &str) -> Self {
        self.verdict = Some((severity, text.into()));
        self
    }
    pub fn finding(mut self, finding: Finding) -> Self {
        self.findings.push(finding);
        self
    }
    pub fn section(mut self, section: Section) -> Self {
        self.sections.push(section);
        self
    }
    pub fn check(mut self, task: &str) -> Self {
        self.checks.push(task.into());
        self
    }
    pub fn glossary(mut self, term: &str, meaning: &str) -> Self {
        self.glossary.push((term.into(), meaning.into()));
        self
    }
    /// The complete HTML document. Deterministic: same report, same bytes.
    pub fn render(&self) -> String {
        page::render(self)
    }
    pub fn write(&self, path: &Path) -> std::io::Result<()> {
        std::fs::write(path, self.render())
    }
}

/// One ranked result with its evidence. Findings are shown most severe first,
/// keeping the caller's order within a severity.
#[derive(Clone, Debug, Default)]
pub struct Finding {
    pub severity: Severity,
    /// What was found, one line: "FT-204 started falling 9 min before the trip".
    pub title: String,
    /// Key numbers as label/value pairs, e.g. ("Lead time", "9 min 05 s").
    pub facts: Vec<(String, String)>,
    /// "What this means", in plain words for a reader new to the method.
    pub meaning: String,
    pub charts: Vec<Chart>,
}

#[derive(Clone, Debug, Default)]
pub struct Section {
    pub title: String,
    pub blocks: Vec<Block>,
}

#[derive(Clone, Debug)]
pub enum Block {
    Text(String),
    /// A "What this means" explanation.
    Meaning(String),
    Facts(Vec<(String, String)>),
    Chart(Chart),
    Table(Table),
    /// Short code or a command, shown in a monospace box.
    Code(String),
}

#[derive(Clone, Debug, Default)]
pub struct Table {
    pub headers: Vec<String>,
    pub rows: Vec<Vec<Cell>>,
}

#[derive(Clone, Debug)]
pub enum Cell {
    Text(String),
    /// A number and how many decimals to show; right-aligned, tabular figures.
    Num(f64, u8),
    /// A severity mark followed by text.
    Mark(Severity, String),
}

#[derive(Clone, Debug)]
pub enum Chart {
    Line(LineChart),
    Bars(BarChart),
    Histogram(Histogram),
    Scatter(ScatterChart),
    Heatmap(Heatmap),
    Timeline(StateTimeline),
}

/// What the horizontal axis measures.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum XAxis {
    /// Seconds since the Unix epoch, labelled as dates and times.
    #[default]
    Time,
    /// A plain number with this axis label (may be empty).
    Number(String),
}

#[derive(Clone, Debug, Default)]
pub struct LineChart {
    pub title: String,
    pub y_label: String,
    pub x_axis: XAxis,
    pub series: Vec<LineSeries>,
    pub bands: Vec<Band>,
    /// Vertical lines at an x position, with a label.
    pub markers: Vec<Marker>,
    /// Shaded x ranges.
    pub spans: Vec<Span>,
    /// Horizontal reference lines (y value, label).
    pub levels: Vec<(f64, String)>,
}

#[derive(Clone, Debug, Default)]
pub struct LineSeries {
    pub name: String,
    pub x: Vec<f64>,
    pub y: Vec<f64>,
    /// Hold each value until the next sample (states, setpoints).
    pub step: bool,
    /// `Normal` draws in neutral ink; anything else in that severity's colour.
    pub emphasis: Severity,
}

/// A shaded region between `lo` and `hi`, e.g. a normal range.
#[derive(Clone, Debug, Default)]
pub struct Band {
    pub name: String,
    pub x: Vec<f64>,
    pub lo: Vec<f64>,
    pub hi: Vec<f64>,
}

#[derive(Clone, Debug, Default)]
pub struct Marker {
    pub x: f64,
    pub label: String,
    pub severity: Severity,
}

#[derive(Clone, Debug, Default)]
pub struct Span {
    pub x0: f64,
    pub x1: f64,
    pub label: String,
    pub severity: Severity,
}

/// Horizontal ranked bars, drawn from a zero baseline (negative values go left).
#[derive(Clone, Debug, Default)]
pub struct BarChart {
    pub title: String,
    pub value_label: String,
    pub bars: Vec<Bar>,
}

#[derive(Clone, Debug, Default)]
pub struct Bar {
    pub label: String,
    pub value: f64,
    pub emphasis: Severity,
}

/// Bin edges have one more element than counts.
#[derive(Clone, Debug, Default)]
pub struct Histogram {
    pub title: String,
    pub x_label: String,
    pub edges: Vec<f64>,
    pub counts: Vec<f64>,
    /// Vertical reference lines (x value, label).
    pub marks: Vec<(f64, String)>,
}

#[derive(Clone, Debug, Default)]
pub struct ScatterChart {
    pub title: String,
    pub x_label: String,
    pub y_label: String,
    /// `Time` labels x as dates and times.
    pub x_axis: XAxis,
    pub groups: Vec<ScatterGroup>,
    /// Straight reference lines as (slope, intercept, label).
    pub lines: Vec<(f64, f64, String)>,
    /// Horizontal reference lines (y value, label).
    pub levels: Vec<(f64, String)>,
}

#[derive(Clone, Debug, Default)]
pub struct ScatterGroup {
    pub name: String,
    pub x: Vec<f64>,
    pub y: Vec<f64>,
    pub emphasis: Severity,
}

/// `values[row][col]`; sequential scale from `lo` to `hi` (None = data range).
#[derive(Clone, Debug, Default)]
pub struct Heatmap {
    pub title: String,
    pub row_labels: Vec<String>,
    pub col_labels: Vec<String>,
    pub values: Vec<Vec<f64>>,
    pub lo: Option<f64>,
    pub hi: Option<f64>,
    pub value_label: String,
    /// Print each value inside its cell when the grid is small enough.
    pub show_values: bool,
}

/// Rows of coloured spans on a shared axis (machine states, episodes, onsets).
#[derive(Clone, Debug, Default)]
pub struct StateTimeline {
    pub title: String,
    pub x_axis: XAxis,
    pub rows: Vec<TimelineRow>,
    /// Vertical lines across all rows.
    pub markers: Vec<Marker>,
}

#[derive(Clone, Debug, Default)]
pub struct TimelineRow {
    pub label: String,
    pub spans: Vec<StateSpan>,
}

#[derive(Clone, Debug, Default)]
pub struct StateSpan {
    pub x0: f64,
    pub x1: f64,
    /// State name; the legend lists each distinct state once.
    pub state: String,
    /// `Normal` picks a neutral tone per state; otherwise the severity colour.
    pub emphasis: Severity,
}
