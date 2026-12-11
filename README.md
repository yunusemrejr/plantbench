![plantbench — industrial time series, numerics and offline reports](docs/overview.svg)

# plantbench

**Read a historian export, analyse the signals and write one portable HTML report.** The ten command-line tools below share this Rust library and its C and C++ kernels.

[Find a tool](#the-tools) · [Worked example](#one-recording-two-tools) · [Gallery](#try-the-gallery) · [CSV guide](docs/table.md) · [Numerics](docs/numerics.md) · [Report API](docs/report-api.md) · [Tests](https://github.com/yunusemrejr/plantbench/actions/workflows/ci.yml)

## The tools

Choose a question to see a reproducible demo. The commands below use the 0.2.0 applications. Each demo generates synthetic data and runs offline.

| What do you need to know? | Start with | Tool | Output to inspect |
| --- | --- | --- | --- |
| How far apart are the clocks? | Two recordings | [clockmend](https://github.com/yunusemrejr/clockmend#quick-start) | Signed time corrections |
| Which tags carry the same measurement? | Historian CSV | [tagtwins](https://github.com/yunusemrejr/tagtwins#quick-start) | Candidate pairs, conversion and lag |
| Where are the naming mistakes? | One or two tag lists | [taggrammar](https://github.com/yunusemrejr/taggrammar#quick-start) | Flagged names and proposed mappings |
| Which signal changed first? | Recording around a shutdown | [tripsleuth](https://github.com/yunusemrejr/tripsleuth#quick-start) | Ranked onset times |
| Which movement became slower? | PLC event log | [stepdrift](https://github.com/yunusemrejr/stepdrift#quick-start) | Delay change by step |
| How much time did short stops cost? | Motor current or similar signal | [stopsift](https://github.com/yunusemrejr/stopsift#quick-start) | State timeline and stop durations |
| Where are messages missing? | PCAP or PCAPNG | [cyclejitter](https://github.com/yunusemrejr/cyclejitter#quick-start) | Counter evidence and timing gaps |
| How much detail can the archive drop? | Raw samples | [swingtune](https://github.com/yunusemrejr/swingtune#quick-start) | Retained points and reconstruction error |
| Which settings should we test next? | Previous trial results | [trialscout](https://github.com/yunusemrejr/trialscout#quick-start) | Proposed trials and uncertainty |
| Can we estimate an unmeasured value? | Historical inputs and target | [fit2st](https://github.com/yunusemrejr/fit2st#quick-start) | Structured Text, C and test vectors |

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

Open `gallery.html` locally. It plots a million synthetic readings, including a transmitter outage. Use the index to jump to the tag table or hide charts while scanning findings. Printing restores all charts.

| Start with | Use | Result |
| --- | --- | --- |
| Historian, PLC or logger export | [table](docs/table.md) | Aligned columns, units, quality gaps and a record of parsing decisions |
| Sample arrays | [num](docs/numerics.md) | Robust statistics, trend tests and linear algebra |
| Findings, charts and tables | [report](docs/report-api.md) | A standalone, script-free report for desktop, phone and paper |
| Multiple output paths | [output](src/output.rs) | A check for input aliases and colliding destinations before writing |

![A report written with plantbench](docs/report.png)

## Use it in your own tool

```toml
[dependencies]
plantbench = { git = "https://github.com/yunusemrejr/plantbench", rev = "430eb5c1885f5d9644f207ad4e6ef1a368870570" }
```

```rust
use plantbench::report::{Report, Severity};
use plantbench::table::{read_series, SeriesOptions};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let table = read_series("line3.csv", &SeriesOptions::default())?;
    Report::new("mytool", "0.1.0")
        .title("Check of line3.csv")
        .verdict(Severity::Normal, &format!("{} signals read.", table.series.len()))
        .write(std::path::Path::new("line3.mytool.html"))?;
    Ok(())
}
```

This pins the library revision used by the 0.2.0 tools. Commit your `Cargo.lock` to keep dependency versions reproducible. See [reading files](docs/table.md), [numerics](docs/numerics.md), [building a report](docs/report-api.md). A C or C++ project can use `include/plb_stats.h`, `include/plb_linalg.hpp` and `csrc/plb_stats.c` directly, without Rust.

## Build and test

```sh
cargo test --locked
bash ci/sanitize.sh        # C and C++ kernels under AddressSanitizer and UBSan (needs clang)
```

It builds with stable Rust and a C/C++ compiler on Linux, macOS and Windows, on Intel and ARM.

## Licence and credits

MIT. Use it, change it, sell what you build with it.

Made by Yunus Emre Vurgun & Fable 5.2.
