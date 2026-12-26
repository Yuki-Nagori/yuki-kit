//! Unix 独立监督程序的入口。

/// 仅供 [super::spawn] 启动的独立可执行程序在 main 中调用。
/// 从命令行和标准输入接收启动描述。控制连接断开时向包括自身的整个进程组
/// 发送 SIGKILL，不能在普通宿主进程内调用。监督程序必须和宿主使用同版本的库。
///
/// 目标退出或启动失败后、发送状态前调用一次 `before_report`，可用于写出诊断。
/// 标准输出与目标共享，诊断须写到独立位置。
/// 无需诊断时传入 `|| {}`。回调须及时返回，不得改变进程组或控制连接。
/// 宿主断开或强制停止时不保证回调运行。回调 panic 展开时尝试终止本组。
///
/// # Errors
/// 启动描述、控制连接或终止操作无效时返回错误。目标本身的错误通过控制连接报告。
pub fn supervisor_main(before_report: fn()) -> std::io::Result<()> {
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
            if report(&mut control, kind, value, before_report).is_err() {
                break;
            }
            target = None;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    kill_process_group(getpgrp(), Signal::KILL)?;
    Ok(())
}

// 先结束诊断再发送状态，避免宿主收到状态立即强杀。回调展开与写入失败均走断连清理。
fn report(
    control: &mut impl std::io::Write,
    kind: u8,
    value: i32,
    before_report: impl FnOnce() + std::panic::UnwindSafe,
) -> std::io::Result<()> {
    if let Err(payload) = std::panic::catch_unwind(before_report) {
        // 自定义载荷的析构可能再次展开。监督进程即将终止，不能让析构阻断组清理。
        std::mem::forget(payload);
        return Err(std::io::Error::other("supervisor callback panicked"));
    }
    let [a, b, c, d] = value.to_ne_bytes();
    control.write_all(&[kind, a, b, c, d])
}

#[cfg(test)]
mod tests {
    use super::report;
    use std::{
        io,
        sync::atomic::{AtomicUsize, Ordering},
    };

    #[test]
    fn diagnostics_run_once_before_status_or_error() -> io::Result<()> {
        struct Sink(AtomicUsize);
        impl io::Write for &Sink {
            fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
                assert_eq!(self.0.load(Ordering::SeqCst), 1);
                Ok(buf.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        for kind in [1, 2] {
            let sink = Sink(AtomicUsize::new(0));
            report(&mut &sink, kind, 17, || {
                sink.0.fetch_add(1, Ordering::SeqCst);
            })?;
            assert_eq!(sink.0.load(Ordering::SeqCst), 1);
        }
        Ok(())
    }

    #[test]
    #[cfg(panic = "unwind")]
    fn callback_panic_never_publishes_success() {
        let mut bytes = Vec::new();
        struct PanickingDrop;
        impl Drop for PanickingDrop {
            fn drop(&mut self) {
                panic!("fixture payload dropped");
            }
        }
        assert!(report(&mut bytes, 1, 0, || std::panic::panic_any(PanickingDrop)).is_err());
        assert!(bytes.is_empty());
    }
}
