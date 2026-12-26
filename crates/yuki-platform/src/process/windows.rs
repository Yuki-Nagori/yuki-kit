//! Windows Job Object 管理的子进程。

use std::ffi::OsString;
use std::fs::File;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::process::ExitStatus;
use std::ptr::{null, null_mut};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation};
use windows_sys::Win32::System::JobObjects::{
    CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_BASIC_ACCOUNTING_INFORMATION,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectBasicAccountingInformation,
    JobObjectExtendedLimitInformation, QueryInformationJobObject, SetInformationJobObject,
    TerminateJobObject,
};
use windows_sys::Win32::System::Pipes::CreatePipe;
use windows_sys::Win32::System::Threading::{
    CreateProcessW, DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT,
    GetExitCodeProcess, InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST,
    PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROC_THREAD_ATTRIBUTE_JOB_LIST, PROCESS_INFORMATION,
    STARTUPINFOEXW, UpdateProcThreadAttribute, WaitForSingleObject,
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const WAIT_OBJECT_0: u32 = 0;
const WAIT_TIMEOUT: u32 = 258;
const CLEANUP_LIMIT: Duration = Duration::from_secs(2);
static INHERITANCE_LOCK: Mutex<()> = Mutex::new(());

/// 由 Windows Job Object 管理的子进程。丢弃时尽力终止整个 Job。
pub struct ManagedChild {
    process: OwnedHandle,
    job: OwnedHandle,
    id: u32,
    status: Option<ExitStatus>,
}

impl ManagedChild {
    /// 返回根进程 ID。
    pub fn id(&self) -> u32 {
        self.id
    }

    /// 查询根进程状态，并缓存首次取得的退出状态。
    pub fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        if self.status.is_some() {
            return Ok(self.status);
        }
        let mut code = 0u32;
        // SAFETY: process 是 CreateProcessW 返回的有效进程句柄。
        match unsafe { WaitForSingleObject(self.process.as_raw_handle(), 0) } {
            WAIT_TIMEOUT => return Ok(None),
            WAIT_OBJECT_0 => (),
            _ => return Err(io::Error::last_os_error()),
        }
        // SAFETY: 进程句柄有效且 code 指向可写的退出码输出。
        if unsafe { GetExitCodeProcess(self.process.as_raw_handle(), &mut code) } == 0 {
            return Err(io::Error::last_os_error());
        }
        use std::os::windows::process::ExitStatusExt;
        let status = ExitStatus::from_raw(code);
        self.status = Some(status);
        Ok(Some(status))
    }

    /// 强制结束 Job 中所有进程并在有界时间内等待根进程。
    pub fn kill_tree(&mut self) -> io::Result<()> {
        self.terminate_job_if_active()?;
        self.wait_job_empty(CLEANUP_LIMIT)
    }

    /// 幂等强制清理 Job 并有界等待根进程结束。
    pub fn finish(&mut self) -> io::Result<()> {
        self.kill_tree()
    }

    fn terminate_job_if_active(&mut self) -> io::Result<()> {
        if self.job_active_processes()? == 0 {
            return Ok(());
        }
        // SAFETY: job 是本实例独占持有的有效 Job Object 句柄。
        if unsafe { TerminateJobObject(self.job.as_raw_handle(), 1) } == 0 {
            let error = io::Error::last_os_error();
            if self.job_active_processes()? != 0 {
                return Err(error);
            }
        }
        Ok(())
    }

    fn job_active_processes(&self) -> io::Result<u32> {
        // SAFETY: Win32 的该结构仅含数值、指针及其聚合，允许全零初始化。
        let mut info: JOBOBJECT_BASIC_ACCOUNTING_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: info 是正确类型、可写且存活的 Job 查询缓冲区。
        if unsafe {
            QueryInformationJobObject(
                self.job.as_raw_handle(),
                JobObjectBasicAccountingInformation,
                (&mut info as *mut JOBOBJECT_BASIC_ACCOUNTING_INFORMATION).cast(),
                std::mem::size_of_val(&info) as u32,
                null_mut(),
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(info.ActiveProcesses)
    }

    fn wait_job_empty(&mut self, limit: Duration) -> io::Result<()> {
        let started = Instant::now();
        loop {
            if self.job_active_processes()? == 0 {
                let _ = self.try_wait()?;
                return Ok(());
            }
            if started.elapsed() >= limit {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "Job Object still contains active processes",
                ));
            }
            thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for ManagedChild {
    fn drop(&mut self) {
        let _ = self.finish();
    }
}

/// 在 Job Object 中启动绝对路径程序。Windows 忽略 supervisor，继承环境和当前目录，stdin 为空。
/// stdout 未指定时建立捕获管道并返回可读端，stderr 未指定时丢弃。
/// 继承列表仅包含三个标准流。并发创建其他进程时也须限制继承范围，
/// 外部全量继承可能复制临时可继承的句柄。禁止将批处理脚本作为程序传入。
///
/// # Errors
/// 路径不是绝对路径、句柄或属性设置失败、或 Windows 无法创建进程时返回 I/O 错误。
pub fn spawn(
    _supervisor: &Path,
    program: &Path,
    args: &[OsString],
    stdout: Option<File>,
    stderr: Option<File>,
) -> io::Result<(ManagedChild, Option<File>)> {
    if !program.is_absolute() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "program path must be absolute",
        ));
    }
    if program.as_os_str().encode_wide().any(|unit| unit == 0)
        || args
            .iter()
            .any(|arg| arg.encode_wide().any(|unit| unit == 0))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "program and arguments cannot contain NUL",
        ));
    }
    let program = program.canonicalize()?;
    let job = create_job()?;
    let (out, stdout_capture) = match stdout {
        Some(file) => (file, None),
        None => {
            let (read, write) = make_pipe()?;
            (write, Some(read))
        }
    };
    let err = match stderr {
        Some(file) => file,
        None => File::options().write(true).open("NUL")?,
    };
    let input = File::open("NUL")?;
    // 持锁区内接管所有标准流，成功、失败或提前返回时均先关闭句柄再解锁。
    let info = {
        let _guard = INHERITANCE_LOCK
            .lock()
            .map_err(|_| io::Error::other("handle inheritance lock poisoned"))?;
        let files = [input, out, err];
        let inherited = files.each_ref().map(AsRawHandle::as_raw_handle);
        for handle in inherited {
            // SAFETY: files 独占持有三个标准流，直到创建完成。
            if unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) }
                == 0
            {
                return Err(io::Error::last_os_error());
            }
        }
        create_process(&program, args, job.as_raw_handle(), &inherited)?
    };
    // SAFETY: 创建成功后进程和主线程句柄分别移交唯一所有者，主线程句柄立即关闭。
    let process = unsafe {
        drop(OwnedHandle::from_raw_handle(info.hThread));
        OwnedHandle::from_raw_handle(info.hProcess)
    };
    Ok((
        ManagedChild {
            process,
            job,
            id: info.dwProcessId,
            status: None,
        },
        stdout_capture,
    ))
}

fn create_job() -> io::Result<OwnedHandle> {
    // SAFETY: null security attributes/name 请求创建私有 Job Object。
    let handle = unsafe { CreateJobObjectW(null(), null()) };
    if handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: 新建的非空 Job 句柄只交给一个所有者。
    let job = unsafe { OwnedHandle::from_raw_handle(handle) };
    // SAFETY: Win32 的该结构仅含数值、指针及其聚合，允许全零初始化。
    let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    // SAFETY: 结构大小和类型对应 JobObjectExtendedLimitInformation，缓冲区可写且存活。
    if unsafe {
        SetInformationJobObject(
            job.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            (&mut limits as *mut JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            std::mem::size_of_val(&limits) as u32,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(job)
}

fn make_pipe() -> io::Result<(File, File)> {
    let mut read = null_mut();
    let mut write = null_mut();
    // SAFETY: 输出位置有效；安全属性为 null 创建不可继承句柄，随后仅写端临时设为可继承。
    if unsafe { CreatePipe(&mut read, &mut write, null(), 0) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: CreatePipe 成功后两个句柄各自移交给一个 File。
    Ok(unsafe { (File::from_raw_handle(read), File::from_raw_handle(write)) })
}

fn create_process(
    program: &Path,
    args: &[OsString],
    job: HANDLE,
    inherited: &[HANDLE; 3],
) -> io::Result<PROCESS_INFORMATION> {
    let [stdin, stdout, stderr] = *inherited;
    let mut job_list = job;
    let mut attributes_size = 0usize;
    // SAFETY: 第一次调用按 Win32 契约仅查询属性列表缓冲区大小。
    unsafe {
        InitializeProcThreadAttributeList(null_mut(), 2, 0, &mut attributes_size);
    }
    let words = attributes_size.div_ceil(std::mem::size_of::<usize>());
    let mut storage = vec![0usize; words];
    let attributes =
        storage.as_mut_ptr().cast::<std::ffi::c_void>() as LPPROC_THREAD_ATTRIBUTE_LIST;
    // SAFETY: storage 按系统返回的大小对齐分配并在属性列表使用期间保持存活。
    if unsafe { InitializeProcThreadAttributeList(attributes, 2, 0, &mut attributes_size) } == 0 {
        return Err(io::Error::last_os_error());
    }
    struct Attributes(LPPROC_THREAD_ATTRIBUTE_LIST);
    impl Drop for Attributes {
        fn drop(&mut self) {
            // SAFETY: 属性列表已初始化，底层存储及句柄数组仍有效。
            unsafe {
                DeleteProcThreadAttributeList(self.0);
            }
        }
    }
    let _attributes = Attributes(attributes);

    // SAFETY: 属性值指向有效 Job 句柄和句柄列表，均在 CreateProcessW 调用期间存活。
    if unsafe {
        UpdateProcThreadAttribute(
            attributes,
            0,
            PROC_THREAD_ATTRIBUTE_JOB_LIST as usize,
            (&mut job_list as *mut HANDLE).cast(),
            std::mem::size_of::<HANDLE>(),
            null_mut(),
            null_mut(),
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: inherited 是有效句柄数组，且调用方已确保每个句柄可继承。
    if unsafe {
        UpdateProcThreadAttribute(
            attributes,
            0,
            PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
            inherited.as_ptr().cast_mut().cast(),
            std::mem::size_of_val(inherited),
            null_mut(),
            null_mut(),
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: Win32 的该结构仅含数值、指针及其聚合，允许全零初始化。
    let mut startup: STARTUPINFOEXW = unsafe { std::mem::zeroed() };
    startup.StartupInfo.cb = std::mem::size_of::<STARTUPINFOEXW>() as u32;
    startup.StartupInfo.dwFlags = 0x0000_0100;
    startup.StartupInfo.hStdInput = stdin;
    startup.StartupInfo.hStdOutput = stdout;
    startup.StartupInfo.hStdError = stderr;
    startup.lpAttributeList = attributes;
    let mut command_wide = quote(program.as_os_str());
    for arg in args {
        command_wide.push(0x20);
        command_wide.extend(quote(arg));
    }
    command_wide.push(0);
    let app = wide_path(program);
    // SAFETY: Win32 的该结构仅含数值、指针及其聚合，允许全零初始化。
    let mut info: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: 所有 UTF-16 缓冲区和 STARTUPINFOEXW 在调用期间可写且存活；Job 与句柄列表由属性指定。
    if unsafe {
        CreateProcessW(
            app.as_ptr(),
            command_wide.as_mut_ptr(),
            null(),
            null(),
            1,
            EXTENDED_STARTUPINFO_PRESENT | CREATE_NO_WINDOW,
            null(),
            null(),
            &startup.StartupInfo,
            &mut info,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(info)
}

fn quote(value: &std::ffi::OsStr) -> Vec<u16> {
    let mut out = vec![0x22];
    let mut slashes = 0usize;
    for unit in value.encode_wide() {
        if unit == 0x5c {
            slashes += 1;
            continue;
        }
        if unit == 0x22 {
            out.extend(std::iter::repeat_n(0x5c, slashes * 2 + 1));
            out.push(0x22);
        } else {
            out.extend(std::iter::repeat_n(0x5c, slashes));
            out.push(unit);
        }
        slashes = 0;
    }
    out.extend(std::iter::repeat_n(0x5c, slashes * 2));
    out.push(0x22);
    out
}

fn wide_path(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain(Some(0)).collect()
}
#[cfg(test)]
mod tests {
    use super::quote;
    use std::ffi::OsStr;

    #[test]
    fn command_line_quotes_backslashes_and_embedded_quotes() {
        assert_eq!(
            String::from_utf16(&quote(OsStr::new("plain")))
                .ok()
                .as_deref(),
            Some("\"plain\"")
        );
        assert_eq!(
            String::from_utf16(&quote(OsStr::new("a b\\")))
                .ok()
                .as_deref(),
            Some("\"a b\\\\\"")
        );
        assert_eq!(
            String::from_utf16(&quote(OsStr::new("a\"b")))
                .ok()
                .as_deref(),
            Some("\"a\\\"b\"")
        );
    }
}
