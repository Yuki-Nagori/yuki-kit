//! Windows 顶层 SEH 异常记录过滤器。

use std::os::windows::io::AsRawHandle;
use std::sync::atomic::Ordering;

use super::{CRASH_LOG, format_u64};

const STD_ERROR_HANDLE: u32 = 0xffff_fff4;

// Win32 ABI 布局；只读取异常码，保留完整记录以准确表达系统提供的类型。
#[repr(C)]
struct ExceptionRecord {
    code: u32,
    flags: u32,
    record: *const ExceptionRecord,
    address: *const std::ffi::c_void,
    parameter_count: u32,
    information: [usize; 15],
}

#[repr(C)]
struct ExceptionPointers {
    record: *const ExceptionRecord,
    context: *const std::ffi::c_void,
}

unsafe extern "system" {
    fn GetStdHandle(which: u32) -> *mut std::ffi::c_void;
    fn SetUnhandledExceptionFilter(
        filter: Option<unsafe extern "system" fn(*const ExceptionPointers) -> i32>,
    ) -> Option<unsafe extern "system" fn(*const ExceptionPointers) -> i32>;
    fn WriteFile(
        handle: *mut std::ffi::c_void,
        buffer: *const std::ffi::c_void,
        bytes_to_write: u32,
        bytes_written: *mut u32,
        overlapped: *mut std::ffi::c_void,
    ) -> i32;
}

fn write_all_windows(handle: *mut std::ffi::c_void, mut data: &[u8]) {
    if handle.is_null() {
        return;
    }
    while !data.is_empty() {
        let chunk_len = data.len().min(u32::MAX as usize) as u32;
        let mut written = 0u32;
        // SAFETY: handle 来自安装期常驻的文件句柄或 Windows 标准错误句柄；
        // buffer/长度指向仍存活的当前切片，overlapped 为空表示同步写出。
        let success = unsafe {
            WriteFile(
                handle,
                data.as_ptr().cast(),
                chunk_len,
                &mut written,
                std::ptr::null_mut(),
            )
        };
        if success == 0 || written == 0 {
            return;
        }
        data = &data[written as usize..];
    }
}

fn write_number_windows(handle: *mut std::ffi::c_void, value: u64) {
    let mut buffer = [0u8; 24];
    write_all_windows(handle, format_u64(&mut buffer, value));
}

fn write_exception_code_windows(handle: *mut std::ffi::c_void, mut code: u32) {
    let mut buffer = *b"0x00000000";
    for at in (2..buffer.len()).rev() {
        buffer[at] = b"0123456789ABCDEF"[(code & 0xf) as usize];
        code >>= 4;
    }
    write_all_windows(handle, &buffer);
}

fn write_windows_header(handle: *mut std::ffi::c_void, code: Option<u32>) {
    write_all_windows(handle, b"Windows SEH code=");
    if let Some(code) = code {
        write_exception_code_windows(handle, code);
    } else {
        write_all_windows(handle, b"UNKNOWN");
    }
    write_all_windows(handle, b" pid=");
    write_number_windows(handle, u64::from(std::process::id()));
}

unsafe extern "system" fn windows_exception_handler(exception: *const ExceptionPointers) -> i32 {
    // SAFETY: Windows 回调期间提供有效异常记录；空指针仅作为防御性路径。
    let code = unsafe {
        exception
            .as_ref()
            .and_then(|p| p.record.as_ref())
            .map(|r| r.code)
    };
    let snapshot = CRASH_LOG.load(Ordering::Acquire);
    let log = if snapshot.is_null() {
        None
    } else {
        // SAFETY: Release 只发布已构造且永久保留的不可变快照。
        Some(unsafe { &*snapshot })
    };
    if let Some(log) = log {
        let handle = log.file.as_raw_handle().cast();
        write_all_windows(handle, log.prefix.as_bytes());
        write_windows_header(handle, code);
        write_all_windows(handle, b"\n");
    }
    // SAFETY: 未处理异常回调期间 Windows 提供标准错误句柄。
    let stderr = unsafe { GetStdHandle(STD_ERROR_HANDLE) };
    if let Some(log) = log {
        write_all_windows(stderr, log.prefix.as_bytes());
        write_windows_header(stderr, code);
        write_all_windows(stderr, log.log_line.as_bytes());
    } else {
        write_windows_header(stderr, code);
    }
    0
}

pub(super) fn register_handlers() {
    // SAFETY: 注册顶层过滤器；返回 0 保留默认 WER/minidump 处置。
    unsafe {
        SetUnhandledExceptionFilter(Some(windows_exception_handler));
    }
}
