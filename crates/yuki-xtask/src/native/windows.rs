//! Windows 原生 C/C++ 工具链探测（MSVC `cl.exe` 与 `clang-cl.exe`）。

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use crate::tools::{find_in_paths, usable_executable};

use super::{NativeKind, NativeToolchain};
use crate::Result;

pub(super) fn msvc_target_for_arch(arch: &str) -> Result<&'static str> {
    match arch {
        "x86_64" => Ok("x86_64-pc-windows-msvc"),
        "aarch64" => Ok("aarch64-pc-windows-msvc"),
        _ => Err(format!("未登记 Windows MSVC 目标：{arch}").into()),
    }
}

pub(super) fn discover_msvc(arch: &str) -> Result<NativeToolchain> {
    let target = msvc_target_for_arch(arch)?;
    let tool = yuki_platform::sdk::msvc_tool(target)?;
    let env_path = env_path_value(&tool.env);
    let process_path = std::env::var_os("PATH");
    let compiler =
        resolve_tool_path(&tool.path, env_path, process_path.as_deref()).ok_or_else(|| {
            format!(
                "找到 MSVC 环境但编译器不可用：{}；请检查 MSVC Build Tools 安装",
                tool.path.display()
            )
        })?;
    Ok(NativeToolchain {
        kind: NativeKind::Msvc,
        c_compiler: compiler.clone(),
        cxx_compiler: compiler,
        sdk_path: None,
        env: tool.env,
    })
}

pub(super) fn discover_clang_cl(arch: &str, explicit: Option<&Path>) -> Result<NativeToolchain> {
    let target = msvc_target_for_arch(arch)?;
    let msvc = yuki_platform::sdk::msvc_tool(target)?;
    let process_path = std::env::var_os("PATH");
    discover_clang_cl_from(msvc.env, process_path.as_deref(), explicit, || {
        yuki_platform::sdk::visual_studio_clang_cl_path(target)
    })
}

fn discover_clang_cl_from(
    env: Vec<(OsString, OsString)>,
    process_path: Option<&OsStr>,
    explicit: Option<&Path>,
    find_vs: impl FnOnce() -> Option<PathBuf>,
) -> Result<NativeToolchain> {
    let env_path = env_path_value(&env);
    let compiler = if let Some(path) = explicit {
        if !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
        {
            return Err(format!("指定的 clang-cl 必须使用 .exe 扩展名：{}", path.display()).into());
        }
        resolve_tool_path(path, process_path, env_path)
            .ok_or_else(|| format!("指定的 clang-cl 不可用：{}", path.display()))?
    } else {
        // Visual Studio 自带 LLVM 的目录通常不在 cl.exe 环境中，仅在两份 PATH 未命中后查询。
        resolve_tool_path(Path::new("clang-cl.exe"), process_path, env_path)
            .or_else(|| find_vs().filter(|path| usable_executable(path)))
            .ok_or("未在 PATH、MSVC 环境或 Visual Studio 中找到 clang-cl.exe；请安装 LLVM / Visual Studio Clang 工具，或通过 discover_clang_cl_at 指定路径")?
    };
    Ok(NativeToolchain {
        kind: NativeKind::ClangCl,
        c_compiler: compiler.clone(),
        cxx_compiler: compiler,
        sdk_path: None,
        env,
    })
}

fn env_path_value(env: &[(OsString, OsString)]) -> Option<&OsStr> {
    env.iter()
        .rev()
        .find(|(key, _)| key.eq_ignore_ascii_case("PATH"))
        .map(|(_, value)| value.as_os_str())
}

fn resolve_tool_path(
    path: &Path,
    primary_path: Option<&OsStr>,
    fallback_path: Option<&OsStr>,
) -> Option<PathBuf> {
    if path.is_absolute() {
        return usable_executable(path).then(|| path.to_path_buf());
    }
    if path
        .parent()
        .is_some_and(|parent| !parent.as_os_str().is_empty())
    {
        return usable_executable(path)
            .then(|| std::path::absolute(path).ok())
            .flatten();
    }
    let name = path.file_name()?;
    find_in_paths(primary_path, name).or_else(|| find_in_paths(fallback_path, name))
}

#[cfg(all(test, not(miri)))]
mod tests;
