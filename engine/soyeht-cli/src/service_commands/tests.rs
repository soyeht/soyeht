use super::*;
use soyeht_platform::testing::scratch_dir;
use soyeht_service::CommandOutput;

/// A Windows scheduler that does what it is told, beside a PowerShell that says nothing.
struct Silent;

impl Commands for Silent {
    fn run(&self, program: &str, _: &[&str]) -> soyeht_service::Result<CommandOutput> {
        Ok(CommandOutput {
            success: program == "schtasks",
            stderr: "no answer\na page of detail".into(),
            ..CommandOutput::default()
        })
    }
}

#[test]
fn a_command_that_worked_is_reported_with_a_warning_when_nobody_says_how_things_are() {
    let root = scratch_dir("next-report");
    let layout = Layout {
        system: System::Windows,
        profile: &soyeht_protocol::profile::PROD,
        data: root.join("data-next"),
        home: root.join("home"),
        config_home: None,
        user_id: "S-1-5-21-1-2-3-1001".into(),
        user_name: Some("alex".into()),
    };
    for program in [
        "soyeht-ptyd.exe",
        "soyeht-engine.exe",
        "soyeht-service-host.exe",
    ] {
        std::fs::write(root.join(program), "program").unwrap();
    }
    let manager = Manager::new(&layout, &Silent);
    let both = Component::START_ORDER;
    let read = |report: Value| serde_json::from_value::<ServiceReport>(report).unwrap();

    manager.install(&root, &both).unwrap();
    let installed = read(report(&manager, &both).unwrap());
    // What the installer and the window's switch look at.
    assert_eq!(installed.registered(), (2, 2));
    let warning = installed.warning.unwrap();
    assert!(
        warning.contains("does not answer") && warning.ends_with("no answer"),
        "{warning}"
    );
    // On Windows, `schtasks` confirmed both tasks exist even when PowerShell does not answer.
    let _running =
        soyeht_platform::fs::lock_singleton(&layout.data, soyeht_platform::fs::ENGINE_LOCK)
            .unwrap();
    let mut status_value = status_report(&manager, layout.system, &both).unwrap();
    add_current(&manager, &mut status_value, &root).unwrap();
    let status = read(status_value);
    assert_eq!(status.registered(), (2, 2));
    assert_eq!(
        status
            .services
            .iter()
            .map(|service| (service.component.as_str(), service.running, service.current))
            .collect::<Vec<_>>(),
        [("ptyd", false, Some(true)), ("engine", true, Some(true))]
    );
    let status_warning = status.warning.unwrap();
    assert!(
        status_warning.contains("does not answer") && status_warning.ends_with("no answer"),
        "{status_warning}"
    );
    drop(_running);

    // On Linux, an unreachable service manager is still an error for `service status`.
    let linux = Layout {
        system: System::Linux,
        ..layout.clone()
    };
    let linux_manager = Manager::new(&linux, &Silent);
    let unit = soyeht_platform::program::unit::user_directory(&linux.home, None)
        .join(linux_manager.seen(Component::Ptyd).name);
    std::fs::create_dir_all(unit.parent().unwrap()).unwrap();
    std::fs::write(&unit, "[Unit]\n").unwrap();
    assert!(status_report(&linux_manager, System::Linux, &both).is_err());

    manager.uninstall(&both).unwrap();
    let removed = read(report(&manager, &both).unwrap());
    assert_eq!(removed.registered(), (0, 2));
    std::fs::remove_dir_all(root).unwrap();
}
