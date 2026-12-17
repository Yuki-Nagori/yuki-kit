# 003 · 离线协议对照与 C++ 增量验证

- 状态：done
- 依赖：[001](001-kit-quality.md) · [#2](https://github.com/Yuki-Nagori/yuki-kit/issues/2) · [#4](https://github.com/Yuki-Nagori/yuki-kit/issues/4)
- 创建 / 更新：2026-12-18 / 2026-12-18

## 目标与范围

只在个人库补齐可独立验证的行为和性能证据。协议通过公开 API 驱动本地夹具，使用相同输入核对历史版本。工程工具验证数据库失败保留与发布语义，并以独立 CMake/Ninja 小工程观测增量构建。保持原有契约，不迁移、不改产品或默认构建选项。

## 实施与验收

- [x] 复核双协议分段、终态、回执、取消、超时、编码预算与历史压缩，比较请求和事件、错误，复测编解码。
- [x] 验证发布失败保留、无变化身份、符号链接和等长改动，复测大小库与原生构建。
- [x] 核对构建锁、作业上限和 tidy 缓存，区分独立夹具与下游验收。

## 验证与评审

在仓库根目录，macOS arm64，Rust 1.100.1。以下检查均退出 0。

- `cargo test-plan`、`cargo verify-changed`、`bash .cargo/check-features.sh`、`cargo quality`。默认与全功能回归覆盖构建树锁竞争、作业上限、显式并行度覆盖和 tidy 缓存失效。
- `YUKI_TEST_CLANGXX=/usr/bin/clang++ cargo test --locked -p yuki-xtask --features tidy-cache --lib tidy_cache::tests::real_clang_tracks_headers_and_rejects_clock_macros -- --ignored --exact` 通过，验证真实 Clang 的头依赖和时间宏。此缓存只复用 clang-tidy 检查结果。
- [对话与构建实验](../benchmark/offline-native.md)记录命令、基线、轨迹摘要及重复测量。临时夹具自动清理，基线副本和日志位于忽略的 target 目录。未改依赖、生产实现或构建默认值，无兼容例外。Windows 符号链接用例遇到系统错误 1314 时跳过，本机未验证 Windows 或 Linux。
- `cargo ub-check` 通过仓库选定的 Miri 测试，新增双协议集成测试由常规测试执行。首次 `cargo dependency-audit` 受沙箱只读锁限制，授权复跑后四类均通过，仍有重复依赖等警告。
- 独立终审核对全部 12 个文件，未发现阻塞问题。修订后再次运行增量验证，核对文档链接、索引和差异空白。
- 分领域只读检查覆盖协议行为、预算、feature、发布失败与性能测量。复核发现显式配置不能证明 Ninja 可自动触发重配置，补充只运行 Ninja 的生成头用例并重跑全部六轮，均通过。各阶段代理模型和推理强度未知。

四个 GitHub 议题按维护者要求采用本仓库验收范围。下游同步独立进行，不影响仓内完成。新增测试尚未合入主分支。
