# 011 · crate 结构优化、CMake/Ninja 并列工具与 Windows `clang-cl` 手动选择

- 状态：done
- 依赖：[010](010-native-toolchain.md)
- 创建 / 更新：2026-12-22 / 2026-12-22

## 目标与范围

在 [010](010-native-toolchain.md) 基础上完成三项演进：

1. **架构与结构优化**：
   - 将跨模块复用的可执行文件查找逻辑（`usable_executable`、`find_in_paths`、`find_in_path_env`）收敛到 `crates/yuki-xtask/src/tools.rs`（`pub(crate)`），消除重复实现。
   - 按仓库既有约定（对照 `compile_database/tests.rs`、`directory/tests.rs`）将 `native.rs` 测试拆至 `crates/yuki-xtask/src/native/tests.rs`。
   - `native_build::ctest` 复用 `cmake_tools::ctest`，保留原有 public 签名与 feature 门控。
2. **CMake 与 Ninja 并列工具**：
   - `crates/yuki-xtask/src/cmake_tools.rs` 常驻开放（零新增依赖），保留 `#[cfg(feature = "cpp-tools")] pub fn run_cmakelang` 既有契约，新增 `find`、`find_ctest`、`configure`、`build`、`ctest` 与 `#[cfg(feature = "native")] configure_with_toolchain`（自动注入 `-DCMAKE_C_COMPILER`、`-DCMAKE_CXX_COMPILER`、macOS `-DCMAKE_OSX_SYSROOT` 与 `toolchain.apply_env`）。
   - 新增与 `cmake_tools` 并列的 `crates/yuki-xtask/src/ninja_tools.rs`（零新增外部依赖，复用内部 `command`/`tools`），提供 `find`、`version`、`build`（拒绝空目标、`-` 开头目标与 NUL 字符）、`clean`、`list_targets`、`compdb`。
3. **Windows `clang-cl` 手动选择**：
   - `NativeKind` 新增 `ClangCl`（`"clang-cl"`）并实现 `std::str::FromStr`。
   - 新增 `native::discover_with(kind: NativeKind)` 与 `native::discover_clang_cl_at(path: &Path)`；Windows 上 `clang-cl` 复用 `yuki_platform::sdk::msvc_tool` 提供的 MSVC/Windows SDK 环境，编译器优先从进程 `PATH` 或 MSVC `env` `PATH` 定位，也支持显式传入路径。
   - `xtask native` 扩展支持 `--kind <msvc|clang-cl|gcc|clang>` 与 `--clang-cl <路径>`，保持无参数默认探测与 `--json` 向后兼容。

不在本任务引入任何外部依赖，不自动下载/安装工具，不运行需要本地 LLVM 或 Qt 的实测。

## 实施与验收

- [x] `tools.rs` 收敛 `usable_executable`、`find_in_paths`、`find_in_path_env`，由 `native`、`cmake_tools`、`ninja_tools` 共享。
- [x] `native` 拆分测试到 `native/tests.rs`，支持 `NativeKind::ClangCl`、`FromStr`、`discover_with`、`discover_clang_cl_at`，覆盖跨平台拒绝路径与 `clang-cl` + MSVC env 组合逻辑。
- [x] `cmake_tools` 与 `ninja_tools` 并列可用，保留 `run_cmakelang` 与 `native_build::ctest` 兼容契约；`ninja_tools::build` 拒绝空目标、`-` 开头目标与 NUL 字符；`configure_with_toolchain` 保留非 UTF-8 路径。
- [x] `xtask native [--kind <msvc|clang-cl|gcc|clang>] [--clang-cl <路径>] [--json]` 拒绝非法/冲突/重复/前缀 `-` 参数，保持既有行为兼容。
- [x] 本机使用真实 `cmake`、`ninja`、`ctest` 与系统原生 `clang`/`clang++` 完成最小 C/C++ 工程的配置、构建、CTest 与 `targets`/`compdb`/`clean` 自检（不涉及 LLVM 或 Qt 制品）。
- [x] 同步 `README.md`、`crates/yuki-xtask/src/xtask.rs`、`ai-docs/architecture/{yuki-xtask,xtask}.md` 与评审记录，复跑验证后更新状态为 `done`。

## 验证与评审

| 日期 | 环境与命令 | 结果 |
| --- | --- | --- |
| 2026-12-22 | macOS，`cargo fmt --all && cargo verify-changed && bash .cargo/check-features.sh yuki-xtask`（首轮） | 通过 |
| 2026-12-22 | macOS，`cargo test --locked -p yuki-xtask --no-default-features --features native --test native_build_smoke -- --ignored --nocapture` | 通过（AppleClang 21.0.0 + CMake 4.5.2 + Ninja 1.13.2，1/1 CTest 通过，清理 4 个文件；无 LLVM/Qt 依赖） |
| 2026-12-22 | macOS，`cargo fmt --all && cargo verify-changed && bash .cargo/check-features.sh yuki-xtask`（分领域审查修复后复跑） | 通过（`yuki-xtask --all-features` 134/134 单元、3/3 忽略未跑；`xtask` `native` 2/2 通过） |
| 2026-12-22 | macOS，`cargo fmt --all && cargo test --locked -p yuki-xtask --no-default-features --features native --lib native::tests && git diff HEAD --check`（终审低严重度修复后复跑） | 通过（8/8，零空白问题） |

### 评审记录

按[独立评审流程](../standards/validation-and-review.md#独立评审流程)执行两项分领域只读检查和一次独立终审（均使用 `research` 只读子代理，宿主模型与推理强度不可确认，记为未知）：

- **分层、架构与文档审查**：无高严重度缺陷，确认零新增外部依赖且 `native` 不引入 `download`/`sha2`。提出库层错误信息泄露 `--clang-cl`、`xtask.rs` 根文档过期、`ninja_tools` 依赖描述不准确、`yuki-xtask.md` 段落归属与 NUL 拒绝说明、以及多处 rustdoc 契约细节，已全部修复。既有 `tools.rs` 体量与 `README.md` `shlex` 说明超出本任务范围，留待后续清理。
- **接口、平台与测试审查**：无高严重度缺陷。提出 `--clang-cl --json` 吞掉后续 flag、`configure_with_toolchain` 非 UTF-8/空生成器/无 SDK 测试、`ninja_tools::version` 单测与 CLI 重复参数测试缺口，已全部修复；关于 Windows `executable_file` 扩展名检查与显式裸名自动补 `.exe`，为避免影响现有调用方与显式路径契约保持现状并记录。
- **最终独立评审**：未参与实现及前序审查，检查全部 24 个变更文件与 `git diff HEAD --check`，无阻断/高/中严重度缺陷。提出 `native/tests.rs:1` 的 `use std::fs;` 需加 `#[cfg(not(miri))]`（防止 Miri `unused_imports` 警告）以及 `discover_clang_cl_at` doc 顺序措辞，均已修复并复验（8/8）。

### 未覆盖限制

- 未在 Windows 实机验证 MSVC `cl.exe` 与 `clang-cl.exe` 探测及 CMake/Ninja 配置；Linux GCC 亦未在实机复跑。
- 未运行需要本地 LLVM / Qt 的实测（`tool_integration`、`tidy_cache` 真实 Clang 用例保持 `ignored`）。
- 未在 Miri 下实际运行 `yuki-xtask --features native`（已静态修复 `cfg(miri)` 下的 `unused_imports` 隐患）。
