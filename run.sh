#!/usr/bin/env bash
# Build the bar and its plugins from this checkout and run it against a config dir.
#
#   ./run.sh [--release] [CONFIG_DIR] [BAR COMMAND / OPTIONS…]
#
#   ./run.sh                                    # examples/left-clock
#   ./run.sh examples/multi-day --log-level debug
#   ./run.sh --release ~/.config/days-of-our-lives
#   ./run.sh examples/multi-day check-config    # validate instead of running
#   ./run.sh plugins list
#
# The freshly built plugins come first on $PATH, so they win over installed ones.
# The global config (/etc/days-of-our-lives) is ignored unless $DOOL_ETC_DIR is set,
# so only CONFIG_DIR applies. The bar runs with --no-lock, i.e. in addition to one
# that is already running (e.g. the installed one).
set -euo pipefail

root="$(cd "$(dirname "$(realpath "${BASH_SOURCE[0]}")")" && pwd)"

# No working cargo (e.g. rustup without a default toolchain): use the flake's dev shell.
if ! cargo --version >/dev/null 2>&1; then
    if [[ -z "${IN_NIX_SHELL:-}" ]] && command -v nix >/dev/null; then
        exec nix develop "$root" --command "$root/run.sh" "$@"
    fi
    echo "run.sh: cargo not found (try: nix develop)" >&2
    exit 1
fi

profile=debug
cargo_flags=()
if [[ "${1:-}" == "--release" ]]; then
    profile=release
    cargo_flags=(--release)
    shift
fi

config_dir="$root/examples/left-clock"
case "${1:-}" in
    "" | -* | check-config | plugins) ;; # bar options and commands
    *)
        config_dir="$1"
        shift
        ;;
esac
if [[ ! -d "$config_dir" ]]; then
    echo "run.sh: config dir $config_dir does not exist" >&2
    exit 1
fi
config_dir="$(realpath "$config_dir")"

cargo build --manifest-path "$root/Cargo.toml" --workspace "${cargo_flags[@]}"

# dool-plugin-<name> links to the built plugins and the Python clock.
target="$root/target/$profile"
bin="$root/target/dool-bin-$profile"
mkdir -p "$bin"
for plugin in today day-display weather resources windows workspaces; do
    ln -sf "$target/dool-plugin-$plugin" "$bin/dool-plugin-$plugin"
done
ln -sf "$root/plugins/clock/clock.py" "$bin/dool-plugin-clock"
export PATH="$bin:$PATH"

if [[ -z "${DOOL_ETC_DIR:-}" ]]; then
    export DOOL_ETC_DIR="$root/target/dool-empty-etc"
    mkdir -p "$DOOL_ETC_DIR"
fi

exec "$target/days-of-our-lives" --config-dir "$config_dir" --no-lock "$@"
