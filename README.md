# yuki-kit

四个 Rust 库可独立选用。[GoogleTest + GoogleMock SDK](tools/sdk/releases/googletest-1.18.0.md) 独立打包，使用 C++ 测试框架无需安装 Rust。来源及许可证见 [NOTICE](NOTICE)。

## 先选 crate

| 需求 | 依赖 | 默认能力 |
|---|---|---|
| 离线会话、取消、超时、工具回执、历史压缩 | `yuki-agent-core` | `Turn`、`Conversation`，零依赖，无 feature |
| OpenAI 或 DeepSeek 协议编解码 | `yuki-agent-providers` | 默认启用两个协议。HTTP、密钥和工具授权由宿主负责 |
| 文件、进程、宿主信息、预算与分块 | `yuki-platform` | 零默认依赖，含 `process::run_with_timeout`、`staging::Staging::create`、`budget::ComputeBudget`、`chunked::visit_checked` |
| 工程工具、增量选测、构建互斥 | `yuki-xtask` | 含 `metadata`、`layering`、`test_scope`、`command`、`directory`、`native_build`、`compile_database`。只依赖默认平台能力和 JSON 序列化 |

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
| platform | `sdk-discovery` | `sdk::{msvc_environment, macos_sdk_path}` | Windows 引入 cc |
| platform | `test-support` | `staging::Staging::temporary` | 建议只在测试中开启 |
| xtask | `native-test-scope` | `native_test_scope::{Graph, Selection, run}` | 原生目标增量选测 |
| xtask | `download` | `tools::{sha256_bytes, sha256_file, verify_sha256, download_and_verify}` | 引入 sha2 |
| xtask | `llvm` | `assets::llvm::{archives, install}` | 含 download，显式调用才安装 |
| xtask | `qt` | `assets::qt::install` | 含 download，独立于 llvm |
| xtask | `tidy-cache` | `tidy_cache::TidyCache::{new, run, hits}` | 含 download 和 shlex，只缓存 clang-tidy 成功检查 |

providers 开启任一协议后提供 `Tool`、`exchange_bytes`，并引入 core、serde 和 serde_json。设置 `default-features = false` 且不选协议时仅保留模型目录和公共类型，零依赖。模型目录包含所有已知模型，不能用于判断编译了哪个协议。Cargo 会合并依赖图中同一包的 feature，使用 `cargo tree -e features -i yuki-platform` 核对实际来源。

## 开发与验证

Rust 1.100.1。运行 `cargo quality` 检查格式、Clippy、默认测试以及 platform 和 xtask 的独立全功能测试。`bash .cargo/check-features.sh` 验证单独开关。`cargo doc --locked --workspace --all-features --no-deps` 生成 API 文档。详见[契约与性能记录](docs/validation.md)。
