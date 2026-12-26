//! 与 process::spawn 配套的独立组首领。标准输入为全双工控制连接。

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn main() -> std::io::Result<()> {
    use rustix::process::{Signal, getpgrp, getpid, kill_process_group};
    use std::{
        io::{self, Read, Write},
        os::{
            fd::AsFd,
            unix::{net::UnixStream, process::ExitStatusExt},
        },
        process::{Command, Stdio},
        time::Duration,
    };
    if getpgrp() != getpid() {
        return Err(io::Error::other("supervisor must lead its process group"));
    }
    let mut args = std::env::args_os().skip(1);
    let program = args.next().ok_or(io::ErrorKind::InvalidInput)?;
    // 复制得到带 CLOEXEC 的控制端，目标自身的标准输入会替换为空设备。
    let mut control = UnixStream::from(io::stdin().as_fd().try_clone_to_owned()?);
    use rustix::net::{SocketType, sockopt::socket_type};
    if socket_type(&control)? != SocketType::STREAM || !std::path::Path::new(&program).is_absolute()
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected a stream and an absolute path",
        ));
    }
    control.peer_addr()?;
    control.set_nonblocking(true)?;
    let mut target = Some(
        Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .spawn(),
    );
    // 即使目标启动失败，也先确认创建已经结束，随后再报告具体错误。
    if control.write_all(&[0]).is_err() {
        kill_process_group(getpgrp(), Signal::KILL)?;
        return Ok(());
    }
    // 单线程按顺序完成创建和断连处理，避免监视线程在创建中途提前结束进程组。
    loop {
        match control.read(&mut [0]) {
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => (),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            _ => break,
        }
        if let Some(child) = target.as_mut() {
            let state = match child {
                Ok(child) => child.try_wait(),
                Err(e) => Err(io::Error::from_raw_os_error(
                    e.raw_os_error().unwrap_or(libc::EIO),
                )),
            };
            let (kind, value) = match state {
                Ok(None) => {
                    std::thread::sleep(Duration::from_millis(5));
                    continue;
                }
                Ok(Some(status)) => (1, status.into_raw()),
                Err(e) => (2, e.raw_os_error().unwrap_or(libc::EIO)),
            };
            let [a, b, c, d] = value.to_ne_bytes();
            if control.write_all(&[kind, a, b, c, d]).is_err() {
                break;
            }
            target = None;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    kill_process_group(getpgrp(), Signal::KILL)?;
    Ok(())
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn main() {}
