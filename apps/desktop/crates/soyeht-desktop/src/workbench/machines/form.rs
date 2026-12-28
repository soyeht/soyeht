//! Adding a machine and forgetting one (contract 22, section 4.2): a sheet takes the target the
//! person types, which must be a target of the grammar before it reaches `ssh`, and the machine is
//! kept and dialled. Forgetting one drops its replica and its listener with it.

use super::{Parked, Roster, attach, end_moves_of, hand_to_moves, show_dialling, switch, unsent};
use crate::{
    composer_field::{ComposerEvent, ComposerField, new_form_field},
    pane_ui::PaneUis,
    workbench::{Workbench, quit},
};
use gpui::{Context, Entity};
use soyeht_client::{
    Event, State,
    machines::{
        Held as MachineHeld, MachineId, Presence, Removal, RemovalRule, Set, Target, scrub,
    },
    r#move::Held,
    switch as harness_switch,
};
use soyeht_protocol::client_policy::{
    MACHINE_NOT_SAVED, MACHINE_REMOVE_STILL_LISTED, MACHINE_SAME_ENGINE,
};

/// What the sheet says when the text is not a target.
pub(crate) const NOT_A_TARGET: &str = "That is not an address SSH can use. Write it as user@host, with :port when the port is not 22.";

/// The fields of the sheet that adds a machine.
pub(crate) struct AddForm {
    pub(crate) target: Entity<ComposerField>,
    pub(crate) name: Entity<ComposerField>,
    /// Why the last attempt was not taken.
    pub(crate) error: Option<&'static str>,
    /// The target text when `error` was set, so editing it clears the error.
    error_target: String,
}

impl Roster {
    /// The sheet that adds a machine, while it is open.
    pub(crate) fn adding(&self) -> Option<&AddForm> {
        self.adding.as_ref()
    }

    /// What to tell the person before a paired machine is removed, when there is something.
    pub(crate) fn removal_warning(&self, id: &MachineId) -> Option<&'static str> {
        self.set.removal_warning(id)
    }

    /// The replica and panes of `id` when it is not the one in view.
    pub(crate) fn parked_panes_mut(&mut self, id: &MachineId) -> Option<(&State, &mut PaneUis)> {
        let parked = self.parked.get_mut(id)?;
        Some((&parked.state, &mut parked.panes))
    }
}

/// Opens the sheet with empty fields.
pub(crate) fn open(window: &mut Workbench, cx: &mut Context<Workbench>) {
    if window.machines.adding.is_some() {
        return;
    }
    window.close_menu(cx);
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
    cx.observe(&target, |this, field, cx| {
        if let Some(form) = this.machines.adding.as_mut()
            && form.error.is_some()
            && field.read(cx).draft().text() != form.error_target
        {
            form.error = None;
            cx.notify();
        }
    })
    .detach();
    window.focus_field_when_drawn(&target, cx);
    window.machines.adding = Some(AddForm {
        target,
        name,
        error: None,
        error_target: String::new(),
    });
    cx.notify();
}

pub(crate) fn cancel(window: &mut Workbench, cx: &mut Context<Workbench>) {
    if window.machines.adding.take().is_some() {
        window.focus_pane_or_window(cx);
        cx.notify();
    }
}

/// Keeps the machine the sheet describes, dials it and brings it into view; a text that is not a
/// target stays in the sheet with the reason.
pub(crate) fn submit(window: &mut Workbench, cx: &mut Context<Workbench>) {
    let Some(form) = window.machines.adding.as_mut() else {
        return;
    };
    let raw_target = form.target.read(cx).draft().text().to_owned();
    let typed = raw_target.trim().to_owned();
    let Some(target) = Target::parse(&typed) else {
        form.error = Some(NOT_A_TARGET);
        form.error_target = raw_target;
        cx.notify();
        return;
    };
    let named = scrub(form.name.read(cx).draft().text().trim());
    let name = if named.is_empty() {
        target.text()
    } else {
        named
    };
    match window.machines.keep(&name, target) {
        Ok(id) => {
            window.machines.adding = None;
            attach(window, &id, cx);
            switch(window, &id, cx);
        }
        Err(words) => {
            if let Some(form) = window.machines.adding.as_mut() {
                form.error = Some(words);
                form.error_target = raw_target;
            }
            cx.notify();
        }
    }
}

/// What "Remove this machine" does about the machine `id` now. An open move is one its engine last
/// told of, or one this window carries, which that engine may not have told of yet.
pub(crate) fn removal(window: &Workbench, id: &MachineId) -> RemovalRule {
    let (state, held) = if id == window.machines.in_view() {
        (Some(&window.state), window.moving.as_ref())
    } else {
        let parked = window.machines.parked.get(id);
        (
            parked.map(|parked| &parked.state),
            parked.and_then(|parked| parked.moving.as_ref()),
        )
    };
    let computers = window.machines.set.computers(id);
    let open = held.is_some_and(Held::has_begun)
        || state.is_some_and(|state| computers.hold_an_open_move(state));
    let unheard = Presence::default();
    let presence = window.machines.presences.get(id).unwrap_or(&unheard);
    RemovalRule::of(presence, open)
}

/// The second press the removal of `id` waits for. It answers the question the first press showed:
/// when the machine comes back or goes away in between, the person is asked, or refused, afresh.
pub(crate) fn removal_key(id: &MachineId, rule: RemovalRule) -> String {
    format!("{} {}", id.as_str(), rule.name())
}

/// "Remove this machine", which asks for a second press: forgets a machine reached by `ssh`, and what
/// the window kept for it goes. The machine in view, when it is the one forgotten, first gives the
/// view back to this computer. A move to it is ended first, as when its engine changes. While an
/// open move starts on it, [`RemovalRule`] says what the first press shows under the button: why it
/// is not forgotten, or what is left open once it is. `clicks` is the click's place in a double
/// click, by the system's own interval: only the first of one confirms, because the second was made
/// before the question could be read.
pub(crate) fn remove(
    window: &mut Workbench,
    id: &MachineId,
    clicks: usize,
    cx: &mut Context<Workbench>,
) {
    if id == &MachineId::local()
        || window.machines.set.machine(id).is_none()
        || window.machines.is_removing(id)
    {
        return;
    }
    let rule = removal(window, id);
    let key = removal_key(id, rule);
    if (rule == RemovalRule::Refuse || !harness_switch::may_end(clicks))
        && window.menus.is_armed(&key)
    {
        return;
    }
    if !window.menus.confirm(&key) {
        cx.notify();
        return;
    }
    // The list may have no button left to close it with.
    window.close_menu(cx);
    window.machines.removing.insert(id.clone());
    // What was typed there goes first: the replica that holds it goes with the machine.
    if unsent::may_arrive_from(window, id) {
        unsent::send(window, id);
        let (waited, removed) = (id.clone(), id.clone());
        quit::after_sends(
            cx,
            move |window| unsent::may_arrive_from(window, &waited),
            move |window, cx| forget(window, &removed, cx),
        )
        .detach();
        cx.notify();
        return;
    }
    forget(window, id, cx);
}

fn forget(window: &mut Workbench, id: &MachineId, cx: &mut Context<Workbench>) {
    // It may have gone, or a move opened on it, while what it held was sent.
    if id == &MachineId::local() || window.machines.set.machine(id).is_none() {
        return not_removed(window, id, cx);
    }
    if removal(window, id) == RemovalRule::Refuse {
        return kept_by_a_move(window, id, cx);
    }
    let already_revoked = window
        .machines
        .presences
        .get(id)
        .is_some_and(Presence::is_revoked);
    if !already_revoked && let Some((engine, credential)) = window.machines.set.prepare_revoke(id) {
        let id = id.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { Set::revoke_paired(Some(&engine), &credential) })
                .await;
            // ignored: the window closed before revocation finished
            let _ = this.update(cx, |this, cx| finish_forget(this, &id, result, cx));
        })
        .detach();
        cx.notify();
        return;
    }
    finish_forget(window, id, Removal::Removed, cx);
}

/// The removal ends with the machine as it was.
fn not_removed(window: &mut Workbench, id: &MachineId, cx: &mut Context<Workbench>) {
    window.machines.removing.remove(id);
    unsent::removal_off(window);
    cx.notify();
}

/// A move opened on the machine after the person confirmed: the menu that says so has closed.
fn kept_by_a_move(window: &mut Workbench, id: &MachineId, cx: &mut Context<Workbench>) {
    let name = window.machines.set.machine(id).map(|m| m.name.clone());
    if let (Some(name), Some(words)) = (name, RemovalRule::Refuse.note()) {
        window.state.report("machines", format!("{name}: {words}"));
    }
    not_removed(window, id, cx);
}

/// The second half of [`forget`], once a paired machine was asked to revoke this computer.
fn finish_forget(
    window: &mut Workbench,
    id: &MachineId,
    revocation: Removal,
    cx: &mut Context<Workbench>,
) {
    let Some(name) = window.machines.set.machine(id).map(|m| m.name.clone()) else {
        return not_removed(window, id, cx);
    };
    // A move may have opened, or the machine come back, while revocation failed. Once it has
    // revoked this computer's device nothing can be decided there any more, and the machine goes.
    if revocation == Removal::StillListed && removal(window, id) == RemovalRule::Refuse {
        window.machines.set.keep(id);
        return kept_by_a_move(window, id, cx);
    }
    let ended = window.machines.set.computers(id).source;
    let engine = ended.map(|computer| computer.peer.engine_id);
    let removed = window.machines.set.finish_remove(id);
    if removed != Removal::Removed {
        if removed == Removal::NotSaved {
            window.state.report("machines", MACHINE_NOT_SAVED);
        }
        return not_removed(window, id, cx);
    }
    window.machines.removing.remove(id);
    if id == window.machines.in_view() {
        switch(window, &MachineId::local(), cx);
    }
    end_moves_of(window, id, engine.as_deref());
    window.machines.presences.remove(id);
    window.machines.parked.remove(id);
    window.machines.listeners.remove(id);
    hand_to_moves(window);
    if revocation == Removal::StillListed {
        window
            .state
            .report("machines", format!("{name}: {MACHINE_REMOVE_STILL_LISTED}"));
    }
    cx.notify();
}

/// The person accepts the engine that answered in place of the one the machine had
/// (`machineEngineChangedConfirm`): nothing kept for the old one is used, and it is dialled.
pub(crate) fn confirm(window: &mut Workbench, id: &MachineId, cx: &mut Context<Workbench>) {
    let answered = window
        .machines
        .presences
        .get(id)
        .and_then(|presence| presence.changed_to().map(str::to_owned));
    if let Some(answered) = answered {
        // The replica goes with the old engine, and text only it holds with it.
        if unsent::change_note(window, id).is_some()
            && !window.menus.confirm(&unsent::change_key(id))
        {
            cx.notify();
            return;
        }
        match window.machines.set.confirm(id, &answered) {
            Ok(replaced) => {
                end_moves_of(window, id, replaced.as_deref());
                if let Some(presence) = window.machines.presences.get_mut(id) {
                    presence.forget_engine();
                }
                show_dialling(window, id, cx);
                // What was kept for the old engine is dropped with its replica, in view or parked.
                if let Some(parked) = window.machines.parked.get_mut(id) {
                    *parked = Parked::new();
                } else if id == &window.machines.current {
                    Parked::new().exchange(window);
                }
                hand_to_moves(window);
            }
            Err(words) => {
                if words == MACHINE_SAME_ENGINE
                    && let Some(presence) = window.machines.presences.get_mut(id)
                {
                    presence.apply(&Event::Held(MachineHeld::SameEngine));
                    presence.apply(&Event::Disconnected("held".into()));
                }
                window.state.report("machines", words);
            }
        }
    }
    cx.notify();
}

#[cfg(test)]
mod tests {
    use super::{
        MachineId, NOT_A_TARGET, RemovalRule, Roster, open, removal, removal_key, remove, submit,
    };
    use crate::{
        open_menu::Menu,
        workbench::{Workbench, machines::testing},
    };
    use gpui::{
        Context, Entity, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, TestAppContext,
        VisualTestContext,
    };
    use serde_json::json;
    use soyeht_client::{
        Event, Snapshot,
        autostart::Autostart,
        machines::{Reason, RouteEnd, Set},
    };
    use soyeht_protocol::client_policy::MACHINE_NOT_SAVED;
    use std::path::PathBuf;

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
        let kept = std::env::temp_dir().join(format!("soyeht-add-machine-{}", std::process::id()));
        std::fs::create_dir_all(&kept).unwrap();
        let workbench = testing::window(cx, false);
        workbench.update(cx, |this, cx| {
            // A set that writes its file, with no `ssh` to start.
            let socket = kept.join("engine.sock");
            let set = Set::open_with(socket, Autostart::Off, None, PathBuf::new());
            this.machines = Roster::new(set);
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
        std::fs::remove_dir_all(&kept).unwrap();
    }

    #[gpui::test]
    fn a_machine_that_could_not_be_saved_is_not_added_and_the_sheet_says_so(
        cx: &mut TestAppContext,
    ) {
        let workbench = testing::window(cx, false);
        workbench.update(cx, |this, cx| {
            // A replayed set writes nothing.
            this.machines = Roster::new(testing::replayed());
            let before = this.machines.rows(None).len();
            open(this, cx);
            add(this, "ana@gpu", cx);
            let form = this.machines.adding().unwrap();
            assert_eq!(form.error, Some(MACHINE_NOT_SAVED));
            assert_eq!(this.machines.rows(None).len(), before);
            assert!(this.machines.in_view_is_local());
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
                remove(this, &MachineId::local(), 1, cx);
                remove(this, &id, 1, cx);
                assert!(this.machines.has_remote(), "the first press only asks");
                assert!(this.menus.is_armed(&removal_key(&id, RemovalRule::Ask)));
                remove(this, &id, 1, cx);
                assert!(this.machines.in_view_is_local() && !this.machines.has_remote());
                assert!(this.machines.parked_state(&id).is_none());
                // The replica in view is another one only when the view changed.
                assert_eq!(this.state.problem().is_none(), in_view);
            });
        }
    }

    /// A window with the machine `box` in view, whose engine lists a move from there to this
    /// computer, and the list of machines open.
    fn moving_from_box(cx: &mut TestAppContext) -> (Entity<Workbench>, MachineId) {
        let workbench = testing::window(cx, true);
        let id = workbench.update(cx, |this, cx| {
            let id = testing::name_engines(this);
            testing::tell(this, vec![answers()], cx);
            this.toggle_menu(Menu::Machines, cx);
            id
        });
        (workbench, id)
    }

    /// The engine of `box` answers, and the move it lists is still open.
    fn answers() -> Event {
        let moves = json!([{"moveId": "m", "side": "source", "state": "prepared", "paneId": "t",
            "peer": {"engineId": "e-this", "name": "here"}}]);
        Event::Connected(Snapshot {
            moves: serde_json::from_value(moves).unwrap(),
            ..testing::snapshot("agent")
        })
    }

    fn ends(reason: Reason) -> Vec<Event> {
        let end = RouteEnd { reason, kind: None };
        let ended = Event::Disconnected("ended".into());
        vec![Event::RouteEnded(end), ended]
    }

    #[gpui::test]
    fn a_move_the_machine_told_of_keeps_it_while_it_answers_and_warns_while_it_is_away(
        cx: &mut TestAppContext,
    ) {
        let (workbench, id) = moving_from_box(cx);
        workbench.update(cx, |this, cx| {
            let armed = |this: &Workbench, rule| this.menus.is_armed(&removal_key(&id, rule));
            for _ in 0..3 {
                remove(this, &id, 1, cx);
                assert!(armed(this, RemovalRule::Refuse), "the list says why");
            }
            // It goes away: what was refused is asked now, from the first press.
            testing::tell(this, ends(Reason::Unreachable), cx);
            remove(this, &id, 1, cx);
            assert!(this.machines.has_remote() && armed(this, RemovalRule::AskWithWarning));
            // It is back between the question and the second press.
            testing::tell(this, vec![answers()], cx);
            remove(this, &id, 1, cx);
            assert!(this.machines.has_remote() && armed(this, RemovalRule::Refuse));
            testing::tell(this, ends(Reason::Unreachable), cx);
            for _ in 0..2 {
                assert!(this.machines.has_remote());
                remove(this, &id, 1, cx);
            }
            assert!(!this.machines.has_remote() && this.machines.in_view_is_local());
        });
    }

    #[gpui::test]
    fn a_machine_that_revoked_this_computer_is_asked_about_as_any(cx: &mut TestAppContext) {
        let (workbench, id) = moving_from_box(cx);
        let rule = workbench.update(cx, |this, cx| {
            testing::tell(this, ends(Reason::Revoked), cx);
            removal(this, &id)
        });
        assert_eq!(rule, RemovalRule::Ask);
    }

    #[gpui::test]
    fn escape_cancels_the_question_and_return_never_answers_it(cx: &mut TestAppContext) {
        let (workbench, id) = moving_from_box(cx);
        let key = removal_key(&id, RemovalRule::AskWithWarning);
        let window = testing::draw(cx, &workbench);
        window.update(|window, cx| {
            workbench.update(cx, |this, cx| {
                testing::tell(this, ends(Reason::Unreachable), cx);
                remove(this, &id, 1, cx);
                window.focus(&this.focus, cx);
            });
        });
        // A row of the list has no focus handle, so no key can reach it: Tab finds none either.
        window.simulate_keystrokes("enter space tab enter space");
        workbench.read_with(window, |this, _| {
            assert!(this.machines.has_remote() && this.menus.is_armed(&key));
        });
        window.simulate_keystrokes("escape");
        workbench.update(window, |this, cx| {
            assert!(!this.menus.any_open() && !this.menus.is_armed(&key));
            remove(this, &id, 1, cx);
            assert!(this.machines.has_remote(), "a new press only asks again");
        });
    }

    /// Clicks "Remove this machine" where the list draws it; `count` is the click's place in a
    /// double click, as the system counts it.
    fn click_remove(window: &mut VisualTestContext, id: &MachineId, count: usize) {
        window.run_until_parked();
        // The window finds what it drew by a name that lives as long as the program.
        let row: &str = format!("machine-remove-{}", id.as_str()).leak();
        let at = window.debug_bounds(row).unwrap().center();
        let (button, modifiers) = (MouseButton::Left, Modifiers::default());
        window.simulate_event(MouseDownEvent {
            button,
            position: at,
            modifiers,
            click_count: count,
            first_mouse: false,
        });
        window.simulate_event(MouseUpEvent {
            button,
            position: at,
            modifiers,
            click_count: count,
        });
    }

    #[gpui::test]
    fn a_double_click_only_asks_and_two_separate_clicks_remove(cx: &mut TestAppContext) {
        for (away, double) in [(false, true), (true, true), (false, false), (true, false)] {
            let (workbench, id) = moving_from_box(cx);
            let rule = workbench.update(cx, |this, cx| {
                // Away with its move open, or answering with none.
                let told = if away {
                    ends(Reason::Unreachable)
                } else {
                    vec![Event::Connected(testing::snapshot("agent"))]
                };
                testing::tell(this, told, cx);
                removal(this, &id)
            });
            let asked = if away {
                RemovalRule::AskWithWarning
            } else {
                RemovalRule::Ask
            };
            assert_eq!(rule, asked);
            let window = testing::draw(cx, &workbench);
            click_remove(window, &id, 1);
            if double {
                click_remove(window, &id, 2);
                workbench.read_with(window, |this, _| {
                    assert!(this.machines.has_remote(), "away: {away}");
                    assert!(this.menus.is_armed(&removal_key(&id, rule)));
                });
            }
            click_remove(window, &id, 1);
            let removed = workbench.read_with(window, |this, _| !this.machines.has_remote());
            assert!(removed, "away: {away}, double: {double}");
        }
    }

    #[gpui::test]
    fn editing_the_target_clears_the_add_sheet_error(cx: &mut TestAppContext) {
        let workbench = testing::window(cx, false);
        workbench.update(cx, |this, cx| {
            open(this, cx);
            add(this, "-oProxyCommand=x", cx);
            assert_eq!(this.machines.adding().unwrap().error, Some(NOT_A_TARGET));
            let field = this.machines.adding().unwrap().target.clone();
            field.update(cx, |field, cx| field.replace("ana@gpu", cx));
        });
        cx.run_until_parked();
        workbench.read_with(cx, |this, _| {
            assert_eq!(this.machines.adding().unwrap().error, None);
        });
    }

    #[gpui::test]
    fn a_refused_disk_write_keeps_a_removed_or_changed_machine_and_reports_it(
        cx: &mut TestAppContext,
    ) {
        let dir = std::env::temp_dir().join(format!("soyeht-disk-refused-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let workbench = testing::window(cx, true);
        workbench.update(cx, |this, cx| {
            let mut set = Set::open_with(dir.join("e.sock"), Autostart::Off, None, PathBuf::new());
            let target = soyeht_client::machines::Target::parse("ana@box").unwrap();
            let id = set
                .add("box", soyeht_client::machines::Route::Ssh { target })
                .unwrap();
            // Block saving by replacing machines.json with a non-empty directory.
            let file = dir.join("machines.json");
            let _ = std::fs::remove_file(&file);
            std::fs::create_dir_all(file.join("blocked")).unwrap();
            this.machines = Roster::new(set);
            this.machines.listeners.clear();
            super::switch(this, &id, cx);
            for _ in 0..2 {
                remove(this, &id, 1, cx);
            }
            assert!(this.machines.has_remote());
            assert!(says_not_saved(this));
            this.state = soyeht_client::State::default();
            testing::tell(this, held_as_changed().into(), cx);
            super::confirm(this, &id, cx);
            assert!(says_not_saved(this));
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn says_not_saved(window: &Workbench) -> bool {
        let problem = window.state.problem().unwrap_or_default();
        problem.contains(MACHINE_NOT_SAVED)
    }

    /// Another engine answers at the machine in view.
    fn held_as_changed() -> [Event; 2] {
        let changed = soyeht_client::machines::Held::Changed {
            recorded: "old".into(),
            answered: "new".into(),
        };
        [Event::Held(changed), Event::Disconnected("held".into())]
    }

    /// A window with the paired machine "mac", whose engine is at `address`.
    fn window_with_paired(
        address: &str,
        cx: &mut TestAppContext,
    ) -> (Entity<Workbench>, MachineId) {
        let credential = soyeht_client::device::Credential::from_json(
            &json!({"engine_id": "e-paired", "device_id": "d", "address": address,
                "token": "t", "key": "k", "engine_key": "k"})
            .to_string(),
        )
        .unwrap();
        let (engine, unreached) = soyeht_client::Engine::start(PathBuf::from("no-engine.sock"));
        std::mem::forget(unreached);
        let (_, events) = async_channel::unbounded();
        let route = soyeht_client::machines::Route::Paired { credential };
        let workbench = testing::window(cx, false);
        let id = workbench.update(cx, |this, cx| {
            let id = this
                .machines
                .set
                .replay_beside("mac", route, (engine, events));
            super::attach(this, &id, cx);
            this.machines.listeners.clear();
            id
        });
        (workbench, id)
    }

    #[gpui::test]
    fn a_paired_machine_offers_remove_in_the_list_and_can_be_removed(cx: &mut TestAppContext) {
        let (workbench, id) = window_with_paired("127.0.0.1:9", cx);
        workbench.update(cx, |this, cx| this.toggle_menu(Menu::Machines, cx));
        let window = testing::draw(cx, &workbench);
        click_remove(window, &id, 1);
        click_remove(window, &id, 1);
        window.run_until_parked();
        workbench.read_with(window, |this, _| {
            assert!(!this.machines.is_removing(&id));
            assert!(this.machines.set.machine(&id).is_none());
            let problem = this.state.problem().unwrap_or_default();
            assert!(
                problem.contains("mac") && problem.contains(super::MACHINE_REMOVE_STILL_LISTED),
                "{problem}"
            );
        });
    }

    #[gpui::test]
    fn removing_a_paired_machine_keeps_it_marked_removing_until_revocation_ends(
        cx: &mut TestAppContext,
    ) {
        let (workbench, id) = window_with_paired("127.0.0.1:9", cx);
        workbench.update(cx, |this, cx| {
            // Two presses start the off-thread revocation; the machine stays in the list meanwhile.
            remove(this, &id, 1, cx);
            remove(this, &id, 1, cx);
            assert!(this.machines.is_removing(&id));
            assert!(this.machines.set.machine(&id).is_some());
            // A further press while removing does nothing.
            remove(this, &id, 1, cx);
            assert!(this.machines.is_removing(&id));
        });
        cx.run_until_parked();
        workbench.read_with(cx, |this, _| {
            assert!(!this.machines.is_removing(&id));
            assert!(this.machines.set.machine(&id).is_none());
        });
    }

    #[gpui::test]
    fn a_paired_machine_that_already_revoked_this_computer_is_removed_without_dialling(
        cx: &mut TestAppContext,
    ) {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        listener.set_nonblocking(true).unwrap();
        let (workbench, id) = window_with_paired(&addr, cx);
        workbench.update(cx, |this, cx| {
            super::switch(this, &id, cx);
            testing::tell(this, ends(Reason::Revoked), cx);
            for _ in 0..2 {
                remove(this, &id, 1, cx);
            }
            assert!(!this.machines.is_removing(&id));
            assert!(this.machines.set.machine(&id).is_none());
            assert!(this.state.problem().is_none());
        });
        assert!(listener.accept().is_err(), "it must not dial to revoke");
    }

    #[gpui::test]
    fn confirming_a_changed_engine_forgets_the_old_name_and_user(cx: &mut TestAppContext) {
        let workbench = testing::window(cx, true);
        workbench.update(cx, |this, cx| {
            let id = this.machines.in_view().clone();
            testing::tell(
                this,
                vec![Event::Machine(soyeht_protocol::EngineMachine {
                    name: "old-box".into(),
                    system: soyeht_protocol::MachineSystem::Linux,
                    architecture: None,
                    user: Some("ana".into()),
                })],
                cx,
            );
            testing::tell(this, held_as_changed().into(), cx);
            assert!(this.machines.presence().unwrap().named().is_some());
            super::confirm(this, &id, cx);
            assert!(this.machines.presence().unwrap().named().is_none());
        });
    }
}
