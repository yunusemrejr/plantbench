# plantbench

The shared library behind ten small tools for people who work with machines and plants.

Each tool answers one question from a file you already have, such as "which measurement went wrong first?" or "which step of this machine is getting slower?". They all need the same three things, and those live here:

- **A reader for plant data files.** CSV exports from historians, PLCs and data loggers come in every shape: commas or semicolons, decimal commas, a dozen date formats, UTF-16, junk lines above the header, one column per signal or one row per reading. `plantbench::table` works the shape out and tells you what it assumed.
- **Numerics in C and C++.** Robust statistics, trend tests, clustering and small linear algebra, written so the same code can run on a gateway or a controller. No allocation in the C part, and every routine is tested against known answers under memory-safety checkers.
- **A report page.** `plantbench::report` writes one self-contained HTML file with charts drawn as inline SVG. It opens on a plant PC with no internet, prints on A4 and reads on a phone. Colour is kept for what is abnormal, as on a well-designed control-room screen.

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
plantbench = { git = "https://github.com/yunusemrejr/plantbench", tag = "v0.1.0" }
```

```rust
use plantbench::report::{Report, Severity};
use plantbench::table::{read_series, SeriesOptions};

let table = read_series("line3.csv", &SeriesOptions::default())?;
Report::new("mytool", "0.1.0")
    .title("Check of line3.csv")
    .verdict(Severity::Normal, &format!("{} signals read.", table.series.len()))
    .write(std::path::Path::new("line3.mytool.html"))?;
```

The guides are short: [reading files](docs/table.md), [numerics](docs/numerics.md), [building a report](docs/report-api.md). A C or C++ project can use `include/plb_stats.h`, `include/plb_linalg.hpp` and `csrc/plb_stats.c` directly, without Rust.

## Build and test

```sh
cargo test
bash ci/sanitize.sh        # C and C++ kernels under AddressSanitizer and UBSan (needs clang)
cargo run --example gallery -- gallery.html
```

It builds with stable Rust and a C/C++ compiler on Linux, macOS and Windows, on Intel and ARM.

## Licence and credits

MIT. Use it, change it, sell what you build with it.

Made by Yunus Emre Vurgun & Fable 5.2.
