//! Inline SVG line charts.
use super::{
    axis::{decimate, esc, fmt_tick, nice_ticks, time_ticks, Scale},
    theme, LineChart, Severity, XAxis,
};
use std::fmt::Write;

fn style(index: usize, severity: Severity) -> (&'static str, &'static str, f64) {
    if severity != Severity::Normal {
        return (theme::colour(severity), "", 2.5);
    }
    let dash = match index {
        0 | 1 => "",
        2 => "6 3",
        3 => "2 3",
        4 => "8 3 2 3",
        _ => "4 3",
    };
    (theme::SERIES[index % theme::SERIES.len()], dash, 1.8)
}

fn truncate_label(text: &str, available: f64) -> String {
    let count = (available.max(0.0) / 7.0).floor() as usize;
    if text.chars().count() <= count {
        return text.to_owned();
    }
    if count == 0 {
        return String::new();
    }
    let mut result: String = text.chars().take(count - 1).collect();
    result.push('…');
    result
}

pub(crate) fn svg(chart: &LineChart, width: f64, height: f64) -> String {
    let width = if width.is_finite() && width >= 200.0 {
        width
    } else {
        720.0
    };
    let height = if height.is_finite() && height >= 150.0 {
        height
    } else {
        360.0
    };
    let mut aria = chart.title.clone();
    for s in &chart.series {
        if !s.name.is_empty() {
            if !aria.is_empty() {
                aria.push_str(": ");
            }
            aria.push_str(&s.name);
        }
    }
    let mut out = format!("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {width} {height}\" width=\"100%\" role=\"img\" aria-label=\"{}\" font-family=\"{}\" font-size=\"12\" fill=\"{}\">", esc(&aria), esc(theme::FONT_LABEL), theme::INK);
    let show_legend = !chart.bands.is_empty()
        || !(chart.series.is_empty() || chart.series.len() == 1 && chart.series[0].name.is_empty());
    let phone = width < 500.0;
    let right = width - 24.0;
    let missing_expected = chart.series.iter().any(|s| {
        s.x.iter()
            .zip(&s.y)
            .any(|(x, y)| !x.is_finite() || !y.is_finite())
    });
    let mut below = 26.0;
    if matches!(&chart.x_axis, XAxis::Number(label) if !label.is_empty()) {
        below += 16.0;
    }
    if missing_expected {
        below += 18.0;
    }
    let bottom = height - below;
    let mut left = if phone { 44.0 } else { 72.0 };
    let mut top = 22.0;
    let mut xmin = f64::INFINITY;
    let mut xmax = f64::NEG_INFINITY;
    let mut ymin = f64::INFINITY;
    let mut ymax = f64::NEG_INFINITY;
    let mut valid = false;
    let (mut missing_from, mut missing_to) = (f64::INFINITY, f64::NEG_INFINITY);
    for s in &chart.series {
        for (&x, &y) in s.x.iter().zip(&s.y) {
            // A missing sample has a place on the axis too. Without it a
            // signal that stops early would fill the chart to its edge.
            if x.is_finite() && !y.is_finite() {
                missing_from = missing_from.min(x);
                missing_to = missing_to.max(x);
            }
            if x.is_finite() && y.is_finite() {
                valid = true;
                xmin = xmin.min(x);
                xmax = xmax.max(x);
                ymin = ymin.min(y);
                ymax = ymax.max(y);
            }
        }
    }
    for b in &chart.bands {
        for ((&x, &lo), &hi) in b.x.iter().zip(&b.lo).zip(&b.hi) {
            if x.is_finite() && lo.is_finite() && hi.is_finite() {
                valid = true;
                xmin = xmin.min(x);
                xmax = xmax.max(x);
                ymin = ymin.min(lo).min(hi);
                ymax = ymax.max(lo).max(hi);
            }
        }
    }
    if !valid {
        return format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {width} 120\" width=\"100%\" role=\"img\" aria-label=\"{}\" font-family=\"{}\" font-size=\"12\" fill=\"{}\"><rect x=\"{left}\" y=\"12\" width=\"{}\" height=\"96\" fill=\"none\" stroke=\"{}\"/><text x=\"{}\" y=\"64\" text-anchor=\"middle\">No data</text></svg>",
            esc(&aria),
            esc(theme::FONT_LABEL),
            theme::INK_SOFT,
            right - left,
            theme::RULE,
            (left + right) / 2.0
        );
    }
    xmin = xmin.min(missing_from);
    xmax = xmax.max(missing_to);
    for (v, _) in &chart.levels {
        if v.is_finite() {
            ymin = ymin.min(*v);
            ymax = ymax.max(*v);
        }
    }
    if xmin == xmax {
        let p = (xmin.abs() * 0.05).max(1.0);
        xmin -= p;
        xmax += p;
    }
    if ymin == ymax {
        let p = (ymin.abs() * 0.05).max(1.0);
        ymin -= p;
        ymax += p;
    }
    let pad = (ymax - ymin) * 0.08;
    ymin -= pad;
    ymax += pad;
    // Ask for more ticks until at least two fall inside the padded range.
    let mut yt = nice_ticks(ymin, ymax, if phone { 4 } else { 6 });
    for more in [6, 8, 12] {
        if yt.iter().filter(|v| **v >= ymin && **v <= ymax).count() >= 2 {
            break;
        }
        yt = nice_ticks(ymin, ymax, more);
    }
    let ystep = if yt.len() > 1 { yt[1] - yt[0] } else { 1.0 };
    if phone {
        let widest = yt
            .iter()
            .filter(|v| **v >= ymin && **v <= ymax)
            .map(|v| fmt_tick(*v, ystep).chars().count())
            .max()
            .unwrap_or(0);
        left = (widest as f64 * 7.5 + 12.0).clamp(36.0, width * 0.4);
    }
    let mut legend = Vec::new();
    if show_legend {
        let mut x = left;
        let mut row = 0_usize;
        for (name, band, index) in chart
            .series
            .iter()
            .enumerate()
            .map(|(i, s)| (&s.name, false, i))
            .chain(
                chart
                    .bands
                    .iter()
                    .enumerate()
                    .map(|(i, b)| (&b.name, true, i)),
            )
        {
            let label = truncate_label(name, (right - left - 34.0).max(0.0));
            let item = 34.0 + label.chars().count() as f64 * 7.0;
            if x > left && x + item > right {
                x = left;
                row += 1;
            }
            legend.push((x, row, label, band, index));
            x += item;
        }
        if !legend.is_empty() {
            top = 14.0 + legend.last().unwrap().1 as f64 * 15.0 + 12.0;
        }
    }
    if phone && !chart.y_label.is_empty() {
        top += 15.0;
    }
    let xs = Scale {
        d0: xmin,
        d1: xmax,
        p0: left,
        p1: right,
    };
    // Marker and span labels sit in a strip above the frame, on up to two rows.
    let mut strip: Vec<(f64, f64, usize, String, &str)> = Vec::new();
    let mut wanted: Vec<(f64, &str)> = Vec::new();
    for span in &chart.spans {
        if span.x0.is_finite() && span.x1.is_finite() && !span.label.is_empty() {
            let mid = (xs.at(span.x0) + xs.at(span.x1)) / 2.0;
            wanted.push((mid.clamp(left, right), &span.label));
        }
    }
    for marker in &chart.markers {
        if marker.x.is_finite() && marker.x >= xmin && marker.x <= xmax && !marker.label.is_empty()
        {
            wanted.push((xs.at(marker.x), &marker.label));
        }
    }
    wanted.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut row_end = [f64::NEG_INFINITY; 2];
    for (centre, full) in wanted {
        let label = truncate_label(full, (right - left) * if phone { 0.45 } else { 0.3 });
        let w = label.chars().count() as f64 * 7.0;
        let x0 = (centre - w / 2.0).clamp(left, (right - w).max(left));
        let row = if x0 >= row_end[0] + 8.0 || x0 < row_end[1] + 8.0 {
            0
        } else {
            1
        };
        row_end[row] = x0 + w;
        strip.push((x0, w, row, label, full));
    }
    let strip_rows = strip.iter().map(|l| l.2 + 1).max().unwrap_or(0);
    top += strip_rows as f64 * 16.0;
    for (x0, _, row, label, full) in &strip {
        let y = top - 6.0 - (strip_rows - 1 - row) as f64 * 16.0;
        let _ = write!(
            out,
            "<text x=\"{x0:.1}\" y=\"{y:.1}\" fill=\"{}\"><title>{}</title>{}</text>",
            theme::INK_SOFT,
            esc(full),
            esc(label)
        );
    }
    let ys = Scale {
        d0: ymin,
        d1: ymax,
        p0: bottom,
        p1: top,
    };
    // Bands are broken at missing samples.
    for b in &chart.bands {
        let n = b.x.len().min(b.lo.len()).min(b.hi.len());
        let mut start = 0;
        for i in 0..=n {
            if i < n && b.x[i].is_finite() && b.lo[i].is_finite() && b.hi[i].is_finite() {
                continue;
            }
            if i > start {
                let _ = write!(out, "<path fill=\"{}\" d=\"", theme::BAND);
                for j in start..i {
                    let _ = write!(
                        out,
                        "{} {:.1} {:.1} ",
                        if j == start { "M" } else { "L" },
                        xs.at(b.x[j]),
                        ys.at(b.hi[j])
                    );
                }
                for j in (start..i).rev() {
                    let _ = write!(out, "L {:.1} {:.1} ", xs.at(b.x[j]), ys.at(b.lo[j]));
                }
                out.push_str("Z\"/>");
            }
            start = i + 1;
        }
    }
    for span in &chart.spans {
        if !span.x0.is_finite() || !span.x1.is_finite() {
            continue;
        }
        let a = xs.at(span.x0.min(span.x1)).clamp(left, right);
        let b = xs.at(span.x0.max(span.x1)).clamp(left, right);
        if b <= a {
            continue;
        }
        let _ = write!(
            out,
            "<rect x=\"{a:.1}\" y=\"{top}\" width=\"{:.1}\" height=\"{:.1}\" fill=\"{}\" fill-opacity=\"0.12\"/>",
            b - a,
            bottom - top,
            theme::colour(span.severity)
        );
    }
    for v in yt {
        if v < ymin || v > ymax {
            continue;
        }
        let y = ys.at(v);
        let _ = write!(out, "<line x1=\"{left}\" x2=\"{right}\" y1=\"{y:.1}\" y2=\"{y:.1}\" stroke=\"{}\"/><text x=\"{}\" y=\"{:.1}\" text-anchor=\"end\">{}</text>",theme::GRID,left-6.0,y+4.0,esc(&fmt_tick(v,ystep)));
    }
    let xt: Vec<(f64, String)> = match &chart.x_axis {
        XAxis::Time => time_ticks(xmin, xmax, if phone { 4 } else { 5 }),
        XAxis::Number(_) => {
            let ticks = nice_ticks(xmin, xmax, if phone { 4 } else { 5 });
            let step = if ticks.len() > 1 {
                ticks[1] - ticks[0]
            } else {
                1.0
            };
            ticks.into_iter().map(|v| (v, fmt_tick(v, step))).collect()
        }
    };
    // A label that would run into the one before it is left out; its grid
    // line stays. A first tick that carries the date is wide on a phone.
    let mut last_right = f64::NEG_INFINITY;
    for (v, label) in xt {
        if v < xmin || v > xmax {
            continue;
        }
        let x = xs.at(v);
        let half = label.chars().count() as f64 * 3.5;
        let (anchor, label_left, label_right) = if x - half < 2.0 {
            ("start", x, x + 2.0 * half)
        } else if x + half > width - 2.0 {
            ("end", x - 2.0 * half, x)
        } else {
            ("middle", x - half, x + half)
        };
        let _ = write!(
            out,
            "<line x1=\"{x:.1}\" x2=\"{x:.1}\" y1=\"{top}\" y2=\"{bottom}\" stroke=\"{}\"/>",
            theme::GRID
        );
        if label_left < last_right + 6.0 {
            continue;
        }
        last_right = label_right;
        let _ = write!(
            out,
            "<text x=\"{x:.1}\" y=\"{}\" text-anchor=\"{anchor}\">{}</text>",
            bottom + 16.0,
            esc(&label)
        );
    }
    let _ = write!(
        out,
        "<rect x=\"{left}\" y=\"{top}\" width=\"{}\" height=\"{}\" fill=\"none\" stroke=\"{}\"/>",
        right - left,
        bottom - top,
        theme::RULE
    );
    if phone {
        let _ = write!(
            out,
            "<text x=\"{left}\" y=\"{}\">{}</text>",
            top - 5.0 - strip_rows as f64 * 16.0,
            esc(&truncate_label(&chart.y_label, right - left))
        );
    } else {
        let _=write!(out,"<text x=\"14\" y=\"{}\" text-anchor=\"middle\" transform=\"rotate(-90 14 {})\">{}</text>",(top+bottom)/2.0,(top+bottom)/2.0,esc(&chart.y_label));
    }
    if let XAxis::Number(label) = &chart.x_axis {
        let _ = write!(
            out,
            "<text x=\"{}\" y=\"{}\" text-anchor=\"middle\">{}</text>",
            (left + right) / 2.0,
            bottom + 32.0,
            esc(label)
        );
    }
    for (v, label) in &chart.levels {
        if !v.is_finite() {
            continue;
        }
        let y = ys.at(*v);
        let _=write!(out,"<line x1=\"{left}\" x2=\"{right}\" y1=\"{y:.1}\" y2=\"{y:.1}\" stroke=\"{}\" stroke-dasharray=\"5 3\"/><text x=\"{}\" y=\"{:.1}\" text-anchor=\"end\" paint-order=\"stroke\" stroke=\"{}\" stroke-width=\"4\">{}</text>",theme::INK_SOFT,right-4.0,y-4.0,theme::PANEL,esc(label));
    }
    let mut missing = 0;
    let mut normal = 0;
    for s in &chart.series {
        let (colour, dash, stroke) = style(normal, s.emphasis);
        if s.emphasis == Severity::Normal {
            normal += 1;
        }
        let (runs, skipped) = decimate(&s.x, &s.y, (right - left).max(1.0) as usize);
        missing += skipped;
        for run in runs {
            let _=write!(out,"<path fill=\"none\" stroke=\"{colour}\" stroke-width=\"{stroke}\" stroke-dasharray=\"{dash}\" d=\"");
            for (i, (x, y)) in run.iter().enumerate() {
                if i == 0 {
                    let _ = write!(out, "M {:.1} {:.1} ", xs.at(*x), ys.at(*y));
                } else if s.step {
                    let _ = write!(out, "H {:.1} V {:.1} ", xs.at(*x), ys.at(*y));
                } else {
                    let _ = write!(out, "L {:.1} {:.1} ", xs.at(*x), ys.at(*y));
                }
            }
            out.push_str("\"/>");
        }
    }
    for marker in &chart.markers {
        if !marker.x.is_finite() || marker.x < xmin || marker.x > xmax {
            continue;
        }
        let x = xs.at(marker.x);
        let _ = write!(
            out,
            "<line x1=\"{x:.1}\" x2=\"{x:.1}\" y1=\"{top}\" y2=\"{bottom}\" stroke=\"{}\" stroke-width=\"1.5\"/>",
            theme::colour(marker.severity)
        );
    }
    let mut normal = 0;
    for (x, row, label, band, index) in legend {
        let y = 14.0 + row as f64 * 15.0;
        if band {
            let full = &chart.bands[index].name;
            let _=write!(out,"<rect x=\"{x}\" y=\"{}\" width=\"16\" height=\"10\" fill=\"{}\"/><text x=\"{}\" y=\"{}\"><title>{}</title>{}</text>",y-6.0,theme::BAND,x+21.0,y+4.0,esc(full),esc(&label));
        } else {
            let s = &chart.series[index];
            let (colour, dash, stroke) = style(normal, s.emphasis);
            if s.emphasis == Severity::Normal {
                normal += 1;
            }
            let _=write!(out,"<line x1=\"{x}\" x2=\"{}\" y1=\"{y}\" y2=\"{y}\" stroke=\"{colour}\" stroke-width=\"{stroke}\" stroke-dasharray=\"{dash}\"/><text x=\"{}\" y=\"{}\"><title>{}</title>{}</text>",x+22.0,x+27.0,y+4.0,esc(&s.name),esc(&label));
        }
    }
    if missing > 0 {
        let plural = if missing == 1 { "sample" } else { "samples" };
        let _ = write!(
            out,
            "<text x=\"{left}\" y=\"{}\">{missing} missing {plural} shown as gaps</text>",
            bottom
                + 34.0
                + if matches!(&chart.x_axis, XAxis::Number(l) if !l.is_empty()) {
                    16.0
                } else {
                    0.0
                }
        );
    }
    out.push_str("</svg>");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::report::LineSeries;
    #[test]
    fn empty_and_escaped() {
        let mut chart = LineChart::default();
        let empty = svg(&chart, 720.0, 360.0);
        assert!(empty.contains("No data") && !empty.contains("<path"));
        chart.series.push(LineSeries {
            name: "a<&".into(),
            x: vec![0.0, 1.0],
            y: vec![1.0, 2.0],
            ..Default::default()
        });
        assert!(svg(&chart, 720.0, 360.0).contains("a&lt;&amp;"));
    }
    #[test]
    fn phone_text_positions_and_missing_note() {
        let chart = LineChart {
            series: vec![LineSeries {
                name: "long name for a chart series".into(),
                x: vec![0.0, 1.0, 2.0],
                y: vec![1.0, f64::NAN, 3.0],
                ..Default::default()
            }],
            ..Default::default()
        };
        let output = svg(&chart, 360.0, 240.0);
        assert!(output.contains("1 missing sample shown as gaps"));
        for element in output.split("<text ").skip(1) {
            let tag = element.split('>').next().unwrap();
            if let Some(x) = tag.split("x=\"").nth(1) {
                let value: f64 = x.split('\"').next().unwrap().parse().unwrap();
                assert!((0.0..=360.0).contains(&value));
            }
        }
    }
    #[test]
    fn missing_samples_at_the_ends_keep_their_place() {
        let chart = |y: Vec<f64>| LineChart {
            x_axis: XAxis::Number(String::new()),
            series: vec![LineSeries {
                x: (0..=10).map(f64::from).collect(),
                y,
                ..Default::default()
            }],
            spans: vec![crate::report::Span {
                x0: 5.0,
                x1: 10.0,
                ..Default::default()
            }],
            ..Default::default()
        };
        let all = svg(&chart(vec![1.0; 11]), 720.0, 360.0);
        let mut y = vec![1.0; 11];
        y[6..].fill(f64::NAN);
        let stopped = svg(&chart(y), 720.0, 360.0);
        // The shaded second half covers the same width in both.
        let shade = |svg: &str| {
            let rect = svg
                .split("<rect ")
                .find(|r| r.contains("fill-opacity"))
                .unwrap();
            rect.split("width=\"")
                .nth(1)
                .unwrap()
                .split('"')
                .next()
                .unwrap()
                .to_owned()
        };
        assert_eq!(shade(&stopped), shade(&all));
        assert!(stopped.contains("5 missing samples shown as gaps"));
    }
    #[test]
    fn million_points_are_small() {
        let x: Vec<f64> = (0..1_000_000).map(|i| i as f64).collect();
        let y = x.iter().map(|v| (v / 100.0).sin()).collect();
        let chart = LineChart {
            series: vec![LineSeries {
                x,
                y,
                ..Default::default()
            }],
            ..Default::default()
        };
        assert!(svg(&chart, 720.0, 360.0).len() < 200_000);
    }
}
