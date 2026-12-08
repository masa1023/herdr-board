#!/bin/sh
# Runs a fixed series of herdr-board commands and prints a transcript (stdout, stderr, exit code, files).
# tests/cli.rs compares the transcript with tests/expected/cli.txt, which was recorded from the Node implementation.
#   sh tests/cli-scenario.sh <command that runs herdr-board...>
set -u
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
tmp=$(cd "$tmp" && pwd -P)
mkdir "$tmp/bin" "$tmp/notes"

{
  printf '#!/bin/sh\nexec'
  for word in "$@"; do printf " '%s'" "$word"; done
  printf ' "$@"\n'
} >"$tmp/board"
chmod +x "$tmp/board"

cat >"$tmp/bin/herdr" <<'EOF'
#!/bin/sh
case "$1 $2 $3" in
  "pane get w1:p1") echo '{"id":"cli:pane:get","result":{"pane":{"pane_id":"w1:p1","agent_session":{"value":"from-pane"}}}}' ;;
  "pane get w1:p2") echo '{"id":"cli:pane:get","result":{"pane":{"pane_id":"w1:p2"}}}' ;;
  *) echo "no such pane" >&2; exit 1 ;;
esac
EOF
chmod +x "$tmp/bin/herdr"

PATH="$tmp/bin:/usr/bin:/bin"
HERDR_BOARD_DIR="$tmp/notes"
export PATH HERDR_BOARD_DIR
unset CLAUDE_CODE_SESSION_ID HERDR_PANE_ID HERDR_BIN_PATH

today=$(date -u +%F)
clean() { sed -e "s|$tmp|<TMP>|g" -e "s|$today|<DATE>|g"; }

t() {
  printf '$ herdr-board'
  for word in "$@"; do printf ' [%s]' "$word"; done
  printf '\n'
  "$tmp/board" "$@" >"$tmp/out" 2>"$tmp/err"
  code=$?
  sed 's/^/  out| /' "$tmp/out" | clean
  sed 's/^/  err| /' "$tmp/err" | clean
  echo "  exit $code"
}

files() {
  for f in "$tmp"/notes/*; do
    [ -e "$f" ] || continue
    echo "--- $(basename "$f")"
    sed 's/^/  | /' "$f" | clean
  done
}

echo "## session"
t show
t
t --session
CLAUDE_CODE_SESSION_ID=env-id t path
CLAUDE_CODE_SESSION_ID=env-id t path --session flag-id
CLAUDE_CODE_SESSION_ID=env-id t --session flag-id path
CLAUDE_CODE_SESSION_ID= t path
HERDR_PANE_ID=w1:p1 t path
HERDR_PANE_ID=w1:p2 t path
HERDR_PANE_ID=w1:p9 t path
HERDR_PANE_ID=w1:p1 HERDR_BIN_PATH="$tmp/missing" t path
HERDR_PANE_ID=w1:p1 CLAUDE_CODE_SESSION_ID=env-id t path

CLAUDE_CODE_SESSION_ID=s1
export CLAUDE_CODE_SESSION_ID

echo "## usage"
t
t ""
t help
t bogus arg
t show
t raw

echo "## goals"
t goal
t goal bogus
t goal add
t goal add "Rust で書き直す"
t goal add "second goal" extra
t goal add ""
t goal hold 2
t goal hold 9 "reason"
t goal hold 2 "waiting for review"
t goal hold 2 "again"
t goal resume
t goal resume 2
t goal resume abc

echo "## tasks"
t task
t task bogus 1
t task add
t task add 1
t task add 9 "x"
t task add 1 "read the code"
t task add 1 "write the code"
t task add 2 "日本語のタスク　全角"
t task done 1
t task done 1 5
t task done 1 2
t task done " 1 " 1.0
t task done 1 0
t task done 1 -1
t task done 1 1.5
t task done 0 1
t task done abc 1

echo "## waiting"
t wait
t wait 1
t wait 1 "deploy"
t wait 9 "deploy" "merge"
t wait 1 "deploy" "the PR to merge"
t block 1 "old name" "something"
t wait 2 "third" "another task"
t unwait
t unwait 1
t unwait 1 7
t unwait 1 1
t unblock 1 1

echo "## questions"
t ask
t ask 1
t ask 9
t ask 9 "q"
t ask 1 "which one?"
t ask 1 "with assume" --assume "the first"
t ask 1 --blocks "the release" "with blocks"
t --assume "a" ask --blocks "b" 2 "both"
t ask 2 "dangling" --assume
t answer
t answer 1
t answer 1 1
t answer 1 9 "x"
t answer 1 1 "the second"
t answer 2 1 "ok" --session s1
t show
t raw
t path
files

echo "## finishing"
t goal done
t goal done 1
t goal done 9 "x"
t goal drop 3
t goal done 1 "merged"
t goal drop 2 "not needed"
t goal drop 1 "rest"
t goal done 1 "nothing left"
t show
files

echo "## other session"
t --session s2 goal add "separate"
t --session s2 task add 1 "one"
t show
files

echo "## hand-written file"
printf '%s\n' \
  'stray line before any goal' \
  '- stray item' \
  '# no state given  ' \
  '- a goal note' \
  'free text is ignored' \
  '  - indented without an item' \
  '## Tasks' \
  '- [ ] open task' \
  '  - note of the task' \
  '	- tab indented note' \
  '- [X] capital x' \
  '- no checkbox' \
  '- [x]' \
  '- [x] ' \
  '## Blocked' \
  '- [ ] old section name' \
  '  - waiting for: something' \
  '## Next' \
  '- [ ] dropped item' \
  '  - dropped note' \
  '## Questions' \
  '- [x] answered' \
  '  - answer: yes' \
  '- [ ] open question' \
  '##' \
  '## ' \
  '# on hold: held goal' \
  '- reason: later' \
  '# done: stray finished goal' \
  '# dropped: x' \
  '# active: ' \
  '# unknown: looks like a state' \
  '#no space' \
  '# ' \
  '## Tasks  ' \
  '- [ ] trailing spaces in the title  ' \
  >"$tmp/notes/hand.md"
printf '# active: crlf goal\r\n- note\r\n## Tasks\r\n- [ ] task\r\n  - sub\r\n' >"$tmp/notes/crlf.md"
: >"$tmp/notes/empty.md"
t --session hand show
t --session hand raw
t --session crlf show
t --session crlf task add 1 "added"
t --session empty show
t --session empty raw
t --session hand task done 1 1
files
