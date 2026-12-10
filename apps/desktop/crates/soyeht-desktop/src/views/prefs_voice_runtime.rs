//! The ONNX Runtime card of the Voice panel, under the models that run on it: what it is, its licence,
//! its state, and the buttons the state offers. Remove says what will stop working and asks again; a
//! folder that will not load shows the loader's own sentence, and Install is the repair.

use super::cards::{Role, button};
use super::prefs_voice::{caption, card, heading, pressed_with, progress_bar};
use super::ui::{OwnPress, column, row};
use crate::theme::{Palette, space};
use crate::voice_models::VoiceModels;
use crate::voice_models::runtime::{RuntimeRow, Standing};
use crate::workbench::Workbench;
use gpui::{AnyElement, Context, Div, prelude::*, px};

const SUMMARY: &str = "The file the models above run on, from Microsoft's onnxruntime package. It is checked against its published hash before it is used, and the avatar build uses it too.";
const WAITING: &str = "Another download is running. Install it when that one ends.";
const UNAVAILABLE: &str = "Needs Windows or Linux on an x86-64 or Arm64 processor.";

/// The card of the runtime.
pub(super) fn runtime_card(
    runtime: &RuntimeRow,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    let status = match &runtime.standing {
        Standing::Unsupported => caption(UNAVAILABLE, palette.muted),
        Standing::Installing(fraction) => installing(*fraction, runtime, palette),
        Standing::Installed => installed(runtime, palette, cx),
        Standing::Repair(sentence) => repair(sentence, runtime, palette, cx),
        Standing::Failed(reason) => failed(reason, runtime, palette, cx),
        Standing::NotInstalled => offer(
            &runtime.offer,
            "Install",
            Role::Primary,
            runtime,
            palette,
            cx,
        ),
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
            palette.muted,
        ))
        .into_any_element()
}

fn install_button(
    label: &'static str,
    role: Role,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> Div {
    let install = button("voice-runtime-install".into(), role, label, palette)
        .own_press()
        .on_click(pressed_with(cx, VoiceModels::install_runtime));
    row().child(install)
}

/// What an install that has not started offers: its size and where it comes from, then the button, or
/// the wait while a model downloads.
fn offer(
    line: &str,
    label: &'static str,
    role: Role,
    runtime: &RuntimeRow,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> Div {
    let end = if runtime.busy {
        caption(WAITING, palette.muted)
    } else {
        install_button(label, role, palette, cx)
    };
    column()
        .gap(px(space::X6))
        .child(caption(line, palette.muted))
        .child(end)
}

fn installing(fraction: f32, runtime: &RuntimeRow, palette: &'static Palette) -> Div {
    let percent = (fraction * 100.0).round();
    let size = runtime
        .offer
        .split("Downloads ")
        .nth(1)
        .map_or("", |rest| rest.split(" from ").next().unwrap_or(""));
    column()
        .gap(px(space::X6))
        .child(progress_bar(palette, fraction))
        .child(caption(
            &format!("Downloading {percent}% of {size}"),
            palette.muted,
        ))
}

/// Installed: what it is for, and Remove, which asks again after saying what will stop.
fn installed(runtime: &RuntimeRow, palette: &'static Palette, cx: &mut Context<Workbench>) -> Div {
    let Some(stops) = &runtime.removal_asked else {
        let remove = button(
            "voice-runtime-remove".into(),
            Role::Destructive,
            "Remove download",
            palette,
        )
        .own_press()
        .on_click(pressed_with(cx, VoiceModels::remove_runtime));
        return row()
            .gap(px(space::X8))
            .child(caption("Installed. Works offline.", palette.muted).flex_1())
            .child(remove);
    };
    let confirm = button(
        "voice-runtime-remove".into(),
        Role::Destructive,
        "Remove anyway",
        palette,
    )
    .own_press()
    .on_click(pressed_with(cx, VoiceModels::remove_runtime));
    let keep = button(
        "voice-runtime-keep".into(),
        Role::Secondary,
        "Keep it",
        palette,
    )
    .own_press()
    .on_click(pressed_with(cx, |models| models.keep_runtime()));
    row()
        .gap(px(space::X8))
        .child(caption(stops, palette.warning()).flex_1())
        .child(keep)
        .child(confirm)
}

/// Something is wrong with the runtime: why, in the danger color, and what repairs it, the offer with its
/// button.
fn broken(
    why: &str,
    (line, label, role): (&str, &'static str, Role),
    runtime: &RuntimeRow,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> Div {
    let said = caption(why, palette.danger());
    let repair = offer(line, label, role, runtime, palette, cx);
    column().gap(px(space::X6)).child(said).child(repair)
}

/// A folder that will not load: the loader's sentence, and an Install that repairs it.
fn repair(
    sentence: &str,
    runtime: &RuntimeRow,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> Div {
    let line =
        "Install takes out what does not belong, and fetches the runtime again only if it must.";
    broken(
        &format!("It cannot be used: {sentence}."),
        (line, "Install", Role::Primary),
        runtime,
        palette,
        cx,
    )
}

/// An install that ended badly: why, and a Retry.
fn failed(
    reason: &str,
    runtime: &RuntimeRow,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> Div {
    broken(
        reason,
        (&runtime.offer, "Retry", Role::Secondary),
        runtime,
        palette,
        cx,
    )
}
