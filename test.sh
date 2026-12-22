#!/usr/bin/env bash
# Run every test: the Rust workspace (bar, SDK with all its features, Rust plugins)
# and the Python plugins' pytest suites.
#
#   ./test.sh            # all tests
#   ./test.sh --clippy   # and clippy afterwards
#
# Extra arguments after `--` go to `cargo test` (e.g. ./test.sh -- weather).
set -euo pipefail

root="$(cd "$(dirname "$(realpath "${BASH_SOURCE[0]}")")" && pwd)"

# No working cargo or Python test deps (e.g. rustup without a default toolchain):
# use the flake's dev shell.
if ! cargo --version >/dev/null 2>&1 || ! python3 -c 'import pytest, analogue_clock' >/dev/null 2>&1; then
    if [[ -z "${IN_NIX_SHELL:-}" ]] && command -v nix >/dev/null; then
        exec nix develop "$root" --command "$root/test.sh" "$@"
    fi
    echo "test.sh: cargo, pytest or analogue_clock not found (try: nix develop)" >&2
    exit 1
fi

clippy=false
cargo_args=()
while (($#)); do
    case "$1" in
        --clippy) clippy=true ;;
        --) shift; cargo_args=("$@"); break ;;
        *) echo "test.sh: unknown option $1" >&2; exit 2 ;;
    esac
    shift
done

cd "$root"
failed=()

echo "== cargo test"
cargo test --workspace --all-features -- "${cargo_args[@]}" || failed+=("cargo test")

for tests in plugins/*/tests; do
    [[ -n "$(find "$tests" -name 'test_*.py' -print -quit)" ]] || continue
    echo "== pytest $tests"
    python3 -m pytest -q -p no:cacheprovider "$tests" || failed+=("pytest $tests")
done

if $clippy; then
    echo "== cargo clippy"
    cargo clippy --workspace --all-targets --all-features || failed+=("cargo clippy")
fi

if ((${#failed[@]})); then
    printf 'FAILED: %s\n' "${failed[@]}" >&2
    exit 1
fi
echo "all tests passed"
