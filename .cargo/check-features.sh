#!/usr/bin/env bash
set -euo pipefail
cargo test --locked -p yuki-agent-providers --no-default-features
for feature in openai deepseek; do
  cargo test --locked -p yuki-agent-providers --no-default-features --features "$feature"
done
for feature in file-publication credentials crash-reporting sdk-discovery test-support; do
  cargo check --locked -p yuki-platform --no-default-features --features "$feature"
done
for feature in native-test-scope download llvm qt tidy-cache; do
  cargo check --locked -p yuki-xtask --no-default-features --features "$feature"
done
