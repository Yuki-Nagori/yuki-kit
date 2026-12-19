# 009 · 编译数据库跨平台拆词与 include 过滤

- 状态：done
- 依赖：[005](005-tool-provision.md)、[008](008-cmakelang.md)
- 创建 / 更新：2026-12-19 / 2026-12-19

## 目标与范围

Panta 在 Windows 上使用 `clang-cl` 编译数据库时，`shlex::split` 会破坏反斜杠路径。当前 Panta 在 `crates/panta-build/src/database.rs` 中临时维护了基于 `windows-sys` `CommandLineToArgvW` 的 `unsafe` 拆词以及 `exclude_include_root` 过滤逻辑，并在任务中登记了 `[待迁移到 yuki-kit]`。

本任务在 `yuki-xtask::compile_database` 中提供符合 `unsafe_code = "forbid"` 约束的跨平台实现：

- `split_command`：Windows 遵循 `CommandLineToArgvW` 引号与反斜杠规则（纯安全 Rust，无 `windows-sys` 依赖），非 Windows 复用 `shlex::split`；`tidy_cache` 一并复用该入口。
- `exclude_include_root`：拒绝未展开的 `@response` 文件和 `-Xclang <include-prefix>` 转发参数，循环外仅规范化一次目标根路径，并保守保留不可解析路径。
- 在 `crates/yuki-xtask/src/compile_database/tests.rs` 补跨平台单元测试（包含在非 Windows 宿主直接验证 Windows 拆词规则）。

不在本任务修改消费方 `panta` 的 Git `rev`；待本任务合入并产生提交 SHA 后，再在 `panta` 升级锁定提交并删除本地副本。

## 实施与验收

- [x] `yuki-xtask` 将 `shlex` 移至 `[target.'cfg(not(windows))'.dependencies]`（保持零新增外部依赖、无 `unsafe`）。
- [x] `compile_database::{split_command, exclude_include_root}` 与 `tidy_cache` 接入完成。
- [x] `split_windows_command` 在全平台单测中验证路径空格、尾随反斜杠、转义引号、`""` 退出引号态（对齐 `CommandLineToArgvW`）、空参数、NUL 字符、未闭合引号和 `argv[0]` 边界。
- [x] `exclude_include_root` 覆盖 `-I`/`-isystem`/`-imsvc`/`-iframework`/`/external:I`/`-external:I`/`-F`/`/I`、相对 `..` 与符号链接、相邻前缀隔离、响应文件拒绝、`-Xclang`/`/clang:` 转发拒绝及根路径不存在时保守保留与缺失参数校验。
- [x] 独立只读评审完成并修复全部中/低优先级发现；在 `~/yuki/yuki-kit` 复跑 `cargo verify-changed` 通过。

## 验证与评审

| 日期 | 环境与命令 | 结果 |
| --- | --- | --- |
| 2026-12-19 | macOS，`cargo fmt --all` | 通过 |
| 2026-12-19 | macOS，`cargo verify-changed`（初轮与评审修复后复跑） | 通过 |
| 2026-12-19 | 独立只读评审（`research` 子代理，未参与实现，模型未知） | 无崩毁/安全阻塞；提出 `""` 引号态契约、`-Xclang -internal-*` 与 `/clang:` 转发边界、`shlex` 限非 Windows 及回归用例缺口，均已修复并复验 |
| 2026-12-19 | GitHub Actions [PR #13](https://github.com/Yuki-Nagori/yuki-kit/pull/13) | 7/7 通过（`scope`、`check`、双 `clippy`、`test-l1`、`test-l2`、`miri`） |
| 2026-12-19 | GitHub Actions [Weekly #50458536113](https://github.com/Yuki-Nagori/yuki-kit/actions/runs/50458536113) | 仅 `test-l2 (windows-2025, yuki-xtask)` 失败：`tidy_cache::tests::preprocessing_does_not_write_build_outputs` 原用 POSIX 单引号；改用双引号并补充 Windows 反斜杠回归断言 |
