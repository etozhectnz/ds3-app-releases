use std::io::Write;
use std::process::ExitCode;
use std::{env, io, mem, process, ptr};

use ds3_setup::bundle::{DSHIDMINI, IGFILTER};
use ds3_setup::setup::{self, Controller, Package, Report, Result, SetupError, System};
use ds3_setup::windows::{self, Windows};
use windows_sys::Win32::Foundation::{
    CloseHandle, GENERIC_READ, GENERIC_WRITE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::System::Console::{
    AttachConsole, FreeConsole, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE, SetStdHandle,
};
use windows_sys::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};
use windows_sys::Win32::UI::Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    MB_ICONERROR, MB_ICONWARNING, MB_OK, MB_SETFOREGROUND, MessageBoxW, SW_HIDE,
};

const HELP: &str = "\
ds3-setup: драйверы для ds3-app

  ds3-setup status            что установлено и какой драйвер у геймпада
  ds3-setup install [--yes]   поставить недостающие драйверы
  ds3-setup uninstall [--yes] удалить только то, что поставил ds3-setup

--yes не задаёт вопросов. Права администратора программа попросит сама.
Коды выхода: 0 готово, 3010 готово, но нужна перезагрузка, 1 ошибка, 2 отменено.";

const REBOOT: u32 = 3010;
const FAILED: u32 = 1;
const CANCELLED: u32 = 2;

#[derive(Clone, Copy, PartialEq)]
enum Action {
    Install,
    Uninstall,
}

impl Action {
    fn name(self) -> &'static str {
        match self {
            Self::Install => "install",
            Self::Uninstall => "uninstall",
        }
    }
}

pub fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args.as_slice() {
        ["status"] => status(),
        ["install"] => start(Action::Install, false),
        ["install", "--yes"] => start(Action::Install, true),
        ["uninstall"] => start(Action::Uninstall, false),
        ["uninstall", "--yes"] => start(Action::Uninstall, true),
        // Internal: the app installer runs as administrator and has no console.
        ["install", "--window"] => Ok(run_in_window(Action::Install)),
        ["uninstall", "--window"] => Ok(run_in_window(Action::Uninstall)),
        // Internal: the elevated copy prints to the console of the first one.
        ["install", "--elevated", console] => run_elevated(Action::Install, console),
        ["uninstall", "--elevated", console] => run_elevated(Action::Uninstall, console),
        _ => {
            println!("{HELP}");
            Ok(0)
        }
    };
    let code = result.unwrap_or_else(|error| {
        eprintln!("Ошибка: {error}");
        FAILED
    });
    // `ExitCode` holds only 8 bits.
    if code > 255 {
        process::exit(code as i32);
    }
    ExitCode::from(code as u8)
}

fn status() -> Result<u32> {
    let system = Windows::new()?;
    let packages = system.packages()?;
    for bundle in [&IGFILTER, &DSHIDMINI] {
        match setup::newest(&packages, bundle) {
            Some(package) => println!("{}: {}", bundle.name, package.version),
            None => println!("{}: не установлен", bundle.name),
        }
    }
    let bus = if system.has_bus()? {
        "есть"
    } else {
        "нет"
    };
    println!("ViGEmBus: {bus}");
    print_controllers(&system.controllers()?, &packages);
    Ok(0)
}

fn start(action: Action, confirmed: bool) -> Result<u32> {
    let system = Windows::new()?;
    if action == Action::Install {
        windows::check_windows()?;
        let missing = setup::plan(&system)?;
        for bundle in &missing {
            println!("Будет установлен: {} {}", bundle.name, bundle.version);
        }
        if missing.is_empty() {
            println!("Все драйверы уже есть. Будет проверена настройка DsHidMini.");
        }
        println!("Драйверы других программ останутся на месте.");
    } else {
        println!("Будут удалены только драйверы, которые поставил ds3-setup.");
    }
    if !confirmed && !confirm() {
        println!("Отменено, ничего не изменено.");
        return Ok(CANCELLED);
    }
    if windows::is_admin() {
        run(action)
    } else {
        elevate(action)
    }
}

/// Shows only what the user has to know: errors and warnings.
fn run_in_window(action: Action) -> u32 {
    match perform(action) {
        Ok((report, _)) => {
            if !report.warnings.is_empty() {
                message(&report.warnings.join("\n\n"), MB_ICONWARNING);
            }
            if report.reboot { REBOOT } else { 0 }
        }
        Err(error) => {
            message(&error.to_string(), MB_ICONERROR);
            FAILED
        }
    }
}

fn message(text: &str, icon: u32) {
    let wide = |text: &str| -> Vec<u16> { text.encode_utf16().chain([0]).collect() };
    let (text, title) = (wide(text), wide("ds3-app: драйверы"));
    // SAFETY: both strings are null-terminated and outlive the call.
    unsafe {
        MessageBoxW(
            ptr::null_mut(),
            text.as_ptr(),
            title.as_ptr(),
            MB_OK | MB_SETFOREGROUND | icon,
        );
    }
}

fn run(action: Action) -> Result<u32> {
    let (report, packages) = perform(action)?;
    print_report(&report, &packages);
    Ok(if report.reboot { REBOOT } else { 0 })
}

fn perform(action: Action) -> Result<(Report, Vec<Package>)> {
    let mut system = Windows::new()?;
    let report = match action {
        Action::Install => {
            windows::check_windows()?;
            println!("Устанавливаю, это может занять минуту...");
            setup::install(&mut system)?
        }
        Action::Uninstall => {
            println!("Удаляю, это может занять минуту...");
            setup::uninstall(&mut system)?
        }
    };
    let packages = system.packages()?;
    Ok((report, packages))
}

fn confirm() -> bool {
    print!("Продолжить? (y/n) ");
    let mut answer = String::new();
    io::stdout().flush().is_ok()
        && io::stdin().read_line(&mut answer).is_ok()
        && answer.trim().eq_ignore_ascii_case("y")
}

fn print_report(report: &Report, packages: &[Package]) {
    println!("Готово.");
    print_controllers(&report.controllers, packages);
    for warning in &report.warnings {
        println!("Внимание: {warning}");
    }
    if report.reboot {
        println!("Windows просит перезагрузку.");
    }
}

fn print_controllers(controllers: &[Controller], packages: &[Package]) {
    if controllers.is_empty() {
        println!("Геймпад: не подключён");
    }
    for controller in controllers {
        let driver = if setup::uses(controller, packages, &DSHIDMINI) {
            "DsHidMini"
        } else if controller.provider.is_empty() {
            "без драйвера"
        } else {
            &controller.provider
        };
        print!("Геймпад: {driver} {}", controller.version);
        match controller.problem {
            0 => println!(),
            code => println!(", не работает (код {code} в диспетчере устройств)"),
        }
    }
}

/// Starts this program again as administrator and waits for it.
fn elevate(action: Action) -> Result<u32> {
    let failure = |source| SetupError::Windows {
        action: "Права администратора не получены, ничего не изменено".into(),
        source,
    };
    let wide = |text: &str| -> Vec<u16> { text.encode_utf16().chain([0]).collect() };
    let exe = env::current_exe().map_err(failure)?;
    let exe = wide(&exe.to_string_lossy());
    let verb = wide("runas");
    let args = wide(&format!("{} --elevated {}", action.name(), process::id()));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: verb.as_ptr(),
        lpFile: exe.as_ptr(),
        lpParameters: args.as_ptr(),
        nShow: SW_HIDE,
        ..Default::default()
    };
    // SAFETY: the strings outlive the call. The process handle is ours to close.
    unsafe {
        if ShellExecuteExW(&mut info) == 0 || info.hProcess.is_null() {
            return Err(failure(io::Error::last_os_error()));
        }
        WaitForSingleObject(info.hProcess, INFINITE);
        let mut code = FAILED;
        GetExitCodeProcess(info.hProcess, &mut code);
        CloseHandle(info.hProcess);
        Ok(code)
    }
}

fn run_elevated(action: Action, console: &str) -> Result<u32> {
    if let Ok(pid) = console.parse() {
        use_console_of(pid);
    }
    run(action)
}

/// Without a console, as when the app window started us, only the exit code
/// is seen.
fn use_console_of(pid: u32) {
    let name: Vec<u16> = "CONOUT$".encode_utf16().chain([0]).collect();
    // SAFETY: `name` is null-terminated. The handle stays open for the whole
    // life of the process.
    unsafe {
        FreeConsole();
        if AttachConsole(pid) == 0 {
            return;
        }
        let output = CreateFileW(
            name.as_ptr(),
            GENERIC_READ | GENERIC_WRITE,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            ptr::null(),
            OPEN_EXISTING,
            0,
            ptr::null_mut(),
        );
        if output != INVALID_HANDLE_VALUE {
            SetStdHandle(STD_OUTPUT_HANDLE, output);
            SetStdHandle(STD_ERROR_HANDLE, output);
        }
    }
}
