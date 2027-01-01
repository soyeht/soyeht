//! What a machine that is not in view asks of its engine: its replica goes on, and the window draws
//! another one.

use super::{Roster, Workbench};
use crate::layout_edit::TerminalPlace;
use crate::workbench::web::web_panes;
use gpui::Context;
use soyeht_client::{
    Command, Effect, Engine, Error, Event, State, machines::MachineId, state::problem::kind,
};
use soyeht_protocol::EventName;

/// Applies `events` to the parked machine `id`: its replica goes on, closed panes release their
/// views, and this computer's web registry drops pages whose pane is gone.
pub(super) fn apply(
    id: &MachineId,
    events: Vec<Event>,
    window: &mut Workbench,
    cx: &mut Context<Workbench>,
) {
    let room = window.stage.room;
    let local = id == &MachineId::local();
    let web_changed = local && Workbench::may_change_web_panes(&events);
    let Roster { set, parked, .. } = &mut window.machines;
    let (Some(parked), Some(machine)) = (parked.get_mut(id), set.machine(id)) else {
        return;
    };
    let place = TerminalPlace::new(room, &parked.stage, parked.destination);
    let shown = !events.iter().all(is_pane_output);
    for event in events {
        if local
            && let Event::PromptTaken { pane_id, typed, .. } = &event
            && let Some(kept) = window.kept_drafts.as_mut()
        {
            kept.taken(pane_id, typed, std::time::Instant::now());
        }
        parked.tasks_ui.answered(&event);
        crate::loop_form::answered(&mut parked.panes, &parked.state, &event);
        let effects = parked.state.apply(event);
        carry_out(&machine.engine, &mut parked.state, place, effects);
    }
    parked.state.draw_one_overdue_history();
    // Only what is shown can close a pane: the output of a terminal pays nothing here.
    if shown {
        parked
            .panes
            .forget_closed(&parked.state, &mut parked.markdown);
    }
    if web_changed && let Some(web) = &window.web {
        web.prune(web_panes(&parked.state));
    }
    if local {
        window.raise_alerts(cx);
    }
    // Only the list of machines and its marks can have changed on screen.
    if shown {
        cx.notify();
    }
}

/// Whether the event is only what a terminal printed or an agent wrote: nothing the list of machines
/// shows of a machine that is not in view, and by far the most of what it tells.
pub(super) fn is_pane_output(event: &Event) -> bool {
    matches!(
        event,
        Event::Terminal(_)
            | Event::Notification {
                name: EventName::PaneUpdate,
                ..
            }
    )
}

/// Does what the replica of a machine that is not in view asks of its engine. What only the window
/// in front can do (taking the keyboard) waits until the machine is in view.
pub(super) fn carry_out(
    engine: &Engine,
    state: &mut State,
    place: TerminalPlace,
    effects: Vec<Effect>,
) {
    let mut pending = effects;
    while !pending.is_empty() {
        let mut next = Vec::new();
        for effect in pending {
            let mut commands = effect.commands();
            match effect {
                Effect::Resync => engine.resync(),
                Effect::StoreLayout {
                    workspace_id,
                    layout,
                } => commands.push(Command::SetLayout {
                    workspace_id,
                    layout,
                }),
                Effect::Send(command) => commands.push(command),
                // Its line is there when the machine comes into view.
                Effect::Lost(paths) => state.report_lost(paths),
                Effect::Say(text) => state.report(kind::EDITOR_NOT_DONE, text),
                _ => {}
            }
            for command in commands {
                let command = place.sized(state, command);
                let failure = command.failure(&Error::Busy);
                if engine.send_for(state, command).is_err()
                    && let Some(event) = failure
                {
                    next.extend(state.apply(event));
                }
            }
        }
        pending = next;
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing;
    use super::*;
    use soyeht_client::{Event, machines::MachineId};

    #[gpui::test]
    fn a_terminal_opened_on_a_machine_that_is_not_in_view_has_the_room_of_the_window(
        cx: &mut gpui::TestAppContext,
    ) {
        let workbench = testing::window(cx, true);
        testing::draw(cx, &workbench);
        workbench.update(cx, |this, _| {
            let room = this.stage.room;
            let local = MachineId::local();
            let parked = this.machines.parked.get_mut(&local).unwrap();
            assert!(parked.stage.room.is_none(), "it was never drawn");
            let connected = Event::Connected(testing::snapshot("terminal"));
            parked.state.apply(connected);
            let workspace = parked.state.selected_workspace().unwrap();
            let workspace_id = workspace.workspace_id.clone();
            parked.state.expect_open(7, &workspace_id);
            let place = TerminalPlace::new(room, &parked.stage, parked.destination);
            let shell = parked
                .state
                .open_pane_request(workspace_id.clone(), None, None, 7);
            let asked = |command| match command {
                Command::CreateTerminal { size, .. } => size,
                _ => None,
            };
            let there = asked(place.sized(&parked.state, shell.clone()));
            // The machine in view has the same panes, and asks for the size they are drawn at.
            this.state.expect_open(7, &workspace_id);
            let here = asked(this.sized(shell));
            assert!(here.is_some());
            assert_eq!(there, here);
        });
    }

    #[gpui::test]
    fn parked_machine_repaints_only_on_shown_change(cx: &mut gpui::TestAppContext) {
        let workbench = testing::window(cx, false);
        let hits = crate::workbench::repaint_tests::repaints(cx, &workbench);
        let other = cx.read(|cx| workbench.read(cx).machines.rows(None)[1].id.clone());
        let send = |cx: &mut gpui::TestAppContext, ev| {
            hits.set(false);
            workbench.update(cx, |this, cx| {
                super::super::apply_from(this, &other, vec![ev], cx)
            });
            cx.run_until_parked();
            hits.get()
        };
        assert!(send(cx, Event::Connected(testing::snapshot("agent"))));
        let note = |name, params| Event::Notification { name, params };
        let upd = note(
            soyeht_protocol::EventName::PaneUpdate,
            serde_json::json!({"eventId": "1", "at": "now", "paneId": "t",
                "kind": "agent_message_chunk", "generation": 1, "seq": "1", "localId": "m1",
                "text": "hi", "complete": true}),
        );
        assert!(!send(cx, upd));
        let perm = note(
            soyeht_protocol::EventName::PanePermissionRequested,
            serde_json::json!({"eventId": "2", "at": "now", "paneId": "t", "requestId": "r",
                "generation": 1, "promptId": "p", "title": "Run", "detail": "", "options": [],
                "expiresAt": "later"}),
        );
        assert!(send(cx, perm));
    }

    #[gpui::test]
    fn parked_machine_prunes_closed_pane_views_and_local_web_pages(cx: &mut gpui::TestAppContext) {
        let workbench = testing::window(cx, true);
        let (tx, _rx) = async_channel::unbounded();
        let registry = crate::web_page::WebRegistry::new(std::path::PathBuf::from("p"), 0, tx);
        let closed = |pane_id: &str| Event::Notification {
            name: EventName::PaneClosed,
            params: serde_json::json!({
                "eventId": "1", "at": "now", "paneId": pane_id, "workspaceId": "w"
            }),
        };
        let mut shot = testing::snapshot("web");
        let mut second = shot.panes[0].clone();
        second.pane_id = "w2".into();
        shot.panes.push(second);
        workbench.update(cx, |this, cx| {
            this.web = Some(std::sync::Arc::clone(&registry));
            testing::tell_local(this, vec![Event::Connected(shot)], cx);
            let parked = this.machines.parked.get_mut(&MachineId::local()).unwrap();
            parked.panes.of("t");
            parked.panes.of("w2");
            let preview = parked.markdown.preview_blocks("w2", "# gone");
            assert!(registry.has_live("t") && registry.has_live("w2"));
            assert!(!registry.is_making("t"));

            testing::tell_local(this, vec![closed("w2")], cx);
            let parked = this.machines.parked.get_mut(&MachineId::local()).unwrap();
            assert!(parked.panes.get("w2").is_none() && parked.panes.get("t").is_some());
            assert!(!std::sync::Arc::ptr_eq(
                &preview,
                &parked.markdown.preview_blocks("w2", "# gone")
            ));
            assert!(!registry.has_live("w2"));
            assert!(registry.has_live("t") && !registry.is_making("t"));

            let remote = this.machines.in_view().clone();
            super::super::switch(this, &MachineId::local(), cx);
            this.machines.parked.get_mut(&remote).unwrap().panes.of("t");
            super::super::apply_from(this, &remote, vec![closed("t")], cx);
            let parked = this.machines.parked.get(&remote).unwrap();
            assert!(parked.panes.get("t").is_none());
            assert!(registry.has_live("t"));
        });
    }

    #[gpui::test]
    fn machine_event_refreshes_local_computer_name_for_moves(cx: &mut gpui::TestAppContext) {
        let workbench = testing::window(cx, false);
        workbench.update(cx, |this, cx| {
            let local = MachineId::local();
            this.machines
                .set
                .replay_engine(&local, ("e-this", ""), Vec::new());
            testing::tell(this, vec![Event::Connected(testing::snapshot("agent"))], cx);
            let before = this.computers.source.as_ref().unwrap();
            assert_eq!(before.peer.name, "another computer");
            this.machines
                .set
                .replay_engine(&local, ("e-this", "Studio"), Vec::new());
            testing::tell(this, vec![testing::runs("macos")], cx);
            let after = this.computers.source.as_ref().unwrap();
            assert_eq!((&*after.peer.name, &*after.name), ("Studio", "Studio"));
        });
    }

    #[gpui::test]
    fn parked_machine_clears_loop_submitting_on_answer_failure_and_reconnect(
        cx: &mut gpui::TestAppContext,
    ) {
        let workbench = testing::agent_window(cx);
        let config: soyeht_protocol::LoopConfig = testing::typed(serde_json::json!({
            "prompt": "check", "interval": 60, "maxRounds": 10,
            "stopWhen": "round_limit", "enabled": true,
        }));
        workbench.update(cx, |this, cx| {
            let local = MachineId::local();
            let other = this.machines.rows(None)[1].id.clone();
            let pane = this.state.panes()[0].clone();
            let submit_and_park = |this: &mut Workbench, cx: &mut Context<Workbench>| {
                this.toggle_menu(crate::open_menu::Menu::Loop(pane.pane_id.clone()), cx);
                this.ensure_loop_form(&pane, cx);
                let prompt = this.loop_form(&pane.pane_id).unwrap().prompt.clone();
                prompt.update(cx, |field, cx| field.replace("check", cx));
                this.toggle_loop(&pane.pane_id, cx);
                this.apply_loop(&pane, cx);
                let ticket = this.loop_form(&pane.pane_id).unwrap().submitting.unwrap();
                super::super::switch(this, &other, cx);
                ticket
            };

            let ticket = submit_and_park(this, cx);
            testing::tell_local(
                this,
                vec![Event::LoopSet {
                    pane_id: pane.pane_id.clone(),
                    config,
                    ticket,
                }],
                cx,
            );
            super::super::switch(this, &local, cx);
            assert!(this.loop_form(&pane.pane_id).is_none());

            for make_event in [
                (|ticket| Event::OpenFailed { ticket }) as fn(u64) -> Event,
                |_| Event::Disconnected("lost".into()),
                |_| Event::Connected(testing::snapshot("agent")),
            ] {
                let ticket = submit_and_park(this, cx);
                testing::tell_local(this, vec![make_event(ticket)], cx);
                super::super::switch(this, &local, cx);
                assert!(this.loop_form(&pane.pane_id).unwrap().submitting.is_none());
                this.panes.get_mut(&pane.pane_id).unwrap().loop_form = None;
            }
        });
    }
}
