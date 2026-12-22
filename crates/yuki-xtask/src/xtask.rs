//! Yuki Kit 工程工具库（`xtask` 公共内核）。
//!
//! 默认关闭所有可选功能。`native_build`、`cmake_tools`、`ninja_tools`、`compile_database`、`directory` 和 `test_scope` 始终可用。
//! - `native-test-scope` 开启 `native_test_scope::{Graph, Selection, run}`。
//! - `cpp-tools` 和 `qt-tools` 分别开启 `cpp_tools`/`cmake_tools::run_cmakelang` 和 `qt_tools` 检查命令，共用原生选测和 `native_build::ctest`，不安装工具。
//! - `compiler-cache` 提供 ccache 与 sccache 子进程配置、统计和对象缓存键。
//! - `download` 开启 `tools::{sha256_bytes, sha256_file, verify_sha256, download_and_verify}`。
//! - `uv` 提供 uv 安装和锁定的 Python 工具调用，包含 `download`。
//! - `llvm` 和 `qt` 各自开启 `assets::llvm::install` 或 `assets::qt::install`，均包含 `download`。
//! - `native` 开启 `native::{discover, discover_with, discover_clang_cl_at, native_kind_for_os, NativeKind, NativeToolchain}`、`cmake_tools::configure_with_toolchain` 与 `provision::Tool::Native`，复用 `yuki-platform/sdk-discovery`。
//! - `tidy-cache` 开启 `tidy_cache::TidyCache`，包含 `download`，只缓存 clang-tidy 成功结果。
//!
//! 为各产品与基础库工作区提供统一的：
//! - 子进程执行、诊断与超时清理（[`command`]）；
//! - 工作区路径与 `.toolchain/` 缓存环境解析（[`paths`]）；
//! - `cargo metadata` 元数据解析（[`metadata`]）；
//! - C/C++ 编译数据库读写（[`compile_database`]）；
//! - 数据驱动的 workspace 分层与外部依赖红线检查（[`layering`]）；
//! - 锁定工具的互斥锁、原子暂存与按需安装（[`tools`]）；
//! - Miri、依赖审计与 85% 行覆盖率基线统计（[`diagnostics`]）；
//! - 变更路径与反向依赖闭包的增量验证规划（[`test_scope`]）；
//! - 本机 Rust Git hooks 编译与安装（[`hooks`]）。

#[cfg(any(feature = "llvm", feature = "qt", feature = "uv"))]
pub mod assets;
pub mod cmake_tools;
pub mod command;
pub mod compile_database;
#[cfg(feature = "compiler-cache")]
pub mod compiler_cache;
#[cfg(feature = "cpp-tools")]
pub mod cpp_tools;
pub mod diagnostics;
pub mod directory;
pub mod hooks;
pub mod layering;
pub mod metadata;
#[cfg(feature = "native")]
pub mod native;
pub mod native_build;
#[cfg(feature = "native-test-scope")]
pub mod native_test_scope;
pub mod ninja_tools;
pub mod paths;
pub mod provision;
#[cfg(feature = "uv")]
pub mod python_tools;
#[cfg(feature = "qt-tools")]
pub mod qt_tools;
pub mod test_scope;
#[cfg(feature = "tidy-cache")]
pub mod tidy_cache;
pub mod tools;

#[cfg(any(feature = "cpp-tools", feature = "qt-tools"))]
/// 格式化操作模式。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormatMode {
    /// 检查文件格式。
    Check,
    /// 原地写入格式化结果。
    Write,
}

use std::error::Error;
use std::process::{Command, ExitCode};

use crate::paths::Project;
use yuki_platform::process::forwarded_exit_code;

/// `yuki-xtask` 统一结果类型。
pub type Result<T = ()> = std::result::Result<T, Box<dyn Error>>;

/// 只比较普通文件，不沿已有符号链接读取外部内容。
fn regular_file_len(path: &std::path::Path) -> Option<usize> {
    let meta = path.symlink_metadata().ok()?;
    if !meta.is_file() {
        return None;
    }
    usize::try_from(meta.len()).ok()
}

/// 调用方负责互斥写入，并已检查文件类型与长度。读取错误走正常发布路径。
fn contents_match(path: &std::path::Path, expected: &[u8]) -> bool {
    use std::io::Read;
    let Ok(mut file) = std::fs::File::open(path) else {
        return false;
    };
    let mut buffer = [0; 64 * 1024];
    for chunk in expected.chunks(buffer.len()) {
        let part = &mut buffer[..chunk.len()];
        if file.read_exact(part).is_err() || part != chunk {
            return false;
        }
    }
    matches!(file.read(&mut buffer[..1]), Ok(0))
}

/// 运行 `cargo fmt --all`（`check = true` 时执行只读检查）。
///
/// # Errors
/// 格式化失败或 `cargo fmt` 无法启动时返回错误。
pub fn run_format(project: &Project, check: bool) -> Result {
    let mut cmd = project.cargo();
    cmd.args(["fmt", "--all"]);
    if check {
        cmd.args(["--", "--check"]);
    }
    command::run(&mut cmd)
}

/// 运行全工作区或指定包的 `cargo clippy --all-targets -- -D warnings`。
///
/// # Errors
/// Clippy 检查失败或无法启动时返回错误。
pub fn run_clippy(project: &Project, packages: &[String], all_features: bool) -> Result {
    let mut cmd = project.cargo();
    cmd.args(["clippy", "--locked"]);
    select_packages(&mut cmd, packages);
    if all_features {
        cmd.arg("--all-features");
    }
    cmd.args(["--all-targets", "--", "-D", "warnings"]);
    command::run(&mut cmd)
}

/// 在锁定依赖下对工作区（空列表）或指定包执行默认 feature Clippy。
/// 对选中的 `all_features_packages` 成员逐包追加全 feature 检查。
///
/// # Errors
/// 包名非法、无法启动 Cargo 或任一检查失败时返回错误。
pub fn run_clippy_locked(
    project: &Project,
    packages: &[String],
    all_features_packages: &[&str],
) -> Result {
    let features = feature_checks(packages, all_features_packages)?;
    run_clippy(project, packages, false)?;
    for package in features {
        run_clippy(project, &[package.to_owned()], true)?;
    }
    Ok(())
}

/// 在锁定依赖下先检查基准目标，再执行默认 feature 测试。空列表表示整个工作区。
/// 对选中的 `all_features_packages` 成员逐包追加全 feature 测试，避免包间 feature 统一。
///
/// # Errors
/// 包名非法、无法启动 Cargo 或任一检查和测试失败时返回错误，后续步骤不再执行。
pub fn run_rust_tests_locked(
    project: &Project,
    packages: &[String],
    all_features_packages: &[&str],
) -> Result {
    let features = feature_checks(packages, all_features_packages)?;
    for args in [
        &["check", "--locked", "--benches"][..],
        &["test", "--locked"],
    ] {
        let mut cmd = project.cargo();
        select_packages(cmd.args(args), packages);
        command::run(&mut cmd)?;
    }
    for package in features {
        command::run(
            project
                .cargo()
                .args(["test", "--locked", "-p", package, "--all-features"]),
        )?;
    }
    Ok(())
}

fn select_packages(cmd: &mut Command, packages: &[String]) {
    if packages.is_empty() {
        cmd.arg("--workspace");
    } else {
        for pkg in packages {
            cmd.args(["-p", pkg]);
        }
    }
}

fn feature_checks<'a>(
    packages: &[String],
    all_features_packages: &[&'a str],
) -> Result<Vec<&'a str>> {
    for name in packages
        .iter()
        .map(String::as_str)
        .chain(all_features_packages.iter().copied())
    {
        if name.is_empty()
            || name.starts_with('-')
            || !name
                .chars()
                .all(|c| c.is_alphanumeric() || c == '_' || c == '-')
        {
            return Err(format!("无效的 Cargo 包名：{name:?}").into());
        }
    }
    let mut features = Vec::new();
    for &name in all_features_packages {
        if (packages.is_empty() || packages.iter().any(|pkg| pkg == name))
            && !features.contains(&name)
        {
            features.push(name);
        }
    }
    Ok(features)
}

/// 将 `xtask` 顶层错误输出至 stderr 并返回对应的进程退出码。
pub fn report_exit(result: Result) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("xtask 错误：{error}");
            if let Some(failure) = error.downcast_ref::<command::Failure>() {
                return forwarded_exit_code(&failure.status, ExitCode::FAILURE);
            }
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::feature_checks;

    #[test]
    fn feature_checks_follow_selection_and_reject_package_patterns() -> crate::Result {
        let all = ["a", "b", "a"];
        assert_eq!(feature_checks(&[], &all)?, ["a", "b"]);
        assert_eq!(feature_checks(&["b".into(), "c".into()], &all)?, ["b"]);
        for value in ["", "*", "--workspace", "a b"] {
            assert!(feature_checks(&[value.into()], &all).is_err());
            assert!(feature_checks(&[], &[value]).is_err());
        }
        Ok(())
    }
}
