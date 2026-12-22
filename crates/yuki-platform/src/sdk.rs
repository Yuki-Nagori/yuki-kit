//! 实际平台 SDK 与工具路径的发现入口。

use std::ffi::OsString;
use std::path::PathBuf;

mod unix;
mod windows;

/// 已探测到的 Windows MSVC 编译器及其环境。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MsvcTool {
    /// `cl.exe` 可执行文件路径。
    pub path: PathBuf,
    /// MSVC Build Tools 与 Windows SDK 所需的环境变量。
    pub env: Vec<(OsString, OsString)>,
}

/// 查找 MSVC Build Tools 中的 `cl.exe` 路径与环境变量，供原生 C/C++ 编译使用。
///
/// 仅接受目标三元组包含 `windows-msvc` 的请求。
///
/// # Errors
/// 目标不是 `windows-msvc`、宿主不是 Windows，或未找到 MSVC Build Tools / Windows SDK 时返回错误。
pub fn msvc_tool(target: &str) -> Result<MsvcTool, String> {
    windows::msvc_tool(target)
}

/// 在 Visual Studio 自带的 LLVM 目录中查找 `clang-cl.exe`，不搜索进程 `PATH`。
///
/// 非 Windows 宿主、非 `windows-msvc` 目标或未找到工具时返回 `None`。
/// 编译所需的 MSVC 与 Windows SDK 环境由 [`msvc_tool`] 提供。
pub fn visual_studio_clang_cl_path(target: &str) -> Option<PathBuf> {
    windows::visual_studio_clang_cl_path(target)
}

/// 查找 MSVC Build Tools 环境变量，供 Ninja 的 SDK 与 CRT 定位使用。
///
/// 非 `windows-msvc` 目标返回空集合。
///
/// # Errors
/// 目标为 `windows-msvc` 但未找到 MSVC Build Tools / Windows SDK（或宿主不是 Windows）时返回错误。
pub fn msvc_environment(target: &str) -> Result<Vec<(OsString, OsString)>, String> {
    if !target.contains("windows-msvc") {
        return Ok(Vec::new());
    }
    windows::msvc_tool(target).map(|tool| tool.env)
}

/// 通过 `xcrun` 定位 Apple macOS SDK，失败时保留其诊断信息。
///
/// 非 macOS 宿主返回 `Ok(None)`。
///
/// # Errors
/// 无法启动 `xcrun`、`xcrun` 返回非零状态、输出为空或非 UTF-8（非 Unix）、或返回路径不是现有目录时返回错误。
pub fn macos_sdk_path() -> Result<Option<PathBuf>, String> {
    let Some(path) = unix::run_xcrun_path(&["--sdk", "macosx", "--show-sdk-path"], "Apple SDK")?
    else {
        return Ok(None);
    };
    if !path.is_dir() {
        return Err(format!("Apple SDK 不存在：{}", path.display()));
    }
    Ok(Some(path))
}

/// 通过 `xcrun --find` 定位 macOS 工具链中的可执行文件（如 `clang`、`clang++`）。
///
/// 非 macOS 宿主返回 `Ok(None)`。
///
/// # Errors
/// 工具名为空或以 `-` 开头、无法启动 `xcrun`、`xcrun` 返回非零状态、或输出为空/非 UTF-8（非 Unix）时返回错误。
pub fn macos_tool_path(tool: &str) -> Result<Option<PathBuf>, String> {
    if tool.is_empty() || tool.starts_with('-') {
        return Err(format!("无效的 macOS 工具名：{tool:?}"));
    }
    unix::run_xcrun_path(&["--find", tool], tool)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_msvc_target_preserves_environment_contract_and_rejects_tool_lookup() {
        let env = msvc_environment("x86_64-unknown-linux-gnu");
        assert_eq!(env, Ok(Vec::new()));

        let tool = msvc_tool("x86_64-unknown-linux-gnu");
        assert!(tool.is_err());
        assert_eq!(
            visual_studio_clang_cl_path("x86_64-unknown-linux-gnu"),
            None
        );
    }

    #[cfg(not(windows))]
    #[test]
    fn msvc_lookup_fails_on_non_windows_hosts() {
        assert!(msvc_tool("x86_64-pc-windows-msvc").is_err());
        assert_eq!(visual_studio_clang_cl_path("x86_64-pc-windows-msvc"), None);
        assert!(msvc_environment("x86_64-pc-windows-msvc").is_err());
    }

    #[test]
    fn macos_tool_path_rejects_flag_like_or_empty_names() {
        assert!(macos_tool_path("").is_err());
        assert!(macos_tool_path("--find").is_err());
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn parse_xcrun_output_reports_exit_context_and_stderr() {
        let exit_status = |code: i32| {
            #[cfg(unix)]
            {
                use std::os::unix::process::ExitStatusExt;
                std::process::ExitStatus::from_raw(code << 8)
            }
            #[cfg(windows)]
            {
                use std::os::windows::process::ExitStatusExt;
                std::process::ExitStatus::from_raw(code.cast_unsigned())
            }
        };
        let with_stderr = std::process::Output {
            status: exit_status(1),
            stdout: Vec::new(),
            stderr: b"missing xcode tools\n".to_vec(),
        };
        assert!(
            unix::parse_xcrun_output(&with_stderr, &["--find", "clang"], "clang")
                .is_err_and(|err| err.contains("missing xcode tools"))
        );

        let without_stderr = std::process::Output {
            status: exit_status(2),
            stdout: Vec::new(),
            stderr: b"  ".to_vec(),
        };
        assert!(
            unix::parse_xcrun_output(&without_stderr, &["--find", "clang"], "clang")
                .is_err_and(|err| err.contains("xcode-select --install"))
        );
    }

    #[test]
    fn parse_xcrun_path_trims_whitespace_and_preserves_unix_bytes() {
        assert_eq!(
            unix::parse_xcrun_path(b"  /SDKs/MacOSX.sdk\r\n", "Apple SDK"),
            Ok(PathBuf::from("/SDKs/MacOSX.sdk"))
        );
        assert!(unix::parse_xcrun_path(b" \r\n ", "Apple SDK").is_err());
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            let parsed = unix::parse_xcrun_path(b"/SDKs/\xff\n", "Apple SDK");
            assert_eq!(
                parsed.as_ref().map(|path| path.as_os_str().as_bytes()),
                Ok(&b"/SDKs/\xff"[..])
            );
        }
    }
}
