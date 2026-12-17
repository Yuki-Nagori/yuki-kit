//! 以测试程序的副本接收原生工具参数，不查找系统安装。

use std::path::Path;
use std::{env, fs, process};

use yuki_platform::host::executable_name;
use yuki_xtask::{
    FormatMode::{Check, Write},
    Result, command, cpp_tools, native_build, qt_tools,
    tools::Staging,
};

fn main() -> Result {
    let exe = env::current_exe()?;
    match exe.file_stem().and_then(|name| name.to_str()) {
        Some(tool @ ("clang-format" | "qmlformat" | "clang-tidy" | "cmake" | "ctest")) => {
            mock(tool)
        }
        _ => verify(&exe),
    }
}

fn mock(tool: &str) -> Result {
    let args = env::args_os().skip(1).collect::<Vec<_>>();
    match (tool, args.as_slice()) {
        ("clang-format", [dry, error, file]) if dry == "--dry-run" && error == "-Werror" => {
            assert!(Path::new(file).is_absolute());
            if fs::read(file)? != b"formatted\n" {
                process::exit(17);
            }
        }
        ("qmlformat", [file]) => {
            assert!(Path::new(file).is_absolute());
            if fs::read(file)? == b"fail" {
                process::exit(17);
            }
            println!("formatted");
        }
        ("clang-format" | "qmlformat", [flag, file]) if flag == "-i" => {
            assert!(Path::new(file).is_absolute());
            fs::write(file, "formatted\n")?;
        }
        ("clang-tidy", [flag, build, source]) if flag == "-p" => {
            assert_eq!(build, "build dir");
            assert_eq!(
                Path::new(source),
                env::current_dir()?.join("source file.cpp")
            );
        }
        ("cmake", _) => assert_eq!(args, ["--build", "build dir", "--target", "all_qmllint"]),
        ("ctest", _) => assert_eq!(
            args,
            [
                "--test-dir",
                "build dir",
                "--no-tests=error",
                "--output-on-failure"
            ]
        ),
        _ => panic!("{tool} 参数异常 {args:?}"),
    }
    Ok(())
}

fn verify(exe: &Path) -> Result {
    let temp = Staging::create(&env::temp_dir(), "mock tools")?;
    let tool = |name: &str| -> Result<_> {
        let path = temp.path().join(executable_name(name));
        fs::copy(exe, &path)?;
        Ok(path)
    };
    let clang = tool("clang-format")?;
    let qml = tool("qmlformat")?;
    let cpp = [temp.path().join("source file.cpp")];
    let view = [temp.path().join("view file.qml")];
    fs::write(&cpp[0], "fail")?;
    fs::write(&view[0], "fail")?;
    for result in [
        cpp_tools::clang_format(&clang, &cpp, Check),
        qt_tools::qmlformat(&qml, &view, Check),
    ] {
        let failure = result
            .err()
            .ok_or("未透传工具失败")?
            .downcast::<command::Failure>()?;
        assert_eq!(failure.status.code(), Some(17));
    }
    assert_eq!(fs::read(&cpp[0])?, b"fail");
    cpp_tools::clang_format(&clang, &cpp, Write)?;
    assert_eq!(fs::read(&cpp[0])?, b"formatted\n");
    cpp_tools::clang_format(&clang, &cpp, Check)?;

    fs::write(&view[0], "unformatted")?;
    let mismatch = qt_tools::qmlformat(&qml, &view, Check)
        .err()
        .ok_or("未识别 QML 格式差异")?;
    assert!(mismatch.to_string().contains("view file.qml"));
    assert_eq!(fs::read(&view[0])?, b"unformatted");
    qt_tools::qmlformat(&qml, &view, Write)?;
    assert_eq!(fs::read(&view[0])?, b"formatted\n");
    fs::write(&view[0], "formatted\r\n")?;
    qt_tools::qmlformat(&qml, &view, Check)?;
    assert_eq!(fs::read(&view[0])?, b"formatted\r\n");

    let build = Path::new("build dir");
    command::run(&mut cpp_tools::clang_tidy(
        &tool("clang-tidy")?,
        build,
        Path::new("source file.cpp"),
    )?)?;
    command::run(&mut qt_tools::qmllint(&tool("cmake")?, build))?;
    command::run(&mut native_build::ctest(&tool("ctest")?, build))
}
