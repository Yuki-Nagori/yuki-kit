# 004 · 协议 Miri 与 CI 选测

- 状态：done
- 依赖：[003](003-offline-native.md)
- 创建 / 更新：2026-12-18 / 2026-12-18

## 目标与范围

依据[CI 规范](../standards/ci.md)，逐例测量协议测试，仅在快速 Miri 下缩小昂贵夹具。普通测试、完整 Miri 与三平台 feature 覆盖保持。SDK 专属路径由独立工作流处理，观察 cargo-deny 缓存和安装，评估 Clippy 合并。

## 实施与验收

- [x] 重复测量协议 Miri，核对预算、转义和超限拒绝。
- [x] 覆盖 SDK、Rust、混合与未知路径，保留共享输入全量回退。
- [x] 区分安装与四项审计，记录冷暖对照与未覆盖范围。

## 验证与评审

2026-12-18，仓库根目录，macOS arm64，Rust 1.100.1、nightly-2026-11-19。基线 a0681af。下游接入见[工程工具库](../architecture/yuki-xtask.md#消费仓-ci-选测与-miri)。

| 范围 | 方法与结果 |
| --- | --- |
| 协议 Miri | 暖 sysroot，运行 `cargo +nightly-2026-11-19 miri test --locked --lib -p yuki-agent-providers -- --test-threads=1`，外部单调时钟记录命令起止及每行完成时间。基线 255.63 秒，最终快速模式加 `YUKI_MIRI_SMALL=1` 两次 59.14、48.29 秒，均通过 38 项。存在并发编译和其他测试，样本仅用于本机方向判断，不推算托管 runner 时间。 |
| 热点 | 基线串行完成间隔，131072 字节预算 72.90 秒，262144 字节帧 60.08 秒，32768 字节回执续轮 34.94 秒，混合畸形和超限响应 18.37 秒，含 24000 个转义字符的历史 15.95 秒，推理上限 12.81 秒。缩小后回执一度超过上下文，已统一预算并复测。帧测试单独断言恰好满和多一字节，避免 EOF 掩盖失败。 |
| CI | `cargo test-plan`、`cargo verify-changed`、`cargo quality`、`bash .cargo/check-features.sh`、`cargo doc --locked --workspace --all-features --no-deps`、`actionlint` 通过。临时三包工作区验证独立目录、跨包闭包、Miri 目标、旧 API、空与未知回退。仅 CLI 变更仍运行 Rust 检查，跳过无关 Miri。 |
| 动态诊断 | 新增 feature 前启动的一次 Miri 沿用旧清单，遇到新 cfg 后中止。更新后重跑 `cargo ub-check`、`cargo ub-check --quick` 均退出 0，各通过 147 项。协议两种尺寸均跑全 38 项。 |
| 审计 | `cargo dependency-audit` 首次受本机公告库锁权限限制，允许访问后四项通过，保留重复依赖、未使用许可等警告。末次本地安装命中检查 90 微秒，审计 1.62 秒。隔离工具测试覆盖冷安装、再次命中和失败传播。未改安装来源或缓存审计结果。 |
| Clippy | 同一宿主、下载已缓存，五包分别调用 `cargo lint clippy --package <包> --check`，关闭增量。A 为五个独立 target 目录并发，B 为单目录顺序。冷目录墙钟 15.55 / 16.87 秒，进程墙钟和 1.12 / 0.28 分钟。仅清工作区包后暖测 4.42 / 7.47 秒、0.30 / 0.12 分钟。共享 CPU 有竞争，进程时间不等于 Actions 计费。保留原矩阵及独立 feature 命令。 |
| 原生 | `cargo test --locked -p yuki-xtask --features cpp-tools,qt-tools --test ci_policy` 通过。另在临时消费仓以路径依赖只开启 cpp-tools 和 qt-tools，Homebrew LLVM 23.1.7、Qt 6.12.1、CMake 4.5.1、Ninja 构建含空格目录的 QML 模块。验证两个格式工具拒绝不合规且不写回、写回后通过。clang-tidy 无检查配置时失败，配置 clang-analyzer 后通过，all_qmllint 通过，CTest 一项通过且空过滤拒绝。 |
| 限制 | 未推送或触发远端 Actions，未运行 Linux、Windows 宿主。三平台工作流与原有 feature 组合均保留。Panta 使用独立仓库的固定 revision，本次仅参考其工具调用。 |

实施代理 gpt-6-luna / medium 分别处理最初的 SDK 过滤、审计日志、Miri 模式和原生工具命令。主代理将过滤迁到共享策略、集成并复验。两名 gpt-6.1-terra / medium 只读检查协议边界、工具链、路径策略、平台和文档。独立路径与原生目录重叠会优先跳过，已在接入文档明确两者分开配置。

## 下游复用范围

以 `yuki-xtask` 为交付主体，本仓 CLI 和工作流作为调用示例。提供按消费仓配置的独立路径、Miri 目标和快速/完整模式，保留原 API 默认行为。验证下游自定义路径、非目标包、强制与未知回退、工具命令环境和失败传播。消费仓自行固定新版本，不改其他仓库。

## 可选 C++ 与 Qt 工具

参考 Panta 的选测、格式检查、静态检查和 CTest 入口。在 `yuki-xtask` 新增默认关闭、可独立启用的 `cpp-tools` 和 `qt-tools`，提供按消费仓目录选测的 C++、CMake、QML 信号，以及显式工具路径的检查命令。验证空输入、失败传播、路径边界、配置及共享输入回退、单 feature 和真实工具。复用既有资产、缓存和测试图接口，不带入产品规则，不改 Panta。

按语言拆分公开模块，分别由 `cpp_tools` 和 `qt_tools` 提供工具，选测归 `test_scope`，CTest 归 `native_build`。清除原聚合模块、导出和引用，重新验证下游按需启用与实际调用。

## 终审与复验

gpt-6.2-sol / medium 只读终审发现前序同范围漏检的根包工作区共享输入、独立目录吞掉 hooks，以及可选工具测试在隔离 Miri 中访问当前目录的问题。已统一共享路径保护，增加带根包及独立成员的工作区、hooks 与 CLI 两种 Miri 模式派发测试。工具参数测试用绝对路径，真实子进程只在普通测试执行。gpt-6.1-terra / medium 复核功能开关和物理拆分。消费仓以 `cpp_tools`、`qt_tools` 和 `native_build::ctest` 再次完成真实工具验证。

拆分后 `cargo test --locked -p yuki-xtask --no-default-features --features <组合> --lib --test ci_policy` 分别使用 `cpp-tools`、`qt-tools` 和两者组合，均通过。固定 nightly 与仓库 sysroot 下 `cargo miri test --locked -p yuki-xtask --features cpp-tools,qt-tools --lib` 通过 46 项。原生检查没有新增依赖、下载或产品路径，旧聚合模块与开关已清理。

拆分后终审复核全部差异，无未决问题。增量验证、完整质量、独立 feature、rustdoc、actionlint、文档链接与空白检查通过。
