#!/usr/bin/env bash
# 从调用仓库根目录运行，不下载工具或操作 Actions 缓存。
set -euo pipefail
action="$(dirname "$0")"
export MODE=restore PROFILE=debug POOL=workspace SIZE=128M TOOLCHAIN=test
export SELECTION=one SKIP='' MEASUREMENT=false RUNNER_OS=Linux RUNNER_ARCH=X64
export GITHUB_RUN_ID=18 GITHUB_RUN_ATTEMPT=1 GITHUB_JOB=cold
temp="$(mktemp -d)"
trap 'rm -f "$temp/wrapper-test" "$temp/output"; rmdir "$temp"' EXIT
export GITHUB_OUTPUT="$temp/output"

plan() {
  : > "$GITHUB_OUTPUT"
  env "$@" bash "$action/configure.sh" || return 1
  cat "$GITHUB_OUTPUT"
}
normal="$(plan)"
key="$(sed -n 's/^key=//p' <<< "$normal")"
[[ -n "$key" && "$normal" == *'fallback<<END'* ]]
for option in PROFILE=release POOL=tools SIZE=32M SELECTION=two SKIP=bridge RUNNER_ARCH=ARM64 TOOLCHAIN=other; do
  other="$(plan "$option")"
  [[ "$other" != *"$key"* ]]
done
pool_prefix="$(sed -n '/^fallback<<END$/{n;n;p;}' <<< "$normal")"
other="$(plan POOL=workspace-128M-large)"
[[ -n "$pool_prefix" && "$other" != *"$pool_prefix"* ]]
for option in MODE=other PROFILE=bad POOL= SIZE=0M SKIP=a/b MEASUREMENT=1; do
  if plan "$option" 2>/dev/null; then exit 1; fi
done
cold="$(MEASUREMENT=true plan)"
[[ "$cold" != *fallback* && "$cold" != "$normal" ]]
[[ "$cold" == "$(MEASUREMENT=true GITHUB_JOB=warm plan)" ]]
retry="$(MEASUREMENT=true GITHUB_RUN_ATTEMPT=2 plan)"
[[ "$cold" != "$retry" ]]

export MODE=save KEY="$key" HIT=false GITHUB_REF=refs/heads/main GITHUB_EVENT_NAME=schedule
[[ "$(plan)" == publish=true ]]
for option in HIT=true MODE=stats GITHUB_EVENT_NAME=pull_request GITHUB_REF=refs/heads/other; do
  output="$(plan "$option")"
  [[ -z "$output" ]]
done

rustc --edition=2024 -D warnings --test "$action/rustc-wrapper.rs" -o "$temp/wrapper-test"
"$temp/wrapper-test"
