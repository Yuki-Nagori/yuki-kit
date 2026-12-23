//! 按变更路径与 Cargo 反向依赖闭包计算最小测试与验证范围。

mod git_dependency;
#[cfg(any(feature = "cpp-tools", feature = "qt-tools"))]
mod native;
pub use git_dependency::git_dependency_consumers;
#[cfg(any(feature = "cpp-tools", feature = "qt-tools"))]
pub use native::{NativePlan, NativePolicy};

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use crate::layering::LayeringPolicy;
use crate::metadata::{self, WorkspaceMetadata};
use crate::paths::{self, Project};
use crate::{Result, command, hooks, layering, run_clippy, run_format};

/// 占位路径：Git 路径不是有效 UTF-8 时，增量选择器必须回退全范围。
pub const NON_UTF8_PATH: &str = "<non-utf8-git-path>";

/// 根据变更路径集合计算出的增量验证计划。
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize)]
pub struct ChangePlan {
    /// 是否回退全工作区范围。
    pub full_scope: bool,
    /// 是否仅包含 Markdown / `LICENSE` 纯文档变更。
    pub docs_only: bool,
    /// 是否需要复核 Git hook 编译。
    pub hooks: bool,
    /// 直接受影响的工作区包。全量回退时为空。
    pub packages_l1: BTreeSet<String>,
    /// 排除 L1 的传递消费者。全量回退时包含所有工作区包。
    pub packages_l2: BTreeSet<String>,
    /// L1 和 L2 的并集。
    pub packages: BTreeSet<String>,
}

impl ChangePlan {
    fn full(metadata: &WorkspaceMetadata) -> Self {
        let packages: BTreeSet<_> = metadata
            .packages
            .iter()
            .map(|pkg| pkg.name.clone())
            .collect();
        Self {
            full_scope: true,
            packages_l2: packages.clone(),
            packages,
            ..Self::default()
        }
    }

    /// 按 GitHub Actions 的 `GITHUB_OUTPUT` 格式写出计划，包集合均为单行 JSON 数组。
    ///
    /// # Errors
    /// 写入失败时返回错误，输出流可能已包含部分字段。
    pub fn write_github_outputs(&self, mut output: impl Write) -> Result {
        writeln!(output, "full_scope={}", self.full_scope)?;
        writeln!(output, "docs_only={}", self.docs_only)?;
        writeln!(output, "hooks={}", self.hooks)?;
        writeln!(output, "packages={}", json_array(&self.packages))?;
        writeln!(output, "packages_l1={}", json_array(&self.packages_l1))?;
        writeln!(output, "packages_l2={}", json_array(&self.packages_l2))?;
        Ok(())
    }

    /// 将计划序列化为紧凑 JSON 对象。
    ///
    /// # Errors
    /// JSON 序列化失败时返回错误。
    pub fn to_json(&self) -> Result<String> {
        Ok(serde_json::to_string(self)?)
    }
}

/// 将有序字符串集合编码成可直接用于 Actions 矩阵的单行 JSON 数组。
#[must_use]
pub fn json_array(values: &BTreeSet<String>) -> String {
    serde_json::Value::Array(
        values
            .iter()
            .cloned()
            .map(serde_json::Value::String)
            .collect(),
    )
    .to_string()
}

/// 按成员路径匹配工作区声明的依赖，建立从包名到直接消费者的映射。
#[must_use]
pub fn reverse_dependency_map(metadata: &WorkspaceMetadata) -> BTreeMap<String, BTreeSet<String>> {
    let mut reverse = BTreeMap::<String, BTreeSet<String>>::new();
    for package in &metadata.packages {
        for dependency in metadata.workspace_dependencies(package) {
            reverse
                .entry(dependency.to_owned())
                .or_default()
                .insert(package.name.clone());
        }
    }
    reverse
}

/// 从直接包出发，沿反向依赖图求传递消费者，环中的直接包仍只进入 L1。
#[must_use]
pub fn split_l1_l2(
    direct: &BTreeSet<String>,
    reverse_deps: &BTreeMap<String, BTreeSet<String>>,
) -> (BTreeSet<String>, BTreeSet<String>) {
    let mut pending: Vec<_> = direct.iter().collect();
    let mut downstream = BTreeSet::new();
    while let Some(package) = pending.pop() {
        if let Some(consumers) = reverse_deps.get(package) {
            for consumer in consumers {
                if !direct.contains(consumer) && downstream.insert(consumer.clone()) {
                    pending.push(consumer);
                }
            }
        }
    }
    (direct.clone(), downstream)
}

/// 消费仓的 CI 选测策略。默认不排除任何路径，所有受影响包都触发 Miri。
#[derive(Clone, Copy, Debug, Default)]
pub struct CiPolicy<'a> {
    /// 交由独立检查负责的仓库相对路径。以 / 结尾的项匹配目录内文件，其余精确匹配。
    /// 使用 Git 的 / 分隔符，不支持通配符。仅配置不参与 Rust 构建的输入。
    pub independent_paths: &'a [&'a str],
    /// 运行 Miri 的工作区包（包括额外集成测试）。空列表表示任意包。
    pub miri_packages: &'a [&'a str],
}

// 根目录本身也可能是包。共享构建输入必须先于包目录归属判定。
fn shared_input(path: &Path) -> bool {
    [
        Path::new("Cargo.toml"),
        Path::new("Cargo.lock"),
        Path::new("rust-toolchain"),
        Path::new("rust-toolchain.toml"),
        Path::new("deny.toml"),
    ]
    .contains(&path)
        || path.starts_with(".cargo")
        || path.starts_with(".github/actions")
}

impl CiPolicy<'_> {
    fn independent(&self, path: &str) -> bool {
        self.independent_paths.iter().any(|rule| {
            if rule.ends_with('/') {
                path.starts_with(rule)
            } else {
                path == *rule
            }
        })
    }

    /// 在解析依赖前排除独立路径。仅非空差异全部独立时返回 None。
    /// 强制全量或原始差异为空时始终返回全量计划。
    ///
    /// # Errors
    /// 锁定元数据无法加载或解析图不完整时返回错误。
    pub fn plan(
        &self,
        project: &Project,
        paths: &[String],
        force_full: bool,
    ) -> Result<Option<ChangePlan>> {
        self.plan_excluding(project, paths, force_full, |_| false)
    }

    fn plan_excluding(
        &self,
        project: &Project,
        paths: &[String],
        force_full: bool,
        mut separate: impl FnMut(&str) -> bool,
    ) -> Result<Option<ChangePlan>> {
        if force_full || paths.is_empty() {
            return full_or_incremental(project, &[]).map(Some);
        }
        let remaining: Vec<_> = paths
            .iter()
            .filter(|path| {
                let relative = Path::new(path);
                path.as_str() == NON_UTF8_PATH
                    || shared_input(relative)
                    || relative.starts_with(".githooks")
                    || path.split('/').any(|part| matches!(part, "" | "." | ".."))
                    || (!self.independent(path) && !separate(path))
            })
            .cloned()
            .collect();
        if remaining.is_empty() {
            return Ok(None);
        }
        full_or_incremental(project, &remaining).map(Some)
    }

    /// 全量回退始终运行 Miri，增量计划同时检查直接变更和受影响的消费者。
    #[must_use]
    pub fn needs_miri(&self, plan: &ChangePlan) -> bool {
        plan.full_scope
            || plan.packages.iter().any(|pkg| {
                self.miri_packages.is_empty() || self.miri_packages.contains(&pkg.as_str())
            })
    }

    /// 写出原始路径数、包矩阵、rust 和 miri 门禁，供 GitHub Actions 消费。
    /// 仅文档或独立路径时 rust 为 false，hooks 变更仍需检查。
    ///
    /// # Errors
    /// 计划计算失败或无法写入输出时返回错误。
    pub fn write_ci_plan(
        &self,
        project: &Project,
        paths: &[String],
        force_full: bool,
        output: impl Write,
    ) -> Result<ChangePlan> {
        let plan = self.plan(project, paths, force_full)?;
        self.write_outputs(plan, paths.len(), output)
    }

    fn write_outputs(
        &self,
        plan: Option<ChangePlan>,
        count: usize,
        mut output: impl Write,
    ) -> Result<ChangePlan> {
        let rust = plan.as_ref().is_some_and(|plan| !plan.docs_only);
        let plan = plan.unwrap_or_default();
        write_plan(&plan, count, &mut output)?;
        writeln!(output, "rust={rust}")?;
        writeln!(output, "miri={}", self.needs_miri(&plan))?;
        Ok(plan)
    }
}

fn full_or_incremental(project: &Project, paths: &[String]) -> Result<ChangePlan> {
    let resolved = metadata::load_resolved_locked(project)?;
    let workspace = metadata::parse_workspace_metadata(&resolved)?;
    if paths.is_empty() {
        Ok(ChangePlan::full(&workspace))
    } else {
        Ok(plan_for_paths_with_resolved(
            paths,
            &workspace,
            project.root(),
            &resolved,
        )?)
    }
}

fn write_plan(plan: &ChangePlan, count: usize, mut output: impl Write) -> Result {
    writeln!(output, "changed_files={count}")?;
    plan.write_github_outputs(&mut output)
}

/// 使用锁定的 Cargo 解析图，按仓库相对路径写出变更数量与 GitHub Actions 计划。
/// 强制全量或无变更路径时，所有工作区包进入 L2。
///
/// # Errors
/// 加载或解析元数据失败、输出流写入失败时返回错误。
pub fn write_ci_plan(
    project: &Project,
    changed_paths: &[String],
    force_full: bool,
    mut output: impl Write,
) -> Result<ChangePlan> {
    let plan = full_or_incremental(project, if force_full { &[] } else { changed_paths })?;
    write_plan(&plan, changed_paths.len(), &mut output)?;
    Ok(plan)
}

/// 打印当前工作树（或相对 `base`）的增量验证计划。
///
/// # Errors
/// Git 命令失败或 `cargo metadata` 加载失败时返回错误。非 UTF-8 Git 路径会以
/// [`NON_UTF8_PATH`] 表示，并使计划回退到全范围。
pub fn print_plan(project: &Project, base: Option<&str>) -> Result {
    let (count, plan) = with_prepared_changes(project, base, |changes| {
        Ok((changes.paths.len(), changes.plan()?))
    })?;
    println!(
        "changed_files={}\nfull_scope={}\ndocs_only={}\nhooks={}\npackages={}",
        count,
        plan.full_scope,
        plan.docs_only,
        plan.hooks,
        plan.packages.iter().cloned().collect::<Vec<_>>().join(",")
    );
    Ok(())
}

/// 对当前工作树变更依次执行增量格式、分层检查、受影响包 Clippy / 测试与 Git hook 构建检查。
///
/// # Errors
/// 任一检查失败时返回错误。
pub fn verify_changed(
    project: &Project,
    base: Option<&str>,
    policy: &LayeringPolicy,
    xtask_package: &str,
    hook_binary: &str,
) -> Result {
    let changed = collect_changed_paths(project, base)?;
    if changed.is_empty() {
        println!("当前工作树相对基线无变更，跳过增量验证。");
        return Ok(());
    }
    let plan = with_workspace(project, &changed, command::output, |changes| {
        let plan = changes.plan()?;
        if !plan.docs_only {
            run_format(project, true)?;
            layering::validate_metadata_with_resolved(changes.workspace, changes.resolved, policy)
                .map_err(|error| format!("Cargo 分层检查失败：\n{error}"))?;
        }
        Ok(plan)
    })?;
    if plan.docs_only {
        println!("仅检测到 Markdown / LICENSE 文档变更，跳过 Rust 编译与测试。");
        return Ok(());
    }

    let selected: Vec<String> = if plan.full_scope {
        Vec::new()
    } else {
        plan.packages.iter().cloned().collect()
    };

    if plan.full_scope || !selected.is_empty() {
        run_clippy(project, &selected, true)?;
        let mut test = project.cargo();
        test.args(["test", "--locked", "--all-features"]);
        if plan.full_scope {
            test.arg("--workspace");
        } else {
            for pkg in &selected {
                test.args(["-p", pkg]);
            }
        }
        command::run(&mut test)?;
    }
    if plan.full_scope || plan.hooks {
        hooks::check_build(project, xtask_package, hook_binary, true)?;
    }
    Ok(())
}

/// 收集相对基线的工作树、暂存区和未跟踪路径。
///
/// # Errors
/// 基线无效或 Git 命令失败时返回错误。非 UTF-8 路径会以 [`NON_UTF8_PATH`]
/// 表示，供调用方保守选择全范围。
pub fn collect_changed_paths(project: &Project, base: Option<&str>) -> Result<Vec<String>> {
    collect_with(project, base, command::output)
}

/// 收集两个已提交对象（`base` 与 `head`）之间的变更路径，按 NUL 字节安全分割。
///
/// 适用于 CI 中对比 `pull_request.base.sha..HEAD` 或 `push.before..HEAD`。
///
/// # Errors
/// 任一 ref 无效或 Git 命令失败时返回错误。非 UTF-8 路径会以 [`NON_UTF8_PATH`]
/// 表示，供调用方保守选择全范围。
pub fn collect_diff_paths(project: &Project, base: &str, head: &str) -> Result<Vec<String>> {
    collect_diff_with(project, base, head, command::output)
}

fn collect_diff_with(
    project: &Project,
    base: &str,
    head: &str,
    mut output: impl FnMut(&mut Command) -> Result<Output>,
) -> Result<Vec<String>> {
    let base_tree = resolve_tree_ref(project, base, &mut output)?;
    let head_tree = resolve_tree_ref(project, head, &mut output)?;
    let diff = output(project.command("git").args([
        "diff",
        "--name-only",
        "--no-renames",
        "-z",
        &base_tree,
        &head_tree,
        "--",
    ]))?;
    let paths: BTreeSet<String> = parse_git_paths(&diff.stdout).map(str::to_owned).collect();
    Ok(paths.into_iter().collect())
}

fn resolve_tree_ref(
    project: &Project,
    reference: &str,
    output: &mut impl FnMut(&mut Command) -> Result<Output>,
) -> Result<String> {
    if reference.is_empty() || reference.starts_with(['-', '^']) {
        return Err(format!("无效的 Git ref：{reference:?}").into());
    }
    let spec = format!("{reference}^{{tree}}");
    let revision =
        output(
            project
                .command("git")
                .args(["rev-parse", "--verify", "--end-of-options", &spec]),
        )?;
    let oid = std::str::from_utf8(&revision.stdout)?.trim_end();
    if !matches!(oid.len(), 40 | 64) || !oid.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(format!("Git ref 未解析为有效树对象：{reference:?} -> {oid:?}").into());
    }
    Ok(oid.to_owned())
}

fn collect_with(
    project: &Project,
    base: Option<&str>,
    mut output: impl FnMut(&mut Command) -> Result<Output>,
) -> Result<Vec<String>> {
    let reference = format!("{}^{{tree}}", base.unwrap_or("HEAD"));
    let revision = output(project.command("git").args([
        "rev-parse",
        "--verify",
        "--end-of-options",
        &reference,
    ]))?;
    let tree = std::str::from_utf8(&revision.stdout)?.trim_end();
    let mut paths = BTreeSet::new();
    for arguments in [
        &["diff", "--name-only", "--no-renames", "-z", tree, "--"][..],
        &[
            "diff",
            "--cached",
            "--name-only",
            "--no-renames",
            "-z",
            tree,
            "--",
        ][..],
        &["ls-files", "--others", "--exclude-standard", "-z"][..],
    ] {
        let output = output(project.command("git").args(arguments))?;
        paths.extend(parse_git_paths(&output.stdout).map(str::to_owned));
    }
    Ok(paths.into_iter().collect())
}

/// 解析 Git `-z` 输出中的 NUL 分隔路径。
///
/// 有效 UTF-8 路径会原样返回；无效条目返回 [`NON_UTF8_PATH`]，以便增量选择器
/// 将无法可靠分类的变更扩大到全范围。
pub fn parse_git_paths(output: &[u8]) -> impl Iterator<Item = &str> + '_ {
    output
        .split(|byte| *byte == 0)
        .filter(|path| !path.is_empty())
        .map(|path| std::str::from_utf8(path).unwrap_or(NON_UTF8_PATH))
}

/// 纯函数：由变更相对路径与 workspace 元数据计算反向依赖闭包。
pub fn plan_for_paths(
    changed_paths: &[String],
    metadata: &WorkspaceMetadata,
    root: &Path,
) -> ChangePlan {
    let mut plan = classify_paths(changed_paths, metadata, &PathIndex::new(metadata, root));
    if !plan.full_scope {
        (plan.packages_l1, plan.packages_l2) =
            split_l1_l2(&plan.packages_l1, &reverse_dependency_map(metadata));
        plan.packages = plan.packages_l1.union(&plan.packages_l2).cloned().collect();
    }
    plan
}

/// 根据工作区声明规划范围，强制全量或路径为空时把所有包交给 L2。
pub fn plan_for_paths_with_fallback(
    changed_paths: &[String],
    metadata: &WorkspaceMetadata,
    root: &Path,
    force_full: bool,
) -> ChangePlan {
    if force_full || changed_paths.is_empty() {
        ChangePlan::full(metadata)
    } else {
        plan_for_paths(changed_paths, metadata, root)
    }
}

/// 与 [`plan_for_paths`] 相同，但也沿 Cargo 实际解析出的 package ID 图扩展闭包。
pub fn plan_for_paths_with_resolved(
    changed_paths: &[String],
    metadata: &WorkspaceMetadata,
    root: &Path,
    resolved: &serde_json::Value,
) -> std::result::Result<ChangePlan, String> {
    PreparedChanges::new(changed_paths, metadata, root, resolved).plan()
}

/// 一次验证调用借用的路径、锁定解析图和成员信息。多个选择器共享同一份路径索引。
pub struct PreparedChanges<'a> {
    paths: &'a [String],
    workspace: &'a WorkspaceMetadata,
    resolved: &'a serde_json::Value,
    index: PathIndex<'a>,
}

impl<'a> PreparedChanges<'a> {
    /// 复用已有输入。成员与解析图应来自同一次锁定的全 feature 解析，变更路径相对工作区根。
    #[must_use]
    pub fn new(
        paths: &'a [String],
        workspace: &'a WorkspaceMetadata,
        root: &Path,
        resolved: &'a serde_json::Value,
    ) -> Self {
        Self {
            paths,
            workspace,
            resolved,
            index: PathIndex::new(workspace, root),
        }
    }

    /// 返回仓库相对路径，保留非 UTF-8 占位符。
    pub fn paths(&self) -> &[String] {
        self.paths
    }

    /// 返回已解析的工作区成员。
    pub fn workspace(&self) -> &WorkspaceMetadata {
        self.workspace
    }

    /// 返回完整的 Cargo 元数据，供分层等检查复用。
    pub fn resolved(&self) -> &serde_json::Value {
        self.resolved
    }

    /// 返回路径索引，调用方自行决定目录与 target 的优先级。
    pub fn index(&self) -> &PathIndex<'a> {
        &self.index
    }

    /// 计算包含声明依赖与解析依赖的增量计划。解析图不完整时返回错误。
    pub fn plan(&self) -> std::result::Result<ChangePlan, String> {
        let mut plan = classify_paths(self.paths, self.workspace, &self.index);
        if !plan.full_scope {
            plan.packages = self.workspace.consumer_closure_with_resolved(
                plan.packages_l1.iter().map(String::as_str),
                self.resolved,
            )?;
            plan.packages_l2 = plan
                .packages
                .difference(&plan.packages_l1)
                .cloned()
                .collect();
        }
        Ok(plan)
    }
}

/// 收集一次 Git 变更和一次锁定的全 feature 元数据，在回调内共享。即使无变更也检查锁文件。
///
/// # Errors
/// Git、Cargo、解析或回调错误原样向上传递。
pub fn with_prepared_changes<T>(
    project: &Project,
    base: Option<&str>,
    inspect: impl FnOnce(&PreparedChanges<'_>) -> Result<T>,
) -> Result<T> {
    prepare_with(project, base, command::output, inspect)
}

fn prepare_with<T>(
    project: &Project,
    base: Option<&str>,
    mut output: impl FnMut(&mut Command) -> Result<Output>,
    inspect: impl FnOnce(&PreparedChanges<'_>) -> Result<T>,
) -> Result<T> {
    let changed = collect_with(project, base, &mut output)?;
    with_workspace(project, &changed, output, inspect)
}

fn with_workspace<T>(
    project: &Project,
    changed: &[String],
    output: impl FnOnce(&mut Command) -> Result<Output>,
    inspect: impl FnOnce(&PreparedChanges<'_>) -> Result<T>,
) -> Result<T> {
    let resolved =
        metadata::load_metadata_with(&mut project.cargo(), "--all-features", true, output)?;
    let workspace = metadata::parse_workspace_metadata(&resolved)?;
    inspect(&PreparedChanges::new(
        changed,
        &workspace,
        project.root(),
        &resolved,
    ))
}

/// 工作区成员路径索引。查询接受绝对路径或仓库相对路径，只做词法规范化。
pub struct PathIndex<'a> {
    root: PathBuf,
    directories: BTreeMap<PathBuf, &'a str>,
    targets: BTreeMap<PathBuf, BTreeSet<&'a str>>,
}

impl<'a> PathIndex<'a> {
    /// 从成员声明构造索引，不读取文件系统。
    #[must_use]
    pub fn new(metadata: &'a WorkspaceMetadata, root: &Path) -> Self {
        let mut directories = BTreeMap::new();
        let mut targets = BTreeMap::<_, BTreeSet<_>>::new();
        for package in &metadata.packages {
            directories.insert(
                paths::normalize_path(&package.directory),
                package.name.as_str(),
            );
            for target in &package.targets {
                targets
                    .entry(paths::normalize_path(target))
                    .or_default()
                    .insert(package.name.as_str());
            }
        }
        Self {
            root: paths::normalize_path(root),
            directories,
            targets,
        }
    }

    /// 返回精确匹配 Cargo target 的所有包名及最深成员目录的包名，两者相互独立。
    pub fn owners(&self, path: &Path) -> (impl Iterator<Item = &'a str> + '_, Option<&'a str>) {
        let path = paths::normalize_path(&self.root.join(path));
        let exact = self.targets.get(&path).into_iter().flatten().copied();
        let directory = path
            .ancestors()
            .find_map(|ancestor| self.directories.get(ancestor).copied());
        (exact, directory)
    }
}

fn classify_paths(
    changed_paths: &[String],
    metadata: &WorkspaceMetadata,
    index: &PathIndex<'_>,
) -> ChangePlan {
    let mut plan = ChangePlan {
        docs_only: !changed_paths.is_empty(),
        ..ChangePlan::default()
    };

    let mut direct_packages = BTreeSet::new();

    for raw in changed_paths {
        if raw == NON_UTF8_PATH {
            plan.docs_only = false;
            plan.full_scope = true;
            continue;
        }
        // Git 路径使用 `/`；Windows 下兼容反斜杠输入，Unix 下将反斜杠保留为文件名字符。
        let relative_path = Path::new(raw);
        if raw.ends_with(".md") || raw == "LICENSE" {
            continue;
        }
        plan.docs_only = false;

        let (targets, directory) = index.owners(relative_path);
        let mut targets = targets.peekable();
        let has_target = targets.peek().is_some();
        direct_packages.extend(targets);

        if relative_path.starts_with(".githooks") {
            plan.hooks = true;
            continue;
        }
        if shared_input(relative_path) || relative_path.starts_with(".github") {
            plan.full_scope = true;
            continue;
        }

        direct_packages.extend(directory);
        if !has_target && directory.is_none() {
            // 无法归属到成员目录或显式 target 的文件，按全工作区保守验证。
            plan.full_scope = true;
        }
    }

    plan.hooks |= direct_packages
        .iter()
        .any(|package| *package == "xtask" || *package == "yuki-xtask");

    if plan.full_scope {
        return ChangePlan {
            hooks: plan.hooks,
            ..ChangePlan::full(metadata)
        };
    }
    plan.packages_l1 = direct_packages.into_iter().map(str::to_owned).collect();
    plan
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::{NON_UTF8_PATH, parse_git_paths, plan_for_paths};
    use crate::metadata::{DeclaredDependency, WorkspaceMetadata, WorkspacePackage};

    fn sample_metadata() -> WorkspaceMetadata {
        WorkspaceMetadata {
            packages: vec![
                WorkspacePackage {
                    id: "platform#0.1.0".to_owned(),
                    name: "yuki-platform".to_owned(),
                    source: None,
                    manifest_path: PathBuf::from("/repo/crates/yuki-platform/Cargo.toml"),
                    directory: PathBuf::from("/repo/crates/yuki-platform"),
                    targets: Vec::new(),
                    dependencies: Vec::new(),
                },
                WorkspacePackage {
                    id: "yuki-xtask#0.1.0".to_owned(),
                    name: "yuki-xtask".to_owned(),
                    source: None,
                    manifest_path: PathBuf::from("/repo/crates/yuki-xtask/Cargo.toml"),
                    directory: PathBuf::from("/repo/crates/yuki-xtask"),
                    targets: Vec::new(),
                    dependencies: vec![DeclaredDependency {
                        name: "yuki-platform".to_owned(),
                        source: None,
                        path: Some(PathBuf::from("/repo/crates/yuki-platform")),
                        kind: None,
                        optional: false,
                        target: None,
                        rename: None,
                    }],
                },
                WorkspacePackage {
                    id: "foundation#0.1.0".to_owned(),
                    name: "yuki-foundation".to_owned(),
                    source: None,
                    manifest_path: PathBuf::from("/repo/crates/yuki-foundation/Cargo.toml"),
                    directory: PathBuf::from("/repo/crates/yuki-foundation"),
                    targets: Vec::new(),
                    dependencies: Vec::new(),
                },
            ],
        }
    }

    #[test]
    fn index_keeps_shared_targets_separate_from_deepest_directory() {
        let mut workspace = sample_metadata();
        let shared = PathBuf::from("/repo/shared/test.rs");
        let nested = PathBuf::from("/repo/crates/yuki-platform/inner");
        workspace.packages[2].directory = nested.clone();
        for member in &mut workspace.packages[..2] {
            member.targets = vec![shared.clone(), nested.join("test.rs")];
        }
        let root = Path::new("/repo");
        let index = super::PathIndex::new(&workspace, root);
        for (path, expected) in [
            (shared.as_path(), None),
            (
                Path::new("crates/yuki-platform/inner/../inner/test.rs"),
                Some("yuki-foundation"),
            ),
        ] {
            let (targets, directory) = index.owners(path);
            assert_eq!(targets.collect::<Vec<_>>(), ["yuki-platform", "yuki-xtask"]);
            assert_eq!(directory, expected);
        }
        let (mut targets, directory) = index.owners(Path::new("shared/other.rs"));
        assert_eq!((targets.next(), directory), (None, None));
        let plan = plan_for_paths(
            &["crates/yuki-platform/inner/test.rs".into()],
            &workspace,
            root,
        );
        assert_eq!(plan.packages_l1.len(), 3);
        assert!(!plan.full_scope);
        assert_eq!(
            workspace
                .package_for_path(&nested.join("test.rs"))
                .map(|p| p.name.as_str()),
            Some("yuki-foundation")
        );
    }

    #[cfg(not(miri))]
    #[test]
    fn aggregate_shares_commands_and_rechecks_lock_on_next_call() -> crate::Result {
        use crate::{command, layering, paths::Project, tools::Staging};
        use std::fs;

        let fixture = Staging::create(&std::env::temp_dir(), "prepared-changes")?;
        // Unix 临时目录可能经过符号链接，Windows 则保留与 Cargo 相同的普通盘符路径。
        #[cfg(unix)]
        let root = fixture.path().canonicalize()?;
        #[cfg(not(unix))]
        let root = fixture.path().to_path_buf();
        let run = |cmd: &mut std::process::Command| {
            for key in [
                "GIT_DIR",
                "GIT_WORK_TREE",
                "GIT_INDEX_FILE",
                "GIT_COMMON_DIR",
                "GIT_OBJECT_DIRECTORY",
            ] {
                cmd.env_remove(key);
            }
            command::output(cmd)
        };
        let project = Project::from_root(root.clone())?;
        fs::create_dir(root.join("src"))?;
        fs::write(root.join("src/lib.rs"), "")?;
        fs::write(
            root.join("Cargo.toml"),
            "[package]\nname='sample'\nversion='0.1.0'\nedition='2024'\n[workspace]\n",
        )?;
        run(project.cargo().args(["generate-lockfile", "--offline"]))?;
        run(project.command("git").args(["init", "-q"]))?;
        run(project
            .command("git")
            .args(["add", "-f", "Cargo.toml", "Cargo.lock", "src"]))?;
        let tree = run(project.command("git").arg("write-tree"))?;
        let base = std::str::from_utf8(&tree.stdout)?.trim();
        fs::write(root.join("src/lib.rs"), "pub fn changed() {}")?;
        let mut commands = Vec::new();
        super::prepare_with(
            &project,
            Some(base),
            |cmd| {
                commands.push((
                    cmd.get_program().to_owned(),
                    cmd.get_args()
                        .map(std::ffi::OsStr::to_owned)
                        .collect::<Vec<_>>(),
                ));
                run(cmd)
            },
            |changes| {
                assert_eq!(changes.paths(), ["src/lib.rs"]);
                let plan = changes.plan()?;
                assert_eq!(
                    plan,
                    plan_for_paths(changes.paths(), changes.workspace(), &root)
                );
                assert!(plan.packages_l1.contains("sample"));
                assert_eq!(
                    changes.index().owners(Path::new("src/lib.rs")).1,
                    Some("sample")
                );
                layering::validate_metadata_with_resolved(
                    changes.workspace(),
                    changes.resolved(),
                    &layering::LayeringPolicy {
                        layers: &[layering::LayerSpec {
                            package: "sample",
                            rank: 1,
                            allowed: &[],
                            zero_required_dependencies: false,
                        }],
                        forbidden_engine_prefixes: &[],
                        max_engine_free_rank: 0,
                        forbidden_product_prefixes: &[],
                    },
                )?;
                Ok(())
            },
        )?;
        assert_eq!(commands.len(), 5);
        for ((program, args), subcommand) in
            commands
                .iter()
                .zip(["rev-parse", "diff", "diff", "ls-files"])
        {
            assert_eq!(program, "git");
            assert_eq!(args[0], subcommand);
        }
        assert_eq!(commands[4].0, "cargo");
        assert_eq!(
            commands[4].1,
            [
                "metadata",
                "--locked",
                "--all-features",
                "--format-version",
                "1"
            ]
        );
        fs::write(root.join("Cargo.lock"), "broken = [")?;
        let error = super::prepare_with(&project, Some(base), run, |_| -> crate::Result {
            panic!("锁文件无效时不得执行检查")
        })
        .err()
        .ok_or("无效锁文件未被拒绝")?;
        assert!(error.to_string().contains("Cargo.lock"), "{error}");
        Ok(())
    }

    #[test]
    fn docs_only_change_skips_rust_tests() {
        let plan = plan_for_paths(
            &["README.md".to_owned(), "ai-docs/task-index.md".to_owned()],
            &sample_metadata(),
            Path::new("/repo"),
        );
        assert!(plan.docs_only);
        assert!(!plan.full_scope);
        assert!(plan.packages.is_empty());
    }

    #[test]
    fn platform_change_expands_to_reverse_dependent_yuki_xtask() {
        let plan = plan_for_paths(
            &["crates/yuki-platform/src/path.rs".to_owned()],
            &sample_metadata(),
            Path::new("/repo"),
        );
        assert!(!plan.docs_only);
        assert!(!plan.full_scope);
        assert!(plan.packages.contains("yuki-platform"));
        assert!(plan.packages.contains("yuki-xtask"));
        assert!(!plan.packages.contains("yuki-foundation"));
    }

    #[test]
    fn root_manifest_change_triggers_full_scope() {
        let plan = plan_for_paths(
            &["Cargo.toml".to_owned()],
            &sample_metadata(),
            Path::new("/repo"),
        );
        assert!(plan.full_scope);
        assert_eq!(plan.packages.len(), 3);
    }

    #[test]
    fn nested_package_change_selects_child_and_consumer() {
        let mut metadata = WorkspaceMetadata {
            packages: vec![
                WorkspacePackage {
                    id: "outer#0.1.0".to_owned(),
                    name: "outer".to_owned(),
                    source: None,
                    manifest_path: PathBuf::from("/repo/crates/outer/Cargo.toml"),
                    directory: PathBuf::from("/repo/crates/outer"),
                    targets: Vec::new(),
                    dependencies: Vec::new(),
                },
                WorkspacePackage {
                    id: "child#0.1.0".to_owned(),
                    name: "child".to_owned(),
                    source: None,
                    manifest_path: PathBuf::from("/repo/crates/outer/child/Cargo.toml"),
                    directory: PathBuf::from("/repo/crates/outer/child"),
                    targets: Vec::new(),
                    dependencies: Vec::new(),
                },
                WorkspacePackage {
                    id: "consumer#0.1.0".to_owned(),
                    name: "consumer".to_owned(),
                    source: None,
                    manifest_path: PathBuf::from("/repo/crates/consumer/Cargo.toml"),
                    directory: PathBuf::from("/repo/crates/consumer"),
                    targets: Vec::new(),
                    dependencies: vec![DeclaredDependency {
                        name: "child".to_owned(),
                        source: None,
                        path: Some(PathBuf::from("/repo/crates/outer/child")),
                        kind: None,
                        optional: false,
                        target: None,
                        rename: None,
                    }],
                },
            ],
        };

        let plan = plan_for_paths(
            &["crates/outer/child/src/lib.rs".to_owned()],
            &metadata,
            Path::new("/repo"),
        );

        assert!(!plan.full_scope);
        assert!(plan.packages.contains("child"));
        assert!(plan.packages.contains("consumer"));
        assert!(!plan.packages.contains("outer"));

        metadata.packages[0]
            .targets
            .push(PathBuf::from("/repo/crates/outer/child/src/lib.rs"));
        let plan = plan_for_paths(
            &["crates/outer/child/src/lib.rs".to_owned()],
            &metadata,
            Path::new("/repo"),
        );
        assert_eq!(plan.packages.len(), 3);
        assert!(plan.packages.contains("outer"));
        assert!(plan.packages.contains("child"));
        assert!(plan.packages.contains("consumer"));
    }

    #[test]
    fn external_target_selects_its_package_and_reverse_dependents() {
        let mut metadata = sample_metadata();
        metadata.packages[0]
            .targets
            .push(PathBuf::from("/repo/tools/platform-entry.rs"));

        let plan = plan_for_paths(
            &["tools/platform-entry.rs".to_owned()],
            &metadata,
            Path::new("/repo"),
        );

        assert!(!plan.full_scope);
        assert!(plan.packages.contains("yuki-platform"));
        assert!(plan.packages.contains("yuki-xtask"));
        assert!(!plan.packages.contains("yuki-foundation"));
    }

    #[test]
    fn shared_external_target_selects_every_owner_and_their_consumers() {
        let mut metadata = sample_metadata();
        for index in [0, 2] {
            metadata.packages[index]
                .targets
                .push(PathBuf::from("/repo/tools/shared-entry.rs"));
        }

        let plan = plan_for_paths(
            &["tools/shared-entry.rs".to_owned()],
            &metadata,
            Path::new("/repo"),
        );

        assert!(!plan.full_scope);
        assert_eq!(plan.packages.len(), 3);
        assert!(!plan.hooks);
    }

    #[test]
    fn shared_target_selects_hooks_when_xtask_is_not_directory_owner() {
        let mut metadata = sample_metadata();
        let target = PathBuf::from("/repo/crates/yuki-platform/shared-entry.rs");
        metadata.packages[0].targets.push(target.clone());
        metadata.packages[1].targets.push(target);

        let plan = plan_for_paths(
            &["crates/yuki-platform/shared-entry.rs".to_owned()],
            &metadata,
            Path::new("/repo"),
        );

        assert!(!plan.full_scope);
        assert!(plan.hooks);
        assert!(plan.packages.contains("yuki-platform"));
        assert!(plan.packages.contains("yuki-xtask"));
        assert!(!plan.packages.contains("yuki-foundation"));
    }

    #[test]
    fn unknown_path_keeps_the_conservative_full_scope_fallback() {
        let plan = plan_for_paths(
            &["scripts/custom-build-input".to_owned()],
            &sample_metadata(),
            Path::new("/repo"),
        );

        assert!(plan.full_scope);
        assert_eq!(plan.packages.len(), 3);
    }

    #[test]
    fn git_z_paths_preserve_utf8_and_mark_invalid_entries() {
        let paths: Vec<_> =
            parse_git_paths(b"crates/yuki-platform/src/lib.rs\0bad-\xff-path\0").collect();

        assert_eq!(paths, ["crates/yuki-platform/src/lib.rs", NON_UTF8_PATH]);
    }

    #[test]
    fn non_utf8_git_path_forces_full_scope() {
        let plan = plan_for_paths(
            &[NON_UTF8_PATH.to_owned()],
            &sample_metadata(),
            Path::new("/repo"),
        );

        assert!(plan.full_scope);
        assert!(!plan.docs_only);
        assert_eq!(plan.packages.len(), 3);
    }

    #[cfg(unix)]
    #[test]
    fn literal_backslash_in_git_path_does_not_match_package_directory() {
        let plan = plan_for_paths(
            &[r"crates/yuki-platform\src\path.rs".to_owned()],
            &sample_metadata(),
            Path::new("/repo"),
        );

        assert!(plan.full_scope);
        assert_eq!(plan.packages.len(), 3);
    }

    #[test]
    fn empty_local_plan_and_conservative_ci_fallback() {
        let metadata = sample_metadata();
        let root = Path::new("/repo");
        let empty = plan_for_paths(&[], &metadata, root);
        assert_eq!(empty, super::ChangePlan::default());
        for (paths, force) in [
            (vec![], false),
            (vec!["README.md".to_owned()], true),
            (
                vec![
                    "Cargo.toml".to_owned(),
                    "crates/yuki-platform/src/lib.rs".to_owned(),
                ],
                false,
            ),
        ] {
            let full = super::plan_for_paths_with_fallback(&paths, &metadata, root, force);
            assert!(full.full_scope && !full.docs_only);
            assert!(full.packages_l1.is_empty());
            assert_eq!(full.packages_l2.len(), 3);
            assert_eq!(full.packages_l2, full.packages);
        }
    }

    #[test]
    fn transitive_consumers_exclude_direct_packages_even_in_cycles() {
        let mut metadata = sample_metadata();
        let mut dependency = metadata.packages[1].dependencies[0].clone();
        dependency.name.clone_from(&metadata.packages[1].name);
        dependency.path = Some(metadata.packages[1].directory.clone());
        metadata.packages[2].dependencies.push(dependency.clone());
        dependency.name.clone_from(&metadata.packages[2].name);
        dependency.path = Some(metadata.packages[2].directory.clone());
        metadata.packages[0].dependencies.push(dependency);
        let paths = [
            "crates/yuki-platform/src/lib.rs",
            "crates/yuki-xtask/src/xtask.rs",
        ]
        .map(str::to_owned);
        let single = plan_for_paths(&paths[..1], &metadata, Path::new("/repo"));
        assert_eq!(single.packages_l1, ["yuki-platform".to_owned()].into());
        assert_eq!(
            single.packages_l2,
            ["yuki-xtask", "yuki-foundation"].map(str::to_owned).into()
        );
        let both = plan_for_paths(&paths, &metadata, Path::new("/repo"));
        assert_eq!(
            both.packages_l1,
            ["yuki-platform", "yuki-xtask"].map(str::to_owned).into()
        );
        assert_eq!(both.packages_l2, ["yuki-foundation".to_owned()].into());
        assert_eq!(both.packages, single.packages);
        assert_eq!(both.packages.len(), 3);
    }

    #[test]
    fn resolved_indirect_consumer_joins_only_l2() -> crate::Result {
        let resolved = serde_json::json!({"resolve": {"nodes": [
            {"id": "external", "deps": [{"pkg": "yuki-xtask#0.1.0"}]},
            {"id": "foundation#0.1.0", "deps": [{"pkg": "external"}]}
        ]}});
        let plan = super::plan_for_paths_with_resolved(
            &["crates/yuki-platform/src/lib.rs".to_owned()],
            &sample_metadata(),
            Path::new("/repo"),
            &resolved,
        )?;
        assert_eq!(plan.packages_l1, ["yuki-platform".to_owned()].into());
        assert_eq!(
            plan.packages_l2,
            ["yuki-xtask", "yuki-foundation"].map(str::to_owned).into()
        );
        Ok(())
    }

    #[test]
    fn output_fields_match_json_and_preserve_escaping() -> crate::Result {
        let plan = plan_for_paths(
            &["crates/yuki-platform/src/lib.rs".to_owned()],
            &sample_metadata(),
            Path::new("/repo"),
        );
        let mut output = Vec::new();
        plan.write_github_outputs(&mut output)?;
        assert_eq!(
            String::from_utf8(output)?,
            concat!(
                "full_scope=false\ndocs_only=false\nhooks=false\n",
                "packages=[\"yuki-platform\",\"yuki-xtask\"]\n",
                "packages_l1=[\"yuki-platform\"]\npackages_l2=[\"yuki-xtask\"]\n"
            )
        );
        let json: serde_json::Value = serde_json::from_str(&plan.to_json()?)?;
        assert_eq!(
            json,
            serde_json::json!({
                "full_scope": false, "docs_only": false, "hooks": false,
                "packages": ["yuki-platform", "yuki-xtask"],
                "packages_l1": ["yuki-platform"], "packages_l2": ["yuki-xtask"]
            })
        );
        assert_eq!(
            super::json_array(&["a\n\"".to_owned()].into()),
            r#"["a\n\""]"#
        );
        assert!(plan.write_github_outputs(&mut [0_u8; 4][..]).is_err());
        Ok(())
    }

    // 启动真实 git 子进程验证两提交 diff；纯路径解析与规划仍在 Miri 下运行。
    #[cfg(not(miri))]
    #[test]
    fn collect_diff_paths_returns_commit_range_changes_and_rejects_invalid_refs() -> crate::Result {
        use crate::{command, paths::Project, tools::Staging};
        use std::fs;

        let fixture = Staging::create(&std::env::temp_dir(), "collect-diff-paths")?;
        #[cfg(unix)]
        let root = fixture.path().canonicalize()?;
        #[cfg(not(unix))]
        let root = fixture.path().to_path_buf();
        let run = |cmd: &mut std::process::Command| {
            for key in [
                "GIT_DIR",
                "GIT_WORK_TREE",
                "GIT_INDEX_FILE",
                "GIT_COMMON_DIR",
                "GIT_OBJECT_DIRECTORY",
            ] {
                cmd.env_remove(key);
            }
            command::output(cmd)
        };
        let project = Project::from_root(root.clone())?;
        run(project.command("git").args(["init", "-q"]))?;
        fs::write(root.join("kept.txt"), "v1\n")?;
        fs::write(root.join("removed.txt"), "bye\n")?;
        fs::write(root.join("rename-src.txt"), "identical content\n")?;
        run(project.command("git").args([
            "add",
            "-f",
            "kept.txt",
            "removed.txt",
            "rename-src.txt",
        ]))?;
        let base = std::str::from_utf8(&run(project.command("git").arg("write-tree"))?.stdout)?
            .trim()
            .to_owned();

        fs::write(root.join("kept.txt"), "v2\n")?;
        fs::remove_file(root.join("removed.txt"))?;
        fs::rename(root.join("rename-src.txt"), root.join("rename-dst.txt"))?;
        fs::create_dir(root.join("sub dir"))?;
        fs::write(root.join("sub dir/added.rs"), "pub fn f() {}\n")?;
        run(project.command("git").args(["add", "-A"]))?;
        let head = std::str::from_utf8(&run(project.command("git").arg("write-tree"))?.stdout)?
            .trim()
            .to_owned();

        assert_eq!(
            super::collect_diff_with(&project, &base, &head, run)?,
            vec![
                "kept.txt",
                "removed.txt",
                "rename-dst.txt",
                "rename-src.txt",
                "sub dir/added.rs",
            ]
        );
        assert!(super::collect_diff_with(&project, &head, &head, run)?.is_empty());
        for bad in [
            "--all",
            "",
            "^HEAD",
            &format!("^{base}"),
            &format!("{base}..{head}"),
            "0000000000000000000000000000000000000000",
        ] {
            assert!(
                super::collect_diff_with(&project, bad, &head, run).is_err(),
                "invalid base accepted: {bad}"
            );
            assert!(
                super::collect_diff_with(&project, &base, bad, run).is_err(),
                "invalid head accepted: {bad}"
            );
        }
        // 非 UTF-8 NUL 路径必须映射为 NON_UTF8_PATH。
        let mut call = 0usize;
        let fake_oid = "a".repeat(40);
        let non_utf8 = super::collect_diff_with(&project, "base", "head", |_| {
            call += 1;
            let stdout = if call <= 2 {
                format!("{fake_oid}\n").into_bytes()
            } else {
                b"valid.rs\0bad-\xff.rs\0".to_vec()
            };
            Ok(std::process::Output {
                status: std::process::ExitStatus::default(),
                stdout,
                stderr: Vec::new(),
            })
        })?;
        assert_eq!(non_utf8, vec![NON_UTF8_PATH, "valid.rs"]);
        Ok(())
    }

    // 加载真实 Cargo 解析图需要启动子进程，纯规划和序列化仍在 Miri 下运行。
    #[cfg(not(miri))]
    #[test]
    fn ci_plan_uses_locked_workspace_graph() -> crate::Result {
        let project = super::Project::from_xtask_manifest(env!("CARGO_MANIFEST_DIR"))?;
        let mut output = Vec::new();
        let plan = super::write_ci_plan(
            &project,
            &["crates/yuki-platform/src/lib.rs".to_owned()],
            false,
            &mut output,
        )?;
        assert!(output.starts_with(b"changed_files=1\n"));
        assert_eq!(plan.packages_l1, ["yuki-platform".to_owned()].into());
        assert!(plan.packages_l2.contains("yuki-xtask"));
        assert!(plan.packages_l2.contains("xtask"));
        Ok(())
    }
}
