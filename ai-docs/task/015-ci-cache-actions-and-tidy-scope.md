# 015 · 跨仓 CI 缓存 Action 增强与增量工具链支持

- 状态：done
- 依赖：[005](005-tool-provision.md)、[008](008-cmakelang.md)、[013](013-native-review.md)
- 创建 / 更新：2026-12-23 / 2026-12-23

## 目标与范围

将跨仓库复用的 CI 缓存治理、按需恢复、受控 `ccache`、Linux 宿主包安装重试与增量静态分析前置能力沉淀到 `yuki-kit`，再向 `vibestem-kit`、`caret` 传递：

1. 共享 Composite Actions（`.github/actions/`）：
   - 升级 `rust-deps-cache`：支持 `cargo-profile`（`debug`/`release`）、`tests/Cargo.toml` 锁哈希、PR 前缀回退恢复（`restore-fallback`，默认 `auto`：`pull_request` 开启、`main` 保存保持干净）、自动补齐 `target/CACHEDIR.TAG` 及 `BUILD_HASH` 非空校验。
   - 新增 `path-cache`：基于 `actions/cache@v6` 的通用单/多路径只读恢复与 `main` 受控保存 Action（支持 `~/` 与 glob 路径存在性判断），取代各仓内联缓存样板与整包工具链缓存。
   - 新增 `compiler-cache`：基于 `ccache` + 内容哈希主键（`toolchain-hash` + `sources-hash`）的编译缓存 Action，C++ 源码未变时精确命中零上传；保存前执行 `ccache --cleanup` 并校验 `files_in_cache > 0` 防止空缓存污染不可变键。
   - 新增 `linux-apt-install`：带 Debian 包名校验、索引刷新重试下载与非交互离线 `dpkg` 安装的 Ubuntu 宿主包 Action。
2. `yuki-xtask` 库（`crates/yuki-xtask/src/`）：
   - `tools.rs`：补充 `CARGO_MACHETE`、`CARGO_NEXTEST` 锁定规格，与 `cargo-tool-cache` 自动对齐。
   - `tidy_cache.rs`：`preprocess_args` 安全剥离 CMake+Ninja 的 depfile 输出参数（`-MD`/`-MMD`/`-MP`/`-MG`/`-MF`/`-MT`/`-MQ`）并放行常见只读编译选项，同时保持对 `clang-cl`、`-w`、`-Wp,`/`-Wa,`/`-Wl,`、响应文件、PCH 和插件参数的拒绝。
   - `test_scope.rs`：新增 `collect_diff_paths(project, base, head)` 供 CI `push` 与 `pull_request` 统一按 NUL 安全方式收集两提交之间的变更路径，并严格校验 ref 与 tree OID。
3. 本仓工作流与文档同步：
   - `.github/workflows/ci.yml`：`scope` 复用 `ci-check` 只读依赖缓存，`miri` 改用 `path-cache`，Linux 安装改用 `linux-apt-install`。
   - `.github/workflows/weekly.yml`：Linux Qt 依赖改用 `linux-apt-install`。
   - 同步 `ai-docs/standards/ci.md`、`ai-docs/architecture/yuki-xtask.md`、`ai-docs/task-index.md`。

## 实施与验收

- [x] `rust-deps-cache` 支持 `debug`/`release`、`tests/Cargo.toml`、`restore-fallback`、`target/CACHEDIR.TAG` 与 `BUILD_HASH` 非空校验。
- [x] `path-cache`、`compiler-cache`、`linux-apt-install` 独立可用，不依赖调用方工作区内的 `./.github/actions/` 相对引用，严格限制仅 `main` 可信事件保存且精确命中跳过上传。
- [x] `yuki-xtask::tools` 暴露 `CARGO_MACHETE`、`CARGO_NEXTEST`，且 `cargo-tool-cache` 的 `awk` 解析可提取其版本。
- [x] `yuki-xtask::tidy_cache::TidyCache` 正确剥离 `-MD`/`-MT`/`-MF` 等 CMake+Ninja 参数且继续拒绝不安全参数（含单测）。
- [x] `yuki-xtask::test_scope::collect_diff_paths` 正确返回两提交间 NUL 分隔路径并拒绝 `-`/`^` 及无效 ref（含真实 Git 临时仓库与非 UTF-8 夹具单测）。
- [x] `cargo quality`、`cargo test --locked -p yuki-xtask --all-features`、`cargo ub-check --quick`、`cargo dependency-audit` 与 YAML/`bash -n` 校验全部通过，并完成分领域只读检查及最终独立评审（待远端 PR CI 验收）。

## 验证与评审

| 日期 | 环境与命令 | 结果 |
| --- | --- | --- |
| 2026-12-23 | macOS arm64（Rust 1.100.1）：`cargo fmt --check`、`cargo test --locked -p yuki-xtask --all-features` | 通过（137 passed, 0 failed, 3 ignored + 集成测试全过） |
| 2026-12-23 | macOS arm64：`cargo quality` | 通过 |
| 2026-12-23 | macOS arm64：`cargo ub-check --quick` | 通过（`yuki-agent-core` 21、`yuki-agent-providers` 38、`yuki-xtask` 45、`yuki-platform` 46 + `crash_handler` 1，0 failed） |
| 2026-12-23 | macOS arm64：`cargo dependency-audit` | 通过（advisories/bans/licenses/sources 全部 ok） |
| 2026-12-23 | macOS arm64：YAML 语法、`bash -n` 与 `cargo-tool-cache` `awk` 解析校验 | 通过（全部 10 个 `.yml` 与 4 个工具版本解析均通过） |

### 独立评审记录

- **分领域只读检查 1（CI Actions & Cache）**：子代理角色 `CI Actions & Cache Reviewer`（模型与推理强度沿用宿主配置 / 未知），检查范围 `.github/actions/{rust-deps-cache,path-cache,compiler-cache,linux-apt-install}/action.yml` 与 `.github/workflows/{ci,weekly}.yml`。发现 6 项高优先级与 5 项中低优先级问题：`path-cache` 对 `~/` 和 glob 路径误判跳过保存、`compiler-cache` 未校验/绝对化 `directory` 且 `ccache --zero-stats` 使 `ls -A` 恒非空可能污染不可变键、`linux-apt-install` 多行包名截断与未校验包名/缺少 `--`、`timeout sudo apt-get` 权限倒置、Windows Chocolatey `ccache` PATH 未写入 `$GITHUB_PATH`、`ccache --version | head -n 1` SIGPIPE 风险、`MAX_SIZE` 正则与 `rust-deps-cache` 空 `BUILD_HASH` 防护。**裁定**：全部采纳修复并完成复验（含 Windows `\r` 剥离）。
- **分领域只读检查 2（Rust xtask & Docs）**：子代理角色 `Rust xtask & Docs Reviewer`（模型与推理强度沿用宿主配置 / 未知），检查范围 `crates/yuki-xtask/src/{tools,tidy_cache,test_scope}.rs` 与 `ai-docs/`。发现 `resolve_tree_ref` 允许 `^` 否定前缀（中风险）、`TidyCache::new` Unix 侧未拦截 `clang-cl`、`-fcoroutines` 在 Clang `-E` 产生未使用参数告警、测试注释与边界用例缺口、以及 `ci.md` 漏列 `rust-toolchain.toml`。**裁定**：全部采纳修复并补充单测复验。
- **最终独立评审**：子代理角色 `Yuki-Kit Final Independent Reviewer`（模型与推理强度沿用宿主配置 / 未知），通读全部未提交差异并在 macOS Bash 3.2.57 与 Apple Clang 21 上实测边界场景。首轮发现 1 项阻塞（`path-cache` 中 `shopt -s nullglob globstar` 在 macOS Bash 3.2 报错、默认 `IFS` 拆分含空格 glob 且缺 `dotglob`）、1 项中风险（`compiler-cache` `ccache --print-stats` 管道 `awk` 提前退出与未兜底非零退出）及 1 项单测缺口（Unix `clang-cl` 拒绝单测）。**裁定**：全部修复后复验 `cargo fmt --check`、`cargo test --locked -p yuki-xtask --all-features`（137 passed）、`cargo quality` 与全部 10 个 YAML/`/bin/bash -n` 校验通过，二轮复核给出 APPROVED，无剩余阻塞或中风险项。
- **未覆盖限制**：Windows/Linux runner 实测（含 `compiler-cache` `choco`/`cygpath` 与 `linux-apt-install` `--no-install-recommends`）由本仓 PR CI 及后续 `caret` PR CI 覆盖；`cargo ub-check --quick` 与 `cargo dependency-audit` 于首轮评审修复前运行（后续未变动 Cargo 依赖，二轮仅改 YAML 与 `tidy_cache.rs` 单测）。
