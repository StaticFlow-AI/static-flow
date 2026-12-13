#!/usr/bin/env bash
# Select the same packages for Cargo feature resolution, then restrict the output.
set -euo pipefail
ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

usage() {
  cat <<'HELP'
Usage: scripts/build_host.sh {libs|cli|backend|both} [--release] [--json]
  libs       Warm the host libraries without linking a binary
  cli        Build sf-cli
  backend    Build static-flow-backend
  both       Build both binaries (serial release links on macOS)
  --release  Use the shared release-backend profile instead of debug
  --json     Emit Cargo JSON messages on stdout
HELP
}

mode="${1:-}"
case "$mode" in
  libs)    targets=(--lib) ;;
  cli)     targets=(--bin sf-cli) ;;
  backend) targets=(--bin static-flow-backend) ;;
  both)    targets=(--bin sf-cli --bin static-flow-backend) ;;
  -h|--help) usage; exit 0 ;;
  *) usage >&2; exit 2 ;;
esac
shift

args=(build --locked --jobs "${CARGO_BUILD_JOBS:-4}"
      -p static-flow-lance -p sf-cli -p static-flow-backend)
release=false
for flag in "$@"; do
  case "$flag" in
    --release) release=true; args+=(--profile release-backend) ;;
    --json) args+=(--message-format=json-render-diagnostics) ;;
    *) usage >&2; exit 2 ;;
  esac
done
if [[ "${BACKEND_DEFAULT_FEATURES:-1}" == 0 ]]; then
  args+=(--no-default-features)
fi
if [[ -n "${BACKEND_FEATURES:-}" ]]; then
  args+=(--features "$BACKEND_FEATURES")
fi

# Keep dependency compilation parallel, but never run both large Mac links
# together. The identical package selection lets the second build reuse them.
if [[ "$mode" == both && "$release" == true && "$(uname -s)" == Darwin ]]; then
  "$ROOT_DIR/scripts/local_build.sh" cargo "${args[@]}" --bin sf-cli
  targets=(--bin static-flow-backend)
fi
exec "$ROOT_DIR/scripts/local_build.sh" cargo "${args[@]}" "${targets[@]}"
