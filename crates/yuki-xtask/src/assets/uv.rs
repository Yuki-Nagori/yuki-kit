//! 固定版本的 uv 官方资产与托管安装。

use std::fs;
use std::path::{Path, PathBuf};

use super::{Archive, ArchiveKind, Target};
use crate::Result;
use crate::paths::Project;
use crate::tools::install_directory_checked_at;

/// 托管 uv 版本。
pub const VERSION: &str = "0.14.0";

/// 指定宿主的官方 uv 归档。
pub fn archive(target: Target) -> Archive<'static> {
    let (url, sha256) = match target {
        Target::MacosArm64 => (
            "https://releases.astral.sh/github/uv/releases/download/0.14.0/uv-aarch64-apple-darwin.tar.gz",
            "9f29a3f22aff771cb5695eb5e3f77e359177e6d09ea0278b0aa3928ec6b63fb1",
        ),
        Target::LinuxX64 => (
            "https://releases.astral.sh/github/uv/releases/download/0.14.0/uv-x86_64-unknown-linux-gnu.tar.gz",
            "5ef099434875a9c9178db4c6d058b829f9b0619aaf9258ee38dec848acc216b9",
        ),
        Target::WindowsX64 => (
            "https://releases.astral.sh/github/uv/releases/download/0.14.0/uv-x86_64-pc-windows-msvc.zip",
            "4599e5fcab7f4eb1c1524c2ead0a95f825971b5d32015cdc22477193b4b7e27f",
        ),
    };
    Archive {
        url,
        sha256,
        destination: "",
        kind: ArchiveKind::Tar,
    }
}

fn identity(target: Target) -> String {
    format!("{VERSION}-{}", archive(target).sha256)
}

/// 返回与已有托管安装兼容的缓存身份。
///
/// # Errors
/// 当前宿主没有固定资产时返回错误。
pub fn cache_identity() -> Result<String> {
    Ok(identity(Target::host()?))
}

fn locate(root: &Path, target: Target) -> Option<PathBuf> {
    let name = if target == Target::WindowsX64 {
        "uv.exe"
    } else {
        "uv"
    };
    let children = fs::read_dir(root)
        .ok()?
        .filter_map(std::result::Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .map(|entry| entry.path().join(name));
    let mut candidates = std::iter::once(root.join(name))
        .chain(children)
        .filter(|path| {
            path.symlink_metadata()
                .is_ok_and(|meta| crate::tools::executable_file(&meta))
        });
    let binary = candidates.next()?;
    candidates.next().is_none().then_some(binary)
}

/// 检查现有安装是否完整。
///
/// # Errors
/// 宿主不受支持或无法读取完成标记时返回错误。
pub fn cached(tools: &Path) -> Result<bool> {
    let target = Target::host()?;
    let id = identity(target);
    let root = tools.join("uv").join(&id);
    Ok(crate::tools::completed_install(&root, &id)? && locate(&root, target).is_some())
}

/// 获取 uv 可执行文件的绝对路径。
///
/// # Errors
/// 下载、校验、解包或发布失败时返回错误。
pub fn install(project: &Project, tools: &Path) -> Result<PathBuf> {
    let target = Target::host()?;
    let archive = archive(target);
    let tools = std::path::absolute(tools)?;
    let directory = install_directory_checked_at(
        &tools,
        &tools.join("locks"),
        "uv",
        &identity(target),
        |root| locate(root, target).is_some(),
        |root| super::install_archive(project, &archive, root, None),
    )?;
    locate(&directory, target).ok_or_else(|| "uv 安装目录缺少可执行文件".into())
}

#[cfg(test)]
mod tests {
    use super::{Target, archive, identity};

    #[test]
    fn assets_have_pinned_digests_and_cache_identities() {
        for target in [Target::MacosArm64, Target::LinuxX64, Target::WindowsX64] {
            let entry = archive(target);
            let (url, digest) = (entry.url, entry.sha256);
            assert!(url.starts_with("https://releases.astral.sh/"));
            assert_eq!(digest.len(), 64);
            assert!(digest.bytes().all(|byte| byte.is_ascii_hexdigit()));
            assert_eq!(identity(target), format!("{}-{digest}", super::VERSION));
        }
    }

    #[cfg(not(miri))]
    #[test]
    fn cache_requires_marker_and_binary() -> crate::Result {
        use crate::{paths::Project, provision::Tool, tools::Staging};
        let temp = Staging::create(&std::env::temp_dir(), "uv-cache")?;
        let project = Project::from_root(temp.path().to_path_buf())?;
        let tools = project.cache().join("tools");
        let cache = Tool::Uv.cache(&project)?.ok_or("缺少 uv 缓存")?;
        let dir = cache.directory;
        std::fs::create_dir_all(&dir)?;
        std::fs::write(dir.join(".complete"), super::cache_identity()?)?;
        assert!(!super::cached(&tools)?);
        let binary = dir.join(yuki_platform::host::executable_name("uv"));
        super::super::tests::write_executable(&binary)?;
        assert!(super::cached(&tools)?);
        assert_eq!(super::install(&project, &tools)?, binary);
        let nested = dir.join("archive");
        std::fs::create_dir(&nested)?;
        let other = nested.join(yuki_platform::host::executable_name("uv"));
        super::super::tests::write_executable(&other)?;
        assert!(!super::cached(&tools)?);
        std::fs::remove_file(binary)?;
        assert_eq!(super::install(&project, &tools)?, other);
        Ok(())
    }
}
