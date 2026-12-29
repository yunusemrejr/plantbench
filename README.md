# plantbench

**Read a historian export, analyse the signals and write one portable HTML report.** The ten command-line tools below share this Rust library and its C and C++ kernels.

<picture>
  <source media="(max-width: 600px)" srcset="docs/overview-mobile.svg">
  <img src="docs/overview.svg" alt="Synthetic demo. A gap in the pump station record runs from 06:00 to 06:10.">
</picture>

[**Demo HTML**](https://github.com/yunusemrejr/plantbench/raw/refs/heads/main/docs/demo.html) · [Shift summary](docs/shift-summary.txt)

[First look](#take-a-first-look) · [Find a tool](#the-tools) · [Worked example](#one-recording-two-tools) · [Gallery](#try-the-gallery) · [CSV guide](docs/table.md) · [Numerics](docs/numerics.md) · [Report API](docs/report-api.md) · [Tests](https://github.com/yunusemrejr/plantbench/actions/workflows/ci.yml)

## Take a first look

Start here with any export. `plantbench` reads the file, checks every signal and writes one report.

```sh
cargo install --git https://github.com/yunusemrejr/plantbench --locked
plantbench demo              # a synthetic day with one fault of each kind
plantbench export.csv        # writes export.plantbench.html beside the file
```

```text
plantbench-demo.csv: 6 things to review in 9 signals: 2 gaps, 1 stuck value, 1 range limit, 1 signal with spikes, 1 drift.
  gap          All 9 signals have no readings for 6 min 20 s
  gap          FT-204.PV has no readings for 10 min 20 s
  stuck        TT-310.PV held exactly 66.2 degC for 1 h 29 min
  range limit  LT-202.PV sits at its highest value, 100 %, for 19.7 % of its readings
  spikes       PT-118.PV has 3 isolated spikes, up to 16 bar
  drift        AT-415.PV rises steadily, by about 0.62 pH over 23 h 59 min
```

The report shows each finding on its signal, a map of where data is missing, a table of all signals and what the reader repaired. Exit code `0` means nothing to review, `1` something to review and `2` that it could not run, so it can guard a script; `--json` prints the same result for one. States, setpoints and totalisers are recognised and checked only for gaps. `plantbench --help` lists the options, and [the command guide](docs/command.md) the rules behind each finding.

Then choose the tool that answers your question.

## The tools

Choose a tool for its quick start or open the demo summary to see what it found. Each demo uses synthetic data and runs offline.

### Check the recording

- **[clockmend](https://github.com/yunusemrejr/clockmend#quick-start)** · How far apart are the clocks? Two recordings. [Clock drift](https://github.com/yunusemrejr/clockmend/blob/main/docs/shift-summary.txt)
- **[tagtwins](https://github.com/yunusemrejr/tagtwins#quick-start)** · Which tags carry the same measurement? Historian CSV. [Five pairs](https://github.com/yunusemrejr/tagtwins/blob/main/docs/shift-summary.txt)
- **[taggrammar](https://github.com/yunusemrejr/taggrammar#quick-start)** · Where are the naming mistakes? One or two tag lists. [25 flagged names](https://github.com/yunusemrejr/taggrammar/blob/main/docs/shift-summary.txt)

### Investigate a shift

- **[tripsleuth](https://github.com/yunusemrejr/tripsleuth#quick-start)** · Which signal changed first? Recording around a shutdown. [Trip timeline](https://github.com/yunusemrejr/tripsleuth/blob/main/docs/shift-summary.txt)
- **[stepdrift](https://github.com/yunusemrejr/stepdrift#quick-start)** · Which movement became slower? PLC event log. [Slower steps](https://github.com/yunusemrejr/stepdrift/blob/main/docs/shift-summary.txt)
- **[stopsift](https://github.com/yunusemrejr/stopsift#quick-start)** · How much time did short stops cost? Motor current or similar signal. [Short stops](https://github.com/yunusemrejr/stopsift/blob/main/docs/shift-summary.txt)
- **[cyclejitter](https://github.com/yunusemrejr/cyclejitter#quick-start)** · Where are messages missing? PCAP or PCAPNG. [Message loss](https://github.com/yunusemrejr/cyclejitter/blob/main/docs/shift-summary.txt)

### Test a change

- **[swingtune](https://github.com/yunusemrejr/swingtune#quick-start)** · How much detail can the archive drop? Raw samples. [Points kept](https://github.com/yunusemrejr/swingtune/blob/main/docs/shift-summary.txt)
- **[trialscout](https://github.com/yunusemrejr/trialscout#quick-start)** · Which settings should we test next? Previous trial results. [Scrap estimate](https://github.com/yunusemrejr/trialscout/blob/main/docs/shift-summary.txt)
- **[fit2st](https://github.com/yunusemrejr/fit2st#quick-start)** · Can we estimate an unmeasured value? Historical inputs and target. [Hold-out error](https://github.com/yunusemrejr/fit2st/blob/main/docs/shift-summary.txt)

## One recording, two tools

Try a historian review with no plant connection. With current stable Rust and C/C++ compilers installed, run these commands in order in the same empty directory.

```sh
cargo install --git https://github.com/yunusemrejr/tagtwins --locked
cargo install --git https://github.com/yunusemrejr/swingtune --locked
tagtwins demo --json --twins-only --out report.html
swingtune tagtwins-demo.csv --tag TI-310.PV --tag TI-310_F.PV --export demo-settings.csv --no-open
```

1. **Check the pair.** The first analysis returns exit code `1` because it found pairs. Open `report.html` to see how `TI-310.PV` and `TI-310_F.PV` relate. One trace converts degrees Celsius to Fahrenheit.
2. **Compare compression.** Both traces retain 1,296 of 4,320 samples in the demo. The recommended deviations differ because the units differ. Compare the settings in `demo-settings.csv` with the report’s worst error for each signal.

Verify source addresses and engineering tolerances before acting on either result. Neither command changes the historian.

## Try the gallery

With stable Rust and C/C++ compilers installed, run these commands in the repository root.

```sh
cargo run --locked --example gallery -- gallery.html
```

Open `gallery.html` locally, or save **Demo HTML** above and open it in a browser. No scripts, server or internet connection are needed to read it.

1. **Find the outage.** Open **Inspect values** below the FT-204 plot. Of 61 samples, 51 have values and 10 are missing. The blank interval runs from 06:00 until the transmitter returns at 06:10.
2. **Check the extremes.** Jump to **Time series** using the report index. The tank plot takes a million readings. The inspector uses the series before it is reduced to screen width.
3. **Take the evidence with you.** Save the tag table as CSV or download the text summary. Mark the review checklist and print with it open to keep your notes on paper.

### Inside the library

- [plantbench](docs/command.md) is the command above, built on the four modules below.
- [table](docs/table.md) reads historian, PLC and logger exports. It aligns signals and records units, gaps and parsing decisions.
- [num](docs/numerics.md) supplies robust statistics, trend tests and linear algebra.
- [report](docs/report-api.md) renders one HTML file for desktop, phone and print.
- [output](src/output.rs) checks for input aliases and colliding destinations before writing.

![A report written with plantbench](docs/report.png)

## Use it in your own tool

```toml
[dependencies]
plantbench = { git = "https://github.com/yunusemrejr/plantbench", rev = "a164886512a74ae7686097fa464115fb96f621a7" }
```

```rust
use plantbench::report::{Report, Severity};
use plantbench::table::{read_series, SeriesOptions};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let table = read_series("line3.csv", &SeriesOptions::default())?;
    Report::new("mytool", "0.1.0")
        .title("Check of line3.csv")
        .check("Compare the signal count with the instrument register.")
        .verdict(Severity::Normal, &format!("{} signals read.", table.series.len()))
        .write(std::path::Path::new("line3.mytool.html"))?;
    Ok(())
}
```

This pins the library revision used by the 0.3.0 tools. Commit your `Cargo.lock` to keep dependency versions reproducible. See [reading files](docs/table.md), [numerics](docs/numerics.md), [building a report](docs/report-api.md). A C or C++ project can use `include/plb_stats.h`, `include/plb_linalg.hpp` and `csrc/plb_stats.c` directly, without Rust.

## Build and test

```sh
cargo test --locked
bash ci/sanitize.sh        # C and C++ kernels under AddressSanitizer and UBSan (needs clang)
```

It builds with stable Rust and a C/C++ compiler on Linux, macOS and Windows, on Intel and ARM.

## Licence and credits

MIT. Use it, change it, sell what you build with it.

Made by Yunus Emre Vurgun & Fable 5.2.
