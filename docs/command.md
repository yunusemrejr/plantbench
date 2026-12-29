# The plantbench command

`plantbench export.csv` takes a first look at any export the
[table reader](table.md) understands. It looks for faults in the *data*: things
that make an average, a trend or a model wrong before anyone looks at the
process.

![The first finding of the demo report: all nine signals have no readings for six minutes](first-look.png)

```text
plantbench export.csv [options]
plantbench demo

--tag NAME       check only this signal; repeat for more
--out FILE       where to write the report
                 (default: export.plantbench.html beside the input)
--json           print the result as JSON; the report is written only with --out
--no-open        do not open the report in a browser
--day-first      read 03/04/2024 as 3 April
--month-first    read 03/04/2024 as 4 March
```

Exit code `0`: nothing to review. `1`: something to review. `2`: could not run,
with the reason on stderr. The input is never changed, and an `--out` that
would overwrite it is refused. Without arguments the command asks for a file,
so it also works by double-click or by dropping a file on it.

## What it looks for

| Finding | Level | Rule |
| --- | --- | --- |
| No values | Warning | a named column without any usable number; an empty column for remarks is ignored |
| Gap | Warning | more than 3 usual intervals without a reading; also a signal that starts late or stops early |
| Stuck | Warning | one value at least 30 times in a row, and 20 times longer than the signal usually holds one; not zero or a lowest or highest value it returns to, where a machine rests |
| Range limit | Warning | at least 1 % of the readings on the highest or lowest value, 10 times more than on the next one, reached gradually |
| Spikes | Note | one or two readings, 10 times further from their neighbours than 95 % of the readings, after which the signal returns |
| Drift | Note | medians of up to 48 blocks of time rise or fall almost without exception (Kendall's tau 0.85), along a straight line, by 3 times the scatter |

How a signal behaves decides which rules apply:

| Behaves as | Recognised by | Checked for |
| --- | --- | --- |
| measurement | everything else | all of the above |
| state | fewer than 20 different values: a state, a mode, a setpoint | gaps |
| counter | only rises, apart from resets | gaps |
| constant | one value; listed under the signal table | gaps |

- **Sampled evenly or on change.** A signal is sampled evenly when nine in ten
  intervals are at most 1.5 times the median. A historian that stores a point
  only when the value moves leaves long intervals on purpose, so such a signal
  gets no gap findings. The signal table says "on change".
- **Shared gaps are one finding.** Signals that go missing together point to the
  logger or the network, a single one to its transmitter.
- **Bad quality counts as missing**, because the reader blanks it. See the
  [quality column](table.md).

## What it cannot tell

- A column of text is not a signal, so a tag that recorded only messages such as
  `Bad Input` is not listed. Compare the signal count with what you asked for.
- A clean result means that these patterns are absent, not that the readings are
  right. A transmitter with a wrong range passes every rule.
- A swing slower than the recording looks like a drift. So does a real change of
  the process. That is why drift is a note, and why the report asks for a second
  instrument or a sample.
- The rules were tuned on synthetic signals. On 1,000 recordings each of white
  noise, slowly wandering signals (AR(1), random walk), sawtooth tanks and
  on/off heating they raised nothing. Signals with naturally heavy tails do
  raise spikes.

## JSON

`--json` prints one object:

```text
{ "tool", "version", "input", "sha256",
  "from", "to",                  seconds; Unix time for a calendar axis
  "rows",                        points on the shared time axis
  "signals":  [ { "name", "unit", "readings", "kind", "interval",
                  "min", "median", "max", "regular" } ],
  "findings": [ { "check", "severity", "signals": [names], "title",
                  "places": [ { "from", "to" } ] } ],
  "notes":    [ what the reader decided or repaired ] }
```

`check` is one of `no values`, `gap`, `stuck`, `range limit`, `spikes`,
`drift`. A number that does not exist is `null`. `places` holds each gap or
stuck stretch, each spike as an instant, and the whole recording for a range
limit or a drift.
