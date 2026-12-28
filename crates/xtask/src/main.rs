//! `yuki-kit` 工作区开发调度入口（薄包装，核心逻辑复用 `yuki-xtask`）。

use std::env;
use std::io::{self, BufRead};
use std::process::ExitCode;

use yuki_xtask::diagnostics::{self, MiriHome, MiriMode, MiriSpec};
use yuki_xtask::layering::{self, LayerSpec, LayeringPolicy};
use yuki_xtask::paths::Project;
use yuki_xtask::{
    Result, command, hooks, report_exit, run_clippy, run_clippy_locked, run_format,
    run_rust_tests_locked, test_scope,
};

mod ci_test;
mod provision;

const XTASK_PACKAGE: &str = "xtask";
const HOOK_BINARY: &str = "kit-git-hook";
const COVERAGE_BASELINE_PCT: f64 = 85.0;

// 与 ai-docs/standards/layering.md 的允许边一同维护。
const LAYERING_POLICY: LayeringPolicy = LayeringPolicy {
    layers: &[
        LayerSpec {
            package: "yuki-agent-core",
            rank: 1,
            allowed: &[],
            zero_required_dependencies: true,
        },
        LayerSpec {
            package: "yuki-agent-providers",
            rank: 2,
            allowed: &["yuki-agent-core"],
            zero_required_dependencies: false,
        },
        LayerSpec {
            package: "yuki-perf",
            rank: 1,
            allowed: &[],
            zero_required_dependencies: true,
        },
        LayerSpec {
            package: "yuki-platform",
            rank: 1,
            allowed: &[],
            zero_required_dependencies: true,
        },
        LayerSpec {
            package: "yuki-xtask",
            rank: 2,
            allowed: &["yuki-platform"],
            zero_required_dependencies: false,
        },
        LayerSpec {
            package: "xtask",
            rank: 3,
            allowed: &["yuki-xtask"],
            zero_required_dependencies: false,
        },
    ],
    forbidden_engine_prefixes: &[],
    max_engine_free_rank: 1,
    forbidden_product_prefixes: &[],
};

const CI_POLICY: test_scope::CiPolicy<'static> = test_scope::CiPolicy {
    independent_paths: &["tools/sdk/", ".github/workflows/sdk-googletest.yml"],
    // 平台库使用单独的隔离配置，仍属于 Miri 的检查范围。
    miri_packages: &[
        "yuki-agent-core",
        "yuki-agent-providers",
        "yuki-perf",
        "yuki-xtask",
        "yuki-platform",
    ],
};

fn main() -> ExitCode {
    report_exit(dispatch())
}

// 路径声明只允许指向本仓成员。该规则属于本仓策略，不能让复用检查器的产品仓也受限。
fn check_layers(project: &Project) -> Result {
    let resolved = yuki_xtask::metadata::load_resolved_locked(project)?;
    let workspace = yuki_xtask::metadata::parse_workspace_metadata(&resolved)?;
    ci_test::check_paths(&workspace)?;
    layering::validate_metadata_with_resolved(&workspace, &resolved, &LAYERING_POLICY)
        .map_err(|error| format!("Cargo 分层检查失败：\n{error}").into())
}

fn dispatch() -> Result {
    let args = env::args().skip(1).collect::<Vec<_>>();
    let project = Project::from_xtask_manifest(env!("CARGO_MANIFEST_DIR"))?;
    match args.first().map(String::as_str) {
        Some("format") => match &args[1..] {
            [] => run_format(&project, false),
            [flag] if flag == "--check" => run_format(&project, true),
            other => Err(format!("未知 format 参数：{other:?}\n{}", usage()).into()),
        },
        Some("lint") => match &args[1..] {
            [flag] if flag == "--check" => {
                check_layers(&project)?;
                run_clippy(&project, &[], true)
            }
            [scope, flag] if scope == "layering" && flag == "--check" => check_layers(&project),
            [scope, flag] if scope == "clippy" && flag == "--check" => {
                run_clippy(&project, &[], true)
            }
            [scope, option, package, flag]
                if scope == "clippy" && option == "--package" && flag == "--check" =>
            {
                let selected = std::slice::from_ref(package);
                validate_packages(selected)?;
                run_clippy_locked(&project, selected, &ci_test::FEATURE_TEST_PACKAGES)
            }
            other => Err(format!("未知 lint 参数：{other:?}\n{}", usage()).into()),
        },
        Some("quality") => {
            reject_extra_args("quality", &args[1..])?;
            run_format(&project, true)?;
            check_layers(&project)?;
            run_clippy(&project, &[], true)?;
            ci_test::run_full(&project)?;
            hooks::check_build(&project, XTASK_PACKAGE, HOOK_BINARY, true)
        }
        Some("provision") => provision::run(&project, &args[1..]),
        Some("ub-check") => {
            let mut mode = MiriMode::Full;
            let mut home = MiriHome::Shared;
            let mut packages = None;
            for flag in &args[1..] {
                match flag.as_str() {
                    value if packages.is_none() && value.starts_with("--packages=") => {
                        packages = value.strip_prefix("--packages=");
                    }
                    "--quick" if mode == MiriMode::Full => mode = MiriMode::Quick,
                    "--isolated" if home == MiriHome::Shared => home = MiriHome::Isolated,
                    _ => {
                        return Err(format!("未知或重复 ub-check 参数：{flag}\n{}", usage()).into());
                    }
                }
            }
            run_miri(&project, mode, home, packages)
        }
        Some("coverage") => {
            reject_extra_args("coverage", &args[1..])?;
            diagnostics::coverage(&project, COVERAGE_BASELINE_PCT)
        }
        #[cfg(any(feature = "llvm", feature = "qt", feature = "uv"))]
        Some("assets") => run_assets(&project, &args[1..]),
        #[cfg(feature = "native")]
        Some("native") => run_native(&args[1..]),
        Some("dependency-audit") => {
            reject_extra_args("dependency-audit", &args[1..])?;
            diagnostics::dependency_audit(&project, "deny.toml")
        }
        Some("test-plan") => run_test_plan(&project, &args[1..]),
        Some("test-rust") => {
            let selected = match &args[1..] {
                [flag] if flag == "--workspace" => &[][..],
                packages
                    if !packages.is_empty() && !packages.iter().any(|arg| arg.starts_with('-')) =>
                {
                    packages
                }
                other => return Err(format!("未知 test-rust 参数：{other:?}\n{}", usage()).into()),
            };
            validate_packages(selected)?;
            run_rust_tests_locked(&project, selected, &ci_test::FEATURE_TEST_PACKAGES)
        }
        Some("verify-changed") => {
            let base = parse_base_args(&args[1..])?;
            // 此处只核对清单声明，完整锁定解析由增量验证执行。
            let workspace = yuki_xtask::metadata::WorkspaceMetadata::load_no_deps(&project)?;
            ci_test::check_paths(&workspace)?;
            test_scope::verify_changed(&project, base, &LAYERING_POLICY, XTASK_PACKAGE, HOOK_BINARY)
        }
        Some("ci-test") => ci_test::run(&project, parse_base_args(&args[1..])?),
        Some("hooks") => match &args[1..] {
            [sub] if sub == "install" => hooks::install(&project, XTASK_PACKAGE, HOOK_BINARY, true),
            [sub] if sub == "check" => {
                hooks::check_build(&project, XTASK_PACKAGE, HOOK_BINARY, true)
            }
            other => Err(format!("未知 hooks 参数：{other:?}\n{}", usage()).into()),
        },
        _ => Err(usage().into()),
    }
}

#[cfg(any(feature = "llvm", feature = "qt", feature = "uv"))]
fn run_assets(project: &Project, arguments: &[String]) -> Result {
    use std::path::Path;

    let (name, extractor) =
        match arguments {
            #[cfg(feature = "qt")]
            [name, flag] if name == "qt" && flag == "--version" => {
                println!("{}", yuki_xtask::assets::qt::VERSION);
                return Ok(());
            }
            [name] => (name.as_str(), None),
            [name, flag, extractor] if flag == "--extractor" => {
                (name.as_str(), Some(Path::new(extractor)))
            }
            _ => return Err(
                "用法：xtask assets <llvm|qt> [--extractor <路径>]、xtask assets qt --version 或 xtask assets uv"
                    .into(),
            ),
        };
    let root = match name {
        #[cfg(feature = "uv")]
        "uv" if extractor.is_none() => {
            yuki_xtask::assets::uv::install(project, &project.cache().join("tools"))?
        }
        #[cfg(feature = "uv")]
        "uv" => return Err("uv 不接受 --extractor".into()),
        #[cfg(feature = "llvm")]
        "llvm" => yuki_xtask::assets::llvm::install(project, extractor)?,
        #[cfg(feature = "qt")]
        "qt" => yuki_xtask::assets::qt::install(project, extractor)?,
        other => return Err(format!("制品 {other:?} 未启用；请启用对应 Cargo feature").into()),
    };
    println!("{}", root.display());
    Ok(())
}

#[cfg(feature = "native")]
fn run_native(arguments: &[String]) -> Result {
    use std::path::Path;
    use yuki_xtask::native::{self, NativeKind};

    let mut json = false;
    let mut kind: Option<NativeKind> = None;
    let mut clang_cl: Option<&str> = None;
    let mut iter = arguments.iter();
    let usage_err =
        || "用法：xtask native [--kind <msvc|clang-cl|gcc|clang>] [--clang-cl <路径>] [--json]";
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--json" if !json => json = true,
            "--kind" if kind.is_none() => {
                let value = iter.next().ok_or_else(usage_err)?;
                kind = Some(value.parse::<NativeKind>()?);
            }
            "--clang-cl" if clang_cl.is_none() => {
                let value = iter.next().ok_or_else(usage_err)?;
                if value.is_empty() || value.starts_with('-') {
                    return Err(usage_err().into());
                }
                clang_cl = Some(value.as_str());
            }
            _ => return Err(usage_err().into()),
        }
    }
    if clang_cl.is_some() && matches!(kind, Some(selected) if selected != NativeKind::ClangCl) {
        return Err("--clang-cl 只能与 --kind clang-cl 搭配使用".into());
    }
    let toolchain = match (kind, clang_cl) {
        (_, Some(path)) => native::discover_clang_cl_at(Path::new(path))?,
        (Some(selected), None) => native::discover_with(selected)?,
        (None, None) => native::discover()?,
    };
    if json {
        println!("{}", toolchain.to_json_value()?);
    } else {
        println!("kind={}", toolchain.kind.as_str());
        println!("cc={}", toolchain.c_compiler.display());
        println!("cxx={}", toolchain.cxx_compiler.display());
        if let Some(sdk) = &toolchain.sdk_path {
            println!("sdk={}", sdk.display());
        }
    }
    Ok(())
}

// 分层检查要求每个成员都登记在此表中，可在启动 Cargo 前拒绝未知包与通配符。
fn validate_packages(packages: &[String]) -> Result {
    for package in packages {
        if !LAYERING_POLICY
            .layers
            .iter()
            .any(|layer| layer.package == package)
        {
            return Err(format!("未知 workspace 包：{package}").into());
        }
    }
    Ok(())
}

fn run_test_plan(project: &Project, args: &[String]) -> Result {
    let [ci, rest @ ..] = args else {
        return test_scope::print_plan(project, None);
    };
    if ci != "--ci" {
        return test_scope::print_plan(project, parse_base_args(args)?);
    }
    let (paths, force_full) = match rest {
        [] => (
            io::stdin()
                .lock()
                .lines()
                .filter(|line| !matches!(line, Ok(path) if path.is_empty()))
                .collect::<io::Result<Vec<_>>>()?,
            false,
        ),
        [flag] if flag == "--force-full" => (Vec::new(), true),
        _ => (
            test_scope::collect_changed_paths(project, parse_base_args(rest)?)?,
            false,
        ),
    };
    CI_POLICY.write_ci_plan(project, &paths, force_full, io::stdout().lock())?;
    Ok(())
}

fn run_miri(project: &Project, mode: MiriMode, home: MiriHome, packages: Option<&str>) -> Result {
    // CI 计划已包含消费者。允许混入 CLI，但不能把空交集当作检查成功。
    let targets = CI_POLICY.miri_packages;
    if let Some(list) = packages {
        for name in list.split(',') {
            if name != XTASK_PACKAGE && !targets.contains(&name) {
                return Err(format!("未知 Miri 包：{name}").into());
            }
        }
    }
    let selected = |name: &str| packages.is_none_or(|list| list.split(',').any(|p| p == name));
    let libs: Vec<_> = targets
        .iter()
        .copied()
        .filter(|&name| name != "yuki-platform" && selected(name))
        .collect();
    let platform = selected("yuki-platform");
    if libs.is_empty() && !platform {
        return Err("计划中没有 Miri 目标".into());
    }
    home.run(
        project,
        mode,
        &MiriSpec {
            lib_packages: &libs,
            bin_targets: &[],
        },
    )?;
    if !platform {
        return Ok(());
    }
    let mut command = home.command(project, mode);
    command.env("MIRIFLAGS", "-Zmiri-disable-isolation").args([
        "test",
        "--locked",
        "-p",
        "yuki-platform",
        "--features",
        "crash-reporting",
        "--lib",
        "--test",
        "crash_handler",
    ]);
    command::run(&mut command)
}

fn usage() -> &'static str {
    "用法：cargo <format|lint|quality|provision|ub-check|coverage|dependency-audit|test-plan|test-rust|verify-changed|ci-test|hooks>\n\
     - cargo format [--check]\n\
     - cargo lint [layering|clippy [--package <pkg>]] --check\n\
     - cargo quality\n\
     - cargo provision [--cache-info] [--quality] [--coverage] [--miri]\n\
     - cargo run --locked -p xtask --features llvm,qt,uv,native -- provision [--llvm] [--qt] [--uv] [--native]\n\
     - cargo ub-check [--quick] [--isolated] [--packages=<包名,...>]\n\
     - cargo coverage\n\
     - cargo dependency-audit\n\
     - cargo test-plan [--base <ref> | --ci [--force-full | --base <ref>]]\n\
     - cargo test-rust <--workspace | package ...>\n\
     - cargo verify-changed [--base <ref>]\n\
     - cargo ci-test [--base <ref>]\n\
     - cargo hooks <install|check>\n\
     - cargo run --locked -p xtask --features <llvm|qt> -- assets <llvm|qt> [--extractor <路径>]\n\
     - cargo run --locked -p xtask --features uv -- assets uv\n\
     - cargo run --locked -p xtask --features qt -- assets qt --version\n\
     - cargo run --locked -p xtask --features native -- native [--kind <msvc|clang-cl|gcc|clang>] [--clang-cl <路径>] [--json]"
}

fn reject_extra_args(name: &str, args: &[String]) -> Result {
    if args.is_empty() {
        Ok(())
    } else {
        Err(format!("{name} 不接受额外参数：{args:?}").into())
    }
}

/// 只接受单个非空基线，避免参数错误导致意外切换测试范围。
fn parse_base_args(args: &[String]) -> Result<Option<&str>> {
    match args {
        [] => Ok(None),
        [flag, reference]
            if flag == "--base" && !reference.trim().is_empty() && !reference.starts_with('-') =>
        {
            Ok(Some(reference.as_str()))
        }
        _ => Err(format!("未知参数：{args:?}\n{}", usage()).into()),
    }
}
