//! Unix / macOS `xcrun` SDK 与工具路径发现实现。

use std::path::PathBuf;

pub(super) fn run_xcrun_path(args: &[&str], label: &str) -> Result<Option<PathBuf>, String> {
    if !cfg!(target_os = "macos") {
        return Ok(None);
    }
    let output = std::process::Command::new("xcrun")
        .args(args)
        .output()
        .map_err(|error| {
            format!(
                "无法运行 xcrun 查找 {label}：{error}；请安装 Xcode Command Line Tools（xcode-select --install）"
            )
        })?;
    parse_xcrun_output(&output, args, label).map(Some)
}

pub(super) fn parse_xcrun_output(
    output: &std::process::Output,
    args: &[&str],
    label: &str,
) -> Result<PathBuf, String> {
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let detail = stderr.trim();
        return Err(if detail.is_empty() {
            format!(
                "xcrun {} 查找 {label} 失败（{}）；请运行 xcode-select --install",
                args.join(" "),
                output.status
            )
        } else {
            format!("xcrun 查找 {label} 失败：{detail}")
        });
    }
    parse_xcrun_path(&output.stdout, label)
}

pub(super) fn parse_xcrun_path(stdout: &[u8], label: &str) -> Result<PathBuf, String> {
    let trimmed = stdout.trim_ascii();
    if trimmed.is_empty() {
        return Err(format!("xcrun 未返回 {label} 路径"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        Ok(PathBuf::from(std::ffi::OsStr::from_bytes(trimmed)))
    }
    #[cfg(not(unix))]
    {
        let text = std::str::from_utf8(trimmed)
            .map_err(|_| format!("xcrun 返回的 {label} 路径不是有效 UTF-8"))?;
        Ok(PathBuf::from(text))
    }
}
