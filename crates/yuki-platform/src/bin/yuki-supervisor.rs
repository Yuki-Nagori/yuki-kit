//! 与 process::spawn 配套的独立组首领。标准输入为全双工控制连接。

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn main() -> std::io::Result<()> {
    yuki_platform::process::supervisor_main(|| {})
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn main() {}
