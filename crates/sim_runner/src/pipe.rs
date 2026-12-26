//! Cancellable reads from owned child output pipes.
use std::io::{self, Read};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const PIPE_POLL: Duration = Duration::from_millis(5);
/// Limit inherited handles after a direct child exits when no deadline was supplied.
const POST_EXIT_GRACE: Duration = Duration::from_millis(500);

#[cfg(unix)]
pub(crate) trait PipeAccess: Read + std::os::fd::AsRawFd {}
#[cfg(unix)]
impl<T: Read + std::os::fd::AsRawFd> PipeAccess for T {}
#[cfg(windows)]
pub(crate) trait PipeAccess: Read + std::os::windows::io::AsRawHandle {}
#[cfg(windows)]
impl<T: Read + std::os::windows::io::AsRawHandle> PipeAccess for T {}

pub(crate) struct CancellablePipe<R> {
    reader: R,
    cancel: Arc<AtomicBool>,
}
impl<R: PipeAccess> CancellablePipe<R> {
    pub(crate) fn new(reader: R, cancel: Arc<AtomicBool>) -> io::Result<Self> {
        #[cfg(unix)]
        {
            let fd = reader.as_raw_fd();
            // SAFETY: reader owns this live pipe descriptor for the wrapper lifetime.
            let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
            if flags < 0 || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0
            {
                return Err(io::Error::last_os_error());
            }
        }
        Ok(Self { reader, cancel })
    }
}
impl<R: PipeAccess> Read for CancellablePipe<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        loop {
            if self.cancel.load(Ordering::Acquire) {
                // Treat cancellation as EOF: buffered partial text can still be retained.
                return Ok(0);
            }
            #[cfg(windows)]
            {
                use windows_sys::Win32::Foundation::{ERROR_BROKEN_PIPE, ERROR_NO_DATA};
                use windows_sys::Win32::System::Pipes::PeekNamedPipe;
                let mut available = 0;
                // SAFETY: this wrapper exclusively owns the pipe's reading handle.
                // Peek never consumes bytes; no other reader can drain them before read.
                let ok = unsafe {
                    PeekNamedPipe(
                        self.reader.as_raw_handle(),
                        std::ptr::null_mut(),
                        0,
                        std::ptr::null_mut(),
                        &mut available,
                        std::ptr::null_mut(),
                    )
                };
                if ok == 0 {
                    let error = io::Error::last_os_error();
                    if matches!(error.raw_os_error(), Some(code) if code == ERROR_BROKEN_PIPE as i32 || code == ERROR_NO_DATA as i32)
                    {
                        return Ok(0);
                    }
                    return Err(error);
                }
                if available == 0 {
                    std::thread::sleep(PIPE_POLL);
                    continue;
                }
                let count = buf.len().min(available as usize);
                return self.reader.read(&mut buf[..count]);
            }
            #[cfg(unix)]
            match self.reader.read(buf) {
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => std::thread::sleep(PIPE_POLL),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => (),
                result => return result,
            }
        }
    }
}

type ChildPipes = (
    Option<CancellablePipe<std::process::ChildStdout>>,
    Option<CancellablePipe<std::process::ChildStderr>>,
);

pub(crate) fn child_pipes(
    child: &mut std::process::Child,
    cancel: &Arc<AtomicBool>,
) -> io::Result<ChildPipes> {
    let stdout = child
        .stdout
        .take()
        .map(|pipe| CancellablePipe::new(pipe, cancel.clone()))
        .transpose()?;
    let stderr = child
        .stderr
        .take()
        .map(|pipe| CancellablePipe::new(pipe, cancel.clone()))
        .transpose()?;
    Ok((stdout, stderr))
}

/// Outcome of waiting for both output readers after the direct child has exited.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DrainEnd {
    Complete,
    TimedOut,
    Stopped,
    Incomplete,
}

/// The direct process is already reaped. Never signal its stale PID here.
/// Cancel the readers themselves when the total deadline (or post-exit grace)
/// expires, so callers can safely join without waiting for inherited handles.
pub(crate) fn wait_for_drains(
    both_finished: impl Fn() -> bool,
    started: Instant,
    timeout: Option<Duration>,
    stopped: Option<&AtomicBool>,
    cancel: &AtomicBool,
) -> DrainEnd {
    let exited = Instant::now();
    let end = loop {
        if stopped.is_some_and(|stop| stop.load(Ordering::Acquire)) {
            break DrainEnd::Stopped;
        }
        if timeout.is_some_and(|limit| started.elapsed() >= limit) {
            break DrainEnd::TimedOut;
        }
        if both_finished() {
            break DrainEnd::Complete;
        }
        if timeout.is_none() && exited.elapsed() >= POST_EXIT_GRACE {
            break DrainEnd::Incomplete;
        }
        std::thread::sleep(PIPE_POLL);
    };
    if end != DrainEnd::Complete {
        cancel.store(true, Ordering::Release);
    }
    end
}
