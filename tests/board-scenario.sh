#!/bin/sh
# Runs the board against stub herdr, git, gh, lsof and docker commands and prints what it drew.
# tests/board.rs compares the output with tests/expected/board.txt, which was recorded from the Node implementation.
#   sh tests/board-scenario.sh <command that runs the board...>
# macOS only: it relies on the BSD script(1) to give the board a terminal.
set -u
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
tmp=$(cd "$tmp" && pwd -P)
mkdir -p "$tmp/bin" "$tmp/notes" "$tmp/home" "$tmp/case"
home="$tmp/home"
for d in app/web api detached 日本語リポジトリ lib old nopr; do mkdir -p "$home/code/$d"; done
mkdir "$home/notes"

{
  printf '#!/bin/sh\nexec'
  for word in "$@"; do printf " '%s'" "$word"; done
  printf ' "$@"\n'
} >"$tmp/board"
chmod +x "$tmp/board"

# ---- stubs ----
cat >"$tmp/agents.json" <<EOF
{"id":"cli:agent:list","result":{"agents":[
{"agent":"claude","agent_session":{"value":"sA"},"agent_status":"working","cwd":"$home/code/app/web","pane_id":"w1:p1","tab_id":"w1:t1","workspace_id":"w1","terminal_title_stripped":"app title"},
{"agent":"claude","agent_session":{"value":"sB"},"agent_status":"blocked","cwd":"$home/code/api","pane_id":"w1:p2","tab_id":"w1:t2","workspace_id":"w1","terminal_title_stripped":"とても長い日本語のターミナルタイトルで、幅が足りないときに切り詰められることを確かめるためのもの、さらに長くして 150 桁でも収まらないようにする文章をここに続けて書いておく"},
{"agent":"codex","agent_status":"done","cwd":"$home/code/detached","pane_id":"w2:p1","tab_id":"w2:t1","workspace_id":"w2","terminal_title_stripped":"finished work"},
{"agent":"claude","agent_session":{"value":"sC"},"agent_status":"idle","cwd":"$home/notes","pane_id":"w2:p2","tab_id":"w2:t2","workspace_id":"w2","terminal_title_stripped":"notes"},
{"agent":"claude","agent_session":{"value":"sD"},"agent_status":"working","cwd":"$home/code/日本語リポジトリ","pane_id":"w2:p3","tab_id":"w2:t3","workspace_id":"w2","terminal_title_stripped":"日本語"},
{"agent":"claude","agent_session":{"value":"sE"},"agent_status":"unknown","cwd":"$home/code/lib","pane_id":"w3:p1","tab_id":"w3:t1","workspace_id":"w3"},
{"agent":"claude","agent_session":{"value":"sF"},"agent_status":"idle","cwd":"$home/code/old","pane_id":"w3:p2","tab_id":"w3:t9","workspace_id":"w9","terminal_title_stripped":"old"},
{"agent":"claude","agent_status":"working","pane_id":"w3:p3","tab_id":"w3:t1","workspace_id":"w3","terminal_title_stripped":"no cwd"},
{"agent":"claude","agent_session":{"value":"sG"},"agent_status":"idle","cwd":"$home/code/lib","pane_id":"w3:p4","tab_id":"w3:t1","workspace_id":"w3","terminal_title_stripped":"lib"},
{"agent":"claude","agent_session":{"value":"sH"},"agent_status":"idle","cwd":"$home/code/nopr","pane_id":"w3:p5","tab_id":"w3:t2","workspace_id":"w3","terminal_title_stripped":"Mixed CASE Title"}
]}}
EOF
cat >"$tmp/tabs.json" <<'EOF'
{"id":"cli:tab:list","result":{"tabs":[
{"label":"web","tab_id":"w1:t1","workspace_id":"w1"},
{"label":"api","tab_id":"w1:t2","workspace_id":"w1"},
{"label":"a-rather-long-tab-label","tab_id":"w2:t1","workspace_id":"w2"},
{"label":"メモ","tab_id":"w2:t2","workspace_id":"w2"},
{"label":"jp","tab_id":"w2:t3","workspace_id":"w2"},
{"label":"","tab_id":"w3:t1","workspace_id":"w3"},
{"label":"nopr","tab_id":"w3:t2","workspace_id":"w3"}
]}}
EOF
cat >"$tmp/workspaces.json" <<'EOF'
{"id":"cli:workspace:list","result":{"type":"workspace_list","workspaces":[
{"label":"dev","workspace_id":"w1"},
{"label":"仕事","workspace_id":"w2"},
{"label":"libs","workspace_id":"w3"}
]}}
EOF
cat >"$tmp/panes.json" <<'EOF'
{"id":"cli:pane:list","result":{"panes":[
{"pane_id":"w1:p1","tab_id":"w1:t1","focused":false},
{"pane_id":"w2:p3","tab_id":"w2:t3","focused":true}
]}}
EOF

cat >"$tmp/bin/herdr" <<EOF
#!/bin/sh
[ -n "\${HERDR_STUB_DOWN:-}" ] && exit 1
case "\$1 \$2" in
  "agent list") cat "$tmp/agents.json" ;;
  "tab list") cat "$tmp/tabs.json" ;;
  "workspace list") cat "$tmp/workspaces.json" ;;
  "pane list") cat "$tmp/panes.json" ;;
  *)
    echo "\$*" >>"\${HERDR_STUB_LOG:-/dev/null}"
    if [ "\$1-\$2" = "\${HERDR_STUB_FAIL:-}" ]; then
      echo "some detail" >&2
      echo "error: pane not found" >&2
      exit 1
    fi
    echo '{"id":"x","result":{}}'
    ;;
esac
EOF

cat >"$tmp/bin/git" <<EOF
#!/bin/sh
# git -C <cwd> rev-parse --show-toplevel | git -C <cwd> status --porcelain=v2 --branch
cwd=\$2
case "\$cwd" in
  $home/code/app*) top=$home/code/app; branch=feat/long-branch-name-that-needs-truncating-somewhere ;;
  $home/code/api) top=\$cwd; branch=main ;;
  $home/code/detached) top=\$cwd; branch="(detached)" ;;
  $home/code/日本語リポジトリ) top=\$cwd; branch=機能/日本語のブランチ ;;
  $home/code/lib) top=\$cwd; branch=fix/ci ;;
  $home/code/old) top=\$cwd; branch=chore/old ;;
  $home/code/nopr) top=\$cwd; branch=feat/no-pr ;;
  *) echo "fatal: not a git repository" >&2; exit 128 ;;
esac
case "\$3" in
  rev-parse) echo "\$top" ;;
  status) printf '# branch.oid 0123\n# branch.head %s\n# branch.upstream origin/x\n1 .M N... 100644 100644 100644 0 0 file\n' "\$branch" ;;
esac
EOF

cat >"$tmp/bin/gh" <<EOF
#!/bin/sh
# gh pr view <branch> --json ... (run in the repository)
case "\$(pwd -P)" in
  $home/code/app) echo '{"number":12,"state":"OPEN","isDraft":false,"reviewDecision":"APPROVED","statusCheckRollup":[{"conclusion":"SUCCESS","status":"COMPLETED"},{"state":"SUCCESS"}]}' ;;
  $home/code/日本語リポジトリ) echo '{"number":3,"state":"OPEN","isDraft":true,"reviewDecision":"","statusCheckRollup":[{"conclusion":"","status":"IN_PROGRESS"},{"conclusion":"SUCCESS","status":"COMPLETED"}]}' ;;
  $home/code/lib) echo '{"number":1045,"state":"OPEN","isDraft":false,"reviewDecision":"CHANGES_REQUESTED","statusCheckRollup":[{"conclusion":"SUCCESS","status":"COMPLETED"},{"state":"FAILURE"},{"conclusion":null,"status":"QUEUED"}]}' ;;
  $home/code/old) echo '{"number":7,"state":"MERGED","isDraft":false,"reviewDecision":null,"statusCheckRollup":[]}' ;;
  *) echo "no pull requests found" >&2; exit 1 ;;
esac
EOF

cat >"$tmp/bin/lsof" <<EOF
#!/bin/sh
case "\$*" in
  *-iTCP*) printf '%s\n' p100 cnode f20 'n*:3000' f21 'n127.0.0.1:5173' p200 c2.1.34 f9 'n*:9999' p300 cruby f7 'n[::1]:4000' p400 cnode f8 'n*:3000' f9 'n*:24678' p500 cpostgres f5 'n*:5433' ;;
  *) printf '%s\n' p100 fcwd "n$home/code/app/web" p300 fcwd "n$home/code/api" p400 fcwd "n$home/code/app" p500 fcwd "n$home/elsewhere" p200 fcwd "n$home/code/lib" ;;
esac
EOF

cat >"$tmp/bin/docker" <<EOF
#!/bin/sh
printf '%s\t%s\n' "$home/code/api" "0.0.0.0:5432->5432/tcp, :::5432->5432/tcp, 0.0.0.0:6379->6379/tcp" "" "0.0.0.0:1111->1111/tcp" "$home/code/lib" ""
EOF
chmod +x "$tmp"/bin/*

# ---- notes ----
cat >"$tmp/notes/sA.md" <<'EOF'
# active: Rust で書き直す
- 互換を保つ
## Tasks
- [x] read the code
- [ ] write the code
- [ ] とても長いタスクの説明で、画面の幅を超えるときにどう切り詰められるかを確かめるためのもの。さらに続けて書いておくことで 160 桁の画面でも収まらないようにしておく必要があるので、もう少しだけ文章を足しておく
## Waiting
- [ ] deploy
  - waiting for: the PR to merge
- [x] finished wait
## Questions
- [ ] which one?
  - assuming: the first
  - blocks: the release
- [x] answered question
  - answer: yes

# on hold: second goal
- reason: later
## Tasks
- [ ] write the code
EOF
cat >"$tmp/notes/sC.md" <<'EOF'
# on hold: メモの整理
- reason: 後で
EOF
cat >"$tmp/notes/sD.md" <<'EOF'
# active: 日本語のゴール
## Tasks
- [x] 調べる
- [x] 書く
## Waiting
- [ ] リリース
  - waiting for: レビュー
## Questions
- [x] これでよい？
  - answer: はい
EOF
cat >"$tmp/notes/sD.done.md" <<'EOF'
# done: 一つ目
- 2026-01-01 result: merged

# dropped: 二つ目
- 2026-01-02 reason: not needed

# done: no notes

# done: g4
- 2026-01-04 result: r4

# done: g5
- 2026-01-05 result: r5

# done: g6
- first note
- 2026-01-06 result: r6

EOF
cat >"$tmp/notes/sG.md" <<'EOF'
# active: first of two
# active: second of two
## Questions
- [ ] an open question on an idle session
EOF
# prune: old notes of sessions that are gone are deleted; live sessions and recent files are kept
echo "# active: dead" >"$tmp/notes/dead.md"
echo "# done: dead" >"$tmp/notes/dead2.done.md"
echo "# active: recent" >"$tmp/notes/recent-dead.md"
echo "old log" >"$tmp/notes/board.log"
echo "not notes" >"$tmp/notes/other.txt"
touch -t 202001010000 "$tmp/notes/dead.md" "$tmp/notes/dead2.done.md" "$tmp/notes/sC.md" "$tmp/notes/board.log" "$tmp/notes/other.txt"

PATH="$tmp/bin:/usr/bin:/bin"
HOME="$home"
export PATH HOME
unset HERDR_BIN_PATH BOARD_ORIGIN_PANE BOARD_ORIGIN_TAB CLAUDE_CODE_SESSION_ID HERDR_PANE_ID

esc=$(printf '\033')
ctrl_h=$(printf '\b')
# script(1) echoes the end of its empty input as ^D followed by two backspaces.
clean() { tr -d '\r' | sed -e "s|\^D$ctrl_h$ctrl_h||g" -e "s|$tmp|<TMP>|g" -e "s|$esc|^[|g"; }

echo "## --once, not a terminal"
HERDR_BOARD_DIR="$tmp/notes" "$tmp/board" --once </dev/null 2>&1 | clean
echo "exit $?"
echo "## notes directory after the first run"
ls "$tmp/notes"

for cols in 160 120 100 50; do
  echo "## --once, terminal with $cols columns"
  HERDR_BOARD_DIR="$tmp/notes" script -q /dev/null sh -c "stty cols $cols rows 40; exec '$tmp/board' --once" </dev/null 2>&1 | clean
done

echo "## --once, herdr is down"
HERDR_STUB_DOWN=1 HERDR_BOARD_DIR="$tmp/notes" "$tmp/board" --once </dev/null 2>&1 | clean

echo "## --once, no notes directory"
HERDR_BOARD_DIR="$tmp/none" "$tmp/board" --once </dev/null 2>&1 | clean

# ---- interactive ----
# Each case gets its own copy of the notes, runs in the background and reports the last frame drawn before the board exits.
# Set `with` to "NAME=value ..." in front of a case to give it extra environment variables.
# The first key is sent after the board's second refresh, so that pull requests (fetched in the background) are on screen.
# WAIT in place of a key waits for the next refresh.
START=${BOARD_TEST_START:-3}
STEP=${BOARD_TEST_STEP:-0.35}
cases=""
tui() {
  name=$1 cols=$2 rows=$3
  shift 3
  dir="$tmp/case/$name"
  mkdir -p "$dir"
  cp -Rp "$tmp/notes" "$dir/notes"
  cases="$cases $name"
  (
    HERDR_BOARD_DIR="$dir/notes"
    HERDR_STUB_LOG="$dir/herdr.log"
    export HERDR_BOARD_DIR HERDR_STUB_LOG
    for pair in ${with:-}; do export "$pair"; done
    (
      sleep "$START"
      for key in "$@"; do
        if [ "$key" = WAIT ]; then
          sleep 2.5
        else
          printf "$key"
          sleep "$STEP"
        fi
      done
      # A board that is still running (a bug) must not hang the test.
      sleep 2
      printf '\003'
    ) | script -q /dev/null sh -c "stty cols $cols rows $rows; exec '$tmp/board'" >"$dir/screen" 2>&1
    echo "exit $?" >"$dir/exit"
  ) &
  with=
}
report() {
  for name in $cases; do
    dir="$tmp/case/$name"
    echo "## interactive: $name"
    # The last frame: everything after the last cursor-home, up to the sequence that leaves the alternate screen.
    perl -0777 -ne 'my @f = split /\e\[H/; my $l = $f[-1]; $l =~ s/\e\[\?25h.*//s; print $l, "\n"' "$dir/screen" | clean
    cat "$dir/exit"
    if [ -e "$dir/herdr.log" ]; then
      echo "herdr calls:"
      sed 's/^/  /' "$dir/herdr.log"
    fi
    if [ -e "$dir/notes/board.log" ] && ! cmp -s "$dir/notes/board.log" "$tmp/notes/board.log"; then
      echo "board.log:"
      sed -e 's/^[0-9T:.-]*Z /  <TIME> /' "$dir/notes/board.log"
    fi
    for f in "$dir"/notes/*.md; do
      cmp -s "$f" "$tmp/notes/$(basename "$f")" && continue
      echo "changed $(basename "$f"):"
      sed 's/^/  | /' "$f"
    done
  done
}

up='\033[A' down='\033[B' enter='\r' escape='\033' bs='\177'

tui plain 130 45 q
with="BOARD_ORIGIN_PANE=w2:p3" tui origin-pane 130 45 q
with="BOARD_ORIGIN_PANE=w1:p9 BOARD_ORIGIN_TAB=w1:t2" tui origin-tab 130 45 q
with="BOARD_ORIGIN_PANE=w9:p9 BOARD_ORIGIN_TAB=w9:t9" tui origin-unknown 130 45 "$escape"
tui move-and-expand 130 45 k j j "$down" "$up" ' ' q
tui expand-then-collapse 130 45 ' ' j j ' ' ' ' q
tui move-past-the-end 130 45 j j j j j j j j j j j j j j j j q
tui hide-idle 130 45 i j j j j j j j j q
tui hide-idle-twice 130 45 i i q
tui wide 170 45 ' ' q
tui narrow 70 45 ' ' q
tui scroll 130 12 ' ' j j j j j j j j q
tui scroll-far 130 8 ' ' j j j j j j j j j j j j q
tui toggle-question 130 45 ' ' j x q
tui toggle-task 130 45 ' ' j j x j x q
tui toggle-waiting 130 45 ' ' j j j j j x q
tui toggle-duplicate-text 130 45 ' ' j j j x q
tui toggle-on-session 130 45 x q
with="BOARD_ORIGIN_PANE=w2:p3" tui finished-goals 130 45 d q
tui finished-goals-none 130 45 ' ' d q
tui finished-goals-off 130 45 ' ' d d q
tui refresh 130 45 j r WAIT q
tui search 130 45 / a p i '\003'
tui search-words 130 45 / 'lib  FIX' '\003'
tui search-title-case 130 45 / 'mixed case' '\003'
tui search-notes 130 45 / 'リリース' '\003'
tui search-none 130 45 / z z z '\003'
tui search-backspace 130 45 / a p i x "$bs" "$bs" "$bs" '\003'
tui search-backspace-wide 130 45 / '日本語' "$bs" '\003'
tui search-clear-line 130 45 / l i b '\025' o l d '\003'
tui search-escape 130 45 / a p i "$escape" j q
tui search-move 130 45 / w o r k "$down" "$down" "$up" ' ' '\003'
tui search-shows-idle 130 45 i / n o t e s '\003'
tui search-enter 130 45 / o l d "$enter"
tui enter-session 130 45 j j "$enter"
tui enter-question 130 45 ' ' j "$enter"
tui enter-task 130 45 ' ' j j j "$enter"
tui enter-waiting 130 45 ' ' j j j j j "$enter"
with="BOARD_ORIGIN_PANE=w1:p2" tui enter-blocked-session 130 45 "$enter"
with="HERDR_STUB_FAIL=agent-focus" tui focus-fails 130 45 j "$enter" q
with="HERDR_STUB_FAIL=agent-focus" tui focus-fails-then-move 130 45 j "$enter" j q
with="HERDR_STUB_FAIL=pane-send-text" tui typing-fails 130 45 ' ' j "$enter" q
with="HERDR_STUB_DOWN=1" tui herdr-down 130 45 j q
tui ctrl-c 130 45 j '\003'
wait
report
