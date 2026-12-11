# Building a report

The report module produces one self-contained HTML file with inline SVG, no JavaScript, and all strings escaped. Times on a time axis are seconds since the Unix epoch (naive local time). Non-finite values are drawn as gaps and counted in a note under the chart.

## Reading and sharing a report

Open **Report index** to jump to a section. Each finding has its own link
(`#finding-1`, `#finding-2`, …) in severity order. **Hide charts in findings**
keeps the evidence text visible. Printing restores the charts.

- **Inspect values** under a line or scatter plot shows each series’ extrema,
  the first coordinates where they occur and counts of valid and missing pairs.
  It uses the data passed to the chart before display reduction. An application
  may already have selected a window or reduced its source data. Non-finite
  and unpaired coordinates count as missing. Times round to milliseconds.
- **Save summary** downloads a plain-text handover with the input details,
  verdict, a blank checklist and ranked findings. Check which filenames and
  signal names it contains before sharing it.
- **Save table as CSV** exports a nonempty section table as displayed, including
  its rounding and any row limit. It uses UTF-8 with a BOM, quotes text, and
  prefixes formula-like text with an apostrophe. For raw precision or the
  entire input, use the tool’s own export.
- Downloads are embedded in the file. A link is omitted if its unencoded
  payload exceeds 256 KiB. The full report remains readable offline.

Add a task with `.check("Compare FT-204 with the transmitter log.")`. Marks
are local to the open page. Leave **Review checklist** expanded when printing
to keep the checked state on paper. When migrating a `Report` struct literal
from 0.1, initialise `checks` with `Vec::new()` or use `Report::new`.

## Checking output paths

Pass the complete set of destinations to `plantbench::output::check_paths`
before creating the first file. Create destination directories first. This
example assumes the input already exists.

```rust
use plantbench::output::check_paths;
use std::path::Path;

fn check_destinations() -> Result<(), String> {
    check_paths(
        &[Path::new("shift.csv")],
        &[Path::new("shift.html"), Path::new("events.csv")],
    )
}
```

The check rejects input aliases, conflicting outputs, directories and symbolic
links at an output path. It does not reserve a file. Use `File::create_new`
when replacing an existing file is unacceptable. For deterministic fixtures,
`plantbench::output::write_sample` reuses an identical regular file and
refuses to overwrite an edited one.

## Minimal report

```rust
use plantbench::report::{Chart, Finding, LineChart, LineSeries, Report, Severity};
use std::path::Path;

fn main() -> std::io::Result<()> {
    let path = Path::new("report.html");
    Report::new("flow-check", "0.1.0")
        .title("FT-204 flow report")
        .meta("Tag", "FT-204")
        .meta("Unit", "L/s")
        .verdict(Severity::Warning, "Flow fell during the sample.")
        .finding(Finding {
            severity: Severity::Warning,
            title: "FT-204 flow fell".into(),
            facts: vec![("Flow".into(), "12 to 8 L/s".into())],
            meaning: "Less liquid passed the flow meter.".into(),
            charts: vec![Chart::Line(LineChart {
                title: "FT-204 flow".into(), y_label: "L/s".into(),
                series: vec![LineSeries { name: "Flow".into(), x: vec![1_700_000_000.0, 1_700_000_060.0], y: vec![12.0, 8.0], ..Default::default() }],
                ..Default::default()
            })],
        })
        .write(path)
}
```

## Severity

The levels are `Critical`, `Warning`, `Note`, and `Normal`. Use `Normal` for ordinary data; colour appears only for the other three.

## Charts

The following snippets use `use plantbench::report::*;`. Wrap a chart in `Chart` and add it to a finding or `Block::Chart` to include it in a report.

### Line

```rust
let chart = Chart::Line(LineChart {
    title: "FT-204 flow".into(), y_label: "L/s".into(),
    x_axis: XAxis::Number("Minutes".into()),
    series: vec![LineSeries { name: "Flow".into(), x: vec![0.0, 1.0], y: vec![12.0, 8.0], step: true, ..Default::default() }],
    bands: vec![Band { name: "Range".into(), x: vec![0.0, 1.0], lo: vec![9.0, 9.0], hi: vec![13.0, 13.0], ..Default::default() }],
    markers: vec![Marker { x: 1.0, label: "Check".into(), severity: Severity::Note, ..Default::default() }],
    spans: vec![Span { x0: 0.5, x1: 1.0, label: "Review".into(), severity: Severity::Warning, ..Default::default() }],
    levels: vec![(9.0, "Low limit".into())],
    ..Default::default()
});
```

Use a line chart to show readings or held setpoints over time or another numeric axis.

### Bars

```rust
let chart = Chart::Bars(BarChart {
    title: "Flow by tag".into(),
    value_label: "L/s".into(),
    bars: vec![
        Bar { label: "FT-204".into(), value: 8.0, ..Default::default() },
        Bar { label: "FT-205".into(), value: 12.0, ..Default::default() },
    ],
    ..Default::default()
});
```

Use bars to compare values across tags.

### Histogram

```rust
let chart = Chart::Histogram(Histogram {
    title: "FT-204 flow distribution".into(),
    x_label: "L/s".into(),
    edges: vec![0.0, 5.0, 10.0, 15.0],
    counts: vec![1.0, 4.0, 8.0],
    marks: vec![(9.0, "Low limit".into())],
    ..Default::default()
});
```

Use a histogram to show how readings are distributed; provide one more edge than count.

### Scatter

```rust
let chart = Chart::Scatter(ScatterChart {
    title: "Flow and pressure".into(), x_label: "Pressure".into(), y_label: "L/s".into(),
    x_axis: XAxis::Number("Pressure".into()),
    groups: vec![ScatterGroup { name: "Samples".into(), x: vec![1.0, 2.0], y: vec![8.0, 12.0], ..Default::default() }],
    lines: vec![(4.0, 4.0, "Reference".into())],
    ..Default::default()
});
```

Use a scatter chart to compare paired measurements against a reference line.

### Heatmap

```rust
let chart = Chart::Heatmap(Heatmap {
    title: "Flow by tag and period".into(), value_label: "L/s".into(),
    row_labels: vec!["FT-204".into(), "FT-205".into()],
    col_labels: vec!["Morning".into(), "Evening".into()],
    values: vec![vec![8.0, 12.0], vec![10.0, 11.0]],
    show_values: true,
    ..Default::default()
});
```

Use a heatmap to compare values across a grid of tags and periods.

### Timeline

```rust
let chart = Chart::Timeline(StateTimeline {
    title: "Pump state".into(),
    x_axis: XAxis::Number("Minutes".into()),
    rows: vec![TimelineRow { label: "Pump".into(), spans: vec![
        StateSpan { x0: 0.0, x1: 5.0, state: "Running".into(), ..Default::default() },
        StateSpan { x0: 5.0, x1: 8.0, state: "Stopped".into(), ..Default::default() },
    ], ..Default::default() }],
    ..Default::default()
});
```

Use a timeline to show when equipment states occur on a shared axis.

## Sections, tables and other blocks

Add a section for material that is not a ranked finding. Add glossary terms for readers who need definitions.

```rust
let section = Section {
    title: "Flow measurements".into(),
    blocks: vec![
        Block::Text("FT-204 measures flow.".into()),
        Block::Meaning("A lower reading means less flow.".into()),
        Block::Facts(vec![("Unit".into(), "L/s".into())]),
        Block::Table(Table {
            headers: vec!["Tag".into(), "Flow (L/s)".into(), "Status".into()],
            rows: vec![vec![Cell::Text("FT-204".into()), Cell::Num(8.0, 1), Cell::Mark(Severity::Warning, "Low".into())]],
            ..Default::default()
        }),
        Block::Code("flow-check input.csv".into()),
    ],
    ..Default::default()
};
let report = Report::new("flow-check", "0.1.0")
    .section(section)
    .glossary("Flow", "Volume passing the meter per unit time.");
```

## Launcher helpers

- `pub fn about(tool: &str, version: &str, summary: &str) -> String` — build the guided-mode and version header.
- `pub fn resolve_input<I, S>(args: I, intro: &str) -> LaunchMode where I: IntoIterator<Item = S>, S: Into<std::ffi::OsString>` — resolve arguments or prompt for a file or demo.
- `pub fn guided_path() -> io::Result<Option<PathBuf>>` — prompt for an existing file path, or return `None` on exit.
- `pub fn should_open_browser(no_open: bool) -> bool` — decide whether to open a report automatically.
- `pub fn open_in_browser(target: &Path) -> io::Result<()>` — start the default application for the report.
- `pub fn pause_before_exit()` — keep a double-clicked Windows console open until Enter when appropriate.
- `pub fn pause_if_own_console()` — pause only when the process owns its Windows console.
- `pub fn sha256_reader<R: Read>(mut reader: R) -> io::Result<[u8; 32]>` — hash a reader in fixed-size blocks.
- `pub fn sha256_file(path: &Path) -> io::Result<[u8; 32]>` — hash a file and return digest bytes.
- `pub fn sha256_hex(path: impl AsRef<Path>) -> io::Result<String>` — return a file's SHA-256 digest as lowercase hexadecimal.
- `pub fn sha256_file_hex(path: &Path) -> io::Result<String>` — return a file's SHA-256 digest as lowercase hexadecimal.
- `pub fn new() -> Self` (`Sha256::new`) — start an empty streaming hash.
- `pub fn update(&mut self, mut data: &[u8])` (`Sha256::update`) — add bytes to a streaming hash.
- `pub fn finish(mut self) -> [u8; 32]` (`Sha256::finish`) — finish a streaming hash and return digest bytes.
- `pub fn finish_hex(self) -> String` (`Sha256::finish_hex`) — finish a streaming hash and return lowercase hexadecimal.
- `pub fn digest(data: &[u8]) -> [u8; 32]` (`Sha256::digest`) — hash an in-memory byte slice.

## Navigating a long report

The index links to each section by position, so headings can contain punctuation or repeat. When a finding has a chart, **Hide charts in findings** switches to a text view for review. Printing includes those charts even when they are hidden on screen. On narrow screens every value is paired with its column heading.

Call `plantbench::output::check_paths(&[input], &[html, csv])?` before writing a set of results. It rejects input/output aliases, duplicate destinations and non-regular targets. Use `create_new` for outputs that must never replace earlier results.
