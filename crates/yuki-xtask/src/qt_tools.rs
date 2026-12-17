//! Qt 格式与静态检查。工具路径和构建环境由消费仓提供。

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::{FormatMode, Result, command};

/// 检查或写入 QML 格式。空列表不启动工具。
///
/// # Errors
/// 工具执行、文件读取、UTF-8 解码或格式检查失败时返回错误。
pub fn qmlformat(tool: &Path, files: &[PathBuf], mode: FormatMode) -> Result {
    for file in files {
        // 绝对路径避免以短横线开头的文件名被解释为选项。
        let file = std::path::absolute(file)?;
        let mut process = Command::new(tool);
        if mode == FormatMode::Write {
            process.arg("-i").arg(&file);
            command::run(&mut process)?;
        } else {
            process.arg(&file);
            let output = command::output(&mut process)?;
            let formatted = String::from_utf8(output.stdout)?;
            let original = std::fs::read_to_string(&file)?;
            if formatted.replace("\r\n", "\n") != original.replace("\r\n", "\n") {
                return Err(format!("格式不一致：{}", file.display()).into());
            }
        }
    }
    Ok(())
}

/// 构造构建 Qt QML 检查目标的命令。
pub fn qmllint(cmake: &Path, build: &Path) -> Command {
    let mut process = Command::new(cmake);
    process
        .arg("--build")
        .arg(build)
        .args(["--target", "all_qmllint"]);
    process
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_preserve_paths() -> Result {
        let tool = Path::new("tool path");
        let build = Path::new("build path");
        assert_eq!(
            qmllint(tool, build).get_args().collect::<Vec<_>>(),
            ["--build", "build path", "--target", "all_qmllint"]
        );
        Ok(())
    }

    #[test]
    fn formatter_requires_tool_only_for_nonempty_lists() -> Result {
        let missing = Path::new("nonexistent-yuki-tool");
        for mode in [FormatMode::Check, FormatMode::Write] {
            qmlformat(missing, &[], mode)?;
            #[cfg(not(miri))]
            assert!(qmlformat(missing, &[PathBuf::from("missing")], mode).is_err());
        }
        Ok(())
    }
}
