#!/usr/bin/env bash
# 在调用仓库内生成快照键。测量作业只共用同一轮的精确键。
set -euo pipefail
case "$MODE" in
  stats) exit 0 ;;
  save)
    [[ "$KEY" =~ ^kit-sccache-v1-[a-zA-Z0-9._-]+$ && "$HIT" =~ ^(true|false)?$ ]] || exit 1
    if [[ "$HIT" != true && "$GITHUB_REF" == refs/heads/main ]]; then
      case "$GITHUB_EVENT_NAME" in
        push|schedule|workflow_dispatch) echo "publish=true" >> "$GITHUB_OUTPUT" ;;
      esac
    fi
    exit 0 ;;
  restore) ;;
  *) echo "Invalid sccache mode" >&2; exit 1 ;;
esac
[[ "$PROFILE" =~ ^(debug|release)$ && -n "$TOOLCHAIN" ]] || exit 1
[[ "$POOL" =~ ^[a-zA-Z0-9_-]{1,48}$ && "$SIZE" =~ ^[1-9][0-9]{0,5}M$ ]] || exit 1
[[ "$MEASUREMENT" =~ ^(true|false)$ && "$SKIP" =~ ^([a-zA-Z_][a-zA-Z0-9_]*)?$ ]] || exit 1

version=v0.23.0
tree="$(git rev-parse 'HEAD^{tree}')"
prefix="kit-sccache-v1-$RUNNER_OS-$RUNNER_ARCH-$version-$TOOLCHAIN-$PROFILE-$POOL.$SIZE-"
if [[ "$MEASUREMENT" == true ]]; then
  prefix="kit-sccache-v1-measure-$GITHUB_RUN_ID-$GITHUB_RUN_ATTEMPT-$prefix"
  job=paired
else
  job="$GITHUB_JOB"
fi
scope="$(printf '%s\0' "$job" "$SELECTION" "$SKIP" | git hash-object --stdin)"
{
  echo "version=$version"
  echo "key=$prefix$scope-$tree"
  if [[ "$MEASUREMENT" == false ]]; then
    echo "fallback<<END"
    echo "$prefix$scope-"
    echo "$prefix"
    echo "END"
  fi
} >> "$GITHUB_OUTPUT"
