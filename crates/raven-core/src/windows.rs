use std::{
    ffi::{OsStr, c_void},
    io::{self, Read, Seek, SeekFrom},
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::Path,
    ptr::null_mut,
};

type Handle = *mut c_void;
type Bool = i32;
type Dword = u32;

#[repr(C)]
struct ProcessEntry32W {
    size: Dword,
    usage: Dword,
    process_id: Dword,
    default_heap_id: usize,
    module_id: Dword,
    threads: Dword,
    parent_process_id: Dword,
    priority_class: i32,
    flags: Dword,
    executable: [u16; 260],
}

#[repr(C)]
struct StartupInfo {
    cb: Dword,
    reserved: *mut u16,
    desktop: *mut u16,
    title: *mut u16,
    x: Dword,
    y: Dword,
    x_size: Dword,
    y_size: Dword,
    x_chars: Dword,
    y_chars: Dword,
    fill: Dword,
    flags: Dword,
    show_window: u16,
    reserved_size: u16,
    reserved2: *mut u8,
    stdin: Handle,
    stdout: Handle,
    stderr: Handle,
}

#[repr(C)]
struct ProcessInfo {
    process: Handle,
    thread: Handle,
    process_id: Dword,
    thread_id: Dword,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateProcessW(
        application: *const u16,
        command_line: *mut u16,
        process_attributes: *mut c_void,
        thread_attributes: *mut c_void,
        inherit_handles: Bool,
        flags: Dword,
        environment: *mut c_void,
        current_directory: *const u16,
        startup: *mut StartupInfo,
        process_info: *mut ProcessInfo,
    ) -> Bool;
    fn VirtualAllocEx(
        process: Handle,
        address: *mut c_void,
        size: usize,
        kind: Dword,
        protect: Dword,
    ) -> *mut c_void;
    fn WriteProcessMemory(
        process: Handle,
        address: *mut c_void,
        data: *const c_void,
        size: usize,
        written: *mut usize,
    ) -> Bool;
    fn VirtualFreeEx(process: Handle, address: *mut c_void, size: usize, kind: Dword) -> Bool;
    fn GetModuleHandleW(name: *const u16) -> Handle;
    fn GetProcAddress(module: Handle, name: *const u8) -> *mut c_void;
    fn QueueUserAPC(function: *mut c_void, thread: Handle, data: usize) -> Dword;
    fn ResumeThread(thread: Handle) -> Dword;
    fn WaitForSingleObject(handle: Handle, milliseconds: Dword) -> Dword;
    fn GetExitCodeProcess(process: Handle, exit_code: *mut Dword) -> Bool;
    fn CreateEventW(
        attributes: *mut c_void,
        manual_reset: Bool,
        initial_state: Bool,
        name: *const u16,
    ) -> Handle;
    fn WaitForMultipleObjects(
        count: Dword,
        handles: *const Handle,
        wait_all: Bool,
        milliseconds: Dword,
    ) -> Dword;
    fn TerminateProcess(process: Handle, exit_code: Dword) -> Bool;
    fn CloseHandle(handle: Handle) -> Bool;
    fn CreateToolhelp32Snapshot(flags: Dword, process_id: Dword) -> Handle;
    fn Process32FirstW(snapshot: Handle, entry: *mut ProcessEntry32W) -> Bool;
    fn Process32NextW(snapshot: Handle, entry: *mut ProcessEntry32W) -> Bool;
    fn OpenProcess(access: Dword, inherit_handle: Bool, process_id: Dword) -> Handle;
    fn QueryFullProcessImageNameW(
        process: Handle,
        flags: Dword,
        path: *mut u16,
        size: *mut Dword,
    ) -> Bool;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn EnumWindows(callback: unsafe extern "system" fn(Handle, isize) -> Bool, data: isize)
    -> Bool;
    fn GetWindowThreadProcessId(window: Handle, process_id: *mut Dword) -> Dword;
    fn PostMessageW(window: Handle, message: Dword, wparam: usize, lparam: isize) -> Bool;
    fn MessageBoxW(window: Handle, text: *const u16, title: *const u16, kind: u32) -> i32;
}

const CREATE_SUSPENDED: Dword = 0x0000_0004;
const MEM_COMMIT_RESERVE: Dword = 0x0000_3000;
const MEM_RELEASE: Dword = 0x0000_8000;
const PAGE_READWRITE: Dword = 0x04;
const WAIT_OBJECT_0: Dword = 0;
const WAIT_TIMEOUT: Dword = 0x0000_0102;
const WAIT_FAILED: Dword = Dword::MAX;
const SNAPSHOT_PROCESSES: Dword = 0x0000_0002;
const PROCESS_QUERY_LIMITED_INFORMATION: Dword = 0x0000_1000;
const PROCESS_TERMINATE: Dword = 0x0000_0001;
const SYNCHRONIZE: Dword = 0x0010_0000;
const WM_CLOSE: Dword = 0x0010;
const CLOSE_GRACE_MS: Dword = 2_000;
const TERMINATE_TIMEOUT_MS: Dword = 5_000;
const MAX_RESTART_WAVES: usize = 3;

/// Lets the user open a Phoenix build Raven could not load into, without
/// Raven's hooks.
pub fn confirm_plain_launch(build: &str) -> bool {
    const MB_YESNO: u32 = 0x0000_0004;
    const MB_ICONWARNING: u32 = 0x0000_0030;
    const MB_DEFBUTTON1: u32 = 0x0000_0000;
    const MB_SETFOREGROUND: u32 = 0x0001_0000;
    const MB_TOPMOST: u32 = 0x0004_0000;
    const IDYES: i32 = 6;
    let text = wide(OsStr::new(&format!(
        "Raven could not load into Discord Phoenix build {build}. Discord may be updating, or its installation could not be checked. Raven stays off so no incompatible hooks are loaded.\n\nStart Discord Phoenix without Raven?"
    )));
    let title = wide(OsStr::new("Raven Could Not Start"));
    // SAFETY: both strings are NUL-terminated and remain alive for this call.
    unsafe {
        MessageBoxW(
            null_mut(),
            text.as_ptr(),
            title.as_ptr(),
            MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON1 | MB_SETFOREGROUND | MB_TOPMOST,
        ) == IDYES
    }
}

struct RunningProcess {
    id: Dword,
    parent_id: Dword,
    handle: Handle,
}

impl Drop for RunningProcess {
    fn drop(&mut self) {
        // SAFETY: this handle is owned by this value and closed exactly once.
        unsafe { CloseHandle(self.handle) };
    }
}

struct CloseWindows {
    process_ids: Vec<Dword>,
    requested: Vec<Dword>,
}

/// Restarts Phoenix processes from this exact installation after confirmation.
/// Returns whether Raven closed an existing client.
///
/// Raven must start a fresh Phoenix process to load its early bootstrap;
/// launching a second copy while Phoenix is open only forwards to the old,
/// unmodified instance.
pub fn close_running_phoenix(executable: &Path) -> io::Result<bool> {
    let mut processes = find_running_phoenix(executable)?;
    if processes.is_empty() {
        return Ok(false);
    }
    if !confirm_phoenix_restart() {
        return Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "Raven restart cancelled; Phoenix remains open",
        ));
    }

    // Phoenix can respawn while it closes. The user's confirmation covers
    // same-install processes for a short bounded restart window; other Discord
    // channels and installations never match the executable path below.
    for _ in 0..MAX_RESTART_WAVES {
        if processes.is_empty() {
            return Ok(true);
        }
        let roots = root_process_ids(
            processes
                .iter()
                .map(|process| (process.id, process.parent_id)),
        );
        let mut context = CloseWindows {
            process_ids: roots,
            requested: Vec::new(),
        };
        // SAFETY: the callback uses `context` only for this synchronous call.
        let enumerated =
            unsafe { EnumWindows(post_close, (&mut context as *mut CloseWindows) as isize) };
        if enumerated == 0 {
            return Err(io::Error::last_os_error());
        }
        for process in processes
            .iter()
            .filter(|process| context.requested.contains(&process.id))
        {
            match unsafe { WaitForSingleObject(process.handle, CLOSE_GRACE_MS) } {
                WAIT_OBJECT_0 | WAIT_TIMEOUT => {}
                WAIT_FAILED => return Err(io::Error::last_os_error()),
                _ => {
                    return Err(io::Error::other(
                        "unexpected wait result while closing Phoenix",
                    ));
                }
            }
        }
        for process in &processes {
            if unsafe { WaitForSingleObject(process.handle, 0) } == WAIT_OBJECT_0 {
                continue;
            }
            // The user confirmed that Raven may end this Phoenix session. This
            // handles Phoenix's close-to-tray behavior after a brief clean exit.
            if unsafe { TerminateProcess(process.handle, 0xE000_0003) } == 0
                && unsafe { WaitForSingleObject(process.handle, 0) } != WAIT_OBJECT_0
            {
                return Err(io::Error::last_os_error());
            }
            match unsafe { WaitForSingleObject(process.handle, TERMINATE_TIMEOUT_MS) } {
                WAIT_OBJECT_0 => {}
                WAIT_TIMEOUT => {
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "Phoenix did not exit after Raven stopped its confirmed process",
                    ));
                }
                WAIT_FAILED => return Err(io::Error::last_os_error()),
                _ => {
                    return Err(io::Error::other(
                        "unexpected wait result while stopping Phoenix",
                    ));
                }
            }
        }
        drop(processes);
        std::thread::sleep(std::time::Duration::from_millis(750));
        processes = find_running_phoenix(executable)?;
    }
    if processes.is_empty() {
        Ok(true)
    } else {
        Err(io::Error::other(
            "Phoenix keeps relaunching after Raven closed it; quit Phoenix from its tray menu and run Raven again",
        ))
    }
}

fn confirm_phoenix_restart() -> bool {
    const MB_YESNO: u32 = 0x0000_0004;
    const MB_ICONWARNING: u32 = 0x0000_0030;
    const MB_DEFBUTTON2: u32 = 0x0000_0100;
    const MB_SETFOREGROUND: u32 = 0x0001_0000;
    const MB_TOPMOST: u32 = 0x0004_0000;
    const IDYES: i32 = 6;
    let text = wide(OsStr::new(
        "Discord Phoenix is already running. Raven must close it and start a fresh session to load its settings and plugins.\n\nThis ends active calls and may discard unsent messages. Continue?",
    ));
    let title = wide(OsStr::new("Restart Phoenix with Raven"));
    // SAFETY: both strings are NUL-terminated and remain alive for this call.
    unsafe {
        MessageBoxW(
            null_mut(),
            text.as_ptr(),
            title.as_ptr(),
            MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2 | MB_SETFOREGROUND | MB_TOPMOST,
        ) == IDYES
    }
}

unsafe extern "system" fn post_close(window: Handle, data: isize) -> Bool {
    // SAFETY: `EnumWindows` receives the live pointer created above and calls
    // back synchronously before `close_running_phoenix` returns.
    let context = unsafe { &mut *(data as *mut CloseWindows) };
    let mut process_id = 0;
    // SAFETY: the output pointer refers to this callback's initialized local.
    unsafe { GetWindowThreadProcessId(window, &mut process_id) };
    if context.process_ids.contains(&process_id) {
        // SAFETY: WM_CLOSE carries no pointer payload. Posting avoids blocking
        // Raven on a hung Phoenix window procedure.
        if unsafe { PostMessageW(window, WM_CLOSE, 0, 0) } != 0
            && !context.requested.contains(&process_id)
        {
            context.requested.push(process_id);
        }
    }
    1
}

fn find_running_phoenix(executable: &Path) -> io::Result<Vec<RunningProcess>> {
    let expected = std::fs::canonicalize(executable)?;
    // SAFETY: a process snapshot needs no additional lifetime management
    // beyond the matching CloseHandle below.
    let snapshot = unsafe { CreateToolhelp32Snapshot(SNAPSHOT_PROCESSES, 0) };
    if snapshot as isize == -1 {
        return Err(io::Error::last_os_error());
    }
    let mut entry = ProcessEntry32W {
        size: std::mem::size_of::<ProcessEntry32W>() as Dword,
        usage: 0,
        process_id: 0,
        default_heap_id: 0,
        module_id: 0,
        threads: 0,
        parent_process_id: 0,
        priority_class: 0,
        flags: 0,
        executable: [0; 260],
    };
    // SAFETY: `entry` has the documented PROCESSENTRY32W layout and size.
    let mut found = unsafe { Process32FirstW(snapshot, &mut entry) } != 0;
    let mut processes = Vec::new();
    while found {
        let image_name = String::from_utf16_lossy(
            &entry.executable[..entry
                .executable
                .iter()
                .position(|unit| *unit == 0)
                .unwrap_or(260)],
        );
        if image_name.eq_ignore_ascii_case("Discord.exe") {
            // SAFETY: the access mask requests image-path, termination, and wait rights.
            let process = unsafe {
                OpenProcess(
                    PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE | SYNCHRONIZE,
                    0,
                    entry.process_id,
                )
            };
            if !process.is_null() {
                let mut path = vec![0u16; 32_768];
                let mut size = path.len() as Dword;
                // SAFETY: `path` has `size` writable UTF-16 elements.
                let queried =
                    unsafe { QueryFullProcessImageNameW(process, 0, path.as_mut_ptr(), &mut size) }
                        != 0;
                if queried {
                    let actual_path = std::ffi::OsString::from_wide(&path[..size as usize]);
                    let actual = Path::new(&actual_path);
                    let same_install = actual.canonicalize().ok().zip(Some(&expected)).is_some_and(
                        |(actual, expected)| {
                            actual
                                .as_os_str()
                                .to_string_lossy()
                                .eq_ignore_ascii_case(&expected.as_os_str().to_string_lossy())
                        },
                    );
                    if same_install {
                        processes.push(RunningProcess {
                            id: entry.process_id,
                            parent_id: entry.parent_process_id,
                            handle: process,
                        });
                    } else {
                        // SAFETY: this process did not match Phoenix's exact
                        // installation and its temporary handle is no longer used.
                        unsafe { CloseHandle(process) };
                    }
                } else {
                    let error = io::Error::last_os_error();
                    // SAFETY: the failed query leaves the temporary handle ours.
                    unsafe { CloseHandle(process) };
                    // Do not launch a second copy if a Phoenix-named process
                    // cannot be inspected safely.
                    // System processes with another executable path are not
                    // targeted by Raven.
                    if entry.process_id != 0 {
                        unsafe { CloseHandle(snapshot) };
                        drop(processes);
                        return Err(io::Error::new(
                            error.kind(),
                            format!(
                                "could not identify running Discord.exe process {}: {error}",
                                entry.process_id
                            ),
                        ));
                    }
                }
            } else if io::Error::last_os_error().raw_os_error() == Some(5) {
                unsafe { CloseHandle(snapshot) };
                drop(processes);
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    format!(
                        "Raven cannot inspect Discord.exe process {}; close Phoenix manually and run Raven again",
                        entry.process_id
                    ),
                ));
            }
        }
        // SAFETY: advances the initialized process entry in the snapshot.
        found = unsafe { Process32NextW(snapshot, &mut entry) } != 0;
    }
    // SAFETY: the snapshot handle was returned by CreateToolhelp32Snapshot.
    unsafe { CloseHandle(snapshot) };

    Ok(processes)
}

/// Checks whether this exact Phoenix installation already has a process.
/// It requests query rights only and never closes or modifies the process.
pub fn phoenix_is_running(executable: &Path) -> io::Result<bool> {
    let expected = std::fs::canonicalize(executable)?;
    let snapshot = unsafe { CreateToolhelp32Snapshot(SNAPSHOT_PROCESSES, 0) };
    if snapshot as isize == -1 {
        return Err(io::Error::last_os_error());
    }
    let mut entry = ProcessEntry32W {
        size: std::mem::size_of::<ProcessEntry32W>() as Dword,
        usage: 0,
        process_id: 0,
        default_heap_id: 0,
        module_id: 0,
        threads: 0,
        parent_process_id: 0,
        priority_class: 0,
        flags: 0,
        executable: [0; 260],
    };
    let mut found = unsafe { Process32FirstW(snapshot, &mut entry) } != 0;
    while found {
        let image_name = String::from_utf16_lossy(
            &entry.executable[..entry
                .executable
                .iter()
                .position(|unit| *unit == 0)
                .unwrap_or(260)],
        );
        if image_name.eq_ignore_ascii_case("Discord.exe") {
            let process =
                unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, entry.process_id) };
            if process.is_null() {
                let error = io::Error::last_os_error();
                if error.raw_os_error() == Some(5) {
                    unsafe { CloseHandle(snapshot) };
                    return Err(io::Error::new(
                        error.kind(),
                        format!(
                            "could not identify running Discord.exe process {}; Raven will not start a second instance",
                            entry.process_id
                        ),
                    ));
                }
            } else {
                let mut path = vec![0u16; 32_768];
                let mut size = path.len() as Dword;
                let queried =
                    unsafe { QueryFullProcessImageNameW(process, 0, path.as_mut_ptr(), &mut size) }
                        != 0;
                if queried {
                    let actual = std::ffi::OsString::from_wide(&path[..size as usize]);
                    let same_install = Path::new(&actual)
                        .canonicalize()
                        .ok()
                        .is_some_and(|actual| paths_equal(&actual, &expected));
                    unsafe { CloseHandle(process) };
                    if same_install {
                        unsafe { CloseHandle(snapshot) };
                        return Ok(true);
                    }
                } else {
                    let error = io::Error::last_os_error();
                    unsafe { CloseHandle(process) };
                    if error.raw_os_error() == Some(5) {
                        unsafe { CloseHandle(snapshot) };
                        return Err(io::Error::new(
                            error.kind(),
                            format!(
                                "could not identify running Discord.exe process {}; Raven will not start a second instance",
                                entry.process_id
                            ),
                        ));
                    }
                }
            }
        }
        found = unsafe { Process32NextW(snapshot, &mut entry) } != 0;
    }
    unsafe { CloseHandle(snapshot) };
    Ok(false)
}

fn paths_equal(left: &Path, right: &Path) -> bool {
    left.as_os_str()
        .to_string_lossy()
        .eq_ignore_ascii_case(&right.as_os_str().to_string_lossy())
}

fn root_process_ids(processes: impl IntoIterator<Item = (Dword, Dword)>) -> Vec<Dword> {
    let processes = processes.into_iter().collect::<Vec<_>>();
    processes
        .iter()
        .filter(|(_, parent_id)| !processes.iter().any(|(id, _)| id == parent_id))
        .map(|(id, _)| *id)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::root_process_ids;

    #[test]
    fn restart_closes_only_the_phoenix_process_roots() {
        assert_eq!(
            root_process_ids([(100, 1), (101, 100), (200, 1)]),
            [100, 200]
        );
    }
}

/// Starts a verified Phoenix build with Raven loaded before its entry point.
/// Phoenix is created suspended and Windows runs the queued `LoadLibraryW`
/// APC on its main thread before Phoenix starts initializing.
pub fn launch_with_module(executable: &Path, module: &Path) -> io::Result<()> {
    launch_impl(executable, module, None, &[])
}

/// Starts Phoenix with Raven loaded and forwards arguments from its shortcut.
pub fn launch_with_module_args(
    executable: &Path,
    module: &Path,
    arguments: &[std::ffi::OsString],
) -> io::Result<()> {
    launch_impl(executable, module, None, arguments)
}

#[derive(Debug)]
pub enum BootstrapOutcome {
    Ready,
    RuntimeFailed(String),
    TimedOut,
    FallbackPlain(String),
}

#[derive(Debug)]
pub struct LoaderBenchmark {
    pub plain_median: std::time::Duration,
    pub raven_median: std::time::Duration,
    pub samples: usize,
}

/// Compares plain and injected disposable Raven processes to estimate the
/// loader's process-start overhead without launching Discord Phoenix.
pub fn benchmark_module(
    executable: &Path,
    module: &Path,
    samples: usize,
) -> io::Result<LoaderBenchmark> {
    if samples == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "benchmark needs at least one sample",
        ));
    }
    let mut plain = Vec::with_capacity(samples);
    let mut raven = Vec::with_capacity(samples);
    for sample in 0..samples {
        if sample % 2 == 0 {
            plain.push(run_plain_probe(executable)?);
            raven.push(run_raven_probe(executable, module)?);
        } else {
            raven.push(run_raven_probe(executable, module)?);
            plain.push(run_plain_probe(executable)?);
        }
    }
    Ok(LoaderBenchmark {
        plain_median: median(&mut plain),
        raven_median: median(&mut raven),
        samples,
    })
}

fn median(samples: &mut [std::time::Duration]) -> std::time::Duration {
    samples.sort_unstable();
    samples[samples.len() / 2]
}

fn run_raven_probe(executable: &Path, module: &Path) -> io::Result<std::time::Duration> {
    let started = std::time::Instant::now();
    match launch_ready_impl(
        executable,
        module,
        Some("--raven-probe-target"),
        &[],
        std::time::Duration::from_secs(10),
        true,
    )? {
        BootstrapOutcome::Ready => Ok(started.elapsed()),
        BootstrapOutcome::RuntimeFailed(reason) => Err(io::Error::other(reason)),
        BootstrapOutcome::TimedOut => Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "Raven loader probe did not report readiness within 10 seconds",
        )),
        BootstrapOutcome::FallbackPlain(reason) => Err(io::Error::other(reason)),
    }
}

fn run_plain_probe(executable: &Path) -> io::Result<std::time::Duration> {
    let started = std::time::Instant::now();
    let mut process = create_suspended(executable, Some("--raven-probe-plain"), &[])?;
    if unsafe { ResumeThread(process.thread) } == Dword::MAX {
        let error = io::Error::last_os_error();
        terminate_and_close(&mut process, 0xE000_0001);
        return Err(error);
    }
    unsafe { CloseHandle(process.thread) };
    process.thread = null_mut();
    match unsafe { WaitForSingleObject(process.process, 10_000) } {
        WAIT_OBJECT_0 => {
            let mut exit_code = Dword::MAX;
            if unsafe { GetExitCodeProcess(process.process, &mut exit_code) } == 0 {
                let error = io::Error::last_os_error();
                close_process_info(&mut process);
                return Err(error);
            }
            if exit_code != 0 {
                close_process_info(&mut process);
                return Err(io::Error::other("plain Raven probe failed"));
            }
        }
        WAIT_TIMEOUT => {
            unsafe { TerminateProcess(process.process, 0xE000_0002) };
            close_process_info(&mut process);
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "plain Raven probe did not exit within 10 seconds",
            ));
        }
        WAIT_FAILED => {
            let error = io::Error::last_os_error();
            close_process_info(&mut process);
            return Err(error);
        }
        _ => {
            close_process_info(&mut process);
            return Err(io::Error::other("unexpected plain probe wait result"));
        }
    }
    close_process_info(&mut process);
    Ok(started.elapsed())
}

/// Starts Phoenix suspended, queues Raven's loader, and waits for the in-process
/// runtime to report that initialization completed or failed.
pub fn launch_with_module_ready(
    executable: &Path,
    module: &Path,
    arguments: &[std::ffi::OsString],
    timeout: std::time::Duration,
) -> io::Result<BootstrapOutcome> {
    launch_ready_impl(executable, module, None, arguments, timeout, false)
}

fn launch_ready_impl(
    executable: &Path,
    module: &Path,
    probe_argument: Option<&str>,
    arguments: &[std::ffi::OsString],
    timeout: std::time::Duration,
    require_process_exit: bool,
) -> io::Result<BootstrapOutcome> {
    let mut process = create_suspended(executable, probe_argument, arguments)?;
    let ready_name = event_name(process.process_id, "ready");
    let failed_name = event_name(process.process_id, "failed");
    let ready = unsafe { CreateEventW(null_mut(), 1, 0, ready_name.as_ptr()) };
    if ready.is_null() {
        terminate_and_close(&mut process, 0xE000_0001);
        return Err(io::Error::last_os_error());
    }
    let failed = unsafe { CreateEventW(null_mut(), 1, 0, failed_name.as_ptr()) };
    if failed.is_null() {
        let error = io::Error::last_os_error();
        unsafe { CloseHandle(ready) };
        terminate_and_close(&mut process, 0xE000_0001);
        return Err(error);
    }

    if let Err(error) = unsafe { queue_load(process.process, process.thread, module) } {
        let resumed = unsafe { ResumeThread(process.thread) } != Dword::MAX;
        if resumed {
            close_process_info(&mut process);
        } else {
            terminate_and_close(&mut process, 0xE000_0001);
        }
        close_readiness_handles(ready, failed);
        if !resumed {
            return Err(error);
        }
        return Ok(BootstrapOutcome::FallbackPlain(error.to_string()));
    }

    if unsafe { ResumeThread(process.thread) } == Dword::MAX {
        let error = io::Error::last_os_error();
        unsafe {
            CloseHandle(ready);
            CloseHandle(failed);
        }
        terminate_and_close(&mut process, 0xE000_0001);
        return Err(error);
    }
    unsafe { CloseHandle(process.thread) };
    process.thread = null_mut();

    let handles = [ready, failed, process.process];
    let wait_ms = timeout.as_millis().min(Dword::MAX as u128 - 1) as Dword;
    let result = unsafe { WaitForMultipleObjects(3, handles.as_ptr(), 0, wait_ms) };
    let outcome = match result {
        WAIT_OBJECT_0 => Ok(BootstrapOutcome::Ready),
        value if value == WAIT_OBJECT_0 + 1 => Ok(BootstrapOutcome::RuntimeFailed(
            "Raven reported that runtime initialization failed; see Raven's startup log".to_owned(),
        )),
        value if value == WAIT_OBJECT_0 + 2 => Ok(BootstrapOutcome::RuntimeFailed(
            "Phoenix exited before Raven reported initialization".to_owned(),
        )),
        WAIT_TIMEOUT => Ok(BootstrapOutcome::TimedOut),
        WAIT_FAILED => Ok(BootstrapOutcome::RuntimeFailed(format!(
            "could not wait for Raven initialization: {}",
            io::Error::last_os_error()
        ))),
        _ => Err(io::Error::other("unexpected Raven readiness wait result")),
    };
    if require_process_exit && matches!(&outcome, Ok(BootstrapOutcome::Ready)) {
        match unsafe { WaitForSingleObject(process.process, 10_000) } {
            WAIT_OBJECT_0 => {
                let mut exit_code = Dword::MAX;
                if unsafe { GetExitCodeProcess(process.process, &mut exit_code) } == 0 {
                    close_readiness_handles(ready, failed);
                    close_process_info(&mut process);
                    return Err(io::Error::last_os_error());
                }
                if exit_code != 0 {
                    close_readiness_handles(ready, failed);
                    close_process_info(&mut process);
                    return Err(io::Error::other("Raven loader probe failed"));
                }
            }
            WAIT_TIMEOUT => {
                unsafe { TerminateProcess(process.process, 0xE000_0002) };
                close_readiness_handles(ready, failed);
                close_process_info(&mut process);
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "Raven loader probe did not exit after reporting readiness",
                ));
            }
            WAIT_FAILED => {
                let error = io::Error::last_os_error();
                close_readiness_handles(ready, failed);
                close_process_info(&mut process);
                return Err(error);
            }
            _ => {}
        }
    }
    close_readiness_handles(ready, failed);
    close_process_info(&mut process);
    outcome
}

struct CreatedProcess {
    process: Handle,
    thread: Handle,
    process_id: Dword,
}

fn create_suspended(
    executable: &Path,
    probe_argument: Option<&str>,
    arguments: &[std::ffi::OsString],
) -> io::Result<CreatedProcess> {
    let mut command_line = Vec::new();
    append_quoted_argument(&mut command_line, executable.as_os_str());
    if let Some(probe_argument) = probe_argument {
        command_line.push(b' ' as u16);
        append_quoted_argument(&mut command_line, OsStr::new(probe_argument));
    }
    for argument in arguments {
        command_line.push(b' ' as u16);
        append_quoted_argument(&mut command_line, argument);
    }
    command_line.push(0);
    let working_directory = wide(executable.parent().unwrap_or(Path::new(".")).as_os_str());
    let mut startup = StartupInfo {
        cb: std::mem::size_of::<StartupInfo>() as Dword,
        reserved: null_mut(),
        desktop: null_mut(),
        title: null_mut(),
        x: 0,
        y: 0,
        x_size: 0,
        y_size: 0,
        x_chars: 0,
        y_chars: 0,
        fill: 0,
        flags: 0,
        show_window: 0,
        reserved_size: 0,
        reserved2: null_mut(),
        stdin: null_mut(),
        stdout: null_mut(),
        stderr: null_mut(),
    };
    let mut process_info = ProcessInfo {
        process: null_mut(),
        thread: null_mut(),
        process_id: 0,
        thread_id: 0,
    };
    let created = unsafe {
        CreateProcessW(
            wide(executable.as_os_str()).as_ptr(),
            command_line.as_mut_ptr(),
            null_mut(),
            null_mut(),
            0,
            CREATE_SUSPENDED,
            null_mut(),
            working_directory.as_ptr(),
            &mut startup,
            &mut process_info,
        )
    };
    if created == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(CreatedProcess {
        process: process_info.process,
        thread: process_info.thread,
        process_id: process_info.process_id,
    })
}

fn event_name(process_id: Dword, status: &str) -> Vec<u16> {
    format!("Local\\RavenBootstrap-{process_id}-{status}")
        .encode_utf16()
        .chain(Some(0))
        .collect()
}

fn close_process_info(process: &mut CreatedProcess) {
    unsafe {
        if !process.thread.is_null() {
            CloseHandle(process.thread);
            process.thread = null_mut();
        }
        if !process.process.is_null() {
            CloseHandle(process.process);
            process.process = null_mut();
        }
    }
}

fn close_readiness_handles(ready: Handle, failed: Handle) {
    unsafe {
        CloseHandle(ready);
        CloseHandle(failed);
    }
}

fn terminate_and_close(process: &mut CreatedProcess, exit_code: Dword) {
    unsafe { TerminateProcess(process.process, exit_code) };
    close_process_info(process);
}

/// Exercises the Raven DLL against a disposable Raven process, not Discord.
pub fn smoke_test_module(executable: &Path, module: &Path) -> io::Result<()> {
    run_raven_probe(executable, module).map(|_| ())
}

fn launch_impl(
    executable: &Path,
    module: &Path,
    probe_argument: Option<&str>,
    arguments: &[std::ffi::OsString],
) -> io::Result<()> {
    let mut command_line = Vec::new();
    append_quoted_argument(&mut command_line, executable.as_os_str());
    if let Some(argument) = probe_argument {
        command_line.push(b' ' as u16);
        append_quoted_argument(&mut command_line, OsStr::new(argument));
    }
    for argument in arguments {
        command_line.push(b' ' as u16);
        append_quoted_argument(&mut command_line, argument);
    }
    command_line.push(0);
    let working_directory = wide(executable.parent().unwrap_or(Path::new(".")).as_os_str());
    let mut startup = StartupInfo {
        cb: std::mem::size_of::<StartupInfo>() as Dword,
        reserved: null_mut(),
        desktop: null_mut(),
        title: null_mut(),
        x: 0,
        y: 0,
        x_size: 0,
        y_size: 0,
        x_chars: 0,
        y_chars: 0,
        fill: 0,
        flags: 0,
        show_window: 0,
        reserved_size: 0,
        reserved2: null_mut(),
        stdin: null_mut(),
        stdout: null_mut(),
        stderr: null_mut(),
    };
    let mut process_info = ProcessInfo {
        process: null_mut(),
        thread: null_mut(),
        process_id: 0,
        thread_id: 0,
    };
    let created = unsafe {
        CreateProcessW(
            wide(executable.as_os_str()).as_ptr(),
            command_line.as_mut_ptr(),
            null_mut(),
            null_mut(),
            0,
            CREATE_SUSPENDED,
            null_mut(),
            working_directory.as_ptr(),
            &mut startup,
            &mut process_info,
        )
    };
    if created == 0 {
        return Err(io::Error::last_os_error());
    }

    let queued = unsafe { queue_load(process_info.process, process_info.thread, module) };
    if let Err(error) = queued {
        if probe_argument.is_some() {
            unsafe { TerminateProcess(process_info.process, 0xE000_0001) };
        } else {
            // Let Phoenix start without Raven if the native bootstrap cannot
            // be queued, instead of leaving a suspended process behind.
            let resumed = unsafe { ResumeThread(process_info.thread) };
            if resumed == Dword::MAX {
                unsafe { TerminateProcess(process_info.process, 0xE000_0001) };
            }
        }
        unsafe {
            CloseHandle(process_info.thread);
            CloseHandle(process_info.process);
        }
        return Err(error);
    }

    if unsafe { ResumeThread(process_info.thread) } == Dword::MAX {
        let error = io::Error::last_os_error();
        unsafe {
            TerminateProcess(process_info.process, 0xE000_0001);
            CloseHandle(process_info.thread);
            CloseHandle(process_info.process);
        }
        return Err(error);
    }

    if probe_argument.is_some() {
        let wait = unsafe { WaitForSingleObject(process_info.process, 10_000) };
        if wait == WAIT_TIMEOUT {
            unsafe {
                TerminateProcess(process_info.process, 0xE000_0002);
                CloseHandle(process_info.thread);
                CloseHandle(process_info.process);
            }
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "Raven probe did not exit within 10 seconds",
            ));
        }
        let mut exit_code = Dword::MAX;
        let ok = wait == WAIT_OBJECT_0
            && unsafe { GetExitCodeProcess(process_info.process, &mut exit_code) } != 0
            && exit_code == 0;
        unsafe {
            CloseHandle(process_info.thread);
            CloseHandle(process_info.process);
        }
        if !ok {
            return Err(io::Error::other("Raven probe process failed"));
        }
    } else {
        unsafe {
            CloseHandle(process_info.thread);
            CloseHandle(process_info.process);
        }
    }
    Ok(())
}

fn append_quoted_argument(command_line: &mut Vec<u16>, argument: &OsStr) {
    command_line.push(b'"' as u16);
    let mut backslashes = 0;
    for unit in argument.encode_wide() {
        if unit == b'\\' as u16 {
            backslashes += 1;
        } else if unit == b'"' as u16 {
            command_line.extend(std::iter::repeat_n(b'\\' as u16, backslashes * 2 + 1));
            command_line.push(unit);
            backslashes = 0;
        } else {
            command_line.extend(std::iter::repeat_n(b'\\' as u16, backslashes));
            command_line.push(unit);
            backslashes = 0;
        }
    }
    command_line.extend(std::iter::repeat_n(b'\\' as u16, backslashes * 2));
    command_line.push(b'"' as u16);
}

unsafe fn queue_load(process: Handle, thread: Handle, module: &Path) -> io::Result<()> {
    let path = wide(module.as_os_str());
    let bytes = path.len() * std::mem::size_of::<u16>();
    let remote = unsafe {
        VirtualAllocEx(
            process,
            null_mut(),
            bytes,
            MEM_COMMIT_RESERVE,
            PAGE_READWRITE,
        )
    };
    if remote.is_null() {
        return Err(io::Error::last_os_error());
    }

    let mut written = 0;
    let copied =
        unsafe { WriteProcessMemory(process, remote, path.as_ptr().cast(), bytes, &mut written) }
            != 0
            && written == bytes;
    if !copied {
        let error = io::Error::last_os_error();
        unsafe { VirtualFreeEx(process, remote, 0, MEM_RELEASE) };
        return Err(io::Error::new(
            error.kind(),
            format!("could not copy Raven DLL path ({written}/{bytes} bytes): {error}"),
        ));
    }

    let kernel32 = wide(OsStr::new("kernel32.dll"));
    let module_handle = unsafe { GetModuleHandleW(kernel32.as_ptr()) };
    if module_handle.is_null() {
        unsafe { VirtualFreeEx(process, remote, 0, MEM_RELEASE) };
        return Err(io::Error::last_os_error());
    }
    let load_library = unsafe { GetProcAddress(module_handle, c"LoadLibraryW".as_ptr().cast()) };
    if load_library.is_null() {
        unsafe { VirtualFreeEx(process, remote, 0, MEM_RELEASE) };
        return Err(io::Error::last_os_error());
    }
    if unsafe { QueueUserAPC(load_library, thread, remote as usize) } == 0 {
        let error = io::Error::last_os_error();
        unsafe { VirtualFreeEx(process, remote, 0, MEM_RELEASE) };
        return Err(error);
    }
    // The small path buffer stays allocated until Phoenix exits. Windows
    // invokes the APC before the main entry point, and freeing it from the
    // launcher earlier would race the target's loader.
    Ok(())
}

/// Rejects architecture mismatches before Raven starts the client.
pub fn verify_x64_pe(path: &Path) -> io::Result<()> {
    let mut file = std::fs::File::open(path)?;
    file.seek(SeekFrom::Start(0x3c))?;
    let mut offset = [0u8; 4];
    file.read_exact(&mut offset)?;
    let pe_offset = u32::from_le_bytes(offset) as u64;
    file.seek(SeekFrom::Start(pe_offset))?;
    let mut header = [0u8; 6];
    file.read_exact(&mut header)?;
    if &header[..4] != b"PE\0\0" || u16::from_le_bytes([header[4], header[5]]) != 0x8664 {
        return Err(io::Error::other(
            "Phoenix executable is not a valid x86-64 Windows PE image",
        ));
    }
    Ok(())
}

/// Whether the current process mapped Raven's in-process module.
pub fn loader_module_loaded() -> bool {
    let name = wide(OsStr::new("raven_loader.dll"));
    // SAFETY: the name is a valid NUL-terminated UTF-16 string.
    !unsafe { GetModuleHandleW(name.as_ptr()) }.is_null()
}

fn wide(value: &OsStr) -> Vec<u16> {
    value.encode_wide().chain(Some(0)).collect()
}
