//! 本仓选择的工具。缓存写入权限与发布时机由工作流决定。
use yuki_xtask::{
    Result,
    diagnostics::MiriHome,
    paths::Project,
    provision::{Provision, Tool},
    tools::CARGO_DENY,
};

pub(super) fn run(project: &Project, args: &[String]) -> Result {
    let mut plan = Provision::new(project);
    let mut info = false;
    for flag in args {
        let tool = match flag.as_str() {
            "--cache-info" if !info => {
                info = true;
                continue;
            }
            "--quality" => Tool::Cargo(CARGO_DENY),
            "--coverage" => Tool::Coverage,
            "--miri" => Tool::Miri(MiriHome::Isolated),
            #[cfg(feature = "llvm")]
            "--llvm" => Tool::Llvm,
            #[cfg(feature = "native")]
            "--native" => Tool::Native,
            #[cfg(feature = "qt")]
            "--qt" => Tool::Qt,
            #[cfg(feature = "uv")]
            "--uv" => Tool::Uv,
            _ => return Err(format!("未知、重复或未启用的 provision 参数：{flag}").into()),
        };
        if plan.tools().contains(&tool) {
            return Err(format!("重复的 provision 参数：{flag}").into());
        }
        plan = plan.require(tool);
    }
    if info {
        let [tool] = plan.tools() else {
            return Err("--cache-info 需要且仅接受一个工具".into());
        };
        let cache = tool.cache(project)?.ok_or("没有独立缓存")?;
        let path = cache.directory.strip_prefix(project.root())?;
        println!("key={}\npath={}", cache.key, path.display());
        return Ok(());
    }
    plan.run_each(|item| {
        eprintln!(
            "{:?}，本地命中={}，准备耗时={:?}",
            item.tool,
            item.cached
                .map_or("由工具链管理", |hit| if hit { "是" } else { "否" }),
            item.elapsed
        );
        Ok(())
    })
}
