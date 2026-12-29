/* plb_stats.c — implementation of the contracts in plb_stats.h.
 *
 * Yunus Emre Vurgun & Fable 5.2 — MIT licence.
 *
 * Plain C99: no allocation, no POSIX, no VLAs, deterministic fixed input
 * order, every kernel compiles for a gateway or a firmware-side build.
 * Do not compile with -ffast-math: the Theil–Sen kernel relies on IEEE
 * rounding to compare slopes exactly.
 */
#include "plb_stats.h"

#include <float.h>  /* DBL_MIN */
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

/* Bottom-up merge sort of a[0..n), ascending, with tmp[0..n) as working
 * memory. Returns whichever of the two arrays holds the result and adds to
 * *inversions the number of pairs i < j with a[i] > a[j] in the input. */
static double *plb_merge_sort(double *a, double *tmp, size_t n,
                              uint64_t *inversions)
{
    double *src = a, *dst = tmp;
    size_t width;
    for (width = 1; width < n; width *= 2) { /* n <= SIZE_MAX/8: no overflow */
        size_t start;
        double *swap;
        for (start = 0; start < n; start += 2 * width) {
            size_t mid = (width < n - start) ? start + width : n;
            size_t end = (width < n - mid) ? mid + width : n;
            size_t i = start, j = mid, k;
            for (k = start; k < end; ++k) {
                if (i < mid && (j >= end || src[i] <= src[j])) {
                    dst[k] = src[i++];
                } else {
                    *inversions += (uint64_t)(mid - i);
                    dst[k] = src[j++];
                }
            }
        }
        swap = src; src = dst; dst = swap;
    }
    return src;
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

/* Theil–Sen. Up to PLB_SEN_SMALL points every slope is written out and
 * sorted. Beyond that the median slope is selected without listing them:
 *
 * For a slope t give each point the key r = y - t*x. Of two points with
 * x_i < x_j, the slope between them is below t exactly when r_i > r_j. So with
 * the points in order of x, the number of slopes below t is the number of
 * inversions in the order of r, which a merge sort counts in O(m log m).
 *
 * Start from the interval that holds every slope, sample slopes inside it,
 * and move its ends to two sample values that enclose the median with high
 * probability; the exact counts tell whether they do. Two or three rounds
 * leave O(m) slopes, which are listed and sorted. (Dillencourt, Mount and
 * Netanyahu 1992; Matousek 1991.) The sampling sequence is fixed, so equal
 * input gives equal output, and it decides only the running time. */
#define PLB_SEN_SMALL 64u
#define PLB_SEN_SMALL_SCRATCH (PLB_SEN_SMALL + PLB_SEN_SMALL * (PLB_SEN_SMALL - 1u) / 2u)
#define PLB_SEN_PER_POINT 12u         /* four point arrays and a slope buffer */
#define PLB_SEN_MAX_POINTS 67108864u  /* 2^26: pair counts stay exact doubles */
#define PLB_SEN_MAX_ROUNDS 200

typedef struct {
    double x, y;
} plb_point;

typedef char plb_point_fits_check[(sizeof(plb_point) == 2u * sizeof(double)) ? 1 : -1];

/* Slopes to pick out of a merge, by their position in the order it meets
 * them: one from each of `want` equal strata, or all of them (want == 0). */
typedef struct {
    double *out;
    size_t have, room, want;
    double stratum;  /* slopes per stratum */
    double next;     /* position of the next one to take */
    uint64_t seen;
    uint64_t random;
} plb_picker;

/* Uniform in [0, 1), splitmix64. */
static double plb_uniform(uint64_t *state)
{
    uint64_t z = (*state += 0x9E3779B97F4A7C15ULL);
    z = (z ^ (z >> 30)) * 0xBF58476D1CE4E5B9ULL;
    z = (z ^ (z >> 27)) * 0x94D049BB133111EBULL;
    return (double)((z ^ (z >> 31)) >> 11) * (1.0 / 9007199254740992.0);
}

static double plb_slope(const plb_point *a, const plb_point *b)
{
    return (b->y - a->y) / (b->x - a->x);
}

/* Exact sign of the sum of n doubles (n <= 6), by keeping the rounding error
 * of every addition (Shewchuk 1997, grow-expansion). */
static int plb_exact_sign(const double *term, int n)
{
    double e[6];
    int i, k, len = 0;
    for (i = 0; i < n; ++i) {
        double q = term[i];
        int kept = 0;
        for (k = 0; k < len; ++k) {
            double sum = q + e[k];
            double part = sum - q;
            double err = (q - (sum - part)) + (e[k] - part);
            if (err != 0.0) e[kept++] = err;
            q = sum;
        }
        if (q != 0.0) e[kept++] = q;
        len = kept;
    }
    /* The parts do not overlap and grow in size: the last one decides. */
    return (len == 0) ? 0 : (e[len - 1] > 0.0) - (e[len - 1] < 0.0);
}

/* Sign of r_a - r_b for the keys r = y - t*x, exact for finite t. For
 * t = -inf the order is x ascending, for +inf x descending; equal x go by y. */
static int plb_key_cmp(double t, const plb_point *a, const plb_point *b)
{
    double dy, tdx, d, bound, term[6];
    if (a->x == b->x) return (a->y > b->y) - (a->y < b->y);
    if (!plb_is_finite(t)) return ((a->x > b->x) == (t > 0.0)) ? -1 : 1;
    dy = a->y - b->y;
    tdx = t * (a->x - b->x);
    d = dy - tdx;
    /* Five roundings of at most 2^-53 each; the bound allows for eight. */
    bound = (fabs(dy) + fabs(tdx)) * (8.0 / 9007199254740992.0);
    if (d > bound) return 1;
    if (d < -bound) return -1;
    /* A tie, or too close to call: common, because t is itself a slope. */
    term[0] = a->y;
    term[1] = -b->y;
    term[2] = -(t * a->x);
    term[3] = -fma(t, a->x, term[2]);
    term[4] = t * b->x;
    term[5] = fma(t, b->x, -term[4]);
    return plb_exact_sign(term, 6);
}

/* Take the wanted ones of the slopes between b and left[0..count). */
static void plb_pick(plb_picker *p, const plb_point *left, size_t count,
                     const plb_point *b)
{
    size_t i;
    if (p->want == 0) {
        for (i = 0; i < count && p->have < p->room; ++i) {
            p->out[p->have++] = plb_slope(&left[i], b);
        }
        return;
    }
    while (p->have < p->want && p->next < (double)(p->seen + count)) {
        i = (size_t)(p->next - (double)p->seen);
        if (i >= count) i = count - 1; /* rounding guard */
        p->out[p->have++] = plb_slope(&left[i], b);
        p->next = floor(((double)p->have + plb_uniform(&p->random)) * p->stratum);
        if (p->next < (double)p->seen) p->next = (double)p->seen;
    }
    p->seen += count;
}

/* Sort points by their key at t into one of a and tmp (returned), counting
 * strict inversions and offering each of them to the picker if there is one. */
static plb_point *plb_sort_by_key(plb_point *a, plb_point *tmp, size_t m,
                                  double t, uint64_t *inversions, plb_picker *pick)
{
    plb_point *src = a, *dst = tmp;
    size_t width;
    *inversions = 0;
    for (width = 1; width < m; width *= 2) {
        size_t start;
        plb_point *swap;
        for (start = 0; start < m; start += 2 * width) {
            size_t mid = (width < m - start) ? start + width : m;
            size_t end = (width < m - mid) ? mid + width : m;
            size_t i = start, j = mid, k;
            for (k = start; k < end; ++k) {
                if (i < mid && (j >= end || plb_key_cmp(t, &src[i], &src[j]) <= 0)) {
                    dst[k] = src[i++];
                } else {
                    if (i < mid) {
                        *inversions += (uint64_t)(mid - i);
                        if (pick != NULL) plb_pick(pick, &src[i], mid - i, &src[j]);
                    }
                    dst[k] = src[j++];
                }
            }
        }
        swap = src; src = dst; dst = swap;
    }
    return src;
}

/* The arrays plb_theil_sen carves out of its scratch. */
typedef struct {
    plb_point *by_x;     /* ascending x, then y */
    plb_point *by_low;   /* by key at the lower end of the interval */
    plb_point *work[2];
    double *slope;       /* sampled or listed slopes */
    size_t room;         /* its length, also the length of work as doubles */
    size_t m;
    uint64_t same_point; /* pairs with equal x and equal y */
} plb_sen_space;

/* Count the slopes below t and the slopes up to t. The points sorted by their
 * key are left in the returned array, those with equal keys in reverse order
 * of x, so that pairs whose slope is t count as already swapped. */
static plb_point *plb_sen_count(const plb_sen_space *s, double t,
                                uint64_t *below, uint64_t *up_to)
{
    plb_point *p;
    size_t i = 0;
    uint64_t equal = 0;
    memcpy(s->work[0], s->by_x, s->m * sizeof(plb_point));
    p = plb_sort_by_key(s->work[0], s->work[1], s->m, t, below, NULL);
    while (i < s->m) {
        size_t last = i, lo, hi;
        while (last + 1 < s->m && plb_key_cmp(t, &p[last], &p[last + 1]) == 0) ++last;
        equal += (uint64_t)(last - i + 1) * (uint64_t)(last - i) / 2u;
        for (lo = i, hi = last; lo < hi; ++lo, --hi) {
            plb_point swap = p[lo];
            p[lo] = p[hi];
            p[hi] = swap;
        }
        i = last + 1;
    }
    *up_to = *below + (equal - s->same_point);
    return p;
}

/* The slope of rank k (from 0) among `total`. *next receives the slope of rank
 * k + 1 when it comes out of the same work, and is left alone otherwise. */
static int plb_sen_select(const plb_sen_space *s, uint64_t total, uint64_t k,
                          double *value, double *next)
{
    /* The slope is in the open interval (low, high), which holds the slopes of
     * rank first .. last-1. */
    double low = -INFINITY, high = INFINITY;
    uint64_t first = 0, last = total, below, up_to;
    int round, end;
    plb_picker pick;
    memset(&pick, 0, sizeof pick);
    pick.random = 0x706C616E74ULL;
    pick.out = s->slope;
    pick.room = s->room;
    memcpy(s->by_low, s->by_x, s->m * sizeof(plb_point));
    for (round = 0; round < PLB_SEN_MAX_ROUNDS; ++round) {
        uint64_t inside = last - first;
        double *v, at, spread;
        pick.have = 0;
        pick.seen = 0;
        pick.want = 0;
        if (inside > s->room) {
            pick.want = s->m;
            pick.stratum = (double)inside / (double)pick.want;
            pick.next = floor(plb_uniform(&pick.random) * pick.stratum);
        }
        memcpy(s->work[0], s->by_low, s->m * sizeof(plb_point));
        (void)plb_sort_by_key(s->work[0], s->work[1], s->m, high, &up_to, &pick);
        if (up_to != inside || pick.have == 0) return PLB_ERR_ARG; /* out of range */
        v = plb_merge_sort(s->slope, (double *)s->work[0], pick.have, &below);
        if (pick.want == 0) {
            *value = v[k - first];
            if (k + 1 < last) *next = v[k + 1 - first];
            return PLB_OK;
        }
        if (v != s->slope) memcpy(s->slope, v, pick.have * sizeof(double));
        /* Where the slope should be in the sample, and three standard
         * deviations of that position: at most sqrt(n)/2 each. */
        at = (double)(k - first) / (double)inside * (double)pick.have;
        spread = 1.5 * sqrt((double)pick.have);
        for (end = 0; end < 2; ++end) {
            double pos = end ? at + spread : at - spread, t;
            plb_point *p;
            if (!(pos >= 0.0 && pos < (double)pick.have)) continue;
            t = s->slope[(size_t)pos];
            /* A slope is rounded, so one from inside can land on an end. */
            if (t <= low) t = nextafter(low, INFINITY);
            if (t >= high) t = nextafter(high, -INFINITY);
            if (!(t > low && t < high)) {
                *value = low; /* no double in between: exact to one rounding */
                return PLB_OK;
            }
            p = plb_sen_count(s, t, &below, &up_to);
            if (k < below) {
                high = t;
                last = below;
            } else if (k >= up_to) {
                low = t;
                first = up_to;
                memcpy(s->by_low, p, s->m * sizeof(plb_point));
            } else {
                *value = t;
                if (k + 1 < up_to) *next = t;
                return PLB_OK;
            }
        }
    }
    return PLB_ERR_ARG;
}

size_t plb_theil_sen_scratch(size_t n)
{
    size_t need;
    if (n < 2) return n; /* no pairs possible; still need the value copies */
    if (n <= PLB_SEN_SMALL) return n + n * (n - 1) / 2;
    if (n > PLB_SEN_MAX_POINTS) return SIZE_MAX;
    /* Never less than for fewer points, so one buffer can serve them all. */
    need = plb_mul_checked(PLB_SEN_PER_POINT, n);
    return (need < PLB_SEN_SMALL_SCRATCH) ? PLB_SEN_SMALL_SCRATCH : need;
}

/* Every slope of m points, sorted: their median. s holds m*(m-1)/2 doubles. */
static int plb_sen_all_pairs(const double *x, const double *y, size_t n,
                             double *s, double *slope)
{
    size_t i, j, ns = 0;
    for (i = 0; i < n; ++i) {
        double xi = (x == NULL) ? (double)i : x[i];
        if (!plb_is_finite(xi) || !plb_is_finite(y[i])) continue;
        for (j = i + 1; j < n; ++j) {
            double xj = (x == NULL) ? (double)j : x[j];
            double dx;
            if (!plb_is_finite(xj) || !plb_is_finite(y[j])) continue;
            dx = xj - xi;
            if (dx == 0.0) continue; /* vertical pair: no slope */
            s[ns++] = (y[j] - y[i]) / dx;
        }
    }
    if (ns == 0) return PLB_ERR_DEGEN; /* every x equal: no slope exists */
    qsort(s, ns, sizeof(double), plb_cmp_double_asc);
    *slope = plb_quantile_sorted(s, ns, 0.5);
    return PLB_OK;
}

/* The power of two that brings a largest magnitude of `top` to about 2^aim,
 * or 0 when it lies between 2^low and 2^400, where the selection needs no
 * scaling. */
static int plb_sen_shift(double top, int low, int aim)
{
    int e;
    if (top == 0.0) return 0;
    (void)frexp(top, &e);
    return (e >= low && e <= 400) ? 0 : aim - e;
}

/* The median slope of m > PLB_SEN_SMALL points without listing every slope. */
static int plb_sen_by_selection(const double *x, const double *y, size_t n,
                                size_t m, double *scratch, double *slope)
{
    plb_sen_space s;
    plb_point *p = (plb_point *)(void *)scratch;
    uint64_t total, ignored;
    double middle = 0.0, next = NAN, unused, top_x = 0.0, top_y = 0.0;
    size_t i, j = 0;
    int st, shift_x, shift_y;
    s.m = m;
    s.by_x = p;
    s.by_low = p + m;
    s.work[0] = p + 2 * m;
    s.work[1] = p + 3 * m;
    s.slope = scratch + 8 * m;
    s.room = 4 * m;
    s.same_point = 0;
    for (i = 0; i < n; ++i) {
        double xi = (x == NULL) ? (double)i : x[i];
        if (!plb_is_finite(xi) || !plb_is_finite(y[i])) continue;
        s.work[0][j].x = xi;
        s.work[0][j].y = y[i];
        if (fabs(xi) > top_x) top_x = fabs(xi);
        if (fabs(y[i]) > top_y) top_y = fabs(y[i]);
        ++j;
    }
    p = plb_sort_by_key(s.work[0], s.work[1], m, -INFINITY, &ignored, NULL);
    memcpy(s.by_x, p, m * sizeof(plb_point));
    p = s.by_x;
    total = (uint64_t)m * (uint64_t)(m - 1) / 2u;
    for (i = 0; i < m; i = j) { /* pairs with equal x have no slope */
        size_t run = i;         /* start of the points equal to p[j - 1] */
        for (j = i + 1; j < m && p[j].x == p[i].x; ++j) {
            if (p[j].y != p[run].y) run = j;
            s.same_point += (uint64_t)(j - run);
        }
        total -= (uint64_t)(j - i) * (uint64_t)(j - i - 1) / 2u;
    }
    if (total == 0) return PLB_ERR_DEGEN;
    /* Exact comparison needs room below the products t*x for their rounding
     * errors, and room above for differences. Powers of two change no digit of
     * a slope, so data near either end of the range of a double is moved to
     * its middle and the slope moved back. */
    shift_x = plb_sen_shift(top_x, -20, 0);
    shift_y = plb_sen_shift(top_y, -400, 400);
    if (shift_x != 0 || shift_y != 0) {
        for (j = 0; j < m; ++j) {
            const plb_point was = p[j];
            plb_point *now = &p[j];
            now->x = ldexp(was.x, shift_x);
            now->y = ldexp(was.y, shift_y);
            /* Moving down can lose a value that is tiny beside the largest. */
            if ((shift_x < 0 && was.x != 0.0 && fabs(now->x) < DBL_MIN) ||
                (shift_y < 0 && was.y != 0.0 && fabs(now->y) < DBL_MIN)) {
                return PLB_ERR_ARG;
            }
        }
    }
    st = plb_sen_select(&s, total, (total - 1) / 2u, &middle, &next);
    if (st == PLB_OK && total % 2u == 0) { /* the mean of the middle two */
        if (isnan(next)) st = plb_sen_select(&s, total, total / 2u, &next, &unused);
        middle += 0.5 * (next - middle);
    }
    if (st == PLB_OK) *slope = ldexp(middle, shift_x - shift_y);
    return st;
}

int plb_theil_sen(const double *x, const double *y, size_t n,
                 plb_senfit *out, double *scratch, size_t scratch_n)
{
    size_t i, j, m = 0;
    int bad, st, index_mode = (x == NULL);
    double *s, mx, my, b = 0.0;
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
    /* Both medians are taken, so the slopes can use the scratch from its start. */
    st = (m <= PLB_SEN_SMALL) ? plb_sen_all_pairs(x, y, n, s, &b)
                              : plb_sen_by_selection(x, y, n, m, s, &b);
    if (st != PLB_OK) return st;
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
    return plb_mul_checked(2u, n); /* values and the merge buffer */
}

int plb_mann_kendall(const double *x, size_t n, plb_mann_kendall_result *out,
                    double *scratch, size_t scratch_n)
{
    double *v, *sorted, tie = 0.0, var, sd, z;
    size_t i, m = 0;
    uint64_t pairs, falling = 0, tied = 0;
    int64_t s;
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
    /* A pair that falls is an inversion, which sorting counts on the way; ties
     * are adjacent afterwards. Every other pair rises. */
    sorted = plb_merge_sort(v, v + n, m, &falling);
    i = 0;
    while (i < m) { /* tie groups also correct the variance */
        size_t last = i;
        double t;
        while (last + 1 < m && sorted[last + 1] == sorted[i]) ++last;
        t = (double)(last - i + 1);
        if (t > 1.0) tie += t * (t - 1.0) * (2.0 * t + 5.0);
        tied += (uint64_t)(last - i + 1) * (uint64_t)(last - i) / 2u;
        i = last + 1;
    }
    pairs = (uint64_t)m * (uint64_t)(m - 1) / 2u;
    s = (int64_t)(pairs - tied - falling) - (int64_t)falling;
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
