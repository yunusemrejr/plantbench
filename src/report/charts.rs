//! Inline SVG chart renderers.
use super::axis::{esc, fmt_tick, fmt_time, nice_ticks, time_ticks, Scale};
use super::{theme, BarChart, Heatmap, Histogram, ScatterChart, Severity, StateTimeline, XAxis};
use std::fmt::Write;

fn dimensions(w: f64, h: f64) -> (f64, f64) {
    (
        if w.is_finite() { w.max(300.0) } else { 720.0 },
        if h.is_finite() { h.max(180.0) } else { 300.0 },
    )
}
fn start(title: &str, w: f64, h: f64) -> String {
    format!("<svg viewBox=\"0 0 {w} {h}\" width=\"100%\" role=\"img\" aria-label=\"{}\" font-family=\"{}\" font-size=\"11\" fill=\"{}\"><title>{}</title>", esc(title), esc(theme::FONT_LABEL), theme::INK, esc(title))
}
fn text(s: &mut String, x: f64, y: f64, value: &str, anchor: &str) {
    let _ = write!(
        s,
        "<text x=\"{x:.2}\" y=\"{y:.2}\" text-anchor=\"{anchor}\">{}</text>",
        esc(value)
    );
}
fn rect(s: &mut String, x: f64, y: f64, w: f64, h: f64, fill: &str) {
    let _ = write!(
        s,
        "<rect x=\"{x:.2}\" y=\"{y:.2}\" width=\"{w:.2}\" height=\"{h:.2}\" fill=\"{fill}\"/>"
    );
}
fn line(s: &mut String, x1: f64, y1: f64, x2: f64, y2: f64, color: &str, dashed: bool) {
    let dash = if dashed {
        " stroke-dasharray=\"4 3\""
    } else {
        ""
    };
    let _ = write!(s, "<line x1=\"{x1:.2}\" y1=\"{y1:.2}\" x2=\"{x2:.2}\" y2=\"{y2:.2}\" stroke=\"{color}\"{dash}/>");
}
fn range<I: IntoIterator<Item = f64>>(values: I) -> Option<(f64, f64)> {
    let mut r: Option<(f64, f64)> = None;
    for v in values {
        if v.is_finite() {
            r = Some(match r {
                Some((a, b)) => (a.min(v), b.max(v)),
                None => (v, v),
            });
        }
    }
    r.map(|(a, b)| {
        if a == b {
            let d = (a.abs() * 0.05).max(1.0);
            (a - d, b + d)
        } else {
            (a, b)
        }
    })
}
fn scale(a: f64, b: f64, p: f64, q: f64) -> Scale {
    Scale {
        d0: a,
        d1: b,
        p0: p,
        p1: q,
    }
}
fn frame(s: &mut String, x: f64, y: f64, w: f64, h: f64) {
    let _ = write!(s, "<rect x=\"{x:.2}\" y=\"{y:.2}\" width=\"{w:.2}\" height=\"{h:.2}\" fill=\"none\" stroke=\"{}\"/>", theme::RULE);
}
fn note(s: &mut String, n: usize, x: f64, y: f64) {
    if n > 0 {
        text(s, x, y, &format!("{n} values missing"), "start");
    }
}
fn empty(s: &mut String, x: f64, y: f64) {
    text(s, x, y, "No data", "middle");
}
fn grouped(value: f64, step: f64) -> String {
    let raw = fmt_tick(value, step);
    if value.abs() < 10_000.0 {
        return raw;
    }
    let end = raw.find(['.', 'e', 'E']).unwrap_or(raw.len());
    let start = usize::from(raw.starts_with('-'));
    let digits = &raw[start..end];
    if !digits.bytes().all(|c| c.is_ascii_digit()) {
        return raw;
    }
    let mut out = raw[..start].to_owned();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(' ');
        }
        out.push(c);
    }
    out.push_str(&raw[end..]);
    out
}
fn ticks(s: &mut String, sc: Scale, axis: &XAxis, y: f64) {
    let max = if (sc.p1 - sc.p0).abs() < 300.0 { 4 } else { 6 };
    let ts: Vec<(f64, String)> = match axis {
        XAxis::Time => time_ticks(sc.d0, sc.d1, max),
        XAxis::Number(_) => {
            let t = nice_ticks(sc.d0, sc.d1, max);
            let step = t.windows(2).next().map_or(1.0, |v| v[1] - v[0]);
            t.into_iter().map(|v| (v, grouped(v, step))).collect()
        }
    };
    let ts: Vec<_> = ts
        .into_iter()
        .filter(|(v, _)| v.is_finite() && *v >= sc.d0 && *v <= sc.d1)
        .collect();
    let last = ts.len().saturating_sub(1);
    for (i, (v, label)) in ts.into_iter().enumerate() {
        let x = sc.at(v);
        line(s, x, y, x, y + 4.0, theme::RULE, false);
        text(
            s,
            x,
            y + 16.0,
            &label,
            if i == 0 {
                "start"
            } else if i == last {
                "end"
            } else {
                "middle"
            },
        );
    }
}
fn yticks(s: &mut String, sc: Scale, x: f64) {
    let ts = nice_ticks(sc.d0, sc.d1, 5);
    let step = ts.windows(2).next().map_or(1.0, |v| v[1] - v[0]);
    for v in ts {
        if v.is_finite() && v >= sc.d0 && v <= sc.d1 {
            let y = sc.at(v);
            line(s, x - 4.0, y, x, y, theme::RULE, false);
            text(s, x - 7.0, y + 4.0, &fmt_tick(v, step), "end");
        }
    }
}
fn empty_chart(title: &str, width: f64, missing: usize) -> String {
    let (w, _) = dimensions(width, 180.0);
    let mut s = start(title, w, 120.0);
    frame(&mut s, 75.0, 20.0, w - 110.0, 65.0);
    empty(&mut s, (w + 40.0) / 2.0, 56.0);
    note(&mut s, missing, 75.0, 110.0);
    s.push_str("</svg>");
    s
}
fn number_axis() -> XAxis {
    XAxis::Number(String::new())
}

pub(crate) fn bars_svg(c: &BarChart, width: f64) -> String {
    if c.bars.iter().all(|b| !b.value.is_finite()) {
        return empty_chart(&c.title, width, c.bars.len());
    }
    let (w, _) = dimensions(width, 180.0);
    let limit = if w < 500.0 { 14 } else { 28 };
    let label_width = c
        .bars
        .iter()
        .map(|b| b.label.chars().count().min(limit) + usize::from(b.label.chars().count() > limit))
        .max()
        .unwrap_or(0) as f64
        * 7.0
        + 16.0;
    let left = if w < 500.0 {
        label_width.min(w * 0.35)
    } else {
        label_width.max(190.0).min(w * 0.45)
    };
    let (right, top) = (w - 30.0, 20.0);
    let bottom = top + 26.0 * c.bars.len().max(1) as f64;
    let h = bottom
        + 42.0
        + if c.bars.iter().any(|b| !b.value.is_finite()) {
            16.0
        } else {
            0.0
        };
    let mut s = start(&c.title, w, h);
    frame(&mut s, left, top, right - left, bottom - top);
    let missing = c.bars.iter().filter(|b| !b.value.is_finite()).count();
    if let Some((a, b)) = range(c.bars.iter().map(|b| b.value).chain([0.0])) {
        let sc = scale(a, b, left, right);
        let z = sc.at(0.0);
        line(&mut s, z, top, z, bottom, theme::RULE, false);
        let ts = nice_ticks(a, b, 6);
        let step = ts.windows(2).next().map_or(1.0, |v| v[1] - v[0]);
        for (i, bar) in c.bars.iter().enumerate() {
            let y = top + i as f64 * 26.0 + 5.0;
            let limit = if w < 500.0 { 14 } else { 28 };
            let label = if bar.label.chars().count() > limit {
                format!("{}…", bar.label.chars().take(limit).collect::<String>())
            } else {
                bar.label.clone()
            };
            let _ = write!(
                s,
                "<text x=\"{:.2}\" y=\"{:.2}\" text-anchor=\"end\"><title>{}</title>{}</text>",
                left - 8.0,
                y + 13.0,
                esc(&bar.label),
                esc(&label)
            );
            if bar.value.is_finite() {
                let x = sc.at(bar.value);
                rect(
                    &mut s,
                    x.min(z),
                    y,
                    (x - z).abs(),
                    17.0,
                    if bar.emphasis == Severity::Normal {
                        theme::SERIES[1]
                    } else {
                        theme::colour(bar.emphasis)
                    },
                );
                let value = grouped(bar.value, step);
                let size = value.chars().count() as f64 * 7.0;
                if x < z {
                    if z + 4.0 + size <= right {
                        text(&mut s, z + 4.0, y + 13.0, &value, "start");
                    } else {
                        let xpos = z - 4.0;
                        let _ = write!(s, "<text x=\"{xpos:.2}\" y=\"{:.2}\" text-anchor=\"end\" fill=\"{}\">{}</text>", y + 13.0, theme::PANEL, esc(&value));
                    }
                    continue;
                }
                let outside = if x < z {
                    x - 4.0 - size >= 0.0
                } else {
                    x + 4.0 + size <= w
                };
                if outside {
                    text(
                        &mut s,
                        if x < z { x - 4.0 } else { x + 4.0 },
                        y + 13.0,
                        &value,
                        if x < z { "end" } else { "start" },
                    );
                } else {
                    let xpos = if x < z { x + 4.0 } else { x - 4.0 };
                    let anchor = if x < z { "start" } else { "end" };
                    let _ = write!(s, "<text x=\"{xpos:.2}\" y=\"{:.2}\" text-anchor=\"{anchor}\" fill=\"{}\">{}</text>", y + 13.0, theme::PANEL, esc(&value));
                }
            }
        }
        if c.bars.iter().all(|b| !b.value.is_finite()) {
            empty(&mut s, (left + right) / 2.0, (top + bottom) / 2.0);
        }
        ticks(&mut s, sc, &number_axis(), bottom);
    } else {
        empty(&mut s, (left + right) / 2.0, (top + bottom) / 2.0);
    }
    text(
        &mut s,
        (left + right) / 2.0,
        bottom + 35.0,
        &c.value_label,
        "middle",
    );
    note(&mut s, missing, left, h - 8.0);
    s.push_str("</svg>");
    s
}

pub(crate) fn histogram_svg(c: &Histogram, width: f64, height: f64) -> String {
    let n = c.counts.len().min(c.edges.len().saturating_sub(1));
    if !(0..n)
        .any(|i| c.edges[i].is_finite() && c.edges[i + 1].is_finite() && c.counts[i].is_finite())
    {
        return empty_chart(
            &c.title,
            width,
            n + c.marks.iter().filter(|m| !m.0.is_finite()).count(),
        );
    }
    let (w, h) = dimensions(width, height);
    let (l, r, t, b) = (75.0, w - 35.0, 40.0, h - 60.0);
    let mut s = start(&c.title, w, h);
    frame(&mut s, l, t, r - l, b - t);
    let n = c.counts.len().min(c.edges.len().saturating_sub(1));
    let bins: Vec<_> = (0..n)
        .filter(|&i| {
            c.edges[i].is_finite() && c.edges[i + 1].is_finite() && c.counts[i].is_finite()
        })
        .collect();
    let missing = n - bins.len() + c.marks.iter().filter(|m| !m.0.is_finite()).count();
    if bins.is_empty() {
        empty(&mut s, (l + r) / 2.0, (t + b) / 2.0);
    } else {
        let (x0, x1) =
            range(bins.iter().flat_map(|&i| [c.edges[i], c.edges[i + 1]])).unwrap_or((0.0, 1.0));
        let (y0, max_y) =
            range(bins.iter().map(|&i| c.counts[i]).chain([0.0])).unwrap_or((0.0, 1.0));
        let y_ticks = nice_ticks(y0, max_y, 5);
        let step = y_ticks.windows(2).next().map_or(1.0, |v| v[1] - v[0]);
        let y1 = y_ticks
            .into_iter()
            .find(|v| *v > max_y)
            .unwrap_or(max_y + step.abs());
        let xs = scale(x0, x1, l, r);
        let ys = scale(y0, y1, b, t);
        let z = ys.at(0.0);
        for i in bins {
            let a = xs.at(c.edges[i]);
            let d = xs.at(c.edges[i + 1]);
            let y = ys.at(c.counts[i]);
            rect(
                &mut s,
                a.min(d),
                y.min(z),
                (a - d).abs(),
                (y - z).abs(),
                theme::SERIES[1],
            );
        }
        for (v, label) in &c.marks {
            if v.is_finite() && *v >= x0 && *v <= x1 {
                let x = xs.at(*v);
                line(&mut s, x, t, x, b, theme::INK_SOFT, true);
                text(&mut s, x + 3.0, t + 12.0, label, "start");
            }
        }
        ticks(&mut s, xs, &number_axis(), b);
        yticks(&mut s, ys, l);
    }
    text(&mut s, (l + r) / 2.0, h - 22.0, &c.x_label, "middle");
    text(&mut s, l, t - 10.0, "Count", "start");
    note(&mut s, missing, l, h - 5.0);
    s.push_str("</svg>");
    s
}

fn marker(s: &mut String, x: f64, y: f64, shape: usize, color: &str) {
    match shape % 4 {
        0 => {
            let _ = write!(
                s,
                "<circle cx=\"{x:.2}\" cy=\"{y:.2}\" r=\"3\" fill=\"{color}\"/>"
            );
        }
        1 => rect(s, x - 3.0, y - 3.0, 6.0, 6.0, color),
        2 => {
            let _ = write!(
                s,
                "<path d=\"M {x:.2} {:.2} l -3 6 h 6 Z\" fill=\"{color}\"/>",
                y - 3.0
            );
        }
        _ => {
            let _ = write!(
                s,
                "<path d=\"M {x:.2} {:.2} l -3 3 l 3 3 l 3 -3 Z\" fill=\"{color}\"/>",
                y - 3.0
            );
        }
    }
}
pub(crate) fn scatter_svg(c: &ScatterChart, width: f64, height: f64) -> String {
    if !c.groups.iter().any(|g| {
        g.x.iter()
            .zip(&g.y)
            .any(|(x, y)| x.is_finite() && y.is_finite())
    }) {
        let missing: usize = c
            .groups
            .iter()
            .map(|g| {
                g.x.iter()
                    .zip(&g.y)
                    .filter(|(x, y)| !x.is_finite() || !y.is_finite())
                    .count()
            })
            .sum();
        return empty_chart(
            &c.title,
            width,
            missing
                + c.lines
                    .iter()
                    .filter(|(a, b, _)| !a.is_finite() || !b.is_finite())
                    .count()
                + c.levels.iter().filter(|(y, _)| !y.is_finite()).count(),
        );
    }
    let (w, base_h) = dimensions(width, height);
    let legend_cols = if w < 500.0 { 2 } else { 4 };
    let legend_rows = if c.groups.len() > 1 {
        c.groups.len().div_ceil(legend_cols)
    } else {
        0
    };
    let h = base_h + legend_rows.saturating_sub(1) as f64 * 16.0;
    let (l, r, t, b) = (75.0, w - 35.0, 40.0, base_h - 75.0);
    let mut s = start(&c.title, w, h);
    frame(&mut s, l, t, r - l, b - t);
    let points = || {
        c.groups
            .iter()
            .flat_map(|g| g.x.iter().copied().zip(g.y.iter().copied()))
            .filter(|(x, y)| x.is_finite() && y.is_finite())
    };
    let missing = c
        .groups
        .iter()
        .map(|g| {
            g.x.iter()
                .zip(&g.y)
                .filter(|(x, y)| !x.is_finite() || !y.is_finite())
                .count()
        })
        .sum::<usize>()
        + c.lines
            .iter()
            .filter(|(a, b, _)| !a.is_finite() || !b.is_finite())
            .count()
        + c.levels.iter().filter(|(y, _)| !y.is_finite()).count();
    if let (Some((x0, x1)), Some((y0, y1))) =
        (range(points().map(|p| p.0)), range(points().map(|p| p.1)))
    {
        let dx = (x1 - x0) * 0.05;
        let dy = (y1 - y0) * 0.05;
        let (x0, x1, y0, y1) = (x0 - dx, x1 + dx, y0 - dy, y1 + dy);
        let xs = scale(x0, x1, l, r);
        let ys = scale(y0, y1, b, t);
        for (i, g) in c.groups.iter().enumerate() {
            let color = if g.emphasis == Severity::Normal {
                theme::SERIES[i % theme::SERIES.len()]
            } else {
                theme::colour(g.emphasis)
            };
            let n = g.x.len().min(g.y.len());
            let k = n.saturating_add(4999) / 5000;
            for (j, (&x, &y)) in g.x.iter().zip(&g.y).enumerate() {
                if j % k.max(1) == 0 && x.is_finite() && y.is_finite() {
                    marker(&mut s, xs.at(x), ys.at(y), i, color);
                }
            }
            if n > 5000 {
                text(
                    &mut s,
                    l,
                    t + 12.0 + i as f64 * 13.0,
                    &format!("showing 5,000 of {n} points"),
                    "start",
                );
            }
        }
        for (a, d, label) in &c.lines {
            if a.is_finite() && d.is_finite() {
                let mut xa = x0;
                let mut xb = x1;
                if *a != 0.0 {
                    let p = (y0 - d) / a;
                    let q = (y1 - d) / a;
                    xa = xa.max(p.min(q));
                    xb = xb.min(p.max(q));
                }
                if xa <= xb {
                    let ya = a * xa + d;
                    let yb = a * xb + d;
                    if ya.is_finite()
                        && yb.is_finite()
                        && ya >= y0
                        && ya <= y1
                        && yb >= y0
                        && yb <= y1
                    {
                        line(
                            &mut s,
                            xs.at(xa),
                            ys.at(ya),
                            xs.at(xb),
                            ys.at(yb),
                            theme::INK_SOFT,
                            false,
                        );
                        text(
                            &mut s,
                            (xs.at(xb) - 5.0).max(l + 5.0),
                            (ys.at(yb) - 5.0).max(t + 12.0),
                            label,
                            "end",
                        );
                    }
                }
            }
        }
        for (v, label) in &c.levels {
            if v.is_finite() && *v >= y0 && *v <= y1 {
                let y = ys.at(*v);
                line(&mut s, l, y, r, y, theme::INK_SOFT, true);
                text(&mut s, r, y - 3.0, label, "end");
            }
        }
        ticks(&mut s, xs, &c.x_axis, b);
        yticks(&mut s, ys, l);
    } else {
        empty(&mut s, (l + r) / 2.0, (t + b) / 2.0);
    }
    text(&mut s, (l + r) / 2.0, h - 42.0, &c.x_label, "middle");
    text(&mut s, l, t - 10.0, &c.y_label, "start");
    if c.groups.len() > 1 {
        for (i, g) in c.groups.iter().enumerate() {
            let x = l + (i % legend_cols) as f64 * ((r - l) / legend_cols as f64);
            let y = base_h - 25.0 + (i / legend_cols) as f64 * 16.0;
            marker(
                &mut s,
                x,
                y - 3.0,
                i,
                if g.emphasis == Severity::Normal {
                    theme::SERIES[i % theme::SERIES.len()]
                } else {
                    theme::colour(g.emphasis)
                },
            );
            text(&mut s, x + 7.0, y, &g.name, "start");
        }
    }
    note(&mut s, missing, l, h - 5.0);
    s.push_str("</svg>");
    s
}

fn rgb(hex: &str) -> [u8; 3] {
    let h = hex.as_bytes();
    let digit = |v: u8| {
        if v.is_ascii_digit() {
            v - b'0'
        } else {
            v.to_ascii_lowercase() - b'a' + 10
        }
    };
    [
        digit(h[1]) * 16 + digit(h[2]),
        digit(h[3]) * 16 + digit(h[4]),
        digit(h[5]) * 16 + digit(h[6]),
    ]
}
fn colour(v: f64, lo: f64, hi: f64) -> String {
    let t = if hi > lo {
        ((v - lo) / (hi - lo)).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let p = t * (theme::SEQUENTIAL.len() - 1) as f64;
    let i = (p.floor() as usize).min(theme::SEQUENTIAL.len() - 2);
    let f = p - i as f64;
    let a = rgb(theme::SEQUENTIAL[i]);
    let b = rgb(theme::SEQUENTIAL[i + 1]);
    format!(
        "#{:02X}{:02X}{:02X}",
        (a[0] as f64 * (1.0 - f) + b[0] as f64 * f).round() as u8,
        (a[1] as f64 * (1.0 - f) + b[1] as f64 * f).round() as u8,
        (a[2] as f64 * (1.0 - f) + b[2] as f64 * f).round() as u8
    )
}
pub(crate) fn heatmap_svg(c: &Heatmap, width: f64) -> String {
    if !c.values.iter().flatten().any(|v| v.is_finite()) {
        let rows = c.values.len().max(c.row_labels.len());
        let cols = c
            .col_labels
            .len()
            .max(c.values.iter().map(Vec::len).max().unwrap_or(0));
        return empty_chart(&c.title, width, rows.saturating_mul(cols));
    }
    let (w, _) = dimensions(width, 180.0);
    let rows = c.values.len().max(c.row_labels.len());
    let cols = c
        .col_labels
        .len()
        .max(c.values.iter().map(Vec::len).max().unwrap_or(0));
    let left = 150.0;
    let cw = if cols > 0 {
        ((w - left - 25.0) / cols as f64).min(96.0)
    } else {
        w - left - 25.0
    };
    let ch = 26.0;
    let top = if cw < 65.0 { 110.0 } else { 35.0 };
    let bottom = top + ch * rows.max(1) as f64;
    let h = bottom + 70.0;
    let mut s = start(&c.title, w, h);
    let _=write!(s,"<defs><pattern id=\"heat-missing\" width=\"6\" height=\"6\" patternUnits=\"userSpaceOnUse\"><rect width=\"6\" height=\"6\" fill=\"{}\"/><path d=\"M0 6L6 0\" stroke=\"{}\"/></pattern></defs>",theme::PANEL,theme::RULE);
    frame(&mut s, left, top, cw * cols.max(1) as f64, bottom - top);
    let data = c.values.iter().flatten().copied().filter(|v| v.is_finite());
    let raw = range(data);
    let missing = (0..rows)
        .map(|i| {
            (0..cols)
                .filter(|&j| {
                    c.values
                        .get(i)
                        .and_then(|r| r.get(j))
                        .is_none_or(|v| !v.is_finite())
                })
                .count()
        })
        .sum();
    if let Some((a, b)) = raw {
        let lo = c.lo.filter(|x| x.is_finite()).unwrap_or(a);
        let hi = c.hi.filter(|x| x.is_finite()).unwrap_or(b);
        for j in 0..cols {
            if let Some(label) = c.col_labels.get(j) {
                let x = left + (j as f64 + 0.5) * cw;
                if cw < 65.0 {
                    let _=write!(s,"<text x=\"{x:.2}\" y=\"{:.2}\" transform=\"rotate(-55 {x:.2} {:.2})\">{}</text>",top-6.0,top-6.0,esc(label));
                } else {
                    text(&mut s, x, top - 6.0, label, "middle");
                }
            }
        }
        for i in 0..rows {
            let y = top + i as f64 * ch;
            if let Some(label) = c.row_labels.get(i) {
                text(&mut s, left - 8.0, y + 17.0, label, "end");
            }
            for j in 0..cols {
                let x = left + j as f64 * cw;
                let v = c
                    .values
                    .get(i)
                    .and_then(|r| r.get(j))
                    .copied()
                    .filter(|v| v.is_finite());
                if let Some(v) = v {
                    let col = colour(v, lo, hi);
                    rect(&mut s, x, y, cw, ch, &col);
                    if c.show_values
                        && cols <= 12
                        && cw >= fmt_tick(v, (hi - lo) / 4.0).chars().count() as f64 * 7.0 + 4.0
                    {
                        let rgb = rgb(&col);
                        let lum = 0.2126 * rgb[0] as f64
                            + 0.7152 * rgb[1] as f64
                            + 0.0722 * rgb[2] as f64;
                        let _=write!(s,"<text x=\"{:.2}\" y=\"{:.2}\" text-anchor=\"middle\" fill=\"{}\">{}</text>",x+cw/2.0,y+17.0,if lum<140.0 {theme::PANEL}else{theme::INK},esc(&fmt_tick(v,(hi-lo)/4.0)));
                    }
                } else {
                    rect(&mut s, x, y, cw, ch, "url(#heat-missing)");
                }
            }
        }
        let len = (w - left - 30.0).min(240.0);
        s.push_str("<defs><linearGradient id=\"heat-legend\">");
        for (i, color) in theme::SEQUENTIAL.iter().enumerate() {
            let offset = 100.0 * i as f64 / (theme::SEQUENTIAL.len() - 1) as f64;
            let _ = write!(s, "<stop offset=\"{offset}%\" stop-color=\"{color}\"/>");
        }
        s.push_str("</linearGradient></defs>");
        rect(&mut s, left, bottom + 20.0, len, 10.0, "url(#heat-legend)");
        frame(&mut s, left, bottom + 20.0, len, 10.0);
        for (x, v) in [
            (left, lo),
            (left + len / 2.0, (lo + hi) / 2.0),
            (left + len, hi),
        ] {
            text(
                &mut s,
                x,
                bottom + 45.0,
                &fmt_tick(v, (hi - lo) / 4.0),
                "middle",
            );
        }
        text(
            &mut s,
            left + len / 2.0,
            bottom + 62.0,
            &c.value_label,
            "middle",
        );
    } else {
        for i in 0..rows {
            for j in 0..cols {
                rect(
                    &mut s,
                    left + j as f64 * cw,
                    top + i as f64 * ch,
                    cw,
                    ch,
                    "url(#heat-missing)",
                );
            }
        }
        empty(&mut s, (left + w - 25.0) / 2.0, (top + bottom) / 2.0);
    }
    note(&mut s, missing, left, h - 4.0);
    s.push_str("</svg>");
    s
}

pub(crate) fn timeline_svg(c: &StateTimeline, width: f64) -> String {
    if !c
        .rows
        .iter()
        .flat_map(|r| &r.spans)
        .any(|p| p.x0.is_finite() && p.x1.is_finite())
    {
        let missing = c
            .rows
            .iter()
            .flat_map(|r| &r.spans)
            .filter(|p| !p.x0.is_finite() || !p.x1.is_finite())
            .count()
            + c.markers.iter().filter(|m| !m.x.is_finite()).count();
        return empty_chart(&c.title, width, missing);
    }
    let (w, _) = dimensions(width, 180.0);
    let left = 150.0;
    let right = w - 30.0;
    let top = if c.markers.iter().any(|m| m.x.is_finite()) {
        40.0
    } else {
        8.0
    };
    let bottom = top + 22.0 * c.rows.len().max(1) as f64;
    let mut states: Vec<(&str, Severity)> = Vec::new();
    for row in &c.rows {
        for span in &row.spans {
            if !states.iter().any(|(name, _)| *name == span.state) {
                states.push((&span.state, span.emphasis));
            }
        }
    }
    let mut positions = Vec::new();
    let mut lx = left;
    let mut legend_row = 0usize;
    for (name, _) in &states {
        let item = 25.0 + name.chars().count() as f64 * 7.0;
        if lx > left && lx + item > right {
            legend_row += 1;
            lx = left;
        }
        positions.push((lx, legend_row));
        lx += item;
    }
    let h = bottom
        + 45.0
        + if states.is_empty() {
            0.0
        } else {
            (legend_row + 1) as f64 * 16.0
        };
    let mut s = start(&c.title, w, h);
    frame(&mut s, left, top, right - left, bottom - top);
    let spans = || {
        c.rows
            .iter()
            .flat_map(|r| r.spans.iter())
            .filter(|p| p.x0.is_finite() && p.x1.is_finite())
    };
    let missing = c
        .rows
        .iter()
        .flat_map(|r| &r.spans)
        .filter(|p| !p.x0.is_finite() || !p.x1.is_finite())
        .count()
        + c.markers.iter().filter(|m| !m.x.is_finite()).count();
    if let Some((a, b)) = range(spans().flat_map(|p| [p.x0, p.x1])) {
        let xs = scale(a, b, left, right);
        for (i, row) in c.rows.iter().enumerate() {
            let y = top + i as f64 * 22.0;
            let label = if w < 500.0 && row.label.chars().count() > 12 {
                format!("{}…", row.label.chars().take(12).collect::<String>())
            } else {
                row.label.clone()
            };
            text(&mut s, left - 8.0, y + 15.0, &label, "end");
            for p in &row.spans {
                if p.x0.is_finite() && p.x1.is_finite() {
                    let x = xs.at(p.x0).min(xs.at(p.x1)).min(right - 1.0);
                    let width = (xs.at(p.x1) - xs.at(p.x0)).abs().max(1.0).min(right - x);
                    let index = states
                        .iter()
                        .position(|(name, _)| *name == p.state)
                        .unwrap_or(0);
                    let color = if p.emphasis == Severity::Normal {
                        if index % 6 == 5 {
                            theme::BAND
                        } else {
                            theme::SERIES[index % 6]
                        }
                    } else {
                        theme::colour(p.emphasis)
                    };
                    rect(&mut s, x, y + 2.0, width, 18.0, color);
                }
            }
        }
        let mut markers: Vec<_> = c
            .markers
            .iter()
            .filter(|m| m.x.is_finite() && m.x >= a && m.x <= b)
            .collect();
        markers.sort_by(|a, b| a.x.total_cmp(&b.x));
        let mut occupied = [f64::NEG_INFINITY; 2];
        for m in markers {
            let x = xs.at(m.x);
            line(&mut s, x, top, x, bottom, theme::colour(m.severity), false);
            let label = if m.label.chars().count() > 14 && w < 500.0 {
                format!("{}…", m.label.chars().take(14).collect::<String>())
            } else {
                m.label.clone()
            };
            let len = label.chars().count() as f64 * 7.0;
            let lx = (x + 2.0).min((w - len - 2.0).max(0.0));
            let row = if lx >= occupied[0] { 0 } else { 1 };
            occupied[row] = lx + len + 3.0;
            text(&mut s, lx, top - 5.0 - row as f64 * 13.0, &label, "start");
        }
        ticks(&mut s, xs, &c.x_axis, bottom);
        if matches!(c.x_axis, XAxis::Time) {
            let _ = fmt_time(a);
        }
        if let XAxis::Number(label) = &c.x_axis {
            text(&mut s, (left + right) / 2.0, bottom + 34.0, label, "middle");
        }
    } else {
        empty(&mut s, (left + right) / 2.0, (top + bottom) / 2.0);
    }
    for (i, (name, severity)) in states.iter().enumerate() {
        let (legend_x, legend_row) = positions[i];
        let y = bottom + 50.0 + legend_row as f64 * 16.0;
        let color = if *severity == Severity::Normal {
            if i % 6 == 5 {
                theme::BAND
            } else {
                theme::SERIES[i % 6]
            }
        } else {
            theme::colour(*severity)
        };
        rect(&mut s, legend_x, y - 9.0, 12.0, 10.0, color);
        text(&mut s, legend_x + 18.0, y, name, "start");
    }
    note(&mut s, missing, left, h - 4.0);
    s.push_str("</svg>");
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::report::{Bar, ScatterGroup, StateSpan, TimelineRow};
    const LABEL: &str = r#"<b>&"x"</b>"#;
    fn escaped(s: &str) {
        assert!(s.contains(&esc(LABEL)));
        assert!(!s.contains(LABEL));
    }
    #[test]
    fn ordinary_and_empty() {
        let bars = BarChart {
            title: LABEL.into(),
            bars: vec![Bar {
                label: LABEL.into(),
                value: 1.0,
                ..Default::default()
            }],
            ..Default::default()
        };
        let hist = Histogram {
            title: LABEL.into(),
            edges: vec![0.0, 1.0],
            counts: vec![1.0],
            ..Default::default()
        };
        let scatter = ScatterChart {
            title: LABEL.into(),
            x_axis: number_axis(),
            groups: vec![ScatterGroup {
                x: vec![0.0],
                y: vec![1.0],
                ..Default::default()
            }],
            ..Default::default()
        };
        let heat = Heatmap {
            title: LABEL.into(),
            values: vec![vec![1.0]],
            ..Default::default()
        };
        let timeline = StateTimeline {
            title: LABEL.into(),
            x_axis: number_axis(),
            rows: vec![TimelineRow {
                label: LABEL.into(),
                spans: vec![StateSpan {
                    x0: 0.0,
                    x1: 1.0,
                    state: LABEL.into(),
                    ..Default::default()
                }],
            }],
            ..Default::default()
        };
        for s in [
            bars_svg(&bars, 720.0),
            histogram_svg(&hist, 720.0, 300.0),
            scatter_svg(&scatter, 720.0, 300.0),
            heatmap_svg(&heat, 720.0),
            timeline_svg(&timeline, 720.0),
        ] {
            escaped(&s);
        }
        for s in [
            bars_svg(&BarChart::default(), 720.0),
            histogram_svg(&Histogram::default(), 720.0, 300.0),
            scatter_svg(&ScatterChart::default(), 720.0, 300.0),
            heatmap_svg(&Heatmap::default(), 720.0),
            timeline_svg(&StateTimeline::default(), 720.0),
        ] {
            assert!(s.contains("No data"));
        }
    }
    #[test]
    fn missing_and_negative() {
        let chart = BarChart {
            bars: vec![
                Bar {
                    value: -2.0,
                    ..Default::default()
                },
                Bar {
                    value: 2.0,
                    ..Default::default()
                },
                Bar {
                    value: f64::NAN,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let s = bars_svg(&chart, 720.0);
        assert!(s.contains("1 values missing"));
        assert!(!s.contains("NaN"));
        assert!(s.contains(r#"x="190.00" y="25.00" width="250.00""#));
        let hist = Histogram {
            edges: vec![0.0, 1.0],
            counts: vec![f64::NAN],
            ..Default::default()
        };
        assert!(histogram_svg(&hist, 720.0, 300.0).contains("1 values missing"));
        let scatter = ScatterChart {
            groups: vec![ScatterGroup {
                x: vec![f64::NAN],
                y: vec![1.0],
                ..Default::default()
            }],
            ..Default::default()
        };
        assert!(scatter_svg(&scatter, 720.0, 300.0).contains("1 values missing"));
        let heat = Heatmap {
            values: vec![vec![f64::NAN]],
            ..Default::default()
        };
        assert!(heatmap_svg(&heat, 720.0).contains("1 values missing"));
        let timeline = StateTimeline {
            rows: vec![TimelineRow {
                spans: vec![StateSpan {
                    x0: f64::NAN,
                    x1: 1.0,
                    ..Default::default()
                }],
                ..Default::default()
            }],
            ..Default::default()
        };
        assert!(timeline_svg(&timeline, 720.0).contains("1 values missing"));
    }
    #[test]
    fn phone_height_grouping_and_markers() {
        let one = BarChart {
            bars: vec![Bar {
                value: 34120.0,
                ..Default::default()
            }],
            ..Default::default()
        };
        let ten = BarChart {
            bars: vec![
                Bar {
                    value: 1.0,
                    ..Default::default()
                };
                10
            ],
            ..Default::default()
        };
        let one_svg = bars_svg(&one, 360.0);
        assert!(one_svg.contains("viewBox=\"0 0 360 88\""));
        assert!(bars_svg(&ten, 360.0).contains("viewBox=\"0 0 360 322\""));
        assert!(one_svg.contains("34 120"));
        let timeline = StateTimeline {
            x_axis: number_axis(),
            rows: vec![TimelineRow {
                spans: vec![
                    StateSpan {
                        x0: 0.0,
                        x1: 10.0,
                        ..Default::default()
                    },
                    StateSpan {
                        x0: 10.0,
                        x1: 10.0,
                        ..Default::default()
                    },
                ],
                ..Default::default()
            }],
            markers: vec![
                crate::report::Marker {
                    x: 5.0,
                    label: "first".into(),
                    ..Default::default()
                },
                crate::report::Marker {
                    x: 5.0,
                    label: "second".into(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let out = timeline_svg(&timeline, 360.0);
        assert!(out.contains("y=\"35.00\"") && out.contains("y=\"22.00\""));
        assert!(out.contains("x=\"329.00\" y=\"42.00\" width=\"1.00\""));
        for svg in [
            one_svg,
            histogram_svg(&Histogram::default(), 360.0, 240.0),
            scatter_svg(&ScatterChart::default(), 360.0, 240.0),
            heatmap_svg(&Heatmap::default(), 360.0),
            out,
        ] {
            for part in svg.split("<text x=\"").skip(1) {
                let x: f64 = part.split('\"').next().unwrap().parse().unwrap();
                assert!((0.0..=360.0).contains(&x));
            }
        }
    }
    #[test]
    fn heatmap_ramp_ragged_and_scatter_limit() {
        assert_eq!(colour(0.0, 0.0, 1.0), theme::SEQUENTIAL[0]);
        assert_eq!(colour(1.0, 0.0, 1.0), theme::SEQUENTIAL[4]);
        let heat = Heatmap {
            values: vec![vec![0.0, 1.0], vec![0.5]],
            ..Default::default()
        };
        assert!(heatmap_svg(&heat, 720.0).contains("heat-missing"));
        let scatter = ScatterChart {
            x_axis: number_axis(),
            groups: vec![ScatterGroup {
                x: vec![1.0; 100_000],
                y: vec![2.0; 100_000],
                ..Default::default()
            }],
            ..Default::default()
        };
        let s = scatter_svg(&scatter, 720.0, 300.0);
        assert!(s.matches("<circle").count() <= 5000);
        assert!(s.contains("showing 5,000 of 100000 points"));
    }
}
