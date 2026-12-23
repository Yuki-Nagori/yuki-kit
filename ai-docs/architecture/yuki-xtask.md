# 工程工具库 · yuki-xtask

`yuki-xtask` 提供可复用的 Cargo 工作区、子进程与工具供给能力。调用方维护自己的 Cargo 别名、校验规则和原生构建集成。

## Cargo 工作区契约

| 能力 | `yuki-xtask` |
| --- | --- |
| Cargo 元数据 | 接收显式工作区目录，读取锁定的 Cargo 元数据，解析工作区成员、清单、target 源路径和声明依赖。保留真实包名、重命名、来源、依赖类别、可选性和目标条件 |
| Rust 分层 | 应用调用方传入的成员、允许边和外部依赖规则。按真实包名检查普通、构建、开发、可选和目标特定依赖，外部禁止规则覆盖未登记的依赖 |
| 反向依赖闭包 | 从工作区成员及其声明依赖计算传递消费者，包含起始包，结果顺序稳定 |

`test_scope::split_l1_l2` 根据反向依赖图拆出直接包与其余传递消费者。两者互斥，`ChangePlan::packages` 保留并集。CI 的空输入、强制全量和无法分类路径使 L1 为空，L2 包含所有成员。`write_ci_plan` 使用锁定图，`write_github_outputs` 和 `to_json` 可输出计划。按包执行用 `run_clippy_locked`、`run_rust_tests_locked`，由调用方指定需要追加全 feature 验证的包。

`test_scope::with_prepared_changes` 在一次调用中收集 Git 路径、读取一次 `cargo metadata --locked --all-features`，将 `PreparedChanges` 借给各选择器。已有这些输入时可直接用 `PreparedChanges::new`。分层检查可借用同一份成员和解析图。`PathIndex::owners` 分别返回精确匹配 target 的全部包名和最深目录所属包名，选测按原规则合并，其他调用方自行决定优先级。下次调用重新采集。

Git 变更路径用 `test_scope::parse_git_paths` 分隔 NUL 字节。非 UTF-8 条目映射为 `NON_UTF8_PATH`，保留其他路径并触发全量选测。Git 命令失败仍返回错误。CI 对比两个提交对象时可直接调用 `test_scope::collect_diff_paths(project, base, head)`。

成员资格使用 Cargo 包 ID。本地声明依赖通过真实包名和路径匹配工作区成员。增量选测合并完整的锁定解析图，以包 ID 识别经 Cargo patch 解析成本地成员的依赖，保守覆盖 target、build、dev 与可选依赖。无法可靠解析元数据时返回带上下文的错误，由调用者决定中止或扩大范围，防止生成看似成功的空计划。

工作区工具复用 `yuki-platform` 的宿主命名与进程退出语义，使用 `serde_json` 读取 Cargo 元数据。kit 用自己的 `xtask` 执行检查和安装 hooks。

## 跨仓工程工具

| 能力 | kit 的接口 | 消费仓职责 |
| --- | --- | --- |
| 命令执行 | `command::run_named` 透传，`command::output_named` 捕获原始输出；非零退出保留 `Failure` 与退出码 | 组装 `Command`，选择运行目录、环境、透传参数和诊断标签。 |
| 文件集替换 | `directory::replace_directory_with_files` 按父目录锁定写者，暂存、备份并切换整个目录。切换失败尝试回退，恢复失败报告备份路径 | 提供单层文件集合，保持父目录及祖先稳定，保留 `.yuki-xtask-locks` 与 `.yuki-download-locks` 两个锁目录。读者可能观察到两次重命名之间的间隙。 |
| 目录安装 | `tools::install_directory_in` 在缓存根内锁定工具、暂存完整目录并发布已标记结果 | 决定制品版本和标识，在安装闭包中选择下载、校验、解包和裁剪方式。 |
| 编译数据库 | `compile_database` 读写 JSON，解析源码路径与编译器路径，支持 `arguments` 和常用的带引号命令形式 | 合并 CMake/CXX 记录，选择仓库自有翻译单元并核对工具链。 |
| CMake 与 Ninja 工具 | `cmake_tools` 与 `ninja_tools` 并列常驻开放（零新增外部依赖）：`cmake_tools` 提供 `find`、`find_ctest`、`configure`、`build`、`ctest`（`native` 启用时另有 `configure_with_toolchain`，`cpp-tools` 启用时保留 `run_cmakelang`）；`ninja_tools` 提供 `find`、`version`、`build`（拒绝空目标、`-` 开头目标与 NUL 字符）、`clean`、`list_targets`、`compdb`。`native_build::ctest` 复用 `cmake_tools::ctest`。 | 选择生成器、构建目录、目标、并行度与执行时机。 |

LLVM、Qt 和 uv 分别由 `llvm`、`qt`、`uv` feature 启用官方制品目录。默认构建不选择制品。`download` feature 只提供通用下载与 SHA-256 校验；调用方显式选择制品并调用安装。LLVM 解包、Qt 组件和部署方式各自按使用场景确定。

默认布局使用 `tools::install_directory_checked_in` 检查缓存内容。已有布局可用 `install_directory_checked_at` 指定可信的工具根和锁根，分别按 `name/identity` 和 `name.lock` 寻址。所有写者须共用同一把锁和校验规则。仅当 `.complete` 内容等于制品标识且只读校验通过时才无锁返回。未命中先持锁复查，暂存内容通过校验后才写标记并替换旧目录。锁目录与各工具子目录须保持隔离。

下载先校验已有文件，未命中时在目标父目录的 `.yuki-download-locks/` 下按文件名加锁，持锁后复查。等待和下载共用超时预算。校验成功才替换目标，失败清理暂存。锁文件长期保留，避免竞争者锁住不同的文件。此目录名为保留名，不能用于新下载的文件。

## 诊断与验证

[`diagnostics`](../../crates/yuki-xtask/src/diagnostics.rs) 调度 Miri、依赖审计和覆盖率。覆盖率按生产入口与文件路径排除独立测试及构建入口，内联测试计入。共享源码只计一次，优先归属最深成员目录，外置入口按元数据中的首个声明者归属。缺失、矛盾或溢出的计数会中止汇总，保留上次有效摘要。

库测试运行 `cargo test --locked -p yuki-xtask --all-features`。工作区命令、hooks 和制品安装参数由 [xtask](xtask.md) 定义。

## 消费仓 CI 选测与 Miri

消费仓的 xtask 通过 [CiPolicy](../../crates/yuki-xtask/src/test_scope.rs) 配置独立检查与 Miri 包。以下示例运行在消费仓根目录，`base` 由调用方解析，输出供 CI 读取。使用显式 Git 基线，Git 或元数据错误向上传递。

```rust
use yuki_xtask::{Result, paths::Project, test_scope::{self, CiPolicy}};

fn plan(project: &Project, base: &str, full: bool) -> Result {
    let policy = CiPolicy {
        independent_paths: &["dist/", ".github/workflows/dist.yml"],
        miri_packages: &["engine"],
    };
    let paths = test_scope::collect_changed_paths(project, Some(base))?;
    policy.write_ci_plan(project, &paths, full, std::io::stdout().lock())?;
    Ok(())
}
```

- 目录规则以 `/` 结尾，文件精确匹配，不解析通配符。独立检查必须覆盖这些输入。默认不排除路径。根清单、锁文件、工具链、deny.toml、.cargo/、.github/actions/ 和 .githooks/ 受保护，不接受独立路径或原生目录分流。`plan` 仅在非空差异完全独立时返回 `None`，此时不读取 Cargo 元数据。强制全量和空差异优先回退。
- `write_ci_plan` 保留原始 `changed_files` 和包矩阵，增加 `rust` 和 `miri`。只涉及文档和独立输入时两者关闭。全量时两者开启。增量时 Miri 包列表与 L1、L2 并集求交，空列表表示任意受影响包。列出额外集成测试的包。旧的自由函数保留原有输出字段，根包工作区内的共享构建输入同样回退全量。
- PR 调用 `diagnostics::MiriMode::Quick.run(project, &spec)`。手动与周检用 `Full`。自定义目标用相同模式的 `command(project)` 构造命令。旧的 `miri` 和 `miri_command` 使用 Full，清除继承的尺寸开关。Quick 为子进程设置 `YUKI_MIRI_SMALL=1`。消费仓须在 `cfg(all(test, miri))` 下通过 `option_env!` 读取开关，按比例缩小夹具和对应边界，保留所有断言。[协议示例](../../crates/yuki-agent-providers/src/lib.rs)展示这种约定。未接入开关的测试保持原样。
- `diagnostics::dependency_audit` 直接报告本地工具命中、安装和审计耗时。恢复成品缓存时还可记录 [cargo-tool-cache](../../.github/actions/cargo-tool-cache/action.yml) 的 `cache-hit`。每次都重新执行四项审计。

## 按需准备与编译缓存

消费仓把检查计划转换为布尔条件，传给 [`Provision`](../../crates/yuki-xtask/src/provision.rs)。空计划不探测工具、不创建缓存。下例中的 `audit`、`miri` 和 `coverage` 由调用方提供，Miri 可直接使用 `policy.needs_miri(plan)`。恢复和保存函数由消费仓接入自己的 CI。

```rust
use yuki_xtask::{
    Result, diagnostics::MiriHome, paths::Project,
    provision::{Cache, Provision, Tool}, tools::CARGO_DENY,
};

fn prepare(
    project: &Project, audit: bool, miri: bool, coverage: bool,
    mut restore: impl FnMut(&Cache) -> Result,
    mut save: impl FnMut(&Cache) -> Result,
) -> Result {
    let plan = Provision::new(project)
        .when(audit, Tool::Cargo(CARGO_DENY))
        .when(miri, Tool::Miri(MiriHome::Isolated))
        .when(coverage, Tool::Coverage);
    for tool in plan.tools() {
        if let Some(cache) = tool.cache(project)? {
            restore(&cache)?;
        }
    }
    plan.run_each(|item| {
        if let Some(cache) = item.cache {
            save(&cache)?;
        }
        Ok(())
    })
}
```

- `Tool::cache` 只计算键和目录。Cargo 工具使用宿主、包、可执行文件和锁定版本。自定义工具传入 `tools::CargoTool`。覆盖率会合并重复的 cargo-llvm-cov，并检查当前 Rust 的 llvm-tools。组件不归入 Cargo 工具缓存。
- 启用 `llvm` 或 `qt` 后，可追加 `.when(cpp, Tool::Llvm)` 或 `.when(qt, Tool::Qt)`。两者按版本、宿主和归档清单独立恢复。可用 `llvm_extractor` 和 `qt_extractor` 分别指定 Windows 7-Zip 和 CMake。
- Windows 选择 `clang-cl` 时依次查找进程 PATH、MSVC 环境 PATH 和 VS 内置 LLVM。显式指定的文件须为非空的 .exe，裸文件名仅搜索两份 PATH，指定失败直接报错。同一构建流程复用探测结果，配置和构建子进程均需注入工具链环境。
- 启用 `native` 后，可调用 `native::discover()`、`native::discover_with(kind)`、`native::discover_clang_cl_at(path)` 或追加 `.when(native, Tool::Native)` 探测或手动选择宿主原生 C/C++ 工具链（Windows 支持 `msvc` 的 `cl.exe` 与 `clang-cl`，均复用 MSVC Build Tools / Windows SDK 环境；Linux 为 `PATH` 中的 `gcc`/`g++`；macOS 为 `xcrun` 中的 `clang`/`clang++` 与 SDK）。该开关启用 `yuki-platform/sdk-discovery`，不引入 `download`，不下载或安装编译器，缺失时直接报错而不回退到 LLVM。`Tool::Native` 无独立归档缓存（`cache` 与 `cached` 均为 `None`）。
- `run()` 汇总成功结果，`run_each` 每项成功就通知，准备或回调失败即停止。用 `Prepared.path` 获取工具入口、原生安装根或系统原生 C 编译器路径。记录 `cached` 和 `elapsed` 区分本地复用与准备时间；`Miri` 与 `Tool::Native` 的 `cached` 为 `None`。调用方负责限制可信缓存来源、写入权限和精确命中跳过上传，必要时给键追加镜像或 ABI 标识。安装标记与文件检查无法验证不可信缓存。
- `MiriHome::Isolated.run(project, mode, &spec)` 使用独立的 `.toolchain/miri/rustup`，仅归档这个目录。`.toolchain/miri/sysroot` 和 `target/miri-isolated` 在执行时生成。若组件清单完整但源码或入口残缺，准备失败，须更换损坏的缓存。共享模式沿用用户工具链，不导出缓存。

开启 [`compiler-cache`](../../crates/yuki-xtask/src/compiler_cache.rs) 后自行提供 `CompilerCache` 的后端、程序路径、绝对缓存目录和可选大小。对首次 CMake 配置、构建和 Cargo 命令分别调用 `configure(&mut command)`，执行后用 `stats()?` 读取原始统计。ccache 按编译器内容校验，sccache 还设置 Rust 包装器并关闭增量编译。使用独立 runner 或独立服务端，避免复用其他目录的 sccache 进程。

对象缓存用 `CacheKeys::new(backend, host, fingerprint, run, attempt)` 生成恢复前缀与本次唯一保存键。指纹应覆盖工具链、SDK、目标和构建配置。可信构建成功后保存对象，工具准备与对象缓存分开管理。

## Python 工具与 uv

开启 `uv` feature 后，`Tool::Uv` 准备 [uv 官方制品](../../crates/yuki-xtask/src/assets/uv.rs)。默认工具根为 `project.cache().join("tools")`。缓存只包含 `uv/<版本>-<SHA256>` 下的已验证安装。自定义根可以直接传给 `assets::uv::install`，命中时检查完成标记与唯一可执行文件，缺失时持锁下载、验证摘要并解包。

[python_tools::command](../../crates/yuki-xtask/src/python_tools.rs) 接收项目、工具根、消费仓指定的完整 CPython 版本和工具名。返回的命令可追加参数后同步执行。仅使用 `uv run --locked --exact --managed-python --no-build` 和虚拟环境中的可执行文件。消费仓使用 uv 管理项目，维护 `pyproject.toml`、`uv.lock`，按项目隔离工具根。缓存 Python 环境时另计入解释器版本、锁文件、项目配置与 uv 制品身份。

## 可选 C++ 与 Qt 检查

消费仓按需开启 `cpp-tools`（clang_format、clang_tidy、cmake_tools::run_cmakelang）或 `qt-tools`（qmlformat、qmllint），也可用 `features = ["cpp-tools", "qt-tools"]` 同时开启。两者共用 `native_build::ctest`、`test_scope::NativePolicy` 和根级 `FormatMode`。选测描述受影响的文件类型，输出字段不随编译开关变化。下游按需调度已接入的工具。在上述示例中用下面的调用替换 `policy.write_ci_plan(...)`。两个开关都不引入下载依赖。只在需要安装制品时另选 `llvm` 或 `qt`。

cmakelang 0.6.13 在处理 `install(RUNTIME_DEPENDENCY_SET ...)` 时缺少对应语法。[cmake_tools::run_cmakelang](../../crates/yuki-xtask/src/cmake_tools.rs) 对这种脚本单独接收一份共用配置。调用方提供已经设置工作目录与检查或写入选项的命令、基础配置路径、文件列表及同步执行函数。函数为这次调用追加临时 JSON 语法文件，保留基础格式规则，在回调结束时清理，失败向上传递。该规则会替换文件中所有 install 的解析，混用未列出的子语法时须先补规则。普通脚本传 None，继续自动发现原有配置。

```rust
let native = yuki_xtask::test_scope::NativePolicy {
    roots: &["desktop/", "view/"],
    bridge_packages: &["engine"],
};
native.write_ci_plan(&policy, project, &paths, full, std::io::stdout().lock())?;
```

[NativePolicy](../../crates/yuki-xtask/src/test_scope/native.rs) 只分流显式目录下不参与 Cargo 构建的原生文件。不要把这些目录再放进 `independent_paths`，后者优先跳过。把 Rust 绑定、生成器、构建脚本所在包列入 `bridge_packages`。保留 Rust 输出并追加以下信号。

| 输入 | 启用的原生检查 |
| --- | --- |
| C/C++、Objective-C 或 Objective-C++ 实现文件 | `native`、`cpp` |
| QML、qmldir、QML 类型或脚本 | `native`、`qml` |
| 头文件、CMake、桥接包或全量回退 | `native`、`cpp`、`cmake`、`qml`、`native_full` |

未知输入保留 Rust 归属检查。独立原生目录内未知的非文档文件扩大原生检查。消费仓根据自己的构建图决定测试组和运行时依赖，可组合 [native-test-scope](#native-分层选测)。

[cpp_tools](../../crates/yuki-xtask/src/cpp_tools.rs) 和 [qt_tools](../../crates/yuki-xtask/src/qt_tools.rs) 接收显式可执行文件路径。用 `clang_format`、`qmlformat` 的 `FormatMode::Check` 检查，`Write` 原地改写。空列表跳过。QML 检查按 UTF-8 比较，忽略 CRLF 与 LF 差异。`clang_tidy` 使用已有编译数据库，调用方配置检查规则，可配合 `tidy-cache`。`qmllint` 通过 CMake 构建 Qt 生成的 `all_qmllint` 目标，`ctest` 拒绝空测试集。这三个命令由调用方配置环境后交给 `command::run`。混合路径和回退示例见[选测集成测试](../../crates/yuki-xtask/tests/ci_policy.rs)。

## Native 分层选测

可选 feature `native-test-scope` 独立于 Qt 下载与工具链安装。产品从配置后的构建图导出 UTF-8 TSV，每行分别为 `module 名称`、`edge 提供方 消费方` 或 `test 模块 组名`，字段以单个制表符分隔。产品负责完整性、运行时边和测试组到执行器的映射。每个模块至少关联一个组。组名必须唯一标识一组可独立执行的测试，多模块可共享同组。

`native_test_scope::Graph::select` 将生产输入及测试专用输入映射到 L1，生产输入的消费者和跨域下游输入及其消费者映射到 L2。测试专用输入不传播，重复组优先放入 L1。清单不合法或输入未知时调用方应全量回退或明确失败。空输入返回空计划，空 diff 的策略由产品决定。

`Selection::from_manifest` 接收 TSV 与包含 `direct`、`tests_only`、`downstream` 数组的 JSON 对象。三组全空输入无效。将计划结果传给 `native_test_scope::run`，仅计划错误可通过 `Runner::fallback` 选择全量回退。有效计划的空层跳过。每个非空层构建后重新发现，按清单中的实际位置从 1 编号，保留同组所有测试。产品提供组识别、命令、环境和 lint。发现非零退出、清单损坏、缺组、构建或执行失败均终止。

## 跨目录使用编译数据库

原处读取用 `compile_database::read`。合并前对每个输入调用 `read_bound`，再按顺序追加和写出。相对工作目录以数据库入口所在目录为基准，保留 Unix 链接及其后的 `..`。裸工具名仍由调用方查找。通用读取保留同源多配置，源筛选、去重及工具链策略归产品。

[`compile_database::write`](../../crates/yuki-xtask/src/compile_database.rs) 只对字节完全一致的普通文件跳过发布，保留文件身份与修改时间。内容变化时先暂存完整 JSON，再重命名替换。既有符号链接不参与短路，失败时保留旧数据库。

## 文件集发布中断

[`directory::sync_directory_with_files`](../../crates/yuki-xtask/src/directory.rs) 在恢复未决事务后核对文件集合和内容，完全一致时保留已有文件。`replace_directory_with_files` 始终执行替换。

所有写者共用稳定父目录和可信的 `.yuki-xtask-locks`。按父目录加锁后，在 `directory-v1/<目标名>` 中检查登记的名称与新旧目录身份。Unix 核对设备和 inode，Windows 用创建时间辅助判断，要求合作写者独占事务路径。旧树已移走且暂存树仍在时先恢复旧树。新树已就位且暂存树已移走时清理备份。归属不清时保留并报告路径，旧版同名近似备份不自动处理。登记前进程退出可能留下未登记的候选目录。读者仍可能看到切换空档，不承诺断电持久性。

## Git 依赖升级

`test_scope::git_dependency_consumers` 接受完整 Cargo 解析结果、Git URL、更新前后完整提交和非构建路径判定。调用方先确认只有版本替换，包的源码按各自的 src 目录隔离，并确保变更期间依赖声明不变。函数在 Cargo 的现有检出中比较 Git 对象，按包清单目录匹配 Rust 源码，沿解析边穿过外部依赖，遇到工作区成员即停止。调用方再从这些入口计算本地消费者闭包，并叠加产品改动。缺失对象、构建边界、未知文件、空结果等返回 None，调用者须保守扩大范围。测试使用真实 Git 临时仓库，不在 Miri 执行子进程。

## 原生构建与增量静态检查

`native_build::lock_build_tree` 互斥写入同一个可信构建目录。所有入口必须遵循同一协议，持锁期间保持目录和锁文件稳定。调用方在配置、生成和构建期间持有返回值，并在等待其他可能获取该锁的工具前释放。`bounded_jobs` 按调用方上限、可用 CPU 和请求值计算正整数，非法输入回退到 1。`command::parallel_jobs` 用于允许环境变量覆盖默认上限的外部调度，正整数覆盖值优先。并行资源、跨进程隔离与具体测试命令由消费方决定。

可选 `tidy-cache` feature 启用 `tidy_cache::TidyCache`，复用 `download` 的 SHA-256 和锁定的 shlex 2.0.1（MIT 或 Apache-2.0）解析 POSIX 参数。仅适用于本地可信的 Clang 编译记录及无隐式驱动配置的固定 LLVM 安装。预处理参数剥离仅产生目标/依赖文件输出的选项（`-c`、`-o`、`-MD`、`-MMD`、`-MP`、`-MG`、`-MF`、`-MT`、`-MQ`）以适配 CMake+Ninja 编译数据库，同时继续拒绝 `-Wp,` / `-Wa,` / `-Wl,`、响应文件、PCH 和插件参数。预处理器与检查工具须使用相同前端和资源，独立更新的运行时库要计入策略。调用方提供工具路径和包含检查选项、外部配置和环境差异的策略标识，确保扫描只读且使用相同的编译数据库和环境。工具或数据库更新后重新创建缓存实例。Windows、不可重放的选项和异常预处理均回退到实际检查。

每个源路径只保留最近一次稳定成功的摘要。输入覆盖工具内容、策略、编译记录、源路径祖先的 .clang-tidy、保留包含及注释的重写结果和宏展开文本。源文件与生成头需在检查时保持稳定。缓存命中仍需执行预处理。输出异常、动态时钟宏诊断、记录缺失或损坏时重新检查。扫描失败原样返回，检查前后摘要不一致时不更新记录。记录不作为跨机器的可信验证证据。

可在 Unix 设置绝对路径 `YUKI_TEST_CLANGXX`，运行 `cargo test --locked -p yuki-xtask --all-features --lib real_clang_tracks_headers -- --ignored`，额外验证实际 Clang 的注释变更与时钟宏回退。
