# 007 · Windows 诊断测试路径比较

- 状态：done
- 依赖：[005](005-tool-provision.md)
- 创建 / 更新：2026-12-18 / 2026-12-18

## 目标与范围

[Windows 任务](https://github.com/Yuki-Nagori/yuki-kit/actions/runs/50122158510/job/154551017340) 在模拟 rustup 时因路径分隔符不同失败。仅调整[诊断测试](../../crates/yuki-xtask/tests/diagnostics.rs)，按平台路径组件核对隔离目录，不改生产配置。

## 实施与验收

- [x] Windows 混合分隔符等价，缺少 RUSTUP_HOME 或目录错误仍失败。
- [x] 按[测试规范](../standards/testing.md)验证默认与全 feature，记录平台限制。

## 验证与评审

2026-12-18 在仓库根目录执行，宿主为 aarch64-apple-darwin，Rust 1.100.1。以下检查均退出 0。

- `cargo test-plan` 选中 xtask 和 yuki-xtask，`cargo verify-changed` 通过。
- `cargo test --locked -p yuki-xtask --test diagnostics` 默认与追加 `--all-features` 均通过。将 test 换为 check 并追加 `--target x86_64-pc-windows-msvc`，两组交叉编译检查通过。
- 用 `rustup run nightly-2026-11-19 miri --sysroot /tmp/yuki007-sysroot --target x86_64-pc-windows-msvc /tmp/yuki007.rs` 执行临时最小用例。同一根目录下，旧 OsString 比较判定 `.toolchain\miri/rustup` 与 `.toolchain/miri/rustup` 不等，新 PathBuf 比较相等，缺失值或末级目录改成 other 仍不等。未在 Windows 原生运行子进程测试。

两名分领域代理（gpt-6.1-terra，medium）分别检查路径与错误语义、测试与文档，无阻断问题。按覆盖检查建议用上述 Miri 用例补验正反路径。

独立终审（gpt-6.2-sol，medium）检查全部三份文件并复跑 Windows 目标 Miri 用例，无新增发现。
