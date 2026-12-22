//! Windows MSVC Build Tools 与 Windows SDK 发现实现。

use super::MsvcTool;

pub(super) fn msvc_tool(target: &str) -> Result<MsvcTool, String> {
    if !target.contains("windows-msvc") {
        return Err(format!("目标不是 windows-msvc：{target}"));
    }

    #[cfg(windows)]
    {
        cc::windows_registry::find_tool(target, "cl.exe")
            .map(|tool| MsvcTool {
                path: tool.path().to_path_buf(),
                env: tool
                    .to_command()
                    .get_envs()
                    .filter_map(|(name, value)| Some((name.to_owned(), value?.to_owned())))
                    .collect(),
            })
            .ok_or_else(|| {
                "未找到 MSVC Build Tools / Windows SDK；请安装平台 SDK 后重试".to_owned()
            })
    }
    #[cfg(not(windows))]
    {
        Err("未找到 MSVC Build Tools / Windows SDK；请安装平台 SDK 后重试".to_owned())
    }
}
