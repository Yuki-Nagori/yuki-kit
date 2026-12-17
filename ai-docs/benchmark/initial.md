# 首轮整合验证

本地环境为 macOS arm64、Rust 1.100.1。三平台工作流分别验证 Rust 库及独立 SDK，完整运行结果以 GitHub Actions 对应提交为准。

## 兼容性

| 范围 | 合同与验证 |
|---|---|
| Agent | 归一包名后两套基线的 core、providers 源码和测试一致。默认保留双协议，新增单协议和纯模型目录构建。离线测试覆盖分段、缺失终态、历史引用与转义、超限、取消、压缩和不可回放轮次 |
| 文件 | `StagedFile` 分别测试替换和拒绝覆盖。目录同步先恢复事务，核对全部文件后才能跳过写入。数据库跳过普通文件的相同字节，测试硬链接身份、mtime、跨块等长变更、Unix 符号链接与非 UTF-8 序列化失败 |
| 进程 | 保留超时临界点和子进程回收测试，Unix 信号与 Windows 退出码分别验证。Windows 保留名和路径边界沿用平台测试 |
| 构建 | `bounded_jobs` 始终受可用数量与上限约束。`parallel_jobs` 允许显式正整数覆盖默认上限。两者均至少返回 1。构建树锁与 clang-tidy 成功缓存分别测试 |
| 可选依赖 | 默认平台与 core 零依赖，xtask 默认只含平台与 JSON 依赖。单独检查 credentials、file-publication、crash-reporting、sdk-discovery、test-support 及各 xtask 开关 |

## 下游隔离副本

- Panta `6886c0b0644da5ef0c7bb404dba9a0cb093340ff` 的已提交锁文件使用 Jack-Lab `b2408d4499f50c7837583a19421bb0ba699a54a7`。旧源与本地 path 替换四库后分别运行 `cargo test --offline --locked -p panta-core --lib agent::tests`，各 11 项通过。只使用本地夹具和回环端点。保留独立的 cae-mesh。
- Caret `42447bbf8cbf019272660fcbf2af14b31fedc1f5` 以包别名接入 platform 与 xtask。`cargo test --offline -p caret-xtask -p caret-build` 通过 82 + 31 项。此提交的 Cargo 清单未使用 Agent，无法据此判定 Agent 宿主兼容。
- Aoidos 基线 `3f533369b355716f67163d22db8f3137b558adc5`。Historia、Echo 与 SDK 的调用点包括 host、spawn_background、metadata、test_scope 和 hooks。目录、文本、媒体及文件提交耐久性语义仍由原实现负责，尚未切换。
- 本次未修改下游仓库。后续逐仓记录旧 rev、新 rev、锁文件、来源白名单、CI 和回滚提交。切换时核对 `cargo tree -d` 和 feature 图，回滚时 revert 对应接入提交并以原锁文件重跑验证。

## 编译数据库微基准

Release 构建，每种情形 3 个独立进程，每进程先发布一次再测 100 次，交替运行原 VibeSTEM 全量读入比较和现实现。变化路径交替改动最后一条的 output。表内为三轮各指标的中位数，耗时单位 ms。峰值 RSS 来自 macOS wait4，包含输入构造与分配器驻留。不同机器的内存回收行为会影响结果。

| 命令数 / 内容 | p50 原 → 新 | p95 原 → 新 | 峰值 RSS MiB 原 → 新 |
|---|---:|---:|---:|
| 100 / 相同 | 0.044 → 0.047 | 0.047 → 0.088 | 2.17 → 2.11 |
| 100 / 改动 | 0.405 → 0.408 | 0.470 → 0.694 | 2.34 → 2.28 |
| 100000 / 相同 | 19.52 → 18.74 | 20.38 → 20.20 | 1225.36 → 52.30 |
| 100000 / 改动 | 37.61 → 26.91 | 47.49 → 43.16 | 1225.52 → 52.45 |

旧文件按 64 KiB 分块比对，新 JSON 仍完整编码，按文件长度预分配且上限为每条 1024 字节，超出可正常扩容。大库峰值下降，小库尾延迟有回退，未调整编译参数。复测用 `cargo build --locked --release -p yuki-xtask --example database_bench`，运行 `target/release/examples/database_bench 100000 same`，可改用 `100` 和 `changed`。

仍需独立完成实际 C++ 冷暖缓存、空增量、单源、公共头和生成文件实验，记录编译及链接次数和耗时。Agent 分配计数见[复测](kit.md)，跨宿主完整对话仍待验证。

## 来源版本

下列代码沿用 [Apache License 2.0](../../LICENSE)。整合时调整了包名、可选功能、文件比较和 SDK 自检。

- [Yuki Kit](https://github.com/Jack-Lab-at-EIT/yuki-kit/tree/f033bb0848ab08259d03510cb356a28f9a445efa) 提供共享库与工程规则。Copyright 2026 Yuki.
- [VibeSTEM Kit](https://github.com/VibeSTEM/vibestem-kit/tree/2714994ae3860997a53b6eae03571227acf53904) 提供命令并行度、目录同步与编译数据库的改动。Copyright 2026 VibeSTEM contributors. Licensed under the Apache License, Version 2.0 (see LICENSE).
- [SDK Packaging](https://github.com/Jack-Lab-at-EIT/sdk-packaging/tree/ba568a6fada3af87f83bcfb798debafbd69d511b) 提供打包与自检脚本。Copyright 2026 Jack Lab at EIT.

GoogleTest 和 GoogleMock 的 BSD-3-Clause 许可证随 SDK 分发，路径为 `share/licenses/GoogleTest/LICENSE`。
