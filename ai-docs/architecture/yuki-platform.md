# 平台原语 · yuki-platform

[`yuki-platform`](../../crates/yuki-platform/src/lib.rs) 封装宿主差异，公开接口使用标准库和本库类型。系统绑定、平台条件和安全前提留在实现内部。

| 能力 | kit 的契约 | 调用方负责 |
| --- | --- | --- |
| 宿主与进程 | 当前编译目标的 OS、架构、是否使用 MSVC ABI 及可执行文件命名，后台启动、进程替换或等待、超时清理、退出码转换 | 程序选择、启动参数、停止与回收、任务状态 |
| 路径与文件 | 保留两种 Windows 设备名判断的输入语义，规范化现存目标并相对已规范化的根检查，提供可用的文件身份、权限和 macOS 文件复制 | 应用和索引路径语法、错误映射、资源布局 |
| `credentials` | 按服务和账户读取、更新和清除 Windows 凭据管理器、macOS 钥匙串或 Linux Secret Service。无文件回退 | 选择标识、后台调度、授权和保护明文。Linux 需要用户 D-Bus 会话，账户标识禁用点号，Windows 目标为 `账户.服务`，每次读取显式绑定系统后端 |
| `file-publication` | 同目录候选写入、同步与提交，支持替换或禁止覆盖 | 保持目录稳定、控制提交租约和产品回退 |
| `crash-reporting` | 安装平台崩溃处理并输出记录，保持 Unix 信号和 Windows 异常后的退出语义 | 日志目录、应用标识与调用时机 |
| `sdk-discovery` | 探测 macOS SDK/工具路径（`xcrun`）与 Windows MSVC `cl.exe` 路径及环境、VS 内置 `clang-cl.exe` 路径 | Qt 与重库的版本、下载、选择和部署 |
| 有界后台执行 | `execution::Executor` 按调用方设定的 worker 数和在途容量接收作业，支持 panic 回执和关闭后排空 | 工程读写通道、取消、状态提交与终态回执 |

## 并发与进程

`budget::ComputeBudget` 以 FIFO 顺序预约最小至最大额度，有取消源的调用用 `reserve` 在锁外定期检查取消，无取消源的调用用 `reserve_blocking` 等待通知。无取消源且队列为空时，在同一把锁下检查停用状态和可用额度，满足最低请求便直接授予，无需创建等待项。已有队首时小请求也必须排队。每个等待者有独立条件变量，归还或队首离队后仅通知额度足够的队首。将 `ComputePermit` 移交给实际负责回收的线程，销毁凭证后才归还额度。无法确认子进程退出时调用方可永久停用预算并唤醒等待者。

`process::run_with_progress` 按指定正间隔报告 PID 与耗时，回调同步执行并计入时限。两个超时入口保留继承、文件重定向或丢弃输出，禁止传入 `Stdio::piped()`，不会检查或排空管道。超时沿用进程树清理，终止失败时复查进程是否已经自行退出。

有界执行器按需启动 worker，短暂空闲时保留线程以复用，空闲超时后回收。显式关闭停止新的准入，唤醒等待中的 worker 并排空已接受作业。

`submit` 和 `submit_reported` 在工作及失败回调结束后归还容量。闭包内自行发送消息时，收件方可能仍然遇到背压。需要收到结果后立即续交的调用方可使用 `submit_with_completion`。工作正常返回或 panic 清理完成后，执行器先归还容量，再由原 worker 在锁外交付一次 `Result<T, JobPanicked>`。业务失败由 T 表达。回执可以重入提交，没有预留的空位，竞争时仍可能返回 `WouldBlock`。准入失败不产生回执。

回执占用 worker，避免在回执内同步等待同一 worker 的后续工作。外部 `close_and_wait` 拒绝新提交并等待已接受工作和回执退出。从该执行器的工作或回执中调用会返回 `WouldBlock`，不触发关闭。unwind 模式隔离回执 panic，不重试交付。

原有超时接口在 Windows 依赖 `taskkill /T`，父进程提前退出可能使系统无法定位后代。`process::wait_child` 仅借用并回收直接子进程，每轮都检查停止条件，同轮观察到的取消优先于退出。停止条件失败也触发清理，清理失败后子进程仍由调用方持有。

### 受控进程域

默认关闭的 `process-lifecycle` 在 Linux、macOS 和 Windows 提供 [spawn、ManagedChild 和 read_bounded](../../crates/yuki-platform/src/process.rs)。调用方提供可信程序绝对路径和参数，目标继承工作目录和环境，标准输入为空，未指定文件时捕获标准输出并丢弃标准错误。使用 `try_wait` 观察根进程，随后即使正常退出也调用 `finish` 停止其余成员并检查清理结果。`kill_tree` 请求强制终止，仍须 `finish`。丢弃对象只做尽力清理。

- Linux、macOS 使用同版本的独立 [yuki-supervisor](../../crates/yuki-platform/src/bin/yuki-supervisor.rs)。用 `cargo build --locked -p yuki-platform --features process-lifecycle --bin yuki-supervisor` 构建并随程序分发，调用方传入其绝对路径。需要自行命名或打包时，可在独立二进制的 main 中调用 [process::supervisor_main](../../crates/yuki-platform/src/process/supervisor.rs)，使监督者与宿主共用同一份库依赖。状态上报前的诊断回调须及时完成。监督程序作为独立进程组首领，通过标准输入上的双向 Unix 套接字回报目标的原始等待状态或系统错误。目标启动失败在轮询时报告。监督者在创建调用返回后先发送确认字节，再发送状态。提前终止时宿主最多等两秒确认创建完成，超时仍尝试强杀并报告不确定性。监督者保留组号直到清理，宿主断连后向本组发送强制终止信号。禁止自动或外部回收监督者、复制控制端或在运行时更改回收策略。监督者自身异常退出时可能遗留后代，宿主应处理断连错误并调用清理。macOS 在回收组首领之前补发组信号，只有僵尸时也可能收到权限错误，因此补发结果不能证明成员已清空。首轮信号成功只说明内核接受了请求，组信号发送期间并发派生的后代、脱组、权限变化和不可中断等待均可能使进程继续存在。
- Windows 10 / Server 2016 及更新版本支持创建时指定 Job，忽略监督程序路径。用创建属性同时指定 Job 和三个标准流，禁止在创建失败时退回无隔离启动。最后一个 Job 句柄关闭触发终止，显式清理检查活动进程数。外层 Job 的嵌套限制可能导致启动失败。并发启动方均须使用继承列表或关闭继承，外部全量继承仍可能复制临时标准流句柄。Job 外部进程不在清理范围内。
- 捕获管道须有唯一读者。先等待根退出可能堵塞大输出，单独等待 EOF 也可能被仍持有写端的监督者或后代阻塞。读取期间可在停止回调中轮询根状态，收到状态后保存并调用 `finish`，再读到 EOF。提前 EOF 仍须等待根状态。读取超时、超限或取消均关闭读端，调用方负责在所有路径上清理进程。后代可能继续访问文件时，下一位写入者须独立确认资源可用。

进程域不覆盖远程服务，退出码解释、资源锁及覆盖率合并由调用方维护。异常终止无法保证执行退出钩子。

## 平台与文件边界

平台常量反映当前编译单元。交叉编译时，构建依赖中的常量对应构建宿主，运行时依赖中的常量对应产品目标。

默认 feature 为空，默认实现只用 Rust 标准库。非默认依赖按 feature 和目标声明。工具链要求见 [Rust 规范](../standards/rust.md)。

目录包含检查针对检查时解析得到的现存路径。调用方若需要抵御检查后替换，应按自己的打开与使用方式保证路径身份。发布操作的原子性取决于同文件系统与可用系统原语，调用方继续负责数据持久化。

原生边界沿用 `unsafe_code = "deny"`。窄作用域例外包括崩溃处理、文件发布的 Win32 调用、进程模块的 Unix 信号策略查询及 Windows Job、句柄和管道调用，复核每处 `SAFETY` 前提及相应平台测试。

验证默认和可选能力分别运行 `cargo test --locked -p yuki-platform` 与 `cargo test --locked -p yuki-platform --all-features`。进程和文件行为以目标系统实测为准。

## 流式读取与发布

`chunked::visit` 读取已打开的输入。限额和可选的精确长度分别传入，预分配提示由调用方保留。达到边界后可允许多读一个字节确认 EOF，该字节不交给访问器。禁止探测时返回 `EofUnconfirmed`。取消、读取失败或长度不符后，调用方丢弃部分摘要或内容。

`visit` 只在读取、重试和探测前检查取消，读中取消仍可能交付当前块，最终 EOF 仍可能返回成功。`chunked::visit_checked` 还在交付有效块前以及普通或探测 EOF 成功返回前检查取消。读后检查保留读取错误、非法计数、输入过短和超限的优先级。两者均无法打断阻塞调用或回滚访问器副作用，发布前仍须按宿主要求复核取消。

`file_publication::StagedFile::prepare` 完成写入、刷新和文件同步。调用方持有租约复核后，在租约释放前调用 `commit`，选择 `Replace` 或 `NoReplace`。拒绝时丢弃候选。析构尽力清理，不保证断电后目录项持久化。直接调用 `publish_without_replace` 时仍由调用方负责同步和残留源文件清理。

## 测试目录

`staging::Staging` 与工程工具的 `tools::Staging` 共用独占创建和析构清理。传入可信且稳定的父目录，使用期间不要复用候选路径。使用工作区依赖的成员可移除引用公共测试文件的 `#[path]`，在成员清单添加以下测试依赖。

```toml
[dev-dependencies]
yuki-platform = { workspace = true, features = ["test-support"] }
```

测试函数返回 `std::io::Result<()>` 时，用 `let fixture = yuki_platform::staging::Staging::temporary()?;` 创建夹具，通过 `fixture.path()` 访问目录。需要指定根目录时用 `Staging::create(parent, "case")`。产品数据和断言仍留在测试仓库。

## 凭据依赖

Windows 只按目标名访问，停用 windows-native-keyring-store 的默认 search，保留原生读写、缓冲清理和目标名。Linux 采用 crypto-rust 与 vendored libdbus，运行仍需可访问的 Secret Service。凭据后端的目标平台验证见[CI 与质量入口](../standards/ci.md)。

Linux 默认将 libdbus 一起编译，调用方仍须提供运行时的凭据服务。Windows 后端关闭搜索，继续使用 account.service 目标。

## 跨平台契约矩阵

下表列出各平台应观察到的结果。测试位置指向库内回归，运行记录和消费方调用点见[任务 002](../task/002-platform-contracts.md)。

| 场景 | Linux 与 macOS | Windows | 验证位置 |
| --- | --- | --- | --- |
| 同目录提交 | Replace 替换目录项，旧硬链接仍读到原内容。NoReplace 遇到已有目标保留原件，原子无覆盖重命名不可用时可退回硬链接 | Replace 同样保留旧硬链接。NoReplace 通过 MoveFileExW 禁止覆盖 | [发布测试](../../crates/yuki-platform/src/file_publication.rs) |
| 非 UTF-8 名称 | 使用原始字节，文件系统拒绝该名称时不得改写有损转换后的同形文件 | 保留未配对代理项，原生无覆盖接口拒绝内嵌 NUL | [原生路径用例](../../crates/yuki-platform/src/file_publication.rs) |
| Windows 设备名 | 在任意宿主上都可检查 Windows 组件 | 完整组件识别 COM¹.vtu 和 CON .vtu，传统 stem 判断不接受 COM¹ 或带尾空格的 CON | [两种输入契约](../../crates/yuki-platform/src/lib.rs) |
| 读中取消 | visit_checked 在交付和成功 EOF 前复查，visit 可能交付当前块 | 同左，发布前仍由宿主复查 | [分块读取](../../crates/yuki-platform/src/chunked.rs) |
| 超时临界点 | 轮询先检查耗时，达到时限即进入超时清理 | 同左，进程树清理受 taskkill 限制 | [轮询测试](../../crates/yuki-platform/src/process.rs) |
| 退出码转发 | 普通退出取低 8 位，信号按 128 加信号号并封顶 255 | 普通退出取低 8 位，无法表示时用回退码 | [状态转换](../../crates/yuki-platform/src/process.rs) |
| crash-reporting | 子进程写日志并保留 SIGSEGV | 子进程写日志并保留异常码 0xC0000005 | [崩溃子进程](../../crates/yuki-platform/src/crash.rs) |
| sdk-discovery | macOS 调用 xcrun 并检查目录，Linux 查询 Apple SDK 返回 None | Windows MSVC 目标查找 cl.exe 路径及环境，找不到时返回错误。`visual_studio_clang_cl_path` 独立查询可选的 VS Clang，未找到时返回 None | [探测实现](../../crates/yuki-platform/src/sdk.rs)，实际 SDK 由消费方验证 |

文件发布成功只说明目标已提交。需要区分目录同步失败的调用方须保留“已提交但耐久性存疑”状态，避免按未提交重试。
