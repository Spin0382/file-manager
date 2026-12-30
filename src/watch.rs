use std::ffi::CString;
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const DEBOUNCE: Duration = Duration::from_millis(200);
const MAX_DELAY: Duration = Duration::from_millis(800);

#[derive(Clone)]
pub struct DirWatcher {
    tx: Sender<Option<PathBuf>>,
    pending: Arc<Mutex<Option<PathBuf>>>,
    wake: Arc<UnixStream>,
}

impl DirWatcher {
    pub fn new() -> Option<Self> {
        let (tx, rx) = mpsc::channel();
        let pending = Arc::new(Mutex::new(None));
        let pending_thread = pending.clone();
        let (wake_rx, wake_tx) = UnixStream::pair().ok()?;
        wake_rx.set_nonblocking(true).ok()?;
        wake_tx.set_nonblocking(true).ok()?;
        thread::Builder::new()
            .name("dir-watch".into())
            .spawn(move || watch_thread(rx, pending_thread, wake_rx))
            .ok()?;
        Some(Self {
            tx,
            pending,
            wake: Arc::new(wake_tx),
        })
    }

    pub fn watch(&self, path: Option<PathBuf>) {
        let _ = self.tx.send(path);
        let mut wake = &*self.wake;
        let _ = wake.write(&[1]);
    }

    pub fn take_changed(&self) -> Option<PathBuf> {
        self.pending.lock().ok().and_then(|mut guard| guard.take())
    }
}

fn watch_thread(
    rx: Receiver<Option<PathBuf>>,
    pending: Arc<Mutex<Option<PathBuf>>>,
    wake_rx: UnixStream,
) {
    let fd = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
    if fd < 0 {
        return;
    }
    let wake_fd = wake_rx.as_raw_fd();
    let mut wake_buf = [0u8; 64];
    let mut wd: libc::c_int = -1;
    let mut current: Option<PathBuf> = None;
    let mut first_event: Option<Instant> = None;
    let mut last_event: Option<Instant> = None;
    let mut buf = [0u8; 4096];
    loop {
        loop {
            match rx.try_recv() {
                Ok(path) => {
                    if wd >= 0 {
                        unsafe {
                            libc::inotify_rm_watch(fd, wd);
                        }
                        wd = -1;
                    }
                    current = None;
                    first_event = None;
                    last_event = None;
                    if let Some(path) = path
                        && let Ok(cpath) = CString::new(path.as_os_str().as_bytes())
                    {
                        let mask = libc::IN_CREATE
                            | libc::IN_DELETE
                            | libc::IN_MOVED_FROM
                            | libc::IN_MOVED_TO
                            | libc::IN_ATTRIB
                            | libc::IN_DELETE_SELF
                            | libc::IN_MOVE_SELF;
                        let new_wd = unsafe { libc::inotify_add_watch(fd, cpath.as_ptr(), mask) };
                        if new_wd >= 0 {
                            wd = new_wd;
                            current = Some(path);
                        }
                    }
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    unsafe {
                        libc::close(fd);
                    }
                    return;
                }
            }
        }
        if let (Some(first), Some(last)) = (first_event, last_event) {
            let deadline = (last + DEBOUNCE).min(first + MAX_DELAY);
            if Instant::now() >= deadline {
                if let Some(path) = current.clone()
                    && let Ok(mut guard) = pending.lock()
                {
                    *guard = Some(path);
                }
                first_event = None;
                last_event = None;
            }
        }
        let timeout_ms = match (first_event, last_event) {
            (Some(first), Some(last)) => {
                let deadline = (last + DEBOUNCE).min(first + MAX_DELAY);
                deadline
                    .saturating_duration_since(Instant::now())
                    .as_millis()
                    .clamp(1, 50) as libc::c_int
            }
            _ => -1,
        };
        let mut pfds = [
            libc::pollfd {
                fd,
                events: libc::POLLIN,
                revents: 0,
            },
            libc::pollfd {
                fd: wake_fd,
                events: libc::POLLIN,
                revents: 0,
            },
        ];
        let ready =
            unsafe { libc::poll(pfds.as_mut_ptr(), pfds.len() as libc::nfds_t, timeout_ms) };
        if ready > 0 {
            if (pfds[1].revents & libc::POLLIN) != 0 {
                let mut wake = &wake_rx;
                let _ = wake.read(&mut wake_buf);
            }
            if (pfds[0].revents & libc::POLLIN) != 0 && drain_events(fd, &mut buf) {
                let now = Instant::now();
                if first_event.is_none() {
                    first_event = Some(now);
                }
                last_event = Some(now);
            }
        }
    }
}

fn drain_events(fd: libc::c_int, buf: &mut [u8]) -> bool {
    let mut saw = false;
    loop {
        let len = unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) };
        if len <= 0 {
            break;
        }
        let len = len as usize;
        let mut offset = 0usize;
        while offset + 16 <= len {
            let mask = u32::from_ne_bytes([
                buf[offset + 4],
                buf[offset + 5],
                buf[offset + 6],
                buf[offset + 7],
            ]);
            let name_len = u32::from_ne_bytes([
                buf[offset + 12],
                buf[offset + 13],
                buf[offset + 14],
                buf[offset + 15],
            ]) as usize;
            offset += 16 + name_len;
            if mask & libc::IN_IGNORED == 0 {
                saw = true;
            }
        }
    }
    saw
}
