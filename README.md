# yuki-kit

面向多个产品的 Rust 基础库工作区，采用 Apache-2.0。

| Crate | 职责 |
| --- | --- |
| [`yuki-agent-core`](ai-docs/architecture/yuki-agent-core.md) | 离线对话、工具串行调度与预算 |
| [`yuki-agent-providers`](ai-docs/architecture/agent-providers.md) | OpenAI 与 DeepSeek 协议编解码 |
| [`yuki-perf`](ai-docs/architecture/yuki-perf.md) | 作用域计时、批量测量和双路径比较 |
| [`yuki-platform`](ai-docs/architecture/yuki-platform.md) | 宿主、文件、进程及可选系统能力 |
| [`yuki-xtask`](ai-docs/architecture/yuki-xtask.md) | Cargo 元数据、依赖分层、增量验证和开发工具 |
| [`xtask`](ai-docs/architecture/xtask.md) | 本仓库质量检查和 Git hooks 入口 |

```sh
cargo hooks install
cargo test-plan
cargo verify-changed
cargo quality
```

`cargo verify-changed` 检查本地变更涉及的 Rust 包和消费者。`cargo quality` 执行工作区格式、分层、Clippy、测试及 hooks 编译检查。默认工作区验证用锁定的 Rust 工具链和 Cargo 依赖。

[协作指南](AGENTS.md) · [架构](ai-docs/architecture/README.md) · [性能基准](ai-docs/benchmark/README.md) · [任务进度](ai-docs/task-index.md)

五个 Rust 库可独立选用。[GoogleTest + GoogleMock SDK](tools/sdk/releases/googletest-1.18.0.md) 独立打包，使用 C++ 测试框架无需安装 Rust。

## 先选 crate

| 需求 | 依赖 | 默认能力 |
|---|---|---|
| 阶段耗时、批次中位数与 P95 | `yuki-perf` | `Timer`、`bench`、`compare`，零依赖，无 feature |
| 离线会话、取消、超时、工具回执、历史压缩 | `yuki-agent-core` | `Turn`、`Conversation`，零依赖，无 feature |
| OpenAI 或 DeepSeek 协议编解码 | `yuki-agent-providers` | 默认启用两个协议。HTTP、密钥和工具授权由宿主负责 |
| 文件、进程、宿主信息、预算与分块 | `yuki-platform` | 零默认依赖，含 `process::run_with_timeout`、`staging::Staging::create`、`budget::ComputeBudget`、`chunked::visit_checked` |
| 工程工具、增量选测、构建互斥 | `yuki-xtask` | 含 `metadata`、`layering`、`test_scope`、`command`、`directory`、`native_build`、`cmake_tools`、`ninja_tools`、`compile_database`。只依赖默认平台能力和 JSON 序列化 |

`crates/xtask` 是本仓的检查入口。消费项目只声明用到的库，构建工具可放在单独的开发工具包里。使用同一个 Git 地址和完整提交 SHA，提交锁文件。以下示例中的 `REV` 须替换为通过验证的 40 位提交。

```toml
[dependencies]
yuki-platform = { git = "https://github.com/Yuki-Nagori/yuki-kit", rev = "REV", version = "=0.1.0", features = ["file-publication"] }
yuki-agent-providers = { git = "https://github.com/Yuki-Nagori/yuki-kit", rev = "REV", version = "=0.1.0", default-features = false, features = ["openai"] }

[dev-dependencies]
yuki-platform = { git = "https://github.com/Yuki-Nagori/yuki-kit", rev = "REV", version = "=0.1.0", features = ["test-support"] }
```

## 按函数选 feature

| crate | feature | 新增入口 | 依赖或限制 |
|---|---|---|---|
| providers | `openai` | `openai::{encode, encode_summary, encode_with_reasoning}`、`Decoder::{push, eof}` | Responses 分段解码 |
| providers | `deepseek` | `deepseek::{encode, encode_summary, deliver}` | Chat Completions，使用 Serde derive |
| platform | `file-publication` | `file_publication::StagedFile::{prepare, commit}`、`publish_without_replace` | macOS/Linux 使用 rustix，Windows 使用 windows-sys |
| platform | `credentials` | `credentials::{read_password, set_password, delete_password}` | 系统凭据后端，仅在需要保存密钥的宿主开启 |
| platform | `crash-reporting` | `crash::{install_crash_handler, crash_log_path}` | Unix、Windows，宿主决定是否安装 |
| platform | `sdk-discovery` | `sdk::{MsvcTool, msvc_tool, msvc_environment, macos_sdk_path, macos_tool_path}` | Windows 引入 cc |
| platform | `test-support` | `staging::Staging::temporary` | 建议只在测试中开启 |
| xtask | `compiler-cache` | [`compiler_cache`](ai-docs/architecture/yuki-xtask.md#按需准备与编译缓存) | 可选 ccache、sccache 配置、统计与对象缓存键，工具由调用方提供 |
| xtask | `cpp-tools` | [`cpp_tools`](ai-docs/architecture/yuki-xtask.md#可选-c-与-qt-检查) | clang-format、clang-tidy、原生选测与 CTest |
| xtask | `qt-tools` | [`qt_tools`](ai-docs/architecture/yuki-xtask.md#可选-c-与-qt-检查) | qmlformat、all_qmllint、原生选测与 CTest |
| xtask | `native-test-scope` | `native_test_scope::{Graph, Selection, run}` | 原生目标增量选测 |
| xtask | `download` | `tools::{sha256_bytes, sha256_file, verify_sha256, download_and_verify}` | 引入 sha2 |
| xtask | `llvm` | `assets::llvm::{archives, install}` | 含 download，显式调用才安装 |
| xtask | `native` | `native::{discover, discover_with, discover_clang_cl_at, native_kind_for_os, NativeKind, NativeToolchain}`、`cmake_tools::configure_with_toolchain`、`provision::Tool::Native` | 复用 `yuki-platform/sdk-discovery`；Windows 支持 `msvc` 与 `clang-cl`（复用 MSVC 环境），不下载、不引入 sha2 |
| xtask | `qt` | `assets::qt::install` | 含 download，独立于 llvm |
| xtask | `tidy-cache` | `tidy_cache::TidyCache::{new, run, hits}` | 含 download 和 shlex，只缓存 clang-tidy 成功检查 |

xtask 的 [`Provision`](ai-docs/architecture/yuki-xtask.md#按需准备与编译缓存) 可按选测结果准备工具。空计划不下载，LLVM 和 Qt 制品分别按 feature 启用。

providers 开启任一协议后提供 `Tool`、`exchange_bytes`，并引入 core、serde 和 serde_json。设置 `default-features = false` 且不选协议时仅保留模型目录和公共类型，零依赖。模型目录包含所有已知模型，不能用于判断编译了哪个协议。Cargo 会合并依赖图中同一包的 feature，使用 `cargo tree -e features -i yuki-platform` 核对实际来源。

## 验证记录

使用 `bash .cargo/check-features.sh` 检查单独开关与宿主组合。完整命令见[CI 与质量入口](ai-docs/standards/ci.md)。[首轮验证](ai-docs/benchmark/initial.md)和[性能基准](ai-docs/benchmark/README.md)分别记录运行环境和适用范围。

## 致谢

yuki-kit 的 Agent 会话管理、上下文压缩和提示缓存设计参考了 [OpenAI Codex](https://github.com/openai/codex)。感谢 Codex 的维护者和贡献者公开实现与测试，让我们能学习这些设计在实际对话中的取舍。
