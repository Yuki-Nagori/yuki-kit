#!/usr/bin/env bash
set -euo pipefail
check() {
  local package=$1
  shift
  for feature in "$@"; do
    cargo check --locked -p "$package" --no-default-features --features "$feature"
  done
}
case "${1:-all}" in
  all|yuki-agent-providers|yuki-platform|yuki-xtask) ;;
  *) echo "unknown feature group: $1" >&2; exit 2 ;;
esac
if [[ ${1:-all} == all || ${1:-} == yuki-agent-providers ]]; then
  cargo test --locked -p yuki-agent-providers --no-default-features
  for feature in openai deepseek; do
    cargo test --locked -p yuki-agent-providers --no-default-features --features "$feature"
  done
fi
if [[ ${1:-all} == all || ${1:-} == yuki-platform ]]; then
  cargo test --locked -p yuki-platform --features file-publication,crash-reporting,sdk-discovery
  check yuki-platform process-lifecycle file-publication credentials crash-reporting sdk-discovery test-support
fi
if [[ ${1:-all} == all || ${1:-} == yuki-xtask ]]; then
  cargo test --locked -p yuki-xtask --features tidy-cache,native-test-scope
  check yuki-xtask native-test-scope compiler-cache cpp-tools qt-tools download llvm native qt tidy-cache
fi
