//! Passive, offline downloads. Omit oversized links rather than truncate files.
use super::{theme, Cell, Finding, Report, Table};
use std::fmt::Write;

const LIMIT: usize = 256 * 1024;

fn link(kind: &str, filename: &str, label: &str, data: &str) -> String {
    if data.len() > LIMIT {
        return String::new();
    }
    let mut out =
        format!("<a class='save' download='{filename}' href='data:text/{kind};charset=utf-8,");
    for byte in data.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            out.push(byte as char);
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    let _ = write!(out, "'><span aria-hidden='true'>↓</span> {label}</a>");
    out
}

pub(super) fn summary(report: &Report, findings: &[&Finding]) -> String {
    let mut text = format!("{}\n{} {}\n", report.title, report.tool, report.version);
    for (key, value) in &report.meta {
        let _ = writeln!(text, "{key}: {value}");
    }
    if let Some((severity, verdict)) = &report.verdict {
        let _ = writeln!(text, "\n{}: {verdict}", theme::mark(*severity).0);
    }
    if !report.checks.is_empty() {
        text.push_str("\nReview checklist (blank copy)\n");
        for task in &report.checks {
            let _ = writeln!(text, "[ ] {task}");
        }
    }
    for (i, f) in findings.iter().enumerate() {
        let _ = writeln!(
            text,
            "\n{:02} / {} / {}",
            i + 1,
            theme::mark(f.severity).0,
            f.title
        );
        for (key, value) in &f.facts {
            let _ = writeln!(text, "  {key}: {value}");
        }
        if !f.meaning.is_empty() {
            let _ = writeln!(text, "{}", f.meaning);
        }
        if text.len() > LIMIT {
            return String::new();
        }
    }
    text.push_str("\nSee the full HTML report for supporting data and limitations.\n");
    link("plain", "shift-summary.txt", "Save summary", &text)
}

fn field(out: &mut String, value: &str) {
    out.push('"');
    // Spreadsheet programs can interpret a quoted field as a formula.
    if value
        .trim_start_matches(|c: char| c.is_whitespace() || c.is_control() || c == '\u{feff}')
        .starts_with(['=', '+', '-', '@'])
    {
        out.push('\'');
    }
    for c in value.chars() {
        if c == '"' {
            out.push('"');
        }
        out.push(c);
    }
    out.push('"');
}

fn csv(table: &Table) -> Option<String> {
    if table.rows.is_empty() {
        return None;
    }
    let mut out = String::from("\u{feff}");
    for (i, label) in table.headers.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        field(&mut out, label);
    }
    if !table.headers.is_empty() {
        out.push_str("\r\n");
    }
    for row in &table.rows {
        for (i, cell) in row.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            match cell {
                Cell::Text(text) => field(&mut out, text),
                Cell::Mark(s, text) => field(&mut out, &format!("{} {text}", theme::mark(*s).0)),
                Cell::Num(n, digits) => {
                    let _ = write!(out, "{n:.*}", usize::from(*digits));
                }
            }
        }
        out.push_str("\r\n");
        if out.len() > LIMIT {
            return None;
        }
    }
    Some(out)
}

pub(super) fn table(t: &Table, section: usize, block: usize) -> String {
    let Some(data) = csv(t) else {
        return String::new();
    };
    link(
        "csv",
        &format!("table-{}-{}.csv", section + 1, block + 1),
        "Save table as CSV",
        &data,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::report::Severity;

    #[test]
    fn quotes_headers_and_cells_without_converting_negative_numbers() {
        let t = Table {
            headers: vec!["=X".into(), "A, B".into(), "State".into()],
            rows: vec![vec![
                Cell::Text(" \t+1,\"a\"\n".into()),
                Cell::Num(-2.5, 2),
                Cell::Mark(Severity::Warning, "low".into()),
            ]],
        };
        assert_eq!(csv(&t).unwrap(), "\u{feff}\"'=X\",\"A, B\",\"State\"\r\n\"' \t+1,\"\"a\"\"\n\",-2.50,\"Warning low\"\r\n");
        assert!(table(&t, 1, 2).contains("table-2-3.csv"));
        assert!(table(&Table::default(), 0, 0).is_empty());
    }

    #[test]
    fn links_cannot_break_out_or_silently_truncate() {
        let report = Report::new("tool", "1").title("工場 '><script>%#&");
        let link = summary(&report, &[]);
        assert!(link.contains("%E5%B7%A5%E5%A0%B4%20%27%3E%3Cscript%3E%25%23%26"));
        assert!(summary(&report.title(&"x".repeat(LIMIT)), &[]).is_empty());
    }
}
