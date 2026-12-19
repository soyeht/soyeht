//! Adding a machine and forgetting one (contract 22, section 4.2): a sheet takes the target the
//! person types, which must be a target of the grammar before it reaches `ssh`, and the machine is
//! kept and dialled. Forgetting one drops its replica and its listener with it.

use super::{Roster, attach, switch};
use crate::{
    composer_field::{ComposerEvent, ComposerField, new_form_field},
    workbench::Workbench,
};
use gpui::{Context, Entity};
use soyeht_client::machines::{MachineId, Route, Target, scrub};

/// What the sheet says when the text is not a target.
pub(crate) const NOT_A_TARGET: &str = "That is not an address SSH can use. Write it as user@host, with :port when the port is not 22.";

/// The fields of the sheet that adds a machine.
pub(crate) struct AddForm {
    pub(crate) target: Entity<ComposerField>,
    pub(crate) name: Entity<ComposerField>,
    /// Why the last attempt was not taken.
    pub(crate) error: Option<&'static str>,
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
    let (target, name) = (new_form_field(palette, cx), new_form_field(palette, cx));
    for field in [&target, &name] {
        cx.subscribe(field, |this, _, event: &ComposerEvent, cx| match event {
            ComposerEvent::Submit => submit(this, cx),
            ComposerEvent::Dismiss => cancel(this, cx),
            ComposerEvent::Attach => {}
        })
        .detach();
    }
    window.focus_field_when_drawn(&target, cx);
    window.machines.adding = Some(AddForm {
        target,
        name,
        error: None,
    });
    cx.notify();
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
    // A machine that could not be written to the file runs all the same: the list says it is gone
    // at the next start (`MACHINE_NOT_SAVED`).
    let id = window.machines.keep(&name, Route::Ssh { target });
    attach(window, &id, cx);
    switch(window, &id, cx);
}

/// Forgets a machine reached by `ssh`: nothing waits for it, and what the window kept for it goes.
/// The machine in view, when it is the one forgotten, first gives the view back to this computer.
pub(crate) fn remove(window: &mut Workbench, id: &MachineId, cx: &mut Context<Workbench>) {
    if window.machines.set.target(id).is_none() {
        return;
    }
    if id == window.machines.in_view() {
        switch(window, &MachineId::local(), cx);
    }
    window.machines.set.remove(id);
    window.machines.unsaved.remove(id);
    window.machines.presences.remove(id);
    window.machines.parked.remove(id);
    window.machines.listeners.remove(id);
    cx.notify();
}
