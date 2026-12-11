use chrono::{TimeZone, Utc};
use plantbench::report::*;
use std::path::PathBuf;

fn main() -> std::io::Result<()> {
    let path: PathBuf = std::env::args_os().nth(1).map_or_else(
        || PathBuf::from("target-gallery/gallery.html"),
        PathBuf::from,
    );

    // Plant window: Tuesday 2026-12-01 00:00 to 2026-12-02 00:00 UTC.
    let dec1 = Utc
        .with_ymd_and_hms(2026, 12, 1, 0, 0, 0)
        .single()
        .expect("valid date");
    let dec2 = Utc
        .with_ymd_and_hms(2026, 12, 2, 0, 0, 0)
        .single()
        .expect("valid date");
    let t0 = dec1.timestamp() as f64;
    let t1 = dec2.timestamp() as f64;

    // ---------- Million-point line series: tank level ----------
    const N: usize = 1_000_000;
    let mut xs = Vec::with_capacity(N);
    let mut ys = Vec::with_capacity(N);
    let mut spx = Vec::with_capacity(N);
    let mut spy = Vec::with_capacity(N);
    let trip_start = t0 + 6.0 * 3600.0; // 06:00 trip
    let trip_end = trip_start + 600.0; // transmitter offline for ten minutes
    for i in 0..N {
        let t = t0 + (i as f64 / (N - 1) as f64) * (t1 - t0);
        let phase = 2.0 * std::f64::consts::PI * (t - t0) / 14_400.0; // 4 h cycle
        let mut level = 1.50 + 0.35 * phase.sin();
        if t >= trip_start && t <= trip_end {
            level = f64::NAN; // gap while the transmitter was offline
        }
        let setpoint = if t < trip_start { 1.50 } else { 1.55 };
        xs.push(t);
        ys.push(level);
        spx.push(t);
        spy.push(setpoint);
    }

    let line = Chart::Line(LineChart {
        title: "Tank level: LT-202".into(),
        y_label: "Level (m)".into(),
        x_axis: XAxis::Time,
        series: vec![
            LineSeries {
                name: "Tank level".into(),
                x: xs,
                y: ys,
                step: false,
                emphasis: Severity::Normal,
            },
            LineSeries {
                name: "Setpoint".into(),
                x: spx,
                y: spy,
                step: true,
                emphasis: Severity::Note,
            },
        ],
        bands: vec![Band {
            name: "Normal band".into(),
            x: vec![t0, t1],
            lo: vec![1.30, 1.30],
            hi: vec![1.70, 1.70],
        }],
        markers: vec![Marker {
            x: trip_start,
            label: "FT-204 trip".into(),
            severity: Severity::Critical,
        }],
        spans: vec![Span {
            x0: t0 + 10.0 * 3600.0,
            x1: t0 + 14.0 * 3600.0,
            label: "Maintenance window".into(),
            severity: Severity::Warning,
        }],
        levels: vec![(1.90, "High alarm".into())],
    });

    // Edge case: empty series (no samples).
    let empty_line = Chart::Line(LineChart {
        title: "No samples: LT-202".into(),
        y_label: "Level (m)".into(),
        x_axis: XAxis::Time,
        ..Default::default()
    });

    let bars = Chart::Bars(BarChart {
        title: "Peak energy by area".into(),
        value_label: "kWh".into(),
        bars: vec![
            Bar {
                label: "Area A: forward osmosis & ultrafiltration (ısı geri kazanım ünitesi 高温)"
                    .into(),
                value: 1240.5,
                emphasis: Severity::Warning,
            },
            Bar {
                label: "Area B: clarifier".into(),
                value: -310.0,
                emphasis: Severity::Normal,
            },
            Bar {
                label: "Area C: disinfection".into(),
                value: 980.0,
                emphasis: Severity::Normal,
            },
            Bar {
                label: "Area D: sludge".into(),
                value: 45.0,
                emphasis: Severity::Note,
            },
        ],
    });

    let histogram = Chart::Histogram(Histogram {
        title: "Flow distribution: FT-204".into(),
        x_label: "Flow (L/s)".into(),
        edges: vec![0.0, 10.0, 20.0, 30.0, 40.0, 50.0],
        counts: vec![5.0, 23.0, 41.0, 18.0, 7.0],
        marks: vec![(23.4, "Mean".into())],
    });

    let scatter = Chart::Scatter(ScatterChart {
        title: "Pressure vs flow: PT-101 vs FT-204".into(),
        x_label: "Flow (L/s)".into(),
        y_label: "Pressure (bar)".into(),
        x_axis: XAxis::Number("Flow".into()),
        groups: vec![
            ScatterGroup {
                name: "Pump on".into(),
                x: vec![1.0, 2.0, 3.0, 4.0, 5.0],
                y: vec![2.1, 3.0, 4.2, 5.1, 6.0],
                emphasis: Severity::Normal,
            },
            ScatterGroup {
                name: "Pump off".into(),
                x: vec![0.5, 1.5, 2.5],
                y: vec![1.0, 1.5, 1.8],
                emphasis: Severity::Note,
            },
        ],
        lines: vec![(1.1, 0.9, "Trend".into())],
        levels: vec![(6.5, "Max rating".into())],
    });

    let heatmap = Chart::Heatmap(Heatmap {
        title: "Daily energy by area (kWh)".into(),
        row_labels: vec!["Area A".into(), "Area B".into(), "Area C".into()],
        col_labels: vec!["Peak".into(), "Off-peak".into()],
        values: vec![vec![1240.5, 430.0], vec![-310.0, 120.0], vec![980.0, 310.0]],
        lo: None,
        hi: None,
        value_label: "kWh".into(),
        show_values: true,
    });

    let timeline = Chart::Timeline(StateTimeline {
        title: "Pump 1 states".into(),
        x_axis: XAxis::Time,
        rows: vec![TimelineRow {
            label: "Pump 1".into(),
            spans: vec![
                StateSpan {
                    x0: t0,
                    x1: trip_start,
                    state: "Running".into(),
                    emphasis: Severity::Normal,
                },
                StateSpan {
                    x0: trip_start,
                    x1: t0 + 7.5 * 3600.0,
                    state: "Stopped".into(),
                    emphasis: Severity::Warning,
                },
                StateSpan {
                    x0: t0 + 7.5 * 3600.0,
                    x1: t1,
                    state: "Running".into(),
                    emphasis: Severity::Normal,
                },
            ],
        }],
        markers: vec![Marker {
            x: trip_start,
            label: "Trip".into(),
            severity: Severity::Critical,
        }],
    });

    let table = Block::Table(Table {
        headers: vec!["Tag".into(), "Value".into(), "Status".into()],
        rows: vec![
            vec![
                Cell::Text("LT-202".into()),
                Cell::Num(1.42, 2),
                Cell::Mark(Severity::Normal, "OK".into()),
            ],
            vec![
                Cell::Text("FT-204".into()),
                Cell::Text("No reading".into()),
                Cell::Mark(Severity::Critical, "Gap".into()),
            ],
            vec![
                Cell::Text("PT-101".into()),
                Cell::Num(4.8, 1),
                Cell::Mark(Severity::Warning, "High".into()),
            ],
        ],
    });

    // Small evidence charts for the findings.
    // Zoom in on the ten-minute outage. Missing readings must stay missing,
    // otherwise a straight line to zero would imply a measured flow drop.
    let (flow_x, flow_y): (Vec<_>, Vec<_>) = (-25..=35)
        .map(|minute| {
            let t = trip_start + f64::from(minute) * 60.0;
            let flow = if (trip_start..trip_end).contains(&t) {
                f64::NAN
            } else {
                let phase = f64::from(minute) / 3.0;
                45.0 + 0.8 * phase.sin() + 0.18 * (phase * 4.0).cos()
            };
            (t, flow)
        })
        .unzip();
    let critical_chart = Chart::Line(LineChart {
        title: "FT-204 flow around the outage".into(),
        y_label: "L/s".into(),
        x_axis: XAxis::Time,
        series: vec![LineSeries {
            name: "Flow".into(),
            x: flow_x,
            y: flow_y,
            step: false,
            emphasis: Severity::Critical,
        }],
        spans: vec![Span {
            x0: trip_start,
            x1: trip_end,
            label: "No readings".into(),
            severity: Severity::Critical,
        }],
        ..Default::default()
    });
    let warning_chart = Chart::Bars(BarChart {
        title: "Energy in the last 30 days".into(),
        value_label: "kWh".into(),
        bars: vec![Bar {
            label: "Plant".into(),
            value: 34120.0,
            emphasis: Severity::Warning,
        }],
    });
    let note_chart = Chart::Line(LineChart {
        title: "LT-202 level".into(),
        y_label: "m".into(),
        x_axis: XAxis::Time,
        series: vec![LineSeries {
            name: "Level".into(),
            x: vec![t0, t0 + 3600.0, t0 + 7200.0, t0 + 10800.0, t0 + 14400.0],
            y: vec![1.50, 1.85, 1.50, 1.15, 1.50],
            step: false,
            emphasis: Severity::Note,
        }],
        ..Default::default()
    });
    let normal_chart = Chart::Bars(BarChart {
        title: "Runtime".into(),
        value_label: "h".into(),
        bars: vec![Bar {
            label: "Pump 1".into(),
            value: 22.5,
            emphasis: Severity::Normal,
        }],
    });

    let mut report = Report::new("plantbench", env!("CARGO_PKG_VERSION"))
        .title("Pump station 3 · daily report")
        .meta("Plant", "Gökçe water treatment: pump station 3")
        .meta("Source", "Synthetic example")
        .meta("Period", "1–2 Dec 2026 UTC")
        .meta("Generated", "2026-12-02 08:00 UTC")
        .check("Compare the first missing FT-204 reading with the transmitter log.")
        .check("Check energy use against the reference at the same operating load.")
        .verdict(
            Severity::Critical,
            "FT-204 has a 10-minute gap. Energy use is above the reference level.",
        );

    report = report
        .finding(Finding {
            severity: Severity::Critical,
            title: "FT-204 stopped reporting at 06:00".into(),
            facts: vec![("Duration".into(), "10 min".into()), ("First reading back".into(), "06:10".into())],
            meaning: "Ten consecutive readings are missing. Compare the transmitter log with the historian to see where the gap began. Actual flow during the gap is unknown."
                .into(),
            charts: vec![critical_chart],
        })
        .finding(Finding {
            severity: Severity::Warning,
            title: "Energy above normal band".into(),
            facts: vec![("Last 30 days".into(), "34 120 kWh".into()), ("Band".into(), "30 000 kWh".into())],
            meaning: "Energy use exceeded the reference by 4,120 kWh. Compare the runtime and output of each area before drawing conclusions."
                .into(),
            charts: vec![warning_chart],
        })
        .finding(Finding {
            severity: Severity::Note,
            title: "LT-202 crossed the lower band".into(),
            facts: vec![("Low".into(), "1.15 m".into()), ("Lower band".into(), "1.30 m".into())],
            meaning: "The tank level fell below 1.30 m before the outage. Compare the first four hours with the rest of the day to see the repeating pattern."
                .into(),
            charts: vec![note_chart],
        })
        .finding(Finding {
            severity: Severity::Normal,
            title: "Pump 1 runtime within limit".into(),
            facts: vec![("Runtime".into(), "22.5 h".into()), ("Limit".into(), "24 h".into())],
            meaning: "Pump 1 stayed inside its daily runtime limit."
                .into(),
            charts: vec![normal_chart],
        });

    for (title, block) in [
        ("Time series", Block::Chart(line)),
        ("Edge case: no samples", Block::Chart(empty_line)),
        ("Ranked bars", Block::Chart(bars)),
        ("Histogram", Block::Chart(histogram)),
        ("Scatter", Block::Chart(scatter)),
        ("Heatmap", Block::Chart(heatmap)),
        ("States", Block::Chart(timeline)),
        ("Tag table", table),
    ] {
        report = report.section(Section {
            title: title.into(),
            blocks: vec![block],
        });
    }

    report = report
        .glossary("LT", "Level transmitter")
        .glossary("FT", "Flow transmitter")
        .glossary("PT", "Pressure transmitter")
        .glossary("kWh", "Kilowatt-hour");

    if let Some(parent) = std::path::Path::new(&path).parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    report.write(&path)
}
