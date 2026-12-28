//! 通过真实 CLI 检查选择计划，并在隔离的 PATH 中记录 Cargo 参数和失败传播。

use std::env;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::process::{Command, Stdio};

use yuki_xtask::{Result, tools::Staging};

fn main() -> Result {
    if let Some(path) = env::var_os("YUKI_CLI_TRACE") {
        let args = env::args().skip(1).collect::<Vec<_>>();
        if args[0] == "component" {
            println!("miri\nrust-src");
            return Ok(());
        }
        if args[0] == "miri" {
            let platform = args.iter().any(|arg| arg == "yuki-platform");
            assert_eq!(
                env::var("MIRIFLAGS").ok().as_deref(),
                platform.then_some("-Zmiri-disable-isolation")
            );
            assert_eq!(
                env::var("YUKI_MIRI_SMALL").ok(),
                env::var("EXPECTED_SMALL").ok()
            );
        }
        writeln!(
            OpenOptions::new().append(true).open(path)?,
            "{}",
            args.join(" ")
        )?;
        if env::var_os("YUKI_FAIL_CHECK").is_some() && args[0] == "check" {
            std::process::exit(37);
        }
        return Ok(());
    }
    check_plans()?;
    check_dispatch()
}

fn check_plans() -> Result {
    for (args, input, expected) in [
        (
            &[][..],
            "crates/yuki-platform/src/lib.rs\n",
            &[
                "changed_files=1",
                "packages_l1=[\"yuki-platform\"]",
                "packages_l2=[\"xtask\",\"yuki-xtask\"]",
                "miri=true",
            ][..],
        ),
        (
            &[],
            "crates/yuki-agent-core/src/lib.rs\n",
            &[
                "packages_l1=[\"yuki-agent-core\"]",
                "packages_l2=[\"yuki-agent-providers\"]",
                "miri=true",
            ],
        ),
        (
            &[],
            "crates/yuki-agent-providers/src/lib.rs\n",
            &[
                "packages_l1=[\"yuki-agent-providers\"]",
                "packages_l2=[]",
                "miri=true",
            ],
        ),
        (
            &[],
            "crates/yuki-perf/src/lib.rs\n",
            &["packages_l1=[\"yuki-perf\"]", "packages_l2=[]", "miri=true"],
        ),
        (
            &[],
            "crates/xtask/src/main.rs\n",
            &["rust=true", "packages=[\"xtask\"]", "miri=false"],
        ),
        (
            &[],
            "README.md\nLICENSE\n",
            &["docs_only=true", "packages=[]", "miri=false"],
        ),
        (
            &[],
            "tools/sdk/google/src/main.cc\n.github/workflows/sdk-googletest.yml\n",
            &[
                "changed_files=2",
                "rust=false",
                "docs_only=false",
                "packages=[]",
                "miri=false",
            ],
        ),
        (
            &[],
            "tools/sdk/google/src/main.cc\ncrates/yuki-platform/src/lib.rs\n.github/workflows/sdk-googletest.yml\n",
            &[
                "changed_files=3",
                "packages_l1=[\"yuki-platform\"]",
                "packages_l2=[\"xtask\",\"yuki-xtask\"]",
                "miri=true",
            ],
        ),
        (
            &[],
            "tools/sdk/google/src/main.cc\nCargo.lock\n",
            &["full_scope=true", "miri=true"],
        ),
        (
            &[],
            "tools/sdk/google/src/main.cc\n.github/actions/shared/action.yml\n",
            &["full_scope=true", "miri=true"],
        ),
        (
            &[],
            "tools/sdk/google/src/main.cc\nrust-toolchain.toml\n",
            &["full_scope=true", "miri=true"],
        ),
        (
            &[],
            "tools/sdk/google/src/main.cc\ntools/unknown\n",
            &["full_scope=true", "miri=true"],
        ),
        (
            &[],
            "",
            &[
                "changed_files=0",
                "full_scope=true",
                "packages_l1=[]",
                "miri=true",
            ],
        ),
        (
            &["--force-full"],
            "",
            &[
                "full_scope=true",
                "packages_l1=[]",
                "packages_l2=[\"xtask\",\"yuki-agent-core\",\"yuki-agent-providers\",\"yuki-perf\",\"yuki-platform\",\"yuki-xtask\"]",
                "miri=true",
            ],
        ),
    ] {
        let mut child = Command::new(env!("CARGO_BIN_EXE_xtask"))
            .args(["test-plan", "--ci"])
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        child
            .stdin
            .take()
            .ok_or("未连接标准输入")?
            .write_all(input.as_bytes())?;
        let output = child.wait_with_output()?;
        assert!(output.status.success(), "{output:?}");
        let stdout = String::from_utf8(output.stdout)?;
        for line in expected {
            assert!(
                stdout.lines().any(|actual| actual == *line),
                "{line}: {stdout}"
            );
        }
    }
    Ok(())
}

fn check_dispatch() -> Result {
    let dir = Staging::create(&env::temp_dir(), "yuki-cli")?;
    let trace = dir.path().join("trace");
    fs::write(&trace, "")?;
    fs::copy(
        env::current_exe()?,
        dir.path().join(format!("cargo{}", env::consts::EXE_SUFFIX)),
    )?;
    fs::copy(
        env::current_exe()?,
        dir.path()
            .join(format!("rustup{}", env::consts::EXE_SUFFIX)),
    )?;
    let cli = || {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_xtask"));
        cmd.env("YUKI_CLI_TRACE", &trace).env("PATH", dir.path());
        cmd
    };
    for args in [
        &["test-plan", "--force-full"][..],
        &["test-plan", "--ci", "--base"],
        &["test-plan", "--ci", "--base", "--force-full"],
        &["test-plan", "--ci", "--unknown"],
        &["ub-check", "--unknown"],
        &["test-rust"],
        &["test-rust", "--workspace", "xtask"],
        &["test-rust", "xtask", "unknown"],
        &["test-rust", ""],
        &["lint", "clippy", "--package", "xtask"],
        &["lint", "clippy", "--package", "*", "--check"],
    ] {
        let output = cli().args(args).output()?;
        assert_eq!(output.status.code(), Some(1), "{args:?}: {output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("未知"),
            "{args:?}: {output:?}"
        );
    }
    for args in [
        &["provision", "--bad"][..],
        &["provision", "--quality", "--quality"],
        &["provision", "--cache-info"],
        &["provision", "--cache-info", "--miri", "--quality"],
        &["ub-check", "--isolated", "--isolated"],
        &["ub-check", "--packages="],
        &["ub-check", "--packages=xtask"],
        &["ub-check", "--packages=yuki-perf,unknown"],
        &["ub-check", "--packages=yuki-perf", "--packages=yuki-xtask"],
    ] {
        assert!(!cli().args(args).output()?.status.success(), "{args:?}");
    }
    for name in ["--miri", "--quality", "--coverage"] {
        let output = cli().args(["provision", name, "--cache-info"]).output()?;
        assert!(output.status.success(), "{output:?}");
        let fields = String::from_utf8(output.stdout)?;
        assert_eq!(fields.lines().count(), 2);
        assert!(fields.starts_with("key=") && fields.contains("\npath=.toolchain"));
    }
    assert_eq!(fs::read_to_string(&trace)?, "");
    for args in [
        "lint clippy --package yuki-platform --check",
        "lint clippy --package yuki-agent-core --check",
        "test-rust yuki-agent-core yuki-xtask",
        "test-rust --workspace",
    ] {
        let output = cli().args(args.split_whitespace()).output()?;
        assert!(output.status.success(), "{args}: {output:?}");
    }
    let failed = cli()
        .env("YUKI_FAIL_CHECK", "1")
        .args(["test-rust", "xtask"])
        .output()?;
    assert_eq!(failed.status.code(), Some(37), "{failed:?}");
    assert_eq!(
        fs::read_to_string(&trace)?,
        concat!(
            "clippy --locked -p yuki-platform --all-targets -- -D warnings\n",
            "clippy --locked -p yuki-platform --all-features --all-targets -- -D warnings\n",
            "clippy --locked -p yuki-agent-core --all-targets -- -D warnings\n",
            "check --locked --benches -p yuki-agent-core -p yuki-xtask\n",
            "test --locked -p yuki-agent-core -p yuki-xtask\n",
            "test --locked -p yuki-xtask --all-features\n",
            "check --locked --benches --workspace\n",
            "test --locked --workspace\n",
            "test --locked -p yuki-platform --all-features\n",
            "test --locked -p yuki-xtask --all-features\n",
            "test --locked -p xtask --all-features\n",
            "check --locked --benches -p xtask\n",
        )
    );
    let platform = "miri test --locked -p yuki-platform --features crash-reporting --lib --test crash_handler\n";
    let all_libs = "miri test -p yuki-agent-core -p yuki-agent-providers -p yuki-perf -p yuki-xtask --lib --locked\n";
    for (packages, libs, check_platform) in [
        (None, all_libs, true),
        (
            Some("yuki-perf"),
            "miri test -p yuki-perf --lib --locked\n",
            false,
        ),
        (Some("yuki-platform"), "", true),
        (
            Some("xtask,yuki-platform,yuki-xtask"),
            "miri test -p yuki-xtask --lib --locked\n",
            true,
        ),
        (
            Some("yuki-agent-core,yuki-agent-providers"),
            "miri test -p yuki-agent-core -p yuki-agent-providers --lib --locked\n",
            false,
        ),
        (
            Some("xtask,yuki-agent-core,yuki-agent-providers,yuki-perf,yuki-platform,yuki-xtask"),
            all_libs,
            true,
        ),
    ] {
        fs::write(&trace, "")?;
        let mut cmd = cli();
        cmd.arg("ub-check")
            .env("MIRIFLAGS", "ambient")
            .env("YUKI_MIRI_SMALL", "ambient")
            .env_remove("EXPECTED_SMALL");
        if let Some(list) = packages {
            cmd.arg("--quick")
                .arg(format!("--packages={list}"))
                .env("EXPECTED_SMALL", "1");
        }
        let output = cmd.output()?;
        assert!(output.status.success(), "{output:?}");
        let extra = if check_platform { platform } else { "" };
        assert_eq!(
            fs::read_to_string(&trace)?,
            format!("miri setup\n{libs}{extra}")
        );
    }
    Ok(())
}
