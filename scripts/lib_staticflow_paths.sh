# shellcheck shell=bash
# Shared database defaults. Cargo manages build paths independently.
if [[ "$(uname -s)" == Darwin ]]; then
  DB_ROOT="${DB_ROOT:-$HOME/static-flow-data}"
else
  DB_ROOT="${DB_ROOT:-/mnt/wsl/data4tb/static-flow-data}"
fi

staticflow_port_in_use() {
  if [[ "$(uname -s)" == Darwin ]]; then
    /usr/sbin/lsof -nP -t -a -iTCP:"$1" -sTCP:LISTEN >/dev/null
  else
    ss -H -ltn "sport = :$1" | grep -q .
  fi
}
