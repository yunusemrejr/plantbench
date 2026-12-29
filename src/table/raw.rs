//! Reading a plant CSV as text: encoding, delimiter, header row and rows.

use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;

/// Result type of the readers in this module.
pub(crate) type Result<T> = std::result::Result<T, TableError>;

/// Longest run of notes kept; the rest are summarised in one closing note.
const MAX_NOTES: usize = 50;
/// Most lines one quoted value may continue over. A quote that is still open
/// after that is damage, and must not swallow the rest of the file.
const MAX_JOINED_LINES: usize = 64;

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
    read_grid(path.as_ref(), opts).map(Grid::into_raw)
}

/// Read a file into a [`Grid`], the compact form [`Raw`] is made from.
pub(crate) fn read_grid(path: &Path, opts: &RawOptions) -> Result<Grid> {
    let label = path.display().to_string();
    let bytes = std::fs::read(path)
        .map_err(|e| TableError::new(&label, 0, 0, "a readable file", e.to_string()))?;
    grid_from_bytes(&label, bytes, opts)
}

/// Where one cell is: a byte range counted from the start of its row, or, when
/// `len` is [`REWRITTEN`], an index into [`Grid::rewritten`].
#[derive(Clone, Copy)]
struct Span {
    start: u32,
    len: u32,
}

const REWRITTEN: u32 = u32::MAX;

/// One record of the file. It can cover several lines.
struct Record {
    /// Byte offset of its first line in the text.
    start: usize,
    /// Physical line number (1-based) of that line.
    line: usize,
    /// Index of its first cell.
    cell: usize,
    /// Number of cells, or `None` when the quoting cannot be read.
    count: Option<u32>,
}

/// A table as text, holding the file once and eight bytes per cell. A `String`
/// per cell would cost 24 bytes before its text, and an allocation.
pub(crate) struct Grid {
    text: String,
    pub(crate) headers: Vec<String>,
    cells: Vec<Span>,
    /// Cells whose value is not a slice of the text: `""` stands for one quote.
    rewritten: Vec<String>,
    rows: Vec<Record>,
    delimiter: Delimiter,
    encoding: Encoding,
    pub(crate) decimal: Decimal,
    pub(crate) notes: Vec<String>,
}

impl Grid {
    /// Number of data rows.
    pub(crate) fn height(&self) -> usize {
        self.rows.len()
    }

    /// The cell's text; empty where a short row has no such cell.
    pub(crate) fn cell(&self, row: usize, column: usize) -> &str {
        let row = &self.rows[row];
        if column >= row.count.unwrap_or(0) as usize {
            return "";
        }
        span_text(
            &self.text,
            &self.rewritten,
            row.start,
            self.cells[row.cell + column],
        )
    }

    /// Physical line number of a data row.
    pub(crate) fn line(&self, row: usize) -> usize {
        self.rows[row].line
    }

    fn into_raw(self) -> Raw {
        let width = self.headers.len();
        let rows = (0..self.height())
            .map(|r| (0..width).map(|c| self.cell(r, c).to_string()).collect())
            .collect();
        Raw {
            rows,
            row_lines: self.rows.iter().map(|r| r.line).collect(),
            headers: self.headers,
            delimiter: self.delimiter,
            encoding: self.encoding,
            decimal: self.decimal,
            notes: self.notes,
        }
    }
}

fn span_text<'a>(text: &'a str, rewritten: &'a [String], base: usize, span: Span) -> &'a str {
    let start = span.start as usize;
    if span.len == REWRITTEN {
        &rewritten[start]
    } else {
        &text[base + start..base + start + span.len as usize]
    }
}

#[cfg(test)]
fn raw_from_bytes(label: &str, bytes: &[u8], opts: &RawOptions) -> Result<Raw> {
    grid_from_bytes(label, bytes.to_vec(), opts).map(Grid::into_raw)
}

pub(crate) fn grid_from_bytes(label: &str, bytes: Vec<u8>, opts: &RawOptions) -> Result<Grid> {
    let no_header = |found: &str| TableError::new(label, 1, 1, "a header line", found);
    if bytes.is_empty() {
        return Err(no_header("an empty file"));
    }
    let encoding = opts.encoding.unwrap_or_else(|| detect_encoding(&bytes));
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
    let eol = if text.contains('\n') { b'\n' } else { b'\r' };
    let lines = Lines {
        text: &text,
        eol,
        at: 0,
        number: 0,
    };
    let mut lines = lines.filter(|l| l.number > opts.skip_rows && !l.text(&text).trim().is_empty());
    let sample: Vec<Line> = lines.by_ref().take(51).collect();
    let Some(&first) = sample.first() else {
        return Err(no_header("no text lines"));
    };

    // Excel can put a delimiter directive before the actual header. Never
    // infer it from data rows, and let explicit caller options take priority.
    let directive = delimiter_directive(first.text(&text));
    let skip = usize::from(directive.is_some());
    let delimiter = opts.delimiter.or(directive).unwrap_or_else(|| {
        let sample: Vec<&str> = sample.iter().take(50).map(|l| l.text(&text)).collect();
        sniff_delimiter(&sample)
    });

    let mut parser = Parser {
        text: &text,
        eol,
        delimiter: delimiter.as_char() as u8,
        cells: Vec::new(),
        rewritten: Vec::new(),
        records: Vec::new(),
        joined: Vec::new(),
    };
    // Every cell ends at a delimiter or a line end, so this is enough.
    let ends = text
        .bytes()
        .filter(|&b| b == parser.delimiter || b == eol)
        .count();
    parser.cells.reserve_exact(ends + 1);
    if let Some(line) = parser.run(sample.into_iter().skip(skip).chain(lines)) {
        return Err(TableError::new(
            label,
            line,
            1,
            "lines shorter than 4 GB",
            "a longer one",
        ));
    }
    let Parser {
        cells,
        rewritten,
        mut records,
        joined,
        ..
    } = parser;
    if records.is_empty() {
        return Err(no_header("only empty cells"));
    }

    let line_text = |r: &Record| {
        let rest = &text[r.start..];
        let line = rest.split(char::from(eol)).next().unwrap_or(rest);
        clip(line.trim_end_matches('\r'))
    };
    let header = find_header(&records).ok_or_else(|| {
        let r = &records[0];
        TableError::new(
            label,
            r.line,
            1,
            "a header line",
            format!("an unreadable line: {}", line_text(r)),
        )
    })?;

    let mut notes = Notes::new();
    for r in &records[..header] {
        notes.add(format!(
            "line {}: skipped above the header: {}",
            r.line,
            line_text(r)
        ));
    }
    let header_line = records[header].line;
    let names = {
        let r = &records[header];
        let span = |i: usize| span_text(&text, &rewritten, r.start, cells[r.cell + i]);
        (0..r.count.unwrap_or(0) as usize)
            .map(|i| one_line(span(i), eol))
            .collect()
    };
    let headers = clean_headers(names);
    let width = headers.len();
    records.drain(..=header);

    let joined: Vec<usize> = joined.into_iter().filter(|&l| l > header_line).collect();
    if let Some(first) = joined.first() {
        notes.add(format!(
            "records with a line break inside a quoted value: {} (first at line {first}); each read as one row",
            joined.len()
        ));
    }
    records.retain(|r| {
        let Some(count) = r.count else {
            notes.add(format!(
                "line {}: skipped, a quoted value is not closed: {}",
                r.line,
                line_text(r)
            ));
            return false;
        };
        let count = count as usize;
        let extra_is_empty = || {
            (width..count)
                .all(|i| span_text(&text, &rewritten, r.start, cells[r.cell + i]).is_empty())
        };
        if count < width || (count > width && !extra_is_empty()) {
            notes.add(format!(
                "line {}: {count} fields where the header at line {header_line} has {width}; {}",
                r.line,
                if count < width {
                    "missing cells left empty"
                } else {
                    "extra cells dropped"
                }
            ));
        }
        true
    });

    let mut grid = Grid {
        text,
        headers,
        cells,
        rewritten,
        rows: records,
        delimiter,
        encoding,
        decimal: Decimal::Dot,
        notes: notes.finish(),
    };
    grid.decimal = opts.decimal.unwrap_or_else(|| sniff_decimal(&grid));
    Ok(grid)
}

/// The delimiter named by a first line such as `sep=;`.
fn delimiter_directive(line: &str) -> Option<Delimiter> {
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
}

/// Index of the header among the records: the first one with the field count
/// that most of them share (earliest on a tie), so a few junk lines above the
/// table do not become the header.
fn find_header(records: &[Record]) -> Option<usize> {
    // field count -> (records with that count, index of the first of them)
    let mut seen: BTreeMap<u32, (usize, usize)> = BTreeMap::new();
    for (i, r) in records.iter().enumerate() {
        if let Some(count) = r.count.filter(|&c| c >= 2) {
            seen.entry(count).or_insert((0, i)).0 += 1;
        }
    }
    let best = seen
        .values()
        .max_by_key(|&&(count, first)| (count, std::cmp::Reverse(first)))
        .map(|&(_, first)| first);
    best.or_else(|| records.iter().position(|r| r.count.is_some()))
}

/// A header written over several lines in its cell, on one line.
fn one_line(name: &str, eol: u8) -> String {
    let lines: Vec<&str> = name.split(char::from(eol)).map(str::trim).collect();
    lines.join(" ")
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

fn decode(mut bytes: Vec<u8>, encoding: Encoding) -> String {
    match encoding {
        Encoding::Utf8 => {
            if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
                bytes.drain(..3);
            }
            // The usual case keeps the buffer instead of copying the file.
            String::from_utf8(bytes)
                .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
        }
        Encoding::Cp1252 => bytes.iter().map(|&b| cp1252_char(b)).collect(),
        Encoding::Utf16Le | Encoding::Utf16Be => {
            let le = encoding == Encoding::Utf16Le;
            let bom: &[u8] = if le { &[0xFF, 0xFE] } else { &[0xFE, 0xFF] };
            let body = bytes.strip_prefix(bom).unwrap_or(&bytes);
            let units = body.chunks_exact(2).map(|p| {
                if le {
                    u16::from_le_bytes([p[0], p[1]])
                } else {
                    u16::from_be_bytes([p[0], p[1]])
                }
            });
            char::decode_utf16(units)
                .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
                .collect()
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

/// One physical line, without its line end.
#[derive(Clone, Copy)]
struct Line {
    start: usize,
    end: usize,
    /// 1-based.
    number: usize,
}

impl Line {
    fn text(self, text: &str) -> &str {
        text[self.start..self.end].trim_end_matches('\r')
    }
}

struct Lines<'a> {
    text: &'a str,
    eol: u8,
    at: usize,
    number: usize,
}

impl Iterator for Lines<'_> {
    type Item = Line;

    fn next(&mut self) -> Option<Line> {
        let rest = self.text.as_bytes().get(self.at..)?;
        let start = self.at;
        let end = rest
            .iter()
            .position(|&b| b == self.eol)
            .map_or(self.text.len(), |i| start + i);
        self.at = end + 1;
        self.number += 1;
        Some(Line {
            start,
            end,
            number: self.number,
        })
    }
}

/// How reading the fields of one record ended.
enum Split {
    /// All fields read. `end` is the byte after the record's last line.
    Closed { end: usize },
    /// The end of the last line was reached inside quotes.
    Open,
    /// Text follows a closing quote.
    Broken,
}

/// Turns lines into records and cells.
struct Parser<'a> {
    text: &'a str,
    eol: u8,
    delimiter: u8,
    cells: Vec<Span>,
    rewritten: Vec<String>,
    records: Vec<Record>,
    /// First line of each record that covers several.
    joined: Vec<usize>,
}

impl Parser<'_> {
    /// Read every line. Returns the number of a line too long to address.
    fn run(&mut self, lines: impl Iterator<Item = Line>) -> Option<usize> {
        // Lines up to this byte were taken into a record that spans lines.
        let mut taken = 0;
        for line in lines {
            if line.start < taken {
                continue;
            }
            if line.end - line.start >= REWRITTEN as usize {
                return Some(line.number);
            }
            let (cell, spare) = (self.cells.len(), self.rewritten.len());
            let mut split = self.fields(line, line.end);
            if matches!(split, Split::Open) {
                // The cells read so far stand before the open quote.
                let before = self.cells.len() - cell;
                self.undo(cell, spare);
                split = self.join(line, before);
                if let Split::Closed { end } = split {
                    taken = end;
                }
            }
            let count = match split {
                Split::Closed { .. } => Some((self.cells.len() - cell) as u32),
                Split::Open | Split::Broken => {
                    self.undo(cell, spare);
                    None
                }
            };
            let empty = |&s: &Span| span_text(self.text, &self.rewritten, line.start, s).is_empty();
            if count.is_some() && self.cells[cell..].iter().all(empty) {
                self.undo(cell, spare);
                continue;
            }
            self.records.push(Record {
                start: line.start,
                line: line.number,
                cell,
                count,
            });
        }
        None
    }

    fn undo(&mut self, cells: usize, rewritten: usize) {
        self.cells.truncate(cells);
        self.rewritten.truncate(rewritten);
    }

    /// Read a record whose quoted value runs past the end of `line`.
    ///
    /// A stray quote looks the same at first, and joining on it would hide
    /// rows. So the lines are joined only if the quote closes, no line it runs
    /// over could be a record of its own, and the result has as many fields as
    /// a neighbour. Otherwise `line` alone is reported as damaged. `before` is
    /// the number of cells in front of the open quote.
    fn join(&mut self, line: Line, before: usize) -> Split {
        let mut following = Lines {
            text: self.text,
            eol: self.eol,
            at: line.end + 1,
            number: line.number,
        };
        let limit = following
            .by_ref()
            .take(MAX_JOINED_LINES)
            .last()
            .map_or(line.end, |l| l.end);
        if limit - line.start >= REWRITTEN as usize {
            return Split::Open;
        }
        let cell = self.cells.len();
        let Split::Closed { end } = self.fields(line, limit) else {
            return Split::Open;
        };
        let count = self.cells.len() - cell;
        let forms: Vec<Form> = self.cells[cell..cell + before]
            .iter()
            .map(|&s| Form::of(span_text(self.text, &self.rewritten, line.start, s)))
            .collect();

        let mut next = None;
        for l in (Lines {
            text: self.text,
            eol: self.eol,
            at: line.end + 1,
            number: line.number,
        }) {
            let text = l.text(self.text);
            if l.start >= end {
                if text.trim().is_empty() {
                    continue;
                }
                next = Some(l);
                break;
            }
            let fields: Vec<Form> = text
                .split(char::from(self.delimiter))
                .map(Form::of)
                .collect();
            // With the quote in the first cell, the line that closes it holds
            // all the other cells and has to look complete.
            let whole = fields.len() >= count && !(before == 0 && l.end >= end);
            if could_be_record(&forms, &fields, whole) {
                return Split::Open;
            }
        }
        let previous = self.records.iter().rev().find_map(|r| r.count);
        let following = next.and_then(|l| {
            let (cells, spare) = (self.cells.len(), self.rewritten.len());
            let split = self.fields(l, l.end);
            let count = (self.cells.len() - cells) as u32;
            self.undo(cells, spare);
            matches!(split, Split::Closed { .. }).then_some(count)
        });
        let fits = |n: Option<u32>| n == Some(count as u32);
        if (previous.is_some() || following.is_some()) && !fits(previous) && !fits(following) {
            return Split::Open;
        }
        self.joined.push(line.number);
        Split::Closed { end }
    }

    /// Append the trimmed fields of the record starting at `line`, honouring
    /// double quotes and `""`. Quoted text may continue up to byte `limit`.
    fn fields(&mut self, line: Line, limit: usize) -> Split {
        let bytes = self.text.as_bytes();
        let base = line.start;
        let mut at = base;
        loop {
            // An unquoted field ends at the delimiter or the end of its line.
            let from = at;
            let mut quote = None;
            while at < limit {
                let b = bytes[at];
                if b == self.delimiter || b == self.eol {
                    break;
                }
                if b == b'"' && self.text[from..at].trim().is_empty() {
                    quote = Some(at + 1);
                    break;
                }
                at += 1;
            }
            if let Some(open) = quote {
                let mut doubled = false;
                at = open;
                let close = loop {
                    match bytes[at..limit].iter().position(|&b| b == b'"') {
                        None => return Split::Open,
                        Some(i) if bytes[at + i + 1..limit].first() == Some(&b'"') => {
                            doubled = true;
                            at += i + 2;
                        }
                        Some(i) => break at + i,
                    }
                };
                at = close + 1;
                while at < limit && bytes[at] != self.delimiter && bytes[at] != self.eol {
                    at += 1;
                }
                if !self.text[close + 1..at].trim().is_empty() {
                    return Split::Broken;
                }
                // Only quoted text can hold a line end or a doubled quote.
                let line_end = self.text[open..close].contains("\r\n");
                self.push(base, open, close, doubled || line_end);
            } else {
                self.push(base, from, at, false);
            }
            if at >= limit || bytes[at] == self.eol {
                return Split::Closed { end: at };
            }
            at += 1;
        }
    }

    /// Store the cell `text[from..to]`, trimmed. `rewrite` when its value is
    /// not what the file spells: `""` is one quote and CRLF one line break.
    fn push(&mut self, base: usize, from: usize, to: usize, rewrite: bool) {
        let raw = &self.text[from..to];
        let value = raw.trim();
        if rewrite {
            let value = value.replace("\"\"", "\"").replace("\r\n", "\n");
            self.cells.push(Span {
                start: self.rewritten.len() as u32,
                len: REWRITTEN,
            });
            self.rewritten.push(value.trim().to_string());
            return;
        }
        let start = from + (raw.len() - raw.trim_start().len());
        self.cells.push(Span {
            start: (start - base) as u32,
            len: value.len() as u32,
        });
    }
}

/// What a cell looks like, to tell a record from the text of a comment.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Form {
    Missing,
    Number,
    /// A date or a time of day: starts with a digit, has two separators.
    Stamp,
    Text,
}

impl Form {
    fn of(field: &str) -> Self {
        let field = field.trim().trim_matches('"');
        if is_missing_marker(field) {
            return Self::Missing;
        }
        if parse_number(field, false).is_some() || parse_number(field, true).is_some() {
            return Self::Number;
        }
        let separators = field.matches([':', '/', '.', '-']).count();
        if field.starts_with(|c: char| c.is_ascii_digit()) && separators >= 2 {
            Self::Stamp
        } else {
            Self::Text
        }
    }
}

/// Whether a line inside a quoted value could be a record of the same table.
/// `forms` are the cells before the quote and `fields` those of the line;
/// `whole` says that the line has all the fields of a record. In doubt the
/// answer is yes: one row is then skipped with a note, instead of several
/// being lost inside a comment.
fn could_be_record(forms: &[Form], fields: &[Form], whole: bool) -> bool {
    let mut pairs = forms.iter().zip(fields);
    if pairs.clone().any(|p| p == (&Form::Stamp, &Form::Stamp)) {
        return true;
    }
    let alike = pairs.all(|(own, other)| {
        own == other || matches!(own, Form::Missing | Form::Text) || *other == Form::Missing
    });
    let numbers = forms
        .iter()
        .zip(fields)
        .any(|p| p == (&Form::Number, &Form::Number));
    alike && fields.len() >= forms.len() && (whole || numbers)
}

/// Comma if more cells look like `12,5` than `12.5`; with a tie, comma only
/// when the delimiter is a semicolon (a comma cannot be both).
fn sniff_decimal(grid: &Grid) -> Decimal {
    let (mut commas, mut dots) = (0usize, 0usize);
    let width = grid.headers.len();
    let cells = (0..grid.height().min(64)).flat_map(|r| (0..width).map(move |c| (r, c)));
    for (row, column) in cells {
        let b = grid.cell(row, column).as_bytes();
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
    if commas > dots || (commas == dots && commas > 0 && grid.delimiter == Delimiter::Semicolon) {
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
    if let Some(v) = parse_plain(s, comma_decimal) {
        return Some(v);
    }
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

/// A number of only digits, one decimal mark and a sign, which nearly every
/// cell of an export is. `None` means "not that simple", not "no number".
fn parse_plain(s: &str, comma_decimal: bool) -> Option<f64> {
    let mark = if comma_decimal { b',' } else { b'.' };
    let mut buffer = [0u8; 32];
    let text = buffer.get_mut(..s.len())?;
    let mut marks = 0;
    let mut digits = 0;
    for (i, (to, b)) in text.iter_mut().zip(s.bytes()).enumerate() {
        *to = match b {
            b'0'..=b'9' => {
                digits += 1;
                b
            }
            b'-' | b'+' if i == 0 => b,
            _ if b == mark && marks == 0 => {
                marks = 1;
                b'.'
            }
            _ => return None,
        };
    }
    if digits == 0 {
        return None;
    }
    std::str::from_utf8(text).ok()?.parse().ok()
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
    if t.starts_with(|c: char| c.is_ascii_digit()) {
        return false;
    }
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

    fn split_record(line: &str, delimiter: char) -> Option<Vec<String>> {
        let mut parser = Parser {
            text: line,
            eol: b'\n',
            delimiter: delimiter as u8,
            cells: Vec::new(),
            rewritten: Vec::new(),
            records: Vec::new(),
            joined: Vec::new(),
        };
        let whole = Line {
            start: 0,
            end: line.len(),
            number: 1,
        };
        let split = parser.fields(whole, line.len());
        let text = |&s: &Span| span_text(line, &parser.rewritten, 0, s).to_string();
        matches!(split, Split::Closed { .. }).then(|| parser.cells.iter().map(text).collect())
    }

    #[test]
    fn a_cell_costs_eight_bytes() {
        assert_eq!(std::mem::size_of::<Span>(), 8);
    }

    #[test]
    fn quoted_values_may_contain_line_breaks() {
        let data = raw("time,v,comment\r\n0,1,ok\r\n1,2,\"operator:\r\nvalve \"\"stuck\"\"\r\n\r\nreset, 5 min\"\r\n2,3,ok\r\n").unwrap();
        assert_eq!(data.rows.len(), 3);
        assert_eq!(
            data.rows[1][2],
            "operator:\nvalve \"stuck\"\n\nreset, 5 min"
        );
        assert_eq!(
            data.row_lines,
            [2, 3, 7],
            "physical lines are still counted"
        );
        assert_eq!(data.notes.len(), 1, "{:?}", data.notes);
        assert!(data.notes[0].contains("first at line 3"));
        // The header names a unit on its second line.
        let data = raw("time,\"Flow\n(m3/h)\"\n0,1\n1,2\n").unwrap();
        assert_eq!(data.headers, ["time", "Flow (m3/h)"]);
        assert_eq!((data.rows.len(), data.notes.len()), (2, 0));
        // Bare CR line ends, and a last record without one.
        let data = raw("time;c\r0;\"a\rb\"\r1;\"c\rd\"").unwrap();
        assert_eq!(data.rows, [["0", "a\rb"], ["1", "c\rd"]]);
    }

    #[test]
    fn a_stray_quote_costs_one_row_not_the_rest_of_the_file() {
        let row = |i: usize, c: &str| format!("2024-03-05 08:{i:02}:00,{i},{c}\n");
        // Quotes that never close, close into other text, or close on another
        // stray quote (ditto marks) further down.
        for (bad, later) in [("\"open", "ok"), ("\"open", "\"ok\""), ("\"", "\"")] {
            let mut text = String::from("time,v,comment\n");
            for i in 0..60 {
                text += &row(i, if i == 7 || i == 9 { bad } else { "ok" });
            }
            text = text.replacen(&row(30, "ok"), &row(30, later), 1);
            let data = raw(&text).unwrap();
            let kept = 58 - usize::from(later == "\"");
            assert_eq!(data.rows.len(), kept, "{bad} then {later}");
            assert!(data.notes[0].contains("line 9: skipped, a quoted value is not closed"));
        }
        // Closed, but the result does not fit the table.
        let data = raw("a,b,c\n1,2,3\nx,\"y\nz,w\",q,r,s\n4,5,6\n").unwrap();
        assert_eq!(data.rows[0], ["1", "2", "3"]);
        assert_eq!(data.rows.last().unwrap(), &["4", "5", "6"]);
        assert!(
            data.notes[0].contains("line 3: skipped"),
            "{:?}",
            data.notes
        );
    }

    /// Put stray quotes into tables of every layout. A row without one must
    /// come out as it went in, wherever the quotes happen to close.
    #[test]
    fn stray_quotes_never_hide_an_intact_row() {
        let mut state = 0xA076_1D64_78BD_642Fu64;
        let mut below = |n: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % n as u64) as usize
        };
        let headers = [
            "time,v,comment",
            "tag,time_s,v,comment",
            "time_s,v,comment",
            "tag,comment,v",
            "tag,state,comment",
        ];
        for round in 0..6000 {
            let layout = round % headers.len();
            let mut text = format!("{}\n", headers[layout]);
            let mut intact = Vec::new();
            for i in 0..24 {
                // The row number makes every row different from the others.
                let tag = ["A", "TI-101.PV", "FT-2"][below(3)];
                let v = [format!("{i}.5"), "NA".into(), String::new()][below(6) / 2 % 3].clone();
                let note = [format!("ok {i}"), format!("see {i}")][below(2)].clone();
                let mut row = match layout {
                    0 => vec![format!("2024-03-05 08:{i:02}:00"), v, note],
                    1 => vec![tag.into(), i.to_string(), v, note],
                    2 => vec![i.to_string(), v, note],
                    3 => vec![tag.into(), note, v],
                    _ => vec![tag.into(), "RUN".into(), note],
                };
                if below(8) == 0 {
                    let k = below(row.len());
                    row[k] = [format!("\"{}", row[k]), "\"".into()][below(2)].clone();
                } else {
                    intact.push(row.clone());
                }
                text += &row.join(",");
                text.push('\n');
            }
            let data = raw(&text).unwrap();
            for row in &intact {
                assert!(
                    data.rows.contains(row),
                    "round {round}: {row:?} lost from\n{text}\n{:?}",
                    data.notes
                );
            }
        }
    }

    #[test]
    fn comments_are_told_from_records() {
        for (text, rows) in [
            // Tag first, as in the long layout of many historians.
            ("tag,t,v,c\nA,0,1,\"\nB,1,2,ok\nC,2,3,\"\nD,3,4,ok\n", 2),
            ("tag,t,v,c\nA,0,1,\"leak\nat flange 3\"\nB,1,2,ok\n", 2),
            // A comment may hold delimiters and numbers of its own.
            ("t,v,c\n0,1,\"set to 5, then 6,\nback to 5\"\n1,2,ok\n", 2),
            ("time,v,c\n2024-03-05 08:00:00,1,\"seen, twice, 3\n5 min later\"\n2024-03-05 08:01:00,2,ok\n", 2),
            // The quoted value comes first.
            ("c,v\n\"two\nlines\",1\nok,2\n", 2),
        ] {
            let data = raw(text).unwrap();
            assert_eq!(data.rows.len(), rows, "{text}{:?}", data.rows);
        }
    }

    #[test]
    fn plain_and_general_number_readers_agree() {
        for text in [
            "0",
            "-0",
            "007",
            "12.5",
            "-12.5",
            "+3",
            ".5",
            "5.",
            "-.5",
            "1234567890123456789012",
            "0.1234567890123456789012345678",
            "9007199254740993",
            "",
            "-",
            "+",
            ".",
            "-.",
            "1..2",
            "1-2",
            "1,234",
            "1,5",
            "12345678901234567890123456789012345",
        ] {
            let plain = parse_plain(text, false);
            let expected: Option<f64> = text.parse().ok();
            if plain.is_some() {
                assert_eq!(plain, expected, "{text}");
            }
            let comma = text.replace('.', ",");
            assert_eq!(
                plain,
                parse_plain(&comma, true).filter(|_| !text.contains(',')),
                "{text}"
            );
        }
        assert_eq!(
            parse_number("-0", false).map(f64::to_bits),
            Some((-0.0f64).to_bits())
        );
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
