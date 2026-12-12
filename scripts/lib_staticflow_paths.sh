# Shared by local backend launchers and CLI tests. Explicit overrides win.
# Keep build output independent of a staging DB_ROOT during a data migration.
if [[ "$(uname -s)" == Darwin ]]; then
  DB_ROOT="${DB_ROOT:-$HOME/static-flow-data}"
  export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$HOME/static-flow-data/cargo-target/static_flow}"
else
  DB_ROOT="${DB_ROOT:-/mnt/wsl/data4tb/static-flow-data}"
  if [[ -d /mnt/wsl/data4tb ]]; then
    export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-/mnt/wsl/data4tb/static-flow-data/cargo-target/static_flow}"
  else
    export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT_DIR/target}"
  fi
fi

staticflow_port_in_use() {
  if [[ "$(uname -s)" == Darwin ]]; then
    /usr/sbin/lsof -nP -t -a -iTCP:"$1" -sTCP:LISTEN >/dev/null
  else
    ss -H -ltn "sport = :$1" | grep -q .
  fi
}
