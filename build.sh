#!/bin/sh
# Builds the herdr-board binary. herdr runs this on `herdr plugin install` and `herdr plugin update`.
PATH="$HOME/.cargo/bin:$HOME/.local/share/mise/shims:$HOME/.local/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"
export PATH
if ! command -v cargo >/dev/null 2>&1; then
  echo "herdr-board: cargo was not found. Install Rust (https://rustup.rs) and install the plugin again." >&2
  exit 1
fi
cd "$(dirname "$0")" && exec cargo build --release --locked
