//! 原生文件发布操作。

#![allow(unsafe_code)]

use std::fs::{self, File};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// 提交时如何处理已存在的目标。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PublishMode {
    /// 通过同目录重命名替换目标。
    Replace,
    /// 仅当目标不存在时才发布，保留并发写者创建的目标。
    NoReplace,
}

/// 已写完并同步的同目录候选。放弃提交时直接丢弃，析构会尽力删除候选。
///
/// 父目录须可信、稳定，其他写者不得移动或复用本事务的候选路径。
/// 文件内容同步不保证目录项在断电后持久化。
#[must_use = "丢弃候选会取消发布"]
#[derive(Debug)]
pub struct StagedFile {
    target: PathBuf,
    candidate: PathBuf,
    cleanup: bool,
}

impl StagedFile {
    /// 在现存父目录中独占创建候选并缓冲写入，相对目标以本次调用的工作目录为基准。
    /// 写入、刷新或同步失败时保留原错误并尽力清理，目标不变。
    pub fn prepare(
        target: &Path,
        write: impl FnOnce(&mut dyn Write) -> io::Result<()>,
    ) -> io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let name = target.file_name().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "missing target filename")
        })?;
        // 使用不同的起始字符，避免候选路径本身就是尚不存在的目标。
        let prefix = if name.as_encoded_bytes().starts_with(b".") {
            "_"
        } else {
            "."
        };
        let target = std::path::absolute(target)?;
        loop {
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let candidate =
                target.with_file_name(format!("{prefix}yuki-{}-{id}.tmp", std::process::id()));
            let file = match File::create_new(&candidate) {
                Ok(file) => file,
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            };
            // 先声明路径守卫，确保错误和展开路径也会先关闭文件再删除。
            let staged = Self {
                target,
                candidate,
                cleanup: true,
            };
            let mut writer = BufWriter::new(file);
            write(&mut writer)?;
            writer.flush()?;
            writer.get_ref().sync_all()?;
            return Ok(staged);
        }
    }

    /// 调用方在获得提交租约并完成复核后调用，租约应保持到本方法返回。
    /// 失败返回原发布错误并尽力删除候选。硬链接发布成功后清理失败不回滚目标。
    pub fn commit(mut self, mode: PublishMode) -> io::Result<()> {
        self.cleanup = match mode {
            PublishMode::Replace => {
                fs::rename(&self.candidate, &self.target)?;
                false
            }
            PublishMode::NoReplace => {
                platform::publish_without_replace(&self.candidate, &self.target)?.source_retained
            }
        };
        Ok(())
    }
}

impl Drop for StagedFile {
    fn drop(&mut self) {
        if self.cleanup {
            let _ = fs::remove_file(&self.candidate);
        }
    }
}

// 重命名后原路径已释放，不能再按名字删除后来创建的文件。
struct Publication {
    source_retained: bool,
}

/// 将同目录完整临时文件发布到目标，且不替换已存在目标。
///
/// 原子性依赖源与目标位于同一文件系统且平台原语可用；Linux/macOS
/// 在不支持原子无覆盖重命名时退回硬链接。成功后源文件可能仍存在，
/// 调用方负责清理；失败时源文件保持不变。Windows 会将非 verbatim、非设备
/// 命名空间路径转为绝对扩展长度路径（`\\?\` / `\\?\UNC\`）以避开 `MAX_PATH` 限制；
/// 路径含嵌入 NUL 时返回 `InvalidInput`，因为该路径不能通过 Win32 UTF-16 接口表达。
pub fn publish_without_replace(source: &Path, target: &Path) -> std::io::Result<()> {
    platform::publish_without_replace(source, target).map(|_| ())
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod platform {
    use super::Publication;
    use std::path::Path;

    pub(super) fn publish_without_replace(
        source: &Path,
        target: &Path,
    ) -> std::io::Result<Publication> {
        use rustix::fs::{CWD, RenameFlags, renameat_with};
        use std::fs;
        match renameat_with(CWD, source, CWD, target, RenameFlags::NOREPLACE) {
            Ok(()) => Ok(Publication {
                source_retained: false,
            }),
            Err(
                rustix::io::Errno::NOSYS | rustix::io::Errno::NOTSUP | rustix::io::Errno::INVAL,
            ) => fs::hard_link(source, target).map(|_| Publication {
                source_retained: true,
            }),
            Err(error) => Err(error.into()),
        }
    }
}

#[cfg(windows)]
mod platform {
    use super::Publication;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use windows_sys::Win32::Storage::FileSystem::MoveFileExW;

    const VERBATIM_PREFIX: [u16; 4] = [b'\\' as u16, b'\\' as u16, b'?' as u16, b'\\' as u16];
    const DEVICE_PREFIX: [u16; 4] = [b'\\' as u16, b'\\' as u16, b'.' as u16, b'\\' as u16];
    const VERBATIM_UNC_PREFIX: [u16; 8] = [
        b'\\' as u16,
        b'\\' as u16,
        b'?' as u16,
        b'\\' as u16,
        b'U' as u16,
        b'N' as u16,
        b'C' as u16,
        b'\\' as u16,
    ];

    fn ensure_no_nul(units: &[u16]) -> std::io::Result<()> {
        if units.contains(&0) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "path contains NUL",
            ));
        }
        Ok(())
    }

    fn is_verbatim_or_device(units: &[u16]) -> bool {
        units.starts_with(&VERBATIM_PREFIX) || units.starts_with(&DEVICE_PREFIX)
    }

    pub(super) fn to_verbatim_wide(units: &[u16]) -> std::io::Result<Vec<u16>> {
        ensure_no_nul(units)?;
        let (prefix, rest): (&[u16], &[u16]) = if is_verbatim_or_device(units) {
            (&[], units)
        } else if units.starts_with(&VERBATIM_PREFIX[..2]) {
            // \\server\share\... -> \\?\UNC\server\share\...
            (&VERBATIM_UNC_PREFIX, &units[2..])
        } else {
            (&VERBATIM_PREFIX, units)
        };
        let mut result = Vec::with_capacity(prefix.len() + rest.len() + 1);
        result.extend_from_slice(prefix);
        result.extend_from_slice(rest);
        result.push(0);
        Ok(result)
    }

    fn wide(path: &Path) -> std::io::Result<Vec<u16>> {
        let raw = path.as_os_str().encode_wide().collect::<Vec<_>>();
        ensure_no_nul(&raw)?;
        if is_verbatim_or_device(&raw) {
            let mut units = raw;
            units.push(0);
            return Ok(units);
        }
        // std::path::absolute 经 GetFullPathNameW 解析相对路径、`/`、`.` 和 `..`，
        // 避免拼接 `\\?\` 后关闭 Win32 路径规范化。
        let absolute = std::path::absolute(path)?;
        let units = absolute.as_os_str().encode_wide().collect::<Vec<_>>();
        to_verbatim_wide(&units)
    }

    pub(super) fn publish_without_replace(
        source: &Path,
        target: &Path,
    ) -> std::io::Result<Publication> {
        let source = wide(source)?;
        let target = wide(target)?;
        // SAFETY: 缓冲区是有效的 NUL 结尾 UTF-16 路径，并在调用期间存活；零标志禁止覆盖。
        if unsafe { MoveFileExW(source.as_ptr(), target.as_ptr(), 0) } == 0 {
            Err(std::io::Error::last_os_error())
        } else {
            Ok(Publication {
                source_retained: false,
            })
        }
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
mod platform {
    use super::Publication;
    use std::path::Path;

    pub(super) fn publish_without_replace(
        source: &Path,
        target: &Path,
    ) -> std::io::Result<Publication> {
        std::fs::hard_link(source, target).map(|_| Publication {
            source_retained: true,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::staging::Staging;

    #[test]
    fn failed_write_and_cancel_leave_no_candidate() -> io::Result<()> {
        let fixture = Staging::temporary()?;
        let dir = fixture.path();
        let target = dir.join("data");
        let error = StagedFile::prepare(&target, |writer| {
            writer.write_all(b"partial")?;
            writer.flush()?;
            Err(io::Error::other("write interrupted"))
        })
        .unwrap_err();
        assert_eq!(error.to_string(), "write interrupted");
        assert_eq!(fs::read_dir(dir)?.count(), 0);

        fs::write(&target, b"old")?;
        let staged = StagedFile::prepare(&target, |writer| writer.write_all(b"new"))?;
        assert_eq!(fs::read(&staged.candidate)?, b"new");
        assert_eq!(fs::read(&target)?, b"old");
        drop(staged);
        assert_eq!(fs::read(&target)?, b"old");
        assert_eq!(fs::read_dir(dir)?.count(), 1);
        Ok(())
    }

    #[test]
    fn competing_commits_respect_mode_and_clean_up() -> io::Result<()> {
        let fixture = Staging::temporary()?;
        let dir = fixture.path();
        let target = dir.join(".data file");
        let prepare = |bytes: &[u8]| StagedFile::prepare(&target, |writer| writer.write_all(bytes));
        let first = prepare(b"winner")?;
        let second = prepare(b"loser")?;
        first.commit(PublishMode::NoReplace)?;
        assert_eq!(
            second.commit(PublishMode::NoReplace).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read(&target)?, b"winner");
        assert_eq!(fs::read_dir(dir)?.count(), 1);

        let replacement = prepare(b"new")?;
        let lock = std::sync::Mutex::new(());
        let _lease = lock.lock().unwrap_or_else(|e| e.into_inner());
        assert_eq!(fs::read(&target)?, b"winner");
        replacement.commit(PublishMode::Replace)?;
        assert_eq!(fs::read(&target)?, b"new");
        assert_eq!(fs::read_dir(dir)?.count(), 1);
        Ok(())
    }

    #[test]
    fn replacement_keeps_the_previous_file_under_its_other_name() -> io::Result<()> {
        let fixture = Staging::temporary()?;
        let target = fixture.path().join("current");
        let previous = fixture.path().join("previous");
        fs::write(&target, b"old")?;
        fs::hard_link(&target, &previous)?;
        let staged = StagedFile::prepare(&target, |writer| writer.write_all(b"new"))?;
        staged.commit(PublishMode::Replace)?;
        assert_eq!(fs::read(target)?, b"new");
        assert_eq!(fs::read(previous)?, b"old");
        assert_eq!(fs::read_dir(fixture.path())?.count(), 2);
        Ok(())
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn native_name_never_overwrites_its_lossy_spelling() -> io::Result<()> {
        #[cfg(unix)]
        let name = {
            use std::os::unix::ffi::OsStrExt;
            std::ffi::OsStr::from_bytes(b"data-\xff").to_owned()
        };
        #[cfg(windows)]
        let name = {
            use std::os::windows::ffi::OsStringExt;
            std::ffi::OsString::from_wide(&[0x64, 0xd800])
        };
        let fixture = Staging::temporary()?;
        let target = fixture.path().join(&name);
        let alias = fixture.path().join(name.to_string_lossy().as_ref());
        // 部分 macOS 卷拒绝非法 UTF-8，先用原生文件操作确认该名称能否落盘。
        let probe = fs::write(&target, b"old");
        if probe.is_ok() {
            fs::remove_file(&target)?;
        }
        let staged = StagedFile::prepare(&target, |writer| writer.write_all(b"new"))?;
        let result = staged.commit(PublishMode::NoReplace);
        assert!(!alias.try_exists()?);
        #[cfg(target_os = "macos")]
        if probe.is_err() {
            assert!(result.is_err());
            assert_eq!(fs::read_dir(fixture.path())?.count(), 0);
            fs::write(&alias, b"unrelated")?;
            let staged = StagedFile::prepare(&target, |writer| writer.write_all(b"updated"))?;
            assert!(staged.commit(PublishMode::Replace).is_err());
            assert_eq!(fs::read(alias)?, b"unrelated");
            assert_eq!(fs::read_dir(fixture.path())?.count(), 1);
            return Ok(());
        }
        probe?;
        result?;
        assert_eq!(fs::read(&target)?, b"new");
        fs::write(&alias, b"unrelated")?;
        StagedFile::prepare(&target, |writer| writer.write_all(b"updated"))?
            .commit(PublishMode::Replace)?;
        assert_eq!(fs::read(target)?, b"updated");
        assert_eq!(fs::read(alias)?, b"unrelated");
        assert_eq!(fs::read_dir(fixture.path())?.count(), 2);
        Ok(())
    }

    #[test]
    fn failed_replace_preserves_directory() -> io::Result<()> {
        let fixture = Staging::temporary()?;
        let target = fixture.path().join("occupied");
        fs::create_dir(&target)?;
        let staged = StagedFile::prepare(&target, |writer| writer.write_all(b"data"))?;
        assert!(staged.commit(PublishMode::Replace).is_err());
        assert!(target.is_dir());
        assert_eq!(fs::read_dir(fixture.path())?.count(), 1);
        Ok(())
    }

    #[test]
    fn publishes_without_replacing_existing_target() -> std::io::Result<()> {
        let fixture = Staging::temporary()?;
        let dir = fixture.path();
        let source = dir.join("source");
        let target = dir.join("target");
        std::fs::write(&source, b"new")?;
        publish_without_replace(&source, &target)?;
        assert_eq!(std::fs::read(&target)?, b"new");
        let source2 = dir.join("source2");
        std::fs::write(&source2, b"replacement")?;
        assert!(publish_without_replace(&source2, &target).is_err());
        assert_eq!(std::fs::read(&target)?, b"new");
        assert_eq!(std::fs::read(&source2)?, b"replacement");
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn rejects_embedded_nul_in_source_and_target() -> std::io::Result<()> {
        use std::os::windows::ffi::OsStringExt;

        let fixture = Staging::temporary()?;
        let dir = fixture.path();
        let source = dir.join("source");
        let target = dir.join("target");
        std::fs::write(&source, b"new")?;
        let nul_os = std::ffi::OsString::from_wide(&[b'n' as u16, 0, b'u' as u16]);
        let nul = Path::new(&nul_os);
        assert_eq!(
            publish_without_replace(nul, &target).unwrap_err().kind(),
            std::io::ErrorKind::InvalidInput
        );
        assert_eq!(
            publish_without_replace(&source, nul).unwrap_err().kind(),
            std::io::ErrorKind::InvalidInput
        );
        assert_eq!(std::fs::read(&source)?, b"new");
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn normalizes_windows_paths_to_verbatim_utf16() -> std::io::Result<()> {
        use std::os::windows::ffi::OsStrExt;

        let encode = |text: &str| std::ffi::OsStr::new(text).encode_wide().collect::<Vec<_>>();
        let decode = |units: &[u16]| {
            assert_eq!(units.last(), Some(&0));
            String::from_utf16(&units[..units.len() - 1]).expect("valid UTF-16")
        };

        assert_eq!(
            decode(&platform::to_verbatim_wide(&encode(r"C:\dir\file"))?),
            r"\\?\C:\dir\file"
        );
        assert_eq!(
            decode(&platform::to_verbatim_wide(&encode(
                r"\\server\share\dir\file"
            ))?),
            r"\\?\UNC\server\share\dir\file"
        );
        assert_eq!(
            decode(&platform::to_verbatim_wide(&encode(r"\\?\C:\dir\file"))?),
            r"\\?\C:\dir\file"
        );
        assert_eq!(
            decode(&platform::to_verbatim_wide(&encode(
                r"\\?\UNC\server\share\dir\file"
            ))?),
            r"\\?\UNC\server\share\dir\file"
        );
        assert_eq!(
            decode(&platform::to_verbatim_wide(&encode(r"\\.\pipe\yuki"))?),
            r"\\.\pipe\yuki"
        );
        assert_eq!(
            platform::to_verbatim_wide(&[b'a' as u16, 0, b'b' as u16])
                .unwrap_err()
                .kind(),
            std::io::ErrorKind::InvalidInput
        );
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn publishes_without_replace_beyond_max_path() -> std::io::Result<()> {
        use std::os::windows::ffi::OsStrExt;

        let fixture = Staging::temporary()?;
        let segment = "a".repeat(167);
        let dir = fixture.path().join("missing").join(&segment);
        fs::create_dir_all(&dir)?;
        let source = dir.join(format!("{segment}.tmp"));
        let source2 = dir.join(format!("{segment}.tmp2"));
        let target = dir.join(format!("{segment}.panta.import-recovery.json"));
        let staged_target = dir.join(format!("{segment}.staged.json"));

        assert!(source.as_os_str().encode_wide().count() > 260);
        assert!(target.as_os_str().encode_wide().count() > 260);

        fs::write(&source, b"first")?;
        fs::write(&source2, b"second")?;
        publish_without_replace(&source, &target)?;
        assert_eq!(fs::read(&target)?, b"first");
        assert_eq!(
            publish_without_replace(&source2, &target)
                .unwrap_err()
                .kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read(&target)?, b"first");
        assert_eq!(fs::read(&source2)?, b"second");

        StagedFile::prepare(&staged_target, |writer| writer.write_all(b"staged"))?
            .commit(PublishMode::NoReplace)?;
        assert_eq!(fs::read(&staged_target)?, b"staged");
        Ok(())
    }
}
