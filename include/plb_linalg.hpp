// plb_linalg.hpp - small dense linear algebra and fitting kernels for plantbench.
//
// Header-only C++17. No dependencies beyond the standard library, no threads,
// no global state. Every routine takes its input by const reference and writes
// its result into a returned struct, so a caller can see why a computation
// failed instead of receiving a silently wrong answer.
//
// Matrices are row-major and use std::size_t for every dimension. Status codes
// are 0 for success, matching the integer status codes of the C surface.
//
// Credit: Yunus Emre Vurgun & Fable 5.2. Licence: MIT.

#ifndef PLB_LINALG_HPP
#define PLB_LINALG_HPP

#include <algorithm>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <limits>
#include <utility>
#include <vector>

namespace plb {

using Vec = std::vector<double>;

// Numeric status of an operation. The underlying value is stable so that a C
// wrapper can pass it through as an integer (0 = ok).
enum class Status : int {
    ok = 0,
    invalid_argument = 1,
    dimension_mismatch = 2,
    not_positive_definite = 3,
    not_converged = 4,
    not_full_rank = 5
};

// Dense row-major matrix. data is kept public and contiguous so a C wrapper
// can copy values in and out without an intermediate representation.
struct Matrix {
    std::size_t rows = 0;
    std::size_t cols = 0;
    std::vector<double> data;

    Matrix() = default;
    Matrix(std::size_t r, std::size_t c, double value = 0.0)
        : rows(r), cols(c), data(r * c, value) {}

    double& operator()(std::size_t i, std::size_t j) { return data[i * cols + j]; }
    double operator()(std::size_t i, std::size_t j) const { return data[i * cols + j]; }

    bool empty() const { return rows == 0 || cols == 0; }
};

namespace detail {

constexpr double kPi = 3.141592653589793238462643383279502884;

inline bool finite(double x) { return std::isfinite(x); }

inline bool all_finite(const Vec& v) {
    for (const double x : v) {
        if (!finite(x)) return false;
    }
    return true;
}

inline bool all_finite(const Matrix& m) {
    if (m.cols != 0 && m.rows > std::numeric_limits<std::size_t>::max() / m.cols) return false;
    if (m.data.size() != m.rows * m.cols) return false;
    for (const double x : m.data) {
        if (!finite(x)) return false;
    }
    return true;
}

inline Matrix identity(std::size_t n) {
    Matrix out(n, n, 0.0);
    for (std::size_t i = 0; i < n; ++i) out(i, i) = 1.0;
    return out;
}

// Lower-triangular Cholesky factor of a symmetric matrix shifted by shift on
// the diagonal. Returns false when the shifted matrix is not positive definite.
inline bool cholesky_try(const Matrix& a, double shift, Matrix& l) {
    const std::size_t n = a.rows;
    l = Matrix(n, n, 0.0);
    for (std::size_t i = 0; i < n; ++i) {
        for (std::size_t j = 0; j <= i; ++j) {
            double sum = a(i, j);
            if (i == j) sum += shift;
            for (std::size_t k = 0; k < j; ++k) sum -= l(i, k) * l(j, k);
            if (i == j) {
                if (!(sum > 0.0) || !finite(sum)) return false;
                l(i, i) = std::sqrt(sum);
            } else {
                if (!(l(j, j) > 0.0)) return false;
                l(i, j) = sum / l(j, j);
            }
        }
    }
    return true;
}

} // namespace detail

// ---------------------------------------------------------------------------
// Cholesky factorisation with optional diagonal jitter
// ---------------------------------------------------------------------------

struct Cholesky {
    Matrix L;             // lower-triangular factor, empty on failure
    double jitter = 0.0;  // absolute diagonal shift that made the factor succeed
    int attempts = 0;     // number of factorisation attempts, including the last
    Status status = Status::ok;

    bool ok() const { return status == Status::ok; }
};

// Factor the symmetric positive-definite matrix A as A = L L^T.
//
// relative_jitter is applied to the diagonal as
//     shift_k = jitter_scale * relative_jitter * 10^k
// where jitter_scale is the mean absolute diagonal entry of A (1.0 when that
// is zero) and k = 0, 1, ... max_attempts - 1. The first factorisation that
// succeeds is returned together with the shift used. A relative_jitter of 0
// disables jitter and performs exactly one attempt.
//
// Returns invalid_argument for a non-square, non-finite or empty-by-dimension
// matrix, or for a negative jitter. On failure the returned L is empty.
inline Cholesky cholesky_factor(const Matrix& a, double relative_jitter = 1e-10,
                                int max_attempts = 6) {
    Cholesky out;
    if (a.rows != a.cols) {
        out.status = Status::dimension_mismatch;
        return out;
    }
    if (!detail::all_finite(a)) {
        out.status = Status::invalid_argument;
        return out;
    }
    if (!(relative_jitter >= 0.0) || !detail::finite(relative_jitter)) {
        out.status = Status::invalid_argument;
        return out;
    }
    if (max_attempts < 1) {
        out.status = Status::invalid_argument;
        return out;
    }

    const std::size_t n = a.rows;
    if (n == 0) {
        out.L = Matrix(0, 0);
        out.attempts = 1;
        out.status = Status::ok;
        return out;
    }

    double scale = 0.0;
    for (std::size_t i = 0; i < n; ++i) scale += std::fabs(a(i, i));
    scale /= static_cast<double>(n);
    if (!(scale > 0.0) || !detail::finite(scale)) scale = 1.0;

    double shift = 0.0;
    const int attempts = relative_jitter > 0.0 ? max_attempts : 1;
    for (int k = 0; k < attempts; ++k) {
        Matrix l;
        if (detail::cholesky_try(a, shift, l)) {
            out.L = std::move(l);
            out.jitter = shift;
            out.attempts = k + 1;
            out.status = Status::ok;
            return out;
        }
        // Escalate the shift; cap it so it stays finite.
        if (shift == 0.0) {
            shift = scale * relative_jitter;
        } else {
            shift *= 10.0;
        }
        if (!detail::finite(shift)) shift = std::numeric_limits<double>::max();
    }
    out.attempts = attempts;
    out.status = Status::not_positive_definite;
    return out;
}

// Solve A x = b from a factor produced by cholesky_factor. Writes x and
// returns ok, or dimension_mismatch / invalid_argument without touching x.
inline Status cholesky_solve(const Cholesky& factor, const Vec& b, Vec& x) {
    if (!factor.ok()) return factor.status;
    const Matrix& l = factor.L;
    if (l.rows != l.cols) return Status::dimension_mismatch;
    if (b.size() != l.rows) return Status::dimension_mismatch;
    if (!detail::all_finite(b) || !detail::all_finite(l)) return Status::invalid_argument;

    const std::size_t n = l.rows;
    Vec y(n, 0.0);
    for (std::size_t i = 0; i < n; ++i) {
        double sum = b[i];
        for (std::size_t k = 0; k < i; ++k) sum -= l(i, k) * y[k];
        if (!(l(i, i) > 0.0)) return Status::not_positive_definite;
        y[i] = sum / l(i, i);
    }

    Vec out(n, 0.0);
    for (std::size_t ii = n; ii > 0; --ii) {
        const std::size_t i = ii - 1;
        double sum = y[i];
        for (std::size_t k = i + 1; k < n; ++k) sum -= l(k, i) * out[k];
        out[i] = sum / l(i, i);
    }
    if (!detail::all_finite(out)) return Status::invalid_argument;
    x = std::move(out);
    return Status::ok;
}

// ---------------------------------------------------------------------------
// Jacobi eigen decomposition of a real symmetric matrix
// ---------------------------------------------------------------------------

struct Eigen {
    Vec values;      // eigenvalues, descending
    Matrix vectors;  // rows[k] is the unit eigenvector for values[k]
    int sweeps = 0;
    Status status = Status::ok;

    bool ok() const { return status == Status::ok; }
};

// Cyclic Jacobi eigen decomposition. Convergence is declared when the
// Frobenius norm of the off-diagonal part is at most tol times the Frobenius
// norm of the whole matrix. Eigenvectors are sign-normalised so that their
// largest-magnitude component is positive, which keeps results deterministic.
inline Eigen jacobi_eigen(const Matrix& a, double tol = 1e-12, int max_sweeps = 100) {
    Eigen out;
    if (a.rows != a.cols) {
        out.status = Status::dimension_mismatch;
        return out;
    }
    if (!detail::all_finite(a)) {
        out.status = Status::invalid_argument;
        return out;
    }
    if (!(tol > 0.0) || !detail::finite(tol) || max_sweeps < 1) {
        out.status = Status::invalid_argument;
        return out;
    }

    const std::size_t n = a.rows;
    out.values.assign(n, 0.0);
    out.vectors = Matrix(n, n, 0.0);
    if (n == 0) {
        out.status = Status::ok;
        return out;
    }

    // Reject matrices that are not symmetric to within a small relative
    // tolerance; silently symmetrising one half would hide an input mistake.
    double amax = 0.0;
    for (std::size_t i = 0; i < n; ++i) {
        for (std::size_t j = 0; j < n; ++j) amax = std::max(amax, std::fabs(a(i, j)));
    }
    const double sym_tol = 1e-10 * std::max(1.0, amax);
    for (std::size_t i = 0; i < n; ++i) {
        for (std::size_t j = i + 1; j < n; ++j) {
            if (std::fabs(a(i, j) - a(j, i)) > sym_tol) {
                out.status = Status::invalid_argument;
                return out;
            }
        }
    }

    Matrix d = a;
    Matrix v = detail::identity(n);

    int sweeps = 0;
    bool converged = false;
    for (; sweeps < max_sweeps; ++sweeps) {
        double off = 0.0;
        double frob = 0.0;
        for (std::size_t i = 0; i < n; ++i) {
            for (std::size_t j = 0; j < n; ++j) {
                const double x = d(i, j);
                frob += x * x;
                if (i != j) off += x * x;
            }
        }
        frob = std::sqrt(frob);
        off = std::sqrt(off);
        if (off == 0.0 || off <= tol * frob) {
            converged = true;
            break;
        }

        for (std::size_t p = 0; p < n; ++p) {
            for (std::size_t q = p + 1; q < n; ++q) {
                const double apq = d(p, q);
                if (apq == 0.0) continue;
                const double theta = (d(q, q) - d(p, p)) / (2.0 * apq);
                double t;
                if (theta == 0.0) {
                    t = 1.0;
                } else {
                    const double sign = theta > 0.0 ? 1.0 : -1.0;
                    t = sign / (std::fabs(theta) + std::sqrt(theta * theta + 1.0));
                }
                const double c = 1.0 / std::sqrt(t * t + 1.0);
                const double s = t * c;

                const double dpp = d(p, p);
                const double dqq = d(q, q);
                for (std::size_t k = 0; k < n; ++k) {
                    if (k == p || k == q) continue;
                    const double dkp = d(k, p);
                    const double dkq = d(k, q);
                    d(k, p) = c * dkp - s * dkq;
                    d(p, k) = d(k, p);
                    d(k, q) = s * dkp + c * dkq;
                    d(q, k) = d(k, q);
                }
                d(p, p) = c * c * dpp - 2.0 * s * c * apq + s * s * dqq;
                d(q, q) = s * s * dpp + 2.0 * s * c * apq + c * c * dqq;
                d(p, q) = 0.0;
                d(q, p) = 0.0;

                for (std::size_t k = 0; k < n; ++k) {
                    const double vkp = v(k, p);
                    const double vkq = v(k, q);
                    v(k, p) = c * vkp - s * vkq;
                    v(k, q) = s * vkp + c * vkq;
                }
            }
        }
    }
    out.sweeps = sweeps;
    out.status = converged ? Status::ok : Status::not_converged;

    // Sort eigenvalues descending, carrying the matching eigenvector rows.
    std::vector<std::size_t> order(n);
    for (std::size_t i = 0; i < n; ++i) order[i] = i;
    std::sort(order.begin(), order.end(), [&](std::size_t x, std::size_t y) {
        return d(x, x) > d(y, y);
    });

    out.vectors = Matrix(n, n, 0.0);
    for (std::size_t k = 0; k < n; ++k) {
        const std::size_t src = order[k];
        out.values[k] = d(src, src);
        for (std::size_t i = 0; i < n; ++i) out.vectors(k, i) = v(i, src);
        // Deterministic sign: largest-magnitude component positive.
        std::size_t big = 0;
        for (std::size_t i = 1; i < n; ++i) {
            if (std::fabs(out.vectors(k, i)) > std::fabs(out.vectors(k, big))) big = i;
        }
        if (out.vectors(k, big) < 0.0) {
            for (std::size_t i = 0; i < n; ++i) out.vectors(k, i) = -out.vectors(k, i);
        }
    }
    return out;
}

// ---------------------------------------------------------------------------
// Ridge regression through the normal equations
// ---------------------------------------------------------------------------

struct Ridge {
    Vec beta;
    double lambda = 0.0;
    Status status = Status::ok;

    bool ok() const { return status == Status::ok; }
};

// Minimise ||X beta - y||^2 + lambda ||beta||^2 by solving
// (X^T X + lambda I) beta = X^T y with Cholesky.
//
// No intercept is added: append a column of ones to X when one is wanted, and
// accept that the intercept is then penalised too.
inline Ridge ridge_solve(const Matrix& x, const Vec& y, double lambda = 1e-6) {
    Ridge out;
    out.lambda = lambda;
    if (x.rows == 0 || x.cols == 0 || x.rows != y.size()) {
        out.status = Status::dimension_mismatch;
        return out;
    }
    if (!detail::all_finite(x) || !detail::all_finite(y)) {
        out.status = Status::invalid_argument;
        return out;
    }
    if (!(lambda >= 0.0) || !detail::finite(lambda)) {
        out.status = Status::invalid_argument;
        return out;
    }

    const std::size_t n = x.rows;
    const std::size_t d = x.cols;
    Matrix gram(d, d, 0.0);
    Vec rhs(d, 0.0);
    for (std::size_t i = 0; i < n; ++i) {
        for (std::size_t j = 0; j < d; ++j) {
            const double xij = x(i, j);
            rhs[j] += xij * y[i];
            for (std::size_t k = 0; k <= j; ++k) gram(j, k) += xij * x(i, k);
        }
    }
    for (std::size_t j = 0; j < d; ++j) {
        gram(j, j) += lambda;
        for (std::size_t k = 0; k < j; ++k) gram(k, j) = gram(j, k);
    }

    const Cholesky factor = cholesky_factor(gram, 0.0, 1);
    if (!factor.ok()) {
        out.status = factor.status;
        return out;
    }
    Vec beta;
    const Status st = cholesky_solve(factor, rhs, beta);
    if (st != Status::ok) {
        out.status = st;
        return out;
    }
    out.beta = std::move(beta);
    out.status = Status::ok;
    return out;
}

// ---------------------------------------------------------------------------
// Householder QR least squares
// ---------------------------------------------------------------------------

struct LeastSquares {
    Vec beta;
    double residual_norm = 0.0;  // ||X beta - y||_2
    std::size_t rank = 0;
    Status status = Status::ok;

    bool ok() const { return status == Status::ok; }
};

// Solve the over-determined least-squares problem min ||X beta - y|| with a
// Householder QR factorisation (no normal equations, so the condition number
// is not squared). Requires rows >= cols.
//
// rank_tolerance <= 0 selects max(rows, cols) * epsilon * max|R_kk|; a diagonal
// entry at or below that threshold is treated as zero. When the matrix is rank
// deficient the returned beta is a best-effort solution and status is
// not_full_rank, so a caller never mistakes it for a unique answer.
inline LeastSquares qr_least_squares(const Matrix& x, const Vec& y,
                                     double rank_tolerance = 0.0) {
    LeastSquares out;
    if (x.rows == 0 || x.cols == 0 || x.rows != y.size()) {
        out.status = Status::dimension_mismatch;
        return out;
    }
    if (x.rows < x.cols) {
        out.status = Status::invalid_argument;  // underdetermined
        return out;
    }
    if (!detail::all_finite(x) || !detail::all_finite(y)) {
        out.status = Status::invalid_argument;
        return out;
    }
    if (rank_tolerance < 0.0 || !detail::finite(rank_tolerance)) {
        out.status = Status::invalid_argument;
        return out;
    }

    const std::size_t m = x.rows;
    const std::size_t n = x.cols;
    Matrix r = x;
    Vec b = y;
    Vec v(m, 0.0);

    for (std::size_t k = 0; k < n; ++k) {
        double norm = 0.0;
        for (std::size_t i = k; i < m; ++i) norm += r(i, k) * r(i, k);
        norm = std::sqrt(norm);
        if (norm == 0.0) continue;

        const double alpha = r(k, k) >= 0.0 ? -norm : norm;
        double vnorm2 = 0.0;
        for (std::size_t i = k; i < m; ++i) {
            v[i] = r(i, k);
            if (i == k) v[i] -= alpha;
            vnorm2 += v[i] * v[i];
        }
        if (vnorm2 == 0.0) continue;

        for (std::size_t j = k; j < n; ++j) {
            double dot = 0.0;
            for (std::size_t i = k; i < m; ++i) dot += v[i] * r(i, j);
            const double f = 2.0 * dot / vnorm2;
            for (std::size_t i = k; i < m; ++i) r(i, j) -= f * v[i];
        }
        double dot = 0.0;
        for (std::size_t i = k; i < m; ++i) dot += v[i] * b[i];
        const double f = 2.0 * dot / vnorm2;
        for (std::size_t i = k; i < m; ++i) b[i] -= f * v[i];

        r(k, k) = alpha;
        for (std::size_t i = k + 1; i < m; ++i) r(i, k) = 0.0;
    }

    double max_diag = 0.0;
    for (std::size_t k = 0; k < n; ++k) max_diag = std::max(max_diag, std::fabs(r(k, k)));
    const double threshold =
        rank_tolerance > 0.0
            ? rank_tolerance
            : static_cast<double>(std::max(m, n)) *
                  std::numeric_limits<double>::epsilon() * max_diag;

    std::size_t rank = 0;
    for (std::size_t k = 0; k < n; ++k) {
        if (std::fabs(r(k, k)) > threshold) ++rank;
    }

    Vec beta(n, 0.0);
    for (std::size_t ii = n; ii > 0; --ii) {
        const std::size_t i = ii - 1;
        if (std::fabs(r(i, i)) <= threshold) {
            beta[i] = 0.0;
            continue;
        }
        double sum = b[i];
        for (std::size_t j = i + 1; j < n; ++j) sum -= r(i, j) * beta[j];
        beta[i] = sum / r(i, i);
    }

    double ss = 0.0;
    for (std::size_t i = n; i < m; ++i) ss += b[i] * b[i];

    out.beta = std::move(beta);
    out.residual_norm = std::sqrt(ss);
    out.rank = rank;
    out.status = rank == n ? Status::ok : Status::not_full_rank;
    return out;
}

// ---------------------------------------------------------------------------
// Principal component analysis
// ---------------------------------------------------------------------------

struct Pca {
    Vec mean;             // per-column mean, length d
    Vec scale;            // per-column divisor, length d (1 when not standardised)
    Matrix components;    // d rows, one component per row, descending variance
    Vec variance;         // d eigenvalues of the covariance/correlation matrix
    Vec explained_ratio;  // variance / total variance (zeros for constant data)
    std::size_t n_samples = 0;
    bool standardize = true;
    Status status = Status::ok;

    bool ok() const { return status == Status::ok; }
};

// Fit PCA to an n x d data matrix. With standardize the columns are centred
// and divided by their sample standard deviation (n-1 divisor), so the
// analysis runs on the correlation matrix; otherwise only centring is applied
// and the covariance matrix is used. A zero-variance column keeps a scale of
// 1.0 and contributes zero variance rather than dividing by zero.
inline Pca pca_fit(const Matrix& x, bool standardize = true) {
    Pca out;
    out.standardize = standardize;
    if (x.rows < 2 || x.cols == 0) {
        out.status = Status::dimension_mismatch;
        return out;
    }
    if (!detail::all_finite(x)) {
        out.status = Status::invalid_argument;
        return out;
    }

    const std::size_t n = x.rows;
    const std::size_t d = x.cols;
    out.n_samples = n;
    out.mean.assign(d, 0.0);
    for (std::size_t i = 0; i < n; ++i) {
        for (std::size_t j = 0; j < d; ++j) out.mean[j] += x(i, j);
    }
    for (std::size_t j = 0; j < d; ++j) out.mean[j] /= static_cast<double>(n);

    out.scale.assign(d, 1.0);
    if (standardize) {
        for (std::size_t j = 0; j < d; ++j) {
            double ss = 0.0;
            for (std::size_t i = 0; i < n; ++i) {
                const double z = x(i, j) - out.mean[j];
                ss += z * z;
            }
            const double sd = std::sqrt(ss / static_cast<double>(n - 1));
            out.scale[j] = sd > 0.0 ? sd : 1.0;
        }
    }

    Matrix z(n, d, 0.0);
    for (std::size_t i = 0; i < n; ++i) {
        for (std::size_t j = 0; j < d; ++j) {
            z(i, j) = (x(i, j) - out.mean[j]) / out.scale[j];
        }
    }

    Matrix cov(d, d, 0.0);
    const double denom = static_cast<double>(n - 1);
    for (std::size_t i = 0; i < n; ++i) {
        for (std::size_t j = 0; j < d; ++j) {
            for (std::size_t k = 0; k <= j; ++k) cov(j, k) += z(i, j) * z(i, k);
        }
    }
    for (std::size_t j = 0; j < d; ++j) {
        for (std::size_t k = 0; k <= j; ++k) {
            cov(j, k) /= denom;
            cov(k, j) = cov(j, k);
        }
    }

    const Eigen eig = jacobi_eigen(cov);
    out.components = eig.vectors;
    out.variance.assign(d, 0.0);
    out.explained_ratio.assign(d, 0.0);
    double total = 0.0;
    for (std::size_t k = 0; k < d; ++k) {
        out.variance[k] = eig.values[k] > 0.0 ? eig.values[k] : 0.0;
        total += out.variance[k];
    }
    if (total > 0.0) {
        for (std::size_t k = 0; k < d; ++k) out.explained_ratio[k] = out.variance[k] / total;
    }
    out.status = eig.status;
    return out;
}

// Project X onto the fitted components. scores has one row per observation and
// d columns (all components); truncate columns for a reduced representation.
inline Status pca_scores(const Pca& model, const Matrix& x, Matrix& scores) {
    if (!model.ok()) return model.status;
    const std::size_t d = model.mean.size();
    if (d == 0 || model.scale.size() != d || model.components.rows != d ||
        model.components.cols != d) {
        return Status::dimension_mismatch;
    }
    if (x.cols != d || x.rows == 0) return Status::dimension_mismatch;
    if (!detail::all_finite(x) || !detail::all_finite(model.components) ||
        !detail::all_finite(model.mean) || !detail::all_finite(model.scale)) return Status::invalid_argument;
    for (double scale : model.scale) if (!(scale > 0.0)) return Status::invalid_argument;

    Matrix out(x.rows, d, 0.0);
    for (std::size_t i = 0; i < x.rows; ++i) {
        for (std::size_t k = 0; k < d; ++k) {
            double sum = 0.0;
            for (std::size_t j = 0; j < d; ++j) {
                sum += ((x(i, j) - model.mean[j]) / model.scale[j]) * model.components(k, j);
            }
            out(i, k) = sum;
        }
    }
    scores = std::move(out);
    return Status::ok;
}

// Reconstruct observations from scores using the first `components` components.
// components == 0 means "all components present in both the model and scores".
// The result has the same shape as the original data matrix.
inline Status pca_reconstruct(const Pca& model, const Matrix& scores, Matrix& reconstructed,
                              std::size_t components = 0) {
    if (!model.ok()) return model.status;
    const std::size_t d = model.mean.size();
    if (d == 0 || model.scale.size() != d || model.components.rows != d ||
        model.components.cols != d) {
        return Status::dimension_mismatch;
    }
    if (scores.rows == 0) return Status::dimension_mismatch;
    std::size_t k = components == 0 ? std::min(scores.cols, model.components.rows) : components;
    if (k == 0 || k > scores.cols || k > model.components.rows) {
        return Status::dimension_mismatch;
    }
    if (!detail::all_finite(scores) || !detail::all_finite(model.components) ||
        !detail::all_finite(model.mean) || !detail::all_finite(model.scale)) return Status::invalid_argument;
    for (double scale : model.scale) if (!(scale > 0.0)) return Status::invalid_argument;

    Matrix out(scores.rows, d, 0.0);
    for (std::size_t i = 0; i < scores.rows; ++i) {
        for (std::size_t j = 0; j < d; ++j) {
            double sum = model.mean[j];
            for (std::size_t c = 0; c < k; ++c) {
                sum += scores(i, c) * model.components(c, j) * model.scale[j];
            }
            out(i, j) = sum;
        }
    }
    reconstructed = std::move(out);
    return Status::ok;
}

// ---------------------------------------------------------------------------
// Nelder-Mead derivative-free minimisation
// ---------------------------------------------------------------------------

struct NelderMeadOptions {
    double step = 1.0;          // absolute offset of the initial simplex per axis
    double tolerance = 1e-9;    // stop when both the function and simplex spread are below
    int max_iterations = 10000;
};

struct NelderMeadResult {
    Vec x;
    double fx = std::numeric_limits<double>::quiet_NaN();
    int iterations = 0;
    int evaluations = 0;
    Status status = Status::ok;

    bool ok() const { return status == Status::ok; }
};

// Minimise f(x) with the standard Nelder-Mead reflection/expansion/contraction/
// shrink scheme (coefficients 1, 2, 0.5, 0.5). The initial simplex offsets
// coordinate i by options.step from x0. Non-finite objective values are treated
// as +infinity during the search; a non-finite value at x0 is rejected.
template <typename Function>
NelderMeadResult nelder_mead(Function f, const Vec& x0,
                             const NelderMeadOptions& options = NelderMeadOptions()) {
    NelderMeadResult out;
    const std::size_t n = x0.size();
    if (n == 0 || !detail::all_finite(x0)) {
        out.status = Status::invalid_argument;
        return out;
    }
    if (!(options.step > 0.0) || !detail::finite(options.step) ||
        !(options.tolerance > 0.0) || !detail::finite(options.tolerance) ||
        options.max_iterations < 1) {
        out.status = Status::invalid_argument;
        return out;
    }

    auto evaluate = [&](const Vec& point) {
        ++out.evaluations;
        const double value = f(point);
        return std::isnan(value) ? std::numeric_limits<double>::infinity() : value;
    };

    const double first = f(x0);
    ++out.evaluations;
    if (!detail::finite(first)) {
        out.status = Status::invalid_argument;
        return out;
    }

    std::vector<Vec> simplex(n + 1, x0);
    std::vector<double> value(n + 1, 0.0);
    simplex[0] = x0;
    value[0] = first;
    for (std::size_t i = 0; i < n; ++i) {
        simplex[i + 1] = x0;
        simplex[i + 1][i] += options.step;
        value[i + 1] = evaluate(simplex[i + 1]);
    }

    const double alpha = 1.0, gamma = 2.0, rho = 0.5, sigma = 0.5;
    bool converged = false;
    while (out.iterations < options.max_iterations) {
        std::size_t best = 0, worst = 0, second_worst = 0;
        for (std::size_t i = 1; i <= n; ++i) {
            if (value[i] < value[best]) best = i;
            if (value[i] > value[worst]) worst = i;
        }
        second_worst = (worst == 0) ? 1 : 0;
        for (std::size_t i = 0; i <= n; ++i) {
            if (i == worst) continue;
            if (i == second_worst) continue;
            if (value[i] > value[second_worst]) second_worst = i;
        }

        double fspread = value[worst] - value[best];
        double xspread = 0.0;
        for (std::size_t j = 0; j < n; ++j) {
            double lo = simplex[0][j], hi = simplex[0][j];
            for (std::size_t i = 1; i <= n; ++i) {
                lo = std::min(lo, simplex[i][j]);
                hi = std::max(hi, simplex[i][j]);
            }
            xspread = std::max(xspread, hi - lo);
        }
        if (fspread <= options.tolerance && xspread <= options.tolerance) {
            converged = true;
            break;
        }

        Vec centroid(n, 0.0);
        for (std::size_t i = 0; i <= n; ++i) {
            if (i == worst) continue;
            for (std::size_t j = 0; j < n; ++j) centroid[j] += simplex[i][j];
        }
        for (std::size_t j = 0; j < n; ++j) centroid[j] /= static_cast<double>(n);

        Vec reflected(n, 0.0);
        for (std::size_t j = 0; j < n; ++j) {
            reflected[j] = centroid[j] + alpha * (centroid[j] - simplex[worst][j]);
        }
        const double fr = evaluate(reflected);

        if (fr < value[best]) {
            Vec expanded(n, 0.0);
            for (std::size_t j = 0; j < n; ++j) {
                expanded[j] = centroid[j] + gamma * (reflected[j] - centroid[j]);
            }
            const double fe = evaluate(expanded);
            if (fe < fr) {
                simplex[worst] = std::move(expanded);
                value[worst] = fe;
            } else {
                simplex[worst] = std::move(reflected);
                value[worst] = fr;
            }
        } else if (fr < value[second_worst]) {
            simplex[worst] = std::move(reflected);
            value[worst] = fr;
        } else {
            bool shrink = false;
            if (fr < value[worst]) {
                // Outside contraction.
                Vec contracted(n, 0.0);
                for (std::size_t j = 0; j < n; ++j) {
                    contracted[j] = centroid[j] + rho * (reflected[j] - centroid[j]);
                }
                const double fc = evaluate(contracted);
                if (fc <= fr) {
                    simplex[worst] = std::move(contracted);
                    value[worst] = fc;
                } else {
                    shrink = true;
                }
            } else {
                // Inside contraction.
                Vec contracted(n, 0.0);
                for (std::size_t j = 0; j < n; ++j) {
                    contracted[j] = centroid[j] + rho * (simplex[worst][j] - centroid[j]);
                }
                const double fc = evaluate(contracted);
                if (fc < value[worst]) {
                    simplex[worst] = std::move(contracted);
                    value[worst] = fc;
                } else {
                    shrink = true;
                }
            }
            if (shrink) {
                for (std::size_t i = 0; i <= n; ++i) {
                    if (i == best) continue;
                    for (std::size_t j = 0; j < n; ++j) {
                        simplex[i][j] =
                            simplex[best][j] + sigma * (simplex[i][j] - simplex[best][j]);
                    }
                    value[i] = evaluate(simplex[i]);
                }
            }
        }
        ++out.iterations;
    }

    std::size_t best = 0;
    for (std::size_t i = 1; i <= n; ++i) {
        if (value[i] < value[best]) best = i;
    }
    out.x = simplex[best];
    out.fx = value[best];
    out.status = converged ? Status::ok : Status::not_converged;
    return out;
}

// ---------------------------------------------------------------------------
// Seeded pseudo-random numbers: xoshiro256** with splitmix64 seeding
// ---------------------------------------------------------------------------

// Deterministic generator. std::uniform_* and std::normal_distribution are not
// used: their output differs between standard libraries, which would make a
// report built from a seed impossible to reproduce on another machine.
class Xoshiro256ss {
public:
    explicit Xoshiro256ss(std::uint64_t seed = 0) { reseed(seed); }

    void reseed(std::uint64_t seed) {
        std::uint64_t state = seed;
        for (std::size_t i = 0; i < 4; ++i) state_[i] = splitmix64_next(state);
        has_spare_ = false;
        spare_ = 0.0;
    }

    std::uint64_t next_u64() {
        const std::uint64_t result = rotl(state_[1] * 5ULL, 7) * 9ULL;
        const std::uint64_t t = state_[1] << 17;
        state_[2] ^= state_[0];
        state_[3] ^= state_[1];
        state_[1] ^= state_[2];
        state_[0] ^= state_[3];
        state_[2] ^= t;
        state_[3] = rotl(state_[3], 45);
        return result;
    }

    // Uniform on [0, 1) with 53 random bits.
    double uniform() {
        return static_cast<double>(next_u64() >> 11) * (1.0 / 9007199254740992.0);
    }

    double uniform(double low, double high) { return low + (high - low) * uniform(); }

    // Standard normal via the Box-Muller transform, with the second value
    // cached so each pair of uniforms yields two independent normals.
    double normal() {
        if (has_spare_) {
            has_spare_ = false;
            return spare_;
        }
        const double u1 = 1.0 - uniform();  // (0, 1], keeps log() finite
        const double u2 = uniform();
        const double radius = std::sqrt(-2.0 * std::log(u1));
        const double angle = 2.0 * detail::kPi * u2;
        spare_ = radius * std::sin(angle);
        has_spare_ = true;
        return radius * std::cos(angle);
    }

    double normal(double mean, double stddev) { return mean + stddev * normal(); }

private:
    static std::uint64_t rotl(std::uint64_t x, int k) {
        return (x << k) | (x >> (64 - k));
    }

    static std::uint64_t splitmix64_next(std::uint64_t& state) {
        state += 0x9E3779B97F4A7C15ULL;
        std::uint64_t z = state;
        z = (z ^ (z >> 30)) * 0xBF58476D1CE4E5B9ULL;
        z = (z ^ (z >> 27)) * 0x94D049BB133111EBULL;
        return z ^ (z >> 31);
    }

    std::uint64_t state_[4] = {0, 0, 0, 0};
    double spare_ = 0.0;
    bool has_spare_ = false;
};

} // namespace plb

#endif // PLB_LINALG_HPP
