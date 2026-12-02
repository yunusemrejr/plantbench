/* plb_stats.c — implementation of the contracts in plb_stats.h.
 *
 * Yunus Emre Vurgun & Fable 5.2 — MIT licence.
 *
 * Plain C99: no allocation, no POSIX, no VLAs, deterministic fixed input
 * order, every kernel compiles for a gateway or a firmware-side build.
 */
#include "plb_stats.h"

#include <limits.h> /* INT_MAX */
#include <math.h>
#include <stdlib.h> /* qsort */
#include <string.h> /* memcpy */

#define PLB_SQRT_HALF 0.70710678118654752440 /* 1/sqrt(2), for erfc(z/sqrt2) */
#define PLB_Z_TO_SIGMA 0.6744897501960817   /* 1/Phi^-1(0.75), robust z scale */

/* Value + original position, for rank computations. Must fit in 2 doubles
 * so rank arrays land inside the caller's double scratch. */
typedef struct {
    double v;
    size_t idx;
} plb_item;

typedef char plb_item_fits_check[(sizeof(plb_item) <= 2u * sizeof(double)) ? 1 : -1];

static int plb_is_finite(double v)
{
    return isfinite(v) ? 1 : 0;
}

static int plb_cmp_double_asc(const void *a, const void *b)
{
    const double va = *(const double *)a;
    const double vb = *(const double *)b;
    return (va > vb) - (va < vb); /* ascending: negative when a sorts first */
}

static int plb_cmp_item_asc(const void *a, const void *b)
{
    const plb_item *ia = (const plb_item *)a;
    const plb_item *ib = (const plb_item *)b;
    if (ia->v < ib->v) return -1;
    if (ia->v > ib->v) return 1;
    /* equal values keep input order, so ranks are deterministic */
    return (ia->idx > ib->idx) - (ia->idx < ib->idx);
}

/* Type-7 quantile (linear interpolation of order statistics) over the m
 * values in s, which must be sorted ascending, m >= 1, 0 <= q <= 1. */
static double plb_quantile_sorted(const double *s, size_t m, double q)
{
    double h;
    size_t i;
    if (m == 1) return s[0];
    h = q * (double)(m - 1);
    i = (size_t)h;
    if (i + 1 >= m) return s[m - 1]; /* q == 1, or rounding at the top */
    return s[i] + (h - (double)i) * (s[i + 1] - s[i]);
}

/* Treat a NULL scratch pointer as zero capacity so one check covers both. */
static double *plb_scratch_or_null(const double *scratch, size_t need,
                                  size_t scratch_n, int *bad)
{
    size_t have = (scratch == NULL) ? 0u : scratch_n;
    *bad = (have < need) ? 1 : 0;
    return (double *)scratch;
}

/* Number of doubles needed by plb_quantile_scratch-family helpers, guarding
 * against size_t overflow; SIZE_MAX means "no real buffer can satisfy". */
static size_t plb_mul_checked(size_t a, size_t b)
{
    if (a != 0 && b > SIZE_MAX / a) return SIZE_MAX;
    return a * b;
}

const char *plb_status_string(int status)
{
    switch (status) {
    case PLB_OK:          return "ok";
    case PLB_ERR_NULL:    return "a required pointer was NULL";
    case PLB_ERR_ARG:     return "bad parameter";
    case PLB_ERR_NODATA:  return "not enough usable (non-missing) data points";
    case PLB_ERR_DEGEN:   return "the data are too flat for this statistic (zero variance)";
    case PLB_ERR_SCRATCH: return "scratch array too small";
    default:             return "unknown status code";
    }
}

size_t plb_finite_count(const double *x, size_t n)
{
    size_t i, m = 0;
    if (x == NULL) return 0;
    for (i = 0; i < n; ++i) {
        if (plb_is_finite(x[i])) ++m;
    }
    return m;
}

/* ---- location and spread ----------------------------------------------- */

int plb_mean(const double *x, size_t n, double *out)
{
    double sum = 0.0, comp = 0.0, cnt = 0.0;
    size_t i;
    if (x == NULL || out == NULL) return PLB_ERR_NULL;
    for (i = 0; i < n; ++i) {
        double v = x[i], y, t;
        if (!plb_is_finite(v)) continue;
        cnt += 1.0;
        y = v - comp;             /* Kahan compensated summation */
        t = sum + y;
        comp = (t - sum) - y;
        sum = t;
    }
    if (cnt == 0.0) return PLB_ERR_NODATA;
    *out = sum / cnt;
    return PLB_OK;
}

int plb_variance(const double *x, size_t n, int sample, double *out)
{
    double mean = 0.0, m2 = 0.0, cnt = 0.0;
    size_t i;
    if (x == NULL || out == NULL) return PLB_ERR_NULL;
    for (i = 0; i < n; ++i) {
        double v = x[i], d, inc;
        if (!plb_is_finite(v)) continue;
        cnt += 1.0;
        d = v - mean;             /* Welford: one pass, no sum-of-squares */
        inc = d / cnt;
        mean += inc;
        m2 += d * (v - mean);
    }
    if (cnt < 1.0 || (sample && cnt < 2.0)) return PLB_ERR_NODATA;
    *out = m2 / (sample ? (cnt - 1.0) : cnt);
    return PLB_OK;
}

/* ---- order statistics --------------------------------------------------- */

size_t plb_quantile_scratch(size_t n)
{
    return n; /* one compacted copy of x */
}

int plb_quantile(const double *x, size_t n, double q,
                double *out, double *scratch, size_t scratch_n)
{
    size_t i, m = 0;
    int bad;
    double *s;
    if (x == NULL || out == NULL) return PLB_ERR_NULL;
    if (!(q >= 0.0 && q <= 1.0)) return PLB_ERR_ARG; /* also catches NaN q */
    s = plb_scratch_or_null(scratch, plb_quantile_scratch(n), scratch_n, &bad);
    if (bad) return PLB_ERR_SCRATCH;
    for (i = 0; i < n; ++i) {
        if (plb_is_finite(x[i])) s[m++] = x[i];
    }
    if (m == 0) return PLB_ERR_NODATA;
    qsort(s, m, sizeof(double), plb_cmp_double_asc);
    *out = plb_quantile_sorted(s, m, q);
    return PLB_OK;
}

int plb_median(const double *x, size_t n,
              double *out, double *scratch, size_t scratch_n)
{
    return plb_quantile(x, n, 0.5, out, scratch, scratch_n);
}

size_t plb_mad_scratch(size_t n)
{
    return n; /* one array reused for the values, then the deviations */
}

int plb_mad(const double *x, size_t n,
           double *out, double *scratch, size_t scratch_n)
{
    size_t i, m = 0, md = 0;
    int bad;
    double *s, med;
    if (x == NULL || out == NULL) return PLB_ERR_NULL;
    s = plb_scratch_or_null(scratch, plb_mad_scratch(n), scratch_n, &bad);
    if (bad) return PLB_ERR_SCRATCH;
    for (i = 0; i < n; ++i) {
        if (plb_is_finite(x[i])) s[m++] = x[i];
    }
    if (m == 0) return PLB_ERR_NODATA;
    qsort(s, m, sizeof(double), plb_cmp_double_asc);
    med = plb_quantile_sorted(s, m, 0.5);
    for (i = 0; i < n; ++i) { /* deviations reuse the front of s (m <= n) */
        if (plb_is_finite(x[i])) s[md++] = fabs(x[i] - med);
    }
    qsort(s, md, sizeof(double), plb_cmp_double_asc);
    *out = plb_quantile_sorted(s, md, 0.5);
    return PLB_OK;
}

int plb_robust_z(const double *x, size_t n, double *z,
                double *scratch, size_t scratch_n)
{
    size_t i, m = 0, md = 0;
    int bad;
    double *s, med, mad;
    if (x == NULL || z == NULL) return PLB_ERR_NULL;
    s = plb_scratch_or_null(scratch, plb_mad_scratch(n), scratch_n, &bad);
    if (bad) return PLB_ERR_SCRATCH;
    for (i = 0; i < n; ++i) {
        if (plb_is_finite(x[i])) s[m++] = x[i];
    }
    if (m == 0) return PLB_ERR_NODATA;
    qsort(s, m, sizeof(double), plb_cmp_double_asc);
    med = plb_quantile_sorted(s, m, 0.5);
    for (i = 0; i < n; ++i) {
        if (plb_is_finite(x[i])) s[md++] = fabs(x[i] - med);
    }
    qsort(s, md, sizeof(double), plb_cmp_double_asc);
    mad = plb_quantile_sorted(s, md, 0.5);
    if (mad == 0.0) return PLB_ERR_DEGEN; /* heavily tied: z undefined */
    for (i = 0; i < n; ++i) {
        z[i] = plb_is_finite(x[i]) ? PLB_Z_TO_SIGMA * (x[i] - med) / mad : NAN;
    }
    return PLB_OK;
}

/* ---- association -------------------------------------------------------- */

/* Pearson correlation of two equal-length compact arrays (all finite,
 * m >= 2). Means pass + covariance pass, Kahan-compensated means. */
static int plb_pearson_compact(const double *a, const double *b, size_t m,
                              double *out)
{
    double sa = 0.0, sb = 0.0, ca = 0.0, cb = 0.0;
    double sxx = 0.0, syy = 0.0, sxy = 0.0, ma, mb, r;
    size_t i;
    for (i = 0; i < m; ++i) {
        double va = a[i], vb = b[i], y, t;
        y = va - ca; t = sa + y; ca = (t - sa) - y; sa = t;
        y = vb - cb; t = sb + y; cb = (t - sb) - y; sb = t;
    }
    ma = sa / (double)m;
    mb = sb / (double)m;
    for (i = 0; i < m; ++i) {
        double da = a[i] - ma, db = b[i] - mb;
        sxx += da * da;
        syy += db * db;
        sxy += da * db;
    }
    if (sxx == 0.0 || syy == 0.0) return PLB_ERR_DEGEN; /* constant side */
    r = sxy / sqrt(sxx * syy);
    if (r > 1.0) r = 1.0;
    if (r < -1.0) r = -1.0;
    *out = r;
    return PLB_OK;
}

int plb_pearson(const double *x, const double *y, size_t n, double *out)
{
    double sa = 0.0, sb = 0.0, ca = 0.0, cb = 0.0, sxx = 0.0, syy = 0.0;
    double sxy = 0.0, ma, mb, r;
    size_t i, m = 0;
    if (x == NULL || y == NULL || out == NULL) return PLB_ERR_NULL;
    for (i = 0; i < n; ++i) {
        double vx, vy, ysum, t;
        if (!plb_is_finite(x[i]) || !plb_is_finite(y[i])) continue;
        vx = x[i]; vy = y[i]; ++m;
        ysum = vx - ca; t = sa + ysum; ca = (t - sa) - ysum; sa = t;
        ysum = vy - cb; t = sb + ysum; cb = (t - sb) - ysum; sb = t;
    }
    if (m < 2) return PLB_ERR_NODATA;
    ma = sa / (double)m;
    mb = sb / (double)m;
    for (i = 0; i < n; ++i) {
        double da, db;
        if (!plb_is_finite(x[i]) || !plb_is_finite(y[i])) continue;
        da = x[i] - ma; db = y[i] - mb;
        sxx += da * da;
        syy += db * db;
        sxy += da * db;
    }
    if (sxx == 0.0 || syy == 0.0) return PLB_ERR_DEGEN;
    r = sxy / sqrt(sxx * syy);
    if (r > 1.0) r = 1.0;
    if (r < -1.0) r = -1.0;
    *out = r;
    return PLB_OK;
}

size_t plb_spearman_scratch(size_t n)
{
    return plb_mul_checked(4u, n); /* two plb_item arrays (2n) + rx (n) + ry (n) */
}

/* Average ranks of the sorted items: positions first..last of one value
 * group all get (first+last)/2 (midrank; an affine shift of the 1..m ranks
 * leaves Pearson of ranks unchanged). */
static void plb_assign_ranks(plb_item *items, size_t m, double *rank)
{
    size_t first = 0, k;
    while (first < m) {
        size_t last = first;
        double avg;
        while (last + 1 < m && items[last + 1].v == items[first].v) ++last;
        avg = ((double)first + (double)last) * 0.5;
        for (k = first; k <= last; ++k) rank[items[k].idx] = avg;
        first = last + 1;
    }
}

int plb_spearman(const double *x, const double *y, size_t n,
                double *out, double *scratch, size_t scratch_n)
{
    size_t i, j, m = 0;
    int bad;
    double *s;
    plb_item *items;
    double *rx, *ry;
    if (x == NULL || y == NULL || out == NULL) return PLB_ERR_NULL;
    s = plb_scratch_or_null(scratch, plb_spearman_scratch(n), scratch_n, &bad);
    if (bad) return PLB_ERR_SCRATCH; /* includes SIZE_MAX (overflowed need) */
    if (n == 0) return PLB_ERR_NODATA;
    items = (plb_item *)(void *)s;   /* s[0 .. 2n) : items, reused for y */
    rx = s + 2 * n;
    ry = s + 3 * n;
    for (i = 0; i < n; ++i) {
        if (plb_is_finite(x[i]) && plb_is_finite(y[i])) {
            items[m].v = x[i];
            items[m].idx = m;
            ++m;
        }
    }
    if (m < 2) return PLB_ERR_NODATA;
    qsort(items, m, sizeof(plb_item), plb_cmp_item_asc);
    plb_assign_ranks(items, m, rx);
    for (i = 0, j = 0; i < n; ++i) { /* same filter: positions line up */
        if (plb_is_finite(x[i]) && plb_is_finite(y[i])) {
            items[j].v = y[i];
            items[j].idx = j;
            ++j;
        }
    }
    qsort(items, m, sizeof(plb_item), plb_cmp_item_asc);
    plb_assign_ranks(items, m, ry);
    return plb_pearson_compact(rx, ry, m, out);
}

/* ---- time series -------------------------------------------------------- */

int plb_autocorr(const double *x, size_t n, size_t max_lag, double *out)
{
    double mean, den0 = 0.0;
    size_t i, lag;
    int st;
    if (x == NULL || out == NULL) return PLB_ERR_NULL;
    if (n == 0) return PLB_ERR_NODATA;
    if (max_lag >= n) return PLB_ERR_ARG;
    st = plb_mean(x, n, &mean);
    if (st != PLB_OK) return st;
    for (i = 0; i < n; ++i) {
        double d;
        if (!plb_is_finite(x[i])) continue;
        d = x[i] - mean;
        den0 += d * d;
    }
    if (den0 == 0.0) return PLB_ERR_DEGEN;
    for (lag = 0; lag <= max_lag; ++lag) {
        double num = 0.0, den = 0.0;
        for (i = 0; i + lag < n; ++i) {
            double a, b;
            if (!plb_is_finite(x[i]) || !plb_is_finite(x[i + lag])) continue;
            a = x[i] - mean;
            b = x[i + lag] - mean;
            num += a * b;
            den += a * a;
        }
        out[lag] = (den > 0.0) ? num / den : NAN;
    }
    return PLB_OK;
}

int plb_cusum(const double *x, size_t n, double target, double slack,
             double *cusum_hi, double *cusum_lo)
{
    double hi = 0.0, lo = 0.0, dr;
    size_t i;
    int used = 0;
    if (x == NULL) return PLB_ERR_NULL;
    if (!plb_is_finite(target) || !plb_is_finite(slack)) return PLB_ERR_ARG;
    for (i = 0; i < n; ++i) {
        double v = x[i];
        if (!plb_is_finite(v)) {
            if (cusum_hi != NULL) cusum_hi[i] = NAN;
            if (cusum_lo != NULL) cusum_lo[i] = NAN;
            continue; /* running sums carry across the gap */
        }
        ++used;
        dr = v - target;
        hi += dr - slack;             /* Brown two-sided tabular CUSUM */
        if (hi < 0.0) hi = 0.0;
        lo += -dr - slack;
        if (lo < 0.0) lo = 0.0;
        if (cusum_hi != NULL) cusum_hi[i] = hi;
        if (cusum_lo != NULL) cusum_lo[i] = lo;
    }
    if (used == 0) return PLB_ERR_NODATA;
    return PLB_OK;
}

/* ---- fitting ------------------------------------------------------------ */

int plb_linreg(const double *x, const double *y, size_t n, plb_linfit *out)
{
    double sx = 0.0, sy = 0.0, cx = 0.0, cy = 0.0;
    double sxx = 0.0, syy = 0.0, sxy = 0.0, mx, my, b, r2;
    size_t i, m = 0;
    if (x == NULL || y == NULL || out == NULL) return PLB_ERR_NULL;
    for (i = 0; i < n; ++i) {
        double vx, vy, t, d;
        if (!plb_is_finite(x[i]) || !plb_is_finite(y[i])) continue;
        vx = x[i]; vy = y[i]; ++m;
        d = vx - cx; t = sx + d; cx = (t - sx) - d; sx = t;
        d = vy - cy; t = sy + d; cy = (t - sy) - d; sy = t;
    }
    if (m < 2) return PLB_ERR_NODATA;
    mx = sx / (double)m;
    my = sy / (double)m;
    for (i = 0; i < n; ++i) {
        double da, db;
        if (!plb_is_finite(x[i]) || !plb_is_finite(y[i])) continue;
        da = x[i] - mx; db = y[i] - my;
        sxx += da * da;
        syy += db * db;
        sxy += da * db;
    }
    if (sxx == 0.0) return PLB_ERR_DEGEN; /* constant x: no slope exists */
    b = sxy / sxx;
    out->slope = b;
    out->intercept = my - b * mx;
    out->n = m;
    if (syy == 0.0) {
        out->r2 = NAN; /* constant y: r-squared undefined (0/0) */
    } else {
        r2 = (sxy * sxy) / (sxx * syy);
        if (r2 > 1.0) r2 = 1.0;
        if (r2 < 0.0) r2 = 0.0;
        out->r2 = r2;
    }
    return PLB_OK;
}

size_t plb_theil_sen_scratch(size_t n)
{
    size_t a, bhalf, pairs;
    if (n < 2) return n; /* no pairs possible; still need the value copies */
    a = n;
    bhalf = n - 1;
    /* Halve whichever of n and n-1 is even, so a*bhalf == n*(n-1)/2 exactly. */
    if (a & 1u) bhalf >>= 1; else a >>= 1;
    pairs = plb_mul_checked(a, bhalf);
    if (pairs == SIZE_MAX || pairs > SIZE_MAX - n) return SIZE_MAX;
    return n + pairs; /* one value copy (n) + every pairwise slope */
}

int plb_theil_sen(const double *x, const double *y, size_t n,
                 plb_senfit *out, double *scratch, size_t scratch_n)
{
    size_t i, j, m = 0, ns = 0;
    int bad, index_mode = (x == NULL);
    double *s, mx, my, b;
    if (y == NULL || out == NULL) return PLB_ERR_NULL;
    s = plb_scratch_or_null(scratch, plb_theil_sen_scratch(n), scratch_n, &bad);
    if (bad) return PLB_ERR_SCRATCH;
    if (n == 0) return PLB_ERR_NODATA;
    /* Count usable points: both finite (index mode: y finite only). */
    for (i = 0; i < n; ++i) {
        double xi = index_mode ? (double)i : x[i];
        if (plb_is_finite(xi) && plb_is_finite(y[i])) ++m;
    }
    if (m < 2) return PLB_ERR_NODATA;
    /* median x, then median y: each compacted into s[0..m), overwritten */
    for (j = 0, i = 0; i < n; ++i) {
        double xi = index_mode ? (double)i : x[i];
        if (plb_is_finite(xi) && plb_is_finite(y[i])) s[j++] = xi;
    }
    qsort(s, m, sizeof(double), plb_cmp_double_asc);
    mx = plb_quantile_sorted(s, m, 0.5);
    for (j = 0, i = 0; i < n; ++i) {
        double xi = index_mode ? (double)i : x[i];
        if (plb_is_finite(xi) && plb_is_finite(y[i])) s[j++] = y[i];
    }
    qsort(s, m, sizeof(double), plb_cmp_double_asc);
    my = plb_quantile_sorted(s, m, 0.5);
    /* Pairwise slopes go after the median copies; reusing s[0..m) is safe
     * because both medians are already taken. */
    for (i = 0; i < n; ++i) {
        double xi = index_mode ? (double)i : x[i];
        if (!plb_is_finite(xi) || !plb_is_finite(y[i])) continue;
        for (j = i + 1; j < n; ++j) {
            double xj = index_mode ? (double)j : x[j];
            double dx;
            if (!plb_is_finite(xj) || !plb_is_finite(y[j])) continue;
            dx = xj - xi;
            if (dx == 0.0) continue; /* vertical pair: no slope */
            s[m + ns] = (y[j] - y[i]) / dx;
            ++ns;
        }
    }
    if (ns == 0) return PLB_ERR_DEGEN; /* every x equal: no slope exists */
    qsort(s + m, ns, sizeof(double), plb_cmp_double_asc);
    b = plb_quantile_sorted(s + m, ns, 0.5);
    out->slope = b;
    out->intercept = my - b * mx;
    out->n = m;
    return PLB_OK;
}

/* ---- clustering --------------------------------------------------------- */

size_t plb_kmeans_scratch(size_t k)
{
    return plb_mul_checked(3u, k); /* prev centroids, sums, counts */
}

/* Index of the nearest centroid to v; exact ties keep the lower index. */
static size_t plb_nearest(const double *cent, size_t k, double v)
{
    size_t best = 0, j;
    double bestd = 0.0;
    for (j = 0; j < k; ++j) {
        double d = v - cent[j];
        d *= d;
        if (j == 0 || d < bestd) {
            bestd = d;
            best = j;
        }
    }
    return best;
}

int plb_kmeans_1d(const double *x, size_t n, size_t k, size_t max_iter,
                 double tol, double *centroids, int *assign,
                 double *wcss, size_t *iterations,
                 double *scratch, size_t scratch_n)
{
    double *prev, *sum, *cnt;
    double lo = 0.0, hi = 0.0, movement, total;
    size_t i, j, it = 0, m = 0;
    int bad, have_bounds = 0;
    if (x == NULL || centroids == NULL) return PLB_ERR_NULL;
    if (k < 1 || k > (size_t)INT_MAX || max_iter < 1) return PLB_ERR_ARG;
    if (!(tol > 0.0) || !plb_is_finite(tol)) return PLB_ERR_ARG;
    prev = plb_scratch_or_null(scratch, plb_kmeans_scratch(k), scratch_n, &bad);
    if (bad) return PLB_ERR_SCRATCH;
    for (i = 0; i < n; ++i) { /* finite points define k and the range */
        if (plb_is_finite(x[i])) {
            if (!have_bounds) { lo = hi = x[i]; have_bounds = 1; }
            if (x[i] < lo) lo = x[i];
            if (x[i] > hi) hi = x[i];
            ++m;
        }
    }
    if (m < k) return PLB_ERR_NODATA; /* not enough distinct points to place */
    for (j = 0; j < k; ++j) { /* deterministic midpoint seeding */
        centroids[j] = (lo == hi)
            ? lo
            : lo + (hi - lo) * ((double)j + 0.5) / (double)k;
    }
    sum = prev + k;
    cnt = sum + k;
    for (;;) {
        memcpy(prev, centroids, k * sizeof(double));
        for (j = 0; j < k; ++j) { sum[j] = 0.0; cnt[j] = 0.0; }
        for (i = 0; i < n; ++i) {
            size_t best;
            if (!plb_is_finite(x[i])) continue;
            best = plb_nearest(prev, k, x[i]);
            sum[best] += x[i];
            cnt[best] += 1.0;
        }
        ++it;
        movement = 0.0;
        for (j = 0; j < k; ++j) { /* update non-empty centroids */
            if (cnt[j] > 0.0) {
                double nc = sum[j] / cnt[j], d = fabs(nc - centroids[j]);
                centroids[j] = nc;
                if (d > movement) movement = d;
            }
        }
        for (j = 0; j < k; ++j) { /* reseed empties, deterministic */
            double far = -1.0;
            size_t pick = (size_t)-1;
            if (cnt[j] > 0.0) continue;
            for (i = 0; i < n; ++i) {
                double d, best = 0.0;
                size_t c;
                if (!plb_is_finite(x[i])) continue;
                best = x[i] - centroids[0]; best *= best;
                for (c = 1; c < k; ++c) {
                    d = x[i] - centroids[c];
                    d *= d;
                    if (d < best) best = d;
                }
                if (best > far) { far = best; pick = i; }
            }
            if (pick != (size_t)-1) centroids[j] = x[pick];
        }
        if (movement <= tol) break;
        if (it >= max_iter) break;
    }
    qsort(centroids, k, sizeof(double), plb_cmp_double_asc);
    total = 0.0; /* final labels and WCSS against the returned centroids */
    for (i = 0; i < n; ++i) {
        if (!plb_is_finite(x[i])) {
            if (assign != NULL) assign[i] = -1;
            continue;
        }
        {
            size_t best = plb_nearest(centroids, k, x[i]);
            double d = x[i] - centroids[best];
            if (assign != NULL) assign[i] = (int)best;
            total += d * d;
        }
    }
    if (wcss != NULL) *wcss = total;
    if (iterations != NULL) *iterations = it;
    return PLB_OK;
}

/* ---- trend testing ------------------------------------------------------ */

size_t plb_mann_kendall_scratch(size_t n)
{
    return plb_mul_checked(2u, n); /* values in order + sorted copy */
}

int plb_mann_kendall(const double *x, size_t n, plb_mann_kendall_result *out,
                    double *scratch, size_t scratch_n)
{
    double *v, *sorted, tie = 0.0, var, sd, z;
    size_t i, j, m = 0;
    int64_t s = 0;
    int bad;
    if (x == NULL || out == NULL) return PLB_ERR_NULL;
    v = plb_scratch_or_null(scratch, plb_mann_kendall_scratch(n), scratch_n, &bad);
    if (bad) return PLB_ERR_SCRATCH;
    for (i = 0; i < n; ++i) {
        if (plb_is_finite(x[i])) v[m++] = x[i];
    }
    if (m < 3) return PLB_ERR_NODATA;
    /* |S| <= m*(m-1)/2 must fit int64; above ~4.29e9 it does not. */
    if (m > 4294967295ULL) return PLB_ERR_ARG;
    for (i = 0; i + 1 < m; ++i) {
        for (j = i + 1; j < m; ++j) {
            if (v[j] > v[i]) ++s;
            else if (v[j] < v[i]) --s;
        }
    }
    sorted = v + n; /* second half of the scratch */
    memcpy(sorted, v, m * sizeof(double));
    qsort(sorted, m, sizeof(double), plb_cmp_double_asc);
    /* tie groups feed both the variance correction and (via no strict
     * comparisons above) already reduced S. */
    i = 0;
    while (i < m) {
        size_t last = i;
        double t;
        while (last + 1 < m && sorted[last + 1] == sorted[i]) ++last;
        t = (double)(last - i + 1);
        if (t > 1.0) tie += t * (t - 1.0) * (2.0 * t + 5.0);
        i = last + 1;
    }
    var = ((double)m * (double)(m - 1) * (2.0 * (double)m + 5.0) - tie) / 18.0;
    if (var < 0.0) var = 0.0; /* rounding guard */
    out->s = s;
    out->n = m;
    out->tau = (double)s / ((double)m * (double)(m - 1) * 0.5);
    out->var_s = var;
    if (var == 0.0) { /* all values tied: no distribution to compare against */
        out->z = 0.0;
        out->p_value = 1.0;
    } else {
        sd = sqrt(var);
        z = (s > 0) ? ((double)s - 1.0) / sd
            : (s < 0) ? ((double)s + 1.0) / sd
            : 0.0;
        out->z = z;
        out->p_value = erfc(fabs(z) * PLB_SQRT_HALF); /* two-sided normal */
    }
    out->trend = (s > 0) - (s < 0);
    return PLB_OK;
}
