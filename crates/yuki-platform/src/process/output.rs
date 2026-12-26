//! 捕获管道的单读者轮询，不创建可能因写端泄漏而无法退出的线程。

use std::fs::File;
use std::io::{self, Read};
use std::time::{Duration, Instant};

/// 独占读取 [super::spawn] 返回的输出管道，直到 EOF。只接受该管道，禁止并发读取或复制读端。
///
/// 每次读取前检查停止条件及总时限。调用方须及时返回停止条件，
/// 并在需要时并行等待根进程及调用 `finish`，使组内残留写端关闭。
/// 无论结果如何都会关闭读端。调用方仍负责回收进程。
///
/// # Errors
/// 超限返回 `InvalidData`，取消返回 `Interrupted`，超时返回 `TimedOut`。
/// 其他管道或回调错误原样返回。失败不返回部分数据。
pub fn read_bounded(
    mut pipe: File,
    limit: usize,
    timeout: Duration,
    mut cancel: impl FnMut() -> io::Result<bool>,
) -> io::Result<Vec<u8>> {
    let start = Instant::now();
    #[cfg(unix)]
    {
        use rustix::fs::{OFlags, fcntl_getfl, fcntl_setfl};
        fcntl_setfl(&pipe, fcntl_getfl(&pipe)? | OFlags::NONBLOCK)?;
    }
    let mut bytes = Vec::new();
    let mut buffer = [0; 8192];
    loop {
        if cancel()? {
            return Err(io::ErrorKind::Interrupted.into());
        }
        if start.elapsed() >= timeout {
            return Err(io::ErrorKind::TimedOut.into());
        }
        let capacity = buffer.len().min((limit - bytes.len()).saturating_add(1));
        match read_chunk(&mut pipe, &mut buffer[..capacity]) {
            Ok(0) => return Ok(bytes),
            Ok(n) if n > limit - bytes.len() => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "output limit exceeded",
                ));
            }
            Ok(n) => bytes.extend_from_slice(&buffer[..n]),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => std::thread::sleep(
                Duration::from_millis(5).min(timeout.saturating_sub(start.elapsed())),
            ),
            Err(e) => return Err(e),
        }
    }
}

#[cfg(unix)]
fn read_chunk(pipe: &mut File, buf: &mut [u8]) -> io::Result<usize> {
    pipe.read(buf)
}

#[cfg(windows)]
#[allow(unsafe_code)]
fn read_chunk(pipe: &mut File, buf: &mut [u8]) -> io::Result<usize> {
    use std::{os::windows::io::AsRawHandle, ptr::null_mut};
    use windows_sys::Win32::System::Pipes::PeekNamedPipe;
    let mut available = 0;
    // SAFETY: 管道句柄由独占的 File 保持有效，只请求写入可读字节数，其余输出均为空。
    if unsafe {
        PeekNamedPipe(
            pipe.as_raw_handle(),
            null_mut(),
            0,
            null_mut(),
            &mut available,
            null_mut(),
        )
    } == 0
    {
        let error = io::Error::last_os_error();
        return if error.kind() == io::ErrorKind::BrokenPipe {
            Ok(0)
        } else {
            Err(error)
        };
    }
    if available == 0 {
        return Err(io::ErrorKind::WouldBlock.into());
    }
    let n = buf.len().min(available as usize);
    pipe.read(&mut buf[..n])
}
