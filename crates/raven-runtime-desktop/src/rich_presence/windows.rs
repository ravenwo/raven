use std::{
    ffi::c_void,
    ptr, thread,
    time::{Duration, Instant},
};

use super::SLOTS;

const GENERIC_READ: u32 = 0x8000_0000;
const GENERIC_WRITE: u32 = 0x4000_0000;
const OPEN_EXISTING: u32 = 3;
const FILE_FLAG_OVERLAPPED: u32 = 0x4000_0000;
const INVALID_HANDLE: isize = -1;
const ERROR_IO_PENDING: u32 = 997;
const WAIT_OBJECT_0: u32 = 0;
const WRITE_WAIT: Duration = Duration::from_secs(5);

/// `OVERLAPPED`, for reads and writes that can be cancelled on a deadline.
#[repr(C)]
struct Overlapped {
    internal: usize,
    internal_high: usize,
    offset: u32,
    offset_high: u32,
    event: isize,
}

impl Overlapped {
    fn new(event: isize) -> Self {
        Self {
            internal: 0,
            internal_high: 0,
            offset: 0,
            offset_high: 0,
            event,
        }
    }
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        security: *const c_void,
        disposition: u32,
        flags: u32,
        template: isize,
    ) -> isize;
    fn CloseHandle(handle: isize) -> i32;
    fn ReadFile(
        handle: isize,
        buf: *mut u8,
        len: u32,
        read: *mut u32,
        overlapped: *mut Overlapped,
    ) -> i32;
    fn WriteFile(
        handle: isize,
        buf: *const u8,
        len: u32,
        written: *mut u32,
        overlapped: *mut Overlapped,
    ) -> i32;
    fn GetOverlappedResult(
        handle: isize,
        overlapped: *const Overlapped,
        transferred: *mut u32,
        wait: i32,
    ) -> i32;
    fn CancelIoEx(handle: isize, overlapped: *const Overlapped) -> i32;
    fn CreateEventW(
        attributes: *const c_void,
        manual_reset: i32,
        initial_state: i32,
        name: *const u16,
    ) -> isize;
    fn ResetEvent(event: isize) -> i32;
    fn WaitForSingleObject(handle: isize, millis: u32) -> u32;
    fn GetLastError() -> u32;
    fn PeekNamedPipe(
        handle: isize,
        buf: *mut u8,
        len: u32,
        read: *mut u32,
        available: *mut u32,
        left: *mut u32,
    ) -> i32;
    fn GetNamedPipeServerProcessId(handle: isize, pid: *mut u32) -> i32;
}

pub struct Pipe {
    handle: isize,
    event: isize,
}

impl Drop for Pipe {
    fn drop(&mut self) {
        // SAFETY: both handles are owned by this Pipe and closed once.
        unsafe {
            CancelIoEx(self.handle, ptr::null());
            CloseHandle(self.event);
            CloseHandle(self.handle);
        }
    }
}

impl Pipe {
    fn new(handle: isize) -> Option<Self> {
        // SAFETY: null attributes and name ask for an unnamed manual-reset event.
        let event = unsafe { CreateEventW(ptr::null(), 1, 0, ptr::null()) };
        if event == 0 || event == INVALID_HANDLE {
            // SAFETY: `handle` is an open handle this function was given.
            unsafe { CloseHandle(handle) };
            return None;
        }
        Some(Self { handle, event })
    }

    /// The first `discord-ipc-N` pipe this process serves, if any.
    pub fn ours() -> Option<Self> {
        let me = std::process::id();
        (0..SLOTS).find_map(|slot| {
            let name = format!(r"\\.\pipe\discord-ipc-{slot}")
                .encode_utf16()
                .chain(Some(0))
                .collect::<Vec<_>>();
            // SAFETY: `name` is a NUL-terminated wide string that outlives the call.
            let handle = unsafe {
                CreateFileW(
                    name.as_ptr(),
                    GENERIC_READ | GENERIC_WRITE,
                    0,
                    ptr::null(),
                    OPEN_EXISTING,
                    FILE_FLAG_OVERLAPPED,
                    0,
                )
            };
            if handle == INVALID_HANDLE || handle == 0 {
                return None;
            }
            let pipe = Self::new(handle)?;
            let mut server = 0;
            // SAFETY: `handle` is an open pipe handle that `pipe` closes on drop.
            let known = unsafe { GetNamedPipeServerProcessId(pipe.handle, &raw mut server) } != 0;
            (known && server == me).then_some(pipe)
        })
    }

    /// Waits for an overlapped operation `started` to finish within `wait_ms`.
    /// A timeout or failure cancels it and waits for it to end, so the event
    /// and handle can be reused or closed safely.
    fn complete(&self, overlapped: &mut Overlapped, started: i32, wait_ms: u32) -> Option<usize> {
        let mut done = 0_u32;
        let finished = started != 0
            || unsafe {
                GetLastError() == ERROR_IO_PENDING
                    && WaitForSingleObject(self.event, wait_ms) == WAIT_OBJECT_0
            };
        if finished {
            // SAFETY: `overlapped` is this operation's struct and `done` is writable.
            let ok = unsafe { GetOverlappedResult(self.handle, overlapped, &raw mut done, 0) };
            return (ok != 0).then_some(done as usize);
        }
        // SAFETY: cancelling an operation that already failed is a no-op, and
        // waiting after the cancel reaps it.
        unsafe {
            CancelIoEx(self.handle, overlapped);
            GetOverlappedResult(self.handle, overlapped, &raw mut done, 1);
        }
        None
    }

    pub fn write_all(&self, bytes: &[u8]) -> bool {
        let deadline = Instant::now() + WRITE_WAIT;
        let mut at = 0;
        while at < bytes.len() {
            let rest = &bytes[at..];
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            let mut overlapped = Overlapped::new(self.event);
            // SAFETY: `rest` outlives the call, and the operation is finished,
            // cancelled or reaped before `overlapped` is dropped.
            let started = unsafe {
                ResetEvent(self.event);
                WriteFile(
                    self.handle,
                    rest.as_ptr(),
                    u32::try_from(rest.len()).unwrap_or(u32::MAX),
                    ptr::null_mut(),
                    &raw mut overlapped,
                )
            };
            match self.complete(&mut overlapped, started, wait_ms(left)) {
                Some(written) if written > 0 => at += written,
                _ => return false,
            }
        }
        true
    }

    fn available(&self) -> Option<usize> {
        let mut available = 0;
        // SAFETY: `self.handle` is an open pipe handle and `available` is writable.
        let ok = unsafe {
            PeekNamedPipe(
                self.handle,
                ptr::null_mut(),
                0,
                ptr::null_mut(),
                &raw mut available,
                ptr::null_mut(),
            )
        };
        (ok != 0).then_some(available as usize)
    }

    pub fn read_exact(&self, out: &mut [u8], deadline: Instant) -> bool {
        let mut at = 0;
        while at < out.len() {
            match self.available() {
                None => return false,
                Some(0) => {
                    if Instant::now() >= deadline {
                        return false;
                    }
                    thread::sleep(Duration::from_millis(15));
                    continue;
                }
                Some(_) => {}
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            let rest = &mut out[at..];
            let mut overlapped = Overlapped::new(self.event);
            // SAFETY: `rest` is valid for writes, and the operation is
            // finished, cancelled or reaped before `overlapped` is dropped.
            let started = unsafe {
                ResetEvent(self.event);
                ReadFile(
                    self.handle,
                    rest.as_mut_ptr(),
                    u32::try_from(rest.len()).unwrap_or(u32::MAX),
                    ptr::null_mut(),
                    &raw mut overlapped,
                )
            };
            match self.complete(&mut overlapped, started, wait_ms(left)) {
                Some(read) if read > 0 => at += read,
                _ => return false,
            }
        }
        true
    }

    pub fn waiting(&self) -> bool {
        self.available().is_some_and(|waiting| waiting > 0)
    }
}

fn wait_ms(left: Duration) -> u32 {
    u32::try_from(left.as_millis()).unwrap_or(u32::MAX).max(1)
}

#[cfg(test)]
mod tests {
    use std::{ptr, sync::mpsc, thread};

    use serde_json::{Value as Json, json};

    use super::*;
    use crate::rich_presence::{clear, frame, show, unframe_head};

    const PIPE_ACCESS_DUPLEX: u32 = 0x3;
    const FILE_FLAG_FIRST_PIPE_INSTANCE: u32 = 0x0008_0000;
    const ERROR_PIPE_CONNECTED: u32 = 535;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateNamedPipeW(
            name: *const u16,
            open_mode: u32,
            pipe_mode: u32,
            max_instances: u32,
            out_buffer_size: u32,
            in_buffer_size: u32,
            default_timeout: u32,
            security: *mut c_void,
        ) -> isize;
        fn ConnectNamedPipe(handle: isize, overlapped: *mut c_void) -> i32;
        fn DisconnectNamedPipe(handle: isize) -> i32;
        fn FlushFileBuffers(handle: isize) -> i32;
    }

    fn write_sync(handle: isize, bytes: &[u8]) -> bool {
        let mut at = 0;
        while at < bytes.len() {
            let rest = &bytes[at..];
            let mut written = 0;
            // SAFETY: `rest` is readable and `written` is writable.
            let ok = unsafe {
                WriteFile(
                    handle,
                    rest.as_ptr(),
                    u32::try_from(rest.len()).unwrap_or(u32::MAX),
                    &raw mut written,
                    ptr::null_mut(),
                )
            };
            if ok == 0 || written == 0 {
                return false;
            }
            at += written as usize;
        }
        true
    }

    fn read_sync(handle: isize, out: &mut [u8]) -> bool {
        let mut at = 0;
        while at < out.len() {
            let rest = &mut out[at..];
            let mut read = 0;
            // SAFETY: `rest` is writable and `read` is writable.
            let ok = unsafe {
                ReadFile(
                    handle,
                    rest.as_mut_ptr(),
                    u32::try_from(rest.len()).unwrap_or(u32::MAX),
                    &raw mut read,
                    ptr::null_mut(),
                )
            };
            if ok == 0 || read == 0 {
                return false;
            }
            at += read as usize;
        }
        true
    }

    fn read_frame(handle: isize) -> Option<(u32, Json)> {
        let mut head = [0_u8; 8];
        if !read_sync(handle, &mut head) {
            return None;
        }
        let (op, len) = unframe_head(head)?;
        let mut body = vec![0_u8; len];
        if !read_sync(handle, &mut body) {
            return None;
        }
        Some((op, serde_json::from_slice(&body).unwrap_or(Json::Null)))
    }

    /// Creates a byte-mode `discord-ipc-N` pipe on a free slot, served by this
    /// process like Discord's own.
    fn create_pipe() -> Option<isize> {
        (0..SLOTS).rev().find_map(|slot| {
            let name = format!(r"\\.\pipe\discord-ipc-{slot}")
                .encode_utf16()
                .chain(Some(0))
                .collect::<Vec<_>>();
            // SAFETY: `name` is NUL-terminated and outlives the call.
            let handle = unsafe {
                CreateNamedPipeW(
                    name.as_ptr(),
                    PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
                    0,
                    1,
                    4096,
                    4096,
                    0,
                    ptr::null_mut(),
                )
            };
            (handle != INVALID_HANDLE && handle != 0).then_some(handle)
        })
    }

    fn accept(handle: isize) -> bool {
        // SAFETY: `handle` is a listening pipe handle.
        let ok = unsafe { ConnectNamedPipe(handle, ptr::null_mut()) };
        // SAFETY: reads the error of the failed call above.
        ok != 0 || unsafe { GetLastError() } == ERROR_PIPE_CONNECTED
    }

    fn close(handle: isize) {
        // SAFETY: `handle` is this test's pipe handle and is closed once.
        unsafe {
            DisconnectNamedPipe(handle);
            CloseHandle(handle);
        }
    }

    /// Serves two sessions: one accepted activity that is then cleared, and
    /// one application Discord refuses.
    fn serve(ready: impl Fn(), worked: mpsc::Sender<bool>) {
        let result = (|| -> Option<()> {
            let handle = create_pipe()?;
            ready();
            if !accept(handle) {
                return None;
            }
            let (op, hello) = read_frame(handle)?;
            if op != 0 || hello["v"] != 1 || hello["client_id"] != "123456789012345678" {
                return None;
            }
            if !write_sync(
                handle,
                &frame(1, &json!({ "evt": "READY", "data": { "v": 1 } })),
            ) {
                return None;
            }
            let (op, command) = read_frame(handle)?;
            let args = &command["args"];
            if op != 1
                || command["cmd"] != "SET_ACTIVITY"
                || args["pid"] != i64::from(std::process::id())
                || args["activity"] != json!({ "details": "Raven test" })
            {
                return None;
            }
            let nonce = command["nonce"].as_str()?;
            if !write_sync(
                handle,
                &frame(
                    1,
                    &json!({ "cmd": "SET_ACTIVITY", "evt": null, "data": null, "nonce": nonce }),
                ),
            ) {
                return None;
            }
            let (op, _) = read_frame(handle)?;
            if op != 2 {
                return None;
            }
            close(handle);

            let handle = create_pipe()?;
            ready();
            if !accept(handle) {
                return None;
            }
            let (op, hello) = read_frame(handle)?;
            if op != 0 || hello["client_id"] != "42" {
                return None;
            }
            if !write_sync(
                handle,
                &frame(2, &json!({ "code": 4000, "message": "Invalid Client ID" })),
            ) {
                return None;
            }
            // Wait until the client has read the refusal before disconnecting,
            // which would discard anything it left unread.
            unsafe { FlushFileBuffers(handle) };
            close(handle);
            Some(())
        })();
        let _ = worked.send(result.is_some());
    }

    #[test]
    fn shows_and_clears_an_activity_over_a_local_pipe() {
        let (ready_tx, ready_rx) = mpsc::channel::<()>();
        let (worked_tx, worked_rx) = mpsc::channel::<bool>();
        let server = thread::spawn(move || serve(|| ready_tx.send(()).unwrap(), worked_tx));
        ready_rx.recv().unwrap();
        let shown = show(
            "rpc-test",
            123_456_789_012_345_678,
            &json!({ "details": "Raven test" }),
        );
        assert_eq!(shown, Ok(()));
        clear("rpc-test");
        ready_rx.recv().unwrap();
        let refused = show("rpc-test-refused", 42, &json!({ "details": "x" }));
        assert_eq!(refused, Err(raven_runtime::PresenceRefusal::BadApplication));
        assert!(worked_rx.recv().unwrap());
        server.join().unwrap();
    }
}
