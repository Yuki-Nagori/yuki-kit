# 仓库 CLI · xtask

[`xtask`](../../crates/xtask/src/main.rs) 将本仓库的检查策略交给 [yuki-xtask](yuki-xtask.md) 执行。[Cargo 别名](../../.cargo/config.toml) 通过锁定的工作区依赖启动 CLI。产品仓可独立选择检查范围、工具和命令名。

## 调度与失败处理

| 入口 | 本仓库的选择 |
| --- | --- |
| `cargo test-plan` | 显示工作树或 `--base <ref>` 对应的包、消费者和 hooks 范围。 |
| `cargo test-plan --ci` | 从标准输入读取逐行路径，或用 `--base <ref>` 读取 Git 差异。可用 `--force-full` 强制全量。通过 [CiPolicy](yuki-xtask.md#消费仓-ci-选测与-miri) 输出包矩阵与 rust、miri 门禁，可直接追加到 GITHUB_OUTPUT。 |
| `cargo lint clippy --package <pkg> --check`、`cargo test-rust <包名...>` | 按包执行锁定检查，`yuki-platform`、`yuki-xtask` 和 `xtask` 另测全 feature。测试前检查 benches，`test-rust --workspace` 选择全部。 |
| `cargo verify-changed` | 文档变更跳过 Rust 检查。代码变更按计划检查格式、分层、Clippy、全 feature 测试和相关 hooks。 |
| [`cargo ci-test`](../../crates/xtask/src/ci_test.rs) | 默认全量测试。指定 `--base <ref>` 按包及其消费者选测，仅 SDK 输入跳过，空差异或无法分类时全量执行。[CI 策略](../standards/ci.md) |
| `cargo quality` | 检查完整工作区，额外运行 `yuki-platform`、`yuki-xtask`、`xtask` 的全 feature 测试并构建 hooks。 |
| `cargo provision [--quality] [--coverage] [--miri]` | 分别准备 cargo-deny、覆盖率工具和隔离 nightly。可以组合，空选择不做操作。单项追加 `--cache-info` 只输出 key 和仓库相对路径 path。 |
| `cargo ub-check [--quick] [--isolated] [--packages=<包名,...>]` | 固定 nightly 运行 Miri，默认全量。可传入含消费者的 CI 包并集，平台库单独运行。[测试范围](../standards/testing.md#ci-与动态检查) |
| `cargo coverage`、`cargo dependency-audit` | 分别选择覆盖率报告基线和本仓库的 [deny.toml](../../deny.toml)。 |

CLI 的 `LAYERING_POLICY` 登记[工作区成员](README.md)及允许的依赖边。新增成员时同步[分层规范](../standards/layering.md)与 CLI。命令参数错误和检查失败都以非零状态退出，顺序执行的检查在失败处停止。

## Git hooks

[kit-git-hook](../../.githooks/hooks.rs) 是同包的独立二进制，按安装后的文件名选择行为。`pre-commit` 阻止直接在 main 提交，`pre-push` 检查格式。`cargo hooks check` 验证构建，`cargo hooks install` 安装到 Git 公共目录。

## 可选制品

使用 `cargo run --locked -p xtask --features llvm,qt,uv,native -- provision --llvm --qt --uv --native` 可逐组准备制品或探测系统原生工具链，按需删减 feature 和对应参数。详见[消费仓接入](yuki-xtask.md#按需准备与编译缓存)。

在 kit 根目录显式安装当前宿主的固定制品，或探测/手动选择系统原生 C/C++ 工具链（Windows MSVC / `clang-cl`、Linux GCC、macOS Clang）。`assets` 命令成功后输出安装根或 uv 可执行文件路径，缓存键由版本、宿主和归档清单组成；`native` 输出 `kind`、`cc`、`cxx`（以及存在的 `sdk`），支持 `--kind <msvc|clang-cl|gcc|clang>` 与 `--clang-cl <路径>`，追加 `--json` 时输出包含 `env` 的 JSON。库消费者可直接使用 `assets::llvm::install`、`assets::qt::install`、`assets::uv::install` 或 `native::{discover, discover_with, discover_clang_cl_at}`。

```sh
cargo run --locked -p xtask --features llvm -- assets llvm
cargo run --locked -p xtask --features qt -- assets qt
cargo run --locked -p xtask --features uv -- assets uv
cargo run --locked -p xtask --features native -- native
cargo run --locked -p xtask --features native -- native --kind clang-cl
cargo run --locked -p xtask --features native -- native --json
```

[每周诊断](../../.github/workflows/weekly.yml)定时运行三平台全量质量检查。定时任务另在三平台安装固定 LLVM 与 Qt，复查暖缓存，编译并链接最小 QML 工程，通过共享命令运行格式、静态检查和 CTest。Linux 和 macOS 另用固定 Clang 验证头文件变更与时间宏的缓存失效。手动选择 `native-assets` 时只运行这组实测。PR 对制品安装使用夹具测试，系统原生工具链执行真实构建。Windows CI 优先使用 PATH 或 VS 内置的 Clang 22 及以上版本，缺少兼容版本时由工作流准备锁定的 LLVM。原生探测 API 仍只查本机。

LLVM tar.xz 默认用 `tar`，Windows NSIS 归档需要 7-Zip 提取载荷。Qt 归档默认用 `cmake -E tar`。用 `--extractor <路径>` 显式指定同类解包器。
