//! 按调用方选定的工具逐项准备。恢复、发布和可信来源策略由调用方控制。
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use yuki_platform::host::{HOST_ARCH, HOST_OS_NAME};

use crate::Result;
use crate::diagnostics::{self, MiriHome};
use crate::paths::Project;
use crate::tools::{CargoTool, LLVM_COV, NIGHTLY, validate_cache_component};

/// 互相独立的准备项。自定义 Cargo 工具由调用方锁定版本。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Tool {
    /// 使用已锁定的 Cargo 工具规格。
    Cargo(CargoTool),
    /// 同时检查当前 Rust 工具链的 llvm-tools 组件。
    Coverage,
    /// 仅准备 nightly 和组件，保留 sysroot 的延迟构建。
    Miri(MiriHome),
    #[cfg(feature = "llvm")]
    /// 官方 LLVM 制品。
    Llvm,
    #[cfg(feature = "native")]
    /// 宿主系统原生 C/C++ 工具链（Windows MSVC、Linux GCC、macOS Clang）。
    Native,
    #[cfg(feature = "qt")]
    /// 官方 Qt 制品。
    Qt,
    #[cfg(feature = "uv")]
    /// 官方 uv 可执行文件。
    Uv,
}

/// 单一缓存的恢复或保存范围。键不含 CI 平台信息，调用方可叠加镜像或 ABI 标识。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cache {
    /// 制品版本、宿主和布局决定的键。
    pub key: String,
    /// 可归档的绝对目录，不包含安装锁或临时下载。
    pub directory: PathBuf,
}

/// 一项成功准备的结果。
#[derive(Debug)]
pub struct Prepared {
    /// 对应的准备项。
    pub tool: Tool,
    /// 可保存的缓存。共享 rustup 目录不归消费仓管理。
    pub cache: Option<Cache>,
    /// Cargo 可执行文件、原生工具根目录或系统原生 C 编译器路径。Miri 通过 MiriHome 调用。
    pub path: Option<PathBuf>,
    /// 本地制品是否已存在且校验通过。由工具链或系统管理的项返回 None。
    pub cached: Option<bool>,
    /// 包含校验与等待安装锁的时间。
    pub elapsed: Duration,
}

impl Tool {
    /// 在恢复前查询缓存，不启动工具或下载。共享 Miri 与系统原生工具链不导出独立缓存。
    ///
    /// # Errors
    /// 工具标识不是可移植路径组件或宿主没有对应制品时返回错误。
    pub fn cache(self, project: &Project) -> Result<Option<Cache>> {
        let host = format!("{HOST_OS_NAME}-{HOST_ARCH}");
        let cache = match self {
            Self::Cargo(tool) => {
                for value in [tool.crate_name, tool.binary_name, tool.version] {
                    validate_cache_component("Cargo 工具标识", value)?;
                }
                Cache {
                    key: format!(
                        "cargo-v1-{host}-{}-{}-{}-{}-{}",
                        tool.crate_name.len(),
                        tool.crate_name,
                        tool.binary_name.len(),
                        tool.binary_name,
                        tool.version
                    ),
                    directory: tool.directory(project),
                }
            }
            #[cfg(feature = "uv")]
            Self::Uv => {
                let identity = crate::assets::uv::cache_identity()?;
                Cache {
                    key: format!("asset-v1-uv-{host}-{identity}"),
                    directory: project.cache().join("tools/uv").join(identity),
                }
            }
            Self::Coverage => return Self::Cargo(LLVM_COV).cache(project),
            Self::Miri(MiriHome::Shared) => return Ok(None),
            #[cfg(feature = "native")]
            Self::Native => return Ok(None),
            Self::Miri(MiriHome::Isolated) => Cache {
                key: format!("miri-v1-{host}-{NIGHTLY}-rust-src"),
                directory: project.cache().join("miri/rustup"),
            },
            #[cfg(feature = "llvm")]
            Self::Llvm => asset_cache(project, "llvm", crate::assets::llvm::cache_identity()?),
            #[cfg(feature = "qt")]
            Self::Qt => asset_cache(project, "qt", crate::assets::qt::cache_identity()?),
        };
        Ok(Some(cache))
    }

    fn prepare(
        self,
        project: &Project,
        cache: Option<Cache>,
        _extractor: Option<&Path>,
    ) -> Result<Prepared> {
        let start = Instant::now();
        let (path, cached) = match self {
            Self::Cargo(tool) => {
                let (binary, reused) = tool.install_with_status(project)?;
                (Some(binary), Some(reused))
            }
            #[cfg(feature = "uv")]
            Self::Uv => {
                let tools = project.cache().join("tools");
                let cached = crate::assets::uv::cached(&tools)?;
                (
                    Some(crate::assets::uv::install(project, &tools)?),
                    Some(cached),
                )
            }
            Self::Coverage => {
                let cached = LLVM_COV.cached(project);
                (Some(diagnostics::prepare_coverage(project)?), Some(cached))
            }
            Self::Miri(home) => {
                home.prepare(project)?;
                (None, None)
            }
            #[cfg(feature = "llvm")]
            Self::Llvm => {
                let cached = crate::assets::llvm::cached(project)?;
                (
                    Some(crate::assets::llvm::install(project, _extractor)?),
                    Some(cached),
                )
            }
            #[cfg(feature = "native")]
            Self::Native => (Some(crate::native::discover()?.c_compiler), None),
            #[cfg(feature = "qt")]
            Self::Qt => {
                let cached = crate::assets::qt::cached(project)?;
                (
                    Some(crate::assets::qt::install(project, _extractor)?),
                    Some(cached),
                )
            }
        };
        Ok(Prepared {
            tool: self,
            path,
            cache,
            cached,
            elapsed: start.elapsed(),
        })
    }
}

#[cfg(any(feature = "llvm", feature = "qt"))]
fn asset_cache(project: &Project, name: &str, identity: String) -> Cache {
    Cache {
        key: format!("asset-v1-{name}-{identity}"),
        directory: project
            .cache()
            .join("installations/tools")
            .join(name)
            .join(identity),
    }
}

/// 空计划不执行任何操作。按声明顺序去重，不隐式选择可选工具。
pub struct Provision<'a> {
    project: &'a Project,
    tools: Vec<Tool>,
    #[cfg(feature = "llvm")]
    llvm_extractor: Option<&'a Path>,
    #[cfg(feature = "qt")]
    qt_extractor: Option<&'a Path>,
}

impl<'a> Provision<'a> {
    /// 以指定工作区为根创建空计划。
    pub fn new(project: &'a Project) -> Self {
        Self {
            project,
            tools: Vec::new(),
            #[cfg(feature = "llvm")]
            llvm_extractor: None,
            #[cfg(feature = "qt")]
            qt_extractor: None,
        }
    }

    /// 加入一项工具。
    #[must_use]
    pub fn require(self, tool: Tool) -> Self {
        self.when(true, tool)
    }

    /// 按选测结果加入工具。未选中时不探测宿主或访问缓存。
    #[must_use]
    pub fn when(mut self, selected: bool, tool: Tool) -> Self {
        if !selected || self.tools.contains(&tool) {
            return self;
        }
        // 覆盖率准备包含同一份 Cargo 工具，保留首次选择的位置。
        if tool == Tool::Coverage
            && let Some(entry) = self
                .tools
                .iter_mut()
                .find(|item| **item == Tool::Cargo(LLVM_COV))
        {
            *entry = tool;
        } else if tool != Tool::Cargo(LLVM_COV) || !self.tools.contains(&Tool::Coverage) {
            self.tools.push(tool);
        }
        self
    }

    /// 查询已选工具，供调用方在执行前分别恢复缓存。
    pub fn tools(&self) -> &[Tool] {
        &self.tools
    }

    #[cfg(feature = "llvm")]
    /// 指定 Windows LLVM 安装程序所需的 7-Zip，不影响 Qt 的 CMake 解包。
    #[must_use]
    pub fn llvm_extractor(mut self, extractor: &'a Path) -> Self {
        self.llvm_extractor = Some(extractor);
        self
    }

    #[cfg(feature = "qt")]
    /// 指定解包 Qt 归档的 CMake 程序。
    #[must_use]
    pub fn qt_extractor(mut self, extractor: &'a Path) -> Self {
        self.qt_extractor = Some(extractor);
        self
    }

    /// 完成全部准备，返回每项结果。
    ///
    /// # Errors
    /// 任何一项失败立即停止，已成功的本地安装仍可复用。
    pub fn run(self) -> Result<Vec<Prepared>> {
        let mut results = Vec::new();
        self.run_each(|item| {
            results.push(item);
            Ok(())
        })?;
        Ok(results)
    }

    /// 每项成功即调用回调，可提前发布完整组。先校验所有规格，避免同目录互相覆盖。
    ///
    /// # Errors
    /// 标识冲突、准备或回调失败时返回错误，不再执行后续项。
    pub fn run_each(self, mut ready: impl FnMut(Prepared) -> Result) -> Result {
        let mut groups = std::collections::BTreeMap::new();
        let mut entries = Vec::new();
        for tool in self.tools {
            let cache = tool.cache(self.project)?;
            if let Some(group) = &cache
                && let Some(previous) = groups.insert(group.directory.clone(), group.key.clone())
                && previous != group.key
            {
                return Err(format!("工具缓存目录冲突：{}", group.directory.display()).into());
            }
            entries.push((tool, cache));
        }
        for (tool, cache) in entries {
            let extractor = match tool {
                #[cfg(feature = "llvm")]
                Tool::Llvm => self.llvm_extractor,
                #[cfg(feature = "qt")]
                Tool::Qt => self.qt_extractor,
                _ => None,
            };
            ready(tool.prepare(self.project, cache, extractor)?)?;
        }
        Ok(())
    }
}
