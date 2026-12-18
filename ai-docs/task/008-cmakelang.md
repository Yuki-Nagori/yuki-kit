# 008 · CMake 检查与 uv 工具链

- 状态：done
- 依赖：[003](003-offline-native.md)
- 更新：2026-12-18

## 范围与验收

cmakelang 0.6.13 将有效的 install(RUNTIME_DEPENDENCY_SET) 报为无效。在 cpp-tools 开关下新增 cmake_tools 模块，提供按批次使用的 Rust 命令适配，复用调用方工具和基础配置，避免在源码树增加嵌套配置。消费仓决定需要扩展的文件与运行方式。验证带空格路径、空输入、工具失败传递、隔离与清理。无新依赖和兼容例外。

新增仅支持 uv 的 Python 工具供给与调用。复用下载校验和持锁安装，固定三平台 uv 资产，验证冷安装、缓存、锁定环境与命令参数。

## 验证与评审

cargo verify-changed 通过。macOS 上用含空格路径的消费端脚本副本注入格式错误，cmake-format 检查失败，原地修复后与原文逐字一致，复查与 cmake-lint 均无告警。单测覆盖空输入、命令参数、失败传递与临时目录清理。gpt-6.1-terra 只读复查接口、隔离与实际工具结果，无阻塞项。

- uv 0.14.0 三平台 SHA256 与官方发布清单核对。macOS arm64 冷安装约 5.6 秒，二次 provision 命中。使用消费端指定的 CPython 3.15.3 和锁定的兼容依赖复验上述脚本。其他宿主未在本机实装。
- gpt-6-luna（medium）分别实现制品和 CLI，主代理集成。gpt-6.1-terra（medium）复核工具与缓存。gpt-6.2-sol（medium）独立终审补充了同范围漏检的旧工具残留、环境变量跳过同步及缺失项目文件问题。复现后改用精确同步、清理覆盖变量并提前校验项目文件。补充回归测试并经终审复核，明确要求 uv 管理的项目。
- cargo quality、cargo verify-changed、cargo ub-check、cargo dependency-audit 通过。Clippy 的 unwrap 与 expect 诊断已修复。审计仍提示已有多版本传递依赖和未用许可项，依赖图未变。
