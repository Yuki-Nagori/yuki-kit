//! `xtask native` 与 `provision --native` 的参数校验与输出契约。
#![cfg(feature = "native")]

use std::process::Command;

#[test]
fn native_rejects_extra_args_and_has_no_independent_cache() -> std::io::Result<()> {
    for args in [
        &["native", "--unknown"][..],
        &["native", "--json", "--extra"][..],
        &["native", "--json", "--json"][..],
        &["native", "--kind"][..],
        &["native", "--kind", "llvm"][..],
        &["native", "--kind", "gcc", "--kind", "clang"][..],
        &["native", "--kind", "gcc", "--clang-cl", "clang-cl.exe"][..],
        &["native", "--clang-cl", "a", "--clang-cl", "b"][..],
        &["native", "--clang-cl", "--json"][..],
        &["native", "--clang-cl", ""][..],
        &["native", "--clang-cl"][..],
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_xtask"))
            .args(args)
            .output()?;
        assert!(!output.status.success(), "{args:?}: {output:?}");
        assert!(output.stdout.is_empty(), "{args:?}: {output:?}");
    }
    #[cfg(not(windows))]
    for args in [
        &["native", "--kind", "clang-cl"][..],
        &["native", "--clang-cl", "clang-cl"][..],
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_xtask"))
            .args(args)
            .output()?;
        assert!(!output.status.success(), "{args:?}: {output:?}");
        assert!(output.stdout.is_empty(), "{args:?}: {output:?}");
    }
    let cache_info = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args(["provision", "--native", "--cache-info"])
        .output()?;
    assert!(!cache_info.status.success(), "{cache_info:?}");
    assert!(cache_info.stdout.is_empty(), "{cache_info:?}");
    assert!(
        String::from_utf8_lossy(&cache_info.stderr).contains("没有独立缓存"),
        "{cache_info:?}"
    );
    Ok(())
}

#[test]
#[ignore = "需要宿主 C/C++ 工具链，由 CI native-toolchain 执行"]
fn native_reports_matching_key_value_json_and_provision_output() -> yuki_xtask::Result {
    let expected = yuki_xtask::native::discover()?;
    assert!(expected.c_compiler.is_file());
    assert!(expected.cxx_compiler.is_file());
    #[cfg(target_os = "macos")]
    {
        assert_eq!(expected.kind, yuki_xtask::native::NativeKind::Clang);
        assert!(expected.sdk_path.as_ref().is_some_and(|sdk| sdk.is_dir()));
    }
    let plain = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .arg("native")
        .output()?;
    assert!(plain.status.success(), "{plain:?}");
    let mut expected_plain = format!(
        "kind={}\ncc={}\ncxx={}\n",
        expected.kind.as_str(),
        expected.c_compiler.display(),
        expected.cxx_compiler.display()
    );
    if let Some(sdk) = &expected.sdk_path {
        expected_plain.push_str(&format!("sdk={}\n", sdk.display()));
    }
    assert_eq!(String::from_utf8_lossy(&plain.stdout), expected_plain);

    let json = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args(["native", "--json"])
        .output()?;
    assert!(json.status.success(), "{json:?}");
    assert_eq!(
        String::from_utf8_lossy(&json.stdout),
        format!("{}\n", expected.to_json_value()?)
    );

    let provision = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args(["provision", "--native"])
        .output()?;
    assert!(provision.status.success(), "{provision:?}");
    let stderr = String::from_utf8_lossy(&provision.stderr);
    assert!(stderr.contains("Native"), "{stderr}");
    assert!(stderr.contains("本地命中=由工具链管理"), "{stderr}");
    Ok(())
}

#[cfg(windows)]
#[test]
#[ignore = "需要 Windows MSVC 和 clang-cl"]
fn clang_cl_selection_respects_explicit_paths() -> yuki_xtask::Result {
    let selected = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args(["native", "--kind", "clang-cl"])
        .output()?;
    assert!(selected.status.success(), "{selected:?}");
    let text = std::str::from_utf8(&selected.stdout)?;
    assert_eq!(text.lines().next(), Some("kind=clang-cl"));
    let compiler = text
        .lines()
        .find_map(|line| line.strip_prefix("cc="))
        .ok_or("缺少 clang-cl 路径")?;
    let explicit = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args(["native", "--clang-cl", compiler])
        .output()?;
    assert!(explicit.status.success(), "{explicit:?}");
    assert_eq!(explicit.stdout, selected.stdout);

    let invalid = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args(["native", "--clang-cl", "Cargo.toml"])
        .output()?;
    assert!(!invalid.status.success());
    assert!(invalid.stdout.is_empty());
    assert!(String::from_utf8_lossy(&invalid.stderr).contains(".exe"));
    Ok(())
}
