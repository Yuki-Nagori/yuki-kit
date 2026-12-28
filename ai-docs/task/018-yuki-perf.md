# 018 · 通用性能测量库

- 状态：done
- 依赖：无
- 创建 / 更新：2026-12-28 / 2026-12-28

## 目标与范围

本仓作为上游，将 [EIT 的 test-perf](https://github.com/Jack-Lab-at-EIT/yuki-kit/tree/d83244c289e729f1fa24d13dca9c578439458419/crates/test-perf) 的标准库实现、测试及通用示例迁入 `crates/yuki-perf`。沿用原作者版权与 Apache-2.0 许可。EIT 的五库基准是独立消费者，领域场景、数据和下游接入留在产品仓。按[分层规则](../standards/layering.md)独立编译，所有目标无依赖和 feature。

另按用户要求取消普通 CI 的 main 推送触发，保留 PR、每周和手动诊断，核实现有 Miri 按需策略。

## 实施与验收

- [x] 检查 CI 事件、PR 按需门禁和每周全量入口。
- [x] 保留计时、合并和批量比较接口，覆盖关闭、提前返回、展开与饱和。
- [x] 去掉时间线示例的领域依赖，验证两条路径结果一致。
- [x] 同步分层、选测、Miri、文档与锁文件，确认无反向依赖。

## CI 编译缓存补充

按追加要求参考 Caret 仓库 `d132ce4000748bc0428de87adbcb884a83373f40` 的 `.github/actions/caret-sccache/action.yml`（Copyright 2026 Caret contributors，Apache-2.0），在 `.github/actions/rust-sccache` 提供独立的本地对象快照，供本仓两层测试矩阵使用。保留已有 Cargo 依赖缓存与外部消费者的工具链开关。无产品依赖。验证键隔离、PR 只读、受信任事件保存、工具校验、冷热编译和作业范围。

追加范围包括同一基线的 `rustc-wrapper.rs`（Yuki Lu，Apache-2.0）。在上游提供可选的静态库绕过、可配置容量与分组、同池回退、隔离冷热测量和只读统计。产品包名与策略由调用方传入。完成后在 Caret 创建迁移 issue，不修改其工作树。

## 验证与评审

2026-12-28 在本仓根目录、macOS aarch64、Rust 1.101.0 执行。下表命令均退出 0。

| 验证 | 结果 |
| --- | --- |
| `cargo test-plan`、`cargo verify-changed`、`cargo quality` | 全量六包，默认与指定全 feature、格式、分层、Clippy、hooks 通过。 |
| `cargo ub-check` | nightly-2026-11-19 完整尺寸通过，含性能库 8 项。CLI 回归覆盖仅改 xtask 跳过、仅改性能库触发、全量回退。 |
| `cargo metadata --offline --format-version 1`、`cargo tree --locked -p yuki-perf -e features`、`cargo dependency-audit` | 性能库无依赖。沙箱外取得公告库锁后四项通过，既有重复版本警告保留。 |
| `cargo +1.100.0 test --locked --offline -p yuki-perf`、[三个 release 示例](../architecture/yuki-perf.md) | MSRV 下 8 个单测、1 个文档测试通过。当前工具链运行示例均成功。 |
| `actionlint .github/workflows/ci.yml .github/workflows/weekly.yml`、`bash .github/actions/rust-sccache/test.sh`、ShellCheck、包装器 rustfmt | PR 入口与每周调用保留，main push 移除，快照策略与包装器测试通过。 |
| sccache 0.23.0 本机实测 | 通过 Action 的 macOS 归档校验，独立端口，两个空 target 分别执行 `cargo build --locked --offline -p yuki-perf`，中间停止服务。首次 1 次未命中，第二次 1 次命中。未测远端存取、Linux 和 Windows 执行，不据此推断 CI 加速。 |

- 示例与包装器由实施子代理负责。性能库分领域检查核对来源、接口、示例、测试和依赖，无发现。CI 分领域检查发现命中摘要引用旧步骤、Git 失败被 echo 掩盖、池名前缀重叠和负向断言可能掩盖错误。均已修复，增加隔离回归并复跑脚本和静态检查。各子代理模型及推理强度均未知。
- [Caret #318](https://github.com/VibeSTEM/caret/issues/318) 已创建，等待上游合入后由下游锁定 SHA 并清理重复实现。未修改下游工作树。编译与验证产物位于忽略目录或临时目录。
- 独立终审覆盖完整差异与新增文件，确认前述四项修复有效，无新增发现。已核对链接、锚点、任务索引、差异空白、工作流事件与两层接线。通过 `gh release view` 比对 [v0.23.0](https://github.com/mozilla/sccache/releases/tag/v0.23.0) 的三平台发布摘要，均一致。

## 合并前优化

按追加要求进一步缩小普通 PR 的 Miri 范围。使用已有 CI 包并集（含消费者），由同一份目标清单决定作业门禁和执行范围。全量计划、每周任务和默认本地入口仍覆盖全部目标。验收单库、含消费者、平台独立配置、无效输入、快速模式与全量回退，完成分领域检查、独立终审和 PR 检查后 squash 合并。

- 同环境复跑 `cargo test-plan`、`cargo verify-changed`、`cargo quality`、`cargo dependency-audit`、完整 `cargo ub-check` 均退出 0。`cargo ub-check --quick --packages=…` 实测三组计划，性能库 8 项，Agent 与协议库 59 项，平台及工具库含崩溃集成测试 93 项，均通过。仅改 CLI 的计划输出 `miri=false`。
- 分领域复核通过，按建议补充平台专属 MIRIFLAGS 断言。独立终审再次检查全部差异、拒绝路径、选测和平台隔离，无新增发现。子代理模型和推理强度未知。缓存脚本、CLI 及文档已同步，删除重复的 Miri 目标清单，无兼容例外。

## 注释复核

按用户要求，迁移仓库、版本和改动经过集中在本任务。整理性能库、示例和缓存 Action 的注释，保留原有版权与署名，明确守卫生命周期、批次统计口径及测量边界。只调整说明文字，核对非注释内容、文档测试、格式与链接。

复核确认可执行内容不变，独立终审无新增发现。严格 rustdoc 构建发现 `bench` 同名歧义，已用函数链接消歧。相同环境下增量验证、性能库单测与文档测试、`RUSTDOCFLAGS='-D warnings' cargo doc --no-deps --locked -p yuki-perf`、格式、缓存脚本和 actionlint 均通过。

按后续要求移除编译缓存 Action 和包装器的文件头署名与许可注释，源码仅保留行为说明。来源和许可信息见本任务的 CI 编译缓存记录。

再次核对非注释内容一致，独立终审、增量验证、包装器测试、rustfmt 和 actionlint 通过。
