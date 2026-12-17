//! C++ 格式与静态检查。工具路径和构建环境由消费仓提供。

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::{FormatMode, Result, command};

/// 检查或写入 C++ 格式。空列表不启动工具。
///
/// # Errors
/// 路径解析、工具启动或格式检查失败时返回错误。
pub fn clang_format(tool: &Path, files: &[PathBuf], mode: FormatMode) -> Result {
    if files.is_empty() {
        return Ok(());
    }
    let mut process = Command::new(tool);
    match mode {
        FormatMode::Check => {
            process.args(["--dry-run", "-Werror"]);
        }
        FormatMode::Write => {
            process.arg("-i");
        }
    }
    for file in files {
        process.arg(std::path::absolute(file)?);
    }
    command::run(&mut process)
}

/// 构造可由调用方继续配置的 clang-tidy 命令。
///
/// # Errors
/// 无法确定源文件绝对路径时返回错误。
pub fn clang_tidy(tool: &Path, build: &Path, source: &Path) -> Result<Command> {
    let mut process = Command::new(tool);
    process
        .arg("-p")
        .arg(build)
        .arg(std::path::absolute(source)?);
    Ok(process)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_preserve_paths() -> Result {
        let tool = Path::new("tool path");
        let build = Path::new("build path");
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("source path");
        let tidy = clang_tidy(tool, build, &source)?;
        assert_eq!(
            tidy.get_args().collect::<Vec<_>>(),
            [
                std::ffi::OsString::from("-p"),
                build.as_os_str().to_owned(),
                source.into_os_string()
            ]
        );
        Ok(())
    }

    #[test]
    fn formatter_requires_tool_only_for_nonempty_lists() -> Result {
        let missing = Path::new("nonexistent-yuki-tool");
        for mode in [FormatMode::Check, FormatMode::Write] {
            clang_format(missing, &[], mode)?;
            #[cfg(not(miri))]
            assert!(clang_format(missing, &[PathBuf::from("missing")], mode).is_err());
        }
        Ok(())
    }
}
