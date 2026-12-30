//! The cloud providers group of the Voice panel, as the Mac's avatar settings show them: the person's own
//! account at a speech provider, with what it receives said before the first use, a Test that makes one
//! real request and says only the kind of an error, and a form whose key field draws stars. A key is
//! never shown again: a row says only whether one is saved.

use super::cards::Role;
use super::preferences::hairline_button;
use super::prefs_skills::{WorkbenchAct, form_buttons, well_field, wells};
use super::prefs_voice::{caption, card, heading, voice_group};
use super::sheet::role_button;
use super::ui::{acting, column, id, owned, row, switch, tab_stop, ui_text};
use crate::cloud_form::{self, Act, CloudForm, KeyForm};
use crate::cloud_providers::{Provider, Test};
use crate::theme::{Palette, space, type_scale};
use crate::voice_models::VoiceModels;
use crate::workbench::Workbench;
use gpui::{AnyElement, ClickEvent, Context, Div, FontWeight, SharedString, prelude::*, px};

const TITLE: &str = "Cloud providers";
const INTRO: &str = "Your own account at a speech provider that follows the common audio endpoints. What is heard or spoken is sent to its address.";
const ADDRESS_KEPT: &str = "The address is kept on this device as typed, with any query it has: put a secret in the key field only.";
const KEY_STAYS: &str = "The key is kept in a file only you can read on this device. It is never sent to your Soyeht engine and never shown again.";
const NONE_YET: &str = "No cloud provider is set up.";

/// The group: the providers kept, then the form that adds one or the button that opens it.
pub(super) fn cloud_group(
    wb: &Workbench,
    models: &VoiceModels,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> Div {
    let providers = models.cloud.rows();
    let mut cards: Vec<AnyElement> = providers
        .iter()
        .map(|provider| provider_card(wb, provider, palette, cx))
        .collect();
    let failure = wb
        .prefs
        .cloud
        .failure
        .clone()
        .or_else(|| models.cloud.failure());
    if let Some(failure) = failure {
        cards.push(caption(&failure, palette.danger()).into_any_element());
    }
    if providers.is_empty() && wb.prefs.cloud.form.is_none() {
        cards.push(caption(NONE_YET, palette.secondary).into_any_element());
    }
    cards.push(match wb.prefs.cloud.form.as_ref() {
        Some(form) => form_card(form, palette, cx),
        None => add_button(palette, cx),
    });
    voice_group(palette, TITLE, INTRO, cards)
}

fn add_button(palette: &'static Palette, cx: &mut Context<Workbench>) -> AnyElement {
    row()
        .child(
            hairline_button(palette, "add-cloud-provider".into(), None, "Add provider")
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| cloud_form::begin(this, cx))),
        )
        .into_any_element()
}

/// A button of the card of a provider: `act` is told which provider it was.
fn action(
    cx: &mut Context<Workbench>,
    palette: &'static Palette,
    prefix: &'static str,
    provider: &Provider,
    (role, label): (Role, &str),
    act: fn(&mut Workbench, &str, &mut Context<Workbench>),
) -> AnyElement {
    role_button(palette, id(prefix, &provider.id), role)
        .child(label.to_owned())
        .on_click(acting::<ClickEvent>(cx, &provider.id, act))
        .into_any_element()
}

/// What a provider says about its key, which is never the key.
fn key_note(provider: &Provider) -> &'static str {
    match (provider.requires_key, provider.has_key) {
        (false, _) => "It needs no key.",
        (true, true) => "A key is saved on this device.",
        (true, false) => "No key is saved: it is not used until you add one.",
    }
}

fn provider_card(
    wb: &Workbench,
    provider: &Provider,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    let cloud = &wb.prefs.cloud;
    let testing = provider.test == Some(Test::Running);
    let armed = |act: Act| cloud.armed == Some((act, provider.id.clone()));
    let mut buttons = vec![action(
        cx,
        palette,
        "cloud-test",
        provider,
        (
            Role::Secondary,
            if testing { "Testing\u{2026}" } else { "Test" },
        ),
        cloud_form::test,
    )];
    if provider.requires_key {
        let label = if provider.has_key {
            "Replace key"
        } else {
            "Add key"
        };
        buttons.push(action(
            cx,
            palette,
            "cloud-key",
            provider,
            (Role::Secondary, label),
            cloud_form::begin_key,
        ));
    }
    let mut guarded =
        |prefix: &'static str,
         label: &str,
         act: fn(&mut Workbench, &str, usize, &mut Context<Workbench>)| {
            role_button(palette, id(prefix, &provider.id), Role::Destructive)
                .child(label.to_owned())
                .on_click(owned(
                    cx,
                    &provider.id,
                    move |this, id, event: &ClickEvent, _, cx| {
                        act(this, id, event.click_count(), cx);
                    },
                ))
                .into_any_element()
        };
    if provider.has_key {
        let label = if armed(Act::ClearKey) {
            "Press again to clear"
        } else {
            "Clear key"
        };
        buttons.push(guarded("cloud-clear", label, cloud_form::clear_key));
    }
    let remove_label = if armed(Act::Remove) {
        "Press again to remove"
    } else {
        "Remove"
    };
    buttons.push(guarded("cloud-remove", remove_label, cloud_form::remove));
    let key_form = cloud
        .key
        .as_ref()
        .filter(|form| form.provider == provider.id)
        .map(|form| key_card(form, palette, cx));
    card(palette, id("cloud-provider", &provider.id))
        .child(
            column()
                .gap(px(space::X4))
                .child(heading(provider.name.clone()))
                .child(caption(
                    &format!("{} through {}.", provider.offers, provider.host),
                    palette.secondary,
                ))
                .child(caption(&provider.disclosure, palette.secondary))
                .child(caption(key_note(provider), palette.secondary))
                .children(
                    provider
                        .problem
                        .map(|problem| caption(problem, palette.danger())),
                ),
        )
        .children(test_lines(provider, palette))
        .children(key_form)
        .child(row().gap(px(space::X8)).flex_wrap().children(buttons))
        .into_any_element()
}

/// What the last test of a provider found, a line for each thing it offers: "Works", or the kind of
/// the error and the fixed sentence for it, never the provider's own words.
fn test_lines(provider: &Provider, palette: &Palette) -> Vec<Div> {
    let Some(Test::Finished(lines)) = &provider.test else {
        return Vec::new();
    };
    lines
        .iter()
        .map(|line| match &line.problem {
            None => caption(&format!("{}: works.", line.what), palette.success()),
            Some((kind, sentence)) => caption(
                &format!("{}: {sentence} ({kind})", line.what),
                palette.danger(),
            ),
        })
        .collect()
}

/// The end of a form: why the last press kept nothing, when it did not, and the buttons.
fn form_end(
    failure: Option<&str>,
    ids: (&'static str, &'static str, &'static str),
    send: WorkbenchAct,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> Div {
    let why = failure.map(|text| caption(text, palette.danger()));
    column()
        .gap(px(space::X8))
        .children(why)
        .child(form_buttons(
            palette,
            ids,
            true,
            (cloud_form::cancel, send),
            cx,
        ))
}

/// The field that replaces a key, with its Save and Cancel.
fn key_card(form: &KeyForm, palette: &'static Palette, cx: &mut Context<Workbench>) -> Div {
    column()
        .gap(px(space::X8))
        .child(well_field(form.key.clone(), "API key", palette, cx))
        .child(caption(KEY_STAYS, palette.secondary))
        .child(form_end(
            form.failure.as_deref(),
            ("cancel-cloud-key", "save-cloud-key", "Save key"),
            cloud_form::save_key,
            palette,
            cx,
        ))
}

/// The form that adds a provider, with the fields of the Mac's.
fn form_card(
    form: &CloudForm,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    let fields = [
        (&form.name, "Name"),
        (
            &form.address,
            "Address, for example https://api.example.com/v1",
        ),
        (&form.hearing, "Model that hears (leave empty if none)"),
        (&form.speech, "Model that speaks (leave empty if none)"),
        (&form.voices, "Voices, separated by commas"),
    ];
    let wells = wells(fields, palette, cx);
    let needs_key = tab_stop(
        row()
            .id("cloud-requires-key")
            .gap(px(space::X8))
            .items_center()
            .rounded(px(crate::theme::control::RADIUS))
            .cursor_pointer()
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| cloud_form::toggle_key(this, cx)))
            .child(switch(form.requires_key, palette))
            .child(
                ui_text(FontWeight::NORMAL, type_scale::BODY)
                    .child(SharedString::from("The server needs a key")),
            ),
        true,
        palette,
    );
    card(palette, "cloud-form".into())
        .child(heading("Add provider".to_owned()))
        .children(wells)
        .child(caption(ADDRESS_KEPT, palette.secondary))
        .child(needs_key)
        .children(
            form.requires_key
                .then(|| well_field(form.key.clone(), "API key", palette, cx)),
        )
        .children(
            form.requires_key
                .then(|| caption(KEY_STAYS, palette.secondary)),
        )
        .child(form_end(
            form.failure.as_deref(),
            ("cancel-cloud-provider", "add-cloud-submit", "Add provider"),
            cloud_form::add,
            palette,
            cx,
        ))
        .into_any_element()
}
