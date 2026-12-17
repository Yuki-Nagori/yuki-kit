//! 为调用方的构建命令配置可选编译缓存。缓存目录和工具由调用方管理。

use sha2::{Digest, Sha256};
use std::ffi::OsString;
use std::io;
use std::path::PathBuf;
use std::process::{Command, Output};

/// 支持的编译缓存后端。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backend {
    /// C、C++ 和 Objective-C++ 编译缓存。
    Ccache,
    /// 支持 CMake 和 Cargo 的编译缓存。
    Sccache,
}

impl Backend {
    fn name(self) -> &'static str {
        match self {
            Self::Ccache => "ccache",
            Self::Sccache => "sccache",
        }
    }
}

/// 一次构建使用的缓存配置。
#[derive(Clone, Debug)]
pub struct CompilerCache {
    /// 缓存后端。
    pub backend: Backend,
    /// 后端可执行文件路径或 PATH 中的名称。
    pub executable: PathBuf,
    /// 显式缓存目录，建议使用绝对路径。
    pub directory: PathBuf,
    /// 可选大小限制，例如 `10G`。
    pub max_size: Option<OsString>,
}

impl CompilerCache {
    /// 为指定命令设置环境，不修改进程全局环境。
    pub fn configure(&self, command: &mut Command) {
        match self.backend {
            Backend::Ccache => {
                command.env("CCACHE_DIR", &self.directory);
                command.env("CCACHE_COMPILERCHECK", "content");
                if let Some(size) = &self.max_size {
                    command.env("CCACHE_MAXSIZE", size);
                }
            }
            Backend::Sccache => {
                command.env("SCCACHE_DIR", &self.directory);
                if let Some(size) = &self.max_size {
                    command.env("SCCACHE_CACHE_SIZE", size);
                }
                command.env("RUSTC_WRAPPER", &self.executable);
                command.env("CARGO_INCREMENTAL", "0");
            }
        }
        for language in ["C", "CXX", "OBJCXX"] {
            command.env(
                format!("CMAKE_{language}_COMPILER_LAUNCHER"),
                &self.executable,
            );
        }
    }

    /// 获取后端原始统计输出，保留命中数、大小等后端提供的信息。
    ///
    /// # Errors
    /// 启动失败或后端返回失败状态时返回错误。
    pub fn stats(&self) -> io::Result<Output> {
        let mut command = Command::new(&self.executable);
        command.arg("--show-stats");
        self.configure(&mut command);
        let output = command.output()?;
        if !output.status.success() {
            return Err(io::Error::other(format!(
                "{} --show-stats: {}: {}",
                self.backend.name(),
                output.status,
                String::from_utf8_lossy(&output.stderr)
            )));
        }
        Ok(output)
    }
}

/// 对象缓存的恢复前缀和每次运行唯一的保存键。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CacheKeys {
    /// 用于恢复最近一次兼容缓存。
    pub restore_prefix: String,
    /// 用于保存本次运行的缓存。
    pub save_key: String,
}

impl CacheKeys {
    /// 根据后端、宿主和构建指纹隔离缓存。调用方须提供覆盖工具链与构建环境的
    /// 指纹，并为每次运行提供唯一的 run 和 attempt 标识。
    #[must_use]
    pub fn new(backend: Backend, host: &str, fingerprint: &[u8], run: &str, attempt: &str) -> Self {
        let digest = |parts: &[&[u8]]| {
            let mut hash = Sha256::new();
            for part in parts {
                hash.update((part.len() as u64).to_be_bytes());
                hash.update(part);
            }
            hash.finalize()
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        };
        let scope = digest(&[host.as_bytes(), fingerprint]);
        let execution = digest(&[run.as_bytes(), attempt.as_bytes()]);
        let restore_prefix = format!("compiler-v1-{}-{scope}-", backend.name());
        let save_key = format!("{restore_prefix}{execution}");
        Self {
            restore_prefix,
            save_key,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn configure_backend_environment() {
        let mut cache = CompilerCache {
            backend: Backend::Ccache,
            executable: "cache tool".into(),
            directory: "cache dir".into(),
            max_size: Some("2G".into()),
        };
        let mut command = Command::new("build");
        cache.configure(&mut command);
        let env = |cmd: &Command, key: &str| {
            cmd.get_envs()
                .find(|(k, _)| *k == key)
                .and_then(|(_, v)| v.map(|v| v.to_owned()))
        };
        assert_eq!(
            env(&command, "CCACHE_COMPILERCHECK"),
            Some("content".into())
        );
        assert_eq!(env(&command, "CCACHE_DIR"), Some("cache dir".into()));
        assert_eq!(
            env(&command, "CMAKE_OBJCXX_COMPILER_LAUNCHER"),
            Some("cache tool".into())
        );
        assert_eq!(env(&command, "RUSTC_WRAPPER"), None);
        cache.backend = Backend::Sccache;
        let mut command = Command::new("build");
        cache.configure(&mut command);
        assert_eq!(env(&command, "RUSTC_WRAPPER"), Some("cache tool".into()));
        assert_eq!(env(&command, "CARGO_INCREMENTAL"), Some("0".into()));
        assert_eq!(env(&command, "SCCACHE_CACHE_SIZE"), Some("2G".into()));
    }

    #[test]
    fn keys_partition_inputs() {
        let keys = CacheKeys::new(Backend::Ccache, "host", b"tool", "run", "1");
        let next = CacheKeys::new(Backend::Ccache, "host", b"tool", "run", "2");
        assert_eq!(keys.restore_prefix, next.restore_prefix);
        assert_ne!(keys.save_key, next.save_key);
        assert!(keys.save_key.starts_with(&keys.restore_prefix));
        for other in [
            CacheKeys::new(Backend::Sccache, "host", b"tool", "run", "1"),
            CacheKeys::new(Backend::Ccache, "other", b"tool", "run", "1"),
            CacheKeys::new(Backend::Ccache, "host", b"other", "run", "1"),
        ] {
            assert_ne!(keys.restore_prefix, other.restore_prefix);
        }
    }
}
