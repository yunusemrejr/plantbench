![plantbench — industrial time series, numerics and offline reports](docs/overview.svg)

# plantbench

**Read a historian export, analyse the signals and write one portable HTML report.** The ten command-line tools below share this Rust library and its C and C++ kernels.

[Try the gallery](#try-the-gallery) · [Find a tool](#the-tools) · [CSV guide](docs/table.md) · [Numerics](docs/numerics.md) · [Report API](docs/report-api.md) · [Tests](https://github.com/yunusemrejr/plantbench/actions/workflows/ci.yml)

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

## The tools

- [tripsleuth](https://github.com/yunusemrejr/tripsleuth): after a shutdown, shows which measurements went wrong first.
- [stepdrift](https://github.com/yunusemrejr/stepdrift): finds the step of a machine cycle that is getting slower.
- [swingtune](https://github.com/yunusemrejr/swingtune): recommends how much detail a data archive can leave out for each signal.
- [fit2st](https://github.com/yunusemrejr/fit2st): learns a formula from past data and writes it as controller code.
- [cyclejitter](https://github.com/yunusemrejr/cyclejitter): checks from a network recording whether devices talk on time.
- [stopsift](https://github.com/yunusemrejr/stopsift): counts running time, cycles and short stops from one signal.
- [taggrammar](https://github.com/yunusemrejr/taggrammar): finds misspelt signal names and matches old names to new ones.
- [trialscout](https://github.com/yunusemrejr/trialscout): suggests the next machine settings to try.
- [tagtwins](https://github.com/yunusemrejr/tagtwins): finds differently named signals that show the same sensor.
- [clockmend](https://github.com/yunusemrejr/clockmend): puts two recordings with disagreeing clocks on one clock.

## Use it in your own tool

```toml
[dependencies]
plantbench = { git = "https://github.com/yunusemrejr/plantbench", branch = "main" }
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

Commit your Cargo.lock to keep the exact revision. See [reading files](docs/table.md), [numerics](docs/numerics.md), [building a report](docs/report-api.md). A C or C++ project can use `include/plb_stats.h`, `include/plb_linalg.hpp` and `csrc/plb_stats.c` directly, without Rust.

## Build and test

```sh
cargo test --locked
bash ci/sanitize.sh        # C and C++ kernels under AddressSanitizer and UBSan (needs clang)
```

It builds with stable Rust and a C/C++ compiler on Linux, macOS and Windows, on Intel and ARM.

## Licence and credits

MIT. Use it, change it, sell what you build with it.

Made by Yunus Emre Vurgun & Fable 5.2.
