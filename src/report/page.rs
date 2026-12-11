//! Self-contained engineering report sheet.
use super::{
    axis, charts, downloads, inspection, line, theme, Block, Cell, Chart, Report, Severity, Table,
};
use std::fmt::Write as _;

fn mark(s: Severity) -> String {
    let (word, shape) = theme::mark(s);
    format!(
        "<span class='severity' style='color:{}'><span aria-hidden='true'>{}</span> {}</span>",
        theme::colour(s),
        shape,
        word
    )
}
fn pairs(items: &[(String, String)], class: &str) -> String {
    let mut out = format!("<dl class='{class}'>");
    for (label, value) in items {
        let _ = write!(
            out,
            "<div><dt>{}</dt><dd>{}</dd></div>",
            axis::esc(label),
            axis::esc(value)
        );
    }
    out.push_str("</dl>");
    out
}
fn chart_svg(chart: &Chart, wide: bool) -> String {
    let (w, h) = if wide { (960.0, 280.0) } else { (360.0, 240.0) };
    match chart {
        Chart::Line(c) => line::svg(c, w, h),
        Chart::Bars(c) => charts::bars_svg(c, w),
        Chart::Histogram(c) => charts::histogram_svg(c, w, h),
        Chart::Scatter(c) => charts::scatter_svg(c, w, h),
        Chart::Heatmap(c) => charts::heatmap_svg(c, w),
        Chart::Timeline(c) => charts::timeline_svg(c, w),
    }
}
fn chart_title(chart: &Chart) -> &str {
    match chart {
        Chart::Line(c) => &c.title,
        Chart::Bars(c) => &c.title,
        Chart::Histogram(c) => &c.title,
        Chart::Scatter(c) => &c.title,
        Chart::Heatmap(c) => &c.title,
        Chart::Timeline(c) => &c.title,
    }
}
/// Each chart is drawn twice, for a wide and a narrow page, so lettering
/// stays readable on a phone; CSS shows one of them.
fn chart(chart: &Chart) -> String {
    let inspection = inspection::ranges(chart).map_or_else(String::new, |t| format!(
        "<details class='ranges'><summary>Inspect values</summary><p>Extremes use all points supplied to this chart. Ties show the first match. Missing includes incomplete pairs. Times round to milliseconds.</p>{}</details>",
        table(&t)
    ));
    format!(
        "<figure><figcaption>{}</figcaption><div class='chart wide'>{}</div><div class='chart narrow'>{}</div>{inspection}</figure>",
        axis::esc(chart_title(chart)),
        chart_svg(chart, true),
        chart_svg(chart, false)
    )
}
fn table(t: &Table) -> String {
    let mut out = String::from("<div class='table-wrap' role='region' aria-label='Scrollable table' tabindex='0'><table><thead><tr>");
    for (i, h) in t.headers.iter().enumerate() {
        let numeric = t
            .rows
            .first()
            .and_then(|r| r.get(i))
            .is_some_and(|c| matches!(c, Cell::Num(..)));
        let class = if numeric { " class='num'" } else { "" };
        let _ = write!(out, "<th scope='col'{class}>{}</th>", axis::esc(h));
    }
    out.push_str("</tr></thead><tbody>");
    for row in &t.rows {
        out.push_str("<tr>");
        for (i, cell) in row.iter().enumerate() {
            out.push_str("<td");
            if let Some(header) = t.headers.get(i) {
                let _ = write!(out, " data-label='{}'", axis::esc(header));
            }
            match cell {
                Cell::Text(text) => {
                    let _ = write!(out, ">{}</td>", axis::esc(text));
                }
                Cell::Num(n, d) => {
                    let _ = write!(
                        out,
                        " class='num'>{n:.precision$}</td>",
                        precision = usize::from(*d)
                    );
                }
                Cell::Mark(s, text) => {
                    let _ = write!(out, ">{} {}</td>", mark(*s), axis::esc(text));
                }
            }
        }
        out.push_str("</tr>");
    }
    out.push_str("</tbody></table></div>");
    out
}
fn block(b: &Block, section: usize, index: usize) -> String {
    match b {
        Block::Text(t) => format!("<p>{}</p>", axis::esc(t)),
        Block::Meaning(t) => format!(
            "<div class='meaning'><h3>What this means</h3><p>{}</p></div>",
            axis::esc(t)
        ),
        Block::Facts(f) => pairs(f, "facts"),
        Block::Chart(c) => chart(c),
        Block::Table(t) => format!(
            "<div class='table-tools'><span>{} {}</span>{}</div>{}",
            t.rows.len(),
            if t.rows.len() == 1 { "row" } else { "rows" },
            downloads::table(t, section, index),
            table(t)
        ),
        Block::Code(c) => format!("<pre><code>{}</code></pre>", axis::esc(c)),
    }
}
fn css() -> String {
    CSS.replace("$GROUND", theme::GROUND)
        .replace("$PANEL", theme::PANEL)
        .replace("$INKSOFT", theme::INK_SOFT)
        .replace("$INK", theme::INK)
        .replace("$RULE", theme::RULE)
        .replace("$GRID", theme::GRID)
        .replace("$CRIT", theme::CRITICAL)
        .replace("$WARN", theme::WARNING)
        .replace("$NOTE", theme::NOTE)
        .replace("$LABEL", theme::FONT_LABEL)
        .replace("$BODY", theme::FONT_BODY)
}
fn class(s: Severity) -> &'static str {
    match s {
        Severity::Critical => "critical",
        Severity::Warning => "warning",
        Severity::Note => "note",
        Severity::Normal => "normal",
    }
}
fn tally(findings: &[&super::Finding]) -> String {
    let mut parts = Vec::new();
    for s in [
        Severity::Critical,
        Severity::Warning,
        Severity::Note,
        Severity::Normal,
    ] {
        let n = findings.iter().filter(|f| f.severity == s).count();
        if n > 0 {
            parts.push(format!("{n} {}", theme::mark(s).0.to_lowercase()));
        }
    }
    parts.join(", ")
}
pub(crate) fn render(report: &Report) -> String {
    let mut out = format!(
        "<!doctype html><html lang='en'><head><meta charset='utf-8'><meta name='viewport' content='width=device-width, initial-scale=1'><title>{}</title><style>{}</style></head><body><main class='sheet' id='top'>",
        axis::esc(&report.title),
        css()
    );
    let mut findings: Vec<_> = report.findings.iter().collect();
    findings.sort_by_key(|f| f.severity);
    let _ = write!(
        out,
        "<header class='title-block'><div class='mast'><div class='identity'><svg width='34' height='24' viewBox='0 0 34 24' fill='none' stroke='currentColor' stroke-width='2.5' aria-hidden='true'><path d='M0 14h7l4-10 6 16 5-12 3 6h9'/></svg><strong>{}</strong> <span>{}</span></div>{}</div><h1>{}</h1></header>",
        axis::esc(&report.tool), axis::esc(&report.version), downloads::summary(report,&findings), axis::esc(&report.title)
    );
    if let Some((s, text)) = &report.verdict {
        let (word, shape) = theme::mark(*s);
        let _ = write!(
            out,
            "<section class='verdict {}' aria-label='Verdict'><p class='verdict-mark'><span aria-hidden='true'>{shape}</span> {word}</p><p class='verdict-text'>{}</p></section>",
            class(*s),
            axis::esc(text)
        );
    }
    if !report.meta.is_empty() {
        out.push_str(&pairs(&report.meta, "metadata"));
    }
    out.push_str("<div class='tools'>");
    if !report.sections.is_empty() || !report.glossary.is_empty() || !findings.is_empty() {
        out.push_str(
            "<details class='index'><summary>Report index</summary><nav aria-label='Report index'>",
        );
        if !report.findings.is_empty() {
            out.push_str("<a href='#findings'>Findings</a>");
        }
        for (i, s) in report.sections.iter().enumerate() {
            let _ = write!(out, "<a href='#s{i}'>{}</a>", axis::esc(&s.title));
        }
        if !report.glossary.is_empty() {
            out.push_str("<a href='#terms'>Terms used</a>");
        }
        out.push_str("</nav></details>");
    }
    if !report.checks.is_empty() {
        let _ = write!(out, "<details class='review'><summary>Review checklist ({})</summary><p>Print with this list open to keep your marks. The text summary includes a blank copy.</p>",report.checks.len());
        for task in &report.checks {
            let _ = write!(
                out,
                "<label><input type='checkbox' autocomplete='off'><span>{}</span></label>",
                axis::esc(task)
            );
        }
        out.push_str("</details>");
    }
    out.push_str("</div>");
    if !report.findings.is_empty() {
        let _ = write!(
            out,
            "<section class='findings' id='findings'><div class='section-head'><h2>Findings</h2><p>{}</p></div>",
            tally(&findings)
        );
        if findings.iter().any(|f| !f.charts.is_empty()) {
            out.push_str("<input type='checkbox' id='compact'><label for='compact'>Hide charts in findings</label>");
        }
        for (i, f) in findings.iter().enumerate() {
            let _ = write!(
                out,
                "<article class='finding {}' id='finding-{n}'><div class='rail'><a class='rank' href='#finding-{n}' aria-label='Finding {n}'>{n:02}</a>{}{}</div><div class='body'><h3>{}</h3>",
                class(f.severity),
                mark(f.severity),
                pairs(&f.facts, "facts"),
                axis::esc(&f.title),
                n = i + 1
            );
            if !f.meaning.is_empty() {
                let _ = write!(
                    out,
                    "<div class='meaning'><h4>What this means</h4><p>{}</p></div>",
                    axis::esc(&f.meaning)
                );
            }
            for c in &f.charts {
                out.push_str(&chart(c));
            }
            if findings.len() > 1 {
                out.push_str("<div class='jump'><a href='#top'>Back to top</a>");
                if i > 0 {
                    let _ = write!(out, "<a href='#finding-{i}'>← Previous</a>");
                }
                if i + 1 < findings.len() {
                    let _ = write!(out, "<a href='#finding-{}'>Next finding →</a>", i + 2);
                }
                out.push_str("</div>");
            }
            out.push_str("</div></article>");
        }
        out.push_str("</section>");
    }
    for (i, section) in report.sections.iter().enumerate() {
        let _ = write!(
            out,
            "<section class='report-section' id='s{i}'><div class='section-head'><h2>{}</h2><a href='#top'>Top ↑</a></div>",
            axis::esc(&section.title)
        );
        for (j, b) in section.blocks.iter().enumerate() {
            out.push_str(&block(b, i, j));
        }
        out.push_str("</section>");
    }
    if !report.glossary.is_empty() {
        let _ = write!(
            out,
            "<section class='report-section' id='terms'><div class='section-head'><h2>Terms used</h2><a href='#top'>Top ↑</a></div>{}</section>",
            pairs(&report.glossary, "glossary-list")
        );
    }
    let _ = write!(
        out,
        "<footer>{} {} · Yunus Emre Vurgun &amp; Fable 5.2 · MIT licence</footer></main></body></html>",
        axis::esc(&report.tool),
        axis::esc(&report.version)
    );
    out
}
const CSS: &str = include_str!("sheet.css");
#[cfg(test)]
mod tests {
    use super::*;
    use crate::report::{Finding, Section};
    #[test]
    fn escapes_untrusted_text() {
        let html = render(&Report::new("t", "1").title("<script>alert(1)</script>"));
        assert!(!html.contains("<script>"));
        assert!(html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
    }
    #[test]
    fn stable_severity_order() {
        let f = |severity, title: &str| Finding {
            severity,
            title: title.into(),
            ..Finding::default()
        };
        let html = render(
            &Report::new("t", "1")
                .finding(f(Severity::Warning, "first"))
                .finding(f(Severity::Critical, "urgent"))
                .finding(f(Severity::Warning, "second")),
        );
        assert!(html.find("<h3>urgent</h3>").unwrap() < html.find("<h3>first</h3>").unwrap());
        assert!(html.find("<h3>first</h3>").unwrap() < html.find("<h3>second</h3>").unwrap());
    }
    #[test]
    fn navigation_uses_generated_ids_and_escapes_labels() {
        let s = Section {
            title: "A & <B>".into(),
            blocks: vec![Block::Table(Table {
                headers: vec!["O'Brien".into()],
                rows: vec![vec![Cell::Text("value".into())]],
            })],
        };
        let html = Report::new("t", "1").section(s.clone()).section(s).render();
        assert!(html.contains("href='#s1'>A &amp; &lt;B&gt;"));
        assert_eq!(html.matches("id='s0'").count(), 1);
        assert!(
            html.contains("data-label='O&#39;Brien'") || html.contains("data-label='O&apos;Brien'")
        );
        assert!(!html.contains("<script"));
    }

    #[test]
    fn formats_numbers() {
        let r = Report::new("t", "1").section(Section {
            title: "Data".into(),
            blocks: vec![Block::Table(Table {
                headers: vec!["Value".into()],
                rows: vec![vec![Cell::Num(12.345, 2)]],
            })],
        });
        assert!(render(&r).contains(">12.35</td>"));
    }
    #[test]
    fn review_tasks_are_escaped_and_optional() {
        let report = Report::new("tool", "1");
        assert!(!report.render().contains("<details class='review'>"));
        let html = report.check("<tag> & label").render();
        assert!(html.contains("Review checklist (1)"));
        assert!(html.contains("<span>&lt;tag&gt; &amp; label</span>"));
        assert!(html.contains("%5B%20%5D%20%3Ctag%3E%20%26%20label"));
        assert!(!html.contains("<script"));
    }
    #[test]
    fn empty_report_is_document() {
        let h = render(&Report::default());
        assert!(h.starts_with("<!doctype html>"));
        assert!(h.ends_with("</html>"));
    }
}
