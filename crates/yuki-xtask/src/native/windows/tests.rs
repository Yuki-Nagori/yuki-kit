use super::*;
use crate::tools::{Staging, write_test_executable};

fn unexpected_lookup() -> Option<PathBuf> {
    panic!("不应查找 Visual Studio")
}

#[test]
fn clang_cl_prefers_process_then_last_msvc_path() -> Result {
    let fixture = Staging::create(&std::env::temp_dir(), "native-path")?;
    let msvc = fixture.path().join("msvc");
    std::fs::create_dir(&msvc)?;
    let bundled = msvc.join("clang-cl.exe");
    write_test_executable(&bundled)?;
    let env = vec![
        ("INCLUDE".into(), "inc".into()),
        ("PATH".into(), "".into()),
        ("Path".into(), msvc.into_os_string()),
    ];
    let from_msvc = discover_clang_cl_from(env.clone(), None, None, unexpected_lookup)?;
    assert_eq!(from_msvc.kind, NativeKind::ClangCl);
    assert_eq!(from_msvc.c_compiler, std::path::absolute(&bundled)?);
    assert_eq!(from_msvc.cxx_compiler, from_msvc.c_compiler);
    assert_eq!(from_msvc.env, env);

    let local = fixture.path().join("clang-cl.exe");
    write_test_executable(&local)?;
    let path = Some(fixture.path().as_os_str());
    let from_user = discover_clang_cl_from(env.clone(), path, None, unexpected_lookup)?;
    assert_eq!(from_user.c_compiler, std::path::absolute(&local)?);
    let explicit = discover_clang_cl_from(env, path, Some(&bundled), unexpected_lookup)?;
    assert_eq!(explicit.c_compiler, bundled);
    Ok(())
}

#[test]
fn clang_cl_checks_visual_studio_when_both_paths_miss() -> Result {
    let fixture = Staging::create(&std::env::temp_dir(), "native-vs")?;
    let bundled = fixture.path().join("clang-cl.exe");
    let lookup = || Some(bundled.clone());
    assert!(discover_clang_cl_from(vec![], None, None, || None).is_err());
    assert!(discover_clang_cl_from(vec![], None, None, lookup).is_err());
    write_test_executable(&bundled)?;
    let env = vec![("LIB".into(), "lib".into())];
    let toolchain = discover_clang_cl_from(env.clone(), None, None, lookup)?;
    assert_eq!(toolchain.c_compiler, bundled);
    assert_eq!(toolchain.env, env);
    Ok(())
}

#[test]
fn explicit_clang_cl_rejects_invalid_files_without_fallback() -> Result {
    let fixture = Staging::create(&std::env::temp_dir(), "native-explicit")?;
    let path = Some(fixture.path().as_os_str());
    let text = fixture.path().join("README.md");
    write_test_executable(&text)?;
    let compiler = fixture.path().join("clang-cl.EXE");
    write_test_executable(&compiler)?;
    let discover =
        |name: &Path| discover_clang_cl_from(vec![], path, Some(name), unexpected_lookup);
    assert_eq!(
        discover(Path::new("clang-cl.EXE"))?.c_compiler,
        std::path::absolute(&compiler)?
    );
    assert!(discover(&text).is_err());
    assert!(discover(Path::new("absent.exe")).is_err());
    assert!(discover(Path::new("missing/clang-cl.EXE")).is_err());
    assert!(discover(&fixture.path().join("missing.exe")).is_err());
    Ok(())
}
