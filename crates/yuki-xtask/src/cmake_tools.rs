//! CMake 脚本的格式和静态检查。工具来源与文件选择由消费仓决定。

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::Result;

/// 执行一批 cmake-format 或 cmake-lint 检查，按需补充运行时依赖集语法。
///
/// `tool` 已包含 cmake-format 或 cmake-lint 的运行选项，不含配置与输入。
/// 普通脚本传 None，由工具自动发现配置。包含 install(RUNTIME_DEPENDENCY_SET)
/// 的脚本单独成批，传入共用的基础配置，扩展 cmakelang 0.6.13 的解析规则。
/// 扩展会替换整条 install 解析规则，只适用于下方列出的子语法。
/// 混用 CODE、PERMISSIONS 等其他形式时须先扩展规则并检查格式结果。
/// 配置与输入文件路径相对工具的工作目录。
/// `run` 必须同步执行命令，返回后临时配置即删除。空批次不会调用它。
///
/// # Errors
/// 创建或写入临时配置失败、调用方执行工具失败时返回错误。
pub fn run_cmakelang(
    mut tool: Command,
    runtime_dependency_config: Option<&Path>,
    files: &[PathBuf],
    run: impl FnOnce(Command) -> Result,
) -> Result {
    if files.is_empty() {
        return Ok(());
    }
    let Some(config) = runtime_dependency_config else {
        tool.arg("--").args(files);
        return run(tool);
    };
    // additional_commands 按命令整体覆盖。保留同一脚本中常用的安装形式，
    // 并让每一类二进制制品单独解析 DESTINATION 与 COMPONENT。
    let destination = serde_json::json!({"DESTINATION": 1, "COMPONENT": 1});
    let artifact = serde_json::json!({"kwargs": destination});
    let syntax = serde_json::json!({
        "additional_commands": {"install": {"kwargs": {
            "TARGETS": "+", "EXPORT": 1, "RUNTIME_DEPENDENCY_SET": 1,
            "DIRECTORIES": "+", "PRE_INCLUDE_REGEXES": "+", "PRE_EXCLUDE_REGEXES": "+",
            "POST_INCLUDE_REGEXES": "+", "POST_EXCLUDE_REGEXES": "+",
            "POST_INCLUDE_FILES": "+", "POST_EXCLUDE_FILES": "+",
            "FILES": {"pargs": "+", "kwargs": destination},
            "PROGRAMS": {"pargs": "+", "kwargs": destination},
            "DIRECTORY": {"pargs": "+", "kwargs": destination},
            "SCRIPT": {"pargs": 1, "kwargs": {"COMPONENT": 1}},
            "ARCHIVE": artifact, "LIBRARY": artifact, "FRAMEWORK": artifact,
            "BUNDLE": artifact, "RUNTIME": artifact
        }}}
    });
    let staging = crate::tools::Staging::create(&std::env::temp_dir(), "cmakelang")?;
    let overlay = staging.path().join("install.json");
    std::fs::write(&overlay, serde_json::to_vec(&syntax)?)?;
    tool.arg("--config-files")
        .arg(config)
        .arg(overlay)
        .arg("--")
        .args(files);
    run(tool)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_install_batch_does_not_invoke_tool() -> Result {
        run_cmakelang(Command::new("unused"), None, &[], |_| {
            Err("empty batch executed".into())
        })
    }

    #[test]
    fn ordinary_files_keep_configuration_discovery() -> Result {
        let files = [PathBuf::from("-file.cmake")];
        run_cmakelang(Command::new("cmake-lint"), None, &files, |cmd| {
            assert_eq!(cmd.get_args().collect::<Vec<_>>(), ["--", "-file.cmake"]);
            Ok(())
        })
    }

    #[test]
    #[cfg(not(miri))]
    fn install_syntax_lives_only_for_the_tool_invocation() -> Result {
        let base = Path::new("project config.py");
        let files = [PathBuf::from("app dir/CMakeLists.txt")];
        for tool in ["cmake-format", "cmake-lint"] {
            let mut command = Command::new(tool);
            if tool == "cmake-format" {
                command.arg("--check");
            }
            let mut saved = PathBuf::new();
            let result = run_cmakelang(command, Some(base), &files, |process| {
                let args: Vec<_> = process.get_args().collect();
                if tool == "cmake-format" {
                    assert_eq!(args[0], "--check");
                }
                let tail = &args[args.len() - 5..];
                assert_eq!(tail[0], "--config-files");
                assert_eq!(tail[1], base);
                saved = PathBuf::from(tail[2]);
                assert_eq!(tail[3], "--");
                assert_eq!(tail[4], files[0]);
                let spec: serde_json::Value = serde_json::from_slice(&std::fs::read(&saved)?)?;
                let install = &spec["additional_commands"]["install"]["kwargs"];
                assert_eq!(install["RUNTIME_DEPENDENCY_SET"], 1);
                assert_eq!(install["DIRECTORIES"], "+");
                assert_eq!(install["FRAMEWORK"]["kwargs"]["DESTINATION"], 1);
                if tool == "cmake-lint" {
                    return Err("lint failed".into());
                }
                Ok(())
            });
            assert!(!saved.as_os_str().is_empty());
            assert!(!saved.exists());
            if tool == "cmake-lint" {
                assert!(matches!(result, Err(error) if error.to_string() == "lint failed"));
            } else {
                result?;
            }
        }
        Ok(())
    }
}
