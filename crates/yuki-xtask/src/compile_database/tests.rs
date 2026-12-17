use super::CompileCommand;
use std::path::{Path, PathBuf};

#[cfg(not(miri))]
use super::{read, write};
#[cfg(not(miri))]
use crate::tools::Staging;

#[cfg(not(miri))]
fn temporary_directory() -> Result<Staging, String> {
    Staging::create(&std::env::temp_dir(), "yuki-compile-database")
        .map_err(|error| error.to_string())
}

fn command() -> CompileCommand {
    CompileCommand {
        directory: PathBuf::from("/workspace/build"),
        file: PathBuf::from("../src/main.cpp"),
        arguments: Some(vec!["/opt/clang++".into(), "-c".into(), "main.cpp".into()]),
        command: Some("\"/opt/clang++\" -c main.cpp".into()),
        output: Some("main.o".into()),
    }
}

#[cfg(not(miri))]
#[test]
fn reads_and_writes_both_command_forms_and_optional_output() -> Result<(), String> {
    let root = temporary_directory()?;
    let path = root.path().join("compile_commands.json");
    let expected = vec![command()];

    write(&path, &expected)?;
    let actual = read(&path)?;
    assert_eq!(actual, expected);

    let json = std::fs::read_to_string(&path).map_err(|error| error.to_string())?;
    assert!(json.contains("\"arguments\""));
    assert!(json.contains("\"command\""));
    assert!(json.contains("\"output\""));
    Ok(())
}

#[cfg(not(miri))]
#[test]
fn reads_entries_without_optional_fields() -> Result<(), String> {
    let root = temporary_directory()?;
    let path = root.path().join("compile_commands.json");
    std::fs::write(
        &path,
        r#"[{"directory":"build","file":"main.cpp","arguments":["clang++","-c"]}]"#,
    )
    .map_err(|error| error.to_string())?;

    let commands = read(&path)?;
    assert_eq!(commands.len(), 1);
    assert_eq!(commands[0].command, None);
    assert_eq!(commands[0].output, None);
    Ok(())
}

#[cfg(not(miri))]
#[test]
fn reports_read_parse_and_write_errors() -> Result<(), String> {
    let root = temporary_directory()?;
    assert!(read(&root.path().join("missing.json")).is_err());
    let malformed = root.path().join("malformed.json");
    std::fs::write(&malformed, "not json").map_err(|error| error.to_string())?;
    assert!(read(&malformed).is_err());
    assert!(write(&root.path().join("missing-parent/out.json"), &[command()]).is_err());
    Ok(())
}

#[test]
fn resolves_source_and_prefers_arguments_for_compiler() {
    let mut entry = command();
    assert_eq!(
        entry.source(Path::new("")),
        Path::new("/workspace/build/../src/main.cpp")
    );
    entry.command = Some("\"/different/compiler path\" -c main.cpp".into());
    assert_eq!(
        entry
            .compiler(Path::new(""))
            .unwrap_or_else(|error| panic!("{error}")),
        Path::new("/opt/clang++")
    );
    entry.arguments = None;
    assert_eq!(
        entry
            .compiler(Path::new(""))
            .unwrap_or_else(|error| panic!("{error}")),
        Path::new("/different/compiler path")
    );
}

#[test]
fn parses_quoted_windows_compiler_without_unescaping_backslashes() {
    let entry = CompileCommand {
        directory: PathBuf::from("build"),
        file: PathBuf::from("main.cpp"),
        arguments: None,
        command: Some(r#""C:\Program Files\LLVM\bin\clang++.exe" -c main.cpp"#.into()),
        output: None,
    };
    let compiler = entry
        .compiler(Path::new(""))
        .unwrap_or_else(|error| panic!("{error}"));
    #[cfg(windows)]
    assert!(compiler.is_absolute());
    assert_eq!(
        compiler,
        Path::new(r#"C:\Program Files\LLVM\bin\clang++.exe"#)
    );
}

#[test]
fn rejects_missing_or_malformed_compiler_executables() {
    let mut entry = command();
    entry.arguments = None;
    entry.command = None;
    assert!(entry.compiler(Path::new("")).is_err());

    entry.command = Some("   ".into());
    assert!(entry.compiler(Path::new("")).is_err());
    entry.command = Some("\"/tools/compiler".into());
    assert!(entry.compiler(Path::new("")).is_err());
    entry.command = Some("\"\" -c file.cpp".into());
    assert!(entry.compiler(Path::new("")).is_err());
    entry.command = Some("\"/tools/compiler\"suffix -c".into());
    assert!(entry.compiler(Path::new("")).is_err());

    entry.command = None;
    entry.arguments = Some(vec!["".into()]);
    assert!(entry.compiler(Path::new("")).is_err());
}

#[test]
fn keeps_path_search_names_and_joins_explicit_relative_paths() -> Result<(), String> {
    let mut entry = command();
    entry.arguments = Some(vec!["clang++".into()]);
    assert_eq!(entry.compiler(Path::new(""))?, Path::new("clang++"));
    entry.arguments = Some(vec!["./clang++".into()]);
    assert_eq!(
        entry.compiler(Path::new(""))?,
        entry.directory.join("./clang++")
    );
    entry.arguments = None;
    entry.command = Some("clang++ -c main.cpp".into());
    assert_eq!(entry.compiler(Path::new(""))?, Path::new("clang++"));
    Ok(())
}

#[cfg(unix)]
#[test]
fn rejects_unsupported_posix_escapes_in_compiler_path() {
    let mut entry = command();
    entry.arguments = None;
    for command in [
        r"/opt/LLVM\ tools/clang++ -c main.cpp",
        r#""/opt/LLVM\\tools/clang++" -c main.cpp"#,
        r#""/opt/compiler\" name" -c main.cpp"#,
    ] {
        entry.command = Some(command.into());
        assert!(entry.compiler(Path::new("")).is_err(), "{command}");
    }
}

#[test]
fn resolves_relative_directory_against_database_location() -> Result<(), String> {
    let mut entry = command();
    entry.directory = PathBuf::from("build");
    entry.file = PathBuf::from("../src/main.cpp");
    entry.arguments = Some(vec!["tools/clang++".into()]);
    let database_dir = Path::new("external/build-db");
    assert_eq!(
        entry.source(database_dir),
        database_dir.join("build/../src/main.cpp")
    );
    assert_eq!(
        entry.compiler(database_dir)?,
        database_dir.join("build/tools/clang++")
    );
    Ok(())
}

#[cfg(all(any(unix, windows), not(miri)))]
#[test]
fn failed_serialization_preserves_previous_database() -> crate::Result {
    use std::ffi::OsString;
    use std::fs;
    #[cfg(unix)]
    use std::os::unix::ffi::OsStringExt;
    #[cfg(windows)]
    use std::os::windows::ffi::OsStringExt;

    let root = temporary_directory()?;
    let path = root.path().join("compile_commands.json");
    let original = command();
    write(&path, std::slice::from_ref(&original))?;

    let before = fs::read(&path)?;
    #[cfg(unix)]
    let name = OsString::from_vec(vec![0xff]);
    #[cfg(windows)]
    let name = OsString::from_wide(&[0xd800]);
    let mut invalid = command();
    invalid.file = name.into();
    let error = write(&path, &[command(), invalid])
        .err()
        .ok_or("unexpected publication success")?;
    assert!(error.contains(&path.display().to_string()));
    assert_eq!(fs::read(&path)?, before);
    assert_eq!(read(&path)?, [original]);
    assert_eq!(fs::read_dir(root.path())?.count(), 1);

    let mut replacement = command();
    replacement.output = Some("new.o".into());
    write(&path, std::slice::from_ref(&replacement))?;
    assert_eq!(read(&path)?, [replacement]);
    Ok(())
}

#[cfg(not(miri))]
mod bound {
    use super::*;
    use crate::compile_database::read_bound;
    use std::fs;

    type Result = std::result::Result<(), Box<dyn std::error::Error>>;

    fn entry(tool: &str) -> CompileCommand {
        CompileCommand {
            directory: "work".into(),
            file: "main.cpp".into(),
            arguments: Some(vec![tool.into(), "-O0".into()]),
            command: None,
            output: Some("debug.o".into()),
        }
    }

    #[test]
    fn merging_relative_inputs_preserves_bases_order_and_configurations() -> Result {
        // 以相对路径读入，避免修改测试进程的工作目录。
        let root = Staging::create(Path::new("."), "database test")?;
        let relative = root.path().strip_prefix(std::env::current_dir()?)?;
        let a = relative.join("first/compile_commands.json");
        let b = relative.join("second/compile_commands.json");
        let output = relative.join("merged/compile_commands.json");
        for dir in ["first", "second", "merged"] {
            fs::create_dir(relative.join(dir))?;
        }
        let debug = entry("tool chain/cc");
        let mut release = entry("tool chain/cc");
        release.arguments = Some(vec!["tool chain/cc".into(), "-O3".into()]);
        release.output = Some("release.o".into());
        let mut absolute = entry("cc");
        absolute.directory = root.path().join("absolute work");
        write(&a, &[debug.clone(), release.clone()])?;
        write(&b, &[debug.clone(), absolute.clone()])?;
        assert_eq!(read(&a)?, [debug.clone(), release.clone()]);
        let mut merged = read_bound(&a)?;
        merged.extend(read_bound(&b)?);
        write(&output, &merged)?;

        let entries = read(&output)?;
        let first = root.path().join("first/work");
        let second = root.path().join("second/work");
        let mut other = debug.clone();
        other.directory = second.clone();
        let mut debug = debug;
        debug.directory = first.clone();
        release.directory = first.clone();
        assert_eq!(entries, [debug, release, other, absolute]);
        let out = root.path().join("merged");
        for (entry, base) in entries.iter().zip([&first, &first, &second]) {
            assert_eq!(entry.source(&out), base.join("main.cpp"));
            assert_eq!(entry.compiler(&out)?, base.join("tool chain/cc"));
        }
        assert_eq!(entries[3].compiler(&out)?, Path::new("cc"));
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn binds_at_database_link_and_preserves_parent_after_directory_link() -> Result {
        use std::os::unix::fs::symlink;

        let root = temporary_directory()?;
        let store = root.path().join("store");
        let base = root.path().join("entry");
        let out = root.path().join("merged");
        for dir in [&store, &base, &out] {
            fs::create_dir(dir)?;
        }
        fs::create_dir(store.join("child"))?;
        symlink(store.join("child"), base.join("link"))?;
        let mut linked = entry("./cc");
        linked.directory = "link/..".into();
        let input = base.join("compile_commands.json");
        let real = store.join("compile_commands.json");
        write(&real, &[entry("./cc"), linked])?;
        symlink(real, &input)?;
        let output = out.join("compile_commands.json");
        write(&output, &read_bound(&input)?)?;
        let entries = read(&output)?;
        assert_eq!(entries[0].source(&out), base.join("work/main.cpp"));
        assert_eq!(entries[0].compiler(&out)?, base.join("work/cc"));
        assert_eq!(entries[1].directory, base.join("link/.."));
        assert_eq!(entries[1].directory.canonicalize()?, store.canonicalize()?);
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn windows_keeps_native_absolute_paths_and_rejects_drive_relative_workdirs() -> Result {
        let root = temporary_directory()?;
        let input = root.path().join("compile_commands.json");
        let mut absolute = entry(r"C:\Program Files\LLVM\bin\clang.exe");
        absolute.directory = r"D:\build tree".into();
        write(&input, &[absolute.clone(), entry(r"tools dir\cc.exe")])?;
        let entries = read_bound(&input)?;
        assert_eq!(entries[0], absolute);
        assert_eq!(
            entries[0].compiler(root.path())?,
            Path::new(r"C:\Program Files\LLVM\bin\clang.exe")
        );
        assert_eq!(
            entries[1].compiler(root.path())?,
            root.path().join(r"work\tools dir\cc.exe")
        );
        absolute.directory = r"C:work".into();
        write(&input, &[absolute])?;
        assert!(read_bound(&input).is_err());
        Ok(())
    }
}

#[cfg(not(miri))]
#[test]
fn unchanged_keeps_identity_and_changed_replaces_whole_database() -> crate::Result {
    use std::fs;
    let root = temporary_directory()?;
    let path = root.path().join("compile_commands.json");
    let original = root.path().join("original");
    let mut commands = [command(), command()];
    write(&path, &commands)?;
    fs::hard_link(&path, &original)?;
    let marker = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_600_000_000);
    let set_time = |p: &Path| {
        fs::File::options()
            .write(true)
            .open(p)?
            .set_modified(marker)
    };
    set_time(&path)?;
    write(&path, &commands)?;
    assert_eq!(fs::metadata(&path)?.modified()?, marker);
    // 修改硬链接的时间应同步反映在发布路径上，避免仅凭时间相同误判文件身份。
    fs::File::options()
        .write(true)
        .open(&original)?
        .set_modified(marker + std::time::Duration::from_secs(10))?;
    assert_eq!(
        fs::metadata(&path)?.modified()?,
        fs::metadata(&original)?.modified()?
    );
    commands[1].file = "changed.cpp".into();
    write(&path, &commands)?;
    assert_eq!(read(&path)?, commands);
    assert_eq!(read(&original)?, [command(), command()]);
    Ok(())
}

#[cfg(all(any(unix, windows), not(miri)))]
#[test]
fn symlink_is_replaced_without_touching_target() -> crate::Result {
    #[cfg(unix)]
    use std::os::unix::fs::symlink;
    #[cfg(windows)]
    use std::os::windows::fs::symlink_file as symlink;

    let root = temporary_directory()?;
    let outside = root.path().join("outside");
    let dir = root.path().join("build");
    std::fs::create_dir(&dir)?;
    let path = dir.join("compile_commands.json");
    write(&outside, &[command()])?;
    // 先验证同内容不能短路，再从新的链接验证不同内容不会写穿目标。
    for entries in [vec![command()], vec![]] {
        let link = symlink(&outside, &path);
        #[cfg(windows)]
        if link.as_ref().is_err_and(|e| e.raw_os_error() == Some(1314)) {
            eprintln!("Windows 当前账户无创建符号链接权限，未验证链接替换");
            return Ok(());
        }
        link?;
        write(&path, &entries)?;
        assert!(path.symlink_metadata()?.is_file());
        assert_eq!(read(&path)?, entries);
        assert_eq!(read(&outside)?, [command()]);
        std::fs::remove_file(&path)?;
        assert_eq!(std::fs::read_dir(&dir)?.count(), 0);
    }
    Ok(())
}

#[cfg(not(miri))]
#[test]
fn failed_rename_preserves_occupied_directory_and_cleans_staging() -> crate::Result {
    use std::fs;
    let root = temporary_directory()?;
    let path = root.path().join("compile_commands.json");
    fs::create_dir(&path)?;
    let marker = path.join("keep");
    fs::write(&marker, b"original")?;
    let error = write(&path, &[command()])
        .err()
        .ok_or("unexpected publication success")?;
    assert!(error.contains(&path.display().to_string()));
    assert_eq!(fs::read(marker)?, b"original");
    assert_eq!(fs::read_dir(root.path())?.count(), 1);
    Ok(())
}

#[cfg(not(miri))]
#[test]
fn detects_same_length_change_beyond_first_chunk() -> crate::Result {
    let root = temporary_directory()?;
    let path = root.path().join("compile_commands.json");
    let mut entry = command();
    entry.command = Some("x".repeat(128 * 1024));
    write(&path, std::slice::from_ref(&entry))?;
    let before = std::fs::read(&path)?;
    entry.output = Some("next.o".into());
    write(&path, std::slice::from_ref(&entry))?;
    let after = std::fs::read(&path)?;
    assert_eq!(before.len(), after.len());
    assert_eq!(before[..128 * 1024], after[..128 * 1024]);
    assert_eq!(read(&path)?, [entry]);
    Ok(())
}
