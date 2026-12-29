//! Safe wrappers over the C statistics kernel in `include/plb_stats.h`.
//!
//! Callers work with slices and `Result`; every pointer, element count and
//! scratch buffer is handled here, so no user of this module needs `unsafe`.
//! The C kernel never allocates: this module sizes, allocates and frees the
//! working memory, and turns a non-zero C status into an [`Error`].
//!
//! ```
//! use plantbench::num;
//!
//! let samples = [18.4, 18.6, f64::NAN, 18.5, 19.1];
//! assert_eq!(num::finite_count(&samples), 4);
//! assert!((num::mean(&samples).unwrap() - 18.65).abs() < 1e-12);
//! assert!((num::median(&samples).unwrap() - 18.55).abs() < 1e-12);
//! ```
//!
//! Memory is fallible: a scratch size that overflows the address space or a
//! buffer that cannot be reserved returns an [`Error`] instead of aborting.
//! All kernels are deterministic and thread-safe; the C library keeps no
//! global state.

use std::ffi::{c_char, c_int, CStr};
use std::fmt;

// Status codes from `plb_stats.h`.
const PLB_OK: c_int = 0;
const PLB_ERR_ARG: c_int = -2;
const PLB_ERR_NODATA: c_int = -3;
const PLB_ERR_DEGEN: c_int = -4;

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
struct RawLinFit {
    slope: f64,
    intercept: f64,
    r2: f64,
    n: usize,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
struct RawSenFit {
    slope: f64,
    intercept: f64,
    n: usize,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
struct RawMannKendall {
    s: i64,
    n: usize,
    tau: f64,
    var_s: f64,
    z: f64,
    p_value: f64,
    trend: c_int,
}

extern "C" {
    fn plb_status_string(status: c_int) -> *const c_char;
    fn plb_finite_count(x: *const f64, n: usize) -> usize;

    fn plb_mean(x: *const f64, n: usize, out: *mut f64) -> c_int;
    fn plb_variance(x: *const f64, n: usize, sample: c_int, out: *mut f64) -> c_int;

    fn plb_quantile_scratch(n: usize) -> usize;
    fn plb_quantile(
        x: *const f64,
        n: usize,
        q: f64,
        out: *mut f64,
        scratch: *mut f64,
        scratch_n: usize,
    ) -> c_int;
    fn plb_median(
        x: *const f64,
        n: usize,
        out: *mut f64,
        scratch: *mut f64,
        scratch_n: usize,
    ) -> c_int;

    fn plb_mad_scratch(n: usize) -> usize;
    fn plb_mad(
        x: *const f64,
        n: usize,
        out: *mut f64,
        scratch: *mut f64,
        scratch_n: usize,
    ) -> c_int;

    fn plb_robust_z(
        x: *const f64,
        n: usize,
        z: *mut f64,
        scratch: *mut f64,
        scratch_n: usize,
    ) -> c_int;

    fn plb_pearson(x: *const f64, y: *const f64, n: usize, out: *mut f64) -> c_int;

    fn plb_spearman_scratch(n: usize) -> usize;
    fn plb_spearman(
        x: *const f64,
        y: *const f64,
        n: usize,
        out: *mut f64,
        scratch: *mut f64,
        scratch_n: usize,
    ) -> c_int;

    fn plb_autocorr(x: *const f64, n: usize, max_lag: usize, out: *mut f64) -> c_int;

    fn plb_cusum(
        x: *const f64,
        n: usize,
        target: f64,
        slack: f64,
        cusum_hi: *mut f64,
        cusum_lo: *mut f64,
    ) -> c_int;

    fn plb_linreg(x: *const f64, y: *const f64, n: usize, out: *mut RawLinFit) -> c_int;

    fn plb_theil_sen_scratch(n: usize) -> usize;
    fn plb_theil_sen(
        x: *const f64,
        y: *const f64,
        n: usize,
        out: *mut RawSenFit,
        scratch: *mut f64,
        scratch_n: usize,
    ) -> c_int;

    fn plb_kmeans_scratch(k: usize) -> usize;
    fn plb_kmeans_1d(
        x: *const f64,
        n: usize,
        k: usize,
        max_iter: usize,
        tol: f64,
        centroids: *mut f64,
        assign: *mut c_int,
        wcss: *mut f64,
        iterations: *mut usize,
        scratch: *mut f64,
        scratch_n: usize,
    ) -> c_int;

    fn plb_mann_kendall_scratch(n: usize) -> usize;
    fn plb_mann_kendall(
        x: *const f64,
        n: usize,
        out: *mut RawMannKendall,
        scratch: *mut f64,
        scratch_n: usize,
    ) -> c_int;
}

/// Why a statistics kernel did not produce a value.
///
/// The variants mirror the documented C statuses (`PLB_ERR_*`) and add the
/// failures that belong to the Rust side: mismatched paired slices and
/// working memory that could not be reserved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// Fewer finite values than the statistic needs.
    NoData,
    /// The statistic is undefined on this data: a constant input, zero
    /// variance, or a median absolute deviation of zero.
    Degenerate,
    /// A parameter was outside its documented range.
    InvalidArgument(&'static str),
    /// Slices that must be paired element by element differ in length.
    LengthMismatch { x: usize, y: usize },
    /// A scratch or output buffer could not be allocated.
    Allocation {
        /// What the buffer is for, for example `"spearman scratch"`.
        what: &'static str,
        /// Number of `f64` elements requested.
        elements: usize,
    },
    /// A size computation exceeded the platform's address space.
    Overflow(&'static str),
    /// The C kernel returned a status this wrapper does not map.
    Kernel {
        /// The C function that failed.
        function: &'static str,
        /// Its raw status code.
        status: i32,
    },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoData => write!(f, "not enough finite values to compute this statistic"),
            Self::Degenerate => write!(
                f,
                "the statistic is undefined on this data (constant input or zero scale)"
            ),
            Self::InvalidArgument(what) => write!(f, "invalid argument: {what}"),
            Self::LengthMismatch { x, y } => {
                write!(f, "paired inputs differ in length: x has {x}, y has {y}")
            }
            Self::Allocation { what, elements } => {
                write!(f, "could not allocate {elements} values for {what}")
            }
            Self::Overflow(what) => write!(f, "{what} size overflowed the address space"),
            Self::Kernel { function, status } => write!(
                f,
                "{function} failed with status {status} ({})",
                status_string(*status)
            ),
        }
    }
}

impl std::error::Error for Error {}

/// Result type used by every kernel wrapper.
pub type Result<T> = std::result::Result<T, Error>;

/// Human-readable text for a raw C status code, for example in a log line.
///
/// The C library documents static storage, so the returned string lives for
/// the whole program and an unknown code yields `"unknown status"` rather
/// than a pointer panic.
pub fn status_string(status: i32) -> &'static str {
    let text = unsafe { plb_status_string(status as c_int) };
    if text.is_null() {
        return "unknown status";
    }
    unsafe { CStr::from_ptr(text) }
        .to_str()
        .unwrap_or("unknown status")
}

/// Number of finite values (not `NaN`, not infinite) in `x`.
pub fn finite_count(x: &[f64]) -> usize {
    // An empty slice has a valid dangling pointer; n = 0 is never dereferenced.
    unsafe { plb_finite_count(x.as_ptr(), x.len()) }
}

/// Arithmetic mean of the finite values in `x`.
pub fn mean(x: &[f64]) -> Result<f64> {
    let mut out = 0.0;
    check("plb_mean", unsafe {
        plb_mean(x.as_ptr(), x.len(), &mut out)
    })?;
    Ok(out)
}

/// Variance of the finite values in `x`.
///
/// `sample` selects the unbiased estimator (divide by `m - 1`, needs at
/// least two finite values) instead of the population estimator (divide by
/// `m`).
pub fn variance(x: &[f64], sample: bool) -> Result<f64> {
    let mut out = 0.0;
    check("plb_variance", unsafe {
        plb_variance(x.as_ptr(), x.len(), sample as c_int, &mut out)
    })?;
    Ok(out)
}

/// Scratch length, in `f64`, that [`quantile`] and [`median`] need for `n`
/// input values.
pub fn quantile_scratch_len(n: usize) -> Result<usize> {
    scratch_len("quantile scratch", unsafe { plb_quantile_scratch(n) })
}

/// `q`-th quantile of the finite values in `x`, with linear interpolation
/// between order statistics (the method spreadsheets and NumPy call R type 7).
///
/// `q` must lie in `0.0..=1.0`.
pub fn quantile(x: &[f64], q: f64) -> Result<f64> {
    if !q.is_finite() || !(0.0..=1.0).contains(&q) {
        return Err(Error::InvalidArgument("q must be between 0 and 1"));
    }
    let need = quantile_scratch_len(x.len())?;
    let mut scratch = allocate("quantile scratch", need)?;
    let mut out = 0.0;
    check("plb_quantile", unsafe {
        plb_quantile(
            x.as_ptr(),
            x.len(),
            q,
            &mut out,
            scratch.as_mut_ptr(),
            scratch.len(),
        )
    })?;
    Ok(out)
}

/// Median of the finite values in `x`; the same as [`quantile`] with `q = 0.5`.
pub fn median(x: &[f64]) -> Result<f64> {
    let need = quantile_scratch_len(x.len())?;
    let mut scratch = allocate("median scratch", need)?;
    let mut out = 0.0;
    check("plb_median", unsafe {
        plb_median(
            x.as_ptr(),
            x.len(),
            &mut out,
            scratch.as_mut_ptr(),
            scratch.len(),
        )
    })?;
    Ok(out)
}

/// Scratch length, in `f64`, that [`mad`] and [`robust_z`] need for `n`
/// input values.
pub fn mad_scratch_len(n: usize) -> Result<usize> {
    scratch_len("MAD scratch", unsafe { plb_mad_scratch(n) })
}

/// Median absolute deviation of the finite values in `x`.
///
/// This is the raw MAD, `median(|x - median(x)|)`; multiply by 1.4826 for a
/// Gaussian-consistent estimate of sigma.
pub fn mad(x: &[f64]) -> Result<f64> {
    let need = mad_scratch_len(x.len())?;
    let mut scratch = allocate("MAD scratch", need)?;
    let mut out = 0.0;
    check("plb_mad", unsafe {
        plb_mad(
            x.as_ptr(),
            x.len(),
            &mut out,
            scratch.as_mut_ptr(),
            scratch.len(),
        )
    })?;
    Ok(out)
}

/// Robust z-score of every value in `x`, aligned to the input.
///
/// Missing values become `NaN` in the output. The score is
/// `0.6745 * (x[i] - median) / MAD`, so a value of 3 is roughly three robust
/// standard deviations from the middle. Returns [`Error::Degenerate`] when
/// the MAD is zero (more than half the values are identical).
pub fn robust_z(x: &[f64]) -> Result<Vec<f64>> {
    let need = mad_scratch_len(x.len())?;
    let mut scratch = allocate("MAD scratch", need)?;
    let mut z = allocate("robust z scores", x.len())?;
    check("plb_robust_z", unsafe {
        plb_robust_z(
            x.as_ptr(),
            x.len(),
            z.as_mut_ptr(),
            scratch.as_mut_ptr(),
            scratch.len(),
        )
    })?;
    Ok(z)
}

/// Pearson correlation of the pairs `(x[i], y[i])` where both are finite.
pub fn pearson(x: &[f64], y: &[f64]) -> Result<f64> {
    paired_lengths(x, y)?;
    let mut out = 0.0;
    check("plb_pearson", unsafe {
        plb_pearson(x.as_ptr(), y.as_ptr(), x.len(), &mut out)
    })?;
    Ok(out)
}

/// Scratch length, in `f64`, that [`spearman`] needs for `n` pairs.
pub fn spearman_scratch_len(n: usize) -> Result<usize> {
    scratch_len("Spearman scratch", unsafe { plb_spearman_scratch(n) })
}

/// Spearman rank correlation of the pairs `(x[i], y[i])` where both are
/// finite. Ties receive the average of the ranks they span.
pub fn spearman(x: &[f64], y: &[f64]) -> Result<f64> {
    paired_lengths(x, y)?;
    let need = spearman_scratch_len(x.len())?;
    let mut scratch = allocate("Spearman scratch", need)?;
    let mut out = 0.0;
    check("plb_spearman", unsafe {
        plb_spearman(
            x.as_ptr(),
            y.as_ptr(),
            x.len(),
            &mut out,
            scratch.as_mut_ptr(),
            scratch.len(),
        )
    })?;
    Ok(out)
}

/// Sample autocorrelation of `x` for lags `0..=max_lag`.
///
/// Returns `max_lag + 1` values: `out[0]` is 1.0 (the series against
/// itself), `out[L]` is the correlation at lag `L`. Lags with no usable pair
/// are `NaN`. `max_lag` must be smaller than `x.len()`.
pub fn autocorrelation(x: &[f64], max_lag: usize) -> Result<Vec<f64>> {
    if max_lag >= x.len() {
        return Err(Error::InvalidArgument(
            "max_lag must be smaller than the series length",
        ));
    }
    let len = max_lag
        .checked_add(1)
        .ok_or(Error::Overflow("autocorrelation output"))?;
    let mut out = allocate("autocorrelation", len)?;
    check("plb_autocorr", unsafe {
        plb_autocorr(x.as_ptr(), x.len(), max_lag, out.as_mut_ptr())
    })?;
    Ok(out)
}

/// Two-sided tabular CUSUM (Brown) around `target` with allowance `slack`,
/// usually half the process standard deviation.
///
/// `hi` and `lo` each have one value per input element and are `NaN` where
/// the input was missing; the running sums carry across a gap unchanged.
#[derive(Debug, Clone, PartialEq)]
pub struct Cusum {
    /// Upper cumulative sum: `max(0, hi[i-1] + x[i] - target - slack)`.
    pub hi: Vec<f64>,
    /// Lower cumulative sum: `max(0, lo[i-1] + target - slack - x[i])`.
    pub lo: Vec<f64>,
}

/// Two-sided tabular CUSUM of `x`.
pub fn cusum(x: &[f64], target: f64, slack: f64) -> Result<Cusum> {
    if !target.is_finite() {
        return Err(Error::InvalidArgument("target must be finite"));
    }
    if !slack.is_finite() {
        return Err(Error::InvalidArgument("slack must be finite"));
    }
    let mut hi = allocate("CUSUM upper sum", x.len())?;
    let mut lo = allocate("CUSUM lower sum", x.len())?;
    check("plb_cusum", unsafe {
        plb_cusum(
            x.as_ptr(),
            x.len(),
            target,
            slack,
            hi.as_mut_ptr(),
            lo.as_mut_ptr(),
        )
    })?;
    Ok(Cusum { hi, lo })
}

/// Ordinary least squares line `y = intercept + slope * x`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LinearFit {
    /// Slope `b` in `y = a + b x`.
    pub slope: f64,
    /// Intercept `a`.
    pub intercept: f64,
    /// Coefficient of determination, or `None` when `y` is constant and
    /// `r²` has no meaning.
    pub r2: Option<f64>,
    /// Number of pairs that were finite and therefore used.
    pub pairs: usize,
}

/// Least-squares line through the finite pairs `(x[i], y[i])`.
pub fn linear_regression(x: &[f64], y: &[f64]) -> Result<LinearFit> {
    paired_lengths(x, y)?;
    let mut raw = RawLinFit::default();
    check("plb_linreg", unsafe {
        plb_linreg(x.as_ptr(), y.as_ptr(), x.len(), &mut raw)
    })?;
    Ok(LinearFit {
        slope: raw.slope,
        intercept: raw.intercept,
        r2: if raw.r2.is_nan() { None } else { Some(raw.r2) },
        pairs: raw.n,
    })
}

/// Theil-Sen robust trend line `y = intercept + slope * x`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TheilSenFit {
    /// Median of all pairwise slopes.
    pub slope: f64,
    /// Intercept from the medians: `median(y) - slope * median(x)`.
    pub intercept: f64,
    /// Number of points used.
    pub points: usize,
}

/// Scratch length, in `f64`, that [`theil_sen`] and [`theil_sen_xy`] need
/// for `n` points: `n + n*(n-1)/2` up to 64 points and `max(2080, 12*n)` above,
/// where the median slope is selected without listing every slope.
pub fn theil_sen_scratch_len(n: usize) -> Result<usize> {
    scratch_len("Theil-Sen scratch", unsafe { plb_theil_sen_scratch(n) })
}

fn theil_sen_with(x: *const f64, y: &[f64], n: usize) -> Result<TheilSenFit> {
    let need = theil_sen_scratch_len(n)?;
    let mut scratch = allocate("Theil-Sen scratch", need)?;
    let mut raw = RawSenFit::default();
    check("plb_theil_sen", unsafe {
        plb_theil_sen(
            x,
            y.as_ptr(),
            n,
            &mut raw,
            scratch.as_mut_ptr(),
            scratch.len(),
        )
    })?;
    Ok(TheilSenFit {
        slope: raw.slope,
        intercept: raw.intercept,
        points: raw.n,
    })
}

/// Theil-Sen trend of `y` against its sample index (`x[i] = i`), the usual
/// case for a time-indexed sensor series.
pub fn theil_sen(y: &[f64]) -> Result<TheilSenFit> {
    theil_sen_with(std::ptr::null(), y, y.len())
}

/// Theil-Sen trend of `y` against an explicit `x`, over points where both
/// are finite. Pairs with equal `x` are skipped.
pub fn theil_sen_xy(x: &[f64], y: &[f64]) -> Result<TheilSenFit> {
    paired_lengths(x, y)?;
    theil_sen_with(x.as_ptr(), y, y.len())
}

/// Scratch length, in `f64`, that [`kmeans_1d`] needs for `k` clusters.
pub fn kmeans_scratch_len(k: usize) -> Result<usize> {
    scratch_len("k-means scratch", unsafe { plb_kmeans_scratch(k) })
}

/// One-dimensional k-means clustering.
#[derive(Debug, Clone, PartialEq)]
pub struct KMeans {
    /// Cluster centres, ascending.
    pub centroids: Vec<f64>,
    /// Cluster number for each input value, `-1` where the value was missing.
    pub assignments: Vec<i32>,
    /// Within-cluster sum of squares.
    pub wcss: f64,
    /// Number of Lloyd iterations that ran.
    pub iterations: usize,
}

/// Lloyd's algorithm on the finite values of `x` with `k` clusters.
///
/// The initial centres are deterministic (midpoints of `k` equal divisions of
/// `[min, max]`), so repeated runs give identical results. `k` must be at
/// least 1 and no larger than the number of finite values, `max_iter` at
/// least 1 and `tol` positive.
pub fn kmeans_1d(x: &[f64], k: usize, max_iter: usize, tol: f64) -> Result<KMeans> {
    if k == 0 {
        return Err(Error::InvalidArgument("k must be at least 1"));
    }
    if k > c_int::MAX as usize {
        return Err(Error::InvalidArgument(
            "k is too large for the kernel's int assignments",
        ));
    }
    let finite = finite_count(x);
    if k > finite {
        return Err(Error::InvalidArgument(
            "k exceeds the number of finite values",
        ));
    }
    if max_iter == 0 {
        return Err(Error::InvalidArgument("max_iter must be at least 1"));
    }
    if !tol.is_finite() || tol <= 0.0 {
        return Err(Error::InvalidArgument("tol must be positive and finite"));
    }

    let need = kmeans_scratch_len(k)?;
    let mut scratch = allocate("k-means scratch", need)?;
    let mut centroids = allocate("k-means centroids", k)?;
    let mut assignments = zeroed_int("k-means assignments", x.len())?;
    let mut wcss = 0.0;
    let mut iterations = 0usize;
    check("plb_kmeans_1d", unsafe {
        plb_kmeans_1d(
            x.as_ptr(),
            x.len(),
            k,
            max_iter,
            tol,
            centroids.as_mut_ptr(),
            assignments.as_mut_ptr(),
            &mut wcss,
            &mut iterations,
            scratch.as_mut_ptr(),
            scratch.len(),
        )
    })?;
    let assignments: Vec<i32> = assignments;
    Ok(KMeans {
        centroids,
        assignments,
        wcss,
        iterations,
    })
}

/// Direction of a Mann-Kendall trend.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trend {
    /// `trend == -1` in the C result.
    Decreasing,
    /// `trend == 0` in the C result.
    Flat,
    /// `trend == 1` in the C result.
    Increasing,
}

/// Mann-Kendall nonparametric trend test.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MannKendall {
    /// The Mann-Kendall statistic `S`.
    pub s: i64,
    /// Number of finite samples used.
    pub n: usize,
    /// Kendall's tau, `S / (n*(n-1)/2)`.
    pub tau: f64,
    /// Tie-corrected variance of `S`.
    pub var_s: f64,
    /// Continuity-corrected normal score.
    pub z: f64,
    /// Two-sided p-value from the normal approximation.
    pub p_value: f64,
    /// Direction of the trend.
    pub trend: Trend,
}

/// Scratch length, in `f64`, that [`mann_kendall`] needs for `n` values.
pub fn mann_kendall_scratch_len(n: usize) -> Result<usize> {
    scratch_len("Mann-Kendall scratch", unsafe {
        plb_mann_kendall_scratch(n)
    })
}

/// Mann-Kendall trend test on the finite values of `x`, in original order.
///
/// The p-value uses the normal approximation with tie correction and is only
/// meaningful for roughly ten or more samples; treat smaller samples as weak
/// evidence.
pub fn mann_kendall(x: &[f64]) -> Result<MannKendall> {
    let need = mann_kendall_scratch_len(x.len())?;
    let mut scratch = allocate("Mann-Kendall scratch", need)?;
    let mut raw = RawMannKendall::default();
    check("plb_mann_kendall", unsafe {
        plb_mann_kendall(
            x.as_ptr(),
            x.len(),
            &mut raw,
            scratch.as_mut_ptr(),
            scratch.len(),
        )
    })?;
    let trend = match raw.trend {
        -1 => Trend::Decreasing,
        0 => Trend::Flat,
        1 => Trend::Increasing,
        other => {
            return Err(Error::Kernel {
                function: "plb_mann_kendall",
                status: other,
            })
        }
    };
    Ok(MannKendall {
        s: raw.s,
        n: raw.n,
        tau: raw.tau,
        var_s: raw.var_s,
        z: raw.z,
        p_value: raw.p_value,
        trend,
    })
}

/// Map a C status to `Ok(())` or the matching [`Error`].
fn check(function: &'static str, status: c_int) -> Result<()> {
    match status {
        PLB_OK => Ok(()),
        PLB_ERR_NODATA => Err(Error::NoData),
        PLB_ERR_DEGEN => Err(Error::Degenerate),
        PLB_ERR_ARG => Err(Error::InvalidArgument("the C kernel rejected a parameter")),
        other => Err(Error::Kernel {
            function,
            status: other,
        }),
    }
}

/// Reject a scratch length the C helper flagged as overflowing (`SIZE_MAX`).
fn scratch_len(what: &'static str, len: usize) -> Result<usize> {
    if len == usize::MAX {
        return Err(Error::Overflow(what));
    }
    Ok(len)
}

/// Allocate `len` zeroed `f64` values, returning a useful error on failure.
fn allocate(what: &'static str, len: usize) -> Result<Vec<f64>> {
    let mut buffer = Vec::new();
    buffer
        .try_reserve_exact(len)
        .map_err(|_| Error::Allocation {
            what,
            elements: len,
        })?;
    buffer.resize(len, 0.0);
    Ok(buffer)
}

/// Allocate `len` zeroed `c_int` values, returning a useful error on failure.
fn zeroed_int(what: &'static str, len: usize) -> Result<Vec<c_int>> {
    let mut buffer = Vec::new();
    buffer
        .try_reserve_exact(len)
        .map_err(|_| Error::Allocation {
            what,
            elements: len,
        })?;
    buffer.resize(len, 0);
    Ok(buffer)
}

/// Paired inputs must have the same number of elements.
fn paired_lengths(x: &[f64], y: &[f64]) -> Result<()> {
    if x.len() != y.len() {
        return Err(Error::LengthMismatch {
            x: x.len(),
            y: y.len(),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() <= 1e-12 * a.abs().max(1.0)
    }

    #[test]
    fn counts_finite_values() {
        assert_eq!(finite_count(&[]), 0);
        assert_eq!(finite_count(&[1.0, f64::NAN, f64::INFINITY, 2.0]), 2);
    }

    #[test]
    fn mean_skips_missing() {
        assert!(close(mean(&[1.0, 2.0, 3.0]).unwrap(), 2.0));
        assert!(close(mean(&[1.0, f64::NAN, 3.0]).unwrap(), 2.0));
        assert_eq!(mean(&[f64::NAN]), Err(Error::NoData));
    }

    #[test]
    fn variance_sample_and_population() {
        let x = [1.0, 2.0, 3.0, 4.0];
        assert!(close(variance(&x, true).unwrap(), 5.0 / 3.0));
        assert!(close(variance(&x, false).unwrap(), 1.25));
        assert_eq!(variance(&[1.0], true), Err(Error::NoData));
    }

    #[test]
    fn order_statistics() {
        let x = [4.0, 1.0, 3.0, 2.0];
        assert!(close(median(&x).unwrap(), 2.5));
        assert!(close(quantile(&x, 0.0).unwrap(), 1.0));
        assert!(close(quantile(&x, 1.0).unwrap(), 4.0));
        assert!(close(quantile(&x, 0.5).unwrap(), 2.5));
        // Quartiles pin the sort direction and the interpolation (R type 7).
        assert!(close(quantile(&x, 0.25).unwrap(), 1.75));
        assert!(close(quantile(&x, 0.75).unwrap(), 3.25));
        assert!(matches!(quantile(&x, 1.5), Err(Error::InvalidArgument(_))));
        assert_eq!(median(&[]), Err(Error::NoData));
    }

    #[test]
    fn spread_and_robust_scores() {
        let x = [1.0, 2.0, 3.0, 4.0, 5.0];
        assert!(close(mad(&x).unwrap(), 1.0));
        let z = robust_z(&x).unwrap();
        assert_eq!(z.len(), x.len());
        assert!(z[2].abs() < 1e-12);
        assert!(close(z[3], 0.674_489_750_196_081_7));
        assert!(z.iter().all(|v| v.is_finite()));
        let with_gap = robust_z(&[1.0, 2.0, 3.0, f64::NAN, 4.0, 5.0]).unwrap();
        assert!(with_gap[3].is_nan() && with_gap[2].abs() < 1.0);
        assert_eq!(robust_z(&[2.0, 2.0, 2.0]), Err(Error::Degenerate));
    }

    #[test]
    fn association() {
        let x = [1.0, 2.0, 3.0];
        assert!(close(pearson(&x, &[2.0, 4.0, 6.0]).unwrap(), 1.0));
        assert!(close(spearman(&x, &[10.0, 20.0, 30.0]).unwrap(), 1.0));
        assert!(matches!(
            pearson(&x, &[1.0, 2.0]),
            Err(Error::LengthMismatch { .. })
        ));
        assert!(matches!(
            pearson(&[1.0, 1.0, 1.0], &x),
            Err(Error::Degenerate)
        ));
    }

    #[test]
    fn autocorrelation_shape() {
        let x = [1.0, 2.0, 3.0, 4.0, 5.0];
        let r = autocorrelation(&x, 2).unwrap();
        assert_eq!(r.len(), 3);
        assert!(close(r[0], 1.0));
        assert!(r[1] > 0.0);
        assert!(matches!(
            autocorrelation(&x, 5),
            Err(Error::InvalidArgument(_))
        ));
    }

    #[test]
    fn cusum_accumulates() {
        let c = cusum(&[1.0, 1.0, 1.0], 0.0, 0.0).unwrap();
        assert_eq!(c.hi, vec![1.0, 2.0, 3.0]);
        assert_eq!(c.lo, vec![0.0, 0.0, 0.0]);
        assert!(matches!(
            cusum(&[1.0], f64::NAN, 0.0),
            Err(Error::InvalidArgument(_))
        ));
    }

    #[test]
    fn least_squares_line() {
        let fit = linear_regression(&[0.0, 1.0, 2.0], &[1.0, 3.0, 5.0]).unwrap();
        assert!(close(fit.slope, 2.0));
        assert!(close(fit.intercept, 1.0));
        assert!(close(fit.r2.unwrap(), 1.0));
        assert_eq!(fit.pairs, 3);
    }

    #[test]
    fn theil_sen_index_mode() {
        let fit = theil_sen(&[2.0, 4.0, 6.0]).unwrap();
        assert!(close(fit.slope, 2.0));
        assert!(close(fit.intercept, 2.0));
        assert_eq!(fit.points, 3);
        let same = theil_sen_xy(&[0.0, 1.0, 2.0], &[2.0, 4.0, 6.0]).unwrap();
        assert!(close(same.slope, fit.slope));
        assert!(matches!(
            theil_sen_xy(&[0.0, 1.0], &[2.0, 4.0, 6.0]),
            Err(Error::LengthMismatch { .. })
        ));
    }

    #[test]
    fn theil_sen_scratch_is_n_plus_pairs_for_even_and_odd_n() {
        for n in 0..40usize {
            let pairs = if n < 2 { 0 } else { n * (n - 1) / 2 };
            assert_eq!(theil_sen_scratch_len(n).unwrap(), n + pairs, "n = {n}");
        }
        assert_eq!(
            theil_sen_scratch_len(usize::MAX / 2),
            Err(Error::Overflow("Theil-Sen scratch"))
        );
    }

    #[test]
    fn theil_sen_reads_a_day_of_seconds() {
        // One reading a second for a day is 3.7 billion pairs: 30 GB if listed.
        let n = 86_400usize;
        assert_eq!(theil_sen_scratch_len(n).unwrap(), 12 * n);
        let y: Vec<f64> = (0..n)
            .map(|i| match i % 7 {
                0 => f64::NAN,
                1 => 500.0, // a stuck reading every seven seconds
                k => 20.0 + 1e-4 * i as f64 + 0.1 * k as f64,
            })
            .collect();
        let fit = theil_sen(&y).unwrap();
        assert!((fit.slope - 1e-4).abs() < 1e-7, "{fit:?}");
        assert_eq!(fit.points, finite_count(&y));
        let x: Vec<f64> = (0..n).map(|i| 1.7e9 + i as f64).collect();
        let timed = theil_sen_xy(&x, &y).unwrap();
        assert!((timed.slope - fit.slope).abs() < 1e-12, "{timed:?}");
        let trend = mann_kendall(&y).unwrap();
        assert_eq!(trend.trend, Trend::Increasing);
    }

    #[test]
    fn theil_sen_runs_on_even_and_odd_lengths() {
        // y = 3 + 2 i on every length from 2 to 30: the slope is exact and the
        // C kernel writes n(n-1)/2 slopes into a buffer sized for exactly that.
        for n in 2..=30usize {
            let y: Vec<f64> = (0..n).map(|i| 3.0 + 2.0 * i as f64).collect();
            let fit = theil_sen(&y).unwrap();
            assert!(close(fit.slope, 2.0), "n = {n}");
            assert!(close(fit.intercept, 3.0), "n = {n}");
            assert_eq!(fit.points, n);
        }
        // One wild point (odd n = 5) leaves the robust slope at 1.
        let fit = theil_sen(&[0.0, 1.0, 2.0, 3.0, 100.0]).unwrap();
        assert!(close(fit.slope, 1.0));
        assert!(close(fit.intercept, 0.0));
        // Even n = 4 with a gap in x: three usable points.
        let fit = theil_sen_xy(&[1.0, 2.0, f64::NAN, 4.0], &[2.0, 4.0, 9.0, 8.0]).unwrap();
        assert!(close(fit.slope, 2.0));
        assert_eq!(fit.points, 3);
        assert_eq!(theil_sen(&[5.0]), Err(Error::NoData));
        assert_eq!(theil_sen(&[]), Err(Error::NoData));
        assert_eq!(
            theil_sen_xy(&[1.0, 1.0, 1.0], &[1.0, 2.0, 3.0]),
            Err(Error::Degenerate)
        );
    }

    #[test]
    fn kmeans_handles_gaps_unsorted_input_and_three_groups() {
        let r = kmeans_1d(&[9.0, 1.0, f64::NAN, 8.0, 2.0], 2, 100, 1e-12).unwrap();
        assert!(close(r.centroids[0], 1.5) && close(r.centroids[1], 8.5));
        assert_eq!(r.assignments, vec![1, 0, -1, 1, 0]);
        let g = [0.0, 0.1, 5.0, 5.1, 10.0, 10.1];
        let r = kmeans_1d(&g, 3, 100, 1e-12).unwrap();
        assert_eq!(r.assignments, vec![0, 0, 1, 1, 2, 2]);
        assert!(close(r.wcss, 6.0 * 0.0025));
        assert_eq!(kmeans_scratch_len(3).unwrap(), 9);
    }

    #[test]
    fn every_wrapper_survives_empty_and_all_missing_input() {
        let gap = [f64::NAN, f64::INFINITY];
        assert_eq!(mean(&gap), Err(Error::NoData));
        assert_eq!(variance(&[], false), Err(Error::NoData));
        assert_eq!(median(&[]), Err(Error::NoData));
        assert_eq!(mad(&gap), Err(Error::NoData));
        assert_eq!(robust_z(&[]), Err(Error::NoData));
        assert_eq!(pearson(&[], &[]), Err(Error::NoData));
        assert_eq!(spearman(&[], &[]), Err(Error::NoData));
        assert_eq!(
            autocorrelation(&[], 0),
            Err(Error::InvalidArgument(
                "max_lag must be smaller than the series length"
            ))
        );
        assert_eq!(cusum(&[], 0.0, 0.0), Err(Error::NoData));
        assert_eq!(linear_regression(&[], &[]), Err(Error::NoData));
        assert_eq!(mann_kendall(&[1.0, 2.0]), Err(Error::NoData));
        assert!(matches!(
            kmeans_1d(&[], 1, 10, 1e-9),
            Err(Error::InvalidArgument(_))
        ));
    }

    #[test]
    fn kmeans_separates_two_groups() {
        let x = [0.1, 0.2, 0.9, 1.0];
        let r = kmeans_1d(&x, 2, 100, 1e-9).unwrap();
        assert_eq!(r.centroids.len(), 2);
        assert!(close(r.centroids[0], 0.15));
        assert!(close(r.centroids[1], 0.95));
        assert_eq!(r.assignments, vec![0, 0, 1, 1]);
        assert!(matches!(
            kmeans_1d(&x, 5, 100, 1e-9),
            Err(Error::InvalidArgument(_))
        ));
    }

    #[test]
    fn mann_kendall_detects_rise() {
        let r = mann_kendall(&[1.0, 2.0, 3.0, 4.0, 5.0]).unwrap();
        assert_eq!(r.s, 10);
        assert_eq!(r.n, 5);
        assert_eq!(r.trend, Trend::Increasing);
        assert!(close(r.tau, 1.0));
    }

    #[test]
    fn status_text_is_available() {
        assert!(!status_string(0).is_empty());
        assert!(!status_string(-99).is_empty());
    }
}
