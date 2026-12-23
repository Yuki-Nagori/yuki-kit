# 014 · Windows `publish_without_replace` 长路径扩展前缀修复

- 状态：in_progress
- 依赖：[002](002-platform-contracts.md)
- 创建 / 更新：2026-12-23 / 2026-12-23

## 目标与范围

对应 [Yuki-Nagori/yuki-kit#17](https://github.com/Yuki-Nagori/yuki-kit/issues/17)。

- 修复 `yuki_platform::file_publication::publish_without_replace` 在 Windows 上直接将原始 UTF-16 路径传入 `MoveFileExW`、缺少 `\\?\` / `\\?\UNC\` 扩展长度前缀导致路径超过 260 字符时返回 `ERROR_PATH_NOT_FOUND`（`os error 3`）的问题。
- 顺带排查全仓库是否存在类似绕过 Rust 标准库长路径处理直接调用 Win32 路径 API 的缺漏。
- 涉及文件：[`crates/yuki-platform/src/file_publication.rs`](../../crates/yuki-platform/src/file_publication.rs)。

### 全仓库排查结果

检索全部 5 个 crate（`xtask`、`yuki-agent-core`、`yuki-agent-providers`、`yuki-platform`、`yuki-xtask`）的 `windows_sys`、`encode_wide`、`extern "system"` / `extern "C"` 及常见 Win32 文件 API：

- 仅 `crates/yuki-platform/src/file_publication.rs` 直接调用 Win32 路径 API（`MoveFileExW`）。
- `crates/yuki-platform/src/crash/windows.rs` 仅使用 `GetStdHandle`、`SetUnhandledExceptionFilter`、`WriteFile` 操作已打开句柄，不涉及路径。
- `crates/yuki-platform/src/sdk/windows.rs` 通过 `cc::windows_registry::find_tool` 探测工具链，无原始 Win32 路径调用。
- `crates/yuki-xtask/src/directory.rs` 通过 `fs::canonicalize` 获取父目录后再调用 `fs::rename`，不存在同类缺漏。
- `crates/yuki-xtask/tests/download.rs` 显式保留 `std::path::absolute`，避免给 `curl` 传入 `\\?\` 前缀，属有意设计。

## 实施与验收

- [x] 在 `#[cfg(windows)] mod platform` 中先检查原始 UTF-16 是否含嵌入 NUL（保持 `InvalidInput`）。
- [x] 对已带 `\\?\` 或 `\\.\` 前缀的路径原样保留（仅补 NUL）；其他路径先经 `std::path::absolute` 解析相对路径、`/`、`.` 与 `..`，再将盘符路径转为 `\\?\...`、将 UNC 路径 `\\server\share\...` 转为 `\\?\UNC\server\share\...`。
- [x] 补充 Windows 单元测试 `normalizes_windows_paths_to_verbatim_utf16` 与回归测试 `publishes_without_replace_beyond_max_path`（覆盖 `publish_without_replace`、`AlreadyExists` 和 `StagedFile::commit(PublishMode::NoReplace)`）。
- [x] 同步 `publish_without_replace` 文档注释说明 Windows 扩展长度路径行为。
- [ ] 在 Windows CI 验证新增的 `#[cfg(windows)]` 用例通过。

## 验证与评审

| 日期 | 环境与命令 | 结果 |
| --- | --- | --- |
| 2026-12-23 | macOS 宿主：`cargo fmt --check && cargo test-plan && cargo test --locked -p yuki-platform --all-features` | 通过（72 passed, 0 failed, 3 ignored；integration 1 passed；doctest 1 passed） |
| 2026-12-23 | 交叉检查：`cargo clippy --locked -p yuki-platform --all-features --tests --target x86_64-pc-windows-msvc -- -D warnings` | 通过（0 warnings） |

当前在 macOS 宿主工作，无法执行 `#[cfg(windows)]` 运行时测试；Windows 长路径回归需由 Windows CI 或 Windows 宿主验证。
