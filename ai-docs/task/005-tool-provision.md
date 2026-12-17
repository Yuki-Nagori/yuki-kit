# 005 · 通用工具准备与缓存

- 状态：done
- 依赖：[004](004-ci-miri.md)
- 创建 / 更新：2026-12-18 / 2026-12-18

## 目标与范围

在 [yuki-xtask](../architecture/yuki-xtask.md) 提供按需准备、独立缓存标识和完成通知、Miri 隔离、可选编译缓存及统计。本仓 CLI 和 CI 用作验证。只接收通用工具规格与选测信号，禁止产品路径、任务名和 SDK 清单进入共享层。保持既有入口与最小默认依赖。

## 实施与验收

- [x] 冷暖准备、未选择跳过、失败中止、不完整缓存修复、每组完成即可保存。
- [x] 分离 LLVM、Qt、Cargo 工具、Miri 与编译对象标识。独立 nightly 准备和执行保持同一环境。
- [x] 可选 ccache、sccache 配置和统计，显式开关与默认关闭分别验证。
- [x] 核对消费仓可用接口、文档、单 feature、完整质量与独立评审。

## 本仓验证范围

PR 和本地默认检查使用替身命令和离线夹具。每周定时任务在三平台全量质量检查之外，自动运行独立的 LLVM、Qt 真实工具和链接测试，保留手动单独触发。使用最小独立夹具和共享库公开命令，不引入产品配置。独立的 GoogleTest 与 GoogleMock SDK 流程保持原状。

## 验证与评审

2026-12-18，本机 macOS arm64，Rust 1.100.1、nightly-2026-11-19。消费仓从路径依赖编译文档示例，独立输入得到空准备计划，未触发缓存回调。检查四种 `--cache-info` 的目录与键。临时消费仓通过独立套接字验证 sccache 0.20.1，3 次编译请求中 1 次 C++ 命中，2 次未命中，无失败。ccache 未安装，使用进程替身覆盖两种后端的统计、缺失和错误。

- `cargo test-plan`、`cargo verify-changed`、`cargo quality`、单 feature 脚本、全 feature rustdoc、actionlint 和空白检查通过。并发切换 xtask 的 feature 曾使 Qt 版本查询拿到默认二进制，错开构建后复验通过。依赖审计四项通过，保留既有许可和重复版本警告。
- 将本机已有的固定 nightly 复制到独立 rustup 目录，运行 `cargo provision --miri` 和 `cargo ub-check --isolated --quick` 通过 147 项。未测远端缓存传输或全新 nightly 下载。未推送、未触发 Actions、未在 Windows 和 Linux 宿主执行。
- 实施按隔离、制品、编译缓存和命令替身分工。两名只读代理检查工具准备、分层、缓存发布、测试和隔离。修复了覆盖率与同名 Cargo 工具重复通知、制品截断仍命中、可选 CLI 帮助、缺少 rust-src 未拒绝、sccache 增量编译和统计缺测。已验证单开 compiler-cache 的 Clippy 与诊断测试。
- 首次终审发现前序制品检查遗漏的隔离 Miri 文件访问。新增缓存夹具和原有 LLVM 目录夹具仅在普通测试中操作文件，Miri 仍执行清单和身份校验。实施、分领域、终审子代理的模型及推理强度无法独立确认，记为未知。
- 完整 `cargo ub-check` 通过 147 项。固定 nightly 为 yuki-xtask 开启 llvm、qt、cpp-tools、qt-tools、compiler-cache 运行 Miri 库测试，通过 53 项。
- macOS 上使用 Homebrew LLVM 23.1.7 和 Qt 6.12.1 构建临时 QML 工程。周检的 `real_cpp_and_qt` 入口通过 clang-format、qmlformat、clang-tidy、all_qmllint 和 CTest。该工程仅链接 Qt Qml，未验证 CI 固定归档和完整模块链接。
- 周检复核发现比较安装路径无法识别重复解包，已让第二次安装指定不存在的解包器。真实检查使用明确的 LLVM 和 Qt 目录，避免意外使用系统工具。默认测试确认实测入口跳过、替身通过。针对两项测试的全 feature Clippy、格式、actionlint 和空白检查通过。最终独立复核完整差异，无未决问题。
