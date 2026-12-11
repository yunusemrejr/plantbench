//! Summarise the points supplied to a plot, before screen-width reduction.
use super::{Cell, Chart, Table, XAxis};

fn reading(n: f64) -> String {
    if n == 0.0 {
        return "0".into();
    }
    if !(1e-4..1e7).contains(&n.abs()) {
        return format!("{n:.6e}");
    }
    format!("{n:.6}")
        .trim_end_matches('0')
        .trim_end_matches('.')
        .into()
}

fn coordinate(x: f64, axis: &XAxis) -> String {
    match axis {
        XAxis::Time => crate::table::format_timestamp(x),
        XAxis::Number(_) => reading(x),
    }
}

pub(super) fn ranges(chart: &Chart) -> Option<Table> {
    let (axis, unit, label, x_unit) = match chart {
        Chart::Line(c) => (&c.x_axis, &c.y_label, "Series", ""),
        Chart::Scatter(c) => (&c.x_axis, &c.y_label, "Group", c.x_label.as_str()),
        _ => return None,
    };
    let x_label = match axis {
        XAxis::Time => "time",
        XAxis::Number(s) if !s.is_empty() => s,
        _ if !x_unit.is_empty() => x_unit,
        _ => "x",
    };
    let value = |s: &str| {
        if unit.is_empty() {
            s.into()
        } else {
            format!("{s} · {unit}")
        }
    };
    let mut table = Table {
        headers: vec![
            label.into(),
            "Valid".into(),
            "Missing".into(),
            value("Minimum"),
            format!("Min at {x_label}"),
            value("Maximum"),
            format!("Max at {x_label}"),
        ],
        rows: vec![],
    };
    let mut add = |name: &str, xs: &[f64], ys: &[f64]| {
        let mut low = (0., f64::INFINITY);
        let mut high = (0., f64::NEG_INFINITY);
        let mut valid = 0;
        for (&x, &y) in xs.iter().zip(ys) {
            if x.is_finite() && y.is_finite() {
                valid += 1;
                if y < low.1 {
                    low = (x, y);
                }
                if y > high.1 {
                    high = (x, y);
                }
            }
        }
        let mut row = vec![
            Cell::Text(name.into()),
            Cell::Num(valid as f64, 0),
            Cell::Num((xs.len().max(ys.len()) - valid) as f64, 0),
        ];
        for (x, y) in [low, high] {
            if valid > 0 {
                row.push(Cell::Text(reading(y)));
                row.push(Cell::Text(coordinate(x, axis)));
            } else {
                row.extend([Cell::Text("—".into()), Cell::Text("—".into())]);
            }
        }
        table.rows.push(row);
    };
    match chart {
        Chart::Line(c) => {
            for s in &c.series {
                add(&s.name, &s.x, &s.y);
            }
        }
        Chart::Scatter(c) => {
            for g in &c.groups {
                add(&g.name, &g.x, &g.y);
            }
        }
        _ => unreachable!(),
    }
    (!table.rows.is_empty()).then_some(table)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::report::{LineChart, LineSeries, ScatterChart, ScatterGroup};

    #[test]
    fn counts_unpaired_and_invalid_points_and_keeps_first_tie() {
        let data = Chart::Line(LineChart {
            series: vec![LineSeries {
                x: vec![-0.5, 1., 2., f64::INFINITY, 4., 5.],
                y: vec![1., f64::NAN, 1., -1., 3.],
                ..Default::default()
            }],
            ..Default::default()
        });
        let table = ranges(&data).unwrap();
        let row = &table.rows[0];
        assert!(matches!(row[1], Cell::Num(3., 0)));
        assert!(matches!(row[2], Cell::Num(3., 0)));
        assert!(matches!(&row[4], Cell::Text(s) if s == "1969-12-31 23:59:59.500"));
        assert!(matches!(&row[5], Cell::Text(s) if s == "3"));
    }

    #[test]
    fn empty_scatter_group_has_no_extremes() {
        let c = Chart::Scatter(ScatterChart {
            groups: vec![ScatterGroup::default()],
            ..Default::default()
        });
        assert!(ranges(&c).unwrap().rows[0][3..]
            .iter()
            .all(|v| matches!(v, Cell::Text(s) if s == "—")));
    }
}
