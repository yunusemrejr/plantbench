//! Self-contained engineering report sheet.
use super::{axis, charts, line, theme, Block, Cell, Chart, Report, Severity, Table};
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
    format!(
        "<figure><figcaption>{}</figcaption><div class='chart wide'>{}</div><div class='chart narrow'>{}</div></figure>",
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
fn block(b: &Block) -> String {
    match b {
        Block::Text(t) => format!("<p>{}</p>", axis::esc(t)),
        Block::Meaning(t) => format!(
            "<div class='meaning'><h3>What this means</h3><p>{}</p></div>",
            axis::esc(t)
        ),
        Block::Facts(f) => pairs(f, "facts"),
        Block::Chart(c) => chart(c),
        Block::Table(t) => table(t),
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
    let mut cells = vec![
        ("Tool".to_string(), report.tool.clone()),
        ("Version".to_string(), report.version.clone()),
    ];
    cells.extend(report.meta.iter().cloned());
    let _ = write!(
        out,
        "<header class='title-block'><h1>{}</h1>{}</header>",
        axis::esc(&report.title),
        pairs(&cells, "metadata")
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
    if !report.sections.is_empty() || !report.glossary.is_empty() {
        out.push_str("<nav aria-label='Report index'>");
        if !report.findings.is_empty() {
            out.push_str("<a href='#findings'>Findings</a>");
        }
        for (i, s) in report.sections.iter().enumerate() {
            let _ = write!(out, "<a href='#s{i}'>{}</a>", axis::esc(&s.title));
        }
        if !report.glossary.is_empty() {
            out.push_str("<a href='#terms'>Terms used</a>");
        }
        out.push_str("</nav>");
    }
    if !report.findings.is_empty() {
        let mut findings: Vec<_> = report.findings.iter().collect();
        findings.sort_by_key(|f| f.severity);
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
                "<article class='finding {}'><div class='rail'><p class='rank' aria-label='Finding {n}'>{n:02}</p>{}{}</div><div class='body'><h3>{}</h3>",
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
        for b in &section.blocks {
            out.push_str(&block(b));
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
const CSS: &str = r#"
*{box-sizing:border-box}
html{background:$GROUND;color:$INK;font-family:$BODY;font-size:15px;font-variant-numeric:tabular-nums;-webkit-text-size-adjust:100%}
body{margin:0;overflow-wrap:anywhere}
.sheet{background:$PANEL;max-width:1180px;margin:28px auto;border:1px solid $RULE}
h1,h2,h3,h4,p,figure,dl,dd{margin:0}
h1,h2,h3,h4,dt,th,figcaption,.severity,.verdict-mark,.rank,.section-head p,footer{font-family:$LABEL}
p{line-height:1.5}
.title-block{border-bottom:2px solid $INK}
h1{font-size:2.1rem;font-weight:600;line-height:1.1;letter-spacing:-.005em;padding:26px 32px 22px}
.metadata{display:grid;grid-template-columns:repeat(auto-fit,minmax(150px,1fr));border-top:1px solid $INK;background:$GROUND}
.metadata>div{padding:9px 14px 10px 32px;border-right:1px solid $RULE;border-bottom:1px solid $RULE;margin:0 -1px -1px 0;min-width:0}
.metadata>div+div{padding-left:14px}
dt{font-size:.72rem;font-weight:600;letter-spacing:.07em;text-transform:uppercase;color:$INKSOFT}
dd{margin-top:2px;line-height:1.35}
.verdict{display:grid;grid-template-columns:168px 1fr;align-items:center;border-bottom:1px solid $INK}
.verdict-mark{font-size:1rem;font-weight:700;letter-spacing:.07em;text-transform:uppercase;padding:18px 14px 18px 32px;align-self:stretch;display:flex;align-items:center;gap:8px;border-right:1px solid $INK}
.verdict-text{font-size:1.3rem;font-weight:600;line-height:1.3;padding:18px 32px 18px 24px}
.verdict.critical{background:$CRIT;color:#fff}
.verdict.warning{background:$WARN;color:#fff}
.verdict.note{background:$NOTE;color:#fff}
.verdict.critical .verdict-mark,.verdict.warning .verdict-mark,.verdict.note .verdict-mark{border-right-color:rgba(255,255,255,.55)}
.section-head{display:flex;justify-content:space-between;align-items:baseline;gap:16px;padding:9px 32px;background:$GROUND;border-top:1px solid $INK;border-bottom:1px solid $INK;margin-top:36px}
.verdict+.findings .section-head,.title-block+.findings .section-head{margin-top:0;border-top:0}
h2{font-size:.95rem;font-weight:700;letter-spacing:.09em;text-transform:uppercase}
.section-head p{font-size:.9rem;color:$INKSOFT}
.finding{display:grid;grid-template-columns:168px minmax(0,1fr);border-bottom:1px solid $RULE;break-inside:avoid}
.rail{padding:20px 14px 22px 32px;border-right:1px solid $RULE}
.rank{font-size:2.3rem;font-weight:300;line-height:1;color:$INKSOFT}
.finding.critical .rank{color:$CRIT}
.finding.warning .rank{color:$WARN}
.severity{display:block;font-size:.82rem;font-weight:700;letter-spacing:.07em;text-transform:uppercase;margin-top:8px;white-space:nowrap}
td .severity{display:inline;margin:0 6px 0 0}
.facts{margin-top:16px}
.facts>div{border-top:1px solid $GRID;padding:7px 0 8px}
.facts dd{font-family:$LABEL;font-size:1.12rem;font-weight:600}
.body{padding:20px 32px 24px 24px;min-width:0}
h3{font-size:1.3rem;font-weight:600;line-height:1.25}
.meaning{margin-top:12px;max-width:74ch}
h4{font-size:.72rem;font-weight:600;letter-spacing:.07em;text-transform:uppercase;color:$INKSOFT;margin-bottom:3px}
figure{margin-top:20px;break-inside:avoid}
figcaption{font-size:.95rem;font-weight:600;margin-bottom:6px}
.chart svg{display:block;width:100%;height:auto}
.chart.narrow{display:none}
.report-section>p,.report-section>.meaning,.report-section>figure,.report-section>pre,.report-section>.facts,.report-section>.glossary-list,.report-section>.table-wrap{margin-left:32px;margin-right:32px}
.report-section>p{margin-top:16px;max-width:74ch}
.report-section>.meaning{margin-top:16px}
.report-section>.facts{display:grid;grid-template-columns:repeat(auto-fit,minmax(150px,1fr));gap:0 24px}
.table-wrap{overflow-x:auto;margin-top:18px}
table{border-collapse:collapse;width:100%;font-size:.93rem}
th,td{border-bottom:1px solid $GRID;padding:7px 14px 7px 0;text-align:left;vertical-align:top}
th{border-bottom:1px solid $INK;font-size:.72rem;font-weight:600;letter-spacing:.07em;text-transform:uppercase;color:$INKSOFT;vertical-align:bottom}
td.num{text-align:right;white-space:nowrap}
th.num{text-align:right}
pre{overflow:auto;white-space:pre-wrap;overflow-wrap:anywhere;border:1px solid $RULE;background:$GROUND;padding:12px 14px;margin-top:16px;font-size:.87rem}
code{font-family:ui-monospace,Menlo,Consolas,monospace}
.glossary-list{margin-top:6px}
.glossary-list>div{display:grid;grid-template-columns:190px 1fr;gap:20px;padding:9px 0;border-bottom:1px solid $GRID}
.glossary-list dt{font-size:.95rem;letter-spacing:0;text-transform:none;color:$INK}
.glossary-list dd{margin:0}
footer{border-top:2px solid $INK;margin-top:40px;padding:10px 32px;font-size:.85rem;color:$INKSOFT;letter-spacing:.02em}
@media screen{
.sheet{border-radius:10px;box-shadow:0 8px 30px #16242f0c}
.title-block{border-top:5px solid #16685f;border-radius:9px 9px 0 0}
nav{display:flex;align-items:baseline;flex-wrap:wrap;gap:4px 18px;padding:10px 32px;border-bottom:1px solid $RULE}
a{font:600 .93rem $LABEL;color:#075e59;text-decoration:underline;text-underline-offset:3px;text-decoration-color:#9abfba;line-height:1.8}
a:hover{text-decoration-color:currentColor}
:focus-visible{outline:3px solid $NOTE;outline-offset:3px}
section:target>.section-head{box-shadow:inset 5px 0 #16685f}
nav+section .section-head{margin-top:0;border-top:0}
#compact{margin:16px 8px 16px 32px;accent-color:#16685f;vertical-align:middle;width:1rem;height:1rem;cursor:pointer}
label[for=compact]{cursor:pointer;font:600 .93rem $LABEL}
#compact:checked~.finding figure{display:none}
tbody tr:nth-child(even){background:#f0f4f7}
tbody tr:hover{background:#e2f2ef}
th,td{padding:9px 10px}
.table-wrap{max-height:72vh}
th{position:sticky;top:0;background:$GROUND;box-shadow:inset 0 -1px $RULE}
}
@media screen and (max-width:700px){
.sheet{margin:0;border:0}
h1{font-size:1.6rem;padding:18px 16px 16px}
.metadata{grid-template-columns:1fr 1fr}
.metadata>div{margin-right:0}
.metadata>div,.metadata>div+div{padding-left:16px}
.verdict{display:block}
.verdict-mark{padding:12px 16px 0;border:0}
.verdict-text{font-size:1.15rem;padding:6px 16px 14px}
.section-head{padding:9px 16px;margin-top:28px}
.finding{display:grid;grid-template-columns:auto 1fr;column-gap:12px;align-items:baseline;padding:16px 16px 20px}
.rail,.body{display:contents}
.rank{font-size:1.7rem;order:1}
.severity{margin:0;order:1}
.body h3{order:2;grid-column:1/-1;font-size:1.15rem;margin-top:8px}
.facts{order:3;grid-column:1/-1;display:grid;grid-template-columns:1fr 1fr;gap:0 16px;margin-top:12px}
.meaning{order:4;grid-column:1/-1}
.body figure{order:5;grid-column:1/-1;min-width:0}
.chart.wide{display:none}
.chart.narrow{display:block}
.report-section>p,.report-section>.meaning,.report-section>figure,.report-section>pre,.report-section>.facts,.report-section>.glossary-list,.report-section>.table-wrap{margin-left:16px;margin-right:16px}
nav{padding:9px 16px;gap:4px 14px}
#compact{margin-left:16px}
.section-head{flex-wrap:wrap;gap:4px 12px}
.table-wrap{max-height:none;overflow:visible}
table,tbody,tr{display:block}
thead{position:absolute;width:1px;height:1px;overflow:hidden;clip-path:inset(50%)}
tr{border-top:1px solid $RULE;padding:6px 0}
td,td.num{display:grid;grid-template-columns:minmax(0,2fr) minmax(0,3fr);gap:0 12px;padding:5px 8px;border:0;white-space:normal;text-align:left}
td::before{content:attr(data-label);font:600 .8rem $LABEL;color:$INKSOFT;grid-row:1/3}
td .severity{grid-column:2;white-space:normal}

.glossary-list>div{display:block}
.glossary-list dd{margin-top:3px}
footer{padding:10px 16px}
}
@media print{
@page{size:A4;margin:12mm}
nav,.section-head a,#compact,label[for=compact]{display:none}
th,td,td.num{white-space:normal;overflow-wrap:anywhere;padding:4px}
table{table-layout:fixed}
.verdict.critical,.verdict.warning,.verdict.note{background:white;color:$INK;border:2px solid currentColor}
html{background:#fff;font-size:11.5px}
.sheet{max-width:none;margin:0;border:0;background:#fff}
.metadata,.section-head,pre{background:#fff}
.verdict,.finding .rank{-webkit-print-color-adjust:exact;print-color-adjust:exact}
h2,h3,h4,figcaption,.section-head{break-after:avoid}
figure,.finding,tr{break-inside:avoid}
.table-wrap{overflow:visible}
}
"#;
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
        assert!(html.find("urgent").unwrap() < html.find("first").unwrap());
        assert!(html.find("first").unwrap() < html.find("second").unwrap());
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
    fn empty_report_is_document() {
        let h = render(&Report::default());
        assert!(h.starts_with("<!doctype html>"));
        assert!(h.ends_with("</html>"));
    }
}
