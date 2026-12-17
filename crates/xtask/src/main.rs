use yuki_xtask::{Result, paths::Project, run_clippy_locked, run_format, run_rust_tests_locked};

fn main() -> Result {
    let project = Project::from_xtask_manifest(env!("CARGO_MANIFEST_DIR"))?;
    let optional = &["yuki-platform", "yuki-xtask"];
    run_format(&project, true)?;
    run_clippy_locked(&project, &[], optional)?;
    run_rust_tests_locked(&project, &[], optional)
}
