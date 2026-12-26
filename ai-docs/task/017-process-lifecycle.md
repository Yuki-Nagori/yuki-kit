# 017 · 进程生命周期与有界输出

- 状态：done
- 依赖：[016](016-rust-101.md)
- 创建 / 更新：2026-12-27 / 2026-12-27

## 目标与范围

在 [yuki-platform](../architecture/yuki-platform.md) 的 process 模块提供直接子进程取消等待、可选受控进程域和有界输出。保留原超时接口。清理既有文档与测试中不应公开的项目标识。

## 实施与验收

- [x] 验证取消竞争、查询错误、清理失败及有界读取。
- [x] 在三平台验证创建隔离、宿主退出、根进程先退出、句柄继承与能力限制。
- [x] 核对依赖、覆盖率边界、文档及独立评审。

## 验证与评审

- 2026-12-27，macOS arm64，Rust 1.101.0，仓库根。保留原超时与进度契约，直接等待不增依赖。新 feature 复用可选的 libc、rustix 和 windows-sys，三者均可选 Apache-2.0，锁文件无变化。控制域及调用义务见[架构](../architecture/yuki-platform.md#受控进程域)。
- `cargo test-plan` 选中工作区。`cargo verify-changed` 首次与其他 Cargo 入口并发时 Qt 版本查询失败，串行重跑通过。`cargo dependency-audit` 在允许公告库写锁后通过。`cargo test --locked -p yuki-platform --features process-lifecycle --test lifecycle` 通过 13 项，包括启动确认超时、无效控制端拒绝、正常回收、取消、权限、中文长路径、并发输出、根先退、主动脱组、宿主直接退出和写入者锁释放。8 个忽略项为测试子进程入口。
- `cargo clippy --locked -p yuki-platform --target x86_64-pc-windows-msvc --features process-lifecycle --all-targets -- -D warnings` 通过，仅为编译证据。常规 PR 和主线 CI 只运行 Linux。三平台使用 [Weekly diagnostics](../../.github/workflows/weekly.yml) 的定时运行或手动运行（关闭 native-assets），其 `cargo test-rust yuki-platform` 包含全 feature。Linux、Windows 原生结果待 CI，尤其是嵌套 Job、外部并发继承及进程退出时序。
- 在 macOS 用 `rustc -C instrument-coverage` 和随工具链安装的 llvm-profdata、llvm-cov 做独立探针。每种模式重复两次，每轮隔离目录和 `%m-%p.profraw`。正常退出前后两个函数各执行一次，直接 SIGKILL 无原始文件，主动调用 LLVM 写出后再强杀仅前一函数计数为 1，后一函数为 0。合并和映射无不匹配。该结果只覆盖此工具链与主动写出点，不向平台库加入 LLVM 运行时链接，也不以补写或排除代码弥补缺失样本。
- 实施子代理 gpt-6-luna / medium 分别负责两平台初稿和夹具，主代理接手重写监督及句柄管理并集成。分领域只读检查 gpt-6.1-terra / medium 核对 Unix 回收、Windows 句柄和输出边界。采纳补测建议，加入内核回收、写入就绪与持锁验证、空输出与精确上限及嵌套 Job 用例，外部全量继承列为明确限制。
- `cargo quality`、`cargo test --locked -p yuki-platform` 和同命令追加 `--all-features` 通过。补充控制套接字类型检查后复验单 feature 与整体验证。
- 文档与依赖检查 gpt-6.1-terra / medium 发现历史夹具残留项目标识。改用示例名时一度丢失分层规则依赖的前缀，验证和 Miri 均识别了回归。恢复前缀后定向测试与全工作区检查通过。
- 终审 gpt-6.2-sol / medium 在前序 Unix 检查已覆盖的范围内发现两处时序遗漏。macOS 上已终止但未回收的组再次接收信号可返回 EPERM，另有创建期间发送组信号的竞争。改为等待创建确认并记录首次成功的组信号，新增启动后立即停止、等待输出 EOF 后重复清理的回归。组内其他成员并发派生仍可能逃过单次信号。同步澄清 CI 触发范围。
- 终审补充检查在 macOS 复现了信号与组内派生竞争。现在用 `waitid(WNOWAIT)` 确认组首领退出，在保留组号时补发信号。保留首轮错误，首轮成功后补发遇到已空组或僵尸组的 ESRCH、EPERM 不重复报错，故无法据此确认变更权限的后代已退出。首轮修复的复核又发现启动确认超时会跳过补发，现按首次发信号是否成功决定补发，保留超时诊断。Windows 测试将全量继承与受控创建隔离，同时允许受控创建之间并发。
- `cargo llvm-cov --locked -p yuki-platform --features process-lifecycle --summary-only`（0.9.1）报告行覆盖率 88.10%，监督程序仅 24.00%。被强杀的路径可能没有样本，未改排除规则和阈值。此为单 feature 样本。
- 末轮 `cargo test-plan`、`cargo verify-changed`、`cargo quality`、平台默认及全 feature 测试、`cargo dependency-audit` 和 `cargo ub-check` 均退出 0。Miri 合计 152 项通过，不涵盖真实进程交互。macOS 生命周期单 feature 另连续三轮各 13 项通过，Windows MSVC 的 check 与 Clippy 通过。已检查文档链接、索引、工作树标识和差异空白。gpt-6.2-sol / medium 复核完整差异后无未决修复项。该轮仅本地验证。
- 分发复核补充范围。Cargo 普通库依赖不会一同构建依赖包的二进制目标。提供 Unix 独立监督程序的库入口，允许固定同一版本后直接构建自有名称的薄入口，避免复制监督代码。验收包括默认程序和独立入口共享同一实现、退出前诊断及控制通道拒绝路径。
- [首轮三平台运行](https://github.com/Yuki-Nagori/yuki-kit/actions/runs/51993128884) 对应 `92ae23c`，Ubuntu 24.04、Windows 2025、macOS 26 的 yuki-platform 测试均成功。分发入口增量由 gpt-6.1-terra / medium 检查，补充诊断时序和共享输出约束。gpt-6.2-sol / medium 终审指出异常载荷的析构也可能 panic，已避免在终止组前运行该析构。macOS 的回调测试两项、生命周期测试 13 项和单 feature Clippy 通过。独立二进制薄入口在隔离工作区完成构建和运行。最终提交的常规与三平台检查以 [PR #23](https://github.com/Yuki-Nagori/yuki-kit/pull/23) 对应提交的 Actions 为准。
