# 任务索引

| 编号 | 任务 | 状态 | 依赖 |
| --- | --- | --- | --- |
| 001 | [个人库的工程规则、增量验证和性能优化](task/001-kit-quality.md) | done | [首轮整合](benchmark/initial.md) |
| 002 | [平台契约矩阵与文件发布回归](task/002-platform-contracts.md) | done | [001](task/001-kit-quality.md) |
| 003 | [离线协议对照与 C++ 增量验证](task/003-offline-native.md) | done | [001](task/001-kit-quality.md) |
| 004 | [协议 Miri 与 CI 选测](task/004-ci-miri.md) | done | [003](task/003-offline-native.md) |
| 005 | [通用工具准备与缓存](task/005-tool-provision.md) | done | [004](task/004-ci-miri.md) |
| 006 | [Weekly 本机基准与热点复查](task/006-weekly-benchmark.md) | done | [005](task/005-tool-provision.md) |
| 007 | [Windows 诊断测试路径比较](task/007-windows-diagnostics.md) | done | [005](task/005-tool-provision.md) |
| 008 | [CMake 检查与 uv 工具链](task/008-cmakelang.md) | done | [003](task/003-offline-native.md) |
| 009 | [编译数据库跨平台拆词与 include 过滤](task/009-compile-database-split.md) | in-progress | [005](task/005-tool-provision.md), [008](task/008-cmakelang.md) |

新任务沿用[任务模板](task/_template.md)，按[验证与评审](standards/validation-and-review.md)记录证据。
