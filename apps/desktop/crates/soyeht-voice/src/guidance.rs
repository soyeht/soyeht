//! What the person is told, and offered, when the voice cannot start for a reason they can fix
//! themselves: a microphone the system keeps from the app, no microphone, a system library the
//! speech models need. Each sentence names the exact place to go, in the words of the system's own
//! settings, and where the system allows it a button opens that place (`Remedy`).
//!
//! The Mac says the same things in its own words ("Allow the microphone for Soyeht in System
//! Settings to dictate.", "There is no microphone to listen with."); these sentences keep the
//! start of each and name Windows' and Linux's place instead.
//!
//! The sentences come from here and nowhere else: the audio and the models give a kind of failure
//! (`AudioError`, `SpeechModelError`), their `Display` asks this module, and the pane asks
//! `remedy_for` whether the sentence it shows has a button, so a sentence and its button cannot
//! drift apart. No sentence holds a path, a device name or a message of the system.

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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Remedy {
    pub label: &'static str,
    pub address: &'static str,
}

/// The Windows page of the microphone's privacy settings (Settings > Privacy & security >
/// Microphone), which holds "Microphone access" and "Let desktop apps access your microphone".
pub const WINDOWS_MICROPHONE_SETTINGS: &str = "ms-settings:privacy-microphone";
/// The Windows page where the input device is chosen (Settings > System > Sound).
pub const WINDOWS_SOUND_SETTINGS: &str = "ms-settings:sound";
/// Microsoft's own addresses of the latest supported Visual C++ Redistributable, which serve the
/// 14.x runtime that the ONNX Runtime imports (`MSVCP140`, `VCRUNTIME140`).
pub const VC_REDIST_X64: &str = "https://aka.ms/vs/17/release/vc_redist.x64.exe";
pub const VC_REDIST_ARM64: &str = "https://aka.ms/vs/17/release/vc_redist.arm64.exe";

const DENIED_WINDOWS: &str = "Allow the microphone for Soyeht in Settings > Privacy & security > Microphone: turn on Microphone access and Let desktop apps access your microphone.";
const DENIED_LINUX: &str = "Soyeht cannot open the microphone. Check that your account can use audio (it is in the audio group and PipeWire or PulseAudio is running), then try again.";
const DENIED_OTHER: &str = "The system does not let Soyeht use the audio device.";
const NO_MICROPHONE_WINDOWS: &str = "There is no microphone to listen with. Plug one in or turn it on in Settings > System > Sound > Input, then try again.";
const NO_MICROPHONE_LINUX: &str = "There is no microphone to listen with. Plug one in or choose one under Input in your system's sound settings, then try again.";
const NO_MICROPHONE_OTHER: &str = "There is no microphone to listen with.";
const RUNTIME_WINDOWS_X64: &str = "The voice models need the Microsoft Visual C++ Redistributable, which this computer does not have. Install it from aka.ms/vs/17/release/vc_redist.x64.exe, then try again.";
const RUNTIME_WINDOWS_ARM64: &str = "The voice models need the Microsoft Visual C++ Redistributable, which this computer does not have. Install it from aka.ms/vs/17/release/vc_redist.arm64.exe, then try again.";
const RUNTIME_OTHER: &str =
    "The ONNX Runtime needs a system library that this computer does not have.";

/// The sentence for a microphone that the system keeps from the app.
pub fn microphone_denied(system: System) -> &'static str {
    match system {
        System::Windows => DENIED_WINDOWS,
        System::Linux => DENIED_LINUX,
        System::Other => DENIED_OTHER,
    }
}

/// The sentence for a computer with no microphone, or none turned on.
pub fn no_microphone(system: System) -> &'static str {
    match system {
        System::Windows => NO_MICROPHONE_WINDOWS,
        System::Linux => NO_MICROPHONE_LINUX,
        System::Other => NO_MICROPHONE_OTHER,
    }
}

/// The sentence for the ONNX Runtime that cannot load because a library it imports is missing
/// (on Windows, the Visual C++ runtime, which the runtime's own wheel does not carry).
pub fn missing_runtime_library(system: System) -> &'static str {
    match system {
        System::Windows if cfg!(target_arch = "aarch64") => RUNTIME_WINDOWS_ARM64,
        System::Windows => RUNTIME_WINDOWS_X64,
        System::Linux | System::Other => RUNTIME_OTHER,
    }
}

/// The button that goes with `text` when `text` is one of the sentences above on `system`, or
/// none: Linux has no page to open for any of them, and Windows has one for each.
pub fn remedy_for(text: &str, system: System) -> Option<Remedy> {
    if system != System::Windows {
        return None;
    }
    if text == microphone_denied(system) {
        Some(Remedy {
            label: "Open microphone settings",
            address: WINDOWS_MICROPHONE_SETTINGS,
        })
    } else if text == no_microphone(system) {
        Some(Remedy {
            label: "Open sound settings",
            address: WINDOWS_SOUND_SETTINGS,
        })
    } else if text == missing_runtime_library(system) {
        Some(Remedy {
            label: "Download it from Microsoft",
            address: if cfg!(target_arch = "aarch64") {
                VC_REDIST_ARM64
            } else {
                VC_REDIST_X64
            },
        })
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SYSTEMS: [System; 3] = [System::Windows, System::Linux, System::Other];

    #[test]
    fn windows_names_the_exact_settings_and_both_switches_of_the_microphone() {
        let text = microphone_denied(System::Windows);
        assert!(text.contains("Settings > Privacy & security > Microphone"));
        assert!(text.contains("Microphone access"));
        assert!(text.contains("Let desktop apps access your microphone"));
        // The Mac's sentence begins the same way.
        assert!(text.starts_with("Allow the microphone for Soyeht in"));
        assert!(no_microphone(System::Windows).contains("Settings > System > Sound > Input"));
    }

    #[test]
    fn linux_names_the_account_and_the_sound_server_and_where_the_microphone_is_chosen() {
        let text = microphone_denied(System::Linux);
        assert!(text.contains("audio group") && text.contains("PipeWire or PulseAudio"));
        assert!(no_microphone(System::Linux).contains("Input"));
        for system in SYSTEMS {
            assert!(no_microphone(system).starts_with("There is no microphone to listen with."));
        }
    }

    #[test]
    fn a_missing_visual_cpp_runtime_says_what_to_install_and_the_official_address() {
        let text = missing_runtime_library(System::Windows);
        assert!(text.contains("Microsoft Visual C++ Redistributable"));
        assert!(text.contains("aka.ms/vs/17/release/vc_redist."));
        assert!(!missing_runtime_library(System::Linux).contains("Visual C++"));
    }

    #[test]
    fn only_windows_has_a_button_and_each_sentence_has_its_own() {
        let windows = System::Windows;
        let settings = remedy_for(microphone_denied(windows), windows).unwrap();
        assert_eq!(settings.address, "ms-settings:privacy-microphone");
        let sound = remedy_for(no_microphone(windows), windows).unwrap();
        assert_eq!(sound.address, "ms-settings:sound");
        let runtime = remedy_for(missing_runtime_library(windows), windows).unwrap();
        assert!(
            runtime
                .address
                .starts_with("https://aka.ms/vs/17/release/vc_redist.")
        );
        for text in [
            microphone_denied(System::Linux),
            no_microphone(System::Linux),
            microphone_denied(System::Other),
        ] {
            for system in [System::Linux, System::Other] {
                assert_eq!(remedy_for(text, system), None);
            }
        }
        // A sentence that is not one of these has no button.
        assert_eq!(remedy_for("The audio device stopped.", windows), None);
    }

    #[test]
    fn a_sentence_does_not_hold_a_path_or_a_device() {
        for system in SYSTEMS {
            for text in [
                microphone_denied(system),
                no_microphone(system),
                missing_runtime_library(system),
            ] {
                assert!(!text.contains(['\\', '/']) || text.contains("aka.ms/"));
            }
        }
    }
}
