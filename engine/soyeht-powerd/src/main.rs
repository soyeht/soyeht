//! `soyeht-powerd`: see the library. Started by launchd with
//! `--label <the helper's label> --engine-identifier <the engine's signing identifier>`.

#[cfg(target_os = "macos")]
fn main() -> std::process::ExitCode {
    soyeht_powerd::macos::run(std::env::args().skip(1))
}

#[cfg(not(target_os = "macos"))]
fn main() -> std::process::ExitCode {
    soyeht_platform::log::event("powerd.unsupported", &[]);
    std::process::ExitCode::FAILURE
}
