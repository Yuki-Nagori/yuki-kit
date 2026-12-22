//! POSIX 崩溃信号记录与 best-effort 回溯。

use std::os::fd::AsRawFd;
use std::sync::atomic::Ordering;

use super::{CRASH_LOG, CrashLog, format_u64};

/// 触发日志落地的崩溃信号集合（顺序即文档顺序）。
pub(super) const CRASH_SIGNALS: [libc::c_int; 6] = [
    libc::SIGSEGV,
    libc::SIGBUS,
    libc::SIGFPE,
    libc::SIGILL,
    libc::SIGABRT,
    libc::SIGTRAP,
];

// libc execinfo 接口；调用约束见 write_backtrace。
unsafe extern "C" {
    fn backtrace(buffer: *mut *mut libc::c_void, size: libc::c_int) -> libc::c_int;
    fn backtrace_symbols_fd(buffer: *const *mut libc::c_void, size: libc::c_int, fd: libc::c_int);
}

/// 仅 async-signal-safe 操作：write 与手动整数格式化（不分配、不用 snprintf）。
pub(super) fn write_all(fd: i32, data: &[u8]) {
    let mut pointer = data.as_ptr();
    let mut remaining = data.len();
    // SAFETY: pointer/remaining 始终指向调用方提供的缓冲区内部，循环由
    // remaining 收敛；libc::write 为 async-signal-safe。
    unsafe {
        while remaining > 0 {
            let written = libc::write(fd, pointer.cast(), remaining);
            if written <= 0 {
                return;
            }
            let written = written as usize;
            pointer = pointer.add(written);
            remaining -= written;
        }
    }
}

pub(super) fn write_text(fd: i32, text: &str) {
    write_all(fd, text.as_bytes());
}

/// 在栈上格式化整数，供日志文件与 stderr 共用。
pub(super) fn write_number(fd: i32, value: u64) {
    let mut buffer = [0u8; 24];
    write_all(fd, format_u64(&mut buffer, value));
}

pub(super) fn signal_name(signal: libc::c_int) -> &'static str {
    match signal {
        libc::SIGSEGV => "SIGSEGV",
        libc::SIGBUS => "SIGBUS",
        libc::SIGFPE => "SIGFPE",
        libc::SIGILL => "SIGILL",
        libc::SIGABRT => "SIGABRT",
        libc::SIGTRAP => "SIGTRAP",
        _ => "UNKNOWN",
    }
}

/// 写出崩溃标识和回溯。不恢复默认处置、不重发信号，便于测试覆盖
/// 记录路径；真正的信号处理器在记录后仍按原语义终止进程。
pub(super) fn record_crash(signal: libc::c_int) {
    let snapshot = CRASH_LOG.load(Ordering::Acquire);
    record_crash_snapshot(snapshot, signal, true);
}

pub(super) fn record_crash_snapshot(
    snapshot: *mut CrashLog,
    signal: libc::c_int,
    include_backtrace: bool,
) {
    let log = if snapshot.is_null() {
        None
    } else {
        // SAFETY: 仅发布已完整构造并泄露的不可变快照，发布后直到进程退出都不释放。
        Some(unsafe { &*snapshot })
    };
    let log_fd = log.map_or(-1, |log| log.file.as_raw_fd());
    if let Some(log) = log {
        write_all(log_fd, log.prefix.as_bytes());
        write_text(log_fd, signal_name(signal));
        write_text(log_fd, " pid=");
        write_number(log_fd, u64::from(std::process::id()));
        write_text(log_fd, "\n");
    }
    if let Some(log) = log {
        write_all(libc::STDERR_FILENO, log.prefix.as_bytes());
    }
    write_text(libc::STDERR_FILENO, signal_name(signal));
    write_text(libc::STDERR_FILENO, " pid=");
    write_number(libc::STDERR_FILENO, u64::from(std::process::id()));
    if let Some(log) = log {
        write_all(libc::STDERR_FILENO, log.log_line.as_bytes());
    }
    // 回溯可能触发分配器；两个目的地的基本记录必须先写出。
    if include_backtrace && log_fd >= 0 {
        write_backtrace(log_fd);
    }
    if include_backtrace {
        write_backtrace(libc::STDERR_FILENO);
    }
}

extern "C" fn crash_handler(signal: libc::c_int) {
    record_crash(signal);
    // SAFETY: 恢复默认处置后重发同一信号，保持 .ips 崩溃报告与内核退出
    // 语义；signal/raise 均为 async-signal-safe。
    unsafe {
        libc::signal(signal, libc::SIG_DFL);
        libc::raise(signal);
    }
}

fn write_backtrace(fd: i32) {
    // SAFETY: backtrace/backtrace_symbols_fd 会分配内存，非严格
    // async-signal-safe——崩溃点在分配器内时可能无回溯或阻塞；
    // buffer 为本栈帧上的定长数组，fd 为预打开日志或标准错误。
    unsafe {
        let mut buffer = [std::ptr::null_mut::<libc::c_void>(); 64];
        let count = backtrace(buffer.as_mut_ptr(), 64);
        if count > 0 {
            write_text(fd, "backtrace(unsymbolized; 符号对照见 .ips):\n");
            backtrace_symbols_fd(buffer.as_ptr(), count, fd);
        }
    }
}

pub(super) fn register_handlers() {
    for signal in CRASH_SIGNALS {
        // SAFETY: 注册进程级崩溃处理器；signal()（BSD 语义）保持处理器安装，
        // 处理器内部恢复默认处置并重发，保留系统崩溃报告链路。
        unsafe {
            libc::signal(
                signal,
                crash_handler as extern "C" fn(libc::c_int) as usize as libc::sighandler_t,
            );
        }
    }
}
