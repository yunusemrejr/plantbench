# plantbench::table

Reads the files plants really produce (historian exports, logger dumps,
spreadsheets saved as CSV) into numbers a tool can trust. Everything is in
`plantbench::table`. No function panics on bad input: a file that cannot be
used gives a `TableError`; a file that can be used with repairs gives a
`Table` whose `notes` say what was repaired.

## The two readers

| Function | Use it when |
| --- | --- |
| `read_raw(path, &RawOptions) -> Result<Raw, TableError>` | you need the cells as text: tag lists, event logs, anything that is not a time series |
| `read_series(path, &SeriesOptions) -> Result<Table, TableError>` | the file is signals over time, which is what most tools need |

```rust
use plantbench::table::{read_series, SeriesOptions};

let table = read_series("export.csv", &SeriesOptions::default())?;
println!("{} points, step {:?} s", table.len(), table.median_step());
for s in &table.series {
    println!("{} [{}]: first value {}", s.name, s.unit, s.values[0]);
}
for note in &table.notes {
    println!("note: {note}");
}
# Ok::<(), plantbench::table::TableError>(())
```

### What `read_raw` detects

* Encoding: UTF-8, UTF-8 with BOM, UTF-16 LE and BE (with or without a BOM),
  otherwise Windows-1252. Binary files (NUL bytes) are refused.
* Delimiter: comma, semicolon, tab or pipe, whichever splits the most lines
  into the same number of fields. A first nonblank line such as `sep=;`
  supplies an Excel delimiter hint. An explicit `RawOptions.delimiter`
  takes precedence. The directive is skipped in both cases.
* Line endings may be LF, CRLF or legacy CR. The reader preserves physical
  line numbers even when it skips a delimiter directive.
* Header: junk lines above the table (titles, "exported on...", blank lines)
  are skipped and listed in `notes`. The header is the first line with the
  field count that most lines share.
* Decimal mark: comma or dot, from the data (`71,5` against `71.5`).
* Quoted values may contain delimiters, doubled quotes and line breaks. An
  operator comment of several lines stays one cell of one row, and a header
  such as `"Flow<line break>(m3/h)"` reads as `Flow (m3/h)`. A stray quote
  must not hide rows, so lines are joined only if the quote closes within 64
  lines, none of them could be a record of its own, and the result has as many
  fields as its neighbours. A line could be a record when it has a timestamp or
  numbers in the same places, or all the fields of one. Otherwise only the line
  with the quote is skipped and noted.
* Rows with too few or too many fields are padded or cut and noted; blank
  lines and lines of only delimiters are ignored. `row_lines[i]` is the line
  of file that row `i` came from.

`Raw` has `headers: Vec<String>`, `rows: Vec<Vec<String>>`, `row_lines`,
`delimiter`, `encoding`, `decimal` and `notes: Vec<String>`. A header-only
file is a `Raw` with no rows. Repeated names receive the next free
suffix, ignoring case and reserving any original suffixed names. For example,
`a,A,a (2),a` becomes `a,A (3),a (2),a (4)`. An input made entirely of
empty cells returns a `TableError`.

`RawOptions` (all default to "detect"): `skip_rows`, `delimiter`, `encoding`,
`decimal`.

### What `read_series` returns

```text
Table { time: Vec<f64>,          // Unix seconds, ascending, no repeats
        series: Vec<Series>,     // Series { name, unit, values }
        notes: Vec<String> }
```

* `values[i]` belongs to `time[i]`. `NaN` means "no usable value there":
  an empty cell, `NA`, `null`, text that is not a number, or a bad-quality
  reading. Never replace it with 0.
* `name` drops a trailing `[unit]` or `(unit)`: the header `Flow (m3/h)` is
  the signal `Flow` with unit `m3/h`. The unit is empty when unknown.
* A time of day with no zone is taken as UTC, so nothing is shifted. A time
  axis of elapsed seconds starts near 0 instead of near 1.7 billion, and a
  note says so.

**Layouts.** Wide: one time column, one column per signal. Long: one row per
reading with a tag column (`tag`, `name`, `signal`, `variable`, `point`...) and
a value column (`value`, `reading`, `wert`...); a `unit` column is used for
units. Both come out the same way, with `NaN` where a signal has no reading
at a time. Set `tag_column` and `value_column` together to force the long
layout.

**Time column.** Found by content: the column in which at least half the
cells are timestamps, or a column of plain numbers named like a time. Force
it with `time_column`, or join two columns with `date_column` plus
`time_of_day_column` (`05.03.2024` and `08:00:00`; found automatically for
columns named Date and Time).

| Written as | Example |
| --- | --- |
| ISO 8601 | `2024-03-05T08:00:00Z`, `2024-03-05 08:00:00.5+03:00`, `2024-03-05` |
| Day.month.year | `05.03.2024 08:00:00` |
| Year/month/day | `2024/03/05 08:00:00` |
| Day/month or month/day | `25/03/2024`, `03/25/2024`, `05-03-24` |
| Month name | `05-Mar-24 08:00:00` (AVEVA PI), `5 March 2024 08:00`, `Mar 5, 2024 8:00 AM` |
| No separators | `20240305T080000Z`, `20240305 080000`, `20240305080000`, `202403050800` |
| 12-hour clock | `03/25/2024 08:00:00 AM` |
| Unix seconds, milliseconds | `1709625600`, `1709625600000` |
| Unix microseconds, nanoseconds | `1709625600000000`, `1709625600000000000` (InfluxDB) |
| Windows FILETIME, .NET ticks | `133540992000000000`, `638452224000000000` |
| Excel serial days | `45356.3333` |
| Elapsed seconds | `0`, `10`, `20` |

Month names are read in English, German and Turkish, short or full, in any
case (`Mär`, `Mrz`, `Şub`, `KASIM`). Every calendar form may end in `Z`, `UTC`,
`GMT` or an offset such as `+03:00`. `24:00:00` is midnight at the end of the
day. Eight digits alone (`20240305`) are a date only in a column named Date
beside a Time column, because a counter can hold the same digits.

**Day/month order** is decided per column. One date with a number above 12
settles the whole column. If every date is ambiguous (`03/04/2024`), the order
that puts the data closer together in time wins (a plant logs continuously);
day-first on a tie; a note says which was chosen. Override with
`SeriesOptions.day_month` (`DayFirst`, `MonthFirst`). `dd.mm.yyyy` is always
day-first.

**Plain numbers as time** are told apart by their size over the whole column:
1980 to 2100 as seconds is Unix seconds; from 1e11 it is Unix milliseconds,
from 1e14 microseconds and from 1e17 nanoseconds; 18-digit numbers that are
1980 to 2100 as Windows FILETIME or .NET ticks are read as those; 25 569 to
80 000 is Excel serial days; anything else is elapsed seconds. `notes` says
which was chosen. One overlap remains: .NET ticks of today are also Unix
nanoseconds from 1989 to 1991. They are read as ticks, and the note says so. `Table.time` is an `f64` in seconds, so it resolves about a
quarter of a microsecond today: nanosecond stamps are rounded to that.

**Order and repeats.** Rows are sorted by time (stable) and rows with the
same time keep the last one; both are counted in `notes`. Rows whose time
cannot be read are skipped and counted. When the file steps back one hour into
an hour it already recorded, as a local clock does at the end of daylight
saving time, a note says so: the first pass is overwritten where times repeat.
Export in UTC to keep both.

**Quality column.** `quality_column`, else a column called `OPCQuality`, else
`StatusCode`, else `quality`, `status`, `flag` or `qc`, else
`<signal>_quality` (or `_status`, `_flag`, `_status_code`...) for that signal.
It is not returned as a signal. A reading of bad or uncertain quality becomes
`NaN`; the number of blanked values is in `notes`.

Historians do not agree on the numbers: 0 is *bad* in OPC DA and *good* in
OPC UA. The first rule that fits the whole column decides:

| The column | Read as | Good |
| --- | --- | --- |
| is named `StatusCode`, or holds a number beyond 16 bits | OPC UA StatusCode (also `0x80310000`, or signed) | top two bits 00: `0`, `0x00960000` |
| is named `OPCQuality` | OPC DA | bits 6 and 7 set: 192 to 255, vendor byte ignored |
| holds only 0 | good throughout, with a note | `0` |
| holds only 0 and 1 | flags; a note if most are 0 | `1` |
| holds 100 and nothing above it | percent good (GE Proficy) | `100` |
| anything else | OPC DA | as above |

`Quality` in an AVEVA Historian export has 0 for good and 1 for bad, which
looks like a flag column with the opposite meaning. `OPCQuality` is used when
the export has it; without it, set `quality_codes: QualityCodes::ZeroIsGood`.
`QualityCodes` can force every row of the table above.

Words are read under every setting: text starting with *good*
(`Good (192)`, `GOOD_LOCAL_OVERRIDE`, `GoodClamped`), or *ok*, *true*,
*valid* or *g* is good; any other text and an empty cell are not.

**Which columns become signals.** With `columns` empty: every column, except
the time, quality and key columns, where at least half the values are
numbers. With `columns` set: exactly those, in that order. A missing column
name is an error that lists the columns found. A named column without any value
is left out unless `keep_empty` is set; it then comes back as all `NaN`.

`SeriesOptions`: `raw`, `columns`, `time_column`, `date_column`,
`time_of_day_column`, `day_month`, `quality_column`, `quality_codes`,
`tag_column`, `value_column`.

## `Table` helpers

| Call | Result |
| --- | --- |
| `table.len()`, `table.is_empty()` | number of time points |
| `table.names()` | `vec!["TT101", "FT201"]` |
| `table.column("tt101")` | `Option<&Series>`, ignoring case and spaces |
| `table.median_step()` | `Some(60.0)`: median gap in seconds, `None` under two points |
| `table.slice(t0, t1)` | the points with `t0 <= time < t1`, same notes |
| `table.resample(30.0)` | even grid from the first time; each step holds the last finite value inside it; an empty step is `NaN`, nothing is interpolated; a step of 0, a negative or `NaN` step, or more than 10 million grid points is a `TableError` |

## Cell readers

| Function | Example |
| --- | --- |
| `parse_number(text, comma_decimal) -> Option<f64>` | `parse_number("1.234,5", true) == Some(1234.5)`; `parse_number("1,5", false) == None` (never 15); `NA`, `NaN`, `inf` and text are `None` |
| `parse_timestamp(text, day_first) -> Option<f64>` | `parse_timestamp("05.03.2024 08:00:00", true) == Some(1709625600.0)`; `day_first` only matters for `03/04/2024`-style dates |
| `format_timestamp(unix_seconds) -> String` | `format_timestamp(1709625600.0) == "2024-03-05 08:00:00"`; `".250"` is appended only for a fractional second; no zone; `n/a` for NaN or out-of-range values |

`format_timestamp` is the exact inverse of `parse_timestamp` for the ISO form
(`2026-12-31 23:59:59`, `2028-02-29 00:00:00` and millisecond values round
trip) and is correct across midnight, month ends and leap years. Use it when
a tool writes a CSV or labels a time.

## Errors

`TableError { path, line, column, expected, found }` prints as
`export.csv, line 12, column 3: expected timestamps such as ..., found "abc"`.
Fields are 0 where there is no place (for example a bad resample step).

| Situation | Result |
| --- | --- |
| file missing or unreadable | `TableError`, `expected` is "a readable file" |
| empty file, binary file, no readable header | `TableError` |
| header only | `read_raw`: no rows; `read_series`: `TableError` ("at least one data row") |
| one data row | a `Table` with one point; `median_step()` is `None` |
| no time column, or no numeric column | `TableError` listing the columns found |
| damaged rows, bad cells, repeats | repaired, counted in `notes` |

## Not done on purpose

* A time zone name in text (`CET`) is not understood; use an ISO offset or
  convert beforehand.
* The whole file is read into memory. `read_series` needs about three to four
  times the size of the file at its peak (165 MB for 50 MB with 20 signals),
  most of it the text and the finished table. `read_raw` returns a `String` per
  cell and needs about nine times. A tool that expects more than memory allows
  should cut the file first.

## Spreadsheet exports

A leading Excel `sep=` directive can select a semicolon, comma, tab or pipe. Explicit delimiter options still win. The reader accepts LF, CRLF and CR-only files, preserves physical line numbers and returns a diagnostic for files made entirely of blank cells. If a duplicate heading needs a suffix, the reader skips suffixes already used by real columns.
