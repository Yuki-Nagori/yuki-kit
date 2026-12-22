//! Windows 原生 C/C++ 工具链探测（MSVC `cl.exe` 与 `clang-cl.exe`）。

use std::ffi::{OsStr, OsString};
use std::path::Path;

use yuki_platform::host::executable_name;

use super::{NativeKind, NativeToolchain, env_path_value, resolve_tool_path};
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
    discover_clang_cl_from(msvc.env, process_path.as_deref(), explicit)
}

pub(super) fn discover_clang_cl_from(
    env: Vec<(OsString, OsString)>,
    process_path: Option<&OsStr>,
    explicit: Option<&Path>,
) -> Result<NativeToolchain> {
    let env_path = env_path_value(&env);
    let default_name = executable_name("clang-cl");
    let requested = explicit.unwrap_or_else(|| Path::new(&default_name));
    // 优先使用调用方 PATH（如独立安装的 LLVM），其次回退到 MSVC 环境 PATH（VS 内置 Clang）。
    let compiler = resolve_tool_path(requested, process_path, env_path).ok_or_else(|| {
        if let Some(path) = explicit {
            format!("指定的 clang-cl 不可用：{}", path.display())
        } else {
            "未在 PATH 或 MSVC 环境中找到 clang-cl.exe；请安装 LLVM / Visual Studio Clang 工具，或通过 discover_clang_cl_at 指定路径".to_owned()
        }
    })?;
    Ok(NativeToolchain {
        kind: NativeKind::ClangCl,
        c_compiler: compiler.clone(),
        cxx_compiler: compiler,
        sdk_path: None,
        env,
    })
}
