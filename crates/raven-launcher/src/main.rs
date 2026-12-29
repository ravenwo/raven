use std::{
    env,
    ffi::OsString,
    fs,
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};

#[path = "../../raven-runtime-desktop/src/compat/channel.rs"]
mod channel;

use channel::{CHANNELS as CHANNEL_ROOTS, STANDALONE as STANDALONE_ROOT};

/// Any Phoenix build version works: Raven finds what it needs by pattern
/// scanning, so a new Discord build needs no allowlist entry. Only a dotted
/// numeric version of 2 to 4 parts, not all zero, is a Phoenix build.
fn valid_build_version(value: &str) -> bool {
    let parts = value.split('.').collect::<Vec<_>>();
    (2..=4).contains(&parts.len())
        && parts.iter().all(|part| {
            !part.is_empty()
                && part.bytes().all(|byte| byte.is_ascii_digit())
                && part.parse::<u32>().is_ok()
        })
        && parts
            .iter()
            .any(|part| part.parse::<u32>().is_ok_and(|number| number != 0))
}

mod embedded_payload {
    include!(concat!(env!("OUT_DIR"), "/installer_payload.rs"));
}

#[link(name = "version")]
unsafe extern "system" {
    fn GetFileVersionInfoSizeW(path: *const u16, handle: *mut u32) -> u32;
    fn GetFileVersionInfoW(path: *const u16, handle: u32, size: u32, data: *mut u8) -> i32;
    fn VerQueryValueW(
        data: *const u8,
        key: *const u16,
        value: *mut *mut u8,
        length: *mut u32,
    ) -> i32;
}

fn main() {
    #[cfg(feature = "bootstrap")]
    if is_bootstrap_process() {
        let args = env::args().skip(1).collect::<Vec<_>>();
        if let Err(error) = run_bootstrap(&args) {
            write_bootstrap_log(&error);
            std::process::exit(1);
        }
        return;
    }

    #[cfg(feature = "installer")]
    if is_installer_process() {
        run_installer();
        return;
    }

    match run() {
        Ok(()) => {}
        Err(error) => {
            eprintln!("Raven: {error}");
            std::process::exit(1);
        }
    }
}

#[cfg(feature = "installer")]
fn run_installer() {
    let args = env::args().skip(1).collect::<Vec<_>>();
    if args
        .iter()
        .any(|argument| argument == "--help" || argument == "-h")
    {
        installer_window::show_status(
            "Raven Installer\n\nRun this installer to install, update, or repair Raven. Choose Uninstall Raven to remove it.",
        );
        return;
    }

    let choice = if args.iter().any(|argument| argument == "--uninstall") {
        installer_window::UNINSTALL
    } else if args.is_empty()
        || args.iter().any(|argument| {
            argument == "--install" || argument == "--update" || argument == "--repair"
        })
    {
        if args.is_empty() {
            installer_window::show()
        } else {
            installer_window::INSTALL
        }
    } else {
        installer_window::show_status(
            "Run RavenInstaller.exe without arguments to choose Install/Update or Uninstall.",
        );
        return;
    };

    let message = match choice {
        installer_window::INSTALL => install_and_start_phoenix(),
        installer_window::UNINSTALL => uninstall_from_installer(),
        _ => return,
    };
    match (choice, message) {
        (installer_window::INSTALL, Ok(_)) => {}
        (_, Ok(message)) | (_, Err(message)) => installer_window::show_status(&message),
    }
}

#[cfg(feature = "installer")]
fn install_and_start_phoenix() -> Result<String, String> {
    let install = find_phoenix_install()?;
    raven_core::windows::verify_x64_pe(&install.executable)
        .map_err(|error| format!("Phoenix architecture is not supported: {error}"))?;
    install_raven_for(&install)?;
    match raven_core::windows::close_running_phoenix(&install.executable) {
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {
            return Ok("Raven was installed. Phoenix is still open; close it and launch it again from a Raven-enabled shortcut.".to_owned());
        }
        Err(error) => {
            return Err(format!(
                "Raven was installed, but Phoenix could not be restarted: {error}"
            ));
        }
    }

    let local = env::var_os("LOCALAPPDATA")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| "LOCALAPPDATA is not set".to_owned())?;
    let root = local.join("Raven");
    let launcher = installed_launcher(&root)
        .filter(|path| path.is_file())
        .ok_or_else(|| "Raven was installed, but its hidden bootstrap is missing".to_owned())?;
    let mut bootstrap = Command::new(&launcher).spawn().map_err(|error| {
        format!("Raven was installed, but Phoenix could not be started: {error}")
    })?;
    let started = std::time::Instant::now();
    loop {
        if let Some(status) = bootstrap
            .try_wait()
            .map_err(|error| format!("could not check Raven bootstrap startup: {error}"))?
        {
            if status.success() {
                return Ok(
                    "Raven is installed and loaded. Discord Phoenix has restarted.".to_owned(),
                );
            }
            return Err("Raven was installed, but its loader did not initialize inside Phoenix. Check %LOCALAPPDATA%\\Raven\\logs\\startup.log.".to_owned());
        }
        if started.elapsed() >= std::time::Duration::from_secs(70) {
            let _ = bootstrap.kill();
            let _ = bootstrap.wait();
            return Err("Raven was installed, but Phoenix startup did not finish within 70 seconds. Check %LOCALAPPDATA%\\Raven\\logs\\startup.log.".to_owned());
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

#[cfg(feature = "installer")]
fn uninstall_from_installer() -> Result<String, String> {
    if let Ok(phoenix) = find_newest_phoenix() {
        match raven_core::windows::close_running_phoenix(&phoenix) {
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {
                return Ok(
                    "Uninstall was cancelled. Phoenix is still open and Raven remains installed."
                        .to_owned(),
                );
            }
            Err(error) => {
                return Err(format!(
                    "Raven could not close Phoenix before uninstalling: {error}"
                ));
            }
        }
    }
    uninstall_raven()?;
    Ok("Raven was uninstalled. Phoenix and its plugin data were preserved.".to_owned())
}

// The binary target decides the role, not the file name. Browsers save a
// second download as "RavenInstaller (1).exe"; a renamed copy must still open
// the installer window.
#[cfg(feature = "installer")]
fn is_installer_binary(bin_name: &str) -> bool {
    bin_name == "RavenInstaller"
}

#[cfg(feature = "installer")]
fn is_installer_process() -> bool {
    is_installer_binary(env!("CARGO_BIN_NAME"))
}

#[cfg(feature = "bootstrap")]
fn is_bootstrap_binary(bin_name: &str) -> bool {
    bin_name == "RavenBootstrap"
}

#[cfg(feature = "bootstrap")]
fn is_bootstrap_process() -> bool {
    is_bootstrap_binary(env!("CARGO_BIN_NAME"))
}

#[cfg(feature = "installer")]
mod installer_window {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use windows_sys::Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        Graphics::Gdi::{COLOR_WINDOW, HBRUSH},
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::{
            BS_DEFPUSHBUTTON, BS_PUSHBUTTON, CW_USEDEFAULT, CreateWindowExW, DefWindowProcW,
            DestroyWindow, DispatchMessageW, GetMessageW, MSG, PostQuitMessage, RegisterClassW,
            SW_SHOW, ShowWindow, TranslateMessage, UnregisterClassW, WM_CLOSE, WM_COMMAND,
            WM_DESTROY, WNDCLASSW, WS_CAPTION, WS_CHILD, WS_OVERLAPPED, WS_SYSMENU, WS_VISIBLE,
        },
    };

    pub const INSTALL: usize = 1;
    pub const UNINSTALL: usize = 2;
    const CANCEL: usize = 0;
    const CLASS: &str = "RavenInstallerWindow";
    static CHOICE: AtomicUsize = AtomicUsize::new(CANCEL);

    pub fn show() -> usize {
        show_window(None)
    }

    pub fn show_status(message: &str) {
        show_window(Some(message));
    }

    fn show_window(status: Option<&str>) -> usize {
        CHOICE.store(CANCEL, Ordering::Relaxed);
        let class_name = wide(CLASS);
        let title = wide("Raven Installer");
        let instance = unsafe { GetModuleHandleW(std::ptr::null()) };
        if instance.is_null() {
            return CANCEL;
        }
        let class = WNDCLASSW {
            style: 0,
            lpfnWndProc: Some(window_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: instance,
            hIcon: std::ptr::null_mut(),
            hCursor: std::ptr::null_mut(),
            hbrBackground: (COLOR_WINDOW + 1) as usize as HBRUSH,
            lpszMenuName: std::ptr::null(),
            lpszClassName: class_name.as_ptr(),
        };
        if unsafe { RegisterClassW(&class) } == 0 {
            return CANCEL;
        }

        let window = unsafe {
            CreateWindowExW(
                0,
                class_name.as_ptr(),
                title.as_ptr(),
                WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_VISIBLE,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                560,
                if status.is_some() { 250 } else { 220 },
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                instance,
                std::ptr::null(),
            )
        };
        if window.is_null() {
            unsafe { UnregisterClassW(class_name.as_ptr(), instance) };
            return CANCEL;
        }

        let (body_text, buttons) = match status {
            Some(message) => (message, vec![("Close", 3, 410, 182, 110)]),
            None => (
                "Install or update Raven for Discord Phoenix. Raven loads when Phoenix starts.\n\nUninstall restores your saved Phoenix shortcuts and keeps Phoenix data.",
                vec![
                    ("Install / Update Raven", INSTALL, 20, 122, 165),
                    ("Uninstall Raven", UNINSTALL, 195, 122, 165),
                    ("Cancel", 3, 370, 122, 150),
                ],
            ),
        };
        let body = wide(body_text);
        let static_class = wide("STATIC");
        let button_class = wide("BUTTON");
        let children = unsafe {
            let mut children = vec![CreateWindowExW(
                0,
                static_class.as_ptr(),
                body.as_ptr(),
                WS_CHILD | WS_VISIBLE,
                24,
                24,
                500,
                if status.is_some() { 140 } else { 70 },
                window,
                std::ptr::null_mut(),
                instance,
                std::ptr::null(),
            )];
            for (label, id, x, y, width) in buttons {
                let text = wide(label);
                let style = WS_CHILD
                    | WS_VISIBLE
                    | if id == INSTALL {
                        BS_DEFPUSHBUTTON as u32
                    } else {
                        BS_PUSHBUTTON as u32
                    };
                children.push(CreateWindowExW(
                    0,
                    button_class.as_ptr(),
                    text.as_ptr(),
                    style,
                    x,
                    y,
                    width,
                    34,
                    window,
                    id as *mut std::ffi::c_void,
                    instance,
                    std::ptr::null(),
                ));
            }
            children
        };
        if children.iter().any(|child| child.is_null()) {
            unsafe {
                DestroyWindow(window);
                UnregisterClassW(class_name.as_ptr(), instance);
            }
            return CANCEL;
        }

        unsafe { ShowWindow(window, SW_SHOW) };
        let mut message: MSG = unsafe { std::mem::zeroed() };
        loop {
            let next = unsafe { GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) };
            if next <= 0 {
                break;
            }
            unsafe {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        unsafe { UnregisterClassW(class_name.as_ptr(), instance) };
        CHOICE.load(Ordering::Relaxed)
    }

    unsafe extern "system" fn window_proc(
        window: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match message {
            WM_COMMAND => {
                let id = wparam & 0xffff;
                if id == INSTALL || id == UNINSTALL || id == 3 {
                    CHOICE.store(if id == 3 { CANCEL } else { id }, Ordering::Relaxed);
                    unsafe { DestroyWindow(window) };
                    return 0;
                }
            }
            WM_CLOSE => {
                CHOICE.store(CANCEL, Ordering::Relaxed);
                unsafe { DestroyWindow(window) };
                return 0;
            }
            WM_DESTROY => {
                unsafe { PostQuitMessage(0) };
                return 0;
            }
            _ => {}
        }
        unsafe { DefWindowProcW(window, message, wparam, lparam) }
    }

    fn wide(value: &str) -> Vec<u16> {
        value.encode_utf16().chain([0]).collect()
    }
}

fn run() -> Result<(), String> {
    let mut args = env::args().skip(1).collect::<Vec<_>>();
    let separator = args.iter().position(|argument| argument == "--");
    let phoenix_args = env::args_os()
        .skip(1)
        .skip(separator.map_or(args.len(), |index| index + 1))
        .collect::<Vec<_>>();
    if let Some(separator) = separator {
        args.truncate(separator);
    }
    if args.first().is_some_and(|argument| argument == "plugins") {
        return run_plugin_command(&args[1..]);
    }
    if args.iter().any(|arg| arg == "--raven-probe-target") {
        if !raven_core::windows::loader_module_loaded() {
            return Err("Raven's native module was not loaded into the probe process".to_owned());
        }
        return Ok(());
    }
    if args.iter().any(|arg| arg == "--raven-probe-plain") {
        return Ok(());
    }
    if args.iter().any(|arg| arg == "--self-test-loader") {
        let executable = env::current_exe()
            .map_err(|error| format!("could not locate Raven launcher: {error}"))?;
        let module = executable.with_file_name("raven_loader.dll");
        if !module.is_file() {
            return Err(format!(
                "Raven native module is missing: {}",
                module.display()
            ));
        }
        raven_core::windows::verify_x64_pe(&module)
            .map_err(|error| format!("invalid Raven native module: {error}"))?;
        let benchmark = raven_core::windows::benchmark_module(&executable, &module, 5)
            .map_err(|error| format!("Raven loader benchmark failed: {error}"))?;
        let extra = benchmark
            .raven_median
            .saturating_sub(benchmark.plain_median);
        println!(
            "Raven probe verified the DLL inside the target process. Plain median: {} ms; Raven median: {} ms; measured loader overhead: {} ms ({} paired samples).",
            benchmark.plain_median.as_micros() as f64 / 1_000.0,
            benchmark.raven_median.as_micros() as f64 / 1_000.0,
            extra.as_micros() as f64 / 1_000.0,
            benchmark.samples,
        );
        return Ok(());
    }
    let plain = args.iter().any(|arg| arg == "--plain");
    let check_only = args.iter().any(|arg| arg == "--check");
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        println!(
            "Raven for Discord Phoenix\n\nUsage: RavenInstaller.exe [--install]\n       raven [--check] [--plain] [--self-test-loader] [--uninstall]\n       raven plugins [list|enable <id>|disable <id>]\n  --install          Install Raven and add its Phoenix Start menu shortcut\n  --uninstall        Remove Raven and its shortcuts; preserve Phoenix data\n  --check            Inspect the newest installed Phoenix build without starting it\n  --plain            Start Phoenix without Raven's native module\n  --self-test-loader Test Raven's injector against a temporary Raven process\n  plugins            View and save local plugin preferences"
        );
        return Ok(());
    }
    if args.iter().any(|arg| arg == "--uninstall") {
        return uninstall_raven();
    }
    if args.iter().any(|arg| arg == "--install") {
        return install_raven();
    }

    if plain && !check_only {
        let executable = find_newest_phoenix()?;
        println!("Starting Phoenix without Raven: {}", executable.display());
        start_plain(&executable, &phoenix_args)?;
        return Ok(());
    }

    let install = match find_phoenix_install() {
        Ok(install) => install,
        Err(error) if is_managed_launcher() && !check_only => {
            let executable = find_newest_phoenix()?;
            let build = windows_file_version(&executable).unwrap_or_else(|_| "unknown".to_owned());
            if !raven_core::windows::confirm_plain_launch(&build) {
                return Ok(());
            }
            eprintln!("{error}\nStarting Phoenix without Raven.");
            start_plain(&executable, &phoenix_args)?;
            return Ok(());
        }
        Err(error) => return Err(error),
    };
    #[cfg(windows)]
    raven_core::windows::verify_x64_pe(&install.executable)
        .map_err(|error| format!("unsupported Phoenix architecture: {error}"))?;
    println!(
        "Phoenix build {}: {}",
        install.build,
        install.executable.display()
    );
    if check_only {
        return Ok(());
    }

    #[cfg(windows)]
    {
        set_phoenix_launcher_environment(&install.executable)?;
        let home = raven_home(&install.executable)?;
        if env::var_os("RAVEN_HOME").is_none() {
            // The runtime, launcher commands, and staged module bundle share
            // Phoenix's Raven data folder.
            unsafe { env::set_var("RAVEN_HOME", &home) };
        }
        let dll = env::current_exe()
            .map_err(|error| format!("could not locate Raven launcher: {error}"))?
            .with_file_name("raven_loader.dll");
        if !dll.is_file() {
            return Err(format!(
                "Raven's native module is missing at {}. Build the workspace first, or run with --plain.",
                dll.display()
            ));
        }
        raven_core::windows::verify_x64_pe(&dll)
            .map_err(|error| format!("invalid Raven native module: {error}"))?;
        install_plugin_bundle(&home)?;
        if raven_core::windows::close_running_phoenix(&install.executable)
            .map_err(|error| format!("could not restart Phoenix for Raven: {error}"))?
        {
            println!("Closed the existing Phoenix session after confirmation.");
        }
        raven_core::windows::launch_with_module_args(&install.executable, &dll, &phoenix_args)
            .map_err(|error| {
                format!("Raven injection failed; Phoenix was started without Raven: {error}")
            })?;
        println!("Raven bootstrap queued before Phoenix startup.");
        return Ok(());
    }

    #[cfg(not(windows))]
    Err("the native Phoenix loader currently targets Windows x86-64".to_owned())
}

fn start_plain(executable: &Path, arguments: &[OsString]) -> Result<(), String> {
    let launcher = phoenix_launcher_path(executable)?;
    let mut command = Command::new(&launcher);
    command
        .args(arguments)
        .current_dir(launcher.parent().unwrap_or(Path::new(".")));
    if launcher != executable {
        command.env("DISCORD_LAUNCHER_PATH", &launcher);
    }
    command.spawn().map(|_| ()).map_err(|error| {
        format!("could not start Discord through its Phoenix-aware launcher: {error}")
    })
}

/// Discord's root `Discord.exe`, which hands off to a `phoenix-<version>`
/// build, or the executable itself for the standalone Discord Phoenix app.
fn phoenix_launcher_path(executable: &Path) -> Result<PathBuf, String> {
    let root = executable
        .parent()
        .and_then(Path::parent)
        .ok_or_else(|| "Phoenix executable is outside a Discord installation".to_owned())?;
    let launcher = root.join("Discord.exe");
    if launcher.is_file() {
        return Ok(launcher);
    }
    if executable.is_file() {
        return Ok(executable.to_owned());
    }
    Err(format!(
        "Discord's root launcher is missing at {}",
        launcher.display()
    ))
}

fn set_phoenix_launcher_environment(executable: &Path) -> Result<(), String> {
    let launcher = phoenix_launcher_path(executable)?;
    if launcher != executable {
        unsafe { env::set_var("DISCORD_LAUNCHER_PATH", launcher) };
    }
    Ok(())
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut std::ffi::c_void;
    fn WaitForSingleObject(handle: *mut std::ffi::c_void, millis: u32) -> u32;
    fn CloseHandle(handle: *mut std::ffi::c_void) -> i32;
}

#[cfg(feature = "bootstrap")]
fn wait_for_pid_exit(pid: u32) {
    const SYNCHRONIZE: u32 = 0x0010_0000;
    // SAFETY: valid process ID from `--wait-pid`, handle closed before return.
    let handle = unsafe { OpenProcess(SYNCHRONIZE, 0, pid) };
    if handle.is_null() {
        return;
    }
    // SAFETY: `handle` is a valid SYNCHRONIZE process handle.
    unsafe {
        WaitForSingleObject(handle, 10_000);
        CloseHandle(handle);
    }
}

#[cfg(feature = "bootstrap")]
fn run_bootstrap(args: &[String]) -> Result<(), String> {
    let started = std::time::Instant::now();
    if let Some(pid) = args
        .windows(2)
        .find(|pair| pair[0] == "--wait-pid")
        .and_then(|pair| pair[1].parse::<u32>().ok())
    {
        wait_for_pid_exit(pid);
    }
    let plain_launch = args.iter().any(|argument| argument == "--plain");
    let phoenix_args = env::args_os()
        .skip(1)
        .skip(
            args.iter()
                .position(|argument| argument == "--")
                .map_or(args.len(), |i| i + 1),
        )
        .collect::<Vec<_>>();
    let install = match find_phoenix_install() {
        Ok(install) => install,
        Err(error) => {
            let phoenix = find_newest_phoenix()?;
            write_bootstrap_log(&format!("Raven skipped injection: {error}"));
            start_plain(&phoenix, &phoenix_args)?;
            return Err(format!("Raven skipped injection: {error}"));
        }
    };
    set_phoenix_launcher_environment(&install.executable)?;
    if plain_launch {
        let local = env::var_os("LOCALAPPDATA")
            .filter(|path| !path.is_empty())
            .map(PathBuf::from)
            .ok_or_else(|| "LOCALAPPDATA is not set".to_owned())?;
        let root = local.join("Raven");
        if !root.join("install.conf").is_file() {
            return Err(
                "Raven's managed installation is missing; cannot reset Phoenix launch state safely"
                    .to_owned(),
            );
        }
        configure_phoenix_distribution(&root, &install.executable)?;
        write_bootstrap_log(
            "Starting Discord Phoenix without Raven after clearing the stale fallback handoff.",
        );
        return start_plain(&install.executable, &phoenix_args);
    }
    let executable =
        env::current_exe().map_err(|error| format!("could not locate Raven bootstrap: {error}"))?;
    unsafe { env::set_var("RAVEN_RESTART_EXE", &executable) };
    let loader = executable.with_file_name("raven_loader.dll");
    if !loader.is_file() {
        write_bootstrap_log("Raven loader is missing; starting Phoenix without Raven.");
        start_plain(&install.executable, &phoenix_args)?;
        return Err("Raven loader is missing; Phoenix started without Raven.".to_owned());
    }
    if let Err(error) = raven_core::windows::verify_x64_pe(&loader) {
        write_bootstrap_log(&format!(
            "Raven loader failed its architecture check: {error}"
        ));
        start_plain(&install.executable, &phoenix_args)?;
        return Err(format!(
            "Raven loader failed its architecture check: {error}"
        ));
    }

    let home = raven_home(&install.executable)?;
    if env::var_os("RAVEN_HOME").is_none() {
        // The injected runtime reads the same plugin settings and storage.
        unsafe { env::set_var("RAVEN_HOME", &home) };
    }

    if raven_core::windows::phoenix_is_running(&install.executable)
        .map_err(|error| format!("could not inspect running Phoenix processes: {error}"))?
    {
        write_bootstrap_log(
            "Phoenix was already running; forwarded the normal shortcut request without starting a second Raven runtime.",
        );
        start_plain(&install.executable, &phoenix_args)?;
        return Err("Phoenix was already running, so Raven could not load into it.".to_owned());
    }

    let outcome = match raven_core::windows::launch_with_module_ready(
        &install.executable,
        &loader,
        &phoenix_args,
        std::time::Duration::from_secs(60),
    ) {
        Ok(outcome) => outcome,
        Err(error) => {
            write_bootstrap_log(&format!(
                "Raven could not create Phoenix with its loader: {error}; starting Phoenix without Raven."
            ));
            start_plain(&install.executable, &phoenix_args)?;
            return Err(format!(
                "Raven could not create Phoenix with its loader: {error}"
            ));
        }
    };
    match outcome {
        raven_core::windows::BootstrapOutcome::Ready => {
            write_bootstrap_log(&format!(
                "Raven initialized inside Phoenix build {} in {} ms.",
                install.build,
                started.elapsed().as_millis()
            ));
        }
        raven_core::windows::BootstrapOutcome::RuntimeFailed(reason) => {
            write_bootstrap_log(&format!(
                "Phoenix started, but Raven runtime initialization failed: {reason}"
            ));
            return Err(format!(
                "Phoenix started, but Raven initialization failed: {reason}"
            ));
        }
        raven_core::windows::BootstrapOutcome::TimedOut => {
            write_bootstrap_log(
                "Phoenix started, but Raven did not report readiness within 60 seconds.",
            );
            return Err(
                "Phoenix started, but Raven did not report readiness within 60 seconds.".to_owned(),
            );
        }
        raven_core::windows::BootstrapOutcome::FallbackPlain(reason) => {
            write_bootstrap_log(&format!(
                "Raven could not load; Phoenix was resumed without Raven: {reason}"
            ));
            return Err(format!(
                "Raven could not load; Phoenix started without Raven: {reason}"
            ));
        }
    }
    Ok(())
}

#[cfg(feature = "bootstrap")]
fn write_bootstrap_log(message: &str) {
    use std::io::Write;

    let Some(root) = env::current_exe()
        .ok()
        .and_then(|exe| exe.parent()?.parent()?.parent().map(Path::to_owned))
    else {
        return;
    };
    let logs = root.join("logs");
    if fs::create_dir_all(&logs).is_err() {
        return;
    }
    let path = logs.join("startup.log");
    if fs::metadata(&path).is_ok_and(|metadata| metadata.len() > 64 * 1024) {
        let _ = fs::remove_file(&path);
    }
    let Ok(mut file) = fs::OpenOptions::new().create(true).append(true).open(path) else {
        return;
    };
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_millis());
    let _ = writeln!(file, "{timestamp} {message}");
}

fn is_managed_launcher() -> bool {
    let (Some(local), Ok(executable)) = (env::var_os("LOCALAPPDATA"), env::current_exe()) else {
        return false;
    };
    executable
        .canonicalize()
        .ok()
        .zip(PathBuf::from(local).join("Raven").canonicalize().ok())
        .is_some_and(|(executable, root)| executable.starts_with(root))
}

fn install_raven() -> Result<(), String> {
    let install = find_phoenix_install()?;
    raven_core::windows::verify_x64_pe(&install.executable)
        .map_err(|error| format!("Phoenix architecture is not supported: {error}"))?;
    install_raven_for(&install)
}

fn install_raven_for(install: &PhoenixInstall) -> Result<(), String> {
    let phoenix = &install.executable;
    let build = install.build.as_str();

    if embedded_payload::BOOTSTRAP.is_empty() || embedded_payload::LOADER.is_empty() {
        return Err(
            "Raven's installation payload is missing; use the packaged RavenInstaller.exe."
                .to_owned(),
        );
    }

    let local = env::var_os("LOCALAPPDATA")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| "LOCALAPPDATA is not set".to_owned())?;
    let root = local.join("Raven");
    if root.exists() && !root.join("install.conf").is_file() {
        return Err(format!(
            "{} already exists and is not a Raven installation; no files were changed",
            root.display()
        ));
    }
    configure_phoenix_distribution(&root, phoenix)?;
    let start_menu = env::var_os("APPDATA")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| "APPDATA is not set; Raven cannot create a Start menu shortcut".to_owned())?
        .join("Microsoft")
        .join("Windows")
        .join("Start Menu")
        .join("Programs")
        .join("Raven");
    if let Some(installed_launcher) = installed_launcher(&root) {
        if let Some(installed_dir) = installed_launcher.parent()
            && same_bytes(embedded_payload::BOOTSTRAP, &installed_launcher)
            && same_bytes(
                embedded_payload::LOADER,
                &installed_dir.join("raven_loader.dll"),
            )
            && same_embedded_plugins(installed_dir)
        {
            let home = raven_home(phoenix)?;
            sync_embedded_plugins(&home.join("plugins"), Some(&installed_dir.join("plugins")))?;
            sync_themes(
                &home.join("themes"),
                embedded_payload::THEMES,
                Some(&installed_dir.join("themes")),
            )?;
            create_shortcuts(&start_menu, &root, installed_dir, &phoenix)?;
            write_install_record(&root, build, &installed_launcher, phoenix)
                .map_err(|error| format!("could not save Raven's install record: {error}"))?;
            println!("Raven is already installed and up to date.");
            return Ok(());
        }
    }
    let versions = root.join("versions");
    fs::create_dir_all(&versions)
        .map_err(|error| format!("could not create Raven's install folder: {error}"))?;
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| format!("system clock is invalid: {error}"))?
        .as_millis();
    let version_dir = versions.join(format!("{stamp}-{}", env!("CARGO_PKG_VERSION")));
    let previous_dir = installed_launcher(&root).and_then(|path| path.parent().map(Path::to_owned));
    let previous_plugins = previous_dir.as_deref().map(|directory| directory.join("plugins"));
    let previous_themes = previous_dir.as_deref().map(|directory| directory.join("themes"));
    fs::create_dir(&version_dir)
        .map_err(|error| format!("could not create {}: {error}", version_dir.display()))?;
    let copied = (|| {
        fs::write(
            version_dir.join("RavenBootstrap.exe"),
            embedded_payload::BOOTSTRAP,
        )
        .map_err(|error| format!("could not install Raven bootstrap: {error}"))?;
        fs::write(
            version_dir.join("raven_loader.dll"),
            embedded_payload::LOADER,
        )
        .map_err(|error| format!("could not install Raven loader: {error}"))?;
        install_embedded_plugins(&version_dir.join("plugins"))?;
        install_themes(&version_dir.join("themes"), embedded_payload::THEMES)
    })();
    if let Err(error) = copied {
        let _ = fs::remove_dir_all(&version_dir);
        return Err(error);
    }

    let home = raven_home(phoenix)?;
    sync_embedded_plugins(&home.join("plugins"), previous_plugins.as_deref())?;
    sync_themes(
        &home.join("themes"),
        embedded_payload::THEMES,
        previous_themes.as_deref(),
    )?;

    if let Err(error) =
        write_install_record(&root, build, &version_dir.join("RavenBootstrap.exe"), phoenix)
    {
        let _ = fs::remove_dir_all(&version_dir);
        return Err(format!(
            "Raven files were copied, but its install record could not be saved: {error}"
        ));
    }

    if let Err(error) = create_shortcuts(&start_menu, &root, &version_dir, &phoenix) {
        return Err(format!(
            "Raven files were installed, but its shortcuts could not be configured: {error}. Run RavenInstaller.exe again to repair the installation."
        ));
    }

    println!("Raven was installed for Phoenix build {build}.");
    println!("Open Start menu → Raven → Discord Phoenix to start Phoenix with Raven.");
    println!("Use RavenInstaller.exe --uninstall to remove Raven later.");
    Ok(())
}

fn strip_verbatim_prefix(path: PathBuf) -> PathBuf {
    let raw = path.to_string_lossy();
    raw.strip_prefix(r"\\?\").map(PathBuf::from).unwrap_or(path)
}

/// One `key=value` line of Raven's install record, `%LOCALAPPDATA%\Raven\install.conf`.
fn install_record(root: &Path, key: &str) -> Option<String> {
    let prefix = format!("{key}=");
    fs::read_to_string(root.join("install.conf"))
        .ok()?
        .lines()
        .find_map(|line| line.strip_prefix(&prefix))
        .map(str::to_owned)
}

fn installed_launcher(root: &Path) -> Option<PathBuf> {
    let path = install_record(root, "launcher")
        .map(PathBuf::from)?
        .canonicalize()
        .ok()?;
    path.starts_with(root.canonicalize().ok()?)
        .then(|| strip_verbatim_prefix(path))
}

fn same_bytes(expected: &[u8], path: &Path) -> bool {
    fs::read(path).is_ok_and(|actual| actual == expected)
}

fn same_embedded_plugins(installed_dir: &Path) -> bool {
    embedded_payload::PLUGINS.iter().all(|(name, expected)| {
        fs::read(installed_dir.join("plugins").join(name)).is_ok_and(|actual| actual == *expected)
    })
}

fn write_install_record(
    root: &Path,
    build: &str,
    launcher: &Path,
    phoenix: &Path,
) -> std::io::Result<()> {
    let install_root = phoenix
        .parent()
        .and_then(Path::parent)
        .unwrap_or_else(|| Path::new(""));
    fs::write(
        root.join("install.conf"),
        format!(
            "format=2\nversion={}\nphoenix-build={build}\nphoenix-root={}\nlauncher={}\n",
            env!("CARGO_PKG_VERSION"),
            install_root.display(),
            launcher.display()
        ),
    )
}

fn configure_phoenix_distribution(root: &Path, executable: &Path) -> Result<(), String> {
    let install_root = executable
        .parent()
        .and_then(Path::parent)
        .ok_or_else(|| "Phoenix executable is outside a Discord installation".to_owned())?;
    let settings = install_root.join("launcher_settings.toml");
    let backup_dir = root.join("launcher-backup");
    let state_path = backup_dir.join("settings-state");
    let backup_path = backup_dir.join("launcher_settings.toml");
    let raven_path = backup_dir.join("raven-launcher_settings.toml");
    fs::create_dir_all(&backup_dir)
        .map_err(|error| format!("could not create Raven's launcher backup: {error}"))?;

    // A backup belongs to the Discord install it was taken from: when Raven is
    // reinstalled for another root, back up that root's settings instead.
    if state_path.exists()
        && install_record(root, "phoenix-root")
            .is_some_and(|recorded| Path::new(&recorded) != install_root)
    {
        fs::remove_file(&state_path).map_err(|error| {
            format!("could not reset Raven's launcher settings backup: {error}")
        })?;
        let _ = fs::remove_file(&raven_path);
    }

    if !state_path.exists() {
        match fs::read(&settings) {
            Ok(original) => {
                fs::write(&backup_path, original).map_err(|error| {
                    format!("could not back up Discord launcher settings: {error}")
                })?;
                fs::write(&state_path, b"present\n").map_err(|error| {
                    format!("could not record the launcher settings backup: {error}")
                })?;
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                fs::write(&state_path, b"missing\n").map_err(|error| {
                    format!("could not record the launcher settings backup: {error}")
                })?;
            }
            Err(error) => {
                return Err(format!("could not read Discord launcher settings: {error}"));
            }
        }
    }

    let handoff = install_root.join("install-state").join("handoff.toml");
    match fs::remove_file(&handoff) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            return Err(format!(
                "could not clear Phoenix's stale boot handoff: {error}"
            ));
        }
    }

    let current = match fs::read_to_string(&settings) {
        Ok(current) => current,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(format!("could not read Discord launcher settings: {error}")),
    };
    let updated = with_distribution(&current, "phoenix");
    fs::write(&settings, updated.as_bytes())
        .map_err(|error| format!("could not select Discord Phoenix: {error}"))?;
    fs::write(&raven_path, updated.as_bytes())
        .map_err(|error| format!("could not record Raven's launcher settings: {error}"))?;
    Ok(())
}

fn restore_phoenix_distribution(root: &Path) -> Result<(), String> {
    let backup_dir = root.join("launcher-backup");
    let state_path = backup_dir.join("settings-state");
    let raven_path = backup_dir.join("raven-launcher_settings.toml");
    let state = match fs::read_to_string(&state_path) {
        Ok(state) => state,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => {
            return Err(format!(
                "could not read Raven's launcher backup state: {error}"
            ));
        }
    };
    // The install Raven was configured for. Records written before
    // `phoenix-root=` only ever pointed at Stable's `Discord` folder.
    let settings = match install_record(root, "phoenix-root") {
        Some(recorded) => PathBuf::from(recorded).join("launcher_settings.toml"),
        None => env::var_os("LOCALAPPDATA")
            .filter(|path| !path.is_empty())
            .map(PathBuf::from)
            .ok_or_else(|| "LOCALAPPDATA is not set".to_owned())?
            .join("Discord")
            .join("launcher_settings.toml"),
    };
    let expected = match fs::read(&raven_path) {
        Ok(expected) => expected,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => {
            return Err(format!(
                "could not read Raven's launcher settings record: {error}"
            ));
        }
    };
    let current = match fs::read(&settings) {
        Ok(current) => current,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(format!("could not read Discord launcher settings: {error}")),
    };
    if current != expected {
        return Ok(());
    }

    match state.trim() {
        "present" => {
            let backup = fs::read(backup_dir.join("launcher_settings.toml"))
                .map_err(|error| format!("could not restore Discord launcher settings: {error}"))?;
            fs::write(&settings, backup)
                .map_err(|error| format!("could not restore Discord launcher settings: {error}"))?;
        }
        "missing" => {
            fs::remove_file(&settings)
                .map_err(|error| format!("could not remove Raven's launcher settings: {error}"))?;
        }
        _ => return Err("Raven's launcher settings backup state is invalid".to_owned()),
    }
    Ok(())
}

fn with_distribution(source: &str, distribution: &str) -> String {
    let mut lines = Vec::new();
    let mut found = false;
    for line in source.lines() {
        let trimmed = line.trim();
        let is_distribution = !trimmed.starts_with('#')
            && trimmed
                .split_once('=')
                .is_some_and(|(key, _)| key.trim() == "distribution");
        if is_distribution {
            if !found {
                lines.push(format!("distribution = \"{distribution}\""));
                found = true;
            }
        } else {
            lines.push(line.to_owned());
        }
    }
    if !found {
        lines.push(format!("distribution = \"{distribution}\""));
    }
    format!("{}\n", lines.join("\n"))
}

fn install_embedded_plugins(destination: &Path) -> Result<(), String> {
    fs::create_dir_all(destination)
        .map_err(|error| format!("could not create Raven's plugin folder: {error}"))?;
    for (name, source) in embedded_payload::PLUGINS {
        let path = destination.join(name);
        if !path.exists() {
            fs::write(&path, source)
                .map_err(|error| format!("could not install plugin {}: {error}", path.display()))?;
        }
    }
    Ok(())
}

fn sync_embedded_plugins(destination: &Path, previous: Option<&Path>) -> Result<(), String> {
    fs::create_dir_all(destination)
        .map_err(|error| format!("could not create Raven's plugin folder: {error}"))?;
    if let Ok(entries) = fs::read_dir(destination) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) == Some("js") {
                let _ = fs::remove_file(&path);
            }
        }
    }
    if let Some(prev) = previous
        && let Ok(entries) = fs::read_dir(prev)
    {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name_str) = name.to_str() else {
                continue;
            };
            if !embedded_payload::PLUGINS.iter().any(|(bundled, _)| *bundled == name_str) {
                let _ = fs::remove_file(destination.join(name_str));
            }
        }
    }
    let _ = fs::remove_file(destination.join("desktop-themes.wasm"));
    for (name, source) in embedded_payload::PLUGINS {
        let path = destination.join(name);
        let existing = match fs::read(&path) {
            Ok(existing) => existing,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                fs::write(&path, source).map_err(|error| {
                    format!("could not install plugin {}: {error}", path.display())
                })?;
                continue;
            }
            Err(error) => {
                return Err(format!(
                    "could not inspect plugin {}: {error}",
                    path.display()
                ));
            }
        };
        let Some(previous) = previous else {
            continue;
        };
        let previous = match fs::read(previous.join(name)) {
            Ok(previous) => previous,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => {
                return Err(format!(
                    "could not inspect the previous bundled plugin {name}: {error}"
                ));
            }
        };
        if existing == previous && existing != *source {
            fs::write(&path, source)
                .map_err(|error| format!("could not update plugin {}: {error}", path.display()))?;
        }
    }
    Ok(())
}

/// Writes the bundled themes into `destination` (a version's own copy); a file
/// that is already there is kept.
fn install_themes(destination: &Path, bundled: &[(&str, &[u8])]) -> Result<(), String> {
    fs::create_dir_all(destination)
        .map_err(|error| format!("could not create Raven's themes folder: {error}"))?;
    for (name, source) in bundled {
        let path = destination.join(name);
        if !path.exists() {
            fs::write(&path, source)
                .map_err(|error| format!("could not install theme {}: {error}", path.display()))?;
        }
    }
    Ok(())
}

/// Copies the bundled themes into Raven's themes folder, where the runtime
/// lists them in Raven Settings -> Themes. A missing theme is written; a file
/// the user changed is kept; a copy that still matches the previous bundled
/// theme is updated to the new one.
fn sync_themes(
    destination: &Path,
    bundled: &[(&str, &[u8])],
    previous: Option<&Path>,
) -> Result<(), String> {
    fs::create_dir_all(destination)
        .map_err(|error| format!("could not create Raven's themes folder: {error}"))?;
    for (name, source) in bundled {
        let path = destination.join(name);
        let existing = match fs::read(&path) {
            Ok(existing) => existing,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                fs::write(&path, source).map_err(|error| {
                    format!("could not install theme {}: {error}", path.display())
                })?;
                continue;
            }
            Err(error) => {
                return Err(format!(
                    "could not inspect theme {}: {error}",
                    path.display()
                ));
            }
        };
        if existing == *source {
            continue;
        }
        let Some(previous) = previous else {
            continue;
        };
        let previous = match fs::read(previous.join(name)) {
            Ok(previous) => previous,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => {
                return Err(format!(
                    "could not inspect the previous bundled theme {name}: {error}"
                ));
            }
        };
        if existing == previous {
            fs::write(&path, source)
                .map_err(|error| format!("could not update theme {}: {error}", path.display()))?;
        }
    }
    Ok(())
}

fn create_shortcuts(
    start_menu: &Path,
    install_root: &Path,
    version_dir: &Path,
    phoenix: &Path,
) -> Result<(), String> {
    fs::create_dir_all(start_menu)
        .map_err(|error| format!("could not create Raven's Start menu folder: {error}"))?;
    let launcher = version_dir.join("RavenBootstrap.exe");
    let phoenix_link = start_menu.join("Discord Phoenix.lnk");
    let uninstall_link = start_menu.join("Uninstall Raven.lnk");
    let lines = vec![
        "$ErrorActionPreference = 'Stop'".to_owned(),
        format!("$root = {}", ps_literal(install_root)),
        "$rootPrefix = $root.TrimEnd('\\') + '\\'".to_owned(),
        format!("$folder = {}", ps_literal(start_menu)),
        format!("$launcher = {}", ps_literal(&launcher)),
        format!("$phoenix = {}", ps_literal(phoenix)),
        format!("$phoenixLink = {}", ps_literal(&phoenix_link)),
        format!("$uninstallLink = {}", ps_literal(&uninstall_link)),
        "$ws = New-Object -ComObject WScript.Shell".to_owned(),
        "if (Test-Path -LiteralPath $phoenixLink) { $target = $ws.CreateShortcut($phoenixLink).TargetPath; if (-not $target.StartsWith($rootPrefix, [StringComparison]::OrdinalIgnoreCase)) { throw \"Refusing to replace a shortcut outside Raven: $phoenixLink\" } }".to_owned(),
        "if (-not (Test-Path -LiteralPath $launcher -PathType Leaf)) { throw \"Raven bootstrap is missing: $launcher\" }".to_owned(),
        "$app = $ws.CreateShortcut($phoenixLink)".to_owned(),
        "$app.TargetPath = $launcher".to_owned(),
        "$app.WorkingDirectory = Split-Path -Parent $launcher".to_owned(),
        "$app.IconLocation = \"$phoenix,0\"".to_owned(),
        "$app.Description = 'Discord Phoenix with Raven loaded in the Phoenix process'".to_owned(),
        "$app.Save()".to_owned(),
        "if (Test-Path -LiteralPath $uninstallLink) { $target = $ws.CreateShortcut($uninstallLink).TargetPath; if ($target.StartsWith($rootPrefix, [StringComparison]::OrdinalIgnoreCase)) { Remove-Item -LiteralPath $uninstallLink -Force } }".to_owned(),
    ];
    let script = lines.join("\n");
    run_powershell(&script)
        .map_err(|error| format!("could not create Raven Start menu shortcuts: {error}"))?;
    redirect_phoenix_shortcuts(install_root, &launcher, phoenix)
}

fn redirect_phoenix_shortcuts(
    install_root: &Path,
    launcher: &Path,
    phoenix: &Path,
) -> Result<(), String> {
    let backup_root = install_root.join("shortcut-backups");
    let discord_root = phoenix
        .parent()
        .and_then(Path::parent)
        .ok_or_else(|| "Phoenix executable is outside a Discord installation".to_owned())?;
    let script = vec![
        "$ErrorActionPreference = 'Stop'".to_owned(),
        format!("$root = {}", ps_literal(install_root)),
        "$rootPrefix = $root.TrimEnd('\\') + '\\'".to_owned(),
        format!("$discordRoot = {}", ps_literal(discord_root)),
        "$discordPrefix = $discordRoot.TrimEnd('\\') + '\\'".to_owned(),
        "$discordChannelRoot = Split-Path -Parent $discordRoot".to_owned(),
        "$discordStub = Join-Path $discordChannelRoot 'Discord.exe'".to_owned(),
        "$discordUpdater = Join-Path $discordChannelRoot 'Update.exe'".to_owned(),
        format!("$backupRoot = {}", ps_literal(&backup_root)),
        "$manifestPath = Join-Path $backupRoot 'manifest.json'".to_owned(),
        format!("$launcher = {}", ps_literal(launcher)),
        format!("$phoenix = {}", ps_literal(phoenix)),
        "$desktop = [Environment]::GetFolderPath('Desktop')".to_owned(),
        r#"$scanRoots = @((Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs'), $desktop, (Join-Path $env:APPDATA 'Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar'))"#.to_owned(),
        "New-Item -ItemType Directory -Path $backupRoot -Force | Out-Null".to_owned(),
        "$records = @(); if (Test-Path -LiteralPath $manifestPath) { $parsed = Get-Content -LiteralPath $manifestPath -Raw | ConvertFrom-Json; foreach ($item in $parsed) { if ($item.path -is [string] -and $item.backup -is [string]) { $records += $item } } }".to_owned(),
        "$known = @{}; foreach ($record in $records) { if ($record.path -is [string] -and $record.backup -is [string] -and (Test-Path -LiteralPath $record.backup)) { $known[[string]$record.path] = $true } }".to_owned(),
        "$ws = New-Object -ComObject WScript.Shell".to_owned(),
        "foreach ($record in $records) {".to_owned(),
        "    if (-not $record.path) { continue }".to_owned(),
        "    $linkPath = [string]$record.path".to_owned(),
        "    $parentPath = Split-Path -Parent $linkPath".to_owned(),
        "    if ($linkPath.Length -ge 260 -or $parentPath.Length -ge 248) { continue }".to_owned(),
        "    if (-not $record.backup -or -not (Test-Path -LiteralPath $record.backup) -or -not (Test-Path -LiteralPath $linkPath)) { continue }".to_owned(),
        "    try { $shortcut = $ws.CreateShortcut($linkPath) } catch { continue }".to_owned(),
        "    $target = [Environment]::ExpandEnvironmentVariables($shortcut.TargetPath)".to_owned(),
        "    if ([String]::IsNullOrWhiteSpace($target)) { continue }".to_owned(),
        "    try { $targetPath = [IO.Path]::GetFullPath($target) } catch { continue }".to_owned(),
        "    $isRaven = $targetPath.StartsWith($rootPrefix, [StringComparison]::OrdinalIgnoreCase)".to_owned(),
        "    $isPhoenix = $targetPath.StartsWith($discordPrefix, [StringComparison]::OrdinalIgnoreCase)".to_owned(),
        "    if (-not $isRaven -and -not $isPhoenix) { continue }".to_owned(),
        "    if ($isPhoenix) { $forward = $shortcut.Arguments; if ($forward -match '^\\s*--processStart\\s+Discord\\.exe\\s*$') { $forward = '' }; if ([String]::IsNullOrWhiteSpace($forward)) { $shortcut.Arguments = '--' } else { $shortcut.Arguments = '-- ' + $forward } }".to_owned(),
        "    $shortcut.TargetPath = $launcher".to_owned(),
        "    $shortcut.WorkingDirectory = Split-Path -Parent $phoenix".to_owned(),
        "    if ([String]::IsNullOrWhiteSpace($shortcut.IconLocation) -or $shortcut.IconLocation -match '^\\s*,\\s*-?\\d+\\s*$') { $shortcut.IconLocation = \"$phoenix,0\" }".to_owned(),
        "    try { $shortcut.Save() } catch { throw \"Could not update Raven-managed shortcut '$linkPath': $($_.Exception.Message)\" }".to_owned(),
        "}".to_owned(),
        "foreach ($scanRoot in $scanRoots) {".to_owned(),
        "    if (-not (Test-Path -LiteralPath $scanRoot)) { continue }".to_owned(),
        "    $links = Get-ChildItem -LiteralPath $scanRoot -Filter '*.lnk' -File -Recurse -Force -ErrorAction SilentlyContinue".to_owned(),
        "    foreach ($entry in $links) {".to_owned(),
        "        $linkPath = [string]$entry.FullName".to_owned(),
        "        $parentPath = Split-Path -Parent $linkPath".to_owned(),
        "        if ($linkPath.Length -ge 260 -or $parentPath.Length -ge 248) { continue }".to_owned(),
        "        try { $linkPath = [IO.Path]::GetFullPath($linkPath) } catch { continue }".to_owned(),
        "        if ($linkPath.StartsWith($rootPrefix, [StringComparison]::OrdinalIgnoreCase)) { continue }".to_owned(),
        "        try { $shortcut = $ws.CreateShortcut($linkPath) } catch { continue }".to_owned(),
        "        $target = [Environment]::ExpandEnvironmentVariables($shortcut.TargetPath)".to_owned(),
        "        if ([String]::IsNullOrWhiteSpace($target)) { continue }".to_owned(),
        "        try { $targetPath = [IO.Path]::GetFullPath($target) } catch { continue }".to_owned(),
        "        $isRaven = $targetPath.StartsWith($rootPrefix, [StringComparison]::OrdinalIgnoreCase)".to_owned(),
        "        $isPhoenix = $targetPath.StartsWith($discordPrefix, [StringComparison]::OrdinalIgnoreCase) -or $targetPath.Equals($discordStub, [StringComparison]::OrdinalIgnoreCase) -or ($targetPath.Equals($discordUpdater, [StringComparison]::OrdinalIgnoreCase) -and $shortcut.Arguments -match 'Discord\\.exe')".to_owned(),
        "        if (-not $isPhoenix -and -not ($isRaven -and $known.ContainsKey($linkPath))) { continue }".to_owned(),
        "        if (-not $isRaven -and -not $known.ContainsKey($linkPath)) {".to_owned(),
        "            $sha = [Security.Cryptography.SHA256]::Create()".to_owned(),
        "            try { $hash = [BitConverter]::ToString($sha.ComputeHash([Text.Encoding]::UTF8.GetBytes($linkPath))).Replace('-', '').ToLowerInvariant() } finally { $sha.Dispose() }".to_owned(),
        "            $backup = Join-Path $backupRoot ($hash + '.lnk')".to_owned(),
        "            Copy-Item -LiteralPath $linkPath -Destination $backup -Force".to_owned(),
        "            $records += [PSCustomObject]@{ path = $linkPath; backup = $backup }".to_owned(),
        "            $known[$linkPath] = $true".to_owned(),
        "            $tempManifest = $manifestPath + '.tmp'".to_owned(),
        "            ConvertTo-Json -InputObject @($records) -Depth 4 | Set-Content -LiteralPath $tempManifest -Encoding UTF8".to_owned(),
        "            Move-Item -LiteralPath $tempManifest -Destination $manifestPath -Force".to_owned(),
        "        }".to_owned(),
        "        if (-not $isRaven) {".to_owned(),
        "            $forward = $shortcut.Arguments".to_owned(),
        r"            if ($forward -match '^\s*--processStart\s+Discord\.exe\s*$') { $forward = '' }".to_owned(),
        "            if ([String]::IsNullOrWhiteSpace($forward)) { $shortcut.Arguments = '--' } else { $shortcut.Arguments = '-- ' + $forward }".to_owned(),
        "        }".to_owned(),
        "        $shortcut.TargetPath = $launcher".to_owned(),
        "        $shortcut.WorkingDirectory = Split-Path -Parent $phoenix".to_owned(),
        "        if ([String]::IsNullOrWhiteSpace($shortcut.IconLocation) -or $shortcut.IconLocation -match '^\\s*,\\s*-?\\d+\\s*$') { $shortcut.IconLocation = \"$phoenix,0\" }".to_owned(),
        "        try { $shortcut.Save() } catch { continue }".to_owned(),
        "    }".to_owned(),
        "}".to_owned(),
        "$protoKey = 'HKCU:\\Software\\Classes\\discord\\shell\\open\\command'".to_owned(),
        "if (Test-Path $protoKey) { Set-ItemProperty -Path $protoKey -Name '(default)' -Value (\"`\"$launcher`\" -- --url -- `\"%1`\"\") }".to_owned(),
        "$appPathKey = 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\App Paths\\Discord.exe'".to_owned(),
        "New-Item -Path $appPathKey -Force | Out-Null".to_owned(),
        "Set-ItemProperty -Path $appPathKey -Name '(default)' -Value $launcher".to_owned(),
        "Set-ItemProperty -Path $appPathKey -Name 'Path' -Value (Split-Path -Parent $phoenix)".to_owned(),
    ]
    .join("\n");
    run_powershell(&script)
        .map_err(|error| format!("could not redirect Discord Phoenix shortcuts to Raven: {error}"))
}

fn uninstall_raven() -> Result<(), String> {
    let local = env::var_os("LOCALAPPDATA")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| "LOCALAPPDATA is not set".to_owned())?;
    let root = local.join("Raven");
    let start_menu = env::var_os("APPDATA")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| "APPDATA is not set".to_owned())?
        .join("Microsoft")
        .join("Windows")
        .join("Start Menu")
        .join("Programs")
        .join("Raven");
    let phoenix_link = start_menu.join("Discord Phoenix.lnk");
    let uninstall_link = start_menu.join("Uninstall Raven.lnk");
    let script = vec![
        "$ErrorActionPreference = 'Stop'".to_owned(),
        format!("$root = {}", ps_literal(&root)),
        "$rootPrefix = $root.TrimEnd('\\') + '\\'".to_owned(),
        format!("$folder = {}", ps_literal(&start_menu)),
        format!("$links = @({}, {})", ps_literal(&phoenix_link), ps_literal(&uninstall_link)),
        "$ws = New-Object -ComObject WScript.Shell".to_owned(),
        "$backupRoot = Join-Path $root 'shortcut-backups'".to_owned(),
        "$backupPrefix = [IO.Path]::GetFullPath($backupRoot).TrimEnd('\\') + '\\'".to_owned(),
        "$manifestPath = Join-Path $backupRoot 'manifest.json'".to_owned(),
        "$desktop = [Environment]::GetFolderPath('Desktop')".to_owned(),
        r#"$restoreRoots = @((Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs'), $desktop, (Join-Path $env:APPDATA 'Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar'))"#.to_owned(),
        "if (Test-Path -LiteralPath $manifestPath) {".to_owned(),
        "    $parsed = Get-Content -LiteralPath $manifestPath -Raw | ConvertFrom-Json".to_owned(),
        "    $records = @(); foreach ($item in $parsed) { if ($item.path -is [string] -and $item.backup -is [string]) { $records += $item } }".to_owned(),
        "    foreach ($record in $records) {".to_owned(),
        "        try { $link = [IO.Path]::GetFullPath($record.path) } catch { continue }".to_owned(),
        "        try { $backup = [IO.Path]::GetFullPath($record.backup) } catch { continue }".to_owned(),
        "        $allowed = $false".to_owned(),
        "        foreach ($restoreRoot in $restoreRoots) {".to_owned(),
        "            if (-not (Test-Path -LiteralPath $restoreRoot)) { continue }".to_owned(),
        "            $restorePrefix = [IO.Path]::GetFullPath($restoreRoot).TrimEnd('\\') + '\\'".to_owned(),
        "            if ($link.StartsWith($restorePrefix, [StringComparison]::OrdinalIgnoreCase)) { $allowed = $true; break }".to_owned(),
        "        }".to_owned(),
        "        if (-not $allowed -or -not $link.EndsWith('.lnk', [StringComparison]::OrdinalIgnoreCase) -or -not $backup.StartsWith($backupPrefix, [StringComparison]::OrdinalIgnoreCase)) { continue }".to_owned(),
        "        if ((Test-Path -LiteralPath $link) -and (Test-Path -LiteralPath $backup)) {".to_owned(),
        "            $target = [Environment]::ExpandEnvironmentVariables($ws.CreateShortcut($link).TargetPath)".to_owned(),
        "            if ($target.StartsWith($rootPrefix, [StringComparison]::OrdinalIgnoreCase)) { Copy-Item -LiteralPath $backup -Destination $link -Force }".to_owned(),
        "        }".to_owned(),
        "    }".to_owned(),
        "}".to_owned(),
        "foreach ($path in $links) { if (Test-Path -LiteralPath $path) { $target = $ws.CreateShortcut($path).TargetPath; if ($target.StartsWith($rootPrefix, [StringComparison]::OrdinalIgnoreCase)) { Remove-Item -LiteralPath $path -Force } } }".to_owned(),
        "if (Test-Path -LiteralPath $folder) { $items = Get-ChildItem -LiteralPath $folder -Force; if ($items.Count -eq 0) { Remove-Item -LiteralPath $folder -Force } }".to_owned(),
        "Remove-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Run' -Name 'Raven' -ErrorAction SilentlyContinue".to_owned(),
        "$appPathKey = 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\App Paths\\Discord.exe'".to_owned(),
        "if (Test-Path $appPathKey) { $val = (Get-ItemProperty $appPathKey -ErrorAction SilentlyContinue).'(default)'; if ($val -and $val.StartsWith($rootPrefix, [StringComparison]::OrdinalIgnoreCase)) { Remove-Item -Path $appPathKey -Force -ErrorAction SilentlyContinue } }".to_owned(),
        "$protoKey = 'HKCU:\\Software\\Classes\\discord\\shell\\open\\command'".to_owned(),
        "$discordStub = $null".to_owned(),
        "foreach ($name in @('Discord\\Discord.exe', 'DiscordPTB\\Discord.exe', 'DiscordCanary\\Discord.exe', 'DiscordPhoenix\\app\\Discord.exe')) { $stub = Join-Path $env:LOCALAPPDATA $name; if (Test-Path -LiteralPath $stub) { $discordStub = $stub; break } }".to_owned(),
        "if (Test-Path $protoKey) { $val = (Get-ItemProperty $protoKey -ErrorAction SilentlyContinue).'(default)'; if ($val -and $val.IndexOf($rootPrefix, [StringComparison]::OrdinalIgnoreCase) -ge 0 -and $discordStub) { Set-ItemProperty -Path $protoKey -Name '(default)' -Value (\"`\"$discordStub`\" --url -- `\"%1`\"\") } }".to_owned(),
    ]
    .join("\n");
    if root.exists() {
        restore_phoenix_distribution(&root)?;
    }
    run_powershell(&script)
        .map_err(|error| format!("could not remove Raven's Start menu shortcuts: {error}"))?;
    if !root.exists() {
        println!("Raven shortcuts were removed; no Raven installation folder was found.");
        return Ok(());
    }

    let cleanup_script = format!(
        "$ErrorActionPreference = 'SilentlyContinue'\n$root = {}\n$parentPid = {}\n$cleanupScript = $MyInvocation.MyCommand.Path\nwhile (Get-Process -Id $parentPid -ErrorAction SilentlyContinue) {{ Start-Sleep -Seconds 1 }}\n$deadline = (Get-Date).AddHours(2)\nwhile ((Test-Path -LiteralPath $root) -and (Get-Date) -lt $deadline) {{ try {{ Remove-Item -LiteralPath $root -Recurse -Force -ErrorAction Stop }} catch {{ Start-Sleep -Seconds 2 }} }}\nRemove-Item -LiteralPath $cleanupScript -Force\n",
        ps_literal(&root),
        std::process::id(),
    );
    let cleanup_path = write_powershell_script(&cleanup_script)?;
    use std::os::windows::process::CommandExt;
    let mut command = Command::new("powershell.exe");
    command
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
        ])
        .arg(&cleanup_path)
        .creation_flags(0x0800_0000 | 0x0000_0008);
    if let Err(error) = command.spawn() {
        let _ = fs::remove_file(&cleanup_path);
        return Err(format!("could not start Raven cleanup: {error}"));
    }
    println!(
        "Raven shortcuts were removed. Its files will be cleaned up after Phoenix releases them."
    );
    println!("Phoenix installation files and saved plugin settings were left untouched.");
    Ok(())
}

fn ps_literal(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let clean = raw.strip_prefix(r"\\?\").unwrap_or(&raw);
    format!("'{}'", clean.replace('\'', "''"))
}

fn run_powershell(script: &str) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    let path = write_powershell_script(script)?;
    let result = Command::new("powershell.exe")
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
        ])
        .arg(&path)
        .creation_flags(0x0800_0000)
        .output();
    let _ = fs::remove_file(&path);
    let output = result.map_err(|error| format!("could not run PowerShell: {error}"))?;
    if !output.status.success() {
        let detail = String::from_utf8_lossy(&output.stderr);
        return Err(if detail.trim().is_empty() {
            format!("PowerShell exited with {}", output.status)
        } else {
            detail.trim().to_owned()
        });
    }
    Ok(())
}

fn write_powershell_script(script: &str) -> Result<PathBuf, String> {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| format!("system clock is invalid: {error}"))?
        .as_nanos();
    let path = env::temp_dir().join(format!("raven-setup-{}-{nonce}.ps1", std::process::id()));
    let mut bytes = vec![0xFF, 0xFE];
    for unit in script.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    fs::write(&path, bytes)
        .map_err(|error| format!("could not create the temporary Raven setup script: {error}"))?;
    Ok(path)
}

fn run_plugin_command(args: &[String]) -> Result<(), String> {
    use raven_core::plugins::{PluginCatalog, PluginSettings, settings_path};

    if args
        .first()
        .is_some_and(|argument| matches!(argument.as_str(), "--help" | "-h" | "help"))
    {
        println!(
            "Raven plugin preferences\n\nUsage:\n  raven plugins [list]\n  raven plugins enable <id>\n  raven plugins disable <id>\n\nChoices are stored in the same plugins.json read by Raven's runtime."
        );
        return Ok(());
    }

    let catalog = PluginCatalog::embedded()?;
    let home = match env::var_os("RAVEN_HOME") {
        Some(home) => PathBuf::from(home),
        None => match find_newest_phoenix() {
            Ok(executable) => raven_home(&executable)?,
            Err(_) => env::var_os("LOCALAPPDATA")
                .filter(|dir| !dir.is_empty())
                .map(PathBuf::from)
                .map(|dir| dir.join("DiscordPhoenix").join("raven"))
                .ok_or_else(|| "Raven cannot locate its plugin data folder".to_owned())?,
        },
    };
    let path = settings_path(&home);
    let mut settings = PluginSettings::load(&path, &catalog)?;

    match args.first().map(String::as_str) {
        None | Some("list") => {
            if args.len() > 1 {
                return Err("usage: raven plugins [list|enable <id>|disable <id>]".to_owned());
            }
            for plugin in catalog.plugins() {
                let state = if settings.is_enabled(&catalog, &plugin.id) {
                    "on"
                } else {
                    "off"
                };
                let default = if plugin.enabled_by_default {
                    "default"
                } else {
                    "optional"
                };
                println!(
                    "{state:5} {default:9} {:24} {}",
                    plugin.id, plugin.description
                );
            }
            println!(
                "\nPlugin choices are saved to {} and read by Raven's in-client runtime.",
                path.display()
            );
        }
        Some("enable") | Some("disable") => {
            if args.len() != 2 {
                return Err(
                    "usage: raven plugins enable <id> | raven plugins disable <id>".to_owned(),
                );
            }
            let enabled = args[0] == "enable";
            let changed = settings.set_enabled(&catalog, &args[1], enabled)?;
            if changed {
                settings.save(&path)?;
            }
            let state = if enabled { "configured on" } else { "off" };
            let note = if changed { "saved" } else { "already set" };
            println!(
                "{}: {state} ({note}). Restart Phoenix to apply the plugin state.",
                args[1]
            );
        }
        Some(command) => {
            return Err(format!(
                "unknown plugins command {command:?}; use `raven plugins --help`"
            ));
        }
    }
    Ok(())
}

struct PhoenixInstall {
    build: String,
    executable: PathBuf,
}

/// One installed Phoenix executable found on this computer.
struct Candidate {
    build: String,
    executable: PathBuf,
    /// Channel builds sit in `phoenix-<version>` and carry
    /// `discord-packaging.json`; the standalone app does not.
    packaged: bool,
}

fn local_app_data() -> Result<PathBuf, String> {
    env::var_os("LOCALAPPDATA")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| "LOCALAPPDATA is not set; install Discord for this Windows user".to_owned())
}

/// Every Phoenix build installed under `local`, newest first: the
/// `phoenix-<version>` folders of each Discord channel, and the standalone
/// Discord Phoenix app.
fn collect_installs(local: &Path) -> Vec<Candidate> {
    let mut installs = Vec::new();
    for channel in CHANNEL_ROOTS {
        let root = local.join(channel);
        if !root.is_dir() {
            continue;
        }
        for (build, executable) in find_installed_builds(&root).unwrap_or_default() {
            installs.push(Candidate {
                build,
                executable,
                packaged: true,
            });
        }
    }
    let standalone = local.join(STANDALONE_ROOT).join("app").join("Discord.exe");
    if standalone.is_file()
        && let Ok(build) = windows_file_version(&standalone)
    {
        installs.push(Candidate {
            build,
            executable: standalone,
            packaged: false,
        });
    }
    installs.sort_by(|left, right| version_key(&right.build).cmp(&version_key(&left.build)));
    installs
}

fn verify_candidate(candidate: &Candidate) -> Result<(), String> {
    let build = candidate.build.as_str();
    if !valid_build_version(build) {
        return Err(format!(
            "the installed Discord Phoenix build {build:?} has no usable version number"
        ));
    }
    if !candidate.packaged {
        return Ok(());
    }
    let directory = candidate.executable.parent().unwrap_or(Path::new("."));
    verify_packaging(directory)?;
    if let Some(folder_build) = directory
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_prefix("phoenix-"))
        && folder_build != build
    {
        return Err(format!(
            "Phoenix folder version does not match executable version {build}. This attempt did not change any Phoenix files or shortcuts."
        ));
    }
    Ok(())
}

/// The newest installed Phoenix build Raven can load into. Any build version is
/// used; a build that fails its checks is skipped in favour of the next one, so
/// a half-finished Discord update does not stop Raven.
fn find_phoenix_install() -> Result<PhoenixInstall, String> {
    let local = local_app_data()?;
    let candidates = collect_installs(&local);
    if candidates.is_empty() {
        return Err(format!(
            "no installed Discord Phoenix build was found under {} (looked in Discord, DiscordPTB and DiscordCanary phoenix-<version> folders, and {STANDALONE_ROOT}\\app). Install Discord, or let its update finish, and try again.",
            local.display()
        ));
    }
    let mut first_error = None;
    for candidate in candidates {
        match verify_candidate(&candidate) {
            Ok(()) => {
                return Ok(PhoenixInstall {
                    build: candidate.build,
                    executable: candidate.executable,
                });
            }
            Err(error) => {
                if first_error.is_none() {
                    first_error = Some(error);
                }
            }
        }
    }
    Err(first_error
        .unwrap_or_else(|| "no installed Discord Phoenix build could be verified".to_owned()))
}

/// The newest installed Phoenix executable, checked or not: the fallback for
/// starting Discord when Raven cannot load.
fn find_newest_phoenix() -> Result<PathBuf, String> {
    let local = local_app_data()?;
    collect_installs(&local)
        .into_iter()
        .next()
        .map(|candidate| candidate.executable)
        .ok_or_else(|| {
            format!(
                "no installed Phoenix executable was found under {}",
                local.display()
            )
        })
}

fn raven_home(executable: &Path) -> Result<PathBuf, String> {
    if let Some(home) = env::var_os("RAVEN_HOME") {
        return Ok(PathBuf::from(home));
    }
    if let Some(home) = env::var_os("PHOENIX_HOME") {
        return Ok(PathBuf::from(home));
    }
    let data = executable
        .parent()
        .and_then(channel::data_dir)
        .or_else(|| {
            env::var_os("LOCALAPPDATA")
                .filter(|dir| !dir.is_empty())
                .map(PathBuf::from)
                .map(|dir| dir.join("DiscordPhoenix"))
        })
        .ok_or_else(|| "Raven cannot locate Phoenix's local data folder".to_owned())?;
    Ok(data.join("raven"))
}

fn install_plugin_bundle(home: &Path) -> Result<(), String> {
    let launcher = env::current_exe()
        .map_err(|error| format!("could not locate Raven's installation folder: {error}"))?;
    let source = launcher
        .parent()
        .ok_or_else(|| "Raven launcher has no parent directory".to_owned())?
        .join("plugins");
    let destination = home.join("plugins");
    let entries = match fs::read_dir(&source) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(format!("could not inspect Raven module bundle: {error}")),
    };
    fs::create_dir_all(&destination)
        .map_err(|error| format!("could not create Raven plugin folder: {error}"))?;
    for entry in entries {
        let entry =
            entry.map_err(|error| format!("could not read Raven module bundle: {error}"))?;
        let path = entry.path();
        if !entry
            .file_type()
            .map_err(|error| format!("could not inspect Raven module bundle entry: {error}"))?
            .is_file()
            || path.extension().is_none_or(|extension| extension != "js")
        {
            continue;
        }
        let target = destination.join(entry.file_name());
        if !target.exists() {
            fs::copy(&path, &target).map_err(|error| {
                format!("could not install Raven module {}: {error}", path.display())
            })?;
        }
    }
    Ok(())
}

fn find_installed_builds(root: &Path) -> Result<Vec<(String, PathBuf)>, String> {
    let mut builds = fs::read_dir(&root)
        .map_err(|error| format!("could not inspect {}: {error}", root.display()))?
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let build = name.strip_prefix("phoenix-")?.to_owned();
            let directory = entry.path();
            let executable = directory.join("Discord.exe");
            (entry.file_type().ok()?.is_dir() && executable.is_file())
                .then_some((build, executable))
        })
        .collect::<Vec<_>>();

    builds.sort_by(|left, right| version_key(&right.0).cmp(&version_key(&left.0)));
    Ok(builds)
}

fn verify_packaging(directory: &Path) -> Result<(), String> {
    let file_version = inspect_phoenix_package(directory)?;
    if !valid_build_version(&file_version) {
        return Err(format!(
            "Phoenix executable reports version {file_version:?}, which is not a Phoenix build version"
        ));
    }
    Ok(())
}

fn inspect_phoenix_package(directory: &Path) -> Result<String, String> {
    let path = directory.join("discord-packaging.json");
    let data = fs::read_to_string(&path)
        .map_err(|error| format!("could not read Phoenix packaging metadata: {error}"))?;
    if !data.contains("\"platform\": \"win\"")
        || !data.contains("\"runtime_executable\": \"Discord.exe\"")
    {
        return Err(format!(
            "{} does not identify the expected Windows Phoenix package",
            path.display()
        ));
    }
    let executable = directory.join("Discord.exe");
    windows_file_version(&executable)
}

fn windows_file_version(path: &Path) -> Result<String, String> {
    let wide_path = path
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect::<Vec<_>>();
    let mut ignored = 0;
    let size = unsafe { GetFileVersionInfoSizeW(wide_path.as_ptr(), &mut ignored) };
    if size == 0 {
        return Err(format!(
            "could not read Phoenix version resource from {}",
            path.display()
        ));
    }
    let mut data = vec![0u8; size as usize];
    if unsafe { GetFileVersionInfoW(wide_path.as_ptr(), 0, size, data.as_mut_ptr()) } == 0 {
        return Err(format!(
            "could not load Phoenix version resource from {}",
            path.display()
        ));
    }
    let mut value = std::ptr::null_mut();
    let mut length = 0;
    let translations = "\\VarFileInfo\\Translation"
        .encode_utf16()
        .chain(Some(0))
        .collect::<Vec<_>>();
    let (language, codepage) = if unsafe {
        VerQueryValueW(
            data.as_ptr(),
            translations.as_ptr(),
            &mut value,
            &mut length,
        )
    } != 0
        && !value.is_null()
        && length >= 4
    {
        let translation = unsafe { std::slice::from_raw_parts(value.cast::<u16>(), 2) };
        (translation[0], translation[1])
    } else {
        (0x0409, 1200)
    };

    let key = format!("\\StringFileInfo\\{language:04x}{codepage:04x}\\ProductVersion");
    let key = key.encode_utf16().chain(Some(0)).collect::<Vec<_>>();
    value = std::ptr::null_mut();
    length = 0;
    if unsafe { VerQueryValueW(data.as_ptr(), key.as_ptr(), &mut value, &mut length) } == 0
        || value.is_null()
        || length == 0
    {
        return Err("Phoenix ProductVersion resource is missing".to_owned());
    }
    let version = unsafe { std::slice::from_raw_parts(value.cast::<u16>(), length as usize) };
    Ok(String::from_utf16_lossy(
        &version[..version
            .iter()
            .position(|unit| *unit == 0)
            .unwrap_or(version.len())],
    )
    .trim()
    .to_owned())
}

fn version_key(value: &str) -> Vec<u64> {
    value
        .split('.')
        .map(|part| part.parse::<u64>().unwrap_or(0))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{
        collect_installs, find_installed_builds, install_record, install_themes, sync_themes,
        valid_build_version, version_key, write_install_record,
    };
    use std::{fs, time::SystemTime};

    #[cfg(feature = "installer")]
    #[test]
    fn installer_role_comes_from_the_binary_target() {
        use super::is_installer_binary;
        assert!(is_installer_binary("RavenInstaller"));
        assert!(!is_installer_binary("RavenInstaller (1)"));
        assert!(!is_installer_binary("raven"));
        assert!(!is_installer_binary("RavenBootstrap"));
    }

    #[cfg(feature = "bootstrap")]
    #[test]
    fn bootstrap_role_comes_from_the_binary_target() {
        use super::is_bootstrap_binary;
        assert!(is_bootstrap_binary("RavenBootstrap"));
        assert!(!is_bootstrap_binary("RavenBootstrap (1)"));
        assert!(!is_bootstrap_binary("raven"));
        assert!(!is_bootstrap_binary("RavenInstaller"));
    }

    #[test]
    fn version_sort_is_numeric() {
        assert!(version_key("2.0.101321") > version_key("2.0.99800"));
    }

    #[test]
    fn any_phoenix_build_version_is_accepted() {
        assert!(valid_build_version("2.0.101321"));
        assert!(valid_build_version("2.0.102170"));
        assert!(valid_build_version("2.1.0"));
        assert!(valid_build_version("3.0.200000"));
        assert!(valid_build_version("0.1.0.2208"));
        assert!(!valid_build_version("2"));
        assert!(!valid_build_version("2.0.abc"));
        assert!(!valid_build_version("2.0.101989.1.2"));
        assert!(!valid_build_version("2..101"));
        assert!(!valid_build_version(""));
        assert!(!valid_build_version("0.0.0"));
    }

    #[test]
    fn install_record_keeps_the_phoenix_root() {
        let nonce = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .expect("system clock should be after UNIX epoch")
            .as_nanos();
        let root = std::env::temp_dir().join(format!("raven-launcher-record-{nonce}"));
        fs::create_dir_all(&root).expect("create record fixture");
        let phoenix = root
            .join("DiscordPTB")
            .join("phoenix-2.0.103000")
            .join("Discord.exe");
        write_install_record(
            &root,
            "2.0.103000",
            &root.join("RavenBootstrap.exe"),
            &phoenix,
        )
        .expect("write install record");
        assert_eq!(
            install_record(&root, "phoenix-build").as_deref(),
            Some("2.0.103000")
        );
        assert_eq!(
            install_record(&root, "phoenix-root"),
            Some(root.join("DiscordPTB").to_string_lossy().into_owned())
        );
        fs::remove_dir_all(&root).expect("remove record fixture");
    }

    #[test]
    fn finds_builds_in_every_channel_and_newest_first() {
        let nonce = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .expect("system clock should be after UNIX epoch")
            .as_nanos();
        let local = std::env::temp_dir().join(format!("raven-launcher-channels-{nonce}"));
        let fixtures = [
            local.join("Discord").join("phoenix-2.0.102170"),
            local.join("DiscordPTB").join("phoenix-2.0.103000"),
            local.join("DiscordCanary").join("phoenix-2.0.102900"),
            local.join("DiscordPhoenix").join("app"),
        ];
        for directory in &fixtures {
            fs::create_dir_all(directory).expect("create build fixture");
            fs::write(directory.join("Discord.exe"), b"").expect("create executable fixture");
        }
        let installs = collect_installs(&local);
        let found = installs
            .iter()
            .map(|candidate| candidate.build.as_str())
            .collect::<Vec<_>>();
        // The standalone app's fixture has no version resource, so it is skipped.
        assert_eq!(found, ["2.0.103000", "2.0.102900", "2.0.102170"]);
        assert!(installs.iter().all(|candidate| candidate.packaged));
        fs::remove_dir_all(&local).expect("remove build fixture");
    }

    #[test]
    fn unmodified_fallback_can_select_a_newer_unpinned_build() {
        let nonce = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .expect("system clock should be after UNIX epoch")
            .as_nanos();
        let root = std::env::temp_dir().join(format!("raven-launcher-{nonce}"));
        let older = root.join("phoenix-2.0.101321");
        let newer = root.join("phoenix-2.0.101322");
        fs::create_dir_all(&older).expect("create older build fixture");
        fs::create_dir_all(&newer).expect("create newer build fixture");
        fs::write(older.join("Discord.exe"), b"").expect("create older executable fixture");
        fs::write(newer.join("Discord.exe"), b"").expect("create newer executable fixture");

        let builds = find_installed_builds(&root).expect("enumerate build fixture");
        assert_eq!(builds[0].0, "2.0.101322");
        assert_eq!(builds[1].0, "2.0.101321");

        fs::remove_dir_all(root).expect("remove build fixture");
    }

    #[test]
    fn bundled_themes_reach_the_themes_folder_and_keep_user_edits() {
        let nonce = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .expect("system clock should be after UNIX epoch")
            .as_nanos();
        let root = std::env::temp_dir().join(format!("raven-launcher-themes-{nonce}"));
        let version_themes = root.join("version").join("themes");
        let themes = root.join("home").join("themes");
        let previous = root.join("previous").join("themes");
        let old: &[(&str, &[u8])] = &[("liquid-glass.theme.css", b"old bundled theme")];
        let new: &[(&str, &[u8])] = &[("liquid-glass.theme.css", b"new bundled theme")];
        let file = |dir: &std::path::Path| dir.join("liquid-glass.theme.css");

        // The version folder gets the bundled theme.
        install_themes(&version_themes, new).expect("install version themes");
        assert_eq!(fs::read(file(&version_themes)).expect("version theme"), b"new bundled theme");

        // Fresh install: the theme lands in Raven's themes folder.
        sync_themes(&themes, new, None).expect("install theme");
        assert_eq!(fs::read(file(&themes)).expect("theme file"), b"new bundled theme");

        // An older bundled copy is updated to the new one.
        fs::create_dir_all(&previous).expect("create previous themes folder");
        fs::write(file(&previous), old[0].1).expect("write previous bundled theme");
        fs::write(file(&themes), old[0].1).expect("write old bundled theme");
        sync_themes(&themes, new, Some(&previous)).expect("update bundled theme");
        assert_eq!(fs::read(file(&themes)).expect("theme file"), b"new bundled theme");

        // A theme the user changed is kept as it is.
        fs::write(file(&themes), b"my own edits").expect("write user theme");
        sync_themes(&themes, new, Some(&previous)).expect("keep user theme");
        assert_eq!(fs::read(file(&themes)).expect("theme file"), b"my own edits");

        // A deleted theme comes back, and a copy without a previous bundled
        // theme (an install made before themes shipped) is left alone.
        fs::remove_file(file(&themes)).expect("remove theme");
        sync_themes(&themes, new, None).expect("restore theme");
        assert_eq!(fs::read(file(&themes)).expect("theme file"), b"new bundled theme");
        fs::write(file(&themes), b"my own edits").expect("write user theme");
        sync_themes(&themes, new, Some(&root.join("missing"))).expect("keep theme");
        assert_eq!(fs::read(file(&themes)).expect("theme file"), b"my own edits");

        fs::remove_dir_all(&root).expect("remove theme fixture");
    }
}
