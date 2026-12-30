//! A registered service whose program is gone (contract 13, section 5).

use super::{tests::BOTH, *};
use crate::{
    commands::fake::{Recorder, no, ok, state},
    layout::test_layout,
    testing::Scratch,
};

/// `system`'s services installed from a folder, then the engine's program removed from it.
fn engine_program_removed(
    system: System,
    label: &str,
    installer: &Recorder,
) -> (Scratch, Layout, std::path::PathBuf) {
    let folder = std::env::temp_dir().join(format!(
        "next-service-programs-{label}-{}",
        std::process::id()
    ));
    fs::create_dir_all(&folder).unwrap();
    for name in ["soyeht-ptyd", "soyeht-engine"] {
        fs::write(folder.join(name), b"program").unwrap();
    }
    let scratch = Scratch::new(label);
    let layout = test_layout(system, &scratch.0);
    Manager::new(&layout, installer)
        .install(&folder, &BOTH)
        .unwrap();
    fs::remove_file(folder.join("soyeht-engine")).unwrap();
    (scratch, layout, folder)
}

fn assert_missing(result: Result<()>) {
    assert!(
        matches!(&result, Err(Error::ProgramMissing(program)) if program.ends_with("soyeht-engine")),
        "{result:?}"
    );
}

#[test]
fn linux_start_refuses_a_unit_whose_program_is_gone_instead_of_reporting_success() {
    let (_scratch, layout, folder) =
        engine_program_removed(System::Linux, "linux-start-gone", &Recorder::default());
    let engine = layout.profile.engine_systemd_unit;
    let inactive = Recorder::answering(move |call| {
        if call.contains(&"is-active") && call.contains(&engine) {
            state("inactive")
        } else {
            ok("enabled")
        }
    });
    assert_missing(Manager::new(&layout, &inactive).start(&[Component::Engine]));
    assert!(!inactive.lines().join("\n").contains(" start "));
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn macos_start_refuses_an_agent_whose_program_is_gone_instead_of_reporting_success() {
    let (_scratch, layout, folder) = engine_program_removed(
        System::Macos,
        "mac-start-gone",
        &Recorder::answering(|_| ok("state = running")),
    );
    let idle = Recorder::answering(|_| no());
    assert_missing(Manager::new(&layout, &idle).start(&[Component::Engine]));
    let lines = idle.lines().join("\n");
    assert!(
        !lines.contains("bootstrap") && !lines.contains("kickstart"),
        "{lines}"
    );
    // The supervisor's program is still there, so it starts as before.
    Manager::new(&layout, &Recorder::answering(|_| ok("state = running")))
        .start(&[Component::Ptyd])
        .unwrap();
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn windows_start_refuses_a_task_whose_host_or_program_is_gone() {
    let folder = std::env::temp_dir().join(format!(
        "next-service-programs-win-start-gone-{}",
        std::process::id()
    ));
    fs::create_dir_all(&folder).unwrap();
    for name in [
        "soyeht-ptyd.exe",
        "soyeht-engine.exe",
        "soyeht-service-host.exe",
    ] {
        fs::write(folder.join(name), b"program").unwrap();
    }
    let scratch = Scratch::new("win-start-gone");
    let layout = test_layout(System::Windows, &scratch.0);
    let stopped = || tests::task_scheduler("stopped\r\n");
    Manager::new(&layout, &stopped())
        .install(&folder, &BOTH)
        .unwrap();

    // Missing target program refuses before running the task.
    fs::remove_file(folder.join("soyeht-engine.exe")).unwrap();
    let missing_engine = stopped();
    let result = Manager::new(&layout, &missing_engine).start(&[Component::Engine]);
    assert!(
        matches!(&result, Err(Error::ProgramMissing(p)) if p.ends_with("soyeht-engine.exe")),
        "{result:?}"
    );
    assert!(!tests::mentions(&missing_engine, "/Run"));

    // Supervisor still has both host and program, so it starts.
    let ptyd_ok = stopped();
    Manager::new(&layout, &ptyd_ok)
        .start(&[Component::Ptyd])
        .unwrap();
    assert!(tests::mentions(&ptyd_ok, "/Run"));

    // Missing service host also refuses before running the task.
    fs::remove_file(folder.join("soyeht-service-host.exe")).unwrap();
    let missing_host = stopped();
    let result = Manager::new(&layout, &missing_host).start(&[Component::Ptyd]);
    assert!(
        matches!(&result, Err(Error::ProgramMissing(p)) if p.ends_with("soyeht-service-host.exe")),
        "{result:?}"
    );
    assert!(!tests::mentions(&missing_host, "/Run"));
    fs::remove_dir_all(&folder).unwrap();
}
