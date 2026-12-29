/* plb_stats.h — statistical kernels shared by the plantbench tools.
 *
 * Yunus Emre Vurgun & Fable 5.2 — MIT licence.
 *
 * Scope: small, allocation-free kernels for plant time series and event
 * counts (sensor drift, outlier flags, trend tests, correlation). They are
 * plain C99 so a gateway, a firmware side or any language's FFI can embed
 * them; Rust wrappers live in plantbench/src/num.rs.
 *
 * ---------------------------------------------------------------------------
 * General contract (applies to every function here)
 * ---------------------------------------------------------------------------
 * - Inputs are plain pointers plus element counts. Nothing is allocated,
 *   reallocated or freed by this library. Outputs and working memory are
 *   supplied by the caller.
 * - Scratch is an array of doubles. Each *scratch helper returns the minimum
 *   number of doubles a call needs for a given n (or k): allocate exactly
 *   that many, pass the pointer, and set scratch_n to the size you allocated.
 *   If scratch_n is smaller than the helper demands, the function returns
 *   PLB_ERR_SCRATCH and writes nothing. A helper returning 0 is satisfied by
 *   scratch == NULL with scratch_n == 0. A helper returning SIZE_MAX means
 *   the input is too large for any real buffer; the function then returns
 *   PLB_ERR_SCRATCH.
 * - Missing data: NaN and ±Inf in an input are treated as missing and are
 *   skipped. Functions whose inputs are paired (correlations, regressions)
 *   skip any pair in which either side is missing. Where an output is aligned
 *   to the input (robust z, cluster assignment, CUSUM), missing input
 *   produces NaN (or assign == -1) at that position; the value does not
 *   contaminate neighbours.
 * - "no data": if too few finite points remain to define the result, the
 *   function returns PLB_ERR_NODATA and writes nothing.
 * - "degenerate": if the data are too flat for the statistic to exist
 *   (zero variance, MAD == 0, all values equal), the function returns
 *   PLB_ERR_DEGEN and writes nothing. Callers should say so plainly instead
 *   of showing a made-up number.
 * - All pointer parameters must be non-NULL unless marked "nullable"; a
 *   NULL where required returns PLB_ERR_NULL and dereferences nothing.
 *   x == NULL is valid only where documented (plb_theil_sen index mode).
 * - Memory must not alias: input arrays, output arrays and scratch must not
 *   overlap each other (plb_kmeans_1d writes centroids only after reading x).
 * - Deterministic: same inputs, same outputs, bit for bit. No threading.
 *   Loops run in fixed input order. Theil–Sen samples slopes with a fixed
 *   sequence, which decides how fast it finds the median, not which one.
 * - Size limits: element counts are size_t. Where a count is squared
 *   (Theil–Sen pairs, Mann–Kendall S) the kernels stay exact below ~2^26
 *   elements; above that pair counts exceed what double holds exactly. The
 *   Theil–Sen helper then returns SIZE_MAX. Mann–Kendall keeps S exact in 64
 *   bits and returns PLB_ERR_ARG once that would overflow.
 * - Status codes are ints; 0 == PLB_OK means the output is valid.
 */
#ifndef PLB_STATS_H
#define PLB_STATS_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* ---- status codes ------------------------------------------------------ */
#define PLB_OK              0   /* output written and valid                   */
#define PLB_ERR_NULL       (-1) /* required pointer was NULL                  */
#define PLB_ERR_ARG        (-2) /* bad parameter (q, k, max_lag, tol, ...)    */
#define PLB_ERR_NODATA     (-3) /* fewer finite points than the statistic needs */
#define PLB_ERR_DEGEN      (-4) /* statistic undefined on this data (flat/zero scale) */
#define PLB_ERR_SCRATCH    (-5) /* scratch array too small for n             */

/* Human-readable status, for terminal and report messages. Static storage. */
const char *plb_status_string(int status);

/* ---- counts ------------------------------------------------------------ */

/* Number of finite elements (not NaN, not ±Inf) in x[0..n). */
size_t plb_finite_count(const double *x, size_t n);

/* ---- location and spread ----------------------------------------------- */

/* Arithmetic mean of the finite values. PLB_ERR_NODATA if none.
 * Summed with Kahan compensation; input order. */
int plb_mean(const double *x, size_t n, double *out);

/* Variance of the finite values, computed with Welford's algorithm.
 * sample != 0: unbiased, divide by (m-1), needs m >= 2.
 * sample == 0: population, divide by m. */
int plb_variance(const double *x, size_t n, int sample, double *out);

/* ---- order statistics (scratch: copy of x is sorted) ------------------- */

/* Doubles needed by plb_quantile / plb_median for n elements: n. */
size_t plb_quantile_scratch(size_t n);

/* q-th quantile of the finite values, 0 <= q <= 1.
 * Linear interpolation between order statistics (R type 7, numpy default):
 * h = q*(m-1); result = s[floor(h)] + (h-floor(h))*(s[floor(h)+1]-s[floor(h)]).
 * scratch_n >= plb_quantile_scratch(n). */
int plb_quantile(const double *x, size_t n, double q,
                double *out, double *scratch, size_t scratch_n);

/* Median == plb_quantile(..., 0.5, ...). Same scratch contract. */
int plb_median(const double *x, size_t n,
              double *out, double *scratch, size_t scratch_n);

/* Doubles needed by plb_mad / plb_robust_z for n elements: n. */
size_t plb_mad_scratch(size_t n);

/* Median absolute deviation of the finite values about their median:
 * MAD = median(|x - median(x)|). Raw MAD; multiply by 1.4826 for a
 * Gaussian-consistent sigma estimate. scratch_n >= plb_mad_scratch(n). */
int plb_mad(const double *x, size_t n,
           double *out, double *scratch, size_t scratch_n);

/* Robust z-scores of x, aligned to the input: z[i] is NaN where x[i] is
 * missing, else 0.6745*(x[i] - median)/MAD, with the constant held to full
 * precision (0.6744897501960817 = 1/Phi^-1(0.75)). PLB_ERR_DEGEN when MAD == 0
 * (heavily tied data): fall back to a classical z or report "flat".
 * scratch_n >= plb_mad_scratch(n). */
int plb_robust_z(const double *x, size_t n, double *z,
                double *scratch, size_t scratch_n);

/* ---- association -------------------------------------------------------- */

/* Pearson correlation of the pairs (x[i], y[i]) where both are finite.
 * Needs m >= 2 pairs; PLB_ERR_DEGEN when x or y is constant.
 * Result clamped to [-1, 1]. No scratch. */
int plb_pearson(const double *x, const double *y, size_t n, double *out);

/* Doubles needed by plb_spearman for n pairs: 4*n. */
size_t plb_spearman_scratch(size_t n);

/* Spearman rank correlation: Pearson correlation of average-midrank values
 * (ties get the mean of the ranks they span) over pairs where both are
 * finite. Same error conditions as plb_pearson.
 * scratch_n >= plb_spearman_scratch(n). */
int plb_spearman(const double *x, const double *y, size_t n,
                double *out, double *scratch, size_t scratch_n);

/* ---- time series -------------------------------------------------------- */

/* Sample autocorrelation r(0..max_lag) of x, written to out[0..max_lag].
 * A single global mean m over the finite values is used; for each lag L the
 * estimate is the pairwise-omit-missing form
 *   r(L) = sum (x[t]-m)(x[t+L]) / sum (x[t]-m)^2
 * over the t where both x[t] and x[t+L] are finite (denominator over the
 * same pairs, so r(0) == 1 exactly). out[L] is NaN if no pair at lag L is
 * usable. Requires max_lag < n and PLB_ERR_DEGEN if variance is zero.
 * O(n * max_lag). No scratch. */
int plb_autocorr(const double *x, size_t n, size_t max_lag, double *out);

/* Two-sided tabular CUSUM (Brown) around `target` with allowance `slack`
 * (typically 0.5 * sigma):
 *   hi[i] = max(0, hi[i-1] + (x[i] - target - slack))
 *   lo[i] = max(0, lo[i-1] + (target - slack - x[i]))
 * hi/lo are outputs of length n, either nullable; both are NaN where x[i]
 * is missing and the running sums carry across the gap unchanged.
 * target and slack must be finite. PLB_ERR_NODATA if no finite x. */
int plb_cusum(const double *x, size_t n, double target, double slack,
             double *cusum_hi, double *cusum_lo);

/* ---- fitting ------------------------------------------------------------ */

/* Ordinary least squares on pairs with both x[i] and y[i] finite. */
typedef struct {
    double slope;     /* b in y = a + b x                       */
    double intercept; /* a                                      */
    double r2;        /* coefficient of determination; NaN when y is constant */
    size_t n;         /* pairs actually used                    */
} plb_linfit;

/* Needs m >= 2 pairs; PLB_ERR_DEGEN when x is constant (no slope exists). */
int plb_linreg(const double *x, const double *y, size_t n, plb_linfit *out);

/* Theil–Sen robust trend: median of all pairwise slopes, intercept from
 * the medians: a = median(y) - b * median(x), over points where both are
 * finite. x == NULL means index mode (x_i = i, the usual case for a
 * time-indexed sensor series). Pairs with equal x are skipped.
 * Up to 64 points every slope is listed and sorted. Beyond that the median is
 * selected by counting inversions, in O(n log n) expected time; it is the
 * median of all slopes to within the rounding of one slope, as long as the
 * non-zero values of one input are within about 1e150 of each other. Beyond
 * that PLB_ERR_ARG can be returned.
 * scratch_n >= plb_theil_sen_scratch(n). */
typedef struct {
    double slope;
    double intercept;
    size_t n;         /* points used                            */
} plb_senfit;

/* Doubles needed by plb_theil_sen for n points: n + n*(n-1)/2 up to n = 64
 * (medians plus every pairwise slope), then the larger of that maximum, 2080,
 * and 12*n. Never less than for fewer points. SIZE_MAX above 2^26 points. */
size_t plb_theil_sen_scratch(size_t n);

int plb_theil_sen(const double *x, const double *y, size_t n,
                 plb_senfit *out, double *scratch, size_t scratch_n);

/* ---- clustering --------------------------------------------------------- */

/* Doubles needed by plb_kmeans_1d for k clusters: 3*k. */
size_t plb_kmeans_scratch(size_t k);

/* Lloyd's algorithm on the finite values of x with k clusters.
 * Deterministic initialization: centroids at the midpoints of k equal
 * divisions of [min, max]; ties break to the lower-numbered cluster; an
 * empty cluster is reseeded at the finite point farthest (from any
 * centroid) among the finite points. Iterates at most max_iter times,
 * stopping when the largest centroid movement <= tol.
 * Outputs: centroids[k] (ascending order on return), wcss (within-cluster
 * sum of squares, nullable), iterations (rounds run, nullable),
 * assign[n] aligned to x with -1 for missing points (nullable).
 * Requires 1 <= k <= finite_count(x) and k <= INT_MAX, max_iter >= 1,
 * tol > 0. scratch_n >= plb_kmeans_scratch(k). O(n * k * iterations). */
int plb_kmeans_1d(const double *x, size_t n, size_t k, size_t max_iter,
                 double tol, double *centroids, int *assign,
                 double *wcss, size_t *iterations,
                 double *scratch, size_t scratch_n);

/* ---- trend testing ------------------------------------------------------ */

/* Mann–Kendall nonparametric trend test on the finite values of x in
 * original order (S = sum over i<j of sign(x[j]-x[i])). Uses the large
 * normal approximation with the tie-corrected variance of S and a
 * continuity correction; the p-value is only meaningful for m >= ~10,
 * callers should flag small samples as weak evidence. Needs at least 3
 * finite values (PLB_ERR_NODATA otherwise); returns PLB_ERR_ARG when the
 * pair count would overflow the 64-bit S accumulator.
 * scratch_n >= plb_mann_kendall_scratch(n): 2*n. S comes from the inversions
 * a merge sort counts, O(m log m). */
typedef struct {
    int64_t s;        /* Mann–Kendall statistic                  */
    size_t n;         /* finite samples used                     */
    double tau;       /* s / (n*(n-1)/2), Kendall's tau          */
    double var_s;     /* tie-corrected variance of S             */
    double z;         /* continuity-corrected normal score       */
    double p_value;   /* two-sided, normal approximation         */
    int trend;        /* -1 decreasing, 0 no direction, +1 increasing */
} plb_mann_kendall_result;

/* Doubles needed by plb_mann_kendall for n elements: 2*n. */
size_t plb_mann_kendall_scratch(size_t n);

int plb_mann_kendall(const double *x, size_t n, plb_mann_kendall_result *out,
                    double *scratch, size_t scratch_n);

#ifdef __cplusplus
} /* extern "C" */
#endif

#endif /* PLB_STATS_H */
