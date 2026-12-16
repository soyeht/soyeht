//! What the application says about the graphics stack, so that a machine without a graphics
//! card (a virtual machine, a remote session) is told what to install instead of being left
//! with a window that never appears.
//!
//! GPUI draws through Vulkan, or OpenGL when there is no Vulkan driver. Without a card, Mesa's
//! software renderer (llvmpipe, in the Vulkan driver package) does the drawing. It is slow, and
//! it compiles every shader on the CPU through LLVM, so a Mesa and LLVM pair with a code
//! generation bug takes the whole process down on the first frame (Fedora 44 on arm64 with
//! Mesa 26.0.3 and LLVM 22.1.8 does; Mesa 26.2.4 does not).
//!
//! Drawing on the processor is not a failure, so the window's chrome says nothing about it: the
//! renderer is one log line for support (`desktop.software_renderer`), and Preferences shows a
//! sentence under Setup (`software_note`), with the packages that keep Mesa current. A window
//! that cannot open at all tells the person what to install.

use gpui::GpuSpecs;
use soyeht_platform::log::Line;
use std::fmt::Display;

/// The packages that provide the Vulkan driver, with Mesa's software renderer, per distribution.
const DRIVER_PACKAGES: &str = "mesa-vulkan-drivers on Fedora and Ubuntu, vulkan-swrast on Arch";

/// The line printed when the window cannot be opened.
pub(crate) fn open_failure(error: &dyn Display, linux: bool) -> String {
    let mut text = format!("soyeht: the window could not be opened: {error}");
    if linux {
        text.push_str(&format!(
            "\nsoyeht: the window needs a Vulkan or OpenGL driver and a Wayland or X11 session. \
             Install the driver ({DRIVER_PACKAGES}) and update Mesa, then start again."
        ));
    }
    text
}

/// What Setup shows, under "Graphics", when the window draws on the processor: the sentence the
/// log line of [`log_software_renderer`] stands for. `None` on a card.
pub(crate) fn software_note(specs: Option<&GpuSpecs>) -> Option<String> {
    let specs = specs.filter(|specs| specs.is_software_emulated)?;
    Some(format!(
        "Drawing on a software renderer: {}, {}. It is slow, and an old Mesa can crash on \
         it: keep the Mesa driver up to date ({DRIVER_PACKAGES}).",
        specs.device_name, specs.driver_info
    ))
}

/// The log line that names the renderer when the window draws on the processor. `None` on a card.
fn software_renderer_line(specs: Option<&GpuSpecs>) -> Option<Line> {
    let specs = specs.filter(|specs| specs.is_software_emulated)?;
    Some(
        Line::new("desktop.software_renderer")
            .field("device", &specs.device_name)
            .field("driver", &specs.driver_info),
    )
}

/// Logs the renderer once the window exists, when it draws on the processor. Nothing else: the
/// chrome of the window does not show it (Setup does: `software_note`).
pub(crate) fn log_software_renderer(specs: Option<&GpuSpecs>) {
    if let Some(line) = software_renderer_line(specs) {
        line.emit();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn specs(software: bool) -> GpuSpecs {
        GpuSpecs {
            is_software_emulated: software,
            device_name: "llvmpipe (LLVM 22.1.8, 128 bits)".into(),
            driver_name: "llvmpipe".into(),
            driver_info: "Mesa 26.0.3 (LLVM 22.1.8)".into(),
        }
    }

    #[test]
    fn setup_says_it_only_for_a_software_renderer_and_names_the_device_and_the_packages() {
        assert_eq!(software_note(Some(&specs(false))), None);
        assert_eq!(software_note(None), None);
        let note = software_note(Some(&specs(true))).expect("a note");
        assert!(note.contains("llvmpipe (LLVM 22.1.8, 128 bits)"));
        assert!(note.contains("Mesa 26.0.3 (LLVM 22.1.8)"));
        assert!(note.contains(DRIVER_PACKAGES));
    }

    #[test]
    fn a_card_logs_nothing() {
        assert!(software_renderer_line(Some(&specs(false))).is_none());
        assert!(software_renderer_line(None).is_none());
    }

    #[test]
    fn a_software_renderer_is_one_event_with_its_device_and_driver() {
        let line = software_renderer_line(Some(&specs(true))).expect("an event");
        assert_eq!(
            line.json(),
            r#"{"event":"desktop.software_renderer","device":"llvmpipe (LLVM 22.1.8, 128 bits)","driver":"Mesa 26.0.3 (LLVM 22.1.8)"}"#
        );
    }

    #[test]
    fn only_linux_gets_the_driver_advice() {
        let linux = open_failure(&"No GPU adapters found", true);
        assert_eq!(
            linux,
            "soyeht: the window could not be opened: No GPU adapters found\n\
             soyeht: the window needs a Vulkan or OpenGL driver and a Wayland or X11 session. \
             Install the driver (mesa-vulkan-drivers on Fedora and Ubuntu, vulkan-swrast on Arch) \
             and update Mesa, then start again."
        );
        let other = open_failure(&"No GPU adapters found", false);
        assert_eq!(
            other,
            "soyeht: the window could not be opened: No GPU adapters found"
        );
    }
}
