//! 直接子进程的停止与回收。

use super::{Child, Duration, ExitStatus, io, terminate_and_reap, thread};

/// 等待直接子进程。每轮先查询退出状态，再调用停止条件，同轮取消优先于正常退出。
///
/// 返回 `Some` 表示自然退出，`None` 表示已取消且已回收。调用方应先处理标准流，
/// 避免子进程等输入或阻塞在管道写入。回调须及时返回。此接口不管理后代。
///
/// # Errors
/// 查询或停止条件失败时也尝试终止并回收，终止后的轮询最多两秒。
/// 清理失败时返回清理错误并附原始原因，调用方仍持有子进程，不能假定资源已释放。
pub fn wait_child(
    child: &mut Child,
    mut stop: impl FnMut() -> io::Result<bool>,
) -> io::Result<Option<ExitStatus>> {
    loop {
        let state = child.try_wait();
        let cancelled = stop();
        match decide(state, cancelled, || {
            terminate_and_reap(child, Duration::from_secs(2))
        })? {
            Poll::Pending => thread::sleep(Duration::from_millis(5)),
            Poll::Done(status) => return Ok(status),
        }
    }
}

#[derive(Debug)]
enum Poll {
    Pending,
    Done(Option<ExitStatus>),
}

fn decide(
    state: io::Result<Option<ExitStatus>>,
    stop: io::Result<bool>,
    cleanup: impl FnOnce() -> io::Result<()>,
) -> io::Result<Poll> {
    match (state, stop) {
        (Ok(Some(status)), cancel) => Ok(Poll::Done((!cancel?).then_some(status))),
        (Ok(None), Ok(false)) => Ok(Poll::Pending),
        (state, stop) => {
            let reason = state.err().or_else(|| stop.err());
            if let Err(error) = cleanup() {
                let cause = reason.map_or_else(|| "cancelled".to_owned(), |e| e.to_string());
                return Err(io::Error::new(
                    error.kind(),
                    format!("{cause}; child cleanup failed: {error}"),
                ));
            }
            match reason {
                Some(error) => Err(error),
                None => Ok(Poll::Done(None)),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleanup_failure_preserves_poll_context() {
        for (state, cancel) in [
            (Err(io::Error::other("poll")), Ok(false)),
            (Ok(None), Err(io::Error::other("stop"))),
        ] {
            let result = decide(
                state,
                cancel,
                || Err(io::ErrorKind::PermissionDenied.into()),
            );
            let Err(error) = result else {
                panic!("未报告清理失败")
            };
            assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
            assert!(error.to_string().contains("poll") || error.to_string().contains("stop"));
        }
    }

    #[cfg(all(not(miri), any(unix, windows)))]
    #[test]
    fn cancellation_wins_over_exit_and_errors_reap() -> io::Result<()> {
        use super::super::tests::fixture;
        let mut child = fixture("failure")?.spawn()?;
        let status = child.wait()?;
        assert_eq!(wait_child(&mut child, || Ok(false))?, Some(status));
        assert_eq!(wait_child(&mut child, || Ok(true))?, None);
        for fail in [false, true] {
            let mut child = fixture("sleep")?.spawn()?;
            let result = wait_child(&mut child, || {
                if fail {
                    Err(io::ErrorKind::PermissionDenied.into())
                } else {
                    Ok(true)
                }
            });
            if fail {
                assert_eq!(
                    result.err().map(|e| e.kind()),
                    Some(io::ErrorKind::PermissionDenied)
                );
            } else {
                assert_eq!(result?, None);
            }
            #[cfg(unix)]
            super::super::tests::assert_reaped(child.id())?;
            assert!(child.try_wait()?.is_some());
        }
        Ok(())
    }
}
