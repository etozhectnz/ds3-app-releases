//! Console tool that checks the driver chain before the real app exists.

#[cfg(windows)]
mod app;

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    app::main()
}

#[cfg(not(windows))]
fn main() {
    eprintln!("ds3-probe runs on Windows only");
}
