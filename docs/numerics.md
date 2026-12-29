# Numerics kernels

`plantbench` carries two small numerical libraries that the plantbench tools link
instead of re-implementing the same arithmetic in every tool:

| Header | Language | Purpose |
| --- | --- | --- |
| `include/plb_stats.h` | C99 | Statistics over a column of measurements: mean, spread, median, correlation, trends, change points, clustering. |
| `include/plb_linalg.hpp` | C++17, header-only | Dense linear algebra and fitting: Cholesky, eigen decomposition, regularised and ordinary least squares, PCA, Nelder-Mead minimisation, seeded random numbers. |

`src/num.rs` in the Rust crate wraps the C statistics functions in safe Rust.
The C++ header is used directly from the tool repositories' `ml/` code; it has
no Rust wrapper because it is header-only and the crate does not compile C++.

## Conventions both libraries follow

- **Status codes.** `0` means success. Any other value names a reason: a
  non-finite input, mismatched dimensions, a matrix that is not positive
  definite, or an iteration limit reached without convergence. Nothing
  returns a made-up number in place of an error.
- **No ownership transfer.** A call takes pointers or references to caller
  memory and writes results into storage the caller provides. No function
  keeps a pointer after it returns.
- **No hidden state.** No globals, no threads, no allocator in the C kernels,
  no I/O. The same inputs give the same outputs on every run and platform.
- **Sizes are `size_t`** (C) or `std::size_t` (C++), never `long`. Matrices are
  row-major: element `(i, j)` is at `data[i * cols + j]`.
- **`NaN` handling is explicit.** The statistical kernels skip `NaN` samples
  and say so in their individual contracts; the linear algebra routines reject
  any non-finite input rather than silently dropping a row.
- **Recipes, not magic.** Every routine uses a method named in its
  documentation, so an engineer can reproduce the number by hand or in a
  spreadsheet.

## C API: `plb_stats.h`

The statistics kernel is plain C99 with no allocation, no global state and no
threads. Include the header and compile the C file with the caller:

```sh
cc -std=c99 -O2 -Iinclude my_tool.c csrc/plb_stats.c -o my_tool
```

```c
#include "plb_stats.h"
```

Every kernel returns an `int` status: `PLB_OK` (`0`) means the output was
written and is valid. Check it before using the result. The exceptions are
`plb_finite_count` and the `*_scratch` helpers, which return a `size_t`, and
`plb_status_string`, which returns a `const char *`.

| Code | Meaning |
| --- | --- |
| `PLB_OK` (0) | The output is valid. |
| `PLB_ERR_NULL` (-1) | A required pointer was `NULL`. |
| `PLB_ERR_ARG` (-2) | A parameter was outside its range (`q`, `k`, `max_lag`, `tol`, …). |
| `PLB_ERR_NODATA` (-3) | Fewer finite samples than the statistic needs. |
| `PLB_ERR_DEGEN` (-4) | The statistic is undefined here: zero variance, zero MAD, constant predictor. |
| `PLB_ERR_SCRATCH` (-5) | The scratch array is smaller than the helper requires. |

`plb_status_string(int)` returns a static, human-readable description for a
code, suitable for a log line or a report message.

### How data is treated

- `NaN` and `±Inf` are treated as missing and skipped. Paired functions
  (correlation, regression) skip a pair when either side is missing.
- Outputs aligned to the input (`plb_robust_z`, `plb_kmeans_1d` assignments,
  `plb_cusum`) put `NaN` (or `-1`) at a missing position; neighbours are not
  affected.
- When nothing usable remains, the call returns `PLB_ERR_NODATA`; when the data
  are too flat for the statistic, it returns `PLB_ERR_DEGEN`. Neither case
  writes a made-up number.
- Input, output and scratch arrays must not overlap.
- Counts are `size_t`. Kernels that square a count (Theil-Sen pairs,
  Mann-Kendall `S`) stay exact below about 2^26 elements; above that the pair
  count no longer fits a `double` exactly. The Theil-Sen scratch helper then
  returns `SIZE_MAX`, which means "no real buffer is large enough for this input"; the
  call must not be attempted. Mann-Kendall needs at least three finite values
  and refuses a pair count that would overflow its 64-bit accumulator.

### Scratch memory

The `*_scratch` helpers return the number of `double` values a call needs.
`plb_quantile_scratch(n)` is `n`, `plb_mad_scratch(n)` is `n`,
`plb_spearman_scratch(n)` is `4n`, `plb_mann_kendall_scratch(n)` is `2n`,
`plb_theil_sen_scratch(n)` is `n + n(n-1)/2` up to 64 points and
`max(2080, 12n)` above, and `plb_kmeans_scratch(k)` is `3k`. Pass a buffer of at least that many doubles; the kernel sorts into it
and leaves the contents unspecified afterwards. A helper that returns `0`
means no scratch is needed.

### Location and spread

```c
size_t plb_finite_count(const double *x, size_t n);
int    plb_mean    (const double *x, size_t n, double *out);
int    plb_variance(const double *x, size_t n, int sample, double *out);
```

Mean uses Kahan-compensated summation in input order. Variance uses Welford's
algorithm; `sample != 0` gives the unbiased estimator and needs at least two
finite values, `sample == 0` gives the population estimator.

```c
double mean, sigma;
if (plb_mean(x, n, &mean) == PLB_OK &&
    plb_variance(x, n, 1, &sigma) == PLB_OK && sigma > 0.0) {
    /* sigma is the sample standard deviation here */
    sigma = sqrt(sigma);
}
```

### Order statistics and robust scores

```c
size_t plb_quantile_scratch(size_t n);
int plb_quantile(const double *x, size_t n, double q,
                double *out, double *scratch, size_t scratch_n);
int plb_median  (const double *x, size_t n,
                double *out, double *scratch, size_t scratch_n);

size_t plb_mad_scratch(size_t n);
int plb_mad(const double *x, size_t n,
           double *out, double *scratch, size_t scratch_n);
int plb_robust_z(const double *x, size_t n, double *z,
                double *scratch, size_t scratch_n);
```

Quantiles use linear interpolation between order statistics (R type 7, the
NumPy default); `q` must be in `[0, 1]`. MAD is the raw
`median(|x - median(x)|)`; multiply by 1.4826 for a Gaussian-consistent
sigma. Robust z is `0.6744897501960817 * (x[i] - median) / MAD` (the usual 0.6745, kept to full precision), aligned to the input,
and returns `PLB_ERR_DEGEN` when the MAD is zero.

```c
double *scratch = malloc(plb_quantile_scratch(n) * sizeof *scratch);
double p95;
if (scratch != NULL) {
    if (plb_quantile(x, n, 0.95, &p95, scratch, plb_quantile_scratch(n)) == PLB_OK) {
        /* p95 is the 95th percentile */
    }
    free(scratch);
}
```

### Association

```c
int plb_pearson(const double *x, const double *y, size_t n, double *out);

size_t plb_spearman_scratch(size_t n);
int plb_spearman(const double *x, const double *y, size_t n,
                double *out, double *scratch, size_t scratch_n);
```

Pearson uses the finite pairs and clamps the result to `[-1, 1]`. Spearman
first replaces values by their average midrank (ties share the mean of the
ranks they span), then correlates those ranks. Both return `PLB_ERR_DEGEN`
when either series is constant over the usable pairs.

### Time series

```c
int plb_autocorr(const double *x, size_t n, size_t max_lag, double *out);

int plb_cusum(const double *x, size_t n, double target, double slack,
             double *cusum_hi, double *cusum_lo);
```

`plb_autocorr` writes `max_lag + 1` values, lags `0` through `max_lag`
inclusive; `out[0]` is `1.0`. It removes one global mean over the finite
values and uses the pairs that are present at each lag, so `max_lag` must be
smaller than `n`; a lag with no usable pair is `NaN`. Cost is `O(n * max_lag)`.

`plb_cusum` implements the two-sided tabular CUSUM around `target` with
allowance `slack` (normally half the process sigma):

```text
hi[i] = max(0, hi[i-1] + x[i] - target - slack)
lo[i] = max(0, lo[i-1] + target - slack - x[i])
```

Both outputs have length `n` and either may be `NULL` if only one side is
wanted.

```c
double *hi = malloc(n * sizeof *hi), *lo = malloc(n * sizeof *lo);
if (hi && lo && plb_cusum(x, n, setpoint, 0.5 * sigma, hi, lo) == PLB_OK) {
    /* report the first index where hi[i] or lo[i] crosses the decision limit */
}
free(hi); free(lo);
```

### Fitting

```c
typedef struct {
    double slope, intercept, r2;
    size_t n;                 /* pairs actually used */
} plb_linfit;

int plb_linreg(const double *x, const double *y, size_t n, plb_linfit *out);

typedef struct {
    double slope, intercept;
    size_t n;                 /* points used */
} plb_senfit;

size_t plb_theil_sen_scratch(size_t n);
int plb_theil_sen(const double *x, const double *y, size_t n,
                 plb_senfit *out, double *scratch, size_t scratch_n);
```

`plb_linreg` fits `y = intercept + slope * x` by ordinary least squares.
`r2` is `NaN` when `y` is constant; `PLB_ERR_DEGEN` is returned when `x` is
constant.

`plb_theil_sen` fits the line whose slope is the median of all pairwise
slopes, with `intercept = median(y) - slope * median(x)`. It is robust to a
few outlying samples. Pass `x == NULL` for
index mode, where sample `i` is at time `i`; this is the usual case for a
sensor series with regular sampling.

A recording of 20,000 samples has 200 million pairs. Above 64 points the
kernel does not list them. With the points in order of `x`, the number of
slopes below `t` is the number of inversions in the order of `y - t*x`, which a
merge sort counts. Sampled slopes give an interval that holds the median and
few others, exact counts confirm it, and only the slopes inside are listed
(Matoušek 1991; Dillencourt, Mount and Netanyahu 1992). Memory is `12n`
doubles and time grows as `n log n`. Measured on one x86-64 core with GCC
`-O2`, whole-process peak memory:

| Samples | Listing every slope | Selecting the median |
| ---: | ---: | ---: |
| 1,000 | 0.07 s, 9 MB | 0.001 s, 2 MB |
| 5,000 | 2.0 s, 193 MB | 0.007 s, 2 MB |
| 20,000 | 41.5 s, 3.1 GB | 0.045 s, 4 MB |
| 86,400 (a day of seconds) | not possible | 0.25 s, 9 MB |
| 1,000,000 | not possible | 3.6 s, 82 MB |

Two keys that agree to the last digits are compared exactly, so ties, which
quantised sensors produce by the thousand, are counted correctly. The result
differs from the median of the full list by at most the rounding of one slope.
Do not compile the kernel with `-ffast-math`: exact comparison needs IEEE
rounding.

```c
plb_linfit fit;
if (plb_linreg(hours, temperature, n, &fit) == PLB_OK) {
    /* fit.slope is degrees per hour, fit.r2 the fit quality */
}
```

### Clustering

```c
size_t plb_kmeans_scratch(size_t k);

int plb_kmeans_1d(const double *x, size_t n, size_t k, size_t max_iter,
                 double tol, double *centroids, int *assign,
                 double *wcss, size_t *iterations,
                 double *scratch, size_t scratch_n);
```

Lloyd's algorithm on the finite values, with deterministic initial centres at
the midpoints of `k` equal divisions of `[min, max]`. Centroids are returned
in ascending order; `assign[i]` is the cluster of `x[i]` and `-1` where the
input was missing. `wcss`, `iterations` and `assign` may each be `NULL` when
that output is not wanted. Requires `1 <= k <=` the number of finite values,
`k <= INT_MAX`, `max_iter >= 1` and `tol > 0`. Cost is
`O(n * k * iterations)`.

```c
double centroids[3];
int *assign = malloc(n * sizeof *assign);
double scratch[9];             /* plb_kmeans_scratch(3) */
if (assign != NULL &&
    plb_kmeans_1d(x, n, 3, 100, 1e-6, centroids, assign, NULL, NULL,
                 scratch, 9) == PLB_OK) {
    /* assign[i] is 0, 1 or 2; centroids are ascending */
}
free(assign);
```

### Trend testing

```c
typedef struct {
    int64_t s;
    size_t n;
    double tau, var_s, z, p_value;
    int trend;                 /* -1, 0, +1 */
} plb_mann_kendall_result;

size_t plb_mann_kendall_scratch(size_t n);
int plb_mann_kendall(const double *x, size_t n, plb_mann_kendall_result *out,
                    double *scratch, size_t scratch_n);
```

The Mann-Kendall test counts concordant and discordant pairs
(`S = sum over i<j of sign(x[j] - x[i])`) and reports Kendall's tau, the
tie-corrected variance of `S`, a continuity-corrected normal score `z` and a
two-sided `p_value`. `trend` is `+1` for an upward trend, `-1` for downward
and `0` when no direction is found. The normal approximation is only
meaningful for roughly ten or more samples; report smaller samples as weak
evidence. A falling pair is an inversion, so one merge sort yields `S` in
`O(n log n)`.

The test assumes independent samples. Neighbouring readings of a process
signal are not independent, which makes `p_value` far too small on a raw
recording. Test medians of blocks longer than the process takes to settle.

```c
plb_mann_kendall_result mk;
double *scratch = malloc(plb_mann_kendall_scratch(n) * sizeof *scratch);
if (scratch != NULL &&
    plb_mann_kendall(monthly, n, &mk, scratch,
                    plb_mann_kendall_scratch(n)) == PLB_OK) {
    if (mk.p_value < 0.05 && mk.trend != 0) {
        /* statistically significant direction */
    }
}
free(scratch);
```

## C++ API: `plb_linalg.hpp`

Include the header and compile with C++17 or newer:

```cpp
#include "plb_linalg.hpp"
```

Everything lives in `namespace plb`. All functions are `inline`, so the header
needs no library to link.

### Data types

```cpp
using Vec = std::vector<double>;   // a column vector

struct Matrix {                    // dense, row-major
    std::size_t rows = 0;
    std::size_t cols = 0;
    std::vector<double> data;      // rows * cols values
    Matrix() = default;
    Matrix(std::size_t r, std::size_t c, double value = 0.0);
    double& operator()(std::size_t i, std::size_t j);
    double  operator()(std::size_t i, std::size_t j) const;
    bool empty() const;
};

enum class Status : int {
    ok = 0, invalid_argument = 1, dimension_mismatch = 2,
    not_positive_definite = 3, not_converged = 4, not_full_rank = 5
};
```

Every result struct carries a `Status status` field and an `ok()` helper.
Read the status before the numbers:

```cpp
plb::Ridge fit = plb::ridge_solve(x, y, 1e-3);
if (!fit.ok()) { /* report the reason, do not use fit.beta */ }
```

### Cholesky factorisation

```cpp
plb::Cholesky cholesky_factor(const plb::Matrix& a,
                             double relative_jitter = 1e-10,
                             int max_attempts = 6);
plb::Status cholesky_solve(const plb::Cholesky& factor,
                          const plb::Vec& b, plb::Vec& x);
```

`cholesky_factor` factors a symmetric positive-definite matrix `A` as
`A = L L^T`. If the plain factorisation fails it retries with a growing
diagonal shift (`jitter_scale * relative_jitter * 10^k`), which is what a
covariance matrix assembled from noisy data usually needs. The result holds
`L`, the shift that was added in `jitter`, the number of attempts, and a
status. `relative_jitter = 0` disables jitter.

```cpp
#include "plb_linalg.hpp"

plb::Matrix a(2, 2);
a(0, 0) = 4.0; a(0, 1) = 2.0;
a(1, 0) = 2.0; a(1, 1) = 3.0;

plb::Cholesky f = plb::cholesky_factor(a);
if (f.ok()) {
    plb::Vec b{1.0, 2.0}, x;
    if (plb::cholesky_solve(f, b, x) == plb::Status::ok) {
        // x solves a x = b
    }
}
```

### Symmetric eigen decomposition

```cpp
plb::Eigen jacobi_eigen(const plb::Matrix& a,
                       double tol = 1e-12, int max_sweeps = 100);
```

Cyclic Jacobi iteration for a real symmetric matrix. Eigenvalues are returned
in descending order; row `k` of `vectors` is the unit eigenvector for
`values[k]`. Eigenvector signs are normalised (largest component positive) so
two runs agree exactly. A matrix that is not symmetric to a small relative
tolerance is rejected with `invalid_argument` instead of being silently
symmetrised.

### Least squares

```cpp
plb::Ridge ridge_solve(const plb::Matrix& x, const plb::Vec& y,
                      double lambda = 1e-6);

plb::LeastSquares qr_least_squares(const plb::Matrix& x, const plb::Vec& y,
                                  double rank_tolerance = 0.0);
```

`ridge_solve` minimises `||X beta - y||^2 + lambda ||beta||^2` through the
normal equations and a Cholesky factorisation. No intercept is added; append a
column of ones to `X` if one is wanted (the intercept is then penalised too).

`qr_least_squares` solves the same problem without regularisation by Householder
QR, which avoids squaring the condition number. It requires `rows >= cols`. A
rank-deficient matrix returns a best-effort `beta` with status
`not_full_rank`, so the caller can see that the answer is not unique.
`residual_norm` is `||X beta - y||_2` and `rank` is the numerical rank.

```cpp
plb::Matrix design(n, 2);          // one row per sample
for (std::size_t i = 0; i < n; ++i) {
    design(i, 0) = 1.0;           // intercept
    design(i, 1) = input[i];      // predictor
}
plb::LeastSquares fit = plb::qr_least_squares(design, output);
if (fit.ok()) {
    const double intercept = fit.beta[0];
    const double slope = fit.beta[1];
}
```

### Principal component analysis

```cpp
plb::Pca pca_fit(const plb::Matrix& x, bool standardize = true);
plb::Status pca_scores(const plb::Pca& model, const plb::Matrix& x,
                      plb::Matrix& scores);
plb::Status pca_reconstruct(const plb::Pca& model, const plb::Matrix& scores,
                           plb::Matrix& reconstructed,
                           std::size_t components = 0);
```

`pca_fit` expects one row per observation and one column per variable with at
least two rows. With `standardize` true it centres and scales each column by
its sample standard deviation and analyses the correlation matrix; otherwise
it only centres and analyses the covariance matrix. The result keeps the
column `mean` and `scale`, the components as rows of `components` in
descending variance order, the `variance` of each component and the
`explained_ratio` (fraction of total variance). A constant column gets scale
`1` rather than dividing by zero.

`pca_scores` projects data onto all fitted components; keep the first `k`
columns for a reduced representation. `pca_reconstruct` maps scores back to
the original variables; `components = 0` means "use every component present
in both".

```cpp
plb::Pca model = plb::pca_fit(measurements, true);
if (model.ok()) {
    for (std::size_t k = 0; k < model.explained_ratio.size() && k < 3; ++k)
        // model.explained_ratio[k] is the share of variance of component k
    plb::Matrix scores;
    plb::pca_scores(model, measurements, scores);
}
```

### Nelder-Mead minimisation

```cpp
struct NelderMeadOptions {
    double step = 1.0;            // initial simplex offset per axis
    double tolerance = 1e-9;      // stop when function and simplex spread are below
    int max_iterations = 10000;
};

template <typename Function>
plb::NelderMeadResult nelder_mead(Function f, const plb::Vec& x0,
                                 const NelderMeadOptions& options = {});
```

Minimises `f(x)` without derivatives using the standard
reflection/expansion/contraction/shrink scheme. `f` takes a `const plb::Vec&`
and returns `double`. A `NaN` objective is treated as `+infinity` during the
search; a non-finite value at the starting point is rejected. The result
contains `x`, `fx`, `iterations`, `evaluations` and a status; reaching the
iteration limit returns `not_converged`, not a silent success.

```cpp
plb::NelderMeadOptions options;
options.step = 0.5;
plb::NelderMeadResult r = plb::nelder_mead(
    [](const plb::Vec& p) {
        const double dx = p[0] - 3.0, dy = p[1] + 1.0;
        return dx * dx + dy * dy;
    },
    plb::Vec{0.0, 0.0}, options);
// r.ok() and r.fx near 0, r.x near {3, -1}
```

### Seeded random numbers

```cpp
class plb::Xoshiro256ss {
public:
    explicit Xoshiro256ss(std::uint64_t seed = 0);
    void reseed(std::uint64_t seed);
    std::uint64_t next_u64();
    double uniform();                          // [0, 1)
    double uniform(double low, double high);
    double normal();                           // mean 0, standard deviation 1
    double normal(double mean, double stddev);
};
```

xoshiro256** seeded through splitmix64. The generator is implemented locally
instead of using `std::uniform_real_distribution` or
`std::normal_distribution`, because those produce different sequences in
different standard libraries; a demo built from a seed must be reproducible on
Windows, Linux and macOS. `normal()` uses the Box-Muller transform and caches
the second value of each pair.

### Status meanings

| Status | Meaning |
| --- | --- |
| `ok` | The result is usable. |
| `invalid_argument` | An input was non-finite, a size was zero where it may not be, or a tolerance was negative. |
| `dimension_mismatch` | Rows and columns do not agree between inputs. |
| `not_positive_definite` | Cholesky (with every jitter attempt) failed. |
| `not_converged` | The iteration limit was reached. |
| `not_full_rank` | Least squares found dependent columns; `beta` is one possible solution. |

## Rust API: `plantbench::num`

The C statistics kernel is wrapped in safe Rust in `src/num.rs`. Callers pass
ordinary slices and never write `unsafe`:

| Function | Returns |
| --- | --- |
| `finite_count(&[f64])` | `usize` |
| `mean(&[f64])`, `variance(&[f64], sample: bool)` | `Result<f64>` |
| `quantile(&[f64], q)`, `median(&[f64])` | `Result<f64>` |
| `mad(&[f64])`, `robust_z(&[f64])` | `Result<f64>`, `Result<Vec<f64>>` |
| `pearson(&[f64], &[f64])`, `spearman(&[f64], &[f64])` | `Result<f64>` |
| `autocorrelation(&[f64], max_lag)` | `Result<Vec<f64>>` |
| `cusum(&[f64], target, slack)` | `Result<Cusum>` |
| `linear_regression(&[f64], &[f64])` | `Result<LinearFit>` |
| `theil_sen(&[f64])`, `theil_sen_xy(&[f64], &[f64])` | `Result<TheilSenFit>` |
| `kmeans_1d(&[f64], k, max_iter, tol)` | `Result<KMeans>` |
| `mann_kendall(&[f64])` | `Result<MannKendall>` |
| `status_string(code)` | `&'static str` |
| `quantile_scratch_len(n)`, `mad_scratch_len(n)`, `spearman_scratch_len(n)`, `theil_sen_scratch_len(n)`, `kmeans_scratch_len(k)`, `mann_kendall_scratch_len(n)` | `Result<usize>`: the `f64` count the matching wrapper allocates (`theil_sen_scratch_len(n)` is `n + n*(n-1)/2` up to 64 points, then `max(2080, 12*n)`) |

The wrapper checks paired lengths before the call, validates parameters
(`q`, `max_lag`, `k`, `max_iter`, `tol`, finite `target` and `slack`), sizes
each scratch buffer from its C helper, and allocates fallibly: a size that
would overflow the address space or a reservation that fails returns
`Error::Overflow` or `Error::Allocation` instead of aborting. A non-zero C
status becomes an `Error`:

- `Error::NoData` — not enough finite values;
- `Error::Degenerate` — constant input, zero MAD or zero variance;
- `Error::InvalidArgument` — a parameter outside its range;
- `Error::LengthMismatch { x, y }` — paired slices of different lengths;
- `Error::Kernel { function, status }` — an unexpected C status.

Result structs carry the extra information the C API provides: `LinearFit`
has `slope`, `intercept`, `r2: Option<f64>` (`None` when the response is
constant) and `pairs`; `TheilSenFit` has `slope`, `intercept`, `points`;
`KMeans` has `centroids`, `assignments` (`-1` for missing inputs), `wcss` and
`iterations`; `MannKendall` has `s`, `n`, `tau`, `var_s`, `z`, `p_value` and
`trend` (`Trend::Decreasing`, `Trend::Flat` or `Trend::Increasing`).

```rust
use plantbench::num;

fn drift(samples: &[f64]) -> Result<String, num::Error> {
    let fit = num::linear_regression(
        &(0..samples.len()).map(|i| i as f64).collect::<Vec<_>>(),
        samples,
    )?;
    let quality = fit
        .r2
        .map(|r2| format!("{r2:.2}"))
        .unwrap_or_else(|| "not defined".into());
    Ok(format!(
        "{:+.3} per sample over {} pairs (r² {quality})",
        fit.slope, fit.pairs
    ))
}
```

The C++ header has no Rust wrapper: it is header-only and the crate does not
compile C++, so tools that want those routines call them from their own C++
code or use a tool-specific binding.
