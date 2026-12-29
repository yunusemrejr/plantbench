//! `plantbench export.csv`: a first look at any plant export.
//!
//! Reads the file, checks every signal for gaps, stuck values, range limits,
//! spikes and drift, and writes one HTML report. Exit code 0 means nothing to
//! review, 1 something to review, 2 that the program could not run.

mod demo;
mod review;
mod sheet;
mod words;

use plantbench::launch::{self, LaunchMode};
use plantbench::output::{check_paths, write_sample};
use plantbench::table::{read_series, DayMonth, SeriesOptions};
use std::ffi::OsString;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const SUMMARY: &str =
    "A first look at a historian, PLC or logger export: gaps, stuck values, range limits, spikes and drift.";

const USAGE: &str = "\
Usage:
  plantbench export.csv [options]
  plantbench demo

Options:
  --tag NAME       check only this signal; repeat for more
  --out FILE       where to write the report
                   (default: export.plantbench.html beside the input)
  --json           print the result as JSON; the report is written only with --out
  --no-open        do not open the report in a browser
  --day-first      read 03/04/2024 as 3 April
  --month-first    read 03/04/2024 as 4 March
  --help, --version

Exit code: 0 nothing to review, 1 something to review, 2 could not run.
";

#[derive(Debug, Default, PartialEq)]
struct Args {
    input: Option<PathBuf>,
    tags: Vec<String>,
    out: Option<PathBuf>,
    json: bool,
    no_open: bool,
    day_month: DayMonth,
}

#[derive(Debug, PartialEq)]
enum Command {
    Run(Args),
    Help,
    Version,
}

fn parse(args: impl Iterator<Item = OsString>) -> Result<Command, String> {
    let mut parsed = Args::default();
    let mut args = args;
    let mut only_files = false;
    while let Some(arg) = args.next() {
        let option = arg
            .to_str()
            .filter(|a| !only_files && a.len() > 1 && a.starts_with('-'));
        let Some(option) = option else {
            if let Some(first) = &parsed.input {
                return Err(format!(
                    "one file at a time: got {} and {}",
                    first.display(),
                    Path::new(&arg).display()
                ));
            }
            parsed.input = Some(PathBuf::from(arg));
            continue;
        };
        // --out=FILE is the same as --out FILE.
        let (name, inline) = match option.split_once('=') {
            Some((name, value)) => (name, Some(OsString::from(value))),
            None => (option, None),
        };
        let mut value = || {
            inline
                .clone()
                .or_else(|| args.next())
                .ok_or_else(|| format!("{name} needs a value"))
        };
        match name {
            "--tag" => parsed.tags.push(
                value()?
                    .into_string()
                    .map_err(|_| "--tag needs a name in UTF-8".to_string())?,
            ),
            "--out" => parsed.out = Some(PathBuf::from(value()?)),
            _ if inline.is_some() => return Err(format!("{name} takes no value")),
            "--json" => parsed.json = true,
            "--no-open" => parsed.no_open = true,
            "--day-first" => parsed.day_month = DayMonth::DayFirst,
            "--month-first" => parsed.day_month = DayMonth::MonthFirst,
            "--help" | "-h" => return Ok(Command::Help),
            "--version" | "-V" => return Ok(Command::Version),
            "--" => only_files = true,
            _ => return Err(format!("unknown option {option}")),
        }
    }
    Ok(Command::Run(parsed))
}

fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().collect();
    let double_clicked = args.len() < 2;
    let code = match parse(args.into_iter().skip(1)) {
        Ok(Command::Help) => {
            print!(
                "plantbench {}\n{SUMMARY}\n\n{USAGE}",
                env!("CARGO_PKG_VERSION")
            );
            0
        }
        Ok(Command::Version) => {
            print!(
                "{}",
                launch::about("plantbench", env!("CARGO_PKG_VERSION"), SUMMARY)
            );
            0
        }
        Ok(Command::Run(args)) => run(args).unwrap_or_else(|error| {
            eprintln!("plantbench: {error}");
            2
        }),
        Err(error) => {
            eprintln!("plantbench: {error}\n\n{USAGE}");
            2
        }
    };
    if double_clicked {
        launch::pause_before_exit();
    }
    ExitCode::from(code)
}

/// Returns the exit code, or why there is no result.
fn run(mut args: Args) -> Result<u8, String> {
    let input = match args.input.take() {
        Some(path) => path,
        None => {
            let intro = launch::about("plantbench", env!("CARGO_PKG_VERSION"), SUMMARY);
            match launch::resolve_input(["plantbench"], &intro) {
                LaunchMode::Path(path) | LaunchMode::Guided(Some(path)) => path,
                LaunchMode::Demo => PathBuf::from("demo"),
                LaunchMode::Guided(None) => return Ok(0),
                LaunchMode::Error(error) => return Err(error),
            }
        }
    };
    // `demo` is a command unless a file of that name is meant: ./demo.
    let input = if input.as_os_str() == "demo" {
        let path = PathBuf::from(demo::FILE);
        write_sample(&path, demo::csv()).map_err(|e| e.to_string())?;
        path
    } else {
        input
    };
    let out = match (&args.out, args.json) {
        (Some(out), _) => Some(out.clone()),
        (None, true) => None,
        (None, false) => Some(input.with_extension("plantbench.html")),
    };

    let options = SeriesOptions {
        day_month: args.day_month,
        keep_empty: true,
        ..Default::default()
    };
    let mut table = read_series(&input, &options).map_err(|e| e.to_string())?;
    if !args.tags.is_empty() {
        let mut wanted = Vec::new();
        for tag in &args.tags {
            let found = table.column(tag).cloned().ok_or_else(|| {
                format!(
                    "no signal named {tag:?}; the file has {}",
                    table.names().join(", ")
                )
            })?;
            if !wanted.contains(&found) {
                wanted.push(found);
            }
        }
        table.series = wanted;
    } else {
        // An empty remarks column is no tag that failed.
        table
            .series
            .retain(|s| s.values.iter().any(|v| v.is_finite()) || !is_remark(&s.name));
        if table.series.is_empty() {
            return Err(format!("{}: no column holds readings", input.display()));
        }
    }
    if let Some(out) = &out {
        check_paths(&[&input], &[out])?;
    }

    let review = review::review(&table);
    let source = sheet::Source {
        file: input
            .file_name()
            .unwrap_or(input.as_os_str())
            .to_string_lossy()
            .into_owned(),
        sha256: launch::sha256_hex(&input).map_err(|e| e.to_string())?,
        notes: std::mem::take(&mut table.notes),
    };
    if let Some(out) = &out {
        sheet::report(&review, &source)
            .write(out)
            .map_err(|e| format!("cannot write {}: {e}", out.display()))?;
    }
    let text = if args.json {
        sheet::json(&review, &source)
    } else {
        summary(&review, &source, out.as_deref())
    };
    // A closed pipe (`plantbench x.csv | head`) is no error.
    let _ = std::io::stdout().write_all(text.as_bytes());
    if let Some(out) = out.filter(|_| !args.json && launch::should_open_browser(args.no_open)) {
        if let Err(error) = launch::open_in_browser(&out) {
            eprintln!("plantbench: could not open a browser: {error}");
        }
    }
    Ok(u8::from(!review.issues.is_empty()))
}

/// Column names for free text, in the languages the reader knows.
fn is_remark(name: &str) -> bool {
    let name = name.trim().to_lowercase();
    [
        "comment",
        "remark",
        "note",
        "description",
        "message",
        "text",
        "operator",
        "kommentar",
        "bemerkung",
        "yorum",
        "açıklama",
        "aciklama",
        "not",
    ]
    .iter()
    .any(|word| name == *word || name.strip_suffix('s') == Some(word))
}

fn summary(review: &review::Review, source: &sheet::Source, out: Option<&Path>) -> String {
    let mut text = format!("{}: {}\n", source.file, sheet::verdict(review).1);
    for issue in &review.issues {
        text += &format!(
            "  {:<12} {}\n",
            issue.check.word(),
            sheet::describe(review, issue).title
        );
    }
    for note in &source.notes {
        text += &format!("  note         {note}\n");
    }
    if let Some(out) = out {
        text += &format!("Report: {}\n", out.display());
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(args: &[&str]) -> Result<Command, String> {
        parse(args.iter().map(OsString::from))
    }

    #[test]
    fn arguments() {
        let Ok(Command::Run(args)) = parsed(&[
            "--tag",
            "A",
            "x.csv",
            "--tag=B",
            "--out=r.html",
            "--json",
            "--month-first",
        ]) else {
            panic!()
        };
        assert_eq!(args.input, Some("x.csv".into()));
        assert_eq!(args.tags, ["A", "B"]);
        assert_eq!(args.out, Some("r.html".into()));
        assert!(args.json && !args.no_open);
        assert_eq!(args.day_month, DayMonth::MonthFirst);
        assert_eq!(parsed(&["x.csv", "-h"]), Ok(Command::Help));
        assert_eq!(parsed(&["--version"]), Ok(Command::Version));
        for bad in [
            &["a", "b"][..],
            &["--out"],
            &["--jsn", "a"],
            &["--json=1", "a"],
        ] {
            assert!(parsed(bad).is_err(), "{bad:?}");
        }
        let Ok(Command::Run(args)) = parsed(&["--", "--odd name.csv"]) else {
            panic!()
        };
        assert_eq!(args.input, Some("--odd name.csv".into()));
    }
}
