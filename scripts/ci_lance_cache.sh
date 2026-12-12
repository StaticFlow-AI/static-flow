#!/bin/sh
# Checkout timestamps change for path dependencies on every hosted runner.
# Leave registry crates to rust-cache and all unrelated rustc calls untouched.
set -eu

case "${CARGO_MANIFEST_DIR:-}" in
  "$GITHUB_WORKSPACE"/deps/lance/*|"$GITHUB_WORKSPACE"/deps/lancedb/*|"$GITHUB_WORKSPACE"/crates/lance-storage)
    exec "$SCCACHE_PATH" "$@"
    ;;
  *)
    exec "$@"
    ;;
esac
