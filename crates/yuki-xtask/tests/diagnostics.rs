//! 用同一个 Rust 可执行文件模拟 rustup、Cargo 和覆盖率工具，隔离 PATH 和缓存。

use std::env;
use std::fs;
use std::path::Path;
use std::process::Command;

use serde_json::json;
use yuki_platform::host::executable_name;
use yuki_xtask::{Result, diagnostics, paths::Project, tools::Staging};

fn main() -> Result {
    let exe = env::current_exe()?;
    if env::var_os("YUKI_DIAGNOSTIC_CHILD").is_some() {
        let args = env::args().skip(1).collect::<Vec<_>>();
        return match exe.file_stem().and_then(|name| name.to_str()) {
            Some("rustup") | Some("cargo") | Some("cargo-llvm-cov") => tool(&args),
            #[cfg(feature = "compiler-cache")]
            Some(name @ ("ccache" | "sccache")) => {
                assert_eq!(args, ["--show-stats"]);
                let directory = env::var_os(if name == "ccache" {
                    "CCACHE_DIR"
                } else {
                    "SCCACHE_DIR"
                });
                assert_eq!(directory, Some("objects".into()));
                if Path::new("fail-stats").exists() {
                    return Err("stats failed".into());
                }
                println!("hit");
                Ok(())
            }
            Some("cargo-deny") => {
                assert_eq!(
                    args,
                    [
                        "--all-features",
                        "--config",
                        "deny.toml",
                        "check",
                        "--hide-inclusion-graph"
                    ]
                );
                if Path::new("fail-audit").exists() {
                    return Err("模拟拒绝依赖".into());
                }
                Ok(())
            }
            _ => check_diagnostics(),
        };
    }

    let temp = Staging::create(&env::temp_dir(), "yuki-diagnostics")?;
    for name in ["rustup", "cargo"] {
        fs::copy(&exe, temp.path().join(executable_name(name)))?;
    }
    let output = Command::new(exe)
        .current_dir(temp.path())
        .env("YUKI_DIAGNOSTIC_CHILD", "1")
        .env("PATH", temp.path())
        .output()?;
    assert!(output.status.success(), "{output:?}");
    let log = String::from_utf8(output.stderr)?;
    assert_eq!(log.matches("cargo-deny 本地工具安装耗时").count(), 1);
    assert_eq!(log.matches("cargo-deny 本地工具缓存命中").count(), 1);
    assert_eq!(log.matches("cargo-deny 四项审计耗时").count(), 2);
    assert!(
        temp.path()
            .join("target/rust-coverage/summary.txt")
            .is_file()
    );
    Ok(())
}

fn check_diagnostics() -> Result {
    let project = Project::from_root(env::current_dir()?)?;
    check_provision(&project)?;
    #[cfg(feature = "compiler-cache")]
    check_stats()?;
    for (mode, expected) in [
        (diagnostics::MiriMode::Quick, Some("1")),
        (diagnostics::MiriMode::Full, None),
    ] {
        let cmd = mode.command(&project);
        let envs: std::collections::HashMap<_, _> = cmd.get_envs().collect();
        assert_eq!(
            envs.get(std::ffi::OsStr::new("YUKI_MIRI_SMALL")).copied(),
            Some(expected.map(std::ffi::OsStr::new))
        );
        for key in ["MIRIFLAGS", "MIRI", "MIRI_LIB_SRC", "MIRI_NO_STD"] {
            assert_eq!(envs.get(std::ffi::OsStr::new(key)), Some(&None));
        }
        mode.run(
            &project,
            &diagnostics::MiriSpec {
                lib_packages: &["demo"],
                bin_targets: &[("demo", "demo-bin")],
            },
        )?;
    }
    for home in [
        diagnostics::MiriHome::Shared,
        diagnostics::MiriHome::Isolated,
    ] {
        for mode in [diagnostics::MiriMode::Quick, diagnostics::MiriMode::Full] {
            let cmd = home.command(&project, mode);
            let envs: std::collections::HashMap<_, _> = cmd.get_envs().collect();
            let isolated = home == diagnostics::MiriHome::Isolated;
            let target = project.root().join(if isolated {
                "target/miri-isolated"
            } else {
                "target/miri"
            });
            assert_eq!(
                envs.get(std::ffi::OsStr::new("CARGO_TARGET_DIR"))
                    .copied()
                    .flatten(),
                Some(target.as_os_str())
            );
            if isolated {
                let rustup = project.cache().join("miri/rustup");
                assert_eq!(
                    envs.get(std::ffi::OsStr::new("RUSTUP_HOME"))
                        .copied()
                        .flatten(),
                    Some(rustup.as_os_str())
                );
            }
            home.run(
                &project,
                mode,
                &diagnostics::MiriSpec {
                    lib_packages: &["demo"],
                    bin_targets: &[("demo", "demo-bin")],
                },
            )?;
        }
    }
    let cmd = diagnostics::miri_command(&project);
    assert!(
        cmd.get_envs()
            .any(|(key, value)| key == "YUKI_MIRI_SMALL" && value.is_none())
    );
    diagnostics::miri(
        &project,
        &diagnostics::MiriSpec {
            lib_packages: &["demo"],
            bin_targets: &[],
        },
    )?;
    fs::write("fail-miri", "1")?;
    assert!(
        diagnostics::MiriMode::Quick
            .run(
                &project,
                &diagnostics::MiriSpec {
                    lib_packages: &["demo"],
                    bin_targets: &[],
                }
            )
            .is_err()
    );
    fs::remove_file("fail-miri")?;
    diagnostics::dependency_audit(&project, "deny.toml")?;
    fs::write("fail-audit", "1")?;
    assert!(diagnostics::dependency_audit(&project, "deny.toml").is_err());

    fs::write("fail-miri", "1")?;
    assert!(
        diagnostics::MiriHome::Isolated
            .run(
                &project,
                diagnostics::MiriMode::Full,
                &diagnostics::MiriSpec {
                    lib_packages: &["demo"],
                    bin_targets: &[],
                }
            )
            .is_err()
    );
    fs::remove_file("fail-miri")?;
    assert!(diagnostics::prepare_coverage(&project)?.is_file());
    diagnostics::coverage(&project, 85.0)?;
    let path = "target/rust-coverage/summary.txt";
    let summary = fs::read_to_string(path)?;
    assert!(
        summary.split_whitespace().any(|word| word == "9/10"),
        "{summary}"
    );
    assert!(summary.contains("含内联测试"), "{summary}");

    fs::write("invalid-metrics", "1")?;
    let error = diagnostics::coverage(&project, 85.0)
        .err()
        .ok_or("应拒绝缺少行数的报告")?;
    assert!(error.to_string().contains("lines.count"), "{error}");
    assert_eq!(fs::read_to_string(path)?, summary);
    Ok(())
}

#[cfg(feature = "compiler-cache")]
fn check_stats() -> Result {
    use yuki_xtask::compiler_cache::{Backend, CompilerCache};
    for (backend, name) in [(Backend::Ccache, "ccache"), (Backend::Sccache, "sccache")] {
        let cache = CompilerCache {
            backend,
            executable: env::current_dir()?.join(executable_name(name)),
            directory: "objects".into(),
            max_size: None,
        };
        assert!(cache.stats().is_err());
        fs::copy(env::current_exe()?, &cache.executable)?;
        assert_eq!(String::from_utf8(cache.stats()?.stdout)?.trim(), "hit");
        fs::write("fail-stats", "")?;
        assert!(
            cache
                .stats()
                .is_err_and(|e| e.to_string().contains("stats failed"))
        );
        fs::remove_file("fail-stats")?;
    }
    Ok(())
}

fn check_provision(project: &Project) -> Result {
    use yuki_xtask::{
        provision::{Provision, Tool},
        tools::CargoTool,
    };

    let spec = CargoTool {
        crate_name: "example",
        binary_name: "example",
        version: "1.2.3",
    };
    let tool = Tool::Cargo(spec);
    let broken = Tool::Cargo(CargoTool {
        binary_name: "absent",
        crate_name: "incomplete",
        ..spec
    });
    let invalid = Tool::Cargo(CargoTool {
        crate_name: "../escape",
        ..spec
    });
    assert!(
        Provision::new(project)
            .when(false, invalid)
            .run()?
            .is_empty()
    );
    let cache = tool.cache(project)?.ok_or("缺少缓存标识")?;
    assert!(!cache.directory.exists());
    assert!(
        Provision::new(project)
            .require(tool)
            .require(invalid)
            .run()
            .is_err()
    );
    let conflict = Tool::Cargo(CargoTool {
        binary_name: "different",
        ..spec
    });
    assert!(
        Provision::new(project)
            .require(tool)
            .require(conflict)
            .run()
            .is_err()
    );
    assert!(!cache.directory.exists());

    let mut ready = Vec::new();
    let plan = Provision::new(project)
        .require(tool)
        .require(tool)
        .require(broken);
    assert_eq!(plan.tools(), &[tool, broken]);
    assert!(
        plan.run_each(|item| {
            ready.push(item);
            Ok(())
        })
        .is_err()
    );
    assert_eq!(ready.len(), 1);
    assert_eq!(ready[0].cache.as_ref(), Some(&cache));
    assert_eq!(ready[0].cached, Some(false));
    assert!(
        !broken
            .cache(project)?
            .ok_or("缺少失败项缓存标识")?
            .directory
            .exists()
    );
    let binary = ready[0].path.as_ref().ok_or("缺少安装路径")?;
    let warm = Provision::new(project).require(tool).run()?;
    assert_eq!(warm[0].cached, Some(true));
    fs::write(binary, [])?;
    let repaired = Provision::new(project).require(tool).run()?;
    assert_eq!(repaired[0].cached, Some(false));
    assert!(binary.metadata()?.len() > 0);
    let error = Provision::new(project)
        .require(tool)
        .require(broken)
        .run_each(|_| Err("发布中止".into()))
        .err()
        .ok_or("应中止")?;
    assert_eq!(error.to_string(), "发布中止");

    let shared = Tool::Miri(diagnostics::MiriHome::Shared);
    let isolated = Tool::Miri(diagnostics::MiriHome::Isolated);
    assert!(shared.cache(project)?.is_none());
    assert_eq!(
        isolated.cache(project)?.ok_or("缺少隔离缓存")?.directory,
        project.cache().join("miri/rustup")
    );
    let cov = Tool::Cargo(yuki_xtask::tools::LLVM_COV);
    for (first, second) in [(cov, Tool::Coverage), (Tool::Coverage, cov)] {
        assert_eq!(
            Provision::new(project)
                .require(first)
                .require(second)
                .tools(),
            &[Tool::Coverage]
        );
    }
    let source = Path::new("lib/rustlib/src/rust/library/core/src/lib.rs");
    assert!(Provision::new(project).require(isolated).run().is_err());
    fs::create_dir_all(source.parent().ok_or("缺少目录")?)?;
    fs::write(source, "fixture")?;
    fs::write("incomplete-miri", "")?;
    assert!(Provision::new(project).require(isolated).run().is_err());
    fs::remove_file("incomplete-miri")?;
    let tools = Provision::new(project)
        .require(isolated)
        .require(Tool::Coverage)
        .run()?;
    assert_eq!(tools[1].cached, Some(false));
    Ok(())
}

fn option<'a>(args: &'a [String], key: &str) -> Result<&'a Path> {
    args.windows(2)
        .find(|pair| pair[0] == key)
        .map(|pair| Path::new(&pair[1]))
        .ok_or_else(|| format!("缺少参数 {key}").into())
}

fn tool(args: &[String]) -> Result {
    let root = env::current_dir()?.join("crates/demo");
    if args.first().map(String::as_str) == Some("run") {
        if args[2] == "rustc" {
            assert_eq!(&args[3..], ["--print", "sysroot"]);
            println!("{}", env::current_dir()?.display());
            return Ok(());
        }
        assert_eq!(args.get(2).map(String::as_str), Some("cargo"));
        assert_eq!(
            env::var_os("RUSTUP_HOME"),
            Some(
                env::current_dir()?
                    .join(".toolchain/miri/rustup")
                    .into_os_string()
            )
        );
        return tool(&args[3..]);
    }
    match args.first().map(String::as_str) {
        Some("show") => println!("stable (default)"),
        Some("component") => {
            println!("llvm-tools (installed)\nmiri (installed)\nrust-src (installed)")
        }
        Some("miri") => {
            assert!(env::var_os("MIRIFLAGS").is_none());
            assert!(env::var_os("MIRI_SYSROOT").is_some());
            if args.get(1).is_some_and(|arg| arg == "--version") {
                if Path::new("incomplete-miri").exists() {
                    return Err("模拟缺失的 Miri".into());
                }
                return Ok(());
            }
            let small = env::var_os("YUKI_MIRI_SMALL");
            if args.get(1).map(String::as_str) == Some("setup") {
                fs::write("miri-mode", if small.is_some() { "quick" } else { "full" })?;
            } else {
                let expected = fs::read_to_string("miri-mode")?;
                assert_eq!(
                    small.as_deref(),
                    if expected == "quick" {
                        Some(std::ffi::OsStr::new("1"))
                    } else {
                        None
                    }
                );
                if Path::new("fail-miri").exists() {
                    return Err("模拟 Miri 失败".into());
                }
            }
        }
        Some("install") => {
            let bin = option(args, "--root")?.join("bin");
            fs::create_dir_all(&bin)?;
            fs::copy(
                env::current_exe()?,
                bin.join(executable_name(args.last().ok_or("缺少工具名")?)),
            )?;
        }
        Some("metadata") => {
            assert!(args.iter().any(|arg| arg == "--all-features"));
            println!(
                "{}",
                json!({
                    "workspace_members": ["demo"],
                    "packages": [{"id":"demo", "name":"demo", "manifest_path":root.join("Cargo.toml"),
                        "targets":[
                            {"kind":["lib"], "src_path":root.join("src/lib.rs")},
                            {"kind":["test"], "src_path":root.join("custom-test.rs")},
                            {"kind":["custom-build"], "src_path":root.join("custom-build.rs")}
                        ]}]
                })
            );
        }
        Some("llvm-cov") => {
            for flag in ["--workspace", "--all-features", "--locked", "--json"] {
                assert!(args.iter().any(|arg| arg == flag), "{args:?}");
            }
            let mut lines = json!({"covered":9,"count":10});
            if Path::new("invalid-metrics").exists() {
                lines = json!({"covered":9});
            }
            let report = json!({"data":[{"files":[
                {"filename":root.join("src/lib.rs"), "summary":{"lines":lines}},
                {"filename":root.join("custom-test.rs"), "summary":{"lines":{"covered":99,"count":100}}},
                {"filename":root.join("custom-build.rs"), "summary":{"lines":{"covered":77,"count":80}}}
            ]}]});
            fs::write(option(args, "--output-path")?, serde_json::to_vec(&report)?)?;
        }
        _ => return Err(format!("意外工具参数 {args:?}").into()),
    }
    Ok(())
}
