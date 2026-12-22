//! Ninja 构建工具定位与常用命令构造（与 `cmake_tools` 并列）。

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::{Result, command, tools};

/// 在当前进程 `PATH` 中查找 `ninja` 可执行文件。
pub fn find() -> Option<PathBuf> {
    tools::find_in_path_env("ninja")
}

/// 查询 `ninja --version` 并返回去空白后的版本字符串。
///
/// # Errors
/// 无法启动 `ninja`、命令非零退出、输出非 UTF-8 或为空时返回错误。
pub fn version(ninja: &Path) -> Result<String> {
    let mut cmd = Command::new(ninja);
    cmd.arg("--version");
    let output = command::output_named(&mut cmd, "ninja")?;
    parse_version_stdout(&output.stdout)
}

fn parse_version_stdout(stdout: &[u8]) -> Result<String> {
    let text = std::str::from_utf8(stdout).map_err(|_| "ninja --version 输出不是有效 UTF-8")?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err("ninja --version 未返回版本号".into());
    }
    Ok(trimmed.to_owned())
}

/// 构造 `ninja -C <build_dir> [-j <jobs>] [targets...]` 构建命令。
///
/// 传入 `Some(0)` 时会钳制为 `1`。
///
/// # Errors
/// 任一目标为空、以 `-` 开头或包含 NUL 字符时返回错误，防止选项注入。
pub fn build(
    ninja: &Path,
    build_dir: &Path,
    targets: &[&str],
    jobs: Option<usize>,
) -> Result<Command> {
    for target in targets {
        validate_target(target)?;
    }
    let mut cmd = base(ninja, build_dir);
    if let Some(count) = jobs {
        cmd.args(["-j", &count.max(1).to_string()]);
    }
    cmd.args(targets);
    Ok(cmd)
}

/// 构造 `ninja -C <build_dir> -t clean` 清理命令。
pub fn clean(ninja: &Path, build_dir: &Path) -> Command {
    let mut cmd = base(ninja, build_dir);
    cmd.args(["-t", "clean"]);
    cmd
}

/// 构造 `ninja -C <build_dir> -t targets all` 目标列举命令。
pub fn list_targets(ninja: &Path, build_dir: &Path) -> Command {
    let mut cmd = base(ninja, build_dir);
    cmd.args(["-t", "targets", "all"]);
    cmd
}

/// 构造 `ninja -C <build_dir> -t compdb` 编译数据库导出命令。
pub fn compdb(ninja: &Path, build_dir: &Path) -> Command {
    let mut cmd = base(ninja, build_dir);
    cmd.args(["-t", "compdb"]);
    cmd
}

fn base(ninja: &Path, build_dir: &Path) -> Command {
    let mut cmd = Command::new(ninja);
    cmd.arg("-C").arg(build_dir);
    cmd
}

fn validate_target(target: &str) -> Result {
    if target.is_empty() || target.starts_with('-') || target.contains('\0') {
        return Err(format!("无效的 Ninja 构建目标：{target:?}").into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use super::*;

    #[test]
    fn builds_commands_and_rejects_flag_like_targets() -> Result {
        let tool = Path::new("ninja path");
        let dir = Path::new("build dir");

        let cmd = build(tool, dir, &["app", "tests"], Some(0))?;
        assert_eq!(
            cmd.get_args().collect::<Vec<_>>(),
            [
                OsStr::new("-C"),
                dir.as_os_str(),
                OsStr::new("-j"),
                OsStr::new("1"),
                OsStr::new("app"),
                OsStr::new("tests"),
            ]
        );
        let default_cmd = build(tool, dir, &[], Some(4))?;
        assert_eq!(
            default_cmd.get_args().collect::<Vec<_>>(),
            [
                OsStr::new("-C"),
                dir.as_os_str(),
                OsStr::new("-j"),
                OsStr::new("4"),
            ]
        );
        for bad in ["", "-v", "--clean", "a\0b"] {
            assert!(build(tool, dir, &[bad], None).is_err());
        }

        assert_eq!(
            clean(tool, dir).get_args().collect::<Vec<_>>(),
            [
                OsStr::new("-C"),
                dir.as_os_str(),
                OsStr::new("-t"),
                OsStr::new("clean"),
            ]
        );
        assert_eq!(
            list_targets(tool, dir).get_args().collect::<Vec<_>>(),
            [
                OsStr::new("-C"),
                dir.as_os_str(),
                OsStr::new("-t"),
                OsStr::new("targets"),
                OsStr::new("all"),
            ]
        );
        assert_eq!(
            compdb(tool, dir).get_args().collect::<Vec<_>>(),
            [
                OsStr::new("-C"),
                dir.as_os_str(),
                OsStr::new("-t"),
                OsStr::new("compdb"),
            ]
        );
        assert_eq!(parse_version_stdout(b" 1.13.2\r\n")?, "1.13.2");
        assert!(parse_version_stdout(b" \n\t ").is_err());
        assert!(parse_version_stdout(b"\xff").is_err());
        Ok(())
    }
}
