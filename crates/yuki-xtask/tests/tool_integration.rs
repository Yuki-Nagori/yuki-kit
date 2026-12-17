//! 周检使用刚安装的 LLVM、Qt 和已构建的最小 QML 工程。日常验证使用 tool_mocks。
#![cfg(all(feature = "cpp-tools", feature = "qt-tools", not(miri)))]

use std::path::{Path, PathBuf};
use std::{env, fs};

use yuki_xtask::{FormatMode, Result, command, cpp_tools, native_build, qt_tools, tools::Staging};

#[test]
#[ignore = "需要 LLVM_ROOT、QT_ROOT 和 YUKI_TEST_NATIVE_BUILD 指定的 QML 构建目录"]
fn real_cpp_and_qt() -> Result {
    let directory = |key| env::var_os(key).map(PathBuf::from).ok_or(key);
    let llvm = directory("LLVM_ROOT")?.join("bin");
    let qt = directory("QT_ROOT")?.join("bin");
    let build = directory("YUKI_TEST_NATIVE_BUILD")?;
    let fixture = Staging::create(&env::temp_dir(), "native checks")?;
    let cpp = [fixture.path().join("sample file.cpp")];
    let qml = [fixture.path().join("sample file.qml")];
    fs::write(&cpp[0], "int main(){return 0;}\n")?;
    fs::write(&qml[0], "import QtQml\nQtObject{property int value:1}\n")?;
    for mode in [FormatMode::Write, FormatMode::Check] {
        cpp_tools::clang_format(&llvm.join("clang-format"), &cpp, mode)?;
        qt_tools::qmlformat(&qt.join("qmlformat"), &qml, mode)?;
    }

    // 单文件不依赖宿主 SDK 或特定生成器导出的编译数据库。
    command::run(
        cpp_tools::clang_tidy(&llvm.join("clang-tidy"), &build, &cpp[0])?.args([
            "--checks=-*,clang-analyzer-*",
            "--warnings-as-errors=*",
            "--",
            "-std=c++20",
        ]),
    )?;
    command::run(qt_tools::qmllint(Path::new("cmake"), &build).args(["--config", "Release"]))?;
    command::run(native_build::ctest(Path::new("ctest"), &build).args(["-C", "Release"]))
}
