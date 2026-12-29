//! The `plantbench` command as a user runs it: files in, exit code, report and
//! JSON out.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("plantbench-command-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_plantbench"))
            .args(args)
            .current_dir(&self.0)
            .output()
            .unwrap()
    }

    fn write(&self, name: &str, text: &str) {
        std::fs::write(self.0.join(name), text).unwrap();
    }

    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.0.join(name)).unwrap()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).unwrap()
}

fn said_by(run: &Output) -> String {
    text(&run.stdout) + &text(&run.stderr)
}

/// A sine with a little deterministic noise, one reading a minute.
fn healthy(rows: u32) -> String {
    let mut out = String::from("time,TI-1 [degC]\n");
    for i in 0..rows {
        let v = 50.0 + 8.0 * (f64::from(i) / 40.0).sin() + f64::from(i * 7919 % 101) / 100.0;
        out += &format!(
            "2024-03-{:02} {:02}:{:02}:00,{v:.2}\n",
            1 + i / 1440,
            i / 60 % 24,
            i % 60
        );
    }
    out
}

#[test]
fn the_demo_finds_its_six_planted_faults_and_no_more() {
    let dir = Folder::new("demo");
    let run = dir.run(&["demo"]);
    let said = text(&run.stdout);
    assert_eq!(run.status.code(), Some(1), "{said}{}", text(&run.stderr));
    let expected = [
        "All 9 signals have no readings for 6 min 20 s",
        "FT-204.PV has no readings for 10 min 20 s",
        "TT-310.PV held exactly",
        "LT-202.PV sits at its highest value, 100 %",
        "PT-118.PV has 3 isolated spikes, up to 16 bar",
        "AT-415.PV rises steadily, by about 0.62 pH",
    ];
    let mut from = 0;
    for line in expected {
        from += said[from..]
            .find(line)
            .unwrap_or_else(|| panic!("{line} missing or out of order in\n{said}"));
    }
    assert!(said.contains(": 6 things to review in 9 signals"), "{said}");

    let html = dir.read("plantbench-demo.plantbench.html");
    for part in expected {
        assert!(html.contains(part), "{part}");
    }
    assert!(html.starts_with("<!doctype html>") && !html.contains("<script"));

    // Running it again reuses the sample; an edited one is left alone.
    assert_eq!(dir.run(&["demo", "--json"]).status.code(), Some(1));
    dir.write("plantbench-demo.csv", "mine");
    let refused = dir.run(&["demo"]);
    assert_eq!(refused.status.code(), Some(2));
    assert_eq!(dir.read("plantbench-demo.csv"), "mine");
}

#[test]
fn a_healthy_file_exits_with_zero() {
    let dir = Folder::new("healthy");
    dir.write("line 3.csv", &healthy(2000));
    let run = dir.run(&["line 3.csv", "--no-open"]);
    let said = text(&run.stdout);
    assert_eq!(run.status.code(), Some(0), "{said}");
    assert!(said.contains("Nothing to review in 1 signal"), "{said}");
    assert!(Path::new(&dir.0.join("line 3.plantbench.html")).is_file());
}

#[test]
fn json_goes_to_stdout_and_the_report_only_where_asked() {
    let dir = Folder::new("json");
    dir.write("a.csv", &healthy(300));
    let run = dir.run(&["a.csv", "--json"]);
    let json = text(&run.stdout);
    assert!(
        json.starts_with("{\"tool\":\"plantbench\"") && json.ends_with("}\n"),
        "{json}"
    );
    assert!(json.contains("\"signals\":[{\"name\":\"TI-1\",\"unit\":\"degC\",\"readings\":300"));
    assert!(json.contains("\"findings\":[]"), "{json}");
    assert!(!dir.0.join("a.plantbench.html").exists());
    dir.run(&["a.csv", "--json", "--out", "r.html"]);
    assert!(dir.read("r.html").contains("First look at a.csv"));
}

#[test]
fn tags_select_signals_and_a_wrong_one_is_named() {
    let dir = Folder::new("tags");
    dir.write(
        "a.csv",
        "time,A,B\n2024-03-05 08:00:00,1,2\n2024-03-05 08:01:00,3,4\n",
    );
    let json = text(&dir.run(&["a.csv", "--json", "--tag", "b"]).stdout);
    assert!(
        json.contains("\"name\":\"B\"") && !json.contains("\"name\":\"A\""),
        "{json}"
    );
    let wrong = dir.run(&["a.csv", "--tag", "C"]);
    assert_eq!(wrong.status.code(), Some(2));
    let error = text(&wrong.stderr);
    assert!(error.contains("\"C\"") && error.contains("A, B"), "{error}");
}

#[test]
fn a_tag_that_recorded_nothing_is_reported() {
    let dir = Folder::new("empty");
    let text = healthy(300)
        .replace('\n', ",,\n")
        .replacen("],,", "],TI-2 [degC],Remarks", 1);
    dir.write("a.csv", &text);
    let run = dir.run(&["a.csv"]);
    let said = said_by(&run);
    assert_eq!(run.status.code(), Some(1), "{said}");
    assert!(said.contains("TI-2 has no values"), "{said}");
    assert!(
        said.contains("1 thing to review in 2 signals"),
        "an empty remarks column is fine: {said}"
    );
    let only = dir.run(&["a.csv", "--json", "--tag", "TI-2"]);
    assert!(said_by(&only).contains("\"min\":null"));
}

#[test]
fn a_signal_that_stops_early_is_shaded_to_the_end_of_its_chart() {
    let dir = Folder::new("early");
    let mut text = String::from("time_s,a,b\n");
    for i in 0..1000 {
        let v = f64::from(i).sin() + f64::from(i) % 7.0;
        text += &if i < 600 {
            format!("{i},{v:.3},{v:.3}\n")
        } else {
            format!("{i},{v:.3},\n")
        };
    }
    dir.write("a.csv", &text);
    dir.run(&["a.csv"]);
    let html = dir.read("a.plantbench.html");
    assert!(html.contains("b stopped 6 min 40 s before the end"));
    assert!(html.contains("fill-opacity=\"0.12\""), "the gap is drawn");
}

#[test]
fn what_cannot_run_says_why_and_touches_nothing() {
    let dir = Folder::new("errors");
    dir.write("a.csv", &healthy(60));
    dir.write("bad.csv", "just,text\nno,time\n");
    for (args, reason) in [
        (&["missing.csv"][..], "missing.csv"),
        (&["bad.csv"], "a time column"),
        (&["a.csv", "--out", "a.csv"], "overwrite the input"),
        (&["a.csv", "bad.csv"], "one file at a time"),
        (&["a.csv", "--jsn"], "unknown option --jsn"),
    ] {
        let run = dir.run(args);
        assert_eq!(run.status.code(), Some(2), "{args:?}");
        assert!(run.stdout.is_empty(), "{args:?}");
        assert!(
            text(&run.stderr).contains(reason),
            "{args:?}: {}",
            text(&run.stderr)
        );
    }
    assert_eq!(dir.read("a.csv"), healthy(60));
    let help = dir.run(&["--help"]);
    assert_eq!(help.status.code(), Some(0));
    assert!(text(&help.stdout).contains("Exit code"));
    assert!(text(&dir.run(&["--version"]).stdout).starts_with("plantbench "));
}
