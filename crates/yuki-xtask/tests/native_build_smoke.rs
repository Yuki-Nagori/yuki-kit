//! 使用本机 `cmake`、`ninja`、`ctest` 与系统原生 C/C++ 工具链做最小端到端验证（不依赖 LLVM/Qt 制品）。
#![cfg(all(feature = "native", not(miri)))]

use std::fs;

use yuki_xtask::{Result, cmake_tools, command, native, ninja_tools, tools::Staging};

#[test]
#[ignore = "需要本机 cmake、ninja、ctest 与系统原生 C/C++ 工具链"]
fn configures_builds_tests_and_cleans_minimal_c_cpp_project() -> Result {
    run_project(&native::discover()?)
}

#[cfg(windows)]
#[test]
#[ignore = "需要 Windows MSVC、clang-cl 与 Ninja"]
fn builds_with_clang_cl_and_msvc_sdk() -> Result {
    run_project(&native::discover_with(native::NativeKind::ClangCl)?)
}

fn run_project(toolchain: &native::NativeToolchain) -> Result {
    let cmake = cmake_tools::find().ok_or("未找到 cmake")?;
    let ctest = cmake_tools::find_ctest().ok_or("未找到 ctest")?;
    let ninja = ninja_tools::find().ok_or("未找到 ninja")?;
    assert!(!ninja_tools::version(&ninja)?.is_empty());

    let temp = Staging::create(&std::env::temp_dir(), "native-cmake-ninja")?;
    let src = temp.path().join("src");
    let build = temp.path().join("build");
    fs::create_dir_all(&src)?;
    fs::write(
        src.join("CMakeLists.txt"),
        "cmake_minimum_required(VERSION 3.20)\n\
         project(native_smoke LANGUAGES C CXX)\n\
         add_library(smoke_c STATIC helper.c)\n\
         add_executable(smoke_app main.cpp)\n\
         target_link_libraries(smoke_app PRIVATE smoke_c)\n\
         enable_testing()\n\
         add_test(NAME smoke COMMAND smoke_app)\n",
    )?;
    fs::write(
        src.join("helper.c"),
        "int smoke_value(void) { return 0; }\n",
    )?;
    let compiler_check = if toolchain.kind == native::NativeKind::ClangCl {
        "#if !defined(__clang__) || !defined(_MSC_VER)\n#error expected clang-cl\n#endif\n"
    } else {
        ""
    };
    fs::write(
        src.join("main.cpp"),
        [compiler_check, "#include <cstdio>\nextern \"C\" int smoke_value(void);\nint main() { return smoke_value(); }\n"].concat(),
    )?;

    command::run(&mut cmake_tools::configure_with_toolchain(
        &cmake,
        &src,
        &build,
        Some("Ninja"),
        toolchain,
    ))?;
    let mut build_cmd = ninja_tools::build(&ninja, &build, &[], Some(2))?;
    // Windows Ninja 生成器不会将 MSVC 的 INCLUDE/LIB/LIBPATH 写入 build.ninja，构建时同样需要注入工具链环境。
    toolchain.apply_env(&mut build_cmd);
    command::run(&mut build_cmd)?;
    command::run(&mut cmake_tools::ctest(&ctest, &build))?;

    let targets = command::output(&mut ninja_tools::list_targets(&ninja, &build))?;
    let targets_text = String::from_utf8_lossy(&targets.stdout);
    assert!(targets_text.contains("smoke_app"), "{targets_text}");

    let compdb = command::output(&mut ninja_tools::compdb(&ninja, &build))?;
    let compdb_text = String::from_utf8_lossy(&compdb.stdout);
    assert!(compdb_text.contains("main.cpp"), "{compdb_text}");
    assert!(compdb_text.contains("helper.c"), "{compdb_text}");

    command::run(&mut ninja_tools::clean(&ninja, &build))?;
    Ok(())
}
