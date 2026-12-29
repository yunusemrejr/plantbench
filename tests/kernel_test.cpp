// Known-answer tests for the plantbench C++ numerical kernels.
//
// Each routine is exercised on planted data whose answer can be checked by
// hand: small matrices with exact factors, a PCA data set with one direction of
// variance, a quadratic and the Rosenbrock function for the optimiser, and
// fixed xoshiro256** sequences generated from the published algorithm.
//
// The C statistics kernel (csrc/plb_stats.c, declared in plb_stats.h) is checked
// the same way, with every scratch buffer allocated at exactly the size the
// kernel's own helper reports, so any overrun is an AddressSanitizer error.
//
// Built and run under AddressSanitizer + UndefinedBehaviorSanitizer by
// ci/sanitize.sh. Exit code 0 means every check passed.

#include "plb_linalg.hpp"
#include "plb_stats.h"

#include <algorithm>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <string>
#include <initializer_list>
#include <vector>

namespace {

int g_checks = 0;
int g_failures = 0;

void check(bool condition, const char* expression, const char* file, int line) {
    ++g_checks;
    if (!condition) {
        ++g_failures;
        std::fprintf(stderr, "FAIL %s:%d: %s\n", file, line, expression);
    }
}

void check_near(double got, double want, double tolerance, const char* what, const char* file,
                int line) {
    ++g_checks;
    const double scale = std::max(1.0, std::max(std::fabs(got), std::fabs(want)));
    if (!(std::fabs(got - want) <= tolerance * scale)) {
        ++g_failures;
        std::fprintf(stderr, "FAIL %s:%d: %s got %.17g want %.17g (tol %.3g)\n", file, line, what,
                     got, want, tolerance);
    }
}

#define CHECK(condition) check((condition), #condition, __FILE__, __LINE__)
#define CHECK_NEAR(got, want, tolerance) \
    check_near((got), (want), (tolerance), #got, __FILE__, __LINE__)

plb::Matrix make_matrix(std::size_t rows, std::size_t cols,
                       std::initializer_list<double> values) {
    plb::Matrix m(rows, cols);
    const std::vector<double> v(values);
    CHECK(v.size() == m.data.size());
    std::copy(v.begin(), v.end(), m.data.begin());
    return m;
}

plb::Vec make_vec(std::initializer_list<double> values) { return plb::Vec(values); }

double dot(const plb::Vec& a, const plb::Vec& b) {
    double sum = 0.0;
    for (std::size_t i = 0; i < a.size(); ++i) sum += a[i] * b[i];
    return sum;
}

double norm(const plb::Vec& a) { return std::sqrt(dot(a, a)); }

plb::Vec matvec(const plb::Matrix& a, const plb::Vec& x) {
    plb::Vec y(a.rows, 0.0);
    for (std::size_t i = 0; i < a.rows; ++i) {
        for (std::size_t j = 0; j < a.cols; ++j) y[i] += a(i, j) * x[j];
    }
    return y;
}

void test_matrix() {
    plb::Matrix m(2, 3);
    CHECK(m.rows == 2);
    CHECK(m.cols == 3);
    CHECK(m.data.size() == 6);
    CHECK(!m.empty());
    m(0, 0) = 1.0;
    m(1, 2) = 6.0;
    CHECK_NEAR(m.data[0], 1.0, 0.0);
    CHECK_NEAR(m.data[5], 6.0, 0.0);  // row-major storage
    CHECK_NEAR(m(1, 2), 6.0, 0.0);
    CHECK((plb::Matrix(0, 0).empty()));
}

void test_cholesky() {
    const plb::Matrix a =
        make_matrix(3, 3, {4, 12, -16, 12, 37, -43, -16, -43, 98});
    const plb::Cholesky factor = plb::cholesky_factor(a);
    CHECK(factor.ok());
    CHECK(factor.status == plb::Status::ok);
    CHECK(factor.attempts == 1);
    CHECK_NEAR(factor.jitter, 0.0, 0.0);
    CHECK(factor.L.rows == 3 && factor.L.cols == 3);
    CHECK_NEAR(factor.L(0, 0), 2.0, 1e-14);
    CHECK_NEAR(factor.L(1, 0), 6.0, 1e-14);
    CHECK_NEAR(factor.L(1, 1), 1.0, 1e-14);
    CHECK_NEAR(factor.L(2, 0), -8.0, 1e-14);
    CHECK_NEAR(factor.L(2, 1), 5.0, 1e-14);
    CHECK_NEAR(factor.L(2, 2), 3.0, 1e-14);
    CHECK_NEAR(factor.L(0, 1), 0.0, 0.0);

    const plb::Vec b = make_vec({-20.0, -43.0, 192.0});  // A * [1, 2, 3]
    plb::Vec x;
    CHECK(plb::cholesky_solve(factor, b, x) == plb::Status::ok);
    CHECK(x.size() == 3);
    CHECK_NEAR(x[0], 1.0, 1e-12);
    CHECK_NEAR(x[1], 2.0, 1e-12);
    CHECK_NEAR(x[2], 3.0, 1e-12);

    // Wrong shape is reported, not guessed at.
    plb::Vec wrong;
    CHECK(plb::cholesky_solve(factor, make_vec({1.0, 2.0}), wrong) ==
          plb::Status::dimension_mismatch);
    CHECK(plb::cholesky_factor(make_matrix(2, 3, {1, 0, 0, 0, 1, 0})).status ==
          plb::Status::dimension_mismatch);

    // A positive-semidefinite singular matrix fails without jitter and
    // succeeds once small diagonal jitter is allowed.
    const plb::Matrix singular = make_matrix(2, 2, {1, 1, 1, 1});
    const plb::Cholesky strict = plb::cholesky_factor(singular, 0.0, 1);
    CHECK(strict.status == plb::Status::not_positive_definite);
    CHECK(!strict.ok());
    const plb::Cholesky jittered = plb::cholesky_factor(singular, 1e-10);
    CHECK(jittered.ok());
    CHECK(jittered.attempts >= 2);
    CHECK(jittered.jitter > 0.0);
    plb::Vec xs;
    CHECK(plb::cholesky_solve(jittered, make_vec({2.0, 2.0}), xs) == plb::Status::ok);
    CHECK_NEAR(xs[0], 1.0, 1e-8);
    CHECK_NEAR(xs[1], 1.0, 1e-8);

    // A negative-definite matrix cannot be rescued by positive jitter.
    CHECK(plb::cholesky_factor(make_matrix(1, 1, {-1.0})).status ==
          plb::Status::not_positive_definite);

    // Non-finite input is rejected at the boundary.
    CHECK(plb::cholesky_factor(make_matrix(1, 1, {std::nan("")})).status ==
          plb::Status::invalid_argument);
}

void test_jacobi() {
    const plb::Matrix a = make_matrix(2, 2, {2, 1, 1, 2});
    const plb::Eigen eig = plb::jacobi_eigen(a);
    CHECK(eig.ok());
    CHECK(eig.values.size() == 2);
    CHECK_NEAR(eig.values[0], 3.0, 1e-12);
    CHECK_NEAR(eig.values[1], 1.0, 1e-12);
    CHECK_NEAR(eig.vectors.rows, 2, 0.0);
    CHECK_NEAR(eig.vectors.cols, 2, 0.0);
    for (std::size_t k = 0; k < 2; ++k) {
        plb::Vec v(2, 0.0);
        v[0] = eig.vectors(k, 0);
        v[1] = eig.vectors(k, 1);
        CHECK_NEAR(norm(v), 1.0, 1e-12);
        const plb::Vec av = matvec(a, v);
        CHECK_NEAR(av[0], eig.values[k] * v[0], 1e-12);
        CHECK_NEAR(av[1], eig.values[k] * v[1], 1e-12);
        // Deterministic sign: the largest-magnitude component is positive.
        const std::size_t big = std::fabs(v[0]) >= std::fabs(v[1]) ? 0 : 1;
        CHECK(v[big] >= 0.0);
    }
    plb::Vec v0(2, 0.0), v1(2, 0.0);
    v0[0] = eig.vectors(0, 0);
    v0[1] = eig.vectors(0, 1);
    v1[0] = eig.vectors(1, 0);
    v1[1] = eig.vectors(1, 1);
    CHECK_NEAR(dot(v0, v1), 0.0, 1e-12);
    CHECK_NEAR(eig.vectors(0, 0), std::sqrt(0.5), 1e-12);
    CHECK_NEAR(eig.vectors(0, 1), std::sqrt(0.5), 1e-12);

    // Diagonal matrix: eigenvalues are the diagonal, sorted descending.
    const plb::Eigen diag = plb::jacobi_eigen(make_matrix(3, 3, {5, 0, 0, 0, -2, 0, 0, 0, 1}));
    CHECK(diag.ok());
    CHECK_NEAR(diag.values[0], 5.0, 1e-12);
    CHECK_NEAR(diag.values[1], 1.0, 1e-12);
    CHECK_NEAR(diag.values[2], -2.0, 1e-12);

    // A permutation matrix has eigenvalues +1 and -1.
    const plb::Eigen perm = plb::jacobi_eigen(make_matrix(2, 2, {0, 1, 1, 0}));
    CHECK(perm.ok());
    CHECK_NEAR(perm.values[0], 1.0, 1e-12);
    CHECK_NEAR(perm.values[1], -1.0, 1e-12);

    CHECK(plb::jacobi_eigen(make_matrix(2, 2, {1, 2, 0, 1})).status ==
          plb::Status::invalid_argument);
    CHECK(plb::jacobi_eigen(make_matrix(2, 3, {1, 0, 0, 0, 1, 0})).status ==
          plb::Status::dimension_mismatch);
    CHECK(plb::jacobi_eigen(plb::Matrix(0, 0)).status == plb::Status::ok);
}

void test_ridge() {
    const plb::Matrix x = make_matrix(3, 2, {1, 0, 0, 1, 1, 1});
    const plb::Vec y = make_vec({1.0, 2.0, 3.0});

    const plb::Ridge exact = plb::ridge_solve(x, y, 0.0);
    CHECK(exact.ok());
    CHECK_NEAR(exact.beta[0], 1.0, 1e-12);
    CHECK_NEAR(exact.beta[1], 2.0, 1e-12);

    const plb::Ridge ridge = plb::ridge_solve(x, y, 1.0);
    CHECK(ridge.ok());
    CHECK_NEAR(ridge.lambda, 1.0, 0.0);
    CHECK_NEAR(ridge.beta[0], 0.875, 1e-12);
    CHECK_NEAR(ridge.beta[1], 1.375, 1e-12);

    CHECK(plb::ridge_solve(x, make_vec({1.0, 2.0}), 0.0).status ==
          plb::Status::dimension_mismatch);
    CHECK(plb::ridge_solve(x, y, -1.0).status == plb::Status::invalid_argument);
    CHECK(plb::ridge_solve(x, y, std::nan("")).status == plb::Status::invalid_argument);
}

void test_qr() {
    const plb::Matrix x = make_matrix(3, 2, {1, 0, 0, 1, 1, 1});

    const plb::LeastSquares exact = plb::qr_least_squares(x, make_vec({1.0, 2.0, 3.0}));
    CHECK(exact.ok());
    CHECK(exact.rank == 2);
    CHECK_NEAR(exact.beta[0], 1.0, 1e-12);
    CHECK_NEAR(exact.beta[1], 2.0, 1e-12);
    CHECK_NEAR(exact.residual_norm, 0.0, 1e-12);

    const plb::LeastSquares noisy = plb::qr_least_squares(x, make_vec({1.0, 2.0, 4.0}));
    CHECK(noisy.ok());
    CHECK(noisy.rank == 2);
    CHECK_NEAR(noisy.beta[0], 4.0 / 3.0, 1e-12);
    CHECK_NEAR(noisy.beta[1], 7.0 / 3.0, 1e-12);
    CHECK_NEAR(noisy.residual_norm, std::sqrt(1.0 / 3.0), 1e-12);

    // A square system is solved exactly.
    const plb::LeastSquares square =
        plb::qr_least_squares(make_matrix(2, 2, {2, 1, 1, 3}), make_vec({5.0, 7.0}));
    CHECK(square.ok());
    CHECK_NEAR(square.beta[0], 1.6, 1e-12);
    CHECK_NEAR(square.beta[1], 1.8, 1e-12);

    // Duplicate columns are rank deficient, not silently inverted.
    const plb::LeastSquares deficient =
        plb::qr_least_squares(make_matrix(3, 2, {1, 1, 2, 2, 3, 3}), make_vec({1.0, 2.0, 3.0}));
    CHECK(deficient.status == plb::Status::not_full_rank);
    CHECK(deficient.rank == 1);

    CHECK(plb::qr_least_squares(make_matrix(2, 3, {1, 0, 0, 0, 1, 0}), make_vec({1.0, 2.0}))
              .status == plb::Status::invalid_argument);
    CHECK(plb::qr_least_squares(x, make_vec({1.0, 2.0})).status ==
          plb::Status::dimension_mismatch);
}

void test_pca() {
    const plb::Matrix x = make_matrix(3, 2, {1, 2, 2, 4, 3, 6});
    const plb::Pca pca = plb::pca_fit(x, true);
    CHECK(pca.ok());
    CHECK(pca.n_samples == 3);
    CHECK(pca.standardize);
    CHECK_NEAR(pca.mean[0], 2.0, 1e-12);
    CHECK_NEAR(pca.mean[1], 4.0, 1e-12);
    CHECK_NEAR(pca.scale[0], 1.0, 1e-12);
    CHECK_NEAR(pca.scale[1], 2.0, 1e-12);
    CHECK_NEAR(pca.variance[0], 2.0, 1e-12);
    CHECK_NEAR(pca.variance[1], 0.0, 1e-12);
    CHECK_NEAR(pca.explained_ratio[0], 1.0, 1e-12);
    CHECK_NEAR(pca.explained_ratio[1], 0.0, 1e-12);
    CHECK_NEAR(pca.components(0, 0), std::sqrt(0.5), 1e-12);
    CHECK_NEAR(pca.components(0, 1), std::sqrt(0.5), 1e-12);
    CHECK_NEAR(pca.components(1, 0), std::sqrt(0.5), 1e-12);
    CHECK_NEAR(pca.components(1, 1), -std::sqrt(0.5), 1e-12);

    plb::Matrix scores;
    CHECK(plb::pca_scores(pca, x, scores) == plb::Status::ok);
    CHECK(scores.rows == 3 && scores.cols == 2);
    CHECK_NEAR(scores(0, 0), -std::sqrt(2.0), 1e-12);
    CHECK_NEAR(scores(1, 0), 0.0, 1e-12);
    CHECK_NEAR(scores(2, 0), std::sqrt(2.0), 1e-12);
    CHECK_NEAR(scores(0, 1), 0.0, 1e-12);

    // One component carries all the variance, so a one-component
    // reconstruction returns the original data.
    plb::Matrix rebuilt;
    CHECK(plb::pca_reconstruct(pca, scores, rebuilt, 1) == plb::Status::ok);
    CHECK(rebuilt.rows == 3 && rebuilt.cols == 2);
    for (std::size_t i = 0; i < 3; ++i) {
        for (std::size_t j = 0; j < 2; ++j) CHECK_NEAR(rebuilt(i, j), x(i, j), 1e-12);
    }
    CHECK(plb::pca_reconstruct(pca, scores, rebuilt, 2) == plb::Status::ok);
    for (std::size_t i = 0; i < 3; ++i) {
        for (std::size_t j = 0; j < 2; ++j) CHECK_NEAR(rebuilt(i, j), x(i, j), 1e-12);
    }

    // Without standardisation the covariance matrix [[1,2],[2,4]] has
    // leading eigenvalue 5 and the same direction.
    const plb::Pca covariance = plb::pca_fit(x, false);
    CHECK(covariance.ok());
    CHECK_NEAR(covariance.scale[0], 1.0, 0.0);
    CHECK_NEAR(covariance.scale[1], 1.0, 0.0);
    CHECK_NEAR(covariance.variance[0], 5.0, 1e-12);
    CHECK_NEAR(covariance.variance[1], 0.0, 1e-12);
    CHECK_NEAR(covariance.explained_ratio[0], 1.0, 1e-12);

    // Constant data has no variance and must not divide by zero or emit NaN.
    const plb::Pca constant =
        plb::pca_fit(make_matrix(3, 2, {5, 5, 5, 5, 5, 5}), true);
    CHECK(constant.ok());
    CHECK_NEAR(constant.variance[0], 0.0, 0.0);
    CHECK_NEAR(constant.variance[1], 0.0, 0.0);
    CHECK_NEAR(constant.explained_ratio[0], 0.0, 0.0);
    CHECK(std::isfinite(constant.components(0, 0)));

    plb::Matrix ignored;
    CHECK(plb::pca_fit(make_matrix(1, 2, {1, 2}), true).status ==
          plb::Status::dimension_mismatch);
    CHECK(plb::pca_scores(pca, make_matrix(3, 1, {1, 2, 3}), ignored) ==
          plb::Status::dimension_mismatch);
    CHECK(plb::pca_reconstruct(pca, scores, ignored, 3) == plb::Status::dimension_mismatch);
}

void test_nelder_mead() {
    // Offset quadratic has its minimum at (3, -1) with value 7.
    const auto quadratic = [](const plb::Vec& v) {
        const double dx = v[0] - 3.0;
        const double dy = v[1] + 1.0;
        return dx * dx + dy * dy + 7.0;
    };
    plb::NelderMeadOptions options;
    options.step = 1.0;
    options.tolerance = 1e-9;
    options.max_iterations = 5000;
    const plb::NelderMeadResult quadratic_result =
        plb::nelder_mead(quadratic, make_vec({0.0, 0.0}), options);
    CHECK(quadratic_result.ok());
    CHECK(quadratic_result.iterations > 0);
    CHECK(quadratic_result.evaluations > 0);
    CHECK_NEAR(quadratic_result.x[0], 3.0, 1e-4);
    CHECK_NEAR(quadratic_result.x[1], -1.0, 1e-4);
    CHECK_NEAR(quadratic_result.fx, 7.0, 1e-8);

    // Rosenbrock: minimum at (1, 1) with value 0.
    const auto rosenbrock = [](const plb::Vec& v) {
        const double a = 1.0 - v[0];
        const double b = v[1] - v[0] * v[0];
        return a * a + 100.0 * b * b;
    };
    plb::NelderMeadOptions rosen_options;
    rosen_options.step = 0.5;
    rosen_options.tolerance = 1e-9;
    rosen_options.max_iterations = 20000;
    const plb::NelderMeadResult rosen =
        plb::nelder_mead(rosenbrock, make_vec({-1.2, 1.0}), rosen_options);
    CHECK(rosen.ok());
    CHECK_NEAR(rosen.x[0], 1.0, 1e-3);
    CHECK_NEAR(rosen.x[1], 1.0, 1e-3);
    CHECK(rosen.fx < 1e-8);

    CHECK(plb::nelder_mead(quadratic, plb::Vec{}).status == plb::Status::invalid_argument);
    plb::NelderMeadOptions bad = options;
    bad.step = 0.0;
    CHECK(plb::nelder_mead(quadratic, make_vec({0.0, 0.0}), bad).status ==
          plb::Status::invalid_argument);

    const auto nan_at_start = [](const plb::Vec&) { return std::nan(""); };
    CHECK(plb::nelder_mead(nan_at_start, make_vec({0.0})).status ==
          plb::Status::invalid_argument);
}

void test_rng() {
    // Known answers from the splitmix64 seeding and xoshiro256** algorithm.
    plb::Xoshiro256ss zero(0);
    CHECK(zero.next_u64() == 0x99EC5F36CB75F2B4ULL);
    CHECK(zero.next_u64() == 0xBF6E1F784956452AULL);
    CHECK(zero.next_u64() == 0x1A5F849D4933E6E0ULL);

    plb::Xoshiro256ss zero_uniform(0);
    CHECK_NEAR(zero_uniform.uniform(), 0.6012629994179048, 1e-15);
    CHECK_NEAR(zero_uniform.uniform(), 0.7477740925472398, 1e-15);
    CHECK_NEAR(zero_uniform.uniform(), 0.10301998939503632, 1e-15);

    plb::Xoshiro256ss normal(12345);
    CHECK_NEAR(normal.normal(), 1.129398567405541, 1e-12);
    CHECK_NEAR(normal.normal(), 1.203377073436398, 1e-12);
    CHECK_NEAR(normal.normal(), 2.453652515653584, 1e-12);
    CHECK_NEAR(normal.normal(), 0.7690429067285078, 1e-12);

    // Same seed, same stream; a different seed diverges.
    plb::Xoshiro256ss a(7), b(7), c(8);
    bool same = true;
    bool different = false;
    for (int i = 0; i < 200; ++i) {
        const std::uint64_t x = a.next_u64();
        if (x != b.next_u64()) same = false;
        if (x != c.next_u64()) different = true;
    }
    CHECK(same);
    CHECK(different);
    plb::Xoshiro256ss d(7), e(99);
    d.reseed(99);
    CHECK(d.next_u64() == e.next_u64());

    // Distribution sanity: range, mean, variance.
    plb::Xoshiro256ss stats(2024);
    double lo = 1.0, hi = 0.0, sum = 0.0, ss = 0.0;
    const int n = 50000;
    for (int i = 0; i < n; ++i) {
        const double u = stats.uniform();
        CHECK(u >= 0.0 && u < 1.0);
        lo = std::min(lo, u);
        hi = std::max(hi, u);
        sum += u;
        ss += u * u;
    }
    const double mean = sum / n;
    const double variance = ss / n - mean * mean;
    CHECK_NEAR(mean, 0.5, 0.01);
    CHECK_NEAR(variance, 1.0 / 12.0, 0.01);
    CHECK(lo < 0.001);
    CHECK(hi > 0.999);

    plb::Xoshiro256ss ranged(5);
    for (int i = 0; i < 1000; ++i) {
        const double u = ranged.uniform(-3.0, 5.0);
        CHECK(u >= -3.0 && u < 5.0);
    }

    plb::Xoshiro256ss gauss(11);
    double gsum = 0.0, gss = 0.0;
    const int m = 50000;
    for (int i = 0; i < m; ++i) {
        const double z = gauss.normal();
        gsum += z;
        gss += z * z;
    }
    const double gmean = gsum / m;
    const double gvar = gss / m - gmean * gmean;
    CHECK_NEAR(gmean, 0.0, 0.02);
    CHECK_NEAR(gvar, 1.0, 0.03);

    plb::Xoshiro256ss shifted(13);
    const double z = shifted.normal(10.0, 2.0);
    plb::Xoshiro256ss plain(13);
    CHECK_NEAR(z, 10.0 + 2.0 * plain.normal(), 1e-15);
}

// ---- C statistics kernel (plb_stats.h) ---------------------------------------

const double kNaN = std::nan("");

// Scratch of exactly `n` doubles: a write past the end is a sanitizer error.
std::vector<double> scratch_of(std::size_t n) { return std::vector<double>(n, 0.0); }

void test_stats_counts_and_moments() {
    const double x[] = {1.0, kNaN, INFINITY, 2.0, -INFINITY};
    CHECK(plb_finite_count(x, 5) == 2);
    CHECK(plb_finite_count(nullptr, 5) == 0);
    CHECK(std::string(plb_status_string(PLB_OK)) == "ok");
    for (int code : {PLB_ERR_NULL, PLB_ERR_ARG, PLB_ERR_NODATA, PLB_ERR_DEGEN, PLB_ERR_SCRATCH, -99}) {
        CHECK(std::strlen(plb_status_string(code)) > 0);
    }

    double out = 0.0;
    const double m[] = {1.0, 2.0, 3.0, kNaN};
    CHECK(plb_mean(m, 4, &out) == PLB_OK);
    CHECK_NEAR(out, 2.0, 1e-15);
    const double none[] = {kNaN, INFINITY};
    CHECK(plb_mean(none, 2, &out) == PLB_ERR_NODATA);
    CHECK(plb_mean(nullptr, 2, &out) == PLB_ERR_NULL);
    CHECK(plb_mean(m, 4, nullptr) == PLB_ERR_NULL);

    const double v[] = {1.0, 2.0, 3.0, 4.0};
    CHECK(plb_variance(v, 4, 1, &out) == PLB_OK);
    CHECK_NEAR(out, 5.0 / 3.0, 1e-15);
    CHECK(plb_variance(v, 4, 0, &out) == PLB_OK);
    CHECK_NEAR(out, 1.25, 1e-15);
    CHECK(plb_variance(v, 1, 1, &out) == PLB_ERR_NODATA);
    CHECK(plb_variance(v, 1, 0, &out) == PLB_OK);
    CHECK_NEAR(out, 0.0, 1e-15);
}

void test_stats_order() {
    const double x[] = {4.0, 1.0, 3.0, 2.0, kNaN};
    auto s = scratch_of(plb_quantile_scratch(5));
    CHECK(s.size() == 5);
    double out = 0.0;
    // Quartiles pin the sort direction: a descending sort would swap them.
    CHECK(plb_quantile(x, 5, 0.25, &out, s.data(), s.size()) == PLB_OK);
    CHECK_NEAR(out, 1.75, 1e-15);
    CHECK(plb_quantile(x, 5, 0.75, &out, s.data(), s.size()) == PLB_OK);
    CHECK_NEAR(out, 3.25, 1e-15);
    CHECK(plb_quantile(x, 5, 0.0, &out, s.data(), s.size()) == PLB_OK);
    CHECK_NEAR(out, 1.0, 1e-15);
    CHECK(plb_quantile(x, 5, 1.0, &out, s.data(), s.size()) == PLB_OK);
    CHECK_NEAR(out, 4.0, 1e-15);
    CHECK(plb_median(x, 5, &out, s.data(), s.size()) == PLB_OK);
    CHECK_NEAR(out, 2.5, 1e-15);
    CHECK(plb_quantile(x, 5, 1.5, &out, s.data(), s.size()) == PLB_ERR_ARG);
    CHECK(plb_quantile(x, 5, kNaN, &out, s.data(), s.size()) == PLB_ERR_ARG);
    CHECK(plb_quantile(x, 5, 0.5, &out, s.data(), 2) == PLB_ERR_SCRATCH);
    CHECK(plb_quantile(x, 5, 0.5, &out, nullptr, 0) == PLB_ERR_SCRATCH);
    CHECK(plb_quantile(nullptr, 5, 0.5, &out, s.data(), s.size()) == PLB_ERR_NULL);
    CHECK(plb_median(nullptr, 0, &out, nullptr, 0) == PLB_ERR_NULL);
    const double empty[] = {kNaN};
    CHECK(plb_median(empty, 1, &out, s.data(), s.size()) == PLB_ERR_NODATA);

    const double y[] = {1.0, 2.0, 3.0, 4.0, 5.0};
    auto m = scratch_of(plb_mad_scratch(5));
    CHECK(plb_mad(y, 5, &out, m.data(), m.size()) == PLB_OK);
    CHECK_NEAR(out, 1.0, 1e-15);
    CHECK(plb_mad(y, 5, &out, m.data(), 4) == PLB_ERR_SCRATCH);

    const double w[] = {1.0, 2.0, 3.0, 4.0, 5.0, kNaN};
    auto mw = scratch_of(plb_mad_scratch(6));
    std::vector<double> z(6, 0.0);
    CHECK(plb_robust_z(w, 6, z.data(), mw.data(), mw.size()) == PLB_OK);
    CHECK_NEAR(z[2], 0.0, 1e-15);
    CHECK_NEAR(z[3], 0.6744897501960817, 1e-14);
    CHECK_NEAR(z[0], -2.0 * 0.6744897501960817, 1e-14);
    CHECK(std::isnan(z[5]));
    const double flat[] = {2.0, 2.0, 2.0};
    auto mf = scratch_of(plb_mad_scratch(3));
    std::vector<double> zf(3, 0.0);
    CHECK(plb_robust_z(flat, 3, zf.data(), mf.data(), mf.size()) == PLB_ERR_DEGEN);
}

void test_stats_association() {
    double out = 0.0;
    const double x[] = {1.0, 2.0, 3.0, 4.0};
    const double up[] = {2.0, 4.0, 6.0, 8.0};
    const double down[] = {8.0, 6.0, 4.0, 2.0};
    const double flat[] = {5.0, 5.0, 5.0, 5.0};
    CHECK(plb_pearson(x, up, 4, &out) == PLB_OK);
    CHECK_NEAR(out, 1.0, 1e-14);
    CHECK(plb_pearson(x, down, 4, &out) == PLB_OK);
    CHECK_NEAR(out, -1.0, 1e-14);
    CHECK(plb_pearson(x, flat, 4, &out) == PLB_ERR_DEGEN);
    CHECK(plb_pearson(x, up, 1, &out) == PLB_ERR_NODATA);
    CHECK(plb_pearson(nullptr, up, 4, &out) == PLB_ERR_NULL);
    const double xm[] = {1.0, 2.0, kNaN, 4.0};
    const double ym[] = {2.0, 4.0, 99.0, 8.0};
    CHECK(plb_pearson(xm, ym, 4, &out) == PLB_OK);
    CHECK_NEAR(out, 1.0, 1e-14);

    // Spearman: monotone but non-linear data has rank correlation exactly 1.
    const double sq[] = {1.0, 4.0, 9.0, 16.0};
    auto s = scratch_of(plb_spearman_scratch(4));
    CHECK(s.size() == 16);
    CHECK(plb_spearman(x, sq, 4, &out, s.data(), s.size()) == PLB_OK);
    CHECK_NEAR(out, 1.0, 1e-14);
    // Ties get midranks: x ranks 0,1.5,1.5,3 against y ranks 0,1,2,3 -> 3/sqrt(10).
    const double tied[] = {1.0, 2.0, 2.0, 3.0};
    CHECK(plb_spearman(tied, x, 4, &out, s.data(), s.size()) == PLB_OK);
    CHECK_NEAR(out, 3.0 / std::sqrt(10.0), 1e-14);
    CHECK(plb_spearman(x, flat, 4, &out, s.data(), s.size()) == PLB_ERR_DEGEN);
    CHECK(plb_spearman(x, sq, 4, &out, s.data(), 15) == PLB_ERR_SCRATCH);
    // A missing pair is dropped from both sides; scratch is sized for all n.
    auto s5 = scratch_of(plb_spearman_scratch(5));
    const double xs[] = {1.0, 2.0, kNaN, 3.0, 4.0};
    const double ys[] = {10.0, 20.0, 5.0, 30.0, kNaN};
    CHECK(plb_spearman(xs, ys, 5, &out, s5.data(), s5.size()) == PLB_OK);
    CHECK_NEAR(out, 1.0, 1e-14);
}

void test_stats_series() {
    const double x[] = {1.0, 2.0, 3.0, 4.0, 5.0};
    double r[3] = {0.0, 0.0, 0.0};
    CHECK(plb_autocorr(x, 5, 2, r) == PLB_OK);
    CHECK_NEAR(r[0], 1.0, 1e-15);
    CHECK_NEAR(r[1], 4.0 / 6.0, 1e-15);
    CHECK_NEAR(r[2], -1.0 / 5.0, 1e-15);
    CHECK(plb_autocorr(x, 5, 5, r) == PLB_ERR_ARG);
    const double flat[] = {2.0, 2.0, 2.0};
    CHECK(plb_autocorr(flat, 3, 1, r) == PLB_ERR_DEGEN);
    CHECK(plb_autocorr(nullptr, 3, 1, r) == PLB_ERR_NULL);

    const double c[] = {0.0, 0.0, 3.0, kNaN};
    double hi[4], lo[4];
    CHECK(plb_cusum(c, 4, 1.0, 0.5, hi, lo) == PLB_OK);
    CHECK_NEAR(hi[0], 0.0, 1e-15);
    CHECK_NEAR(hi[2], 1.5, 1e-15);
    CHECK_NEAR(lo[0], 0.5, 1e-15);
    CHECK_NEAR(lo[1], 1.0, 1e-15);
    CHECK_NEAR(lo[2], 0.0, 1e-15);
    CHECK(std::isnan(hi[3]) && std::isnan(lo[3]));
    CHECK(plb_cusum(c, 4, 1.0, 0.5, nullptr, nullptr) == PLB_OK);
    CHECK(plb_cusum(c, 4, kNaN, 0.5, hi, lo) == PLB_ERR_ARG);
    const double none[] = {kNaN};
    CHECK(plb_cusum(none, 1, 0.0, 0.0, hi, lo) == PLB_ERR_NODATA);
}

void test_stats_fits() {
    const double x[] = {0.0, 1.0, 2.0, 3.0};
    const double y[] = {1.0, 3.0, 5.0, 7.0};
    plb_linfit fit{};
    CHECK(plb_linreg(x, y, 4, &fit) == PLB_OK);
    CHECK_NEAR(fit.slope, 2.0, 1e-14);
    CHECK_NEAR(fit.intercept, 1.0, 1e-14);
    CHECK_NEAR(fit.r2, 1.0, 1e-14);
    CHECK(fit.n == 4);
    const double flat[] = {4.0, 4.0, 4.0, 4.0};
    CHECK(plb_linreg(x, flat, 4, &fit) == PLB_OK);
    CHECK_NEAR(fit.slope, 0.0, 1e-14);
    CHECK(std::isnan(fit.r2));
    CHECK(plb_linreg(flat, y, 4, &fit) == PLB_ERR_DEGEN);
    CHECK(plb_linreg(x, y, 1, &fit) == PLB_ERR_NODATA);

    // Theil-Sen scratch is n + n(n-1)/2 for even and odd n alike.
    const std::size_t want[] = {0, 1, 3, 6, 10, 15, 21, 28, 36, 45, 55};
    for (std::size_t n = 0; n <= 10; ++n) CHECK(plb_theil_sen_scratch(n) == want[n]);
    CHECK(plb_theil_sen_scratch(SIZE_MAX / 2) == SIZE_MAX);

    plb_senfit sen{};
    // Odd n = 3 and even n = 4, scratch allocated to the exact size.
    const double y3[] = {2.0, 4.0, 6.0};
    auto s3 = scratch_of(plb_theil_sen_scratch(3));
    CHECK(plb_theil_sen(nullptr, y3, 3, &sen, s3.data(), s3.size()) == PLB_OK);
    CHECK_NEAR(sen.slope, 2.0, 1e-14);
    CHECK_NEAR(sen.intercept, 2.0, 1e-14);
    CHECK(sen.n == 3);
    auto s4 = scratch_of(plb_theil_sen_scratch(4));
    CHECK(plb_theil_sen(nullptr, y, 4, &sen, s4.data(), s4.size()) == PLB_OK);
    CHECK_NEAR(sen.slope, 2.0, 1e-14);
    CHECK_NEAR(sen.intercept, 1.0, 1e-14);
    CHECK(sen.n == 4);
    // One wild point does not move the robust slope (odd n = 5).
    const double wild[] = {0.0, 1.0, 2.0, 3.0, 100.0};
    auto s5 = scratch_of(plb_theil_sen_scratch(5));
    CHECK(plb_theil_sen(nullptr, wild, 5, &sen, s5.data(), s5.size()) == PLB_OK);
    CHECK_NEAR(sen.slope, 1.0, 1e-14);
    CHECK_NEAR(sen.intercept, 0.0, 1e-14);
    // Explicit x, with a missing pair dropped.
    const double xe[] = {1.0, 2.0, kNaN, 4.0};
    const double ye[] = {2.0, 4.0, 9.0, 8.0};
    auto s4b = scratch_of(plb_theil_sen_scratch(4));
    CHECK(plb_theil_sen(xe, ye, 4, &sen, s4b.data(), s4b.size()) == PLB_OK);
    CHECK_NEAR(sen.slope, 2.0, 1e-14);
    CHECK(sen.n == 3);
    CHECK(plb_theil_sen(nullptr, y, 4, &sen, s4.data(), s4.size() - 1) == PLB_ERR_SCRATCH);
    const double same_x[] = {1.0, 1.0, 1.0, 1.0};
    CHECK(plb_theil_sen(same_x, y, 4, &sen, s4.data(), s4.size()) == PLB_ERR_DEGEN);
}

void test_stats_kmeans() {
    CHECK(plb_kmeans_scratch(2) == 6);
    const double x[] = {0.1, 0.2, 0.9, 1.0, kNaN};
    auto s = scratch_of(plb_kmeans_scratch(2));
    double centroids[2] = {0.0, 0.0};
    int assign[5] = {7, 7, 7, 7, 7};
    double wcss = -1.0;
    std::size_t iterations = 0;
    CHECK(plb_kmeans_1d(x, 5, 2, 100, 1e-12, centroids, assign, &wcss, &iterations, s.data(),
                       s.size()) == PLB_OK);
    CHECK_NEAR(centroids[0], 0.15, 1e-12);
    CHECK_NEAR(centroids[1], 0.95, 1e-12);
    CHECK(assign[0] == 0 && assign[1] == 0 && assign[2] == 1 && assign[3] == 1);
    CHECK(assign[4] == -1);
    CHECK_NEAR(wcss, 4.0 * 0.0025, 1e-12);
    CHECK(iterations >= 1 && iterations <= 100);

    // Descending input still returns ascending centroids with matching labels.
    const double d[] = {9.0, 1.0, 8.0, 2.0};
    int da[4];
    CHECK(plb_kmeans_1d(d, 4, 2, 100, 1e-12, centroids, da, nullptr, nullptr, s.data(), s.size()) ==
          PLB_OK);
    CHECK_NEAR(centroids[0], 1.5, 1e-12);
    CHECK_NEAR(centroids[1], 8.5, 1e-12);
    CHECK(da[0] == 1 && da[1] == 0 && da[2] == 1 && da[3] == 0);

    // Three groups need scratch for k = 3.
    const double g[] = {0.0, 0.1, 5.0, 5.1, 10.0, 10.1};
    auto s3 = scratch_of(plb_kmeans_scratch(3));
    double c3[3];
    CHECK(plb_kmeans_1d(g, 6, 3, 100, 1e-12, c3, nullptr, nullptr, nullptr, s3.data(), s3.size()) ==
          PLB_OK);
    CHECK_NEAR(c3[0], 0.05, 1e-12);
    CHECK_NEAR(c3[1], 5.05, 1e-12);
    CHECK_NEAR(c3[2], 10.05, 1e-12);

    CHECK(plb_kmeans_1d(x, 5, 0, 100, 1e-12, centroids, assign, nullptr, nullptr, s.data(), s.size()) ==
          PLB_ERR_ARG);
    CHECK(plb_kmeans_1d(x, 5, 2, 0, 1e-12, centroids, assign, nullptr, nullptr, s.data(), s.size()) ==
          PLB_ERR_ARG);
    CHECK(plb_kmeans_1d(x, 5, 2, 100, 0.0, centroids, assign, nullptr, nullptr, s.data(), s.size()) ==
          PLB_ERR_ARG);
    CHECK(plb_kmeans_1d(x, 5, 5, 100, 1e-12, centroids, assign, nullptr, nullptr, s.data(), s.size()) ==
          PLB_ERR_SCRATCH);
    CHECK(plb_kmeans_1d(x, 5, 2, 100, 1e-12, centroids, assign, nullptr, nullptr, s.data(), 5) ==
          PLB_ERR_SCRATCH);
    CHECK(plb_kmeans_1d(x, 5, 6, 100, 1e-12, centroids, assign, nullptr, nullptr, nullptr, 0) ==
          PLB_ERR_SCRATCH);
    auto s5 = scratch_of(plb_kmeans_scratch(5));
    double c5[5];
    CHECK(plb_kmeans_1d(x, 5, 5, 100, 1e-12, c5, assign, nullptr, nullptr, s5.data(), s5.size()) ==
          PLB_ERR_NODATA);
}

void test_stats_mann_kendall() {
    CHECK(plb_mann_kendall_scratch(5) == 10);
    const double up[] = {1.0, 2.0, 3.0, 4.0, 5.0};
    auto s = scratch_of(plb_mann_kendall_scratch(5));
    plb_mann_kendall_result r{};
    CHECK(plb_mann_kendall(up, 5, &r, s.data(), s.size()) == PLB_OK);
    CHECK(r.s == 10 && r.n == 5 && r.trend == 1);
    CHECK_NEAR(r.tau, 1.0, 1e-15);
    CHECK_NEAR(r.var_s, 50.0 / 3.0, 1e-14);
    CHECK_NEAR(r.z, 9.0 / std::sqrt(50.0 / 3.0), 1e-14);
    CHECK_NEAR(r.p_value, std::erfc(r.z * std::sqrt(0.5)), 1e-14);
    CHECK(r.p_value > 0.027 && r.p_value < 0.028);

    const double down[] = {5.0, 4.0, 3.0, 2.0, 1.0};
    CHECK(plb_mann_kendall(down, 5, &r, s.data(), s.size()) == PLB_OK);
    CHECK(r.s == -10 && r.trend == -1);
    CHECK(r.z < 0.0);

    // Ties lower the variance: groups {2,2} -> tie term 2*1*9.
    const double tied[] = {1.0, 2.0, 2.0, 3.0};
    auto st = scratch_of(plb_mann_kendall_scratch(4));
    CHECK(plb_mann_kendall(tied, 4, &r, st.data(), st.size()) == PLB_OK);
    CHECK(r.s == 5);
    CHECK_NEAR(r.tau, 5.0 / 6.0, 1e-15);
    CHECK_NEAR(r.var_s, 138.0 / 18.0, 1e-14);
    CHECK_NEAR(r.z, 4.0 / std::sqrt(138.0 / 18.0), 1e-14);

    const double all_tied[] = {3.0, 3.0, 3.0};
    auto s3 = scratch_of(plb_mann_kendall_scratch(3));
    CHECK(plb_mann_kendall(all_tied, 3, &r, s3.data(), s3.size()) == PLB_OK);
    CHECK(r.s == 0 && r.trend == 0);
    CHECK_NEAR(r.p_value, 1.0, 1e-15);

    // Missing values are dropped; fewer than three values left is NODATA.
    const double gaps[] = {1.0, kNaN, 2.0, kNaN, 3.0};
    CHECK(plb_mann_kendall(gaps, 5, &r, s.data(), s.size()) == PLB_OK);
    CHECK(r.n == 3 && r.s == 3);
    CHECK(plb_mann_kendall(up, 2, &r, s.data(), s.size()) == PLB_ERR_NODATA);
    CHECK(plb_mann_kendall(up, 5, &r, s.data(), 9) == PLB_ERR_SCRATCH);
    CHECK(plb_mann_kendall(nullptr, 5, &r, s.data(), s.size()) == PLB_ERR_NULL);
}

// Deterministic values for the long-series tests: xorshift64.
struct Sequence {
    std::uint64_t state;
    std::uint64_t next() {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        return state;
    }
    double unit() { return double(next() >> 11) / 9007199254740992.0; }
};

// The median of every pairwise slope, listed and sorted.
bool median_of_all_slopes(const double* x, const std::vector<double>& y, double& median) {
    std::vector<double> slopes;
    for (std::size_t i = 0; i < y.size(); ++i) {
        const double xi = x ? x[i] : double(i);
        if (!std::isfinite(xi) || !std::isfinite(y[i])) continue;
        for (std::size_t j = i + 1; j < y.size(); ++j) {
            const double xj = x ? x[j] : double(j);
            if (!std::isfinite(xj) || !std::isfinite(y[j]) || xj == xi) continue;
            slopes.push_back((y[j] - y[i]) / (xj - xi));
        }
    }
    if (slopes.empty()) return false;
    std::sort(slopes.begin(), slopes.end());
    const std::size_t m = slopes.size();
    const double low = slopes[(m - 1) / 2];
    median = low + 0.5 * (slopes[m / 2] - low);
    return true;
}

// Above 64 points Theil-Sen selects the median slope instead of listing them
// all. It must find the same one, whatever the ties, gaps and repeated times.
void test_stats_long_theil_sen() {
    CHECK(plb_theil_sen_scratch(64) == 64 + 64 * 63 / 2);
    CHECK(plb_theil_sen_scratch(1000) == 12000);
    CHECK(plb_theil_sen_scratch((std::size_t(1) << 26) + 1) == SIZE_MAX);
    for (std::size_t n = 1; n < 300; ++n)
        CHECK(plb_theil_sen_scratch(n) <= plb_theil_sen_scratch(n + 1));

    Sequence rnd{0x9E3779B97F4A7C15ULL};
    for (int round = 0; round < 420; ++round) {
        const std::size_t n = 60 + rnd.next() % 240;
        const double slope = (rnd.unit() - 0.5) * std::pow(10.0, double(rnd.next() % 9) - 4.0);
        std::vector<double> x(n), y(n);
        for (std::size_t i = 0; i < n; ++i) {
            const double t = double(i);
            switch (round % 6) {
                case 0: x[i] = 1.7e9 + 0.1 * t; break;         // Unix time, 10 Hz
                case 1: x[i] = double(rnd.next() % 5); break;  // few distinct x
                case 2: x[i] = 1000.0 * rnd.unit(); break;     // unsorted
                case 3: x[i] = std::floor(t / 3.0); break;     // three readings each
                default: x[i] = t; break;
            }
            switch (round % 7) {
                case 0: y[i] = slope * t + rnd.unit(); break;
                case 1: y[i] = std::round(20.0 * rnd.unit()) / 10.0; break;  // quantised
                case 2: y[i] = slope * t; break;                // all slopes nearly equal
                case 3: y[i] = double(rnd.next() % 2); break;   // half of them zero
                case 4: y[i] = t < 80.0 ? 1.0 : 2.0; break;     // one step
                case 5: y[i] = 1.0 / (rnd.unit() - 0.5); break; // wild
                default: y[i] = 5.0; break;                     // constant
            }
            if (rnd.next() % 40 == 0) y[i] = kNaN;
            if (rnd.next() % 60 == 0) x[i] = kNaN;
        }
        const double* px = round % 4 == 3 ? nullptr : x.data();
        double want = 0.0;
        CHECK(median_of_all_slopes(px, y, want));
        plb_senfit fit{};
        auto s = scratch_of(plb_theil_sen_scratch(n));
        CHECK(plb_theil_sen(px, y.data(), n, &fit, s.data(), s.size()) == PLB_OK);
        // Relative to the slope itself, so small slopes are held to it too.
        CHECK(std::fabs(fit.slope - want) <= 1e-15 * std::fabs(want));
    }

    // 20,000 points: the full list would be 1.6 GB.
    std::vector<double> y(20000);
    for (std::size_t i = 0; i < y.size(); ++i)
        y[i] = 0.25 * double(i) + (i % 10 == 0 ? 1e6 : double(i % 3) - 1.0);
    plb_senfit fit{};
    auto s = scratch_of(plb_theil_sen_scratch(y.size()));
    CHECK(plb_theil_sen(nullptr, y.data(), y.size(), &fit, s.data(), s.size()) == PLB_OK);
    CHECK_NEAR(fit.slope, 0.25, 1e-6);
    CHECK(fit.n == y.size());

    // Values at the ends of the range of a double, where a product or its
    // rounding error would underflow or a difference overflow.
    for (const double unit : {1e-323, 1e-310, 1e-200, 1e200, 1.7e306}) {
        for (const double step : {1e-300, 1e-150, 1.0, 1e150}) {
            for (const std::size_t mod : {67, 101}) {
                std::vector<double> x(100), v(100);
                for (std::size_t i = 0; i < x.size(); ++i) {
                    x[i] = double(i) * step;
                    v[i] = double((mod == 67 ? i * i : i * i * i) % mod) * unit;
                }
                double want = 0.0;
                CHECK(median_of_all_slopes(x.data(), v, want));
                if (!std::isfinite(want) || std::fabs(want) < 1e-290) continue;
                plb_senfit f{};
                auto w = scratch_of(plb_theil_sen_scratch(100));
                CHECK(plb_theil_sen(x.data(), v.data(), 100, &f, w.data(), w.size()) == PLB_OK);
                CHECK(std::fabs(f.slope - want) <= 1e-15 * std::fabs(want));
            }
        }
    }

    // Every x equal, and values that no common scale can hold: a status.
    std::vector<double> same(200, 7.0), mixed(200);
    for (std::size_t i = 0; i < mixed.size(); ++i)
        mixed[i] = i % 2 ? 1.7e308 * rnd.unit() : 1e-300 * rnd.unit();
    auto h = scratch_of(plb_theil_sen_scratch(200));
    CHECK(plb_theil_sen(same.data(), mixed.data(), 200, &fit, h.data(), h.size()) ==
          PLB_ERR_DEGEN);
    CHECK(plb_theil_sen(nullptr, mixed.data(), 200, &fit, h.data(), h.size()) == PLB_ERR_ARG);
}

// S from the merge sort against the definition, pair by pair.
void test_stats_long_mann_kendall() {
    Sequence rnd{0xD1B54A32D192ED03ULL};
    for (int round = 0; round < 200; ++round) {
        const std::size_t n = 3 + rnd.next() % 200;
        const std::uint64_t levels = round % 3 == 0 ? 4 : 1000000;
        std::vector<double> v(n);
        for (double& value : v) value = double(rnd.next() % levels);
        std::int64_t want = 0;
        for (std::size_t i = 0; i < n; ++i)
            for (std::size_t j = i + 1; j < n; ++j) want += (v[j] > v[i]) - (v[j] < v[i]);
        plb_mann_kendall_result r{};
        auto s = scratch_of(plb_mann_kendall_scratch(n));
        CHECK(plb_mann_kendall(v.data(), n, &r, s.data(), s.size()) == PLB_OK);
        CHECK(r.s == want);
    }
}

void test_stats() {
    test_stats_long_theil_sen();
    test_stats_long_mann_kendall();
    test_stats_counts_and_moments();
    test_stats_order();
    test_stats_association();
    test_stats_series();
    test_stats_fits();
    test_stats_kmeans();
    test_stats_mann_kendall();
}

}  // namespace

int main() {
    test_stats();
    test_matrix();
    test_cholesky();
    test_jacobi();
    test_ridge();
    test_qr();
    test_pca();
    test_nelder_mead();
    test_rng();

    plb::Matrix malformed(2, 2);
    malformed.data.clear();
    CHECK(plb::cholesky_factor(malformed).status == plb::Status::invalid_argument);
    plb::Cholesky bad_factor;
    bad_factor.L = malformed;
    plb::Vec solution;
    CHECK(plb::cholesky_solve(bad_factor, {1.0, 2.0}, solution) == plb::Status::invalid_argument);
    plb::Matrix data(2, 2, 1.0);
    auto model = plb::pca_fit(data);
    model.components.data.clear();
    plb::Matrix output;
    CHECK(plb::pca_scores(model, data, output) == plb::Status::invalid_argument);
    CHECK(plb::pca_reconstruct(model, data, output) == plb::Status::invalid_argument);

    if (g_failures == 0) {
        std::printf("kernel_test: %d checks passed\n", g_checks);
        return 0;
    }
    std::fprintf(stderr, "kernel_test: %d of %d checks failed\n", g_failures, g_checks);
    return 1;
}
