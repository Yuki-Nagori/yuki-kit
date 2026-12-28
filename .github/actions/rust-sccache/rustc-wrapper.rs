//! CI 专用。仅为 KIT_SKIP_STATICLIB 指定的 crate 绕过静态库缓存。
//
// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Caret contributors
// 署名：Yuki Lu
// 改自 Caret 的 .github/actions/caret-sccache/rustc-wrapper.rs（39667b97655a）。
// 将包名和 sccache 路径改为环境配置，支持逗号分隔的输出类型。

use std::ffi::OsString;

fn bypass_cache(args: &[OsString], target: &str) -> bool {
    if target.is_empty() {
        return false;
    }
    let mut matches_name = false;
    let mut staticlib = false;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let Some(arg) = arg.to_str() else { continue };
        if arg == "--" {
            break;
        }
        let (flag, value) = match arg.split_once('=') {
            Some(pair) => pair,
            None if matches!(arg, "--crate-name" | "--crate-type") => {
                let Some(value) = args.next().and_then(|v| v.to_str()) else {
                    return false;
                };
                (arg, value)
            }
            None => continue,
        };
        match flag {
            "--crate-name" => matches_name = value == target,
            "--crate-type" => staticlib |= value.split(',').any(|kind| kind == "staticlib"),
            _ => {}
        }
    }
    matches_name && staticlib
}

#[cfg(not(test))]
fn main() -> std::io::Result<()> {
    use std::{env, io, process::Command};

    let mut argv = env::args_os().skip(1);
    let compiler = argv.next().ok_or(io::ErrorKind::InvalidInput)?;
    let args = argv.collect::<Vec<_>>();
    let target = env::var("KIT_SKIP_STATICLIB").unwrap_or_default();
    let mut command = if bypass_cache(&args, &target) {
        eprintln!("Compiling {target} staticlib outside sccache");
        Command::new(compiler)
    } else {
        let mut cache = Command::new(env::var_os("KIT_SCCACHE").ok_or(io::ErrorKind::NotFound)?);
        cache.arg(compiler);
        cache
    };
    command.args(args);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        Err(command.exec())
    }
    #[cfg(not(unix))]
    std::process::exit(command.status()?.code().unwrap_or(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bypass(args: &str, target: &str) -> bool {
        bypass_cache(
            &args
                .split_whitespace()
                .map(OsString::from)
                .collect::<Vec<_>>(),
            target,
        )
    }

    #[test]
    fn accepts_combined_and_repeated_crate_types() {
        for args in [
            "--crate-name bridge --crate-type rlib --crate-type staticlib",
            "--crate-type=staticlib --crate-name=bridge --crate-type=rlib",
            "--crate-name bridge --crate-type=rlib,staticlib",
            "--crate-type staticlib,rlib --crate-name=bridge",
            "--crate-name=bridge --crate-type=staticlib",
        ] {
            assert!(bypass(args, "bridge"), "{args}");
        }
    }

    #[test]
    fn forwards_other_compilations_and_probes() {
        for args in [
            "--crate-name bridge --crate-type rlib",
            "--crate-name bridge --test",
            "--crate-name bridge_tools --crate-type staticlib",
            "--crate-name bridge --crate-type=rlib,notstaticlib",
            "--crate-name bridge -- --crate-type staticlib",
            "--crate-type staticlib",
            "-vV",
        ] {
            assert!(!bypass(args, "bridge"), "{args}");
        }
        assert!(!bypass("--crate-name bridge --crate-type staticlib", ""));
    }
}
