//! 探测或手动选择宿主原生 C/C++ 工具链（Windows MSVC / `clang-cl`、Unix 的 Linux GCC / macOS Clang）。
//!
//! 仅定位已安装的宿主工具，不下载或安装编译器，也不在缺失时回退到 LLVM。

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::str::FromStr;

use serde_json::{Map, Value};
use yuki_platform::host::{HOST_ARCH, HOST_OS, HostOs};

use crate::Result;
use crate::tools::{find_in_paths, usable_executable};

mod unix;
mod windows;

/// 原生 C/C++ 工具链类型。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NativeKind {
    /// Windows MSVC（`cl.exe`）。
    Msvc,
    /// Windows Clang-CL（`clang-cl.exe`，搭配 MSVC Build Tools / Windows SDK 环境）。
    ClangCl,
    /// Linux GCC（`gcc` / `g++`）。
    Gcc,
    /// macOS Clang（`clang` / `clang++`）。
    Clang,
}

impl NativeKind {
    /// 返回工具链的稳定小写标识（`msvc`、`clang-cl`、`gcc`、`clang`）。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Msvc => "msvc",
            Self::ClangCl => "clang-cl",
            Self::Gcc => "gcc",
            Self::Clang => "clang",
        }
    }
}

impl FromStr for NativeKind {
    type Err = String;

    fn from_str(value: &str) -> std::result::Result<Self, Self::Err> {
        match value {
            "msvc" => Ok(Self::Msvc),
            "clang-cl" => Ok(Self::ClangCl),
            "gcc" => Ok(Self::Gcc),
            "clang" => Ok(Self::Clang),
            _ => Err(format!(
                "未知的原生工具链类型：{value:?}（可选：msvc、clang-cl、gcc、clang）"
            )),
        }
    }
}

/// 已探测到的系统原生 C/C++ 工具链信息。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NativeToolchain {
    /// 工具链类型。
    pub kind: NativeKind,
    /// C 编译器可执行文件路径。
    pub c_compiler: PathBuf,
    /// C++ 编译器可执行文件路径。
    pub cxx_compiler: PathBuf,
    /// 平台 SDK 根目录（如 macOS 的 `MacOSX.sdk`）。
    pub sdk_path: Option<PathBuf>,
    /// 需要注入子进程的额外环境变量（如 Windows MSVC 的 `PATH`/`INCLUDE`/`LIB`）。
    pub env: Vec<(OsString, OsString)>,
}

impl NativeToolchain {
    /// 仅按原样注入 `env` 中的条目，不额外设置 `CC`、`CXX` 或 `SDKROOT`。
    pub fn apply_env(&self, command: &mut Command) {
        for (key, value) in &self.env {
            command.env(key, value);
        }
    }

    /// 序列化为结构化 JSON 值。
    ///
    /// # Errors
    /// 任意路径或环境变量键/值不是有效 UTF-8 时返回错误，不做有损替换。
    pub fn to_json_value(&self) -> Result<Value> {
        let mut root = Map::new();
        root.insert(
            "kind".to_owned(),
            Value::String(self.kind.as_str().to_owned()),
        );
        root.insert(
            "cc".to_owned(),
            Value::String(path_to_utf8("cc", &self.c_compiler)?),
        );
        root.insert(
            "cxx".to_owned(),
            Value::String(path_to_utf8("cxx", &self.cxx_compiler)?),
        );
        let sdk = match &self.sdk_path {
            Some(path) => Value::String(path_to_utf8("sdk", path)?),
            None => Value::Null,
        };
        root.insert("sdk".to_owned(), sdk);
        let mut env_map = Map::new();
        for (key, value) in &self.env {
            let key = os_str_to_utf8("环境变量名", key)?;
            let value = os_str_to_utf8(&format!("环境变量 {key}"), value)?;
            env_map.insert(key, Value::String(value));
        }
        root.insert("env".to_owned(), Value::Object(env_map));
        Ok(Value::Object(root))
    }
}

/// 返回指定宿主操作系统默认的原生工具链类型。
///
/// # Errors
/// 未登记的宿主操作系统返回错误。
pub fn native_kind_for_os(os: HostOs) -> Result<NativeKind> {
    match os {
        HostOs::Windows => Ok(NativeKind::Msvc),
        HostOs::Linux => Ok(NativeKind::Gcc),
        HostOs::Macos => Ok(NativeKind::Clang),
        HostOs::Other => Err(format!("未登记系统原生 C/C++ 工具链：{os:?}").into()),
    }
}

/// 探测当前宿主默认的原生 C/C++ 工具链。
///
/// - Windows：通过 MSVC Build Tools 查找 `cl.exe` 与环境变量（先查 MSVC 环境 `PATH`，再回退进程 `PATH`）。
/// - Linux：在 `PATH` 中查找 `gcc` 与 `g++`。
/// - macOS：通过 `xcrun` 查找 `clang`、`clang++` 与 macOS SDK。
///
/// # Errors
/// 当前宿主不受支持、编译器或 SDK 缺失、或探测命令失败时返回错误。
pub fn discover() -> Result<NativeToolchain> {
    discover_with(native_kind_for_os(HOST_OS)?)
}

/// 手动选择并探测指定的原生 C/C++ 工具链。
///
/// Windows 支持 `Msvc` 和 `ClangCl`（后者复用 MSVC / Windows SDK 环境，
/// 查找 `clang-cl.exe` 时优先搜索进程 `PATH`，再回退 MSVC 环境 `PATH`）；
/// Linux 支持 `Gcc`；macOS 支持 `Clang`。
///
/// # Errors
/// 所选工具链不支持当前宿主、编译器或 SDK 缺失、或探测命令失败时返回错误。
pub fn discover_with(kind: NativeKind) -> Result<NativeToolchain> {
    validate_kind_for_os(HOST_OS, kind)?;
    match kind {
        NativeKind::Msvc => windows::discover_msvc(HOST_ARCH),
        NativeKind::ClangCl => windows::discover_clang_cl(HOST_ARCH, None),
        NativeKind::Gcc => unix::linux::discover_gcc(std::env::var_os("PATH").as_deref()),
        NativeKind::Clang => unix::macos::discover_clang(),
    }
}

/// 在 Windows 上手动指定 `clang-cl.exe` 路径，并搭配 MSVC Build Tools / Windows SDK 环境。
///
/// 绝对路径直接校验该文件；带父目录的相对路径先校验该文件，再经 `std::path::absolute`
/// 转为绝对路径；裸文件名按进程 `PATH` 及 MSVC 环境 `PATH` 的顺序查找。
///
/// # Errors
/// 当前宿主不是 Windows、目标架构不受支持、MSVC 环境缺失或指定的 `clang-cl` 不可用时返回错误。
pub fn discover_clang_cl_at(path: &Path) -> Result<NativeToolchain> {
    validate_kind_for_os(HOST_OS, NativeKind::ClangCl)?;
    windows::discover_clang_cl(HOST_ARCH, Some(path))
}

fn validate_kind_for_os(os: HostOs, kind: NativeKind) -> Result {
    let supported = matches!(
        (os, kind),
        (HostOs::Windows, NativeKind::Msvc | NativeKind::ClangCl)
            | (HostOs::Linux, NativeKind::Gcc)
            | (HostOs::Macos, NativeKind::Clang)
    );
    if supported {
        Ok(())
    } else {
        Err(format!("工具链 {} 不支持当前宿主 {os:?}", kind.as_str()).into())
    }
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

fn path_to_utf8(label: &str, path: &Path) -> Result<String> {
    os_str_to_utf8(label, path.as_os_str())
}

fn os_str_to_utf8(label: &str, value: &OsStr) -> Result<String> {
    value
        .to_str()
        .map(str::to_owned)
        .ok_or_else(|| format!("{label}包含非 UTF-8 字符，无法输出 JSON").into())
}

#[cfg(test)]
mod tests;
