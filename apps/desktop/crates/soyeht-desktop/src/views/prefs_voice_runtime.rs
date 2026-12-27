//! The ONNX Runtime card of the Voice panel, under the models that run on it: what it is, its licence,
//! its state, and the buttons the state offers. Remove says what will stop working and asks again; a
//! folder that will not load shows the loader's own sentence, and Install is the repair.

use super::cards::Role;
use super::prefs_voice::{
    WAITING, action_button, caption, card, heading, line_with, progress_bar, stacked,
};
use super::ui::{column, row};
use crate::theme::{Palette, space};
use crate::voice_models::VoiceModels;
use crate::voice_models::runtime::{RuntimeRow, Standing};
use crate::workbench::Workbench;
use gpui::{AnyElement, Context, Div, Stateful, prelude::*, px};
use soyeht_protocol::client_policy;
use std::sync::Arc;

const SUMMARY: &str = "The file the models above run on, from Microsoft's onnxruntime package. It is checked against its published hash before it is used, and the avatar build uses it too.";
const REPAIR: &str =
    "Install takes out what does not belong, and fetches the runtime again only if it must.";
const UNAVAILABLE: &str = "Needs Windows or Linux on an x86-64 or Arm64 processor.";

/// The card of the runtime.
pub(super) fn runtime_card(
    runtime: &RuntimeRow,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    let status = match &runtime.standing {
        Standing::Unsupported => caption(UNAVAILABLE, palette.secondary),
        Standing::Installing(fraction) => installing(*fraction, runtime, palette),
        Standing::Installed => installed(runtime, palette, cx),
        Standing::Repair(sentence) => {
            let said = format!("It cannot be used: {sentence}.");
            let repair = offer(REPAIR, Press::Install, runtime, palette, cx);
            stacked(caption(&said, palette.danger()), repair)
        }
        Standing::Failed(reason) => {
            let retry = offer(&runtime.offer, Press::Retry, runtime, palette, cx);
            stacked(caption(reason, palette.danger()), retry)
        }
        Standing::NotInstalled => offer(&runtime.offer, Press::Install, runtime, palette, cx),
    };
    card(palette, "voice-runtime".into())
        .child(
            column()
                .gap(px(space::X4))
                .child(heading("Runtime \u{b7} ONNX Runtime".to_owned()))
                .child(caption(SUMMARY, palette.secondary)),
        )
        .child(status)
        .children(
            runtime.removal_failure.as_ref().map(|failure| {
                caption(&format!("Could not remove it: {failure}"), palette.danger())
            }),
        )
        .child(caption(
            &format!("Licence: {}", runtime.license),
            palette.secondary,
        ))
        .into_any_element()
}

/// The presses of the card: each is a key, a look and what it runs.
#[derive(Clone, Copy)]
enum Press {
    Install,
    Retry,
    Remove,
    RemoveAnyway,
    Keep,
}

fn runtime_button(
    press: Press,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> Stateful<Div> {
    let (key, role, label, action): (&'static str, Role, &'static str, fn(&Arc<VoiceModels>)) =
        match press {
            Press::Install => (
                "voice-runtime-install",
                Role::Primary,
                "Install",
                VoiceModels::install_runtime,
            ),
            Press::Retry => (
                "voice-runtime-install",
                Role::Secondary,
                client_policy::RETRY,
                VoiceModels::install_runtime,
            ),
            Press::Remove => (
                "voice-runtime-remove",
                Role::Destructive,
                "Remove download",
                VoiceModels::remove_runtime,
            ),
            Press::RemoveAnyway => (
                "voice-runtime-remove",
                Role::Destructive,
                "Remove anyway",
                VoiceModels::remove_runtime,
            ),
            Press::Keep => ("voice-runtime-keep", Role::Secondary, "Keep it", |models| {
                models.keep_runtime()
            }),
        };
    action_button(key.into(), role, label, palette, cx, action)
}

/// What an install that has not started offers: its size and where it comes from, then the button, or
/// the wait while a model downloads.
fn offer(
    line: &str,
    press: Press,
    runtime: &RuntimeRow,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> Div {
    let end = if runtime.busy {
        caption(WAITING, palette.secondary)
    } else {
        row().child(runtime_button(press, palette, cx))
    };
    stacked(caption(line, palette.secondary), end)
}

fn installing(fraction: f32, runtime: &RuntimeRow, palette: &'static Palette) -> Div {
    let percent = (fraction * 100.0).round();
    let size = runtime
        .offer
        .split("Downloads ")
        .nth(1)
        .map_or("", |rest| rest.split(" from ").next().unwrap_or(""));
    stacked(
        progress_bar(palette, fraction),
        caption(
            &format!("Downloading {percent}% of {size}"),
            palette.secondary,
        ),
    )
}

/// Installed: what it is for, and Remove, which asks again after saying what will stop.
fn installed(runtime: &RuntimeRow, palette: &'static Palette, cx: &mut Context<Workbench>) -> Div {
    // Removing the runtime while a model downloads races it, so hide Remove until it ends.
    if runtime.busy {
        return caption("Installed. Works offline.", palette.secondary);
    }
    let Some(stops) = &runtime.removal_asked else {
        let remove = runtime_button(Press::Remove, palette, cx);
        return line_with("Installed. Works offline.", palette.secondary, [remove]);
    };
    let keep = runtime_button(Press::Keep, palette, cx);
    let confirm = runtime_button(Press::RemoveAnyway, palette, cx);
    line_with(stops, palette.warning(), [keep, confirm])
}
