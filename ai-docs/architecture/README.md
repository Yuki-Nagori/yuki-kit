# 架构总览

工作区提供五个可独立使用的 Rust 库和一个仓库 CLI。下图只表示工作区内的依赖，箭头指向被依赖方。

```mermaid
flowchart LR
    B["yuki-perf"]
    R["yuki-agent-providers"] -. 启用任一协议 .-> A["yuki-agent-core"]
    T["xtask"] --> X["yuki-xtask"] --> P["yuki-platform"]
```

| Crate | 主要职责 | 工作区依赖 |
| --- | --- | --- |
| [`yuki-agent-core`](yuki-agent-core.md) | 离线对话、工具串行调度与预算 | 无 |
| [`yuki-agent-providers`](agent-providers.md) | OpenAI 与 DeepSeek 协议编解码 | 启用任一协议时依赖 `yuki-agent-core` |
| [`yuki-perf`](yuki-perf.md) | 作用域计时、批量测量和双路径比较 | 无 |
| [`yuki-platform`](yuki-platform.md) | 宿主、文件、进程、执行器和计算配额 | 无 |
| [`yuki-xtask`](yuki-xtask.md) | Cargo 元数据、依赖分层、选测、诊断和工具供给 | `yuki-platform` |
| [`xtask`](xtask.md) | 本仓库检查策略、命令行与 Git hooks | `yuki-xtask` |

[功能开关](../../README.md#按函数选-feature)列出可选的 API 和依赖。[GoogleTest + GoogleMock SDK](../../tools/sdk/releases/googletest-1.18.0.md) 通过[独立工作流](../../.github/workflows/sdk-googletest.yml)打包，不参与 Cargo 构建。

## 消费者与依赖方向

产品仓依赖共享库，并维护应用编排、领域数据、原生绑定和 UI。新增 crate 或依赖边先核对[分层与依赖](../standards/layering.md)。[共享库接入与版本策略](consumer-integration.md)说明依赖锁定、调用点和升级验证。实施与验证见[任务索引](../task-index.md)。
