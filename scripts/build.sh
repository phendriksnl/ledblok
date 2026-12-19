#!/usr/bin/env bash
# Cross-compile voor de CoreMP135 (armv7, statisch musl) met cargo-zigbuild.
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.local/zig/bin:$PATH"
export CARGO_ZIGBUILD_ZIG_PATH="${CARGO_ZIGBUILD_ZIG_PATH:-$HOME/.local/zig/bin/zig}"
cargo zigbuild --release --target armv7-unknown-linux-musleabihf
ls -la target/armv7-unknown-linux-musleabihf/release/ledblok
