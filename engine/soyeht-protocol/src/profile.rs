// Generated from contracts/profiles.json. Do not edit.
/// Where a profile keeps its data below the user's data base directory (`/` between
/// components), for each system.
#[derive(Debug, PartialEq, Eq)]
pub struct DataDirectory {
    pub macos: &'static str,
    pub windows: &'static str,
    pub linux: &'static str,
}

impl DataDirectory {
    /// The subpath for the system this program was built for.
    pub const fn native(&self) -> &'static str {
        if cfg!(target_os = "macos") {
            self.macos
        } else if cfg!(windows) {
            self.windows
        } else {
            self.linux
        }
    }
}

/// The values that tell two installed copies of Soyeht apart on one machine.
#[derive(Debug, PartialEq, Eq)]
pub struct Profile {
    pub name: &'static str,
    pub data_directory: DataDirectory,
    pub tcp_port: u16,
    /// The Mac app's name, which is also its file name (`<name>.app`).
    pub mac_app_name: &'static str,
    /// The title of the Mac app's main window.
    pub window_title: &'static str,
    pub macos_app_id: &'static str,
    pub windows_app_id: &'static str,
    pub linux_app_id: &'static str,
    pub engine_launchd_label: &'static str,
    pub ptyd_launchd_label: &'static str,
    pub powerd_launchd_label: &'static str,
    pub engine_systemd_unit: &'static str,
    pub ptyd_systemd_unit: &'static str,
    pub engine_windows_task: &'static str,
    pub ptyd_windows_task: &'static str,
}

pub static DEV: Profile = Profile {
    name: "dev",
    data_directory: DataDirectory {
        macos: "Soyeht.next/dev",
        windows: "Soyeht.next/dev",
        linux: "soyeht-next/dev",
    },
    tcp_port: 8291,
    mac_app_name: "Soyeht Dev",
    window_title: "Soyeht · Dev",
    macos_app_id: "com.soyeht.next.dev.mac",
    windows_app_id: "com.soyeht.next.dev",
    linux_app_id: "com.soyeht.next.dev",
    engine_launchd_label: "com.soyeht.next.dev.engine",
    ptyd_launchd_label: "com.soyeht.next.dev.ptyd",
    powerd_launchd_label: "com.soyeht.next.dev.powerd",
    engine_systemd_unit: "soyeht-next-dev-engine.service",
    ptyd_systemd_unit: "soyeht-next-dev-ptyd.service",
    engine_windows_task: "Soyeht.Next.Dev.Engine",
    ptyd_windows_task: "Soyeht.Next.Dev.Ptyd",
};
pub static PROD: Profile = Profile {
    name: "prod",
    data_directory: DataDirectory {
        macos: "Soyeht.next",
        windows: "Soyeht.next",
        linux: "soyeht-next",
    },
    tcp_port: 8290,
    mac_app_name: "Soyeht Next",
    window_title: "Soyeht",
    macos_app_id: "com.soyeht.next.mac",
    windows_app_id: "com.soyeht.next",
    linux_app_id: "com.soyeht.next",
    engine_launchd_label: "com.soyeht.next.engine",
    ptyd_launchd_label: "com.soyeht.next.ptyd",
    powerd_launchd_label: "com.soyeht.next.powerd",
    engine_systemd_unit: "soyeht-next-engine.service",
    ptyd_systemd_unit: "soyeht-next-ptyd.service",
    engine_windows_task: "Soyeht.Next.Engine",
    ptyd_windows_task: "Soyeht.Next.Ptyd",
};

pub static PROFILES: [&Profile; 2] = [&DEV, &PROD];
/// The environment variable that names the profile of a running program.
pub const SELECTION_ENV: &str = "SOYEHT_PROFILE";
/// The profile a build defaults to when `SELECTION_ENV` is unset: the value of this variable
/// when the program was compiled.
pub const BUILD_PROFILE: Option<&str> = option_env!("SOYEHT_BUILD_PROFILE");
pub const ENGINE_SOCKET: &str = "engine.sock";
pub const PTYD_SOCKET: &str = "ptyd.sock";
/// The Keychain service of the voice provider keys the Apple apps save, one for both profiles.
pub const MAC_VOICE_KEY_SERVICE: &str = "com.soyeht.next.voice-provider-keys";
/// The Keychain service of the access a device keeps for an engine it paired with, one for both
/// profiles: the phone's one, and a computer's for each saved machine (contract 22, section 5).
pub const PAIRED_CREDENTIAL_SERVICE: &str = "com.soyeht.next.dev.ios.identity";
/// Before a saved machine's id, the account of its item in that service.
pub const PAIRED_MACHINE_ACCOUNT_PREFIX: &str = "paired-machine-";
/// The file the engine's output is appended to, in the `logs` folder of the data directory.
pub const ENGINE_LOG: &str = "engine.log";
/// The file the supervisor's output is appended to, beside [`ENGINE_LOG`].
pub const PTYD_LOG: &str = "ptyd.log";
/// The file the desktop client writes its log lines to, beside [`ENGINE_LOG`].
pub const DESKTOP_LOG: &str = "desktop.log";
