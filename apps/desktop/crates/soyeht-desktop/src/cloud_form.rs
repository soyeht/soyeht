//! The state and the actions of the cloud provider form of the Voice panel: the fields of the form that
//! adds a provider, the one field that replaces a key, and what a press of each button does. They are
//! plain functions over the window, as the panel only forwards presses. The key is typed into a field that
//! draws stars and never copies out, goes to `CloudProviders` (and so to the vault) when the form is sent,
//! and the field is dropped with the form: nothing here keeps it, shows it again or logs it.

use crate::composer_field::{ComposerEvent, ComposerField, new_form_field, new_secret_field};
use crate::theme::Palette;
use crate::voice_models::VoiceModels;
use crate::workbench::Workbench;
use gpui::{Context, Entity};
use soyeht_client::switch;
use soyeht_voice_providers::CloudSpeechForm;
use std::sync::Arc;

type Cx<'a, 'b> = &'a mut Context<'b, Workbench>;

/// The fields of the form that adds a provider.
pub(crate) struct CloudForm {
    pub(crate) name: Entity<ComposerField>,
    pub(crate) address: Entity<ComposerField>,
    pub(crate) hearing: Entity<ComposerField>,
    pub(crate) speech: Entity<ComposerField>,
    pub(crate) voices: Entity<ComposerField>,
    pub(crate) key: Entity<ComposerField>,
    pub(crate) requires_key: bool,
    /// Why the last press of Add kept nothing: one of the fixed sentences of the rules.
    pub(crate) failure: Option<String>,
}

/// The field that replaces the key of a provider that is kept.
pub(crate) struct KeyForm {
    pub(crate) provider: String,
    pub(crate) key: Entity<ComposerField>,
    pub(crate) failure: Option<String>,
}

/// What of the cloud group is open: the forms, a button that waits for its second press, and the
/// last failure of a button that has no form.
#[derive(Default)]
pub(crate) struct CloudUi {
    pub(crate) form: Option<CloudForm>,
    pub(crate) key: Option<KeyForm>,
    /// A button that asks for a second press, and the provider it is for: any other press disarms it.
    pub(crate) armed: Option<(Act, String)>,
    pub(crate) failure: Option<String>,
}

/// A field of a form: Escape closes the form, and Return in the last field sends it.
fn field(
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
    make: fn(&'static Palette, &mut gpui::App) -> Entity<ComposerField>,
    send: bool,
) -> Entity<ComposerField> {
    let field = make(palette, cx);
    let heard =
        move |this: &mut Workbench, event: &ComposerEvent, cx: &mut Context<Workbench>| match event
        {
            ComposerEvent::Dismiss => cancel(this, cx),
            ComposerEvent::Submit if send => submit(this, cx),
            _ => {}
        };
    cx.subscribe(&field, move |this, _, event, cx| heard(this, event, cx))
        .detach();
    field
}

fn text(field: &Entity<ComposerField>, cx: &Context<Workbench>) -> String {
    field.read(cx).draft().text().to_owned()
}

fn models(wb: &Workbench) -> Option<std::sync::Arc<crate::voice_models::VoiceModels>> {
    wb.voice_models.clone()
}

/// Opens the form that adds a provider.
pub(crate) fn begin(wb: &mut Workbench, cx: &mut Context<Workbench>) {
    let palette = wb.theme.palette();
    let form = CloudForm {
        name: field(palette, cx, new_form_field, false),
        address: field(palette, cx, new_form_field, false),
        hearing: field(palette, cx, new_form_field, false),
        speech: field(palette, cx, new_form_field, false),
        voices: field(palette, cx, new_form_field, false),
        key: field(palette, cx, new_secret_field, true),
        requires_key: true,
        failure: None,
    };
    wb.focus_field_when_drawn(&form.name, cx);
    wb.prefs.cloud = CloudUi {
        form: Some(form),
        ..CloudUi::default()
    };
    cx.notify();
}

/// Closes what is open; a key that was typed goes with its field.
pub(crate) fn cancel(wb: &mut Workbench, cx: &mut Context<Workbench>) {
    close(wb);
    cx.notify();
}

fn close(wb: &mut Workbench) {
    wb.prefs.cloud = CloudUi::default();
    if wb.prefs_open() {
        wb.field_request = Some(wb.focus.clone());
    }
}

/// Drops every key that was typed with its field, as the undo history of the field holds it too. The
/// rest of an open form stays.
pub(crate) fn forget_keys(wb: &mut Workbench, cx: &mut Context<Workbench>) {
    let form = wb.prefs.cloud.form.take().map(|form| CloudForm {
        key: field(wb.theme.palette(), cx, new_secret_field, true),
        ..form
    });
    wb.prefs.cloud = CloudUi {
        form,
        ..CloudUi::default()
    };
}

/// Whether the provider needs a key is a switch of the form: with no key the field goes away.
pub(crate) fn toggle_key(wb: &mut Workbench, cx: &mut Context<Workbench>) {
    if let Some(form) = wb.prefs.cloud.form.as_mut() {
        form.requires_key = !form.requires_key;
    }
    cx.notify();
}

/// Sends what the open form holds, or the key form.
fn submit(wb: &mut Workbench, cx: &mut Context<Workbench>) {
    if wb.prefs.cloud.form.is_some() {
        add(wb, cx);
    } else {
        save_key(wb, cx);
    }
}

/// Keeps the provider the form describes, its key going to the vault; the form closes when it is
/// kept, and says why when it is not.
pub(crate) fn add(wb: &mut Workbench, cx: &mut Context<Workbench>) {
    let (Some(models), Some(form)) = (models(wb), wb.prefs.cloud.form.as_ref()) else {
        return;
    };
    let typed = CloudSpeechForm {
        name: text(&form.name, cx),
        address: text(&form.address, cx),
        hearing_model: text(&form.hearing, cx),
        speech_model: text(&form.speech, cx),
        voices: text(&form.voices, cx),
        requires_key: form.requires_key,
        key: text(&form.key, cx),
    };
    let result = models.cloud.add(&typed);
    settle(wb, &models, result, form_failed);
    cx.notify();
}

fn form_failed(ui: &mut CloudUi, problem: String) {
    if let Some(form) = ui.form.as_mut() {
        form.failure = Some(problem);
    }
}

fn key_failed(ui: &mut CloudUi, problem: String) {
    if let Some(form) = ui.key.as_mut() {
        form.failure = Some(problem);
    }
}

/// What a press that sent a form came to: the forms close and the models are looked at again, or the
/// form that was sent says why nothing was kept.
fn settle(
    wb: &mut Workbench,
    models: &Arc<VoiceModels>,
    result: Result<(), String>,
    failed: fn(&mut CloudUi, String),
) {
    match result {
        Ok(()) => {
            close(wb);
            models.refresh();
        }
        Err(problem) => failed(&mut wb.prefs.cloud, problem),
    }
}

/// Opens the field that replaces the key of `provider`.
pub(crate) fn begin_key(wb: &mut Workbench, provider: &str, cx: &mut Context<Workbench>) {
    let palette = wb.theme.palette();
    let key = field(palette, cx, new_secret_field, true);
    wb.focus_field_when_drawn(&key, cx);
    wb.prefs.cloud = CloudUi {
        key: Some(KeyForm {
            provider: provider.to_owned(),
            key,
            failure: None,
        }),
        ..CloudUi::default()
    };
    cx.notify();
}

pub(crate) fn save_key(wb: &mut Workbench, cx: &mut Context<Workbench>) {
    let (Some(models), Some(form)) = (models(wb), wb.prefs.cloud.key.as_ref()) else {
        return;
    };
    let result = models.cloud.set_key(&form.provider, &text(&form.key, cx));
    settle(wb, &models, result, key_failed);
    cx.notify();
}

/// What a button of a provider that is kept does, apart from the forms.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Act {
    Test,
    ClearKey,
    Remove,
}

/// Asks the provider `id` for one answer of each thing it offers.
pub(crate) fn test(wb: &mut Workbench, id: &str, cx: &mut Context<Workbench>) {
    act(wb, id, Act::Test, 1, cx);
}

/// Forgets the key of the provider `id`, on the second press: the provider stays, and is not used until
/// it has a key again.
pub(crate) fn clear_key(wb: &mut Workbench, id: &str, clicks: usize, cx: Cx<'_, '_>) {
    act(wb, id, Act::ClearKey, clicks, cx);
}

/// Removes the provider `id` and its key, on the second press as the Mac asks first.
pub(crate) fn remove(wb: &mut Workbench, id: &str, clicks: usize, cx: Cx<'_, '_>) {
    act(wb, id, Act::Remove, clicks, cx);
}

fn act(wb: &mut Workbench, id: &str, act: Act, clicks: usize, cx: Cx<'_, '_>) {
    let Some(models) = models(wb) else {
        return;
    };
    let cloud = &models.cloud;
    let confirmed = wb.prefs.cloud.armed == Some((act, id.to_owned()));
    if confirmed && !switch::may_end(clicks) {
        return;
    }
    wb.prefs.cloud.failure = None;
    wb.prefs.cloud.armed = None;
    let done = match act {
        Act::Test => {
            cloud.test(id);
            Ok(())
        }
        Act::ClearKey if confirmed => cloud.clear_key(id),
        Act::Remove if confirmed => cloud.remove(id),
        Act::ClearKey | Act::Remove => {
            wb.prefs.cloud.armed = Some((act, id.to_owned()));
            Ok(())
        }
    };
    if let Err(problem) = done {
        wb.prefs.cloud.failure = Some(problem);
    }
    models.refresh();
    cx.notify();
}
