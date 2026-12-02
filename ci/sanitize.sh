#!/usr/bin/env bash
# Build csrc/plb_stats.c and tests/kernel_test.cpp (which also uses
# include/plb_linalg.hpp) with AddressSanitizer and UndefinedBehaviorSanitizer,
# then run it. Exit code 0 means every known-answer check passed and neither
# sanitizer found anything.
set -euo pipefail

root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"

cxx="${CXX:-}"
if [[ -z "$cxx" ]]; then
    if command -v clang++ >/dev/null 2>&1; then
        cxx=clang++
    elif command -v g++ >/dev/null 2>&1; then
        cxx=g++
    else
        echo "error: no C++ compiler found (install clang++ or g++, or set CXX)" >&2
        exit 1
    fi
fi

cc="${CC:-}"
if [[ -z "$cc" ]]; then
    if command -v clang >/dev/null 2>&1; then
        cc=clang
    elif command -v gcc >/dev/null 2>&1; then
        cc=gcc
    else
        echo "error: no C compiler found (install clang or gcc, or set CC)" >&2
        exit 1
    fi
fi

build_dir="$(mktemp -d "${TMPDIR:-/tmp}/plantbench-kernel.XXXXXX")"
trap 'rm -rf -- "$build_dir"' EXIT

sanitize=(-O1 -g -Wall -Wextra -Werror -fno-omit-frame-pointer
          -fsanitize=address,undefined -fno-sanitize-recover=undefined)

# The C statistics kernel is compiled as C99, the way a gateway would build it.
"$cc" -std=c99 "${sanitize[@]}" -I "$root/include" \
    -c "$root/csrc/plb_stats.c" -o "$build_dir/plb_stats.o"

"$cxx" -std=c++17 "${sanitize[@]}" -I "$root/include" \
    "$root/tests/kernel_test.cpp" "$build_dir/plb_stats.o" \
    -o "$build_dir/kernel_test"

ASAN_OPTIONS="detect_leaks=1:halt_on_error=1:abort_on_error=1" \
UBSAN_OPTIONS="halt_on_error=1:print_stacktrace=1:abort_on_error=1" \
    "$build_dir/kernel_test"
