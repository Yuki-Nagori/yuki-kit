//! 进程级崩溃记录（047）：先向 stderr 与预打开的日志文件写出信号或
//! Windows SEH 异常码及 PID，再尝试 POSIX 回溯。POSIX 恢复默认处置并
//! 重发信号；Windows 继续默认异常处置，保留系统诊断与原始退出语义。
//!
//! 手写 unsafe 限于本模块及平台子模块的系统 FFI；调用方使用安全安装入口。
//!
//! 安全取舍：write/fd 操作为 async-signal-safe；backtrace* 会调用分配器，
//! 非严格安全——崩溃点位于分配器内时回溯可能缺失或阻塞。日志句柄与路径
//! 字节在安装时准备并常驻进程生命周期；除 best-effort 回溯外，POSIX
//! 处理器不解析路径、不分配内存。

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicPtr, Ordering};

#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

struct CrashLog {
    file: std::fs::File,
    path: PathBuf,
    log_line: std::ffi::CString,
    prefix: std::ffi::CString,
}

/// 当前完整输出快照；旧快照在进程退出前不释放，供异步处理器安全读取。
static CRASH_LOG: AtomicPtr<CrashLog> = AtomicPtr::new(std::ptr::null_mut());
/// 串行化安装、状态发布和处理器注册；崩溃回调绝不获取此锁。
static INSTALL_LOCK: Mutex<()> = Mutex::new(());

/// 在栈上将 `u64` 格式化为十进制 ASCII 字节切片，供 Unix 与 Windows 崩溃回调共用。
fn format_u64(buffer: &mut [u8; 24], mut value: u64) -> &[u8] {
    let mut at = buffer.len();
    loop {
        at -= 1;
        buffer[at] = b'0' + (value % 10) as u8;
        value /= 10;
        if value == 0 {
            break;
        }
    }
    &buffer[at..]
}

/// 安装处理器并创建日志文件；`log_dir` 为空时使用系统临时目录。返回日志
/// 路径。应用标识仅允许 ASCII 字母、数字、连字符和下划线；重复安装按安装锁
/// 的顺序替换完整快照。安装失败不影响已发布快照，正在执行的回调继续使用其
/// 读取的旧快照。
///
/// # Errors
/// 日志目录创建失败、日志文件打开失败或应用标识包含不允许的字符。
pub fn install_crash_handler(log_dir: &str, application: &str) -> std::io::Result<PathBuf> {
    let _install = INSTALL_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    validate_application(application)?;
    let dir = if log_dir.is_empty() {
        std::env::temp_dir()
    } else {
        PathBuf::from(log_dir)
    };
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("{application}-crash-{}.log", std::process::id()));
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)?;
    let log_line = std::ffi::CString::new(format!(" log={}\n", path.display()))
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidInput, "日志路径包含 NUL"))?;
    let prefix = std::ffi::CString::new(format!("{application} crash: "))
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidInput, "无效应用标识"))?;
    let snapshot = Box::into_raw(Box::new(CrashLog {
        file,
        path: path.clone(),
        log_line,
        prefix,
    }));
    // SAFETY: 已完整构造的快照泄露且保持不可变；Release 与回调 Acquire 配对，
    // 一次发布同时提供路径、输出字节和仍打开的文件句柄。
    CRASH_LOG.store(snapshot, Ordering::Release);
    #[cfg(unix)]
    unix::register_handlers();
    #[cfg(windows)]
    windows::register_handlers();
    Ok(path)
}

/// 当前崩溃日志路径（未安装返回 None）。
#[must_use]
pub fn crash_log_path() -> Option<PathBuf> {
    let snapshot = CRASH_LOG.load(Ordering::Acquire);
    if snapshot.is_null() {
        return None;
    }
    // SAFETY: 已发布快照进程生命周期内不释放。
    Some(unsafe { &*snapshot }.path.clone())
}

fn validate_application(application: &str) -> std::io::Result<()> {
    if application.is_empty()
        || !application
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "应用标识只能包含 ASCII 字母、数字、连字符和下划线",
        ));
    }
    Ok(())
}

// Miri 不支持子进程/信号与 Win32 FFI 等进程边界调用；这些测试只在真实平台
// 执行（032 Miri 边界登记），Miri 下仍编译 crash 模块本体。
#[cfg(all(test, not(miri)))]
mod tests {
    use super::*;
    #[cfg(unix)]
    use std::os::fd::AsRawFd;

    /// 记录与安装都改进程级 fd；并行测试会互相覆盖。
    #[cfg(unix)]
    fn lock_crash_state() -> std::sync::MutexGuard<'static, ()> {
        static TEST_LOCK: Mutex<()> = Mutex::new(());
        TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// 使用全新进程触发崩溃，避免污染父测试进程的处理器及退出状态。
    #[cfg(any(unix, windows))]
    #[test]
    fn handler_logs_crash_and_preserves_exit() -> std::io::Result<()> {
        use std::process::{Command, Stdio};

        let dir =
            std::env::temp_dir().join(format!("yuki-platform-crash-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        let child = Command::new(std::env::current_exe()?)
            .args([
                "--ignored",
                "--exact",
                "crash::tests::crash_subprocess_entry",
                "--nocapture",
            ])
            .env("YUKI_CRASH_TEST_DIR", &dir)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let pid = child.id();
        let output = child.wait_with_output()?;
        let stderr = String::from_utf8_lossy(&output.stderr);
        #[cfg(unix)]
        {
            use std::os::unix::process::ExitStatusExt;
            assert_eq!(output.status.signal(), Some(libc::SIGSEGV), "{stderr}");
        }
        #[cfg(windows)]
        assert_eq!(
            output.status.code().map(|code| code as u32),
            Some(0xc000_0005),
            "{stderr}"
        );
        let path = dir.join(format!("sample-app-crash-{pid}.log"));
        let content = std::fs::read_to_string(&path)?;
        #[cfg(unix)]
        let header = format!("sample-app crash: SIGSEGV pid={pid}");
        #[cfg(windows)]
        let header = format!("sample-app crash: Windows SEH code=0xC0000005 pid={pid}");
        assert_eq!(content.lines().next(), Some(header.as_str()), "{content}");
        assert!(
            stderr.starts_with(&format!("{header} log={}\n", path.display())),
            "{stderr}"
        );
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[cfg(any(unix, windows))]
    #[test]
    #[ignore = "Controlled crash child; handler_logs_crash_and_preserves_exit launches this explicitly"]
    fn crash_subprocess_entry() -> std::io::Result<()> {
        let dir = std::env::var("YUKI_CRASH_TEST_DIR")
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidInput, error))?;
        let path = install_crash_handler(&dir, "sample-app")?;
        assert_eq!(crash_log_path().as_deref(), Some(path.as_path()));
        #[cfg(unix)]
        // SAFETY: 此测试仅在独立子进程、日志已安装后触发；信号处理器应恢复
        // 默认处置并以同一信号终止。_exit(77) 标识信号意外返回的失败路径。
        unsafe {
            libc::raise(libc::SIGSEGV);
            libc::_exit(77);
        }
        #[cfg(windows)]
        {
            // 仅抑制测试子进程的 WER 界面，保留系统异常终止路径，避免 CI 弹窗等待。
            // SAFETY: FFI 参数为文档定义的 NO_UI 标志与无附加参数的非连续异常；
            // 此入口已通过显式环境变量确认运行在独立测试子进程。
            unsafe {
                const WER_FAULT_REPORTING_NO_UI: u32 = 32;
                let result = WerSetFlags(WER_FAULT_REPORTING_NO_UI);
                assert!(result >= 0, "WerSetFlags failed: {result:#x}");
                RaiseException(0xc000_0005, 1, 0, std::ptr::null());
            }
            std::process::exit(77);
        }
    }

    #[cfg(windows)]
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn WerSetFlags(flags: u32) -> i32;
        fn RaiseException(code: u32, flags: u32, count: u32, arguments: *const usize);
    }

    #[cfg(unix)]
    #[test]
    fn formatting_helpers_write_expected_bytes() -> std::io::Result<()> {
        let path = std::env::temp_dir().join(format!(
            "yuki-platform-crash-format-test-{}",
            std::process::id()
        ));
        let file = std::fs::File::create(&path)?;
        let fd = file.as_raw_fd();
        unix::write_text(fd, "prefix:");
        unix::write_number(fd, 0);
        unix::write_text(fd, ",");
        unix::write_number(fd, 42);
        unix::write_text(fd, ",");
        unix::write_number(fd, u64::MAX);
        drop(file);
        let content = std::fs::read_to_string(&path)?;
        assert_eq!(content, format!("prefix:0,42,{}", u64::MAX));
        assert_eq!(unix::signal_name(libc::SIGSEGV), "SIGSEGV");
        assert_eq!(unix::signal_name(libc::SIGBUS), "SIGBUS");
        assert_eq!(unix::signal_name(libc::SIGFPE), "SIGFPE");
        assert_eq!(unix::signal_name(libc::SIGILL), "SIGILL");
        assert_eq!(unix::signal_name(libc::SIGABRT), "SIGABRT");
        assert_eq!(unix::signal_name(libc::SIGTRAP), "SIGTRAP");
        assert_eq!(unix::signal_name(-1), "UNKNOWN");
        unix::write_all(-1, b"ignored");
        std::fs::remove_file(path)?;
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn record_crash_writes_log_without_terminating() -> std::io::Result<()> {
        let _guard = lock_crash_state();
        let path =
            std::env::temp_dir().join(format!("yuki-platform-crash-record-{}", std::process::id()));
        let file = std::fs::File::create(&path)?;
        let prefix = std::ffi::CString::new("sample-app crash: ")
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidInput, error))?;
        let log_line = std::ffi::CString::new(" log=/tmp/sample-record\n")
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidInput, error))?;
        let snapshot = Box::into_raw(Box::new(CrashLog {
            file,
            path: path.clone(),
            log_line,
            prefix,
        }));
        let previous = CRASH_LOG.swap(snapshot, Ordering::AcqRel);
        unix::record_crash(libc::SIGBUS);
        CRASH_LOG.store(previous, Ordering::Release);
        let content = std::fs::read_to_string(&path)?;
        let header = format!("sample-app crash: SIGBUS pid={}\n", std::process::id());
        assert!(content.starts_with(&header), "{content}");
        assert!(
            content.contains("backtrace(unsymbolized; 符号对照见 .ips):\n"),
            "{content}"
        );
        std::fs::remove_file(path)?;
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn install_rejects_unusable_directory_and_accepts_empty_dir() -> std::io::Result<()> {
        let _guard = lock_crash_state();
        let root = std::env::temp_dir().join(format!(
            "yuki-platform-crash-install-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&root)?;
        let blocking = root.join("not-a-directory");
        std::fs::File::create(&blocking)?;
        let blocking_text = blocking.to_str().ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::InvalidInput, "临时路径不是 UTF-8")
        })?;
        let failed = install_crash_handler(blocking_text, "sample-app");
        assert!(failed.is_err(), "{failed:?}");

        let installed = install_crash_handler("", "sample-app")?;
        assert!(installed.is_file(), "{}", installed.display());
        assert_eq!(crash_log_path().as_deref(), Some(installed.as_path()));
        for signal in unix::CRASH_SIGNALS {
            // SAFETY: 测试结束恢复默认处置，避免后续用例继承本进程处理器。
            unsafe {
                libc::signal(signal, libc::SIG_DFL);
            }
        }
        std::fs::remove_file(&installed)?;
        std::fs::remove_dir_all(root)?;
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn install_uses_configured_application_stem() -> std::io::Result<()> {
        let _guard = lock_crash_state();
        let root =
            std::env::temp_dir().join(format!("yuki-platform-crash-name-{}", std::process::id()));
        std::fs::create_dir_all(&root)?;
        let root_text = root.to_string_lossy();
        let path = install_crash_handler(&root_text, "solver_worker-2")?;
        let expected = format!("solver_worker-2-crash-{}.log", std::process::id());
        assert_eq!(
            path.file_name().and_then(|name| name.to_str()),
            Some(expected.as_str())
        );
        assert_eq!(
            validate_application("../bad").unwrap_err().kind(),
            std::io::ErrorKind::InvalidInput
        );
        for signal in unix::CRASH_SIGNALS {
            // SAFETY: 测试结束恢复默认处置，避免后续用例继承本进程处理器。
            unsafe {
                libc::signal(signal, libc::SIG_DFL);
            }
        }
        std::fs::remove_dir_all(root)?;
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn crash_uses_one_matching_configuration_snapshot() -> std::io::Result<()> {
        let _guard = lock_crash_state();
        let previous = CRASH_LOG.load(Ordering::Acquire);
        let root =
            std::env::temp_dir().join(format!("yuki-platform-crash-pair-{}", std::process::id()));
        let first = root.join("first");
        let second = root.join("second");
        std::fs::create_dir_all(&first)?;
        std::fs::create_dir_all(&second)?;
        let first_path = install_crash_handler(
            first
                .to_str()
                .ok_or_else(|| std::io::Error::other("non-UTF-8 fixture"))?,
            "first_app",
        )?;
        let first_snapshot = CRASH_LOG.load(Ordering::Acquire);
        let second_path = install_crash_handler(
            second
                .to_str()
                .ok_or_else(|| std::io::Error::other("non-UTF-8 fixture"))?,
            "second_app",
        )?;
        assert_eq!(crash_log_path().as_deref(), Some(second_path.as_path()));
        let second_snapshot = CRASH_LOG.load(Ordering::Acquire);
        // 模拟回调在重新安装前已读到旧快照，但在重新安装后才写出记录。
        unix::record_crash_snapshot(first_snapshot, libc::SIGBUS, false);
        unix::record_crash_snapshot(second_snapshot, libc::SIGBUS, false);
        // 恢复测试前状态；新快照仍保持泄露，避免异步读者悬空。
        CRASH_LOG.store(previous, Ordering::Release);
        for signal in unix::CRASH_SIGNALS {
            // SAFETY: 测试结束恢复默认处置，避免后续用例继承本进程处理器。
            unsafe {
                libc::signal(signal, libc::SIG_DFL);
            }
        }
        let first_content = std::fs::read_to_string(&first_path)?;
        let second_content = std::fs::read_to_string(&second_path)?;
        for (application, content) in [("first_app", first_content), ("second_app", second_content)]
        {
            assert!(
                content.starts_with(&format!(
                    "{application} crash: SIGBUS pid={}",
                    std::process::id()
                )),
                "{content}"
            );
        }
        std::fs::remove_dir_all(root)?;
        Ok(())
    }
}
