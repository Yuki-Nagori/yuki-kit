# 002 · 平台契约矩阵与文件发布回归

- 状态：done
- 依赖：[001](001-kit-quality.md) · [议题 #3](https://github.com/Yuki-Nagori/yuki-kit/issues/3)
- 创建 / 更新：2026-12-18 / 2026-12-18

## 目标与范围

在[平台架构](../architecture/yuki-platform.md)梳理跨平台差异和验证缺口，在 yuki-platform 的 file_publication.rs 补充原生路径与替换回归。仅验证个人库，保持生产 API、依赖及下游代码不变。

## 实施与验收

- [x] 核对发布、取消、超时、退出码、路径、崩溃和 SDK 的测试与平台限制。
- [x] 验证替换保留旧硬链接、非 UTF-8 路径不会误写同形目标，确认失败清理。

## 验证与评审

仓库根目录，macOS arm64，Rust 1.100.1。以下命令均退出 0。

- `cargo test-plan` 选中 yuki-platform、yuki-xtask 和 xtask，`cargo verify-changed`、`cargo quality` 通过。
- `cargo test --locked -p yuki-platform`、`cargo test --locked -p yuki-platform --all-features` 通过。单独运行 `cargo test --locked -p yuki-platform --features file-publication file_publication::tests`，6 项通过。仓库 Miri 入口未开启 file-publication，本轮未运行。
- 仓内相对链接、索引与 `git diff HEAD --check` 均通过。独立终审核对四个文件的完整差异，未发现阻塞问题。
- 分领域只读检查发现 macOS 拒绝非法名称时，同形文件可能掩盖错误的 NoReplace 路径。改为先检查未误建同形文件，再验证 Replace 未覆盖已有同形文件。已复跑增量、单功能、全功能和完整质量检查。文档与依赖检查未发现问题。各评审代理模型和推理强度未知。

## 消费方现状

只读检查各仓固定提交的 Cargo.toml 和 Rust 调用点。下列声明来自各自原有依赖，未切换来源。

| 仓库与本地提交前缀 | crash-reporting | sdk-discovery |
| --- | --- | --- |
| Panta `76314e6a` | panta-ffi 的 src/support.rs 安装处理器 | launcher 与 panta-ffi 的 build.rs 查询 Apple SDK 和 MSVC，panta-build 的 src/environment.rs 查询 MSVC |
| Caret `42447bbf` | caret-ffi 的 src/lib.rs 安装处理器 | caret-build 的 src/environment.rs 查询 MSVC 和 Apple SDK |
| Echo `82e712a2` | echo-app 的 src/main.rs 安装处理器 | 未见直接启用 |
| Historia `24a8c356`、Aoidos SDK `f8b2112c` | 未见直接启用 | 未见直接启用 |

[基线周检](https://github.com/Yuki-Nagori/yuki-kit/actions/runs/50102240135)对应 `cc4787c`，Ubuntu 24.04、Windows 2025、macOS 26 的 yuki-platform test-l2 均成功，Native assets 跳过。该运行早于新增测试。Linux、Windows 新用例和消费仓实际 feature 组合、SDK 探测、打包及依赖图对照仍待验证，#3 保持开放。
