#!/usr/bin/env bash
#   .github/rust-install.sh [target ...]
set -euo pipefail

again() {
  local wait
  for wait in 1 2 4 8 16 32 0; do
    if "$@"; then
      return 0
    fi
    if ((wait > 0)); then
      echo "rustup could not reach Rust's servers; asking again in ${wait} s." >&2
      sleep "${wait}"
    fi
  done
  echo "::error::rustup could not reach Rust's servers seven times in a row: $*" >&2
  return 1
}

again rustup toolchain install
for target in "$@"; do
  again rustup target add "${target}"
done
