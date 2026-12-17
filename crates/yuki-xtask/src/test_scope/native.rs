//! 按消费仓的独立原生目录和跨语言依赖扩展 CI 计划。

use super::{ChangePlan, CiPolicy};
use crate::{Result, paths::Project};
use std::io::Write;

/// 与 Rust 计划一起计算原生门禁。只把不参与 Cargo 构建的目录列入独立原生目录。
#[derive(Clone, Copy, Debug, Default)]
pub struct NativePolicy<'a> {
    /// 仓库相对目录，必须以 / 结尾。只接管其中识别出的原生文件。
    pub roots: &'a [&'a str],
    /// 影响原生构建或 QML 类型的 Rust 包，包括跨语言绑定和构建工具。
    pub bridge_packages: &'a [&'a str],
}

/// 原生门禁。全量时各项均为 true，实际运行哪些工具由消费仓决定。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NativePlan {
    /// 检查 C/C++ 或 Objective-C++。
    pub cpp: bool,
    /// 检查 CMake 配置。
    pub cmake: bool,
    /// 检查 QML。
    pub qml: bool,
    /// 共享输入变化，不能仅扫描变更的翻译单元。
    pub full: bool,
}

impl NativePlan {
    const FULL: Self = Self {
        cpp: true,
        cmake: true,
        qml: true,
        full: true,
    };

    fn include(&mut self, path: &str) -> bool {
        let name = path.rsplit('/').next().unwrap_or(path);
        let extension = name.rsplit_once('.').map(|(_, ext)| ext);
        match (name, extension) {
            ("CMakeLists.txt" | "CMakePresets.json", _)
            | (_, Some("cmake" | "h" | "hpp" | "hh" | "hxx" | "inl")) => *self = Self::FULL,
            (_, Some("c" | "cc" | "cpp" | "cxx" | "m" | "mm")) => self.cpp = true,
            ("qmldir", _) | (_, Some("qml" | "qmltypes" | "js" | "mjs")) => self.qml = true,
            _ => return false,
        }
        true
    }
}

impl NativePolicy<'_> {
    /// 输出 Rust 计划与 native、cpp、cmake、qml、native_full 门禁。仅在显式目录内
    /// 分流已知原生输入。独立路径优先，未知输入走 Rust 选测，全量回退同时覆盖原生检查。
    ///
    /// # Errors
    /// Cargo 计划失败或输出无法写入时返回错误。
    pub fn write_ci_plan(
        &self,
        rust: &CiPolicy<'_>,
        project: &Project,
        paths: &[String],
        force_full: bool,
        mut output: impl Write,
    ) -> Result<(ChangePlan, NativePlan)> {
        let mut native = NativePlan::default();
        let plan = rust.plan_excluding(project, paths, force_full, |path| {
            if !self
                .roots
                .iter()
                .any(|root| root.ends_with('/') && path.starts_with(root))
                || path.starts_with(".github/")
            {
                return false;
            }
            if native.include(path) {
                return true;
            }
            // 原生目录内的未知输入即使归属某个 Rust 包，也不能漏掉原生检查。
            if !path.ends_with(".md") {
                native = NativePlan::FULL;
            }
            false
        })?;
        let plan = rust.write_outputs(plan, paths.len(), &mut output)?;
        if plan.full_scope
            || self
                .bridge_packages
                .iter()
                .any(|pkg| plan.packages.contains(*pkg))
        {
            native = NativePlan::FULL;
        }
        writeln!(
            output,
            "native={}",
            native.cpp || native.cmake || native.qml
        )?;
        writeln!(output, "cpp={}", native.cpp)?;
        writeln!(output, "cmake={}", native.cmake)?;
        writeln!(output, "qml={}", native.qml)?;
        writeln!(output, "native_full={}", native.full)?;
        Ok((plan, native))
    }
}
