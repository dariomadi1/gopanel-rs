#!/bin/zsh
# Builds and tests RemotePanel, then rebuilds dist/RemotePanel.app.
cd "$(dirname "$0")" || exit 1
[ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"
export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"
LOG="build-remotepanel.log"
{
  echo "=== $(date) ==="
  echo "cargo: $(command -v cargo || echo NOT FOUND)"
  cargo --version || exit 10
  echo "=== cargo test ==="
  cargo test --workspace 2>&1 || { echo "TESTS FAILED"; exit 11; }
  echo "=== bundle ==="
  ./scripts/bundle-macos.sh 2>&1 || { echo "BUNDLE FAILED"; exit 12; }
  echo "=== cli ==="
  cargo build --release --bin remotepanel 2>&1 || { echo "CLI BUILD FAILED"; exit 13; }
  ls -la dist/RemotePanel.app/Contents/MacOS target/release/remotepanel
  echo "BUILD SUCCEEDED"
} 2>&1 | tee "$LOG"
echo "exit: ${pipestatus[1]}" | tee -a "$LOG"
