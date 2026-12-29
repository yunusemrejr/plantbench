//! Plant CSV exports as numbers: text tables and time series.
//!
//! * [`read_raw`] reads any delimited text file into a [`Raw`] table of
//!   strings (encoding, delimiter and header found automatically).
//! * [`read_series`] turns a file of timestamped signals into a [`Table`]:
//!   one time axis in Unix seconds and one [`Series`] per signal, wide or
//!   long layout.
//! * [`parse_number`], [`parse_timestamp`] and [`format_timestamp`] are the
//!   cell-level readers and writer the two functions above are built from.
//!
//! Nothing here panics on bad input; problems are a [`TableError`] that names
//! the file, line and column, or a plain-English entry in `notes`.

mod raw;
mod series;
mod time;

pub use raw::{parse_number, read_raw, Decimal, Delimiter, Encoding, Raw, RawOptions, TableError};
pub use series::{read_series, DayMonth, QualityCodes, Series, SeriesOptions, Table};
pub use time::{format_timestamp, parse_timestamp};
