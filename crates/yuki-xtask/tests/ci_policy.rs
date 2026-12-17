//! 用独立消费仓验证默认策略、定制路径和 Miri 消费者闭包。
use std::{env, fs};

use yuki_xtask::{
    Result, command,
    paths::Project,
    test_scope::{CiPolicy, NON_UTF8_PATH, write_ci_plan},
    tools::Staging,
};

#[test]
fn downstream_ci_policy() -> Result {
    let dir = Staging::create(&env::temp_dir(), "ci-policy")?;
    // 临时目录与 Cargo 元数据保持同一形式，避免 Windows 扩展路径前缀。
    #[cfg(unix)]
    let root = dir.path().canonicalize()?;
    #[cfg(not(unix))]
    let root = dir.path().to_owned();
    let project = Project::from_root(root)?;
    let policy = CiPolicy {
        independent_paths: &["dist/", ".github/workflows/dist.yml"],
        miri_packages: &["engine"],
    };
    let independent = [
        "dist/package.sh".into(),
        ".github/workflows/dist.yml".into(),
    ];
    // 仅独立输入时，即使还没有 Cargo 工作区也能产出空矩阵。
    let mut output = Vec::new();
    policy.write_ci_plan(&project, &independent, false, &mut output)?;
    let fields = String::from_utf8(output)?;
    for field in ["changed_files=2", "rust=false", "miri=false", "packages=[]"] {
        assert!(fields.lines().any(|line| line == field), "{fields}");
    }

    let root = project.root();
    fs::write(
        root.join("Cargo.toml"),
        "[workspace]\nmembers = [\"data\", \"engine\", \"other\"]\nresolver = \"3\"\n",
    )?;
    for name in ["data", "engine", "other"] {
        let member = root.join(name);
        fs::create_dir_all(member.join("src"))?;
        fs::write(member.join("src/lib.rs"), "")?;
        let mut manifest =
            format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n");
        if name == "engine" {
            manifest.push_str("[dependencies]\ndata = { path = \"../data\" }\n");
        }
        fs::write(member.join("Cargo.toml"), manifest)?;
    }
    command::run(project.cargo().args(["generate-lockfile", "--offline"]))?;
    let mixed = [independent[0].clone(), "data/src/lib.rs".into()];
    let plan = policy
        .plan(&project, &mixed, false)?
        .ok_or("缺少混合计划")?;
    assert_eq!(
        plan,
        policy
            .plan(&project, &mixed[1..], false)?
            .ok_or("缺少源码计划")?
    );
    assert!(
        !plan.full_scope && plan.packages_l2.contains("engine"),
        "{plan:?}"
    );
    assert!(policy.needs_miri(&plan));
    let other = policy
        .plan(&project, &["other/src/lib.rs".into()], false)?
        .ok_or("缺少独立包计划")?;
    assert!(!policy.needs_miri(&other), "{other:?}");
    assert!(CiPolicy::default().needs_miri(&other));
    for path in [
        "dist-old/file",
        ".github/workflows/dist.yml.bak",
        NON_UTF8_PATH,
        "Cargo.lock",
        ".github/actions/build/action.yml",
        "rust-toolchain.toml",
    ] {
        let plan = policy
            .plan(&project, &[independent[0].clone(), path.into()], false)?
            .ok_or("缺少回退计划")?;
        assert!(plan.full_scope && policy.needs_miri(&plan), "{path}");
    }
    for (paths, force) in [(&independent[..], true), (&[][..], false)] {
        assert!(
            policy
                .plan(&project, paths, force)?
                .is_some_and(|plan| plan.full_scope)
        );
    }
    let mut legacy = Vec::new();
    assert!(write_ci_plan(&project, &independent, false, &mut legacy)?.full_scope);
    assert!(!String::from_utf8(legacy)?.contains("miri="));

    // 下游也可能把仓库根作为一个包，共享输入仍必须覆盖无依赖的成员。
    fs::create_dir(root.join("src"))?;
    fs::write(root.join("src/lib.rs"), "")?;
    let manifest = root.join("Cargo.toml");
    let mut content = fs::read_to_string(&manifest)?;
    content.push_str("[package]\nname = \"root\"\nversion = \"0.1.0\"\nedition = \"2024\"\n");
    fs::write(manifest, content)?;
    command::run(project.cargo().args(["generate-lockfile", "--offline"]))?;
    let broad = CiPolicy {
        independent_paths: &[
            ".cargo/",
            ".githooks/",
            "rust-toolchain",
            ".github/actions/",
        ],
        ..policy
    };
    for path in [
        "rust-toolchain",
        ".cargo/config",
        ".cargo/check.sh",
        ".github/actions/setup/action.yml",
    ] {
        let plan = broad
            .plan(&project, &[path.into()], false)?
            .ok_or("误跳过共享输入")?;
        assert!(
            plan.full_scope && plan.packages.contains("other") && broad.needs_miri(&plan),
            "{path}"
        );
    }
    let hooks = broad
        .plan(&project, &[".githooks/pre-commit".into()], false)?
        .ok_or("误跳过 hooks")?;
    assert!(hooks.hooks);
    Ok(())
}

#[cfg(any(feature = "cpp-tools", feature = "qt-tools"))]
#[test]
fn native_gates_preserve_rust_fallbacks() -> Result {
    use yuki_xtask::test_scope::{NativePlan, NativePolicy};
    let project = Project::from_xtask_manifest(env!("CARGO_MANIFEST_DIR"))?;
    let tools = NativePolicy {
        roots: &["desktop/", "view/", ".githooks/"],
        bridge_packages: &["yuki-agent-providers"],
    };
    let rust = CiPolicy {
        independent_paths: &["dist/"],
        ..Default::default()
    };
    let select = |paths: &[&str], force| -> Result<_> {
        let paths: Vec<_> = paths.iter().map(|p| p.to_string()).collect();
        let mut output = Vec::new();
        let (plan, native) = tools.write_ci_plan(&rust, &project, &paths, force, &mut output)?;
        let fields = String::from_utf8(output)?;
        assert!(
            fields
                .lines()
                .any(|line| line == format!("changed_files={}", paths.len()))
        );
        Ok((plan, native, fields))
    };
    let (hooks, native, fields) = select(&[".githooks/check.cpp"], false)?;
    assert!(hooks.hooks && !native.cpp && fields.contains("rust=true\n"));
    let (_, qml, fields) = select(&["view/Main.qml", "dist/a.cpp"], false)?;
    assert!(qml.qml && !qml.cpp && !qml.full);
    assert!(fields.contains("rust=false\n") && fields.contains("native=true\n"));
    let (mixed, cpp, _) = select(&["desktop/a.mm", "crates/xtask/src/main.rs"], false)?;
    assert!(mixed.packages.contains("xtask") && cpp.cpp && !cpp.qml);
    let (_, native, _) = select(&["crates/xtask/src/main.rs"], false)?;
    assert_eq!(native, NativePlan::default());
    for path in [
        "desktop/a.hpp",
        "desktop/CMakeLists.txt",
        "crates/yuki-agent-core/src/lib.rs",
    ] {
        let (plan, native, _) = select(&[path], false)?;
        assert!(
            !plan.full_scope && native.full && native.cpp && native.qml && native.cmake,
            "{path}"
        );
    }
    for (path, force) in [
        ("desktop-other/a.cpp", false),
        ("desktop/unknown", false),
        ("view/App.qml", true),
        ("Cargo.lock", false),
    ] {
        let (plan, native, _) = select(&[path], force)?;
        assert!(plan.full_scope && native.full, "{path}");
    }
    Ok(())
}
