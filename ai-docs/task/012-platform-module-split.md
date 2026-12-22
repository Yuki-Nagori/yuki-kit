# 012 · `yuki-platform` 平台模块拆分（`crash` 与 `sdk`）

- 状态：done
- 依赖：[011](011-build-tools-and-clang-cl.md)
- 创建 / 更新：2026-12-22 / 2026-12-22

## 目标与范围

将 `yuki-platform` 中平台实现最集中的两个模块按 `{windows, unix}` 拆分，不改变任何公共 API、行为契约或 `unsafe` 边界（所有 `unsafe` 块与 `// SAFETY:` 注释原样迁移）：

- `crates/yuki-platform/src/crash.rs` → `crash.rs`（公共契约、日志快照发布、共享 `format_u64` 与测试入口）+ `crash/unix.rs`（POSIX 信号处理与 best-effort 回溯）+ `crash/windows.rs`（Windows SEH 异常过滤器）。
- `crates/yuki-platform/src/sdk.rs` → `sdk.rs`（公共契约与分发）+ `sdk/windows.rs`（MSVC `cl.exe` 与环境探测）+ `sdk/unix.rs`（macOS `xcrun` SDK 与工具探测）。

其余体量较小、Unix 共用度高的模块（`filesystem.rs`、`credentials.rs`、`file_publication.rs`、`process.rs`）保持现状，避免无收益碎片化。

## 实施与验收

- [x] `crash.rs` 拆分后保留 `#[allow(unsafe_code)]` 的窄作用域及全部 `// SAFETY:` 注释，公共签名、内存序、async-signal-safe 约束与错误语义不变，并收拢重复的 `format_u64` 与 `install_crash_handler` 快照构造。
- [x] `sdk.rs` 拆分后保留 `MsvcTool`、`msvc_tool`、`msvc_environment`、`macos_sdk_path`、`macos_tool_path` 既有契约与测试。
- [x] 运行 `cargo fmt --all`、`cargo verify-changed`、`bash .cargo/check-features.sh yuki-platform`、`git diff HEAD --check` 及独立只读评审。

## 验证与评审

| 日期 | 环境与命令 | 结果 |
| --- | --- | --- |
| 2026-12-22 | macOS，`cargo fmt --all && cargo verify-changed && bash .cargo/check-features.sh yuki-platform && git diff HEAD --check` | 通过（`yuki-platform` 70/70 单元、`crash_handler` 1/1、doctest 1/1；`yuki-xtask --all-features` 132/132；`xtask` `native` 2/2；零空白问题） |

### 评审记录

按[独立评审流程](../standards/validation-and-review.md#独立评审流程)执行独立只读评审（`research` 子代理，未参与实现，宿主模型与推理强度未知）：

- **结论**：未发现功能、内存安全、async-signal-safety、跨平台编译或空白问题；逐处核对 `unsafe` 块、`// SAFETY:`、`AtomicPtr` 内存序（`Release`/`Acquire`）、`#[repr(C)]` 布局、Windows SEH 过滤器签名与返回值、`format_u64` 无分配边界及 `sdk` 兼容契约均与拆分前等价。
- **备注（Info）**：`install_crash_handler` 合并后的 doc 省略了原 Windows doc 中的 SEH/WER 说明句（模块顶层注释 `crash.rs:2-3` 与 `crash/windows.rs` 已覆盖），不构成缺陷，保持现状。

### 未覆盖限制

- 未在 Windows 目标机上执行编译或运行 `crash` / `sdk` 的 Windows 路径测试。
- 未运行需要本地 LLVM / Qt 的实测。
