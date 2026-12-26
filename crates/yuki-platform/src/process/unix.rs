//! Unix 监督程序持有组号，目标退出与监督程序回收分开处理。

use std::ffi::OsString;
use std::fs::File;
use std::io::{self, Read};
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::Duration;

/// 监督程序和控制连接的独占所有者。丢弃时尽力清理，需诊断时显式调用 [Self::finish]。
pub struct ManagedChild {
    supervisor: Child,
    control: UnixStream,
    frame: [u8; 6],
    used: usize,
    signalled: bool,
    finished: bool,
}

impl ManagedChild {
    /// 返回监督进程 PID，即受控进程组 ID。
    pub fn id(&self) -> u32 {
        self.supervisor.id()
    }

    /// 非阻塞查询目标状态。启动和等待错误由监督程序异步返回。已收到的状态可重复查询。
    pub fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        while self.used < self.frame.len() {
            match self.control.read(&mut self.frame[self.used..]) {
                Ok(0) => {
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "supervisor disconnected",
                    ));
                }
                Ok(count) => {
                    self.used += count;
                    if self.frame[0] != 0 {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            "invalid supervisor startup frame",
                        ));
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(None),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            }
        }
        let [ready, kind, a, b, c, d] = self.frame;
        let value = i32::from_ne_bytes([a, b, c, d]);
        match (ready, kind) {
            (0, 1) => Ok(Some(ExitStatus::from_raw(value))),
            (0, 2) if value > 0 => Err(io::Error::from_raw_os_error(value)),
            _ => Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid supervisor response",
            )),
        }
    }

    /// 请求终止整个进程组。不能覆盖脱组或无权发送信号的进程。
    /// 最多等两秒确认创建结束。未确认时仍尝试强杀，返回超时表示可能仍有进程。
    /// 组首领回收后不再使用旧组号。
    pub fn kill_tree(&mut self) -> io::Result<()> {
        use rustix::process::{Pid, Signal, kill_process_group};
        if self.finished || self.signalled {
            return Ok(());
        }
        // 监督者在目标 spawn 返回后才发首字节，避免创建途中只杀掉组首领。
        let started = std::time::Instant::now();
        let mut timed_out = false;
        while self.used == 0 {
            if self.try_wait().is_err() || self.used != 0 {
                break;
            }
            if started.elapsed() >= Duration::from_secs(2) {
                timed_out = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        kill_process_group(Pid::from_child(&self.supervisor), Signal::KILL)?;
        // 首次信号成功后组内可能已无活动成员。重复发送不再能可靠判断首次结果。
        self.signalled = true;
        if timed_out {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "supervisor startup not confirmed before kill",
            ));
        }
        Ok(())
    }

    // Darwin 发送组信号时可能漏掉正在创建的成员。保留组首领的等待状态，
    // 在其退出后、组号仍不可复用时再尝试一次，缩小并发派生窗口。
    #[cfg(target_os = "macos")]
    fn sweep_after_exit(&self, started: std::time::Instant, limit: Duration) -> io::Result<()> {
        use rustix::{
            io::Errno,
            process::{Pid, Signal, WaitId, WaitIdOptions as Options, kill_process_group, waitid},
        };
        let pid = Pid::from_child(&self.supervisor);
        loop {
            match waitid(
                WaitId::Pid(pid),
                Options::EXITED | Options::NOHANG | Options::NOWAIT,
            ) {
                Ok(Some(_)) => break,
                Ok(None) | Err(Errno::INTR) => (),
                Err(e) => return Err(e.into()),
            }
            if started.elapsed() >= limit {
                return Err(io::ErrorKind::TimedOut.into());
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        match kill_process_group(pid, Signal::KILL) {
            // 首轮成功且监督者已退出。仅有僵尸时 Darwin 也返回 EPERM，
            // 不能由第二轮信号区分空组和已改变权限的残留成员。
            Ok(()) | Err(Errno::PERM | Errno::SRCH) => Ok(()),
            Err(e) => Err(e.into()),
        }
    }

    /// 强制停止组，发信号后最多等待两秒回收监督程序。成功无法证明所有后代均已退出。
    /// macOS 会在回收前补发一次组信号，仍无法排除权限变化或并发派生。
    pub fn finish(&mut self) -> io::Result<()> {
        if self.finished {
            return Ok(());
        }
        let group = self.kill_tree();
        if group.is_err() {
            let _ = self.control.shutdown(std::net::Shutdown::Both);
        }
        let started = std::time::Instant::now();
        let limit = Duration::from_secs(2);
        #[cfg(target_os = "macos")]
        let group = if self.signalled {
            // 创建确认超时也可能已经成功发送首轮信号，仍须在失去组号前补杀。
            match (group, self.sweep_after_exit(started, limit)) {
                (Err(first), Err(second)) => Err(io::Error::new(
                    first.kind(),
                    format!("{first}; follow-up: {second}"),
                )),
                (result, Ok(())) | (Ok(()), result) => result,
            }
        } else {
            group
        };
        let reap = super::terminate_and_reap(
            &mut self.supervisor,
            limit.saturating_sub(started.elapsed()),
        );
        self.finished = reap.is_ok();
        match (group, reap) {
            (Err(a), Err(b)) => Err(io::Error::new(
                a.kind(),
                format!("killpg: {a}; supervisor: {b}"),
            )),
            (result, Ok(())) | (Ok(()), result) => result,
        }
    }
}

impl Drop for ManagedChild {
    fn drop(&mut self) {
        let _ = self.finish();
    }
}

/// 启动独立进程组。两个程序均须提供绝对路径，监督程序须来自同一版本。
/// 目标继承环境和工作目录，标准输入为空。未指定输出文件时捕获 stdout、丢弃 stderr。
/// 宿主不得自动或从其他线程回收监督者，控制连接不得泄漏给其他进程。
///
/// # Errors
/// 监督程序启动失败直接返回错误，目标启动失败通过 [ManagedChild::try_wait] 返回。
pub fn spawn(
    supervisor: &Path,
    program: &Path,
    args: &[OsString],
    stdout: Option<File>,
    stderr: Option<File>,
) -> io::Result<(ManagedChild, Option<File>)> {
    if !supervisor.is_absolute() || !program.is_absolute() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "paths must be absolute",
        ));
    }
    let mut action = std::mem::MaybeUninit::<libc::sigaction>::uninit();
    // SAFETY: 仅读取当前信号配置，输出缓冲区可写且大小正确。
    if unsafe { libc::sigaction(libc::SIGCHLD, std::ptr::null(), action.as_mut_ptr()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: 成功返回后 sigaction 已初始化输出。
    let action = unsafe { action.assume_init() };
    if action.sa_sigaction == libc::SIG_IGN || action.sa_flags & libc::SA_NOCLDWAIT != 0 {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "automatic child reaping enabled",
        ));
    }
    let (control, endpoint) = UnixStream::pair()?;
    control.set_nonblocking(true)?;
    let mut child = Command::new(supervisor)
        .arg(program)
        .args(args)
        .process_group(0)
        .stdin(Stdio::from(OwnedFd::from(endpoint)))
        .stdout(stdout.map_or_else(Stdio::piped, Stdio::from))
        .stderr(stderr.map_or_else(Stdio::null, Stdio::from))
        .spawn()?;
    let output = child
        .stdout
        .take()
        .map(|out| File::from(OwnedFd::from(out)));
    Ok((
        ManagedChild {
            supervisor: child,
            control,
            frame: [0; 6],
            signalled: false,
            used: 0,
            finished: false,
        },
        output,
    ))
}
