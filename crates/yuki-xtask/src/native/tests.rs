#[cfg(not(miri))]
use std::fs;
use std::str::FromStr;

use super::*;

#[test]
fn kind_strings_parsing_and_host_mapping_cover_all_platforms() -> Result {
    assert_eq!(native_kind_for_os(HostOs::Windows)?.as_str(), "msvc");
    assert_eq!(native_kind_for_os(HostOs::Linux)?.as_str(), "gcc");
    assert_eq!(native_kind_for_os(HostOs::Macos)?.as_str(), "clang");
    assert!(native_kind_for_os(HostOs::Other).is_err());

    for (text, expected) in [
        ("msvc", NativeKind::Msvc),
        ("clang-cl", NativeKind::ClangCl),
        ("gcc", NativeKind::Gcc),
        ("clang", NativeKind::Clang),
    ] {
        assert_eq!(NativeKind::from_str(text), Ok(expected));
        assert_eq!(expected.as_str(), text);
    }
    assert!(NativeKind::from_str("llvm").is_err());

    assert!(validate_kind_for_os(HostOs::Windows, NativeKind::Msvc).is_ok());
    assert!(validate_kind_for_os(HostOs::Windows, NativeKind::ClangCl).is_ok());
    assert!(validate_kind_for_os(HostOs::Windows, NativeKind::Gcc).is_err());
    assert!(validate_kind_for_os(HostOs::Linux, NativeKind::Gcc).is_ok());
    assert!(validate_kind_for_os(HostOs::Linux, NativeKind::ClangCl).is_err());
    assert!(validate_kind_for_os(HostOs::Macos, NativeKind::Clang).is_ok());
    assert!(validate_kind_for_os(HostOs::Macos, NativeKind::ClangCl).is_err());

    assert_eq!(
        windows::msvc_target_for_arch("x86_64")?,
        "x86_64-pc-windows-msvc"
    );
    assert_eq!(
        windows::msvc_target_for_arch("aarch64")?,
        "aarch64-pc-windows-msvc"
    );
    assert!(windows::msvc_target_for_arch("riscv64").is_err());
    Ok(())
}

#[cfg(not(windows))]
#[test]
fn clang_cl_is_rejected_on_non_windows_hosts() {
    assert!(discover_with(NativeKind::ClangCl).is_err());
    assert!(discover_clang_cl_at(Path::new("clang-cl")).is_err());
}

#[test]
fn apply_env_injects_entries_without_touching_sdkroot() {
    let toolchain = NativeToolchain {
        kind: NativeKind::Msvc,
        c_compiler: PathBuf::from("cl.exe"),
        cxx_compiler: PathBuf::from("cl.exe"),
        sdk_path: Some(PathBuf::from("/sdk")),
        env: vec![
            (OsString::from("INCLUDE"), OsString::from("C:\\inc")),
            (OsString::from("LIB"), OsString::from("C:\\lib")),
        ],
    };
    let mut cmd = Command::new("cmake");
    toolchain.apply_env(&mut cmd);
    let envs = cmd.get_envs().collect::<Vec<_>>();
    assert!(envs.contains(&(OsStr::new("INCLUDE"), Some(OsStr::new("C:\\inc")))));
    assert!(envs.contains(&(OsStr::new("LIB"), Some(OsStr::new("C:\\lib")))));
    assert!(!envs.iter().any(|(key, _)| *key == OsStr::new("SDKROOT")));
}

#[test]
fn json_output_preserves_fields_and_rejects_non_utf8() -> Result {
    let toolchain = NativeToolchain {
        kind: NativeKind::Clang,
        c_compiler: PathBuf::from("/usr/bin/clang"),
        cxx_compiler: PathBuf::from("/usr/bin/clang++"),
        sdk_path: Some(PathBuf::from("/SDKs/MacOSX.sdk")),
        env: vec![(OsString::from("FOO"), OsString::from("bar"))],
    };
    let value = toolchain.to_json_value()?;
    assert_eq!(value["kind"], "clang");
    assert_eq!(value["cc"], "/usr/bin/clang");
    assert_eq!(value["cxx"], "/usr/bin/clang++");
    assert_eq!(value["sdk"], "/SDKs/MacOSX.sdk");
    assert_eq!(value["env"]["FOO"], "bar");

    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        let bad = PathBuf::from(OsString::from_vec(b"/tmp/\xff".to_vec()));
        let bad_os = OsString::from_vec(b"bad\xff".to_vec());
        for invalid in [
            NativeToolchain {
                c_compiler: bad.clone(),
                ..toolchain.clone()
            },
            NativeToolchain {
                cxx_compiler: bad.clone(),
                ..toolchain.clone()
            },
            NativeToolchain {
                sdk_path: Some(bad),
                ..toolchain.clone()
            },
            NativeToolchain {
                env: vec![(bad_os.clone(), OsString::from("val"))],
                ..toolchain.clone()
            },
            NativeToolchain {
                env: vec![(OsString::from("KEY"), bad_os)],
                ..toolchain
            },
        ] {
            assert!(invalid.to_json_value().is_err());
        }
    }
    Ok(())
}

#[cfg(not(miri))]
#[test]
fn discover_gcc_and_clang_cl_resolution_handle_paths_and_failures() -> Result {
    let fixture = crate::tools::Staging::create(&std::env::temp_dir(), "native-discover")?;
    let first = fixture.path().join("first");
    let second = fixture.path().join("second");
    let msvc_bin = fixture.path().join("msvc");
    fs::create_dir_all(&first)?;
    fs::create_dir_all(&second)?;
    fs::create_dir_all(&msvc_bin)?;

    // 空文件在所有平台上都不可用；Unix 上非可执行非空文件同样应被跳过。
    let empty = first.join("gcc");
    fs::write(&empty, b"")?;
    #[cfg(unix)]
    {
        let non_exec = first.join("g++");
        fs::write(&non_exec, b"not executable")?;
    }
    let exec_gcc = second.join("gcc");
    let exec_gxx = second.join("g++");
    crate::tools::write_test_executable(&exec_gcc)?;
    crate::tools::write_test_executable(&exec_gxx)?;

    let path_env = std::env::join_paths([Path::new(""), first.as_path(), second.as_path()])?;
    let gcc = unix::linux::discover_gcc(Some(&path_env))?;
    assert_eq!(gcc.kind, NativeKind::Gcc);
    let abs_gcc = std::path::absolute(&exec_gcc)?;
    assert_eq!(gcc.c_compiler, abs_gcc);
    assert_eq!(gcc.cxx_compiler, std::path::absolute(&exec_gxx)?);
    assert!(gcc.sdk_path.is_none());
    assert!(gcc.env.is_empty());

    // 缺少 g++ 时必须报错，不能静默回退。
    fs::remove_file(&exec_gxx)?;
    assert!(unix::linux::discover_gcc(Some(&path_env)).is_err());
    assert!(unix::linux::discover_gcc(None).is_err());

    // 相对编译器名应按优先顺序解析，并遵循大小写不敏感匹配与后写覆盖语义。
    let env = vec![
        (OsString::from("PATH"), OsString::from(first.as_os_str())),
        (OsString::from("Path"), path_env.clone()),
    ];
    assert_eq!(
        resolve_tool_path(Path::new("gcc"), env_path_value(&env), None),
        Some(abs_gcc.clone())
    );
    assert_eq!(
        resolve_tool_path(Path::new("gcc"), None, Some(&path_env)),
        Some(abs_gcc.clone())
    );
    assert_eq!(
        resolve_tool_path(Path::new("missing"), env_path_value(&env), None),
        None
    );
    // 带父目录的相对路径不得丢弃父目录去 PATH 查找。
    assert_eq!(
        resolve_tool_path(Path::new("nonexistent/gcc"), env_path_value(&env), None),
        None
    );
    assert_eq!(
        resolve_tool_path(&abs_gcc, None, None),
        Some(abs_gcc.clone())
    );

    // clang-cl 组合保留 MSVC 环境变量，并优先选择进程 PATH，其次回退 MSVC env PATH。
    let clang_cl_name = yuki_platform::host::executable_name("clang-cl");
    let user_clang_cl = second.join(&clang_cl_name);
    let vs_clang_cl = msvc_bin.join(&clang_cl_name);
    crate::tools::write_test_executable(&vs_clang_cl)?;
    let msvc_env = vec![
        (OsString::from("INCLUDE"), OsString::from("C:\\inc")),
        (OsString::from("Path"), OsString::from(msvc_bin.as_os_str())),
    ];
    let from_msvc = windows::discover_clang_cl_from(msvc_env.clone(), None, None)?;
    assert_eq!(from_msvc.kind, NativeKind::ClangCl);
    assert_eq!(from_msvc.c_compiler, std::path::absolute(&vs_clang_cl)?);
    assert_eq!(from_msvc.cxx_compiler, std::path::absolute(&vs_clang_cl)?);
    assert_eq!(from_msvc.env, msvc_env);

    crate::tools::write_test_executable(&user_clang_cl)?;
    let from_user = windows::discover_clang_cl_from(msvc_env.clone(), Some(&path_env), None)?;
    assert_eq!(from_user.c_compiler, std::path::absolute(&user_clang_cl)?);

    let explicit = windows::discover_clang_cl_from(msvc_env.clone(), None, Some(&vs_clang_cl))?;
    assert_eq!(explicit.c_compiler, std::path::absolute(&vs_clang_cl)?);
    assert!(
        windows::discover_clang_cl_from(msvc_env, None, Some(&fixture.path().join("absent")))
            .is_err()
    );

    // 符号链接目标必须跟随解析，拒绝悬空链接和指向空文件的链接。
    #[cfg(unix)]
    {
        let link_dir = fixture.path().join("links");
        fs::create_dir_all(&link_dir)?;
        let valid_link = link_dir.join("valid-gcc");
        let dangling_link = link_dir.join("dangling-gcc");
        let empty_link = link_dir.join("empty-gcc");
        std::os::unix::fs::symlink(&exec_gcc, &valid_link)?;
        std::os::unix::fs::symlink(fixture.path().join("missing"), &dangling_link)?;
        std::os::unix::fs::symlink(&empty, &empty_link)?;
        assert!(usable_executable(&valid_link));
        assert!(!usable_executable(&dangling_link));
        assert!(!usable_executable(&empty_link));
    }

    // Provision 集成契约：Tool::Native 不导出独立缓存。
    let project = crate::paths::Project::from_root(fixture.path().to_path_buf())?;
    assert_eq!(crate::provision::Tool::Native.cache(&project)?, None);
    Ok(())
}

#[cfg(all(target_os = "macos", not(miri)))]
#[test]
#[ignore = "需要 macOS Xcode Command Line Tools，由 CI native-toolchain 执行"]
fn macos_host_discovers_system_clang_and_sdk() -> Result {
    let toolchain = discover()?;
    assert_eq!(toolchain.kind, NativeKind::Clang);
    assert!(toolchain.c_compiler.is_file());
    assert!(toolchain.cxx_compiler.is_file());
    assert!(toolchain.sdk_path.as_ref().is_some_and(|sdk| sdk.is_dir()));
    Ok(())
}
