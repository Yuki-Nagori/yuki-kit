#!/usr/bin/env bash
set -euo pipefail
cargo build --release --locked -p yuki-agent-core -p yuki-agent-providers
out=${CARGO_TARGET_DIR:-target}/release
paths=()
for dir in "$out"/deps "$out"/build/*/*/out; do
  if [[ -d "$dir" ]]; then paths+=(-L "dependency=$dir"); fi
done
rustc --edition 2024 -O tools/perf/protocol.rs "${paths[@]}" \
  --extern "yuki_agent_core=$out/libyuki_agent_core.rlib" \
  --extern "yuki_agent_providers=$out/libyuki_agent_providers.rlib" -o "$out/protocol"
"$out/protocol" "$@"
