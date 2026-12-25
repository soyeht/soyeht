//! Adding a machine and forgetting one (contract 22, section 4.2): a sheet takes the target the
//! person types, which must be a target of the grammar before it reaches `ssh`, and the machine is
//! kept and dialled. Forgetting one drops its replica and its listener with it.

use super::{Roster, attach, end_moves_of, hand_to_moves, switch, unsent};
use crate::{
    composer_field::{ComposerEvent, ComposerField, new_form_field},
    workbench::{Workbench, quit},
};
use gpui::{Context, Entity};
use soyeht_client::{
    machines::{MachineId, Presence, RemovalRule, Target, scrub},
    r#move::Held,
};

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
    if window.machines.set.target(id).is_none() {
        return;
    }
    let rule = removal(window, id);
    let key = removal_key(id, rule);
    if (rule == RemovalRule::Refuse || clicks > 1) && window.menus.is_armed(&key) {
        return;
    }
    if !window.menus.confirm(&key) {
        cx.notify();
        return;
    }
    // The list may have no button left to close it with.
    window.menus.close();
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
    if window.machines.set.target(id).is_none() || removal(window, id) == RemovalRule::Refuse {
        unsent::removal_off(window);
        cx.notify();
        return;
    }
    if id == window.machines.in_view() {
        switch(window, &MachineId::local(), cx);
    }
    let ended = window.machines.set.computers(id).source;
    let engine = ended.map(|computer| computer.peer.engine_id);
    end_moves_of(window, id, engine.as_deref());
    // `Set::remove` waits for the engine to revoke this computer's device, which only a paired
    // machine has. One reached by `ssh` (checked above) has none: its engine is told to stop and
    // the file is written, so this runs on the interface's own thread.
    window.machines.set.remove(id);
    window.machines.presences.remove(id);
    window.machines.parked.remove(id);
    window.machines.listeners.remove(id);
    hand_to_moves(window);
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
            // The set of the tests writes nothing.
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
            let id = this.machines.in_view().clone();
            let set = &this.machines.set;
            set.replay_engine(&MachineId::local(), ("e-this", "here"), Vec::new());
            set.replay_engine(&id, ("e-box", "box"), Vec::new());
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
}
