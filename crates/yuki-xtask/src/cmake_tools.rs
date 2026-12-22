//! CMake 工具定位、配置/构建/CTest 命令构造及可选 cmakelang 检查（与 `ninja_tools` 并列）。

#[cfg(feature = "native")]
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

#[cfg(feature = "cpp-tools")]
use crate::Result;
use crate::tools;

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
#[cfg(feature = "cpp-tools")]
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

    #[cfg(feature = "cpp-tools")]
    #[test]
    fn empty_install_batch_does_not_invoke_tool() -> Result {
        run_cmakelang(Command::new("unused"), None, &[], |_| {
            Err("empty batch executed".into())
        })
    }

    #[cfg(feature = "cpp-tools")]
    #[test]
    fn ordinary_files_keep_configuration_discovery() -> Result {
        let files = [PathBuf::from("-file.cmake")];
        run_cmakelang(Command::new("cmake-lint"), None, &files, |cmd| {
            assert_eq!(cmd.get_args().collect::<Vec<_>>(), ["--", "-file.cmake"]);
            Ok(())
        })
    }

    #[cfg(all(feature = "cpp-tools", not(miri)))]
    #[test]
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
