//! macOS 原生 C/C++ 工具链探测（系统 `clang`、`clang++` 与 macOS SDK）。

use std::path::PathBuf;

use yuki_platform::host::HOST_OS;

use super::super::{NativeKind, NativeToolchain};
use crate::Result;
use crate::tools::usable_executable;

pub(in crate::native) fn discover_clang() -> Result<NativeToolchain> {
    let c_compiler = find_xcrun_tool("clang")?;
    let cxx_compiler = find_xcrun_tool("clang++")?;
    let sdk_path = yuki_platform::sdk::macos_sdk_path()?;
    Ok(NativeToolchain {
        kind: NativeKind::Clang,
        c_compiler,
        cxx_compiler,
        sdk_path,
        env: Vec::new(),
    })
}

fn find_xcrun_tool(name: &str) -> Result<PathBuf> {
    let path = yuki_platform::sdk::macos_tool_path(name)?
        .ok_or_else(|| format!("无法在当前宿主 {HOST_OS:?} 上通过 xcrun 查找 {name}"))?;
    if !usable_executable(&path) {
        return Err(format!("xcrun 返回的 {name} 不可执行：{}", path.display()).into());
    }
    Ok(path)
}
