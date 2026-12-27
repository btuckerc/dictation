//! One connection per recording. No reconnect or fallback, even on lost acknowledgement.
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::{ffi::OsStrExt, fs::MetadataExt, net::UnixStream};
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

static RECORDING: Mutex<Option<Ticket>> = Mutex::new(None);

pub(crate) struct Ticket(UnixStream);

unsafe extern "C" {
    fn geteuid() -> u32;
    fn getpeereid(fd: i32, uid: *mut u32, gid: *mut u32) -> i32;
    fn getsockopt(fd: i32, level: i32, name: i32, value: *mut i32, len: *mut u32) -> i32;
    fn proc_pidpath(pid: i32, buffer: *mut u8, size: u32) -> i32;
    fn clock_gettime_nsec_np(clock: u32) -> u64;
}

pub(crate) fn enabled() -> bool {
    std::env::var_os("DICTATION_IMK_EXECUTABLE").is_some()
}

pub(crate) fn begin() {
    if let Ok(mut slot) = RECORDING.lock() {
        *slot = None;
        if let (Some(home), Some(binary)) = (
            std::env::var_os("HOME"),
            std::env::var_os("DICTATION_IMK_EXECUTABLE"),
        ) {
            *slot = Ticket::open(
                &Path::new(&home).join(".dictation-native"),
                Path::new(&binary),
            )
            .ok();
        }
    }
}

pub(crate) fn take() -> Option<Ticket> {
    RECORDING.lock().ok()?.take()
}

impl Ticket {
    fn open(directory: &Path, expected: &Path) -> io::Result<Self> {
        let metadata = directory.symlink_metadata()?;
        // SAFETY: Darwin getters and bounded output buffers with SDK-sized uid, gid and pid.
        let uid = unsafe { geteuid() };
        if !metadata.is_dir()
            || metadata.uid() != uid
            || metadata.mode() & 0o077 != 0
            || !expected.is_absolute()
        {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let mut stream = UnixStream::connect(directory.join("entry.sock"))?;
        let fd = stream.as_raw_fd();
        let (mut peer, mut group, mut pid, mut len) = (0, 0, 0, 4);
        let mut path = [0u8; 4096];
        // SOL_LOCAL / LOCAL_PEERPID. Never send text to an unverified socket.
        unsafe {
            if getpeereid(fd, &mut peer, &mut group) != 0
                || peer != uid
                || getsockopt(fd, 0, 2, &mut pid, &mut len) != 0
                || len != 4
                || pid <= 0
                || proc_pidpath(pid, path.as_mut_ptr(), 4096) <= 0
                || path.split(|b| *b == 0).next() != Some(expected.as_os_str().as_bytes())
            {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
        }
        stream.set_read_timeout(Some(Duration::from_millis(400)))?;
        stream.set_write_timeout(Some(Duration::from_millis(400)))?;
        stream.write_all(b"D1")?;
        let mut ready = [0];
        stream.read_exact(&mut ready)?;
        if ready != [1] {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Ok(Self(stream))
    }

    pub(crate) fn commit(mut self, text: &str, cancelled: impl FnOnce() -> bool) -> io::Result<()> {
        if text.is_empty()
            || text.len() > 65536
            || text.chars().any(|c| c.is_control() && c != '\n')
        {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        // Darwin CLOCK_MONOTONIC includes sleep. A stalled main queue cannot replay a late request.
        let deadline = unsafe { clock_gettime_nsec_np(6) } + 300_000_000;
        self.0.write_all(&deadline.to_be_bytes())?;
        self.0.write_all(&(text.len() as u32).to_be_bytes())?;
        // Wait for the source to revalidate focus and modifier release before
        // disclosing the transcript. Dropping here cannot issue an edit.
        let mut ready = [0];
        self.0.read_exact(&mut ready)?;
        if ready != [1] || cancelled() || unsafe { clock_gettime_nsec_np(6) } >= deadline {
            return Err(io::ErrorKind::Interrupted.into());
        }
        self.0.write_all(text.as_bytes())?;
        let mut issued = [0];
        self.0.read_exact(&mut issued)?;
        if issued != [1] {
            return Err(io::Error::other("native commit refused or uncertain"));
        }
        Ok(())
    }
}
