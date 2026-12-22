//! Linux 原生 C/C++ 工具链探测（`PATH` 中的 `gcc` 与 `g++`）。

use std::ffi::OsStr;

use super::super::{NativeKind, NativeToolchain};
use crate::Result;
use crate::tools::find_in_paths;

pub(in crate::native) fn discover_gcc(path_env: Option<&OsStr>) -> Result<NativeToolchain> {
    let c_compiler = find_in_paths(path_env, OsStr::new("gcc"))
        .ok_or("未在 PATH 中找到 gcc；请安装 GCC 工具链后重试")?;
    let cxx_compiler = find_in_paths(path_env, OsStr::new("g++"))
        .ok_or("未在 PATH 中找到 g++；请安装 G++ 工具链后重试")?;
    Ok(NativeToolchain {
        kind: NativeKind::Gcc,
        c_compiler,
        cxx_compiler,
        sdk_path: None,
        env: Vec::new(),
    })
}
