# 013 · 原生工具链探测、构建与 CI 优化

- 状态：done
- 依赖：[012](012-platform-module-split.md)
- 创建 / 更新：2026-12-23 / 2026-12-23

## 目标与范围

落实 #15 评审。调整 yuki-platform SDK、yuki-xtask 原生模块与测试、CLI 集成测试、CI 及相关架构和规范。保持依赖边界与现有接口，按[验证与评审](../standards/validation-and-review.md)检查。

## 实施与验收

- [x] Windows 自动选择 clang-cl 在两份 PATH 后查询 VS，显式路径拒绝无效输入且不回退。拆分平台代码和失败用例。
- [x] 收拢 CMake、CTest 和 Qt 构建入口，隔离 cmakelang。
- [x] 覆盖仅 CLI 变更，减少重复探测，复用编译缓存，实测三平台及 Windows clang-cl。
- [x] 首轮 Windows CI 暴露 PATH 中 Clang 20 与 MSVC 14.52 标准库要求 Clang 22 的冲突。CI 选择兼容的预装工具或锁定归档，保留标准库编译检查和库层查找顺序。

## 验证与评审

2026-12-23 在仓库根目录、macOS 27.2.1 arm64、Rust 1.100.1 执行。

| 检查 | 结果 |
| --- | --- |
| `cargo test-plan`、`cargo verify-changed`、`cargo quality` | 五包全量通过。并行切换 xtask feature 时首次 quality 的 Qt 查询加载了错误的 CLI，单独重跑完整入口通过。 |
| `bash .cargo/check-features.sh` 分别指定 yuki-platform、yuki-xtask | 通过 |
| `cargo dependency-audit`、`actionlint .github/workflows/ci.yml`、`git diff HEAD --check` | 通过。审计保留已有重复版本和未遇到的许可证警告，依赖及锁文件无变化。 |
| `cargo test --locked -p xtask --features native --test native -- --include-ignored`、`cargo test --locked -p yuki-xtask --features native --test native_build_smoke -- --ignored` | 通过。Apple Clang 配置、构建、CTest、目标与编译数据库列举、清理成功。 |
| `cargo ub-check` | nightly-2026-11-19 全部 151 项通过 |
| [首轮 PR CI](https://github.com/Yuki-Nagori/yuki-kit/actions/runs/51105878855) | Linux、macOS 与 Windows MSVC 通过，Windows Clang 20.1.8 编译 cstdio 报 STL1000。 |
| [PR #16](https://github.com/Yuki-Nagori/yuki-kit/pull/16) 的[修正后 CI](https://github.com/Yuki-Nagori/yuki-kit/actions/runs/51107025480) | `ab60f94` 全部适用检查通过。Ubuntu 24.04、macOS 26、Windows 2025 实测通过，Windows 使用 MSVC 19.52 和 VS 内置 Clang 22.1.3 完成 C/C++ 构建与 CTest。未触发锁定归档兜底。 |

原生平台和构建模块由两名实施代理分工，互相只读检查对方的模块。分领域检查还覆盖了 CLI、CI、缓存和文档。独立终审代理检查完整差异。代理模型和推理强度均未知。终审在前序已检查的 CLI 同版本中发现默认 JSON 成功路径的覆盖遗漏，已恢复 `native --json` 并复跑 CLI。保留区分软链接及并发策略的接口。删除空的 Unix 转发层、重复 CTest 参数测试和 macOS 单独探测入口，SDK 断言迁移到 CLI。按调用点计算，macOS 的探测由 8 次减到 5 次，其他平台增加了真实验证，未测量整体耗时收益。VS 回退使用注入夹具覆盖，系统 PATH 命中时不查询 VS。

Windows CI 修正经分领域检查和独立终审。处理了 vswhere 非零退出与路径转换失败，复验 actionlint、版本边界样例、增量检查和三平台 CI。最后仅补充验收记录与索引，核对链接、状态和差异空白。
