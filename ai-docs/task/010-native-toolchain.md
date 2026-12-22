# 010 · 系统原生 C/C++ 工具链探测（`xtask native`）

- 状态：done
- 依赖：[005](005-tool-provision.md)
- 创建 / 更新：2026-12-22 / 2026-12-22

## 目标与范围

现有 `llvm` feature 提供预编译 LLVM 22.1.7 下载与安装，但部分使用者希望直接使用宿主系统自带的 C/C++ 工具链：Windows 使用 MSVC（`cl.exe`）、Linux 使用 GCC（`gcc`/`g++`）、macOS 使用 Clang（`clang`/`clang++`）。

本任务新增与 `llvm` 并列、默认关闭的 `native` feature（不引入 `download` / `sha2` 依赖），复用 `yuki-platform/sdk-discovery`：

- `crates/yuki-platform/src/sdk.rs`：新增 `MsvcTool` 与 `msvc_tool(target)` 返回 `cl.exe` 路径与环境变量，`msvc_environment` 复用该实现并保留非 MSVC 目标返回空集合的既有契约；同时改进 `macos_sdk_path` 的非 UTF-8 原始字节保留（Unix）与空 `stderr` 错误上下文。
- `crates/yuki-xtask/src/native.rs`：新增 `NativeKind`（含 `as_str`）、`native_kind_for_os`、`NativeToolchain`（`kind`、`c_compiler`、`cxx_compiler`、`sdk_path`、`env`、`apply_env`、`to_json_value`）与 `discover()`；按宿主系统定位对应原生工具链，缺失时返回明确错误，不自动回退到 LLVM 或触发安装。
- `crates/yuki-xtask/src/provision.rs`：新增 `Tool::Native`（无独立归档缓存，`cache` 与 `cached` 均为 `None`，`path` 返回 C 编译器路径）。
- `crates/xtask/src/main.rs` 与 `crates/xtask/src/provision.rs`：新增 `xtask native [--json]` 子命令和 `xtask provision --native` 参数；默认输出 `key=value`，`--json` 输出包含 `env` 的 JSON。
- 同步 `Cargo.toml`（`yuki-xtask`、`xtask`）、`.cargo/check-features.sh`、`README.md`、`crates/yuki-platform/src/lib.rs` 及 `ai-docs/architecture/{yuki-platform,yuki-xtask,xtask}.md`。

不包含 Ninja / CMake 制品管理，不执行编译器下载或安装，不在本分支运行依赖外部 LLVM / Qt 安装的实测。

## 实施与验收

- [x] `yuki-platform::sdk::{MsvcTool, msvc_tool}` 保留 `msvc_environment` 既有契约并覆盖非 MSVC 目标与非 Windows 错误路径。
- [x] `yuki-xtask` 新增 `native = ["yuki-platform/sdk-discovery"]`，Linux/macOS 零新增外部依赖，不引入 `download`/`sha2`。
- [x] `yuki_xtask::native::discover()` 支持 Windows MSVC、Linux GCC/G++、macOS Clang/Clang++ + macOS SDK，保留非 UTF-8 路径，拒绝缺失工具或未知参数。
- [x] `Tool::Native` 接入 `Provision` 与 `xtask provision --native`；`xtask native [--json]` 输出一致且对非 UTF-8 的 JSON 编码显式报错。
- [x] 单元测试覆盖宿主映射、`PATH` 查找（空文件/可执行位、空项跳过、缺失报错、符号链接跟随与悬空拒绝）、相对路径与重复 `PATH` 覆盖、`xcrun` 输出解析与失败路径、`apply_env`、JSON 序列化及 CLI 端到端行为。
- [x] 同步 README、rustdoc 与架构文档，记录实际验证命令（未运行依赖本地 LLVM/Qt 的实测）与独立评审结果。

## 验证与评审

| 日期 | 环境与命令 | 结果 |
| --- | --- | --- |
| 2026-12-22 | macOS，`cargo run --locked -p xtask --features native -- native` 与 `--json` | 通过（探测到 Xcode `clang`/`clang++` 与 `MacOSX27.3.sdk`） |
| 2026-12-22 | macOS，`cargo tree --locked -p yuki-xtask --no-default-features --features native -e features -f "{p} [{f}]"` | 通过（仅启用 `yuki-platform [default,sdk-discovery]`，无 `download`/`sha2`） |
| 2026-12-22 | macOS，`cargo fmt --all && cargo verify-changed && bash .cargo/check-features.sh yuki-platform && bash .cargo/check-features.sh yuki-xtask`（评审修复后复跑） | 通过（`yuki-xtask --all-features` 130/130 单元、3/3 ignore 未执行；`xtask` `native` 2/2 集成测试通过） |
| 2026-12-22 | macOS，`cargo fmt --all && cargo test --locked -p yuki-xtask --no-default-features --features native --lib native::tests && git diff --check`（终审低严重度润色后复跑） | 通过（7/7；未运行需要本地 LLVM/Qt 的实测） |

### 评审记录

按[独立评审流程](../standards/validation-and-review.md#独立评审流程)执行两项分领域只读检查和一次独立终审（均使用 `research` 只读子代理，宿主模型与推理强度不可确认，记为未知）：

- **分层、依赖与文档审查**：无阻断级分层/依赖违规（通过 `--target` 核对 Linux/macOS 零新增外部依赖，Windows 仅条件引入 `cc`）。提出 `Prepared.path`/`cached`/`Tool::cache` rustdoc、`yuki-platform.md` 矩阵行、`native_kind_for_os` 错误信息、README/任务 API 清单及既有 `uv`/`shlex`/`usage()` 缺口。前四项已修复；既有 `uv`/`shlex`/`usage()` 项超出本任务范围，留待后续清理。
- **接口、平台与测试审查**：无高严重度缺陷。提出 `macos_sdk_path` 非 UTF-8 原始字节保留与空 `stderr` 上下文、`resolve_msvc_compiler` 相对路径与 `PATH` 回退、`find_in_paths` 绝对路径失败继续遍历、符号链接/`xcrun` 错误/全字段非 UTF-8/`Tool::Native.cache()` 测试缺口，以及 CLI `--cache-info` 错误断言。已全部修复并复跑 `cargo verify-changed` 与 `check-features.sh`。
- **最终独立评审**：未参与实现及前序审查，检查全部 17 个暂存变更文件与 `git diff --cached --check`，无阻断/高/中严重度发现。提出 `apply_env` doc 措辞、`parse_xcrun_output` 测试 `#[cfg(any(unix, windows))]` 门控、`resolve_msvc_compiler` 绝对路径/重复 `PATH` 覆盖用例以及任务状态更新，均已修复并复验（除纯注释/单测与任务文档更新外未改生产逻辑）。

### 未覆盖限制

- 未在 Windows MSVC 或 Linux GCC 实机上运行真实工具链探测（Windows `cc` 依赖树通过锁文件解析静态核对）。
- 未运行需要本地 LLVM / Qt 的实测（`tool_integration`、`tidy_cache` 真实 Clang 用例均保持忽略）。
- 未在 Miri 下运行包含子进程/文件系统的用例（已通过 `#[cfg(not(miri))]` 隔离）。
