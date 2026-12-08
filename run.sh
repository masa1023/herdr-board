#!/bin/sh
# A herdr server started over SSH (remote mode) has a minimal PATH, so git, gh and docker
# installed through mise or Homebrew are not found. Add the usual locations before starting the board.
PATH="$HOME/.local/share/mise/shims:$HOME/.local/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"
export PATH
exec "$(dirname "$0")/target/release/herdr-board" "$@"
