# Weekly 本机基准与测试覆盖

[任务 006](../task/006-weekly-benchmark.md) · 2026-12-18 · 基线 `a0681af` 加任务 004、005 工作树。Apple M4，10 核，24 GiB，macOS 27.2.1 arm64，Rust 1.100.1，nightly-2026-11-19。测量开始时 `git diff HEAD -- . ':!ai-docs' ':!README.md' | shasum -a 256` 为 `49c43e27a8ed623987d752c043bc676e26c1f34566034c0c53e3e872f0a50b8e`。随后仅为 Weekly 补充 Unix 缓存测试并更新文档。

## 口径

在仓库根目录模拟 [Weekly](../../.github/workflows/weekly.yml) 调用的[质量工作流](../../.github/workflows/ci.yml)。关闭增量编译，使用已有的 Cargo 下载、工具链和 cargo-deny。普通检查在全新的临时 target 中顺序跑一轮，再在同一目录按相同顺序跑一轮。各包共用前序产物，首包承担共享依赖成本。每条命令用 Python `time.monotonic()` 从启动前计到进程退出，以秒为单位，合计在四舍五入前计算。没有模拟三平台并发、排队、系统依赖安装或 Actions 缓存传输，不能推算托管墙钟或计费。

```sh
set -eu
export CARGO_INCREMENTAL=0
CARGO_TARGET_DIR="$(mktemp -d)/target"
export CARGO_TARGET_DIR
for pass in cold warm; do
  cargo test-plan --ci --force-full
  cargo provision --quality
  cargo format --check
  cargo lint layering --check
  cargo hooks check
  packages="xtask yuki-agent-core yuki-agent-providers yuki-platform yuki-xtask"
  for pkg in $packages; do cargo lint clippy --package "$pkg" --check; done
  for pkg in $packages; do
    cargo test-rust "$pkg"
    case "$pkg" in
      yuki-agent-providers|yuki-platform|yuki-xtask) bash .cargo/check-features.sh "$pkg" ;;
    esac
  done
  cargo test --locked -p yuki-platform --features credentials --lib credentials::
done
```

## Miri 热点

在相同环境下执行 `cargo provision --miri --cache-info` 和 `cargo provision --miri`，分别为 0.70 和 0.50 秒。隔离 nightly 和 sysroot 已存在。接着各跑一次 `cargo ub-check --isolated` 和 `cargo ub-check --isolated --quick`，两次都通过相同的 147 项。Weekly 使用前者。两次测量期间另有少量检查，以下为本机样本。

| 范围 | 完整（秒） | 快速（秒） |
| --- | ---: | ---: |
| 整条命令 | 206.47 | 53.58 |
| Agent 核心 21 项 | 1.60 | 1.46 |
| 协议 38 项 | 186.65 | 34.15 |
| 工具库 41 项 | 9.74 | 9.75 |
| 平台库 46 项 | 5.20 | 5.35 |
| 崩溃处理集成 1 项 | 0.17 | 0.18 |

**协议占完整 Miri 墙钟的 90.4%**，快速模式下协议时间减少 81.7%。各组按外部进程读到 `running N tests` 和 `test result` 两行之间的时间计算，启动、编译和组间开销只计入整条命令。协议完整模式内部报告 466.15 秒，超过了外部整条命令的 206.47 秒，故不用内部报告推算实际时间。

下表是协议组内相邻成功输出的间隔，首项从组开始计。标准输出和错误合并，逐行记录单调时钟。该方法用于定位耗时用例，包含输出与调度开销，不能细分函数 CPU 时间。

| 测试名 | 完整（秒） | 快速（秒） |
| --- | ---: | ---: |
| `invalid_streams_never_dispatch` | 45.09 | 0.25 |
| `encoded_history_exactly_fills_the_budget` | 38.83 | 1.28 |
| `followup_counts_the_receipt_against_the_history_budget` | 36.17 | 1.55 |
| `malformed_partial_or_excessive_responses_fail_without_handoff` | 14.10 | 1.87 |
| `reasoning_is_bounded_and_never_contributes_to_answer` | 11.71 | 0.44 |
| `history_counts_complete_pairs_and_rendered_quotes` | 9.17 | 1.23 |

前三项约占协议组 64.3%。复查 [OpenAI 帧](../../crates/yuki-agent-providers/src/openai/tests.rs)、[精确预算](../../crates/yuki-agent-providers/src/request.rs)和 [DeepSeek 回执](../../crates/yuki-agent-providers/src/deepseek/tests.rs)，两种尺寸均检查边界和拒绝路径。快速模式最慢的两项为各推理档历史前缀 3.81 秒、串行交接 3.66 秒。建议继续在 Weekly 保留真实边界。若要压缩 PR 耗时，先分析这两项重复构造和编码的开销。

## 普通检查

两轮各 19 条命令，全部通过。独立 feature 取自[检查脚本](../../.cargo/check-features.sh)。下表每格为冷 / 暖，单位秒。

| 包 | Clippy | test-rust | 独立 feature 与组合 |
| --- | ---: | ---: | ---: |
| xtask | 2.80 / 0.37 | 9.13 / 2.58 | — |
| yuki-agent-core | 0.47 / 0.39 | 0.98 / 0.28 | — |
| yuki-agent-providers | 0.62 / 0.38 | 2.32 / 0.32 | 4.97 / 0.28 |
| yuki-platform | 2.01 / 0.46 | 5.72 / 1.97 | 4.34 / 1.14 |
| yuki-xtask | 1.46 / 0.49 | 11.59 / 4.10 | 6.81 / 1.94 |
| 合计 | 7.35 / 2.10 | 29.74 / 9.25 | 16.11 / 3.36 |

加上选测 4.21 / 0.29、工具准备和格式分层 hooks 1.29 / 0.99、凭据单测 1.69 / 0.04，合计 **60.41 / 16.02 秒**。另计 `cargo fetch --locked --target aarch64-apple-darwin` 0.06 秒、复测 0.03 秒，与 `cargo dependency-audit` 1.75 秒，均由系统 time 计时。cargo-deny 0.22.3 本地命中检查 90 微秒，实际审计 1.60 秒，四项均通过。复查 `cargo tree --locked --workspace --all-features --target all --duplicates --offline`，6 组重复版本告警中，sha2 0.10 由 Linux 凭据链引入，0.11 由工具库引入。另有 5 条许可白名单未命中告警。

## 普通测试热点复查

暖目录中分别重跑两个最慢的包两次，复查期间另有 Miri 运行。连同第一轮暖测，`cargo test-rust yuki-xtask` 为 4.10、3.98、4.27 秒，`cargo test-rust xtask` 为 2.58、2.46、3.07 秒。首轮暖测中，工具库两次 diagnostics 启动到下一测试目标开始合计 1.70 秒，tool_mocks 到文档测试约 0.80 秒。CLI 两次 cli 集成测试及其后续进程收尾约 2 秒。这些间隔包含启动和调度成本。优先复查子进程开销，保留默认与全 feature 分开执行。

## 测试完整性

- 两轮 `--force-full` 都返回 rust 和 miri 开启、L1 为空、L2 包含五包。全量回退将包放在 L2，工作流允许 L1 为空时进入 L2。
- 每轮 libtest 报告 614 次通过，按测试目标和测试全名去重后为 255 项。独立运行 `cargo test --locked --workspace --all-features` 通过，耗时 10.88 秒，255 项双向集合差均为空。三个无标准测试框架的进程 cli、diagnostics、tool_mocks 另按退出码核对，两边均成功。相同名字在不同 feature 下可能走不同分支。
- 协议包默认启用双协议，另测无协议和两个单协议。平台库、工具库和 CLI 分开跑默认与全 feature。部分单开 feature 只做 cargo check。额外分别执行 `cargo test --locked -p xtask --no-default-features --features llvm` 与 `--features qt`，均通过。仅选择 Rust 功能，没有安装或调用原生工具。未穷举 feature 幂集。
- 七个显式忽略项中，四个由父测试作为子进程启动。系统凭据临时条目由 CI 一次性 runner 执行，真实 C++ 与 Qt 由原生作业执行。发现 [Unix 真实 Clang 缓存用例](../../crates/yuki-xtask/src/tidy_cache.rs) 原先没有调用方，已补到 Linux 和 macOS 原生作业。三个外部环境用例在本机用对应选择器追加 `--list`，各匹配一项，均未执行。定时触发运行两组作业，手动默认只跑质量，选择 native-assets 仅跑原生。
- 本次没有验证 Linux、Windows、真实系统凭据写入、LLVM 和 Qt 实机、归档下载或远端调度。SDK 有独立工作流。覆盖率报告、性能示例执行和所有 feature 的 Miri 不在 Weekly 的检查范围。
