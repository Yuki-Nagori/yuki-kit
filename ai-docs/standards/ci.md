# CI 与质量入口

[CI](../../.github/workflows/ci.yml) 仅由 PR 直接触发，合并到 main 后不重复运行。PR 以 Ubuntu 24.04 为主，仅涉及 Markdown、根目录 LICENSE、`tools/sdk/**` 或 `.github/workflows/sdk-googletest.yml` 时跳过 Rust CI。SDK 路径由独立工作流验证 PR。混合变更在 `test-plan --ci` 和带基线的 `ci-test` 选包前排除这两类 SDK 路径，保留锁文件、共享 Actions、工具链和未知路径的全量回退。PR 的 scope 在合并提交上运行 `cargo test-plan --ci --base <base-sha>`，基线无效时失败。[每周诊断](../../.github/workflows/weekly.yml) 使用 `--ci --force-full`。

- 选中 xtask、yuki-xtask 或 yuki-platform 任一包时，native-toolchain 在三平台验证 CLI 文本、JSON、provision 以及 CMake、Ninja 和 CTest。Windows 分别用 MSVC 和 clang-cl 构建。第三方 Rust 编译缓存使用独立的 ci-native 配置，仅 main 发布。
- 选中 yuki-platform 时，credentials 在 Ubuntu、Windows 和 macOS 运行凭据单测及临时条目读写清理。Linux 使用独立 D-Bus 会话与 GNOME Keyring。
- check 执行格式、分层、hooks 和 Linux 依赖审计。步骤名显示 cargo-deny 的 Actions 缓存命中状态，日志分别记录本地工具准备和四项审计耗时，每次都重新审计。Clippy 对计划并集逐包运行。测试先并行验证 L1，再并行验证 L2。同层失败不取消兄弟作业。仅当 L1 成功或确实为空时才运行非空 L2。全量或直接变更和消费者中包含 Miri 目标包时执行 Linux Miri。仅影响 CLI 包时仍运行检查和测试。Miri 复用计划中的包并集，只运行受影响的库和受检消费者。全量回退覆盖全部目标。PR 使用[小尺寸协议夹具](testing.md)，每周和默认手动诊断保留完整尺寸。
- 每周一 UTC 02:33（北京时间 10:33）和默认手动运行时，三平台分别执行上述格式、分层、hooks 和全量包矩阵，覆盖 Ubuntu 24.04、Windows 2025 和 macOS 26。定时任务另在三平台安装固定 LLVM 与 Qt，复查暖缓存，编译并链接最小 QML 工程，通过共享命令运行格式、静态检查和 CTest。Linux 和 macOS 另用固定 Clang 验证头文件变更与时间宏的缓存失效。手动选择 `native-assets` 时只运行这组实测。PR 对制品安装使用夹具测试，系统原生工具链执行真实构建。Windows CI 优先使用 PATH 或 VS 内置的 Clang 22 及以上版本，缺少兼容版本时由工作流准备锁定的 LLVM。原生探测 API 仍只查本机。
- 本地先运行 `cargo test-plan` 与 `cargo verify-changed`。完整验证运行 `cargo quality`、`cargo ub-check` 和 `cargo dependency-audit`。交叉编译只作为编译证据。
- 测试矩阵按包运行 [`bash .cargo/check-features.sh <包名>`](../../.cargo/check-features.sh)，适用于 `yuki-agent-providers`、`yuki-platform` 和 `yuki-xtask`。
- [SDK 工作流](../../.github/workflows/sdk-googletest.yml)单独验证 macOS arm64、Linux x86_64 和 Windows x86_64。只有在 main 手动选择发布且三平台自检和校验通过时才创建新版本，禁止覆盖已有标签。

## 跨仓复用

下游通过 [CiPolicy 和 MiriMode](../architecture/yuki-xtask.md#消费仓-ci-选测与-miri) 选择独立路径、Miri 目标及夹具尺寸。[本仓 CLI](../../crates/xtask/src/main.rs) 和 [CI](../../.github/workflows/ci.yml) 验证这些入口。

消费者先检出自己的工作区，用 `Yuki-Nagori/yuki-kit/.github/actions/<name>@<完整提交 SHA>` 固定版本。缓存属于调用仓库。只允许 main 的 push、schedule、workflow_dispatch 保存，精确命中时跳过上传。宿主依赖下载完成、cargo-deny 安装完成和隔离 nightly 验证完成后，各组可立即独立保存。编译结果仍在相应构建成功后保存。消费仓可接入[按需准备与编译缓存](../architecture/yuki-xtask.md#按需准备与编译缓存)。

| Action | 契约 |
| --- | --- |
| [project-toolchain](../../.github/actions/project-toolchain/action.yml) | 恢复 Cargo 下载并安装调用仓锁定的最小工具链。components 可传逗号列表或 all。compiler-cache 默认关闭。独立管理下载时传 restore-downloads=false。 |
| [rust-deps-cache](../../.github/actions/rust-deps-cache/action.yml) | 按 profile 与 `cargo-profile`（`debug`/`release`）恢复第三方编译结果并自动补齐 `target/CACHEDIR.TAG`。锁文件哈希覆盖 `rust-toolchain.toml`、根清单、`crates/*/Cargo.toml`、`tests/Cargo.toml`、`Cargo.lock` 与 `.cargo/config.toml`。`restore-fallback=auto` 仅在 `pull_request` 开启前缀回退，`main` 发布保持干净。保存用 mode=save 并回传 cache-hit，先清理工作区包。每个宿主只由 check 保存下载，传 save-downloads=true 和工具链步骤的 download-cache-hit 作为 downloads-hit。 |
| [rust-sccache](../../.github/actions/rust-sccache/action.yml) | 测试矩阵使用有容量上限的本地 Rust 对象快照。见[接入与验证](#rust-编译快照)。 |
| [cargo-tool-cache](../../.github/actions/cargo-tool-cache/action.yml) | 按 tool 独立缓存安装成品。使用 kit 托管版本（含 `cargo-deny`、`cargo-llvm-cov`、`cargo-machete`、`cargo-nextest`），或由消费者同时指定 lock-file 和 version-constant。保存时传 mode=save 和恢复步骤的 cache-hit。 |
| [path-cache](../../.github/actions/path-cache/action.yml) | 基于 `actions/cache@v6` 的通用单/多路径缓存：支持精确键、`restore-keys`、`ready` 门控与 `main` 精确命中跳过上传，用于 Miri、独立工具资产与分析结果缓存。 |
| [compiler-cache](../../.github/actions/compiler-cache/action.yml) | 基于 `ccache` 与内容哈希主键（`toolchain-hash` + `sources-hash`）的 C/C++/ObjC++ 编译缓存，自动导出 `CCACHE_*` 与 `CMAKE_*_COMPILER_LAUNCHER=ccache`；源码未变时精确命中零上传，避免时间戳键耗尽 10 GB 配额。 |
| [linux-apt-install](../../.github/actions/linux-apt-install/action.yml) | Ubuntu 宿主包安装：带指数退避与抖动重试的 `--download-only` 下载和离线 `--no-download` 安装，避免短暂镜像波动导致 CI 失败。 |

### Rust 编译快照

在检出调用仓库并安装 Rust 后，按[两层测试矩阵](../../.github/workflows/ci.yml)的顺序恢复依赖缓存和 `rust-sccache`。保留 `project-toolchain` 的 `compiler-cache=false`，避免两个后端同时配置 `RUSTC_WRAPPER`。本仓的 Clippy、Miri 和性能采样不使用此快照。

- 默认 `restore` 校验 sccache v0.23.0 归档的 SHA-256 后启用包装器，关闭 Cargo 增量编译。支持 Linux x64、Windows x64 和 macOS ARM64。归档缺失时下载，摘要不匹配时终止。升级时同步更新[版本](../../.github/actions/rust-sccache/configure.sh)和三份摘要。
- `profile` 选 debug 或 release，`selection` 传稳定排序的包列表，`pool` 默认 workspace，`size` 默认 128M，仅限制本地对象。按系统、架构、工具版本、Rust 工具链文件、profile、池和容量分组。精确键还包含作业、选包、静态库策略和 HEAD 树。依次回退到同作业同选择和同组最近快照。
- 可选 `skip-staticlib` 传一个 Rust crate 名，只在该 crate 生成 staticlib 时直调 rustc。普通库和其他 crate 继续经过 sccache。
- 构建成功后以 `mode: save` 回传恢复步骤的 `key` 和 `cache-hit`。输出统计、停止服务，按上述 main 规则保存非空快照。PR 只读。`mode: stats` 只报告并停止。受信任的冷热对照作业都在恢复时设置 `measurement: "true"`，同一运行尝试共享精确键，不回退到日常快照。冷作业保存后再执行暖作业。
- 在仓库根目录运行 `bash .github/actions/rust-sccache/test.sh` 检查分组、非法参数、发布条件和静态库绕过规则。Linux 检查作业执行同一脚本。
