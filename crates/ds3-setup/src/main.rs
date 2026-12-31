//! Command line of the driver installer. The only part of ds3-app that runs
//! as administrator.

#[cfg(windows)]
mod app;

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    app::main()
}

#[cfg(not(windows))]
fn main() {
    eprintln!("ds3-setup runs on Windows only");
}
