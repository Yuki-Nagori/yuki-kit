//! uv 制品不接受解压工具参数。
#![cfg(feature = "uv")]

use std::process::Command;

#[test]
fn uv_rejects_extractor() -> std::io::Result<()> {
    let output = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args(["assets", "uv", "--extractor", "unused"])
        .output()?;
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    Ok(())
}
