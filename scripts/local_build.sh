#!/usr/bin/env bash
# Run in the caller's workspace so rustup selects that workspace's rustc.
set -euo pipefail
if [[ $# -eq 0 ]]; then
  echo 'Usage: scripts/local_build.sh <command> [arguments...]' >&2
  exit 2
fi
unset CARGO_TARGET_DIR CARGO_BUILD_TARGET_DIR CARGO_BUILD_BUILD_DIR
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-4}"

if [[ "$(uname -s)" == Darwin ]]; then
  script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
  if ! version="$(cargo -V)" || [[ "$version" != *"huacnlee/cargo "* ]]; then
    echo 'Local Mac builds need huacnlee/cargo first on PATH. Check cargo -V and https://github.com/huacnlee/cargo' >&2
    exit 1
  fi
  # Subcommands such as cargo-clippy can invoke Cargo again.
  CARGO="$(command -v cargo)"
  export CARGO
  if [[ "$PWD" -ef "$script_dir/.." || "$PWD" -ef "$script_dir/../crates/frontend" ]]; then
    # The fork's automatic budget evicts recently used Lance crates when
    # switching between workspace tests and optimized host builds.
    export CARGO_BUILD_GC_MAX_SIZE="${CARGO_BUILD_GC_MAX_SIZE:-16 GiB}"
    # Full LTO for the embedded engine can fill the Mac's disk with swap.
    export CARGO_PROFILE_RELEASE_BACKEND_LTO="${CARGO_PROFILE_RELEASE_BACKEND_LTO:-thin}"
  fi
  if [[ "$1" == cargo && -z "${DUCKDB_LIB_DIR:-}" && "$PWD" -ef "$script_dir/../deps/llm-access" ]]; then
    case "${2:-}" in
      build|check|clippy|run|test) python3 -B scripts/setup_macos_duckdb.py ;;
    esac
  fi
  # The standalone fork bypasses rustup's Cargo proxy. rust-objcopy still
  # needs the selected toolchain's libLLVM when stripping release binaries.
  rust_lib="$(rustc --print sysroot)/lib"
  if [[ -f "$rust_lib/libLLVM.dylib" ]]; then
    export DYLD_FALLBACK_LIBRARY_PATH="$rust_lib:${DYLD_FALLBACK_LIBRARY_PATH:-$HOME/lib:/usr/local/lib:/usr/lib}"
  fi
  exec python3 -B "$script_dir/guard_macos_build.py" "$@"
fi

exec "$@"
