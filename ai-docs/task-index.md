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
| 009 | [编译数据库跨平台拆词与 include 过滤](task/009-compile-database-split.md) | done | [005](task/005-tool-provision.md), [008](task/008-cmakelang.md) |
| 010 | [系统原生 C/C++ 工具链探测（`xtask native`）](task/010-native-toolchain.md) | done | [005](task/005-tool-provision.md) |
| 011 | [crate 结构优化、CMake/Ninja 并列工具与 Windows `clang-cl` 手动选择](task/011-build-tools-and-clang-cl.md) | done | [010](task/010-native-toolchain.md) |
| 012 | [`yuki-platform` 平台模块拆分（`crash` 与 `sdk`）](task/012-platform-module-split.md) | done | [011](task/011-build-tools-and-clang-cl.md) |
| 013 | [原生工具链探测、构建与 CI 优化](task/013-native-review.md) | done | [012](task/012-platform-module-split.md) |
| 014 | [Windows `publish_without_replace` 长路径扩展前缀修复](task/014-windows-long-path-publish.md) | in_progress | [002](task/002-platform-contracts.md) |
| 015 | [跨仓 CI 缓存 Action 增强与增量工具链支持](task/015-ci-cache-actions-and-tidy-scope.md) | done | [005](task/005-tool-provision.md), [008](task/008-cmakelang.md), [013](task/013-native-review.md) |
| 016 | [依赖更新与 Rust 1.101.0](task/016-rust-101.md) | done | 无 |
| 017 | [进程生命周期与有界输出](task/017-process-lifecycle.md) | done | [016](task/016-rust-101.md) |
| 018 | [通用性能测量库](task/018-yuki-perf.md) | done | 无 |

新任务沿用[任务模板](task/_template.md)，按[验证与评审](standards/validation-and-review.md)记录证据。
