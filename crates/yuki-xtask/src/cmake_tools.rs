//! CMake 工具定位、配置/构建/CTest 命令构造及可选 cmakelang 检查（与 `ninja_tools` 并列）。

#[cfg(feature = "native")]
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::tools;

#[cfg(feature = "cpp-tools")]
mod cmakelang;
#[cfg(feature = "cpp-tools")]
pub use cmakelang::run_cmakelang;

/// 在当前进程 `PATH` 中查找 `cmake` 可执行文件。
pub fn find() -> Option<PathBuf> {
    tools::find_in_path_env("cmake")
}

/// 在当前进程 `PATH` 中查找 `ctest` 可执行文件。
pub fn find_ctest() -> Option<PathBuf> {
    tools::find_in_path_env("ctest")
}

/// 构造 `cmake -S <source> -B <build>` 配置命令。
pub fn configure(cmake: &Path, source: &Path, build: &Path) -> Command {
    let mut cmd = Command::new(cmake);
    cmd.arg("-S").arg(source).arg("-B").arg(build);
    cmd
}

/// 使用已探测的原生工具链构造 CMake 配置命令。
///
/// 写入 `CMAKE_C_COMPILER`、`CMAKE_CXX_COMPILER`；当 `toolchain.kind` 为 `NativeKind::Clang`
/// 且 `sdk_path` 存在时写入 `CMAKE_OSX_SYSROOT`，并调用 `toolchain.apply_env`。
/// Windows 使用 `NativeKind::ClangCl` 时通常应显式传入 `Some("Ninja")` 生成器；
/// 使用 Ninja 生成器时，后续构建命令同样需要调用 `toolchain.apply_env`（Ninja 不会持久化 `INCLUDE`/`LIB`）。
/// 路径参数按原始字节拼接，保留非 UTF-8 路径。
#[cfg(feature = "native")]
pub fn configure_with_toolchain(
    cmake: &Path,
    source: &Path,
    build: &Path,
    generator: Option<&str>,
    toolchain: &crate::native::NativeToolchain,
) -> Command {
    let mut cmd = configure(cmake, source, build);
    if let Some(generator) = generator {
        cmd.arg("-G").arg(generator);
    }
    cmd.arg(cmake_path_define(
        "-DCMAKE_C_COMPILER=",
        &toolchain.c_compiler,
    ));
    cmd.arg(cmake_path_define(
        "-DCMAKE_CXX_COMPILER=",
        &toolchain.cxx_compiler,
    ));
    if toolchain.kind == crate::native::NativeKind::Clang
        && let Some(sdk) = &toolchain.sdk_path
    {
        cmd.arg(cmake_path_define("-DCMAKE_OSX_SYSROOT=", sdk));
    }
    toolchain.apply_env(&mut cmd);
    cmd
}

#[cfg(feature = "native")]
fn cmake_path_define(prefix: &str, path: &Path) -> OsString {
    let mut arg = OsString::from(prefix);
    arg.push(path);
    arg
}

/// 构造 `cmake --build <build> [--parallel <jobs>]` 构建命令。
///
/// 传入 `Some(0)` 时会钳制为 `1`。
pub fn build(cmake: &Path, build: &Path, jobs: Option<usize>) -> Command {
    let mut cmd = Command::new(cmake);
    cmd.arg("--build").arg(build);
    if let Some(count) = jobs {
        cmd.args(["--parallel", &count.max(1).to_string()]);
    }
    cmd
}

/// 构造运行 CTest 的命令，拒绝空测试集并在失败时打印输出。
pub fn ctest(tool: &Path, build: &Path) -> Command {
    let mut process = Command::new(tool);
    process
        .arg("--test-dir")
        .arg(build)
        .args(["--no-tests=error", "--output-on-failure"]);
    process
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use super::*;

    #[test]
    fn configure_build_and_ctest_preserve_paths_and_clamp_jobs() {
        let cmake = Path::new("cmake tool");
        let source = Path::new("src dir");
        let build_dir = Path::new("build dir");
        assert_eq!(
            configure(cmake, source, build_dir)
                .get_args()
                .collect::<Vec<_>>(),
            [
                OsStr::new("-S"),
                source.as_os_str(),
                OsStr::new("-B"),
                build_dir.as_os_str(),
            ]
        );
        assert_eq!(
            build(cmake, build_dir, Some(0))
                .get_args()
                .collect::<Vec<_>>(),
            [
                OsStr::new("--build"),
                build_dir.as_os_str(),
                OsStr::new("--parallel"),
                OsStr::new("1"),
            ]
        );
        assert_eq!(
            build(cmake, build_dir, None).get_args().collect::<Vec<_>>(),
            [OsStr::new("--build"), build_dir.as_os_str()]
        );
        assert_eq!(
            ctest(Path::new("ctest tool"), build_dir)
                .get_args()
                .collect::<Vec<_>>(),
            [
                OsStr::new("--test-dir"),
                build_dir.as_os_str(),
                OsStr::new("--no-tests=error"),
                OsStr::new("--output-on-failure"),
            ]
        );
    }

    #[cfg(feature = "native")]
    #[test]
    fn configure_with_toolchain_sets_compilers_sdk_and_env() {
        use crate::native::{NativeKind, NativeToolchain};

        let clang = NativeToolchain {
            kind: NativeKind::Clang,
            c_compiler: PathBuf::from("/usr/bin/clang"),
            cxx_compiler: PathBuf::from("/usr/bin/clang++"),
            sdk_path: Some(PathBuf::from("/SDKs/MacOSX.sdk")),
            env: Vec::new(),
        };
        let cmd = configure_with_toolchain(
            Path::new("cmake"),
            Path::new("src"),
            Path::new("build"),
            Some("Ninja"),
            &clang,
        );
        assert_eq!(
            cmd.get_args().collect::<Vec<_>>(),
            [
                OsStr::new("-S"),
                OsStr::new("src"),
                OsStr::new("-B"),
                OsStr::new("build"),
                OsStr::new("-G"),
                OsStr::new("Ninja"),
                OsStr::new("-DCMAKE_C_COMPILER=/usr/bin/clang"),
                OsStr::new("-DCMAKE_CXX_COMPILER=/usr/bin/clang++"),
                OsStr::new("-DCMAKE_OSX_SYSROOT=/SDKs/MacOSX.sdk"),
            ]
        );

        let clang_cl = NativeToolchain {
            kind: NativeKind::ClangCl,
            c_compiler: PathBuf::from("C:\\LLVM\\bin\\clang-cl.exe"),
            cxx_compiler: PathBuf::from("C:\\LLVM\\bin\\clang-cl.exe"),
            sdk_path: None,
            env: vec![(OsString::from("INCLUDE"), OsString::from("C:\\VC\\inc"))],
        };
        let win_cmd = configure_with_toolchain(
            Path::new("cmake"),
            Path::new("src"),
            Path::new("build"),
            Some("Ninja"),
            &clang_cl,
        );
        assert!(
            win_cmd
                .get_envs()
                .any(|(k, v)| k == OsStr::new("INCLUDE") && v == Some(OsStr::new("C:\\VC\\inc")))
        );
        assert!(
            !win_cmd
                .get_args()
                .any(|arg| arg.to_string_lossy().starts_with("-DCMAKE_OSX_SYSROOT="))
        );

        let no_sdk = NativeToolchain {
            sdk_path: None,
            ..clang
        };
        let no_gen_cmd = configure_with_toolchain(
            Path::new("cmake"),
            Path::new("src"),
            Path::new("build"),
            None,
            &no_sdk,
        );
        assert!(!no_gen_cmd.get_args().any(|arg| arg == OsStr::new("-G")
            || arg.to_string_lossy().starts_with("-DCMAKE_OSX_SYSROOT=")));

        #[cfg(unix)]
        {
            use std::os::unix::ffi::{OsStrExt, OsStringExt};
            let raw_cc = PathBuf::from(OsString::from_vec(b"/opt/\xff/clang".to_vec()));
            let raw_sdk = PathBuf::from(OsString::from_vec(b"/sdks/\xfe.sdk".to_vec()));
            let raw = NativeToolchain {
                kind: NativeKind::Clang,
                c_compiler: raw_cc,
                cxx_compiler: PathBuf::from("/usr/bin/clang++"),
                sdk_path: Some(raw_sdk),
                env: Vec::new(),
            };
            let args = configure_with_toolchain(
                Path::new("cmake"),
                Path::new("src"),
                Path::new("build"),
                None,
                &raw,
            )
            .get_args()
            .map(|arg| arg.as_bytes().to_vec())
            .collect::<Vec<_>>();
            assert!(args.contains(&b"-DCMAKE_C_COMPILER=/opt/\xff/clang".to_vec()));
            assert!(args.contains(&b"-DCMAKE_OSX_SYSROOT=/sdks/\xfe.sdk".to_vec()));
        }
    }
}
