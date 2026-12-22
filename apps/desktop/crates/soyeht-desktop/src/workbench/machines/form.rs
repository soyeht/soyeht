//! Adding a machine and forgetting one (contract 22, section 4.2): a sheet takes the target the
//! person types, which must be a target of the grammar before it reaches `ssh`, and the machine is
//! kept and dialled. Forgetting one drops its replica and its listener with it.

use super::{Roster, attach, switch};
use crate::{
    composer_field::{ComposerEvent, ComposerField, new_form_field},
    workbench::Workbench,
};
use gpui::{Context, Entity};
use soyeht_client::machines::{MachineId, Target, scrub};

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
    // A machine that could not be written to the file runs all the same, and the list says so
    // (`MACHINE_NOT_SAVED`).
    match window.machines.keep(&name, target) {
        Ok(id) => {
            window.machines.adding = None;
            attach(window, &id, cx);
            switch(window, &id, cx);
        }
        Err(words) => {
            if let Some(form) = window.machines.adding.as_mut() {
                form.error = Some(words);
            }
            cx.notify();
        }
    }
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

#[cfg(test)]
mod tests {
    use super::{MachineId, NOT_A_TARGET, open, remove, submit};
    use crate::workbench::{Workbench, machines::testing};
    use gpui::{Context, TestAppContext};

    /// Fills the sheet's address with `text` and presses Add.
    fn add(window: &mut Workbench, text: &str, cx: &mut Context<Workbench>) {
        let field = window.machines.adding().unwrap().target.clone();
        field.update(cx, |field, cx| field.replace(text, cx));
        submit(window, cx);
        // GPUI's test scheduler fails when an engine's own thread wakes a task of the window.
        window.machines.listeners.clear();
    }

    #[gpui::test]
    fn a_text_that_is_no_target_stays_in_the_sheet_and_a_target_is_added_and_shown(
        cx: &mut TestAppContext,
    ) {
        let workbench = testing::window(cx, false);
        workbench.update(cx, |this, cx| {
            let before = this.machines.rows(None).len();
            open(this, cx);
            assert!(this.sheet_is_modal());
            add(this, "-oProxyCommand=x", cx);
            assert_eq!(this.machines.adding().unwrap().error, Some(NOT_A_TARGET));
            assert_eq!(this.machines.rows(None).len(), before);
            add(this, " ana@gpu:2222 ", cx);
            assert!(this.machines.adding().is_none() && !this.sheet_is_modal());
            assert_eq!(this.machines.rows(None).len(), before + 1);
            assert_eq!(this.machines.in_view_name(), "ana@gpu:2222");
        });
    }

    #[gpui::test]
    fn removing_a_machine_forgets_it_and_only_the_one_in_view_gives_the_view_back(
        cx: &mut TestAppContext,
    ) {
        for in_view in [true, false] {
            let workbench = testing::window(cx, in_view);
            workbench.update(cx, |this, cx| {
                this.state.report("test", "said by the machine in view");
                let id = this.machines.rows(None)[1].id.clone();
                remove(this, &MachineId::local(), cx);
                remove(this, &id, cx);
                assert!(this.machines.in_view_is_local() && !this.machines.has_remote());
                assert!(this.machines.parked_state(&id).is_none());
                // The replica in view is another one only when the view changed.
                assert_eq!(this.state.problem().is_none(), in_view);
            });
        }
    }
}
