//! A synthetic day at a pump station with one fault of each kind.

use plantbench::table::format_timestamp;
use std::fmt::Write as _;

pub const FILE: &str = "plantbench-demo.csv";

/// 2026-12-01 00:00:00 UTC, one row every 20 seconds for a day.
const START: f64 = 1_796_083_200.0;
const STEP: f64 = 20.0;
const ROWS: usize = 4320;

/// Row number at a time of day.
const fn at(hour: usize, minute: usize) -> usize {
    (hour * 60 + minute) * 3
}

pub fn csv() -> String {
    let mut state = 0x504C_414E_5442_4E43_u64;
    let mut noise = |size: f64| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        ((state >> 11) as f64 / 9_007_199_254_740_992.0 - 0.5) * 2.0 * size
    };
    let mut out = String::from(
        "time,FT-204.PV [m3/h],PT-118.PV [bar],TT-310.PV [degC],LT-202.PV [%],AT-415.PV [pH],FT-205.PV [m3/h],P-101.RUN,FQ-204.PV [m3],FIC-204.SP [m3/h]\n",
    );
    let mut total = 18_240.0;
    let mut held = 0.0;
    for row in 0..ROWS {
        let day = row as f64 / ROWS as f64;
        let wave = |cycles: f64| (day * cycles * std::f64::consts::TAU).sin();
        let mut flow = 118.0 + 9.0 * wave(3.0) + noise(1.6);
        let mut pressure = 6.2 + 0.35 * wave(5.0) + noise(0.06);
        let mut temperature = 64.0 + 2.5 * wave(2.0) + noise(0.25);
        let level = (78.0 + 27.0 * wave(4.0) + noise(0.8)).min(100.0);
        let acidity = 7.05 + 0.62 * day + noise(0.05);
        let other = 74.0 + 5.0 * wave(3.0) + noise(1.2);
        let running = u8::from(!(at(13, 0)..at(13, 40)).contains(&row));
        total += flow * STEP / 3600.0;
        // PT-118: single wild readings.
        if [at(3, 12), at(9, 47), at(17, 5)].contains(&row) {
            pressure = 16.0;
        }
        // TT-310: frozen from 14:30 to 16:00.
        if row == at(14, 30) {
            held = temperature;
        }
        if (at(14, 30)..at(16, 0)).contains(&row) {
            temperature = held;
        }
        // The logger was down from 20:10 to 20:16.
        if (at(20, 10)..at(20, 16)).contains(&row) {
            continue;
        }
        let _ = write!(out, "{},", format_timestamp(START + STEP * row as f64));
        // FT-204: no value from 06:00 to 06:10.
        if (at(6, 0)..at(6, 10)).contains(&row) {
            flow = f64::NAN;
        }
        if flow.is_finite() {
            let _ = write!(out, "{flow:.1}");
        }
        let _ = writeln!(
            out,
            ",{pressure:.2},{temperature:.2},{level:.1},{acidity:.2},{other:.1},{running},{total:.1},120"
        );
    }
    out
}
