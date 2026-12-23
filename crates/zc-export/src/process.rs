//! Child-process plumbing shared by every FFmpeg call: interruptible pipes, bounded output
//! capture, and termination that never leaves a zombie, a stuck thread or an open descriptor.

use std::ffi::OsStr;
use std::io::{ErrorKind, Read, Write};
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use zc_render::video::tool_command;

use crate::ExportError;
use crate::ffmpeg::{BoundedStderrBuffer, MAX_STDERR_BYTES};

/// Configures `cmd` so its spawned child leads its own process group on Unix, allowing
/// safe, complete process-tree termination on cancel or timeout.
pub(crate) fn configure_process_group(cmd: &mut Command) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    #[cfg(not(unix))]
    {
        let _ = cmd;
    }
}

/// Terminates every process in the Unix process group (or Windows process tree) rooted at `pid`.
///
/// SAFETY INVARIANT: This MUST ONLY be called while the parent still holds an open, unreaped
/// `Child` handle to `pid` (never after reaping), preventing PID/PGID-reuse kills on any OS.
fn kill_process_tree_by_pid(pid: u32) {
    #[cfg(unix)]
    {
        let _ = Command::new("kill")
            .args(["-KILL", "--", &format!("-{pid}")])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(windows)]
    {
        let _ = tool_command("taskkill")
            .args(["/F", "/T", "/PID", &pid.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = pid;
    }
}

/// Terminates the entire process tree rooted at `child` (wrapper + descendants) and reaps `child`.
pub(crate) fn kill_process_tree_and_reap(child: &mut Child) {
    kill_process_tree_by_pid(child.id());
    let _ = child.kill();
    let _ = child.wait();
}

/// Safe, handle-reuse-free I/O cancellation token for a worker thread's OS pipe/socket.
///
/// On Windows, Rust's `ChildStdin`/`ChildStdout`/`ChildStderr` use overlapped `WriteFileEx` /
/// `ReadFileEx`, which require `CancelIoEx(pipe_handle, NULL)` on the pipe handle rather than
/// `CancelSynchronousIo`. `live` is locked around both `CancelIoEx` and `GuardedPipe`'s drop
/// transition before closing the OS handle, making handle-reuse races impossible.
#[derive(Clone)]
struct PipeCancelToken {
    #[cfg(windows)]
    raw_handle: usize,
    #[cfg(windows)]
    live: Arc<std::sync::Mutex<bool>>,
}

impl PipeCancelToken {
    #[cfg(not(windows))]
    fn noop() -> Self {
        Self {}
    }

    #[cfg(windows)]
    #[allow(unsafe_code)]
    fn cancel_io(&self) {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn CancelIoEx(
                h_file: *mut core::ffi::c_void,
                lp_overlapped: *mut core::ffi::c_void,
            ) -> i32;
        }
        let guard = self
            .live
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        if *guard {
            // SAFETY: While `*guard == true`, `GuardedPipe`'s `_live_guard` has not dropped yet,
            // so the underlying OS pipe handle is guaranteed open and cannot be closed or recycled
            // until `guard` is released. Passing `null_mut()` cancels all pending overlapped and
            // synchronous I/O on `h_file`.
            let _ = unsafe {
                CancelIoEx(
                    self.raw_handle as *mut core::ffi::c_void,
                    core::ptr::null_mut(),
                )
            };
        }
    }

    #[cfg(not(windows))]
    fn cancel_io(&self) {}
}

#[cfg(windows)]
struct PipeLiveGuard {
    live: Arc<std::sync::Mutex<bool>>,
}

#[cfg(windows)]
impl Drop for PipeLiveGuard {
    fn drop(&mut self) {
        let mut guard = self
            .live
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        *guard = false;
    }
}

/// Pipe wrapper that guarantees `_live_guard` clears the shared liveness flag BEFORE `inner`
/// drops and closes the underlying Windows OS handle (Rust drops struct fields in declaration order).
#[cfg(windows)]
struct GuardedPipe<P> {
    _live_guard: PipeLiveGuard,
    inner: P,
}

#[cfg(windows)]
impl<P: std::os::windows::io::AsRawHandle> GuardedPipe<P> {
    fn new(inner: P) -> (Self, PipeCancelToken) {
        let raw_handle = inner.as_raw_handle() as usize;
        let live = Arc::new(std::sync::Mutex::new(true));
        let token = PipeCancelToken {
            raw_handle,
            live: Arc::clone(&live),
        };
        (
            Self {
                _live_guard: PipeLiveGuard { live },
                inner,
            },
            token,
        )
    }
}

#[cfg(windows)]
impl<P: Read> Read for GuardedPipe<P> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.inner.read(buf)
    }
}

#[cfg(windows)]
impl<P: Write> Write for GuardedPipe<P> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.inner.write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

/// A thread that reports one result and can always be interrupted, even while blocked on a pipe.
pub(crate) struct Worker<T> {
    abort: Arc<AtomicBool>,
    pipe: PipeCancelToken,
    done: mpsc::Receiver<T>,
    handle: Option<JoinHandle<()>>,
}

impl<T: Send + 'static> Worker<T> {
    fn spawn(pipe: PipeCancelToken, run: impl FnOnce(&AtomicBool) -> T + Send + 'static) -> Self {
        let abort = Arc::new(AtomicBool::new(false));
        let thread_abort = Arc::clone(&abort);
        let (tx, done) = mpsc::channel();
        let handle = std::thread::spawn(move || {
            let _ = tx.send(run(&thread_abort));
        });
        Self {
            abort,
            pipe,
            done,
            handle: Some(handle),
        }
    }
}

impl<T> Worker<T> {
    /// Waits up to `timeout` for the result. `Err(true)` means the worker is gone without one.
    pub(crate) fn poll(&self, timeout: Duration) -> Result<T, bool> {
        self.done
            .recv_timeout(timeout)
            .map_err(|err| err == mpsc::RecvTimeoutError::Disconnected)
    }

    /// Waits up to `grace` for the result, then interrupts the worker.
    fn finish(&mut self, grace: Duration) -> Option<T> {
        match self.poll(grace) {
            Ok(value) => {
                if let Some(handle) = self.handle.take() {
                    let _ = handle.join();
                }
                Some(value)
            }
            Err(_) => self.interrupt(),
        }
    }

    /// Stops the worker, retrying the pipe cancellation until it lets go.
    pub(crate) fn interrupt(&mut self) -> Option<T> {
        let handle = self.handle.take()?;
        self.abort.store(true, Ordering::Release);
        let deadline = Instant::now() + Duration::from_millis(500);
        while Instant::now() < deadline {
            self.pipe.cancel_io();
            match self.poll(Duration::from_millis(10)) {
                Err(false) => {}
                outcome => {
                    let _ = handle.join();
                    return outcome.ok();
                }
            }
        }
        None
    }
}

impl<T> Drop for Worker<T> {
    fn drop(&mut self) {
        self.interrupt();
    }
}

struct SpawnedPipes {
    child: Child,
    stdin: Option<(Box<dyn Write + Send>, PipeCancelToken)>,
    stdout: (Box<dyn Read + Send>, PipeCancelToken),
    stderr: (Box<dyn Read + Send>, PipeCancelToken),
}

fn spawn_error(program: &Path, err: std::io::Error) -> ExportError {
    if err.kind() == ErrorKind::NotFound {
        ExportError::FfmpegNotFound(program.display().to_string())
    } else {
        ExportError::Io(err)
    }
}

/// Connects the child through socket pairs with 50 ms timeouts, so a worker blocked on a pipe
/// notices an abort even when a descendant of the child keeps the other end open.
#[cfg(unix)]
fn spawn_pipes(
    mut cmd: Command,
    program: &Path,
    with_stdin: bool,
) -> Result<SpawnedPipes, ExportError> {
    use std::os::fd::OwnedFd;
    use std::os::unix::net::UnixStream;

    const POLL: Option<Duration> = Some(Duration::from_millis(50));
    /// macOS defaults to 8 KiB, which would cost about a thousand context switches per frame.
    const STDIN_BUFFER_BYTES: usize = 1024 * 1024;

    let (stdout, stdout_child) = UnixStream::pair()?;
    let (stderr, stderr_child) = UnixStream::pair()?;
    stdout.set_read_timeout(POLL)?;
    stderr.set_read_timeout(POLL)?;
    cmd.stdout(Stdio::from(OwnedFd::from(stdout_child)))
        .stderr(Stdio::from(OwnedFd::from(stderr_child)));
    let stdin: Option<(Box<dyn Write + Send>, PipeCancelToken)> = if with_stdin {
        let (stdin_child, stdin) = UnixStream::pair()?;
        stdin.set_write_timeout(POLL)?;
        // A smaller buffer than requested only costs speed.
        let _ = rustix::net::sockopt::set_socket_send_buffer_size(&stdin, STDIN_BUFFER_BYTES);
        let _ = rustix::net::sockopt::set_socket_recv_buffer_size(&stdin_child, STDIN_BUFFER_BYTES);
        cmd.stdin(Stdio::from(OwnedFd::from(stdin_child)));
        Some((Box::new(stdin), PipeCancelToken::noop()))
    } else {
        cmd.stdin(Stdio::null());
        None
    };
    configure_process_group(&mut cmd);
    // `cmd` owns our copies of the child's ends; dropping it on return lets EOF through.
    let child = cmd.spawn().map_err(|err| spawn_error(program, err))?;
    Ok(SpawnedPipes {
        child,
        stdin,
        stdout: (Box::new(stdout), PipeCancelToken::noop()),
        stderr: (Box::new(stderr), PipeCancelToken::noop()),
    })
}

#[cfg(windows)]
fn spawn_pipes(
    mut cmd: Command,
    program: &Path,
    with_stdin: bool,
) -> Result<SpawnedPipes, ExportError> {
    cmd.stdin(if with_stdin {
        Stdio::piped()
    } else {
        Stdio::null()
    })
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());
    configure_process_group(&mut cmd);
    let mut child = cmd.spawn().map_err(|err| spawn_error(program, err))?;
    let stdin = child
        .stdin
        .take()
        .map(|pipe| -> (Box<dyn Write + Send>, PipeCancelToken) {
            let (pipe, token) = GuardedPipe::new(pipe);
            (Box::new(pipe), token)
        });
    let missing = || ExportError::Io(std::io::Error::other("failed to capture ffmpeg output"));
    let (stdout, stdout_token) = GuardedPipe::new(child.stdout.take().ok_or_else(missing)?);
    let (stderr, stderr_token) = GuardedPipe::new(child.stderr.take().ok_or_else(missing)?);
    Ok(SpawnedPipes {
        child,
        stdin,
        stdout: (Box::new(stdout), stdout_token),
        stderr: (Box::new(stderr), stderr_token),
    })
}

/// A running FFmpeg. Dropping it kills the whole process tree and reaps it.
pub(crate) struct FfmpegProcess<O> {
    child: Option<Child>,
    status: Option<ExitStatus>,
    exited_at: Option<Instant>,
    stdin: Option<(Box<dyn Write + Send>, PipeCancelToken)>,
    stdout: Worker<O>,
    stderr: Worker<String>,
}

impl<O: Send + 'static> FfmpegProcess<O> {
    /// Starts `program`, reading its stdout with `read_stdout` on a separate thread.
    pub(crate) fn spawn<A: AsRef<OsStr>>(
        program: &Path,
        args: &[A],
        with_stdin: bool,
        read_stdout: impl FnOnce(Box<dyn Read + Send>, &AtomicBool) -> O + Send + 'static,
    ) -> Result<Self, ExportError> {
        let mut cmd = tool_command(program);
        // SVT-AV1 ignores FFmpeg's log level and would bury the real error under its banner.
        cmd.args(args).env("SVT_LOG", "1");
        let pipes = spawn_pipes(cmd, program, with_stdin)?;
        let (stdout, stdout_token) = pipes.stdout;
        let (stderr, stderr_token) = pipes.stderr;
        Ok(Self {
            child: Some(pipes.child),
            status: None,
            exited_at: None,
            stdin: pipes.stdin,
            stdout: Worker::spawn(stdout_token, move |abort| read_stdout(stdout, abort)),
            stderr: Worker::spawn(stderr_token, move |abort| capture(stderr, abort)),
        })
    }

    /// Hands stdin to `write` on a separate thread; stdin closes when it returns.
    pub(crate) fn spawn_writer<T: Send + 'static>(
        &mut self,
        write: impl FnOnce(Box<dyn Write + Send>, &AtomicBool) -> T + Send + 'static,
    ) -> Option<Worker<T>> {
        let (stdin, token) = self.stdin.take()?;
        Some(Worker::spawn(token, move |abort| write(stdin, abort)))
    }

    fn poll_exit(&mut self) -> Result<Option<ExitStatus>, ExportError> {
        if self.status.is_none()
            && let Some(child) = self.child.as_mut()
            && let Some(status) = child.try_wait()?
        {
            // Reaped: its PID may be reused, so it must never be signalled again.
            self.child = None;
            self.status = Some(status);
            self.exited_at = Some(Instant::now());
        }
        Ok(self.status)
    }

    /// Whether the child exited at least `grace` ago.
    pub(crate) fn exited_for(&mut self, grace: Duration) -> Result<bool, ExportError> {
        self.poll_exit()?;
        Ok(self.exited_at.is_some_and(|at| at.elapsed() >= grace))
    }

    /// Waits for exit while calling `on_tick` every 10 ms, which may stop the wait with an error.
    /// Returns the stdout result and stderr text, or [`ExportError::FfmpegFailed`].
    pub(crate) fn finish(
        &mut self,
        mut on_tick: impl FnMut() -> Result<(), ExportError>,
    ) -> Result<(Option<O>, String), ExportError> {
        const PIPE_GRACE: Duration = Duration::from_millis(500);
        let status = loop {
            on_tick()?;
            if let Some(status) = self.poll_exit()? {
                break status;
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        let stderr = self.stderr.finish(PIPE_GRACE).unwrap_or_default();
        let stdout = self.stdout.finish(PIPE_GRACE);
        if status.success() {
            Ok((stdout, stderr))
        } else {
            Err(ExportError::FfmpegFailed {
                exit_code: status.code(),
                stderr,
            })
        }
    }
}

impl<O> Drop for FfmpegProcess<O> {
    fn drop(&mut self) {
        if let Some(child) = self.child.as_mut() {
            kill_process_tree_and_reap(child);
        }
    }
}

fn capture(reader: Box<dyn Read + Send>, abort: &AtomicBool) -> String {
    let mut ring = BoundedStderrBuffer::new(MAX_STDERR_BYTES);
    ring.drain_reader_interruptible(reader, abort);
    ring.into_string_lossy()
}

/// Runs `program` to completion and returns its stdout, killing it after `timeout`.
pub(crate) fn run_captured<A: AsRef<OsStr>>(
    program: &Path,
    args: &[A],
    timeout: Duration,
) -> Result<String, ExportError> {
    let deadline = Instant::now() + timeout;
    let mut process = FfmpegProcess::spawn(program, args, false, capture)?;
    let (stdout, _) = process.finish(|| {
        if Instant::now() < deadline {
            return Ok(());
        }
        Err(ExportError::FfmpegFailed {
            exit_code: None,
            stderr: format!("FFmpeg did not answer within {:.1}s", timeout.as_secs_f64()),
        })
    })?;
    Ok(stdout.unwrap_or_default())
}
