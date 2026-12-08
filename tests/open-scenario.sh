#!/bin/sh
# Runs `herdr-board open` against a stub herdr and prints the herdr commands it ran.
# tests/scenarios.rs compares the output with tests/expected/open.txt.
#   sh tests/open-scenario.sh <command that runs herdr-board...>
set -u
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
mkdir "$tmp/bin"
cat >"$tmp/bin/herdr" <<'STUB'
#!/bin/sh
echo "  herdr $*" >>"$OPEN_LOG"
case "$1 $2" in
  "pane list")
    if [ -n "${NO_FOCUS:-}" ]; then
      echo '{"result":{"panes":[{"pane_id":"w1:p1","tab_id":"w1:t1","focused":false}]}}'
    else
      echo '{"result":{"panes":[{"pane_id":"w1:p1","tab_id":"w1:t1","focused":false},{"pane_id":"w2:p3","tab_id":"w2:t3","focused":true}]}}'
    fi
    ;;
  *)
    if [ -n "${FAIL:-}" ]; then
      echo "the popup is already open" >&2
      exit 1
    fi
    echo '{"result":{}}'
    ;;
esac
STUB
chmod +x "$tmp/bin/herdr"
PATH="$tmp/bin:/usr/bin:/bin"
OPEN_LOG="$tmp/log"
export PATH OPEN_LOG
unset HERDR_BIN_PATH

t() {
  echo "## $1"
  : >"$OPEN_LOG"
  shift
  "$@" open 2>&1 | sed 's/^/  out| /'
  cat "$OPEN_LOG"
}
t "a pane is focused" "$@"
(export NO_FOCUS=1 && t "no pane is focused" "$@")
(export FAIL=1 && t "herdr fails" "$@")
