//! The table readers against real files in tests/data: every encoding,
//! delimiter and timestamp form, both layouts, and the files that must fail
//! cleanly. Nothing here may panic.

use std::path::PathBuf;

use plantbench::table::{
    format_timestamp, parse_number, parse_timestamp, read_raw, read_series, Decimal, Delimiter,
    Encoding, RawOptions, SeriesOptions, Table, TableError,
};

fn data(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data")
        .join(name)
}

fn series(name: &str) -> Table {
    read_series(data(name), &SeriesOptions::default()).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn fails(name: &str) -> TableError {
    read_series(data(name), &SeriesOptions::default()).expect_err(name)
}

/// 2024-03-05 08:00:00 UTC, the first reading of most fixtures.
const T0: f64 = 1_709_625_600.0;

fn at(text: &str) -> f64 {
    parse_timestamp(text, true).unwrap()
}

#[test]
fn every_encoding_reads_the_same_table() {
    let cases = [
        ("enc_utf8.csv", Encoding::Utf8),
        ("enc_utf8_bom.csv", Encoding::Utf8),
        ("enc_utf16le.csv", Encoding::Utf16Le),
        ("enc_utf16be.csv", Encoding::Utf16Be),
        ("enc_cp1252.csv", Encoding::Cp1252),
        ("utf16le.csv", Encoding::Utf16Le), // no byte-order mark: found by its zero bytes
    ];
    for (file, encoding) in cases {
        let raw = read_raw(data(file), &RawOptions::default()).unwrap();
        assert_eq!(raw.encoding, encoding, "{file}");
        if file.starts_with("enc_") {
            assert_eq!(
                raw.headers,
                vec!["time", "Temp °C", "Pressão bar"],
                "{file}"
            );
            let t = series(file);
            assert_eq!(t.time, vec![T0, T0 + 60.0, T0 + 120.0], "{file}");
            assert_eq!(t.series[1].values, vec![1.25, 1.5, 1.75], "{file}");
        }
    }
}

#[test]
fn every_delimiter_and_the_decimal_comma() {
    let cases = [
        ("delim_comma.csv", Delimiter::Comma, Decimal::Dot),
        ("delim_semicolon.csv", Delimiter::Semicolon, Decimal::Comma),
        ("delim_tab.tsv", Delimiter::Tab, Decimal::Dot),
        ("delim_pipe.csv", Delimiter::Pipe, Decimal::Dot),
    ];
    for (file, delimiter, decimal) in cases {
        let raw = read_raw(data(file), &RawOptions::default()).unwrap();
        assert_eq!((raw.delimiter, raw.decimal), (delimiter, decimal), "{file}");
        let t = series(file);
        assert_eq!(t.series[0].values, vec![71.5, 71.9, 72.4], "{file}");
        assert_eq!(t.series[1].values, vec![10.25, 10.5, 10.75], "{file}");
    }
}

#[test]
fn forced_options_override_detection() {
    let opts = RawOptions {
        delimiter: Some(Delimiter::Pipe),
        decimal: Some(Decimal::Dot),
        encoding: Some(Encoding::Utf8),
        skip_rows: 0,
    };
    let raw = read_raw(data("delim_pipe.csv"), &opts).unwrap();
    assert_eq!(raw.headers.len(), 3);
    let wrong = RawOptions {
        delimiter: Some(Delimiter::Comma),
        ..Default::default()
    };
    assert_eq!(
        read_raw(data("delim_pipe.csv"), &wrong)
            .unwrap()
            .headers
            .len(),
        1
    );
}

#[test]
fn every_timestamp_form() {
    let day = |d: u32| at(&format!("2024-03-{d:02} 08:00:00"));
    let cases: [(&str, Vec<f64>); 17] = [
        ("ts_iso.csv", vec![T0, T0 + 10.0, T0 + 20.5]),
        ("ts_dotted.csv", vec![T0, T0 + 10.0, T0 + 20.0]),
        ("ts_dmy.csv", vec![day(25), day(26), day(27)]),
        ("ts_mdy.csv", vec![day(25), day(26), day(27)]),
        ("ts_ymd_slash.csv", vec![T0, T0 + 10.0, T0 + 20.0]),
        (
            "ts_ampm.csv",
            vec![
                day(25),
                day(25) + 4.5 * 3600.0,
                day(25) + 15.0 * 3600.0 + 59.0 * 60.0 + 59.0,
            ],
        ),
        ("ts_unix_s.csv", vec![T0, T0 + 10.0, T0 + 20.0]),
        ("ts_unix_ms.csv", vec![T0, T0 + 10.0, T0 + 20.0]),
        ("ts_unix_us.csv", vec![T0, T0 + 10.0, T0 + 20.0]),
        ("ts_unix_ns.csv", vec![T0, T0 + 10.0, T0 + 20.0]),
        ("ts_filetime.csv", vec![T0, T0 + 10.0, T0 + 20.0]),
        ("ts_pi.csv", vec![T0, T0 + 10.0, T0 + 20.0]),
        ("ts_month_de.csv", vec![T0, T0 + 10.0, T0 + 20.0]),
        ("ts_compact.csv", vec![T0, T0 + 10.0, T0 + 20.0]),
        ("ts_excel.csv", vec![T0, T0 + 60.0, T0 + 120.0]),
        ("ts_elapsed.csv", vec![0.0, 10.0, 20.0]),
        (
            "timestamps_iso.csv",
            vec![at("2024-01-01 00:00:00"), at("2024-01-01 00:01:00")],
        ),
    ];
    for (file, want) in cases {
        let t = series(file);
        assert_eq!(t.time.len(), want.len(), "{file}");
        for (got, want) in t.time.iter().zip(&want) {
            // Excel serial days carry about 1e-3 s of rounding in the file.
            assert!(
                (got - want).abs() < 0.05,
                "{file}: {} vs {}",
                format_timestamp(*got),
                format_timestamp(*want)
            );
        }
    }
}

#[test]
fn the_ambiguous_day_month_column_is_resolved_and_said_so() {
    let t = series("ts_ambiguous.csv");
    assert_eq!(
        t.time,
        vec![
            at("2024-04-03 08:00:00"),
            at("2024-04-04 08:00:00"),
            at("2024-04-05 08:00:00")
        ]
    );
    assert!(
        t.notes.iter().any(|n| n.contains("day/month")),
        "{:?}",
        t.notes
    );
    let forced = SeriesOptions {
        day_month: plantbench::table::DayMonth::MonthFirst,
        ..Default::default()
    };
    let m = read_series(data("ts_ambiguous.csv"), &forced).unwrap();
    assert_eq!(m.time[0], at("2024-03-04 08:00:00"));
}

#[test]
fn wide_and_long_layouts_give_the_same_signals() {
    let wide = series("wide_two_tags.csv");
    let long = series("long_two_tags.csv");
    assert_eq!(wide.time, long.time);
    for (w, l) in wide.series.iter().zip(&long.series) {
        assert_eq!((&w.name, &w.values), (&l.name, &l.values));
    }
    assert_eq!(long.series[0].unit, "degC");
    assert_eq!(long.series[1].unit, "m3/h");
    assert_eq!(
        long.column("ft201").unwrap().values,
        vec![10.25, 10.5, 10.75]
    );
    // The older demo files: semicolons, decimal commas, a tag column.
    let demo = series("long_demo.csv");
    assert_eq!((demo.series.len(), demo.time.len()), (2, 3));
    assert_eq!(demo.column("TC101").unwrap().values, vec![72.5, 73.1, 72.8]);
    assert_eq!(series("wide_demo.csv").series.len(), 3);
}

#[test]
fn quality_column_blanks_bad_readings() {
    // The same three readings, the middle one bad, as three systems grade them.
    for file in ["quality.csv", "quality_aveva.csv", "quality_opcua.csv"] {
        let t = series(file);
        assert_eq!(t.series.len(), 1, "{file}: no quality column is a signal");
        let v = &t.series[0].values;
        assert!(
            v[0] == 71.5 && v[1].is_nan() && v[2] == 72.4,
            "{file}: {v:?}"
        );
    }
    let t = series("quality.csv");
    let v = &t.series[0].values;
    assert_eq!(v[0], 71.5);
    assert!(v[1].is_nan());
    assert_eq!(v[2], 72.4);
    assert!(t.notes.iter().any(|n| n.contains("bad quality")));
}

#[test]
fn separate_date_and_time_columns_are_joined() {
    let t = series("date_time_split.csv");
    assert_eq!(t.time, vec![T0, T0 + 60.0, T0 + 120.0]);
    assert_eq!(t.names(), vec!["TT101"]);
}

#[test]
fn junk_lines_above_the_header_are_skipped_and_noted() {
    let raw = read_raw(data("junk_above_header.csv"), &RawOptions::default()).unwrap();
    assert_eq!(raw.headers, vec!["time", "TT101", "FT201"]);
    assert_eq!(raw.rows.len(), 2);
    assert_eq!(raw.notes.len(), 2);
    assert_eq!(series("junk_above_header.csv").series.len(), 2);
}

#[test]
fn unsorted_and_duplicate_timestamps_are_repaired_and_noted() {
    let t = series("unsorted.csv");
    assert_eq!(t.time, vec![T0, T0 + 60.0, T0 + 120.0]);
    assert_eq!(t.series[0].values, vec![1.0, 2.0, 3.0]);
    assert!(t.notes.iter().any(|n| n.contains("out of time order")));
    let d = series("duplicates.csv");
    assert_eq!(d.time.len(), 3);
    assert_eq!(d.series[0].values, vec![1.0, 2.5, 3.0]);
    assert!(d.notes.iter().any(|n| n.contains("shared a time")));
}

#[test]
fn ragged_rows_and_missing_values_are_noted_not_fatal() {
    let r = series("ragged.csv");
    assert_eq!(r.time.len(), 4);
    assert!(r.column("FT201").unwrap().values[1].is_nan());
    assert!(r.notes.len() >= 3, "{:?}", r.notes);
    let m = series("missing_values.csv");
    let v = &m.series[0].values;
    assert_eq!(v[0], 71.5);
    assert!(v[1].is_nan() && v[2].is_nan() && v[3].is_nan());
    assert_eq!(v[4], 72.4);
    assert!(
        m.notes
            .iter()
            .any(|n| n.contains("not numbers") && n.contains("bad")),
        "{:?}",
        m.notes
    );
    let miss = series("missing.csv");
    assert_eq!(miss.series[0].values[0], 72.5);
    assert!(miss.series[0].values[1].is_nan());
}

#[test]
fn degenerate_files_are_clear_errors() {
    assert!(fails("empty.csv").found.contains("empty"));
    assert!(fails("header_only.csv").expected.contains("data row"));
    assert!(fails("binary.bin").found.contains("binary"));
    let raw = read_raw(data("header_only.csv"), &RawOptions::default()).unwrap();
    assert_eq!((raw.headers.len(), raw.rows.len()), (3, 0));
    let one = series("one_row.csv");
    assert_eq!((one.time.len(), one.median_step()), (1, None));
    let missing = read_raw(data("no_such_file.csv"), &RawOptions::default()).unwrap_err();
    assert!(missing.to_string().contains("no_such_file.csv"));
}

#[test]
fn no_file_makes_either_reader_panic() {
    let mut files: Vec<PathBuf> = std::fs::read_dir(data(""))
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    // Seeded noise and truncations of real files, written next to nothing
    // permanent: a unique name in the temp folder, removed afterwards.
    let dir = std::env::temp_dir().join(format!("plantbench-table-fuzz-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut seed = 0x2545_F491_4F6C_DD1Du64;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for i in 0..60 {
        let len = (next() % 400) as usize;
        let mut bytes: Vec<u8> = (0..len).map(|_| (next() % 256) as u8).collect();
        if i % 3 == 0 {
            // Looks like text: printable bytes with delimiters and digits.
            const ALPHABET: &[u8] = b"0123456789,;|\t.:- \nAaT\"";
            bytes = (0..len)
                .map(|_| ALPHABET[(next() % ALPHABET.len() as u64) as usize])
                .collect();
        }
        let path = dir.join(format!("noise{i}.csv"));
        std::fs::write(&path, bytes).unwrap();
        files.push(path);
    }
    let real = std::fs::read(data("ragged.csv")).unwrap();
    for cut in 0..real.len() {
        let path = dir.join(format!("cut{cut}.csv"));
        std::fs::write(&path, &real[..cut]).unwrap();
        files.push(path);
    }
    for f in &files {
        let _ = read_raw(f, &RawOptions::default());
        let _ = read_series(f, &SeriesOptions::default());
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn cell_readers_follow_the_documented_rules() {
    assert_eq!(parse_number("1.234,5", true), Some(1234.5));
    assert_eq!(parse_number("1,5", false), None);
    assert_eq!(
        format_timestamp(at("2028-02-29 00:00:00")),
        "2028-02-29 00:00:00"
    );
    assert_eq!(format_timestamp(T0 + 0.25), "2024-03-05 08:00:00.250");
}

#[test]
fn table_helpers_work_on_a_read_file() {
    let t = series("wide_two_tags.csv");
    assert_eq!(t.median_step(), Some(60.0));
    assert_eq!(t.slice(T0, T0 + 60.0).time, vec![T0]);
    let r = t.resample(30.0).unwrap();
    assert_eq!(r.time.len(), 5);
    assert!(r.series[0].values[1].is_nan());
    assert_eq!(r.series[0].values[2], 71.9);
}
