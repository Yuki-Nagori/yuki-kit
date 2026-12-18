//! 只通过托管 uv 执行项目锁定的 Python 工具。
use std::path::Path;
use std::process::Command;

use crate::{Result, assets::uv, paths::Project, tools::validate_cache_component};
use yuki_platform::host::executable_name;

/// 准备 uv 并构造命令。调用方指定工具根、精确的 CPython 版本和项目中的工具名。
/// 项目须由 uv 管理，根目录需有 pyproject.toml 与 uv.lock。不同项目应使用各自的工具根。
///
/// # Errors
/// 输入无效、路径解析或 uv 安装失败时返回错误。环境同步在命令执行时进行。
pub fn command(project: &Project, tools: &Path, python: &str, tool: &str) -> Result<Command> {
    validate_cache_component("Python 工具名", tool)?;
    let mut parts = python.split('.');
    if parts.clone().count() != 3
        || !parts.all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
    {
        return Err(format!("请指定完整的 Python 版本：{python}").into());
    }
    for file in ["pyproject.toml", "uv.lock"] {
        let path = project.root().join(file);
        if !path.is_file() {
            return Err(format!("缺少 uv 项目文件：{}", path.display()).into());
        }
    }
    let tools = std::path::absolute(tools)?;
    let uv = uv::install(project, &tools)?;
    Ok(tool_command(
        project,
        &uv,
        &tools.join("python"),
        python,
        tool,
    ))
}

fn tool_command(project: &Project, uv: &Path, root: &Path, python: &str, tool: &str) -> Command {
    let env = root.join("venv");
    let bin = env.join(if cfg!(windows) { "Scripts" } else { "bin" });
    let mut command = project.command(uv);
    command
        .env_remove("UV_NO_SYNC")
        .env_remove("UV_NO_PROJECT")
        .env_remove("UV_ISOLATED")
        .env_remove("UV_FROZEN")
        .env_remove("UV_NO_MANAGED_PYTHON")
        .env("UV_CACHE_DIR", root.join("cache"))
        .env("UV_PYTHON_INSTALL_DIR", root.join("interpreters"))
        .env("UV_PYTHON_BIN_DIR", root.join("bin"))
        .env("UV_PROJECT_ENVIRONMENT", &env)
        .env("UV_TOOL_DIR", root.join("tools"))
        .args([
            "run",
            "--locked",
            "--exact",
            "--managed-python",
            "--python",
            python,
            "--no-build",
            "--project",
        ])
        .arg(project.root())
        .arg(bin.join(executable_name(tool)));
    command
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn uses_requested_interpreter_and_only_project_tools() -> Result {
        let project = Project::from_root("project with spaces".into())?;
        let root = project.cache().join("tools/python");
        let uv = project.root().join("uv");
        let cmd = tool_command(&project, &uv, &root, "3.13.2", "cmake-format");
        assert_eq!(cmd.get_program(), uv);
        let args = cmd.get_args().collect::<Vec<_>>();
        assert_eq!(
            args[..8],
            [
                "run",
                "--locked",
                "--exact",
                "--managed-python",
                "--python",
                "3.13.2",
                "--no-build",
                "--project"
            ]
        );
        assert_eq!(args[8], project.root());
        for key in [
            "UV_NO_SYNC",
            "UV_NO_PROJECT",
            "UV_ISOLATED",
            "UV_FROZEN",
            "UV_NO_MANAGED_PYTHON",
        ] {
            assert!(
                cmd.get_envs()
                    .any(|(name, value)| name == key && value.is_none())
            );
        }
        assert!(Path::new(args[9]).starts_with(root.join("venv")));
        assert_eq!(
            Path::new(args[9]).file_name().ok_or("工具名缺失")?,
            executable_name("cmake-format").as_str()
        );
        assert!(
            cmd.get_envs()
                .any(|(key, value)| key == "UV_PROJECT_ENVIRONMENT"
                    && value == Some(root.join("venv").as_os_str()))
        );
        Ok(())
    }
    #[cfg(not(miri))]
    #[test]
    fn missing_project_files_stop_before_install() -> Result {
        let temp = crate::tools::Staging::create(&std::env::temp_dir(), "uv-project")?;
        let project = Project::from_root(temp.path().to_path_buf())?;
        for file in ["pyproject.toml", "uv.lock"] {
            let error = command(&project, project.cache(), "3.12.1", "tool")
                .err()
                .ok_or("缺少项目文件却成功")?;
            assert!(error.to_string().contains(file));
            assert!(!project.cache().exists());
            std::fs::write(project.root().join(file), "")?;
        }
        Ok(())
    }

    #[test]
    fn rejects_paths_and_unpinned_versions_before_install() -> Result {
        let project = Project::from_root(".".into())?;
        for (version, tool) in [
            ("3.13", "cmake-format"),
            ("3.13.1", "../tool"),
            ("system", "tool"),
        ] {
            assert!(command(&project, project.cache(), version, tool).is_err());
        }
        Ok(())
    }
}
