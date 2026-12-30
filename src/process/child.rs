use super::{Mode, Request, Runtime};
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::process::CommandExt;
use std::process::{Child, Output, Stdio};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

pub(super) fn run(request: &mut Request, runtime: &Runtime) -> io::Result<Output> {
    check(runtime)?;
    let piped = matches!(request.mode, Mode::Exec | Mode::Capture);
    let command = &mut request.command;
    if piped {
        let stdin = if request.input.is_empty() {
            Stdio::null()
        } else {
            Stdio::piped()
        };
        command
            .stdin(stdin)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
    }
    let group = piped || runtime.deadline.is_some();
    if group {
        command.process_group(0);
    }
    let mut child = command.spawn()?;
    let result = collect(&mut child, request.input.as_bytes(), runtime);
    if result.is_err() {
        if group {
            unsafe {
                libc::killpg(child.id() as libc::pid_t, libc::SIGKILL);
            }
        }
        let _ = child.kill();
        child.wait()?;
    }
    result
}

fn check(runtime: &Runtime) -> io::Result<Duration> {
    if runtime.cancelled.load(Ordering::Acquire) {
        return Err(io::ErrorKind::Interrupted.into());
    }
    let interval = Duration::from_millis(5);
    let Some(deadline) = runtime.deadline else {
        return Ok(interval);
    };
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return Err(io::ErrorKind::TimedOut.into());
    }
    Ok(remaining.min(interval))
}

fn collect(child: &mut Child, mut input: &[u8], runtime: &Runtime) -> io::Result<Output> {
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    loop {
        if child.stdout.is_none()
            && child.stderr.is_none()
            && let Some(status) = child.try_wait()?
        {
            return Ok(Output {
                status,
                stdout,
                stderr,
            });
        }
        let wait = check(runtime)?;
        let mut pipes = [
            pipe(&child.stdin, libc::POLLOUT),
            pipe(&child.stdout, libc::POLLIN),
            pipe(&child.stderr, libc::POLLIN),
        ];
        let ready = unsafe {
            libc::poll(
                pipes.as_mut_ptr(),
                pipes.len() as libc::nfds_t,
                wait.as_millis() as libc::c_int,
            )
        };
        if ready < 0 {
            let cause = io::Error::last_os_error();
            if cause.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(cause);
        }
        if pipes[0].revents != 0 {
            feed(child, &mut input)?;
        }
        if pipes[1].revents != 0 {
            drain(&mut child.stdout, &mut stdout)?;
        }
        if pipes[2].revents != 0 {
            drain(&mut child.stderr, &mut stderr)?;
        }
    }
}

fn pipe(stream: &Option<impl AsRawFd>, events: libc::c_short) -> libc::pollfd {
    libc::pollfd {
        fd: stream.as_ref().map_or(-1, AsRawFd::as_raw_fd),
        events,
        revents: 0,
    }
}

fn drain(stream: &mut Option<impl Read>, bytes: &mut Vec<u8>) -> io::Result<()> {
    let Some(reader) = stream else { return Ok(()) };
    let mut buffer = [0; 16384];
    match reader.read(&mut buffer) {
        Ok(0) => *stream = None,
        Ok(n) => bytes.extend_from_slice(&buffer[..n]),
        Err(e) if e.kind() == io::ErrorKind::Interrupted => (),
        Err(e) => return Err(e),
    }
    Ok(())
}

fn feed(child: &mut Child, input: &mut &[u8]) -> io::Result<()> {
    let Some(writer) = &mut child.stdin else {
        return Ok(());
    };
    let size = input.len().min(libc::PIPE_BUF);
    match writer.write(&input[..size]) {
        Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
        Ok(n) => *input = &input[n..],
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => *input = &[],
        Err(e) if e.kind() == io::ErrorKind::Interrupted => (),
        Err(e) => return Err(e),
    }
    if input.is_empty() {
        child.stdin.take();
    }
    Ok(())
}
