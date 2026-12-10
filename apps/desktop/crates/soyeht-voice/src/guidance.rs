//! What the person is told, and offered, when the voice cannot start for a reason they can fix
//! themselves: a microphone the system keeps from the app, no microphone, a system library the
//! speech models need. Each sentence names the exact place to go, in the words of the system's own
//! settings, and where the system allows it a button opens that place (`Remedy`).
//!
//! The Mac says the same things in its own words ("Allow the microphone for Soyeht in System
//! Settings to dictate.", "There is no microphone to listen with."); these sentences keep the
//! start of each and name Windows' and Linux's place instead.
//!
//! The sentences come from here and nowhere else. A failure the person can fix is a `Help`: the audio
//! and the models give a kind of failure (`AudioError`, `SpeechModelError`) that names its `Help`, the
//! sentence is `Help::text`, the loop carries the `Help` beside the sentence it shows, and the pane asks
//! it for its button (`Help::remedy`), so a sentence and its button are paired by the kind and not by
//! the words. No sentence holds a path, a device name or a message of the system.

/// The operating system whose words are used. Passed explicitly so a test can ask for each.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum System {
    Windows,
    Linux,
    Other,
}

impl System {
    /// The system this build runs on.
    pub const fn current() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else if cfg!(target_os = "linux") {
            Self::Linux
        } else {
            Self::Other
        }
    }
}

/// A button that takes the person to the place that fixes a failure: a page of the system's
/// settings or an official download. `address` is opened with the system's own handler.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Remedy {
    pub label: &'static str,
    pub address: String,
}

/// The Windows page of the microphone's privacy settings (Settings > Privacy & security >
/// Microphone), which holds "Microphone access" and "Let desktop apps access your microphone".
const WINDOWS_MICROPHONE_SETTINGS: &str = "ms-settings:privacy-microphone";
/// The Windows page where the input device is chosen (Settings > System > Sound).
const WINDOWS_SOUND_SETTINGS: &str = "ms-settings:sound";
/// Where Microsoft keeps the latest supported Visual C++ Redistributable, which serves the 14.x runtime
/// that the ONNX Runtime imports (`MSVCP140`, `VCRUNTIME140`): the address without its scheme, as the
/// person reads it, and the file of this build's processor.
const VC_REDIST_FOLDER: &str = "aka.ms/vs/17/release";
#[cfg(target_arch = "aarch64")]
const VC_REDIST_FILE: &str = "vc_redist.arm64.exe";
#[cfg(not(target_arch = "aarch64"))]
const VC_REDIST_FILE: &str = "vc_redist.x64.exe";

/// What the person can fix themselves, and so what the line under the stage says and offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Help {
    /// The system keeps the microphone from the app.
    MicrophoneDenied,
    /// There is no microphone, or none turned on.
    NoMicrophone,
    /// The ONNX Runtime cannot load because a library it imports is missing (on Windows, the Visual C++
    /// runtime, which the runtime's own wheel does not carry).
    RuntimeLibrary,
}

impl Help {
    /// The sentence, in the words of `system`'s own settings.
    pub fn text(self, system: System) -> String {
        match (self, system) {
            (Self::MicrophoneDenied, System::Windows) => "Allow the microphone for Soyeht in Settings > Privacy & security > Microphone: turn on Microphone access and Let desktop apps access your microphone.".to_owned(),
            (Self::MicrophoneDenied, System::Linux) => "Soyeht cannot open the microphone. Check that PipeWire or PulseAudio is running and that your session may use audio (on a system with no login session, your account may need to be in the audio group), then try again.".to_owned(),
            (Self::MicrophoneDenied, System::Other) => "The system does not let Soyeht use the audio device.".to_owned(),
            (Self::NoMicrophone, System::Windows) => "There is no microphone to listen with. Plug one in or turn it on in Settings > System > Sound > Input, then try again.".to_owned(),
            (Self::NoMicrophone, System::Linux) => "There is no microphone to listen with. Plug one in or choose one under Input in your system's sound settings, then try again.".to_owned(),
            (Self::NoMicrophone, System::Other) => "There is no microphone to listen with.".to_owned(),
            (Self::RuntimeLibrary, System::Windows) => format!("The voice models need the Microsoft Visual C++ Redistributable, which this computer may be missing or have too old a version of. Install the latest from {VC_REDIST_FOLDER}/{VC_REDIST_FILE}, then try again."),
            (Self::RuntimeLibrary, System::Linux | System::Other) => "The ONNX Runtime needs a system library that this computer does not have.".to_owned(),
        }
    }

    /// The button that goes with the sentence on `system`: Linux has no page to open for any of them,
    /// and Windows has one for each.
    pub fn remedy(self, system: System) -> Option<Remedy> {
        if system != System::Windows {
            return None;
        }
        let (label, address) = match self {
            Self::MicrophoneDenied => (
                "Open microphone settings",
                WINDOWS_MICROPHONE_SETTINGS.to_owned(),
            ),
            Self::NoMicrophone => ("Open sound settings", WINDOWS_SOUND_SETTINGS.to_owned()),
            Self::RuntimeLibrary => (
                "Download it from Microsoft",
                format!("https://{VC_REDIST_FOLDER}/{VC_REDIST_FILE}"),
            ),
        };
        Some(Remedy { label, address })
    }
}

/// The sentence in the words of the system this build runs on, as the failures that name a `Help` say it.
impl std::fmt::Display for Help {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.text(System::current()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SYSTEMS: [System; 3] = [System::Windows, System::Linux, System::Other];
    const HELPS: [Help; 3] = [
        Help::MicrophoneDenied,
        Help::NoMicrophone,
        Help::RuntimeLibrary,
    ];

    #[test]
    fn windows_names_the_exact_settings_and_both_switches_of_the_microphone() {
        let text = Help::MicrophoneDenied.text(System::Windows);
        assert!(text.contains("Settings > Privacy & security > Microphone"));
        assert!(text.contains("Microphone access"));
        assert!(text.contains("Let desktop apps access your microphone"));
        // The Mac's sentence begins the same way.
        assert!(text.starts_with("Allow the microphone for Soyeht in"));
        assert!(
            Help::NoMicrophone
                .text(System::Windows)
                .contains("Settings > System > Sound > Input")
        );
    }

    #[test]
    fn linux_names_the_sound_server_and_where_the_microphone_is_chosen_and_the_group_only_as_a_maybe()
     {
        let text = Help::MicrophoneDenied.text(System::Linux);
        assert!(
            text.contains("PipeWire or PulseAudio") && text.contains("your session may use audio")
        );
        assert!(
            text.contains("may need to be in the audio group"),
            "with a login session, access comes from the session and not from a group"
        );
        assert!(Help::NoMicrophone.text(System::Linux).contains("Input"));
        for system in SYSTEMS {
            assert!(
                Help::NoMicrophone
                    .text(system)
                    .starts_with("There is no microphone to listen with.")
            );
        }
    }

    #[test]
    fn a_visual_cpp_runtime_that_may_be_missing_or_old_says_what_to_install_and_the_official_address()
     {
        let text = Help::RuntimeLibrary.text(System::Windows);
        assert!(text.contains("Microsoft Visual C++ Redistributable"));
        assert!(text.contains("missing or have too old"));
        assert!(text.contains("aka.ms/vs/17/release/vc_redist."));
        assert!(
            !Help::RuntimeLibrary
                .text(System::Linux)
                .contains("Visual C++")
        );
    }

    #[test]
    fn the_address_in_the_sentence_and_the_one_the_button_opens_are_one_address_and_one_processor()
    {
        let remedy = Help::RuntimeLibrary.remedy(System::Windows).unwrap();
        let shown = Help::RuntimeLibrary.text(System::Windows);
        assert!(shown.contains(remedy.address.strip_prefix("https://").unwrap()));
        let arm = cfg!(target_arch = "aarch64");
        assert_eq!(remedy.address.ends_with("vc_redist.arm64.exe"), arm);
        assert_eq!(remedy.address.ends_with("vc_redist.x64.exe"), !arm);
    }

    #[test]
    fn only_windows_has_a_button_and_each_help_has_its_own() {
        let windows = System::Windows;
        let addresses: Vec<String> = HELPS
            .iter()
            .map(|help| help.remedy(windows).unwrap().address)
            .collect();
        assert_eq!(addresses[0], "ms-settings:privacy-microphone");
        assert_eq!(addresses[1], "ms-settings:sound");
        assert!(addresses[2].starts_with("https://aka.ms/vs/17/release/vc_redist."));
        for help in HELPS {
            for system in [System::Linux, System::Other] {
                assert_eq!(help.remedy(system), None);
            }
        }
    }

    #[test]
    fn a_sentence_does_not_hold_a_path_or_a_device() {
        for system in SYSTEMS {
            for help in HELPS {
                let text = help.text(system);
                assert!(!text.contains('\\'), "{text}");
                assert!(!text.contains('/') || text.contains("aka.ms/"), "{text}");
            }
        }
    }
}
