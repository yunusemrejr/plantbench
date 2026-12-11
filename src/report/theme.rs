//! Colours and lettering shared by the page and the charts.
//!
//! The page is calm and cool, like drafting film; cobalt marks controls.
//! Warning and critical states have dedicated colours, words and shapes.

use super::Severity;

pub const GROUND: &str = "#EBF0F6";
pub const PANEL: &str = "#FFFFFF";
pub const INK: &str = "#13294B";
pub const INK_SOFT: &str = "#405571";
pub const RULE: &str = "#AEBBC6";
pub const GRID: &str = "#D6DEE5";
/// Neutral tones for ordinary data series and states, darkest first.
pub const SERIES: [&str; 5] = ["#13294B", "#5A7084", "#93A5B4", "#3B5368", "#7B8E9E"];
pub const BAND: &str = "#DCE4EA";
pub const CRITICAL: &str = "#B3261E";
pub const WARNING: &str = "#8A5A00";
pub const WARNING_FILL: &str = "#E9B949";
pub const NOTE: &str = "#164EB2";
/// Sequential scale for heatmaps, low to high.
pub const SEQUENTIAL: [&str; 5] = ["#FFFFFF", "#C9D6E0", "#8FA9BD", "#4F7391", "#16384F"];

pub const FONT_LABEL: &str =
    "'Barlow Condensed', Bahnschrift, 'DIN Alternate', 'DIN 2014', 'Barlow Semi Condensed', 'Roboto Condensed', 'Arial Narrow', sans-serif";
pub const FONT_BODY: &str =
    "'IBM Plex Sans', 'Segoe UI', Roboto, 'Helvetica Neue', Arial, sans-serif";

/// Colour for a severity; `Normal` is plain ink.
pub fn colour(severity: Severity) -> &'static str {
    match severity {
        Severity::Critical => CRITICAL,
        Severity::Warning => WARNING,
        Severity::Note => NOTE,
        Severity::Normal => INK,
    }
}

/// Word and shape that carry a severity without colour.
pub fn mark(severity: Severity) -> (&'static str, &'static str) {
    match severity {
        Severity::Critical => ("Critical", "\u{25C6}"),
        Severity::Warning => ("Warning", "\u{25B2}"),
        Severity::Note => ("Note", "\u{25A0}"),
        Severity::Normal => ("Normal", "\u{25CF}"),
    }
}
