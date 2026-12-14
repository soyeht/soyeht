//! Adding a machine and forgetting one (contract 22, section 4.2): a sheet takes the target the
//! person types, which must be a target of the grammar before it reaches `ssh`, and the machine is
//! kept and dialled. Forgetting one drops its replica and its listener with it.

use super::{Roster, attach, switch};
use crate::{
    composer_field::{ComposerEvent, ComposerField, new_field},
    workbench::Workbench,
};
use gpui::{Context, Entity, Focusable, Window};
use soyeht_client::machines::{MachineId, Route, Target, scrub};

/// What the sheet says when the text is not a target.
pub(crate) const NOT_A_TARGET: &str = "That is not an address SSH can use. Write it as user@host, with :port when the port is not 22.";

/// The fields of the sheet that adds a machine.
pub(crate) struct AddForm {
    pub(crate) target: Entity<ComposerField>,
    pub(crate) name: Entity<ComposerField>,
    /// Why the last attempt was not taken.
    pub(crate) error: Option<&'static str>,
    /// The address field has been given the keyboard.
    focused: bool,
}

impl Roster {
    /// The sheet that adds a machine, while it is open.
    pub(crate) fn adding(&self) -> Option<&AddForm> {
        self.adding.as_ref()
    }
}

/// Opens the sheet with empty fields.
pub(crate) fn open(window: &mut Workbench, cx: &mut Context<Workbench>) {
    if window.machines.adding.is_some() {
        return;
    }
    window.menus.close();
    let palette = window.theme.palette();
    let (target, name) = (new_field(palette, cx), new_field(palette, cx));
    for field in [&target, &name] {
        cx.subscribe(field, |this, _, event: &ComposerEvent, cx| match event {
            ComposerEvent::Submit => submit(this, cx),
            ComposerEvent::Dismiss => cancel(this, cx),
            ComposerEvent::Attach => {}
        })
        .detach();
    }
    window.machines.adding = Some(AddForm {
        target,
        name,
        error: None,
        focused: false,
    });
    cx.notify();
}

/// Gives the address field the keyboard, once, when the sheet has just opened.
pub(crate) fn settle(window: &mut Workbench, view: &mut Window, cx: &mut Context<Workbench>) {
    if let Some(form) = window.machines.adding.as_mut()
        && !form.focused
    {
        form.focused = true;
        view.focus(&form.target.focus_handle(cx), cx);
    }
}

pub(crate) fn cancel(window: &mut Workbench, cx: &mut Context<Workbench>) {
    if window.machines.adding.take().is_some() {
        cx.notify();
    }
}

/// Keeps the machine the sheet describes, dials it and brings it into view; a text that is not a
/// target stays in the sheet with the reason.
pub(crate) fn submit(window: &mut Workbench, cx: &mut Context<Workbench>) {
    let Some(form) = window.machines.adding.as_mut() else {
        return;
    };
    let typed = form.target.read(cx).draft().text().trim().to_owned();
    let Some(target) = Target::parse(&typed) else {
        form.error = Some(NOT_A_TARGET);
        cx.notify();
        return;
    };
    let named = scrub(form.name.read(cx).draft().text().trim());
    let name = if named.is_empty() {
        target.text()
    } else {
        named
    };
    window.machines.adding = None;
    let id = window.machines.set.add(&name, Route::Ssh { target });
    attach(window, &id, cx);
    switch(window, &id, cx);
}

/// Forgets a machine reached by `ssh`: nothing waits for it, and what the window kept for it goes.
/// A machine in view first gives the view back to this computer.
pub(crate) fn remove(window: &mut Workbench, id: &MachineId, cx: &mut Context<Workbench>) {
    if window.machines.set.target(id).is_none() {
        return;
    }
    switch(window, &MachineId::local(), cx);
    window.machines.set.remove(id);
    window.machines.presences.remove(id);
    window.machines.parked.remove(id);
    window.machines.listeners.remove(id);
    cx.notify();
}
