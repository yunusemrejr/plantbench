//! Reading a plant CSV as text: encoding, delimiter, header row and rows.

use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;

/// Result type of the readers in this module.
pub(crate) type Result<T> = std::result::Result<T, TableError>;

/// Longest run of notes kept; the rest are summarised in one closing note.
const MAX_NOTES: usize = 50;

/// A problem that stops a file from being read, with the place it was found.
///
/// `line` and `column` are 1-based and 0 when the problem is not tied to a
/// place (for example "step must be positive"). `path` is empty for errors
/// that do not come from a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableError {
    pub path: String,
    pub line: usize,
    pub column: usize,
    /// What the reader needed.
    pub expected: String,
    /// What it got instead.
    pub found: String,
}

impl TableError {
    pub(crate) fn new(
        path: &str,
        line: usize,
        column: usize,
        expected: impl Into<String>,
        found: impl Into<String>,
    ) -> Self {
        Self {
            path: path.to_string(),
            line,
            column,
            expected: expected.into(),
            found: found.into(),
        }
    }
}

impl fmt::Display for TableError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut place = self.path.clone();
        if self.line > 0 {
            if !place.is_empty() {
                place.push_str(", ");
            }
            place.push_str(&format!("line {}", self.line));
            if self.column > 0 {
                place.push_str(&format!(", column {}", self.column));
            }
        }
        if place.is_empty() {
            write!(f, "expected {}, found {}", self.expected, self.found)
        } else {
            write!(
                f,
                "{place}: expected {}, found {}",
                self.expected, self.found
            )
        }
    }
}

impl std::error::Error for TableError {}

/// Collects plain-English notes and keeps the list short on a bad file.
pub(crate) struct Notes {
    items: Vec<String>,
    dropped: usize,
}

impl Notes {
    pub(crate) fn new() -> Self {
        Self {
            items: Vec::new(),
            dropped: 0,
        }
    }

    pub(crate) fn add(&mut self, note: impl Into<String>) {
        if self.items.len() < MAX_NOTES {
            self.items.push(note.into());
        } else {
            self.dropped += 1;
        }
    }

    pub(crate) fn add_all(&mut self, notes: &[String]) {
        for note in notes {
            self.add(note.clone());
        }
    }

    pub(crate) fn finish(mut self) -> Vec<String> {
        if self.dropped > 0 {
            self.items
                .push(format!("{} more notes not listed", self.dropped));
        }
        self.items
    }
}

/// Which character separates the fields of a row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Delimiter {
    Comma,
    Semicolon,
    Tab,
    Pipe,
}

impl Delimiter {
    /// The delimiter as a character.
    pub fn as_char(self) -> char {
        match self {
            Self::Comma => ',',
            Self::Semicolon => ';',
            Self::Tab => '\t',
            Self::Pipe => '|',
        }
    }
}

/// How the bytes of a file map to text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encoding {
    Utf8,
    /// Windows-1252, the fallback when bytes are not valid UTF-8.
    Cp1252,
    Utf16Le,
    Utf16Be,
}

/// Which character marks the decimal point in numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decimal {
    Dot,
    Comma,
}

/// Settings for [`read_raw`]. Every field left at its default is detected.
#[derive(Debug, Clone, Default)]
pub struct RawOptions {
    /// Physical lines to ignore at the top of the file, counted before
    /// anything else. Junk lines above the header are skipped without this.
    pub skip_rows: usize,
    /// Force the delimiter instead of sniffing it.
    pub delimiter: Option<Delimiter>,
    /// Force the encoding instead of detecting it.
    pub encoding: Option<Encoding>,
    /// Force the decimal mark instead of detecting it from the data.
    pub decimal: Option<Decimal>,
}

/// A table as text: header, rows and what the reader decided on the way.
#[derive(Debug, Clone)]
pub struct Raw {
    /// Column names, trimmed. Empty names become `column N`; repeated names
    /// get ` (2)`, ` (3)` appended so every name is unique.
    pub headers: Vec<String>,
    /// Data rows. Every row has exactly `headers.len()` cells.
    pub rows: Vec<Vec<String>>,
    /// Physical line number (1-based) in the file of each row in `rows`.
    pub row_lines: Vec<usize>,
    pub delimiter: Delimiter,
    pub encoding: Encoding,
    pub decimal: Decimal,
    /// Plain-English remarks: junk lines above the header, rows with the
    /// wrong number of fields, unreadable quoting.
    pub notes: Vec<String>,
}

/// Read a delimited text file into a [`Raw`] table.
///
/// Detects UTF-8 (with or without a BOM), UTF-16 LE and BE, and falls back
/// to Windows-1252; sniffs comma, semicolon, tab or pipe; skips junk lines
/// above the header; and reads numbers' decimal mark from the data. A
/// header-only file gives a table with no rows. An empty file, a binary
/// file or a file with no readable header is a [`TableError`]. Never panics.
///
/// ```no_run
/// use plantbench::table::{read_raw, RawOptions};
/// let raw = read_raw("export.csv", &RawOptions::default())?;
/// println!("{} columns, {} rows", raw.headers.len(), raw.rows.len());
/// # Ok::<(), plantbench::table::TableError>(())
/// ```
pub fn read_raw(path: impl AsRef<Path>, opts: &RawOptions) -> std::result::Result<Raw, TableError> {
    let path = path.as_ref();
    let label = path.display().to_string();
    let bytes = std::fs::read(path)
        .map_err(|e| TableError::new(&label, 0, 0, "a readable file", e.to_string()))?;
    raw_from_bytes(&label, &bytes, opts)
}

pub(crate) fn raw_from_bytes(label: &str, bytes: &[u8], opts: &RawOptions) -> Result<Raw> {
    if bytes.is_empty() {
        return Err(TableError::new(
            label,
            1,
            1,
            "a header line",
            "an empty file",
        ));
    }
    let encoding = opts.encoding.unwrap_or_else(|| detect_encoding(bytes));
    let utf16 = matches!(encoding, Encoding::Utf16Le | Encoding::Utf16Be);
    if !utf16 && bytes.iter().take(8192).any(|&b| b == 0) {
        return Err(TableError::new(
            label,
            1,
            1,
            "a text file (CSV)",
            "binary data (the file contains NUL bytes)",
        ));
    }
    let text = decode(bytes, encoding);

    // Legacy loggers sometimes use bare CR. Keep physical row numbers for CRLF.
    let eol = if text.contains('\n') { '\n' } else { '\r' };
    let lines: Vec<(usize, &str)> = text
        .split(eol)
        .enumerate()
        .map(|(i, l)| (i + 1, l.trim_end_matches('\r')))
        .filter(|(n, l)| *n > opts.skip_rows && !l.trim().is_empty())
        .collect();
    if lines.is_empty() {
        return Err(TableError::new(
            label,
            1,
            1,
            "a header line",
            "no text lines",
        ));
    }

    // Excel can put a delimiter directive before the actual header. Never
    // infer it from data rows, and let explicit caller options take priority.
    let directive = lines.first().and_then(|(_, line)| {
        let (key, value) = line.split_once('=')?;
        if !key.trim().eq_ignore_ascii_case("sep") {
            return None;
        }
        match value {
            "," => Some(Delimiter::Comma),
            ";" => Some(Delimiter::Semicolon),
            "\t" => Some(Delimiter::Tab),
            "|" => Some(Delimiter::Pipe),
            _ => None,
        }
    });
    let lines = &lines[usize::from(directive.is_some())..];
    let delimiter = opts.delimiter.or(directive).unwrap_or_else(|| {
        let sample: Vec<&str> = lines.iter().take(50).map(|(_, l)| *l).collect();
        sniff_delimiter(&sample)
    });
    let dch = delimiter.as_char();
    let parsed: Vec<(usize, &str, Option<Vec<String>>)> = lines
        .iter()
        .map(|&(n, l)| (n, l, split_record(l, dch)))
        .filter(|(_, _, f)| f.as_ref().is_none_or(|f| f.iter().any(|c| !c.is_empty())))
        .collect();

    if parsed.is_empty() {
        return Err(TableError::new(
            label,
            1,
            1,
            "a header line",
            "only empty cells",
        ));
    }
    let header_idx = find_header(&parsed).ok_or_else(|| {
        let (n, l, _) = &parsed[0];
        TableError::new(
            label,
            *n,
            1,
            "a header line",
            format!("an unreadable line: {}", clip(l)),
        )
    })?;

    let mut notes = Notes::new();
    for (n, l, _) in &parsed[..header_idx] {
        notes.add(format!("line {n}: skipped above the header: {}", clip(l)));
    }
    let mut records = parsed.into_iter().skip(header_idx);
    let (header_line, _, header_fields) = records.next().expect("header index was selected");
    let headers = clean_headers(header_fields.unwrap_or_default());
    let width = headers.len();

    let mut rows = Vec::with_capacity(records.len());
    let mut row_lines = Vec::with_capacity(records.len());
    for (n, l, fields) in records {
        let Some(mut fields) = fields else {
            notes.add(format!(
                "line {n}: skipped, a quoted value is not closed: {}",
                clip(l)
            ));
            continue;
        };
        if fields.len() != width {
            let only_empty_extra =
                fields.len() > width && fields[width..].iter().all(String::is_empty);
            if !only_empty_extra {
                notes.add(format!(
                    "line {n}: {} fields where the header at line {header_line} has {width}; {}",
                    fields.len(),
                    if fields.len() < width {
                        "missing cells left empty"
                    } else {
                        "extra cells dropped"
                    }
                ));
            }
            fields.resize(width, String::new());
        }
        rows.push(fields);
        row_lines.push(n);
    }

    let decimal = opts
        .decimal
        .unwrap_or_else(|| sniff_decimal(&rows, delimiter));
    Ok(Raw {
        headers,
        rows,
        row_lines,
        delimiter,
        encoding,
        decimal,
        notes: notes.finish(),
    })
}

/// Index of the header among the parsed lines: the first line with the field
/// count that most lines share (earliest on a tie), so a few junk lines above
/// the table do not become the header.
fn find_header(parsed: &[(usize, &str, Option<Vec<String>>)]) -> Option<usize> {
    // field count -> (lines with that count, index of the first such line)
    let mut seen: BTreeMap<usize, (usize, usize)> = BTreeMap::new();
    for (i, (_, _, fields)) in parsed.iter().enumerate() {
        if let Some(f) = fields {
            if f.len() >= 2 {
                seen.entry(f.len()).or_insert((0, i)).0 += 1;
            }
        }
    }
    let best = seen
        .values()
        .max_by_key(|&&(count, first)| (count, std::cmp::Reverse(first)))
        .map(|&(_, first)| first);
    best.or_else(|| parsed.iter().position(|(_, _, f)| f.is_some()))
}

fn clean_headers(fields: Vec<String>) -> Vec<String> {
    // Reserve explicit names so an added suffix never hides a real signal.
    let mut used: std::collections::BTreeSet<_> = fields.iter().map(|s| s.to_lowercase()).collect();
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    let mut out = Vec::with_capacity(fields.len());
    for (i, name) in fields.into_iter().enumerate() {
        let base = if name.is_empty() {
            format!("column {}", i + 1)
        } else {
            name
        };
        let count = seen.entry(base.to_lowercase()).or_insert(0);
        *count += 1;
        if *count == 1 {
            used.insert(base.to_lowercase());
            out.push(base);
        } else {
            loop {
                let candidate = format!("{base} ({count})");
                if used.insert(candidate.to_lowercase()) {
                    out.push(candidate);
                    break;
                }
                *count += 1;
            }
        }
    }
    out
}

fn clip(s: &str) -> String {
    let mut out: String = s.chars().take(48).collect();
    if s.chars().count() > 48 {
        out.push_str("...");
    }
    out
}

// ----- decoding -------------------------------------------------------------

fn detect_encoding(bytes: &[u8]) -> Encoding {
    if bytes.starts_with(&[0xFF, 0xFE]) {
        return Encoding::Utf16Le;
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        return Encoding::Utf16Be;
    }
    // UTF-16 without a BOM: ASCII text has a zero byte next to every letter.
    let sample = &bytes[..bytes.len().min(512)];
    let pairs = sample.len() / 2;
    if pairs >= 4 {
        let zero_even = sample.iter().step_by(2).filter(|&&b| b == 0).count();
        let zero_odd = sample
            .iter()
            .skip(1)
            .step_by(2)
            .filter(|&&b| b == 0)
            .count();
        if zero_odd * 10 >= pairs * 7 && zero_even * 10 <= pairs {
            return Encoding::Utf16Le;
        }
        if zero_even * 10 >= pairs * 7 && zero_odd * 10 <= pairs {
            return Encoding::Utf16Be;
        }
    }
    if std::str::from_utf8(bytes).is_ok() {
        Encoding::Utf8
    } else {
        Encoding::Cp1252
    }
}

fn decode(bytes: &[u8], encoding: Encoding) -> String {
    match encoding {
        Encoding::Utf8 => {
            let body = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
            String::from_utf8_lossy(body).into_owned()
        }
        Encoding::Cp1252 => bytes.iter().map(|&b| cp1252_char(b)).collect(),
        Encoding::Utf16Le | Encoding::Utf16Be => {
            let le = encoding == Encoding::Utf16Le;
            let bom: &[u8] = if le { &[0xFF, 0xFE] } else { &[0xFE, 0xFF] };
            let body = bytes.strip_prefix(bom).unwrap_or(bytes);
            let units: Vec<u16> = body
                .chunks_exact(2)
                .map(|p| {
                    if le {
                        u16::from_le_bytes([p[0], p[1]])
                    } else {
                        u16::from_be_bytes([p[0], p[1]])
                    }
                })
                .collect();
            String::from_utf16_lossy(&units)
        }
    }
}

fn cp1252_char(b: u8) -> char {
    match b {
        0x80 => '\u{20AC}',
        0x82 => '\u{201A}',
        0x83 => '\u{0192}',
        0x84 => '\u{201E}',
        0x85 => '\u{2026}',
        0x86 => '\u{2020}',
        0x87 => '\u{2021}',
        0x88 => '\u{02C6}',
        0x89 => '\u{2030}',
        0x8A => '\u{0160}',
        0x8B => '\u{2039}',
        0x8C => '\u{0152}',
        0x8E => '\u{017D}',
        0x91 => '\u{2018}',
        0x92 => '\u{2019}',
        0x93 => '\u{201C}',
        0x94 => '\u{201D}',
        0x95 => '\u{2022}',
        0x96 => '\u{2013}',
        0x97 => '\u{2014}',
        0x98 => '\u{02DC}',
        0x99 => '\u{2122}',
        0x9A => '\u{0161}',
        0x9B => '\u{203A}',
        0x9C => '\u{0153}',
        0x9E => '\u{017E}',
        0x9F => '\u{0178}',
        0x81 | 0x8D | 0x8F | 0x90 | 0x9D => '\u{FFFD}',
        _ => char::from(b),
    }
}

// ----- delimiter, quoting, decimal mark -------------------------------------

/// Pick the delimiter that splits the most lines into the same number of
/// fields. Comma wins ties, then semicolon, tab, pipe.
fn sniff_delimiter(lines: &[&str]) -> Delimiter {
    let mut best = Delimiter::Comma;
    let mut best_score = 0usize;
    for d in [
        Delimiter::Comma,
        Delimiter::Semicolon,
        Delimiter::Tab,
        Delimiter::Pipe,
    ] {
        let mut freq: BTreeMap<usize, usize> = BTreeMap::new();
        for line in lines {
            *freq
                .entry(count_outside_quotes(line, d.as_char()))
                .or_insert(0) += 1;
        }
        let score = freq
            .iter()
            .filter(|(&delims, _)| delims > 0)
            .map(|(&delims, &lines_with)| lines_with * 100 + delims.min(99))
            .max()
            .unwrap_or(0);
        if score > best_score {
            best = d;
            best_score = score;
        }
    }
    best
}

fn count_outside_quotes(line: &str, delim: char) -> usize {
    let mut count = 0;
    let mut in_quotes = false;
    for c in line.chars() {
        if c == '"' {
            in_quotes = !in_quotes;
        } else if c == delim && !in_quotes {
            count += 1;
        }
    }
    count
}

/// Split one line into trimmed fields, honouring double quotes and `""`.
/// `None` when a quote is never closed or text follows a closing quote.
fn split_record(line: &str, delim: char) -> Option<Vec<String>> {
    let mut fields = Vec::new();
    let mut field = String::new();
    let mut chars = line.chars().peekable();
    let mut in_quotes = false;
    let mut closed = false;
    while let Some(c) = chars.next() {
        if in_quotes {
            if c != '"' {
                field.push(c);
            } else if chars.peek() == Some(&'"') {
                chars.next();
                field.push('"');
            } else {
                in_quotes = false;
                closed = true;
            }
        } else if c == '"' && field.trim().is_empty() && !closed {
            in_quotes = true;
            field.clear();
        } else if c == delim {
            fields.push(field.trim().to_string());
            field.clear();
            closed = false;
        } else {
            if closed && !c.is_whitespace() {
                return None;
            }
            field.push(c);
        }
    }
    if in_quotes {
        return None;
    }
    fields.push(field.trim().to_string());
    Some(fields)
}

/// Comma if more cells look like `12,5` than `12.5`; with a tie, comma only
/// when the delimiter is a semicolon (a comma cannot be both).
fn sniff_decimal(rows: &[Vec<String>], delimiter: Delimiter) -> Decimal {
    let (mut commas, mut dots) = (0usize, 0usize);
    for cell in rows.iter().take(64).flatten() {
        let b = cell.as_bytes();
        for i in 1..b.len().saturating_sub(1) {
            if b[i - 1].is_ascii_digit() && b[i + 1].is_ascii_digit() {
                match b[i] {
                    b',' => commas += 1,
                    b'.' => dots += 1,
                    _ => {}
                }
            }
        }
    }
    if commas > dots || (commas == dots && commas > 0 && delimiter == Delimiter::Semicolon) {
        Decimal::Comma
    } else {
        Decimal::Dot
    }
}

// ----- numbers --------------------------------------------------------------

/// Parse a number as plants write it.
///
/// `comma_decimal` says which mark is the decimal point: `true` reads `71,5`
/// and `1.234,5`, `false` reads `71.5` and `1,234.5`. The other mark is
/// accepted only as a thousands separator in proper groups of three digits,
/// so `1,5` read with a decimal dot is `None`, never 15. Spaces and
/// non-breaking spaces may also group thousands. Signs and exponents
/// (`1.5e-3`) are accepted. Empty text, `NA`, `N/A`, `NaN`, `inf` and any
/// other text give `None`: the result, when present, is always finite.
///
/// ```
/// use plantbench::table::parse_number;
/// assert_eq!(parse_number("71.5", false), Some(71.5));
/// assert_eq!(parse_number("1.234,5", true), Some(1234.5));
/// assert_eq!(parse_number("1,5", false), None);
/// assert_eq!(parse_number("NA", false), None);
/// ```
pub fn parse_number(s: &str, comma_decimal: bool) -> Option<f64> {
    let t = s.trim_matches(|c: char| c.is_whitespace() || c == '\u{00A0}' || c == '\u{202F}');
    let (negative, body) = match t.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, t.strip_prefix('+').unwrap_or(t)),
    };
    let (mantissa, exponent) = match body.find(['e', 'E']) {
        Some(i) => (&body[..i], Some(&body[i + 1..])),
        None => (body, None),
    };
    let (decimal, thousands) = if comma_decimal {
        (',', '.')
    } else {
        ('.', ',')
    };
    let (int_part, frac_part) = mantissa.split_once(decimal).unwrap_or((mantissa, ""));
    let digits = group_digits(int_part, thousands)?;
    if !frac_part.bytes().all(|b| b.is_ascii_digit()) || (digits.is_empty() && frac_part.is_empty())
    {
        return None;
    }
    let exponent = match exponent {
        None => "",
        Some(e) => {
            let unsigned = e.strip_prefix(['+', '-']).unwrap_or(e);
            if unsigned.is_empty() || !unsigned.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            e
        }
    };
    let mut text = String::with_capacity(t.len() + 2);
    if negative {
        text.push('-');
    }
    text.push_str(if digits.is_empty() { "0" } else { &digits });
    if !frac_part.is_empty() {
        text.push('.');
        text.push_str(frac_part);
    }
    if !exponent.is_empty() {
        text.push('e');
        text.push_str(exponent);
    }
    text.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// Digits of an integer part, with thousands separators removed only when
/// they form proper groups of three (`1,234,567`). `None` if malformed.
fn group_digits(int_part: &str, thousands: char) -> Option<String> {
    let normalised: String = int_part
        .chars()
        .map(|c| {
            if c == ' ' || c == '\u{00A0}' || c == '\u{202F}' {
                thousands
            } else {
                c
            }
        })
        .collect();
    if !normalised.contains(thousands) {
        return normalised
            .bytes()
            .all(|b| b.is_ascii_digit())
            .then_some(normalised);
    }
    let groups: Vec<&str> = normalised.split(thousands).collect();
    let first_ok = (1..=3).contains(&groups[0].len());
    let rest_ok = groups[1..].iter().all(|g| g.len() == 3);
    let digits_ok = groups.iter().all(|g| g.bytes().all(|b| b.is_ascii_digit()));
    (first_ok && rest_ok && digits_ok).then(|| groups.concat())
}

/// Cells that mean "no value" rather than "a value that is wrong".
pub(crate) fn is_missing_marker(s: &str) -> bool {
    let t = s.trim();
    t.is_empty()
        || [
            "na", "n/a", "#n/a", "nan", "null", "none", "-", "--", "---", "#value!",
        ]
        .iter()
        .any(|m| t.eq_ignore_ascii_case(m))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(text: &str) -> Result<Raw> {
        raw_from_bytes("test.csv", text.as_bytes(), &RawOptions::default())
    }

    #[test]
    fn numbers_with_either_decimal_mark() {
        assert_eq!(parse_number("12.5", false), Some(12.5));
        assert_eq!(parse_number("12,5", true), Some(12.5));
        assert_eq!(parse_number("1.234,5", true), Some(1234.5));
        assert_eq!(parse_number("1,234.5", false), Some(1234.5));
        assert_eq!(parse_number("1 234,5", true), Some(1234.5));
        assert_eq!(parse_number("-0,25", true), Some(-0.25));
        assert_eq!(parse_number("+3", false), Some(3.0));
        assert_eq!(parse_number(".5", false), Some(0.5));
        assert_eq!(parse_number("5.", false), Some(5.0));
        assert_eq!(parse_number("1.5e-3", false), Some(0.0015));
        assert_eq!(parse_number("1,5e3", true), Some(1500.0));
    }

    #[test]
    fn numbers_never_guess_wrongly() {
        for bad in [
            "", " ", "NA", "N/A", "NaN", "inf", "-inf", "abc", "1,5", "1.2.3", "--1", "e5", "1e",
            "+", "-", ".", "1,23,456", "1 2",
        ] {
            assert_eq!(parse_number(bad, false), None, "{bad:?} with a decimal dot");
        }
        assert_eq!(parse_number("1.5", true), None);
        assert_eq!(parse_number("1e999", false), None);
    }

    #[test]
    fn splits_quoted_fields() {
        assert_eq!(
            split_record(r#"a,"b,c",d"#, ',').unwrap(),
            vec!["a", "b,c", "d"]
        );
        assert_eq!(
            split_record(r#""say ""hi""",x"#, ',').unwrap(),
            vec![r#"say "hi""#, "x"]
        );
        assert!(split_record(r#"a,"open"#, ',').is_none());
        assert!(split_record(r#""a"b,c"#, ',').is_none());
    }

    #[test]
    fn excel_directive_cr_and_empty_record_regressions() {
        let data = raw("SEP=;\rtime;flow\r0;1,25\r1;2,5\r").unwrap();
        assert_eq!(data.headers, ["time", "flow"]);
        assert_eq!(data.row_lines, [3, 4]);
        assert_eq!(data.decimal, Decimal::Comma);
        for input in [",,,\n,,", "sep=;", "sep=;\n;;;\n", "\"\",\"\""] {
            assert!(raw(input).is_err(), "{input}");
        }
        assert_eq!(
            raw("a,A,a (2),a\n").unwrap().headers,
            ["a", "A (3)", "a (2)", "a (4)"]
        );
    }

    #[test]
    fn sniffs_each_delimiter() {
        for (d, ch) in [
            (Delimiter::Comma, ','),
            (Delimiter::Semicolon, ';'),
            (Delimiter::Tab, '\t'),
            (Delimiter::Pipe, '|'),
        ] {
            let text = format!("a{ch}b{ch}c\n1{ch}2{ch}3\n4{ch}5{ch}6\n");
            assert_eq!(raw(&text).unwrap().delimiter, d);
        }
        assert_eq!(raw("only\n1\n2\n").unwrap().delimiter, Delimiter::Comma);
    }

    #[test]
    fn skips_junk_above_the_header_even_with_commas() {
        let text = "Plant export, v3\nexported 2024-03-06\n\ntime,a,b\n1,2,3\n4,5,6\n7,8,9\n";
        let r = raw(text).unwrap();
        assert_eq!(r.headers, vec!["time", "a", "b"]);
        assert_eq!(r.rows.len(), 3);
        assert_eq!(r.row_lines, vec![5, 6, 7]);
        assert_eq!(r.notes.len(), 2);
        assert!(r.notes[0].starts_with("line 1: skipped above the header"));
    }

    #[test]
    fn ragged_rows_are_padded_and_noted() {
        let r = raw("t,a,b\n1,2,3\n2,5\n3,6,7,8,9\n4,1,1,,\n").unwrap();
        assert_eq!(r.rows.len(), 4);
        assert_eq!(r.rows[1], vec!["2", "5", ""]);
        assert_eq!(r.rows[2], vec!["3", "6", "7"]);
        assert_eq!(r.notes.len(), 2, "{:?}", r.notes);
    }

    #[test]
    fn header_names_are_made_unique() {
        let r = raw("a,,A\n1,2,3\n").unwrap();
        assert_eq!(r.headers, vec!["a", "column 2", "A (2)"]);
    }

    #[test]
    fn empty_header_only_and_binary_inputs() {
        assert!(raw("").is_err());
        assert!(raw("\n\n  \n").is_err());
        let r = raw("a,b\n").unwrap();
        assert_eq!((r.headers.len(), r.rows.len()), (2, 0));
        let e = raw_from_bytes(
            "x.bin",
            &[1, 2, 0, 3, 0xFF, 0xFE, 0, 0],
            &RawOptions::default(),
        )
        .unwrap_err();
        assert!(e.found.contains("binary"), "{e}");
    }

    #[test]
    fn utf16_without_bom_is_detected() {
        let mut bytes = Vec::new();
        for u in "a,b\n1,2\n".encode_utf16() {
            bytes.extend_from_slice(&u.to_le_bytes());
        }
        let r = raw_from_bytes("x.csv", &bytes, &RawOptions::default()).unwrap();
        assert_eq!(r.encoding, Encoding::Utf16Le);
        assert_eq!(r.rows, vec![vec!["1", "2"]]);
    }

    #[test]
    fn error_text_names_file_line_and_column() {
        let e = TableError::new("a.csv", 3, 2, "a number", "\"x\"");
        assert_eq!(
            e.to_string(),
            "a.csv, line 3, column 2: expected a number, found \"x\""
        );
        let e = TableError::new("", 0, 0, "a positive step", "0");
        assert_eq!(e.to_string(), "expected a positive step, found 0");
    }
}
