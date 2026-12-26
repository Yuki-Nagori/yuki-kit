#![cfg(all(
    feature = "process-lifecycle",
    not(miri),
    any(windows, target_os = "linux", target_os = "macos")
))]

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::{Command, ExitStatus};
use std::thread;
use std::time::{Duration, Instant};
#[cfg(unix)]
use yuki_platform::process::spawn;
use yuki_platform::process::{ManagedChild, read_bounded};

// Windows 标准库启动夹具时可能全量继承，不得与临时可继承句柄的创建重叠。
// 受测接口之间共享读锁，仍可并发调用。
#[cfg(windows)]
static SPAWNS: std::sync::RwLock<()> = std::sync::RwLock::new(());
#[cfg(windows)]
fn spawn(
    supervisor: &std::path::Path,
    program: &std::path::Path,
    args: &[OsString],
    stdout: Option<File>,
    stderr: Option<File>,
) -> io::Result<(ManagedChild, Option<File>)> {
    let _guard = SPAWNS.read().unwrap_or_else(|e| e.into_inner());
    yuki_platform::process::spawn(supervisor, program, args, stdout, stderr)
}
fn spawn_host(command: &mut Command) -> io::Result<std::process::Child> {
    #[cfg(windows)]
    let _guard = SPAWNS.write().unwrap_or_else(|e| e.into_inner());
    command.spawn()
}

const TEST_LIMIT: Duration = Duration::from_secs(5);

fn launch(mode: &str, stdout: Option<File>) -> io::Result<(ManagedChild, Option<File>)> {
    let supervisor = PathBuf::from(env!("CARGO_BIN_EXE_yuki-supervisor"));
    let program = std::env::current_exe()?;
    let args = vec![
        OsString::from("--ignored"),
        OsString::from("--exact"),
        OsString::from(format!("fixture_{mode}")),
        OsString::from("--nocapture"),
    ];
    spawn(&supervisor, &program, &args, stdout, None)
}

fn wait_exit(child: &mut ManagedChild) -> io::Result<ExitStatus> {
    let deadline = Instant::now() + TEST_LIMIT;
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        if Instant::now() >= deadline {
            child.finish()?;
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "fixture did not exit",
            ));
        }
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn normal_exit_and_finish_are_idempotent() -> io::Result<()> {
    let (mut child, _pipe) = launch("success", None)?;
    assert!(wait_exit(&mut child)?.success());
    child.finish()?;
    child.finish()?;
    #[cfg(unix)]
    {
        use rustix::process::{Pid, WaitOptions, waitpid};
        let pid = Pid::from_raw(child.id() as i32).ok_or(io::ErrorKind::InvalidData)?;
        assert!(matches!(
            waitpid(Some(pid), WaitOptions::NOHANG),
            Err(rustix::io::Errno::CHILD)
        ));
    }
    Ok(())
}

#[test]
fn failed_program_start_is_reported() -> io::Result<()> {
    let supervisor = PathBuf::from(env!("CARGO_BIN_EXE_yuki-supervisor"));
    let missing = std::env::temp_dir().join("yuki-lifecycle-no-such-executable");
    let result = spawn(&supervisor, &missing, &[], None, None);
    match result {
        Err(error) => assert_eq!(error.kind(), io::ErrorKind::NotFound),
        Ok((mut child, _)) => {
            let Err(error) = wait_exit(&mut child) else {
                panic!("启动失败应返回错误")
            };
            assert_eq!(error.kind(), io::ErrorKind::NotFound);
            child.finish()?;
        }
    }
    Ok(())
}

#[test]
fn supports_unicode_long_working_paths() -> io::Result<()> {
    let root = yuki_platform::staging::Staging::create(&std::env::temp_dir(), "lifecycle")?;
    let mut long = root.path().to_owned();
    for index in 0..12 {
        long.push(format!("目录-{index}-{}", "界".repeat(18)));
        fs::create_dir(&long)?;
    }
    let supervisor = PathBuf::from(env!("CARGO_BIN_EXE_yuki-supervisor"));
    let program = long.join(format!("测试程序{}", std::env::consts::EXE_SUFFIX));
    fs::copy(std::env::current_exe()?, &program)?;
    let args = ["--ignored", "--exact", "fixture_success", "--nocapture"]
        .into_iter()
        .map(OsString::from)
        .collect::<Vec<_>>();
    let (mut child, _pipe) = spawn(&supervisor, &program, &args, None, None)?;
    assert!(wait_exit(&mut child)?.success());
    child.finish()?;

    Ok(())
}

#[test]
fn bounded_output_reports_limit_and_cancellation() -> io::Result<()> {
    for (cancel, expected) in [
        (true, io::ErrorKind::Interrupted),
        (false, io::ErrorKind::InvalidData),
    ] {
        let (mut child, pipe) = launch("eof", None)?;
        assert!(wait_exit(&mut child)?.success());
        child.finish()?;
        let Err(err) = read_bounded(
            pipe.ok_or(io::ErrorKind::UnexpectedEof)?,
            3,
            TEST_LIMIT,
            || Ok(cancel),
        ) else {
            panic!("未执行读取限制")
        };
        assert_eq!(err.kind(), expected);
    }
    Ok(())
}

#[test]
fn ordinary_descendant_is_stopped_after_root_exit() -> io::Result<()> {
    let (mut child, output) = launch("fork", None)?;
    assert!(wait_exit(&mut child)?.success());
    child.finish()?;
    read_bounded(
        output.ok_or(io::ErrorKind::UnexpectedEof)?,
        4096,
        Duration::from_secs(2),
        || Ok(false),
    )?;
    Ok(())
}

#[test]
fn host_exit_and_kill_tree_reap_nested_work() -> io::Result<()> {
    let root = yuki_platform::staging::Staging::create(&std::env::temp_dir(), "lifecycle")?;
    let ready = root.path().join("ready");
    let mut host = spawn_host(
        Command::new(std::env::current_exe()?)
            .env("YUKI_CHILD_READY", &ready)
            .args(["--ignored", "--exact", "fixture_host_exit", "--nocapture"])
            .stdout(std::process::Stdio::piped()),
    )?;
    let pipe = host.stdout.take().ok_or(io::ErrorKind::UnexpectedEof)?;
    #[cfg(unix)]
    let pipe = File::from(std::os::fd::OwnedFd::from(pipe));
    #[cfg(windows)]
    let pipe = File::from(std::os::windows::io::OwnedHandle::from(pipe));
    let started = Instant::now();
    let status =
        yuki_platform::process::wait_child(&mut host, || Ok(started.elapsed() > TEST_LIMIT))?;
    assert!(status.is_some_and(|s| s.success()));
    assert!(ready.is_file());
    read_bounded(pipe, 4096, Duration::from_secs(2), || Ok(false))?;
    // 文件由实际写入者持锁，只有写入者退出后下一位调用者才能进入。
    let file = File::options().write(true).open(&ready)?;
    let start = Instant::now();
    while let Err(e) = file.try_lock() {
        if start.elapsed() > TEST_LIMIT {
            return Err(io::Error::other(e));
        }
        thread::sleep(Duration::from_millis(5));
    }
    let (mut sleeping, output) = launch("sleep", None)?;
    let Err(error) = read_bounded(
        output.ok_or(io::ErrorKind::UnexpectedEof)?,
        4096,
        Duration::from_millis(100),
        || Ok(false),
    ) else {
        panic!("应超时")
    };
    assert_eq!(error.kind(), io::ErrorKind::TimedOut);
    sleeping.kill_tree()?;
    sleeping.finish()
}

#[test]
fn concurrent_children_finish_and_close_output() -> io::Result<()> {
    let threads: Vec<_> = (0..6)
        .map(|_| {
            thread::spawn(|| -> io::Result<()> {
                let (mut child, pipe) = launch("eof", None)?;
                assert!(wait_exit(&mut child)?.success());
                child.finish()?;
                let bytes = read_bounded(
                    pipe.ok_or(io::ErrorKind::UnexpectedEof)?,
                    4096,
                    Duration::from_secs(2),
                    || Ok(false),
                )?;
                assert!(bytes.windows(14).any(|w| w == b"fixture output"));
                Ok(())
            })
        })
        .collect();
    for handle in threads {
        handle
            .join()
            .map_err(|_| io::Error::other("启动线程异常"))??;
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn detached_descendant_keeps_pipe_open_until_timeout() -> io::Result<()> {
    let (mut child, output) = launch("detached", None)?;
    assert!(wait_exit(&mut child)?.success());
    child.finish()?;
    let Err(error) = read_bounded(
        output.ok_or(io::ErrorKind::UnexpectedEof)?,
        4096,
        Duration::from_millis(100),
        || Ok(false),
    ) else {
        panic!("脱组写端应保持打开")
    };
    assert_eq!(error.kind(), io::ErrorKind::TimedOut);
    Ok(())
}

#[test]
#[ignore = "仅供子进程调用"]
fn fixture_success() {}

#[test]
#[ignore = "仅供子进程调用"]
fn fixture_eof() {
    assert!(io::stdout().write_all(b"fixture output").is_ok());
}

#[test]
#[ignore = "仅供子进程调用"]
fn fixture_sleep() {
    thread::sleep(Duration::from_secs(20));
}

#[test]
#[ignore = "仅供子进程调用"]
fn fixture_fork() -> io::Result<()> {
    spawn_descendant(false)
}

#[test]
#[ignore = "仅供子进程调用"]
fn fixture_host_exit() -> io::Result<()> {
    let supervisor = PathBuf::from(env!("CARGO_BIN_EXE_yuki-supervisor"));
    let args = ["--ignored", "--exact", "fixture_writer", "--nocapture"].map(OsString::from);
    #[cfg(unix)]
    let output = File::from(std::os::fd::AsFd::as_fd(&io::stdout()).try_clone_to_owned()?);
    #[cfg(windows)]
    let output =
        File::from(std::os::windows::io::AsHandle::as_handle(&io::stdout()).try_clone_to_owned()?);
    let (_child, _) = spawn(
        &supervisor,
        &std::env::current_exe()?,
        &args,
        Some(output),
        None,
    )?;
    let ready = PathBuf::from(std::env::var_os("YUKI_CHILD_READY").ok_or(io::ErrorKind::NotFound)?);
    let start = Instant::now();
    while !fs::metadata(&ready).is_ok_and(|m| m.len() == 6) {
        if start.elapsed() > Duration::from_secs(3) {
            return Err(io::ErrorKind::TimedOut.into());
        }
        thread::sleep(Duration::from_millis(5));
    }
    std::process::exit(0)
}

#[test]
#[ignore = "仅供子进程调用"]
fn fixture_writer() -> io::Result<()> {
    let path = std::env::var_os("YUKI_CHILD_READY").ok_or(io::ErrorKind::NotFound)?;
    let mut file = File::create_new(path)?;
    file.lock()?;
    file.write_all(b"locked")?;
    thread::sleep(Duration::from_secs(20));
    Ok(())
}

#[cfg(unix)]
#[test]
#[ignore = "仅供子进程调用"]
fn fixture_detached() -> io::Result<()> {
    spawn_descendant(true)
}

fn spawn_descendant(detached: bool) -> io::Result<()> {
    let mut cmd = Command::new(std::env::current_exe()?);
    cmd.args([
        "--ignored",
        "--exact",
        if detached {
            "fixture_detached_sleep"
        } else {
            "fixture_sleep"
        },
        "--nocapture",
    ]);
    #[cfg(unix)]
    if detached {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    // 此夹具须先退出，将仍持有输出的后代留给受测的进程域。
    let _descendant = cmd.spawn()?;
    Ok(())
}

#[test]
#[ignore = "仅供子进程调用"]
fn fixture_detached_sleep() {
    thread::sleep(Duration::from_millis(800));
}

#[test]
fn eof_at_the_limit_including_empty_output() -> io::Result<()> {
    for payload in [b"".as_slice(), b"abc".as_slice()] {
        let (reader, mut writer) = io::pipe()?;
        writer.write_all(payload)?;
        drop(writer);
        #[cfg(unix)]
        let pipe = File::from(std::os::fd::OwnedFd::from(reader));
        #[cfg(windows)]
        let pipe = File::from(std::os::windows::io::OwnedHandle::from(reader));
        assert_eq!(
            read_bounded(pipe, payload.len(), TEST_LIMIT, || Ok(false))?,
            payload
        );
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn permission_failure_is_distinct_from_missing_target() -> io::Result<()> {
    let root = yuki_platform::staging::Staging::create(&std::env::temp_dir(), "permissions")?;
    let path = root.path().join("no-exec");
    fs::write(&path, b"no executable permission")?;
    let (mut child, _pipe) = spawn(
        std::path::Path::new(env!("CARGO_BIN_EXE_yuki-supervisor")),
        &path,
        &[],
        None,
        None,
    )?;
    let Err(error) = wait_exit(&mut child) else {
        panic!("不应允许执行普通文件")
    };
    assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
    child.finish()
}

#[cfg(windows)]
#[test]
fn nested_job_cleans_up_after_inner_host_exits() -> io::Result<()> {
    let root = yuki_platform::staging::Staging::create(&std::env::temp_dir(), "nested")?;
    let ready = root.path().join("ready");
    let mut host = Command::new(std::env::current_exe()?);
    host.env("YUKI_CHILD_READY", &ready).args([
        "--ignored",
        "--exact",
        "fixture_outer_job",
        "--nocapture",
    ]);
    let mut child = spawn_host(&mut host)?;
    let started = Instant::now();
    let status =
        yuki_platform::process::wait_child(&mut child, || Ok(started.elapsed() > TEST_LIMIT * 2))?;
    assert!(status.is_some_and(|s| s.success()) && ready.is_file());
    Ok(())
}

#[cfg(windows)]
#[test]
#[ignore = "仅供嵌套 Job 测试调用"]
fn fixture_outer_job() -> io::Result<()> {
    let (mut inner, pipe) = launch("host_exit", None)?;
    assert!(wait_exit(&mut inner)?.success());
    // 外层 Job 仍打开时，内层宿主消失应独立触发清理。
    read_bounded(
        pipe.ok_or(io::ErrorKind::UnexpectedEof)?,
        4096,
        Duration::from_secs(2),
        || Ok(false),
    )?;
    inner.finish()
}

#[cfg(unix)]
#[test]
fn invalid_control_channel_never_launches_target() -> io::Result<()> {
    use std::os::{
        fd::OwnedFd,
        unix::{net::UnixDatagram, process::CommandExt},
    };
    use std::process::Stdio;
    let root = yuki_platform::staging::Staging::create(&std::env::temp_dir(), "control")?;
    let marker = root.path().join("started");
    let (socket, _peer) = UnixDatagram::pair()?;
    for input in [Stdio::null(), Stdio::from(OwnedFd::from(socket))] {
        let mut supervisor = Command::new(env!("CARGO_BIN_EXE_yuki-supervisor"))
            .process_group(0)
            .stdin(input)
            .stderr(Stdio::null())
            .arg(std::env::current_exe()?)
            .args(["--ignored", "--exact", "fixture_writer"])
            .env("YUKI_CHILD_READY", &marker)
            .spawn()?;
        let started = Instant::now();
        let status = yuki_platform::process::wait_child(&mut supervisor, || {
            Ok(started.elapsed() > TEST_LIMIT)
        })?;
        assert!(status.is_some_and(|s| !s.success()));
        assert!(!marker.exists());
    }
    Ok(())
}

#[test]
fn immediate_stop_remains_idempotent_after_pipe_eof() -> io::Result<()> {
    let (mut child, pipe) = launch("sleep", None)?;
    child.kill_tree()?;
    read_bounded(
        pipe.ok_or(io::ErrorKind::UnexpectedEof)?,
        4096,
        TEST_LIMIT,
        || Ok(false),
    )?;
    child.kill_tree()?;
    child.finish()?;
    child.finish()
}

#[cfg(unix)]
#[test]
fn missing_startup_ack_still_reaps_and_reports_timeout() -> io::Result<()> {
    // 用不发送控制帧的独立组首领模拟失去响应的监督程序。
    let root = yuki_platform::staging::Staging::create(&std::env::temp_dir(), "no-ack")?;
    let script = root.path().join("silent");
    fs::write(&script, b"exec /bin/sleep 20\n")?;
    let (mut child, pipe) = spawn(std::path::Path::new("/bin/sh"), &script, &[], None, None)?;
    let Err(error) = child.finish() else {
        panic!("未收到创建确认时不应报告成功")
    };
    assert_eq!(error.kind(), io::ErrorKind::TimedOut);
    read_bounded(
        pipe.ok_or(io::ErrorKind::UnexpectedEof)?,
        4096,
        TEST_LIMIT,
        || Ok(false),
    )?;
    child.finish()
}
