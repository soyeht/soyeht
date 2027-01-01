//! Quitting the app while typed text is not in its file (contract 09, item 14a). Every way to
//! quit comes here: the shortcut and the menu, the close button, and the window system's own
//! close. The rule, the names and the words are `soyeht_client::quit_rule`; what waits is sent
//! first, for a bounded time, and the question has a button that quits, so the app can always be
//! quit.

use super::{Workbench, machines::unsent};
use gpui::{App, Context, Entity, Task, Window};
use soyeht_client::quit_rule::Quit;
use soyeht_protocol::client_policy::MACHINE_PROBE_MS;
use std::time::Duration;

/// How often the window looks whether what it sends has arrived.
const STEP_MS: u64 = 20;

#[derive(Default)]
pub(crate) struct QuitUi {
    pub(crate) rule: Quit,
    /// The wait for what is being sent.
    wait: Option<Task<()>>,
    /// What ends the app in place of a plain quit, once that is decided.
    then: Option<Leave>,
}

type Leave = Box<dyn FnOnce(&mut Workbench, &mut Context<Workbench>)>;

/// The shortcut and the menu ask, whatever window is in front.
pub(crate) fn request_from_anywhere(cx: &mut App) {
    // Asked from inside an update of the window, which is free again after it.
    cx.defer(|cx| {
        let window = cx
            .windows()
            .into_iter()
            .find_map(|window| window.downcast::<Workbench>());
        // With no window to ask in, there is nothing typed to lose.
        let Some(window) = window else {
            cx.quit();
            return;
        };
        // A window that cannot be asked keeps the app, with what was typed in it.
        if window.update(cx, request).is_err() {
            soyeht_platform::log::event("desktop.quit_not_asked", &[]);
        }
    });
}

/// Makes the window system's own close of `window` a request to quit.
pub(crate) fn watch_close(window: &Window, cx: &App, workbench: &Entity<Workbench>) {
    let workbench = workbench.downgrade();
    window.on_window_should_close(cx, move |window, cx| {
        // An entity's update fails only when the entity is gone, and then nothing typed is left
        // to lose.
        workbench
            .update(cx, |this, cx| may_close(this, window, cx))
            .unwrap_or(true)
    });
}

/// Waits until `waits` no longer holds or the time is over, then does `then`.
pub(super) fn after_sends(
    cx: &mut Context<Workbench>,
    waits: impl Fn(&Workbench) -> bool + 'static,
    then: impl FnOnce(&mut Workbench, &mut Context<Workbench>) + 'static,
) -> Task<()> {
    cx.spawn(async move |this, cx| {
        for _ in 0..MACHINE_PROBE_MS / STEP_MS {
            if !this
                .update(cx, |this, _| waits(this))
                .is_ok_and(|waits| waits)
            {
                break;
            }
            cx.background_executor()
                .timer(Duration::from_millis(STEP_MS))
                .await;
        }
        // It fails only once the window is gone, and the app with it.
        if this.update(cx, then).is_err() {
            soyeht_platform::log::event("desktop.quit_wait_window_gone", &[]);
        }
    })
}

impl QuitUi {
    /// Whether the question is on screen.
    pub(crate) fn asks(&self) -> bool {
        matches!(self.rule, Quit::Asking(_))
    }
}

/// A request to quit, from any of the ways to.
pub(crate) fn request(workbench: &mut Workbench, window: &mut Window, cx: &mut Context<Workbench>) {
    workbench.commit_preedit(cx);
    window.activate_window();
    decide(workbench, cx);
}

/// For what ends the app and cannot be called off once begun, the uninstall: typed text is sent,
/// and asked about, before `begin` runs. Kept, it never runs. While a quit is being decided, or
/// was, nothing is started.
pub(crate) fn before(
    workbench: &mut Workbench,
    cx: &mut Context<Workbench>,
    begin: impl FnOnce(&mut Workbench, &mut Context<Workbench>) + 'static,
) -> bool {
    if workbench.quit.rule != Quit::Open {
        return false;
    }
    workbench.quit.then = Some(Box::new(begin));
    workbench.commit_preedit(cx);
    decide(workbench, cx);
    true
}

/// What was to end the app did not begin after all: the yes is withdrawn.
pub(crate) fn stays(workbench: &mut Workbench) {
    workbench.quit.wait = None;
    workbench.quit.rule = Quit::Open;
    workbench.quit.then = None;
    workbench.uninstall.stop_waiting();
    unsent::end_quit(workbench);
}

fn decide(workbench: &mut Workbench, cx: &mut Context<Workbench>) {
    let holds = !unsent::all(workbench).is_empty();
    if workbench.quit.rule.requested(holds) {
        unsent::send_all(workbench);
        let waits = |this: &Workbench| unsent::all(this).iter().any(|file| file.may_arrive);
        workbench.quit.wait = Some(after_sends(cx, waits, |this, cx| {
            let left = unsent::all(this);
            this.quit.rule.sent(&left);
            leave_if_decided(this, cx);
        }));
    }
    leave_if_decided(workbench, cx);
}

/// The window system asks whether the window may close, which quits the app.
fn may_close(workbench: &mut Workbench, window: &mut Window, cx: &mut Context<Workbench>) -> bool {
    request(workbench, window, cx);
    workbench.quit.rule == Quit::Leaving && !workbench.uninstall.working()
}

/// The person's answer to the question.
pub(crate) fn answer(workbench: &mut Workbench, quit: bool, cx: &mut Context<Workbench>) {
    workbench.quit.rule.answered(quit);
    if workbench.quit.rule == Quit::Open {
        stays(workbench);
    }
    leave_if_decided(workbench, cx);
}

fn leave_if_decided(workbench: &mut Workbench, cx: &mut Context<Workbench>) {
    if workbench.quit.rule == Quit::Leaving {
        // The uninstall ends the app itself, or stays to say why it did not start.
        if workbench.uninstall.working() {
            return;
        }
        workbench.flush_kept_drafts(cx);
        match workbench.quit.then.take() {
            Some(begin) => begin(workbench, cx),
            None => cx.quit(),
        }
    }
    cx.notify();
}

/// Takes a key pressed while the question is on screen: Return and Escape keep the app open, and
/// no other key does anything under it.
pub(super) fn takes_key(workbench: &mut Workbench, key: &str, cx: &mut Context<Workbench>) -> bool {
    let asks = workbench.quit.asks();
    if asks {
        if matches!(key, "escape" | "enter") {
            answer(workbench, false, cx);
        }
        cx.stop_propagation();
    }
    asks
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        uninstall_ui,
        workbench::machines::{self, form, testing, unsent},
    };
    use gpui::{EntityInputHandler as _, Modifiers, TestAppContext, VisualTestContext};
    use serde_json::json;
    use soyeht_client::{
        Command, Effect, Event, Snapshot,
        editor::{Because, EditorCommand, EditorEvent, Failure, Unsent},
        machines::{Held, MachineId},
        uninstall::{Refusal, Uninstall, Way},
    };
    use soyeht_protocol::EventName;
    use std::{
        cell::RefCell,
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        },
    };

    thread_local! {
        /// The key of the write `typed` sent, which the engine's answer repeats.
        static KEY: RefCell<String> = RefCell::default();
    }

    fn file(revision: &str) -> serde_json::Value {
        json!({
            "fileId": "main", "paneId": "t", "workspaceId": "w", "path": "src/main.rs",
            "language": "rust", "revision": revision, "diskRevision": "1", "lineCount": 1,
            "byteCount": "3", "dirty": true, "conflicted": false, "watching": true
        })
    }

    /// The engine took the write `typed` sent.
    fn written() -> Event {
        Event::Editor(EditorEvent::Written {
            file_id: "main".into(),
            key: KEY.with_borrow(String::clone),
            result: Box::new(testing::typed(
                json!({"file": file("2"), "changedLines": [0]}),
            )),
        })
    }

    /// A window whose machine in view has `x` typed into the file of the editor pane `t`, on its
    /// way to the engine.
    fn typed(cx: &mut TestAppContext, remote: bool) -> Entity<Workbench> {
        let workbench = testing::window(cx, remote);
        workbench.update(cx, |this, cx| {
            let connected = Event::Connected(Snapshot {
                files: vec![testing::typed(file("1"))],
                ..testing::snapshot("editor")
            });
            let page = testing::page_of_ab(file("1"));
            testing::tell(this, vec![connected, page], cx);
            let sent = this.state.editors.insert("t", "x");
            let key = sent.into_iter().find_map(|effect| match effect {
                Effect::Send(Command::Editor(EditorCommand::Write { key, .. })) => Some(key),
                _ => None,
            });
            KEY.set(key.unwrap());
        });
        workbench
    }

    fn lose_the_connection(cx: &mut TestAppContext, workbench: &Entity<Workbench>) {
        workbench.update(cx, |this, cx| {
            testing::tell(this, vec![Event::Disconnected("gone".into())], cx);
        });
    }

    /// The same with no connection left to send it by.
    fn typed_offline(cx: &mut TestAppContext) -> Entity<Workbench> {
        let workbench = typed(cx, false);
        lose_the_connection(cx, &workbench);
        workbench
    }

    /// Lets one step of the wait for the sends go by.
    fn step(window: &mut VisualTestContext) {
        window
            .executor()
            .advance_clock(Duration::from_millis(STEP_MS));
        window.run_until_parked();
    }

    /// A request to quit that does not leave at once, as far as it goes before time passes.
    fn ask(window: &mut VisualTestContext, workbench: &Entity<Workbench>) {
        assert!(!may_close(window, workbench));
        window.run_until_parked();
    }

    fn may_close(window: &mut VisualTestContext, workbench: &Entity<Workbench>) -> bool {
        let workbench = workbench.clone();
        window.update(|window, cx| {
            workbench.update(cx, |this, cx| super::may_close(this, window, cx))
        })
    }

    fn click(window: &mut VisualTestContext, selector: &'static str) {
        let button = window.debug_bounds(selector).unwrap();
        window.simulate_click(button.center(), Modifiers::default());
        window.run_until_parked();
    }

    fn rule(window: &mut VisualTestContext, workbench: &Entity<Workbench>) -> Quit {
        window.read(|cx| workbench.read(cx).quit.rule.clone())
    }

    fn assert_asking(window: &mut VisualTestContext, workbench: &Entity<Workbench>) {
        assert!(matches!(rule(window, workbench), Quit::Asking(_)));
    }

    /// A window asked to quit with what `typed` wrote still on its way.
    fn quitting(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
        let workbench = typed(cx, false);
        let window = testing::draw(cx, &workbench);
        ask(window, &workbench);
        (workbench, window)
    }

    #[gpui::test]
    fn with_nothing_typed_the_window_closes_at_once(cx: &mut TestAppContext) {
        let workbench = testing::window(cx, false);
        let window = testing::draw(cx, &workbench);
        assert!(may_close(window, &workbench));
    }

    #[gpui::test]
    fn the_window_systems_close_is_a_request_to_quit(cx: &mut TestAppContext) {
        let workbench = typed_offline(cx);
        let window = testing::draw(cx, &workbench);
        window.update(|window, cx| watch_close(window, cx, &workbench));
        assert!(!window.simulate_close());
        window.run_until_parked();
        assert_asking(window, &workbench);
    }

    #[gpui::test]
    fn text_no_engine_can_take_is_asked_about_and_kept_until_the_person_says(
        cx: &mut TestAppContext,
    ) {
        let workbench = typed_offline(cx);
        let window = testing::draw(cx, &workbench);
        // Something else has the keyboard: the question takes it.
        let elsewhere = workbench.update(window, |_, cx| cx.focus_handle());
        window.update(|window, cx| window.focus(&elsewhere, cx));
        ask(window, &workbench);
        workbench.update_in(window, |this, window, cx| {
            assert_eq!(window.focused(cx), Some(this.focus.clone()));
        });
        let Quit::Asking(message) = rule(window, &workbench) else {
            panic!("not asked");
        };
        assert!(message.contains("main.rs"), "{message}");
        // Another key does nothing, and Escape and Return keep the app open.
        let held = |window: &mut VisualTestContext| {
            let unsent = workbench.update(window, |this, _| this.state.editors.unsent());
            (unsent, rule(window, &workbench))
        };
        let before = held(window);
        window.simulate_keystrokes("y");
        window.run_until_parked();
        assert_eq!(held(window), before);
        for key in ["escape", "enter"] {
            ask(window, &workbench);
            window.simulate_keystrokes(key);
            window.run_until_parked();
            assert_eq!(rule(window, &workbench), Quit::Open, "{key}");
        }
        ask(window, &workbench);
        click(window, "quit-question-keep");
        assert_eq!(rule(window, &workbench), Quit::Open);
        ask(window, &workbench);
        click(window, "quit-question-quit");
        assert!(may_close(window, &workbench));
    }

    #[gpui::test]
    fn what_the_engine_takes_in_time_quits_without_a_question(cx: &mut TestAppContext) {
        let (workbench, window) = quitting(cx);
        step(window);
        assert_eq!(rule(window, &workbench), Quit::Sending);
        workbench.update(window, |this, cx| testing::tell(this, vec![written()], cx));
        step(window);
        assert_eq!(rule(window, &workbench), Quit::Leaving);
    }

    /// The write numbered `send` of the file `typed` wrote in did not come through, for `why`.
    fn not_taken(send: u64, why: Unsent) -> Event {
        Event::Editor(EditorEvent::Failed(Failure::Write {
            file_id: "main".into(),
            send,
            why,
            reason: "No.".into(),
        }))
    }

    #[gpui::test]
    fn what_waits_to_be_tried_again_is_sent_at_once(cx: &mut TestAppContext) {
        let workbench = typed(cx, false);
        workbench.update(cx, |this, cx| {
            testing::tell(this, vec![not_taken(1, Unsent::Late)], cx);
        });
        let window = testing::draw(cx, &workbench);
        assert!(!may_close(window, &workbench));
        // The engine refuses the third send: the first try that waits is the second, and only the
        // quit makes the third.
        workbench.update(window, |this, cx| {
            let refused = not_taken(3, Unsent::Refused(Because::Other));
            testing::tell(this, vec![refused], cx);
        });
        step(window);
        assert_asking(window, &workbench);
    }

    #[gpui::test]
    fn an_engine_that_does_not_answer_is_waited_for_only_so_long(cx: &mut TestAppContext) {
        let (workbench, window) = quitting(cx);
        let steps = u32::try_from(MACHINE_PROBE_MS / STEP_MS).unwrap();
        for _ in 0..=steps {
            step(window);
        }
        assert_asking(window, &workbench);
    }

    /// "Remove this machine" of the machine in view, pressed twice; true while it is still there.
    fn remove_in_view(window: &mut VisualTestContext, workbench: &Entity<Workbench>) -> bool {
        workbench.update(window, |this, cx| {
            let id = this.machines.in_view().clone();
            form::remove(this, &id, 1, cx);
            form::remove(this, &id, 1, cx);
            this.machines.has_remote()
        })
    }

    #[gpui::test]
    fn removing_a_machine_sends_what_was_typed_there_first(cx: &mut TestAppContext) {
        let workbench = typed(cx, true);
        let window = testing::draw(cx, &workbench);
        assert!(remove_in_view(window, &workbench), "it waits for the send");
        workbench.update(window, |this, cx| testing::tell(this, vec![written()], cx));
        step(window);
        assert!(!workbench.update(window, |this, _| this.machines.has_remote()));

        // Nothing can be sent: it goes at once.
        let workbench = typed(cx, true);
        lose_the_connection(cx, &workbench);
        let window = testing::draw(cx, &workbench);
        assert!(!remove_in_view(window, &workbench));
    }

    #[gpui::test]
    fn a_machine_that_stays_after_all_treats_what_is_refused_as_ever(cx: &mut TestAppContext) {
        let workbench = typed(cx, true);
        workbench.update(cx, |this, _| {
            // The file is a writing document from here on, with more typed behind the write.
            this.state.writing_retype("t", "yxab", (1, 1)).unwrap();
            testing::name_engines(this);
        });
        let window = testing::draw(cx, &workbench);
        assert!(remove_in_view(window, &workbench), "it waits for the send");
        // A move opens on it meanwhile, so it stays.
        workbench.update(window, |this, cx| {
            let params = json!({"eventId": "1", "at": "now", "moveId": "m", "side": "source",
                "state": "prepared", "paneId": "t", "peer": {"engineId": "e-this", "name": "here"}});
            let name = EventName::MoveUpdated;
            testing::tell(this, vec![Event::Notification { name, params }], cx);
        });
        for _ in 0..=u32::try_from(MACHINE_PROBE_MS / STEP_MS).unwrap() {
            step(window);
        }
        workbench.update(window, |this, cx| {
            assert!(this.machines.has_remote());
            // The menu that would have said why closed when the person confirmed.
            let why = soyeht_client::machines::RemovalRule::Refuse.note().unwrap();
            assert!(this.state.problem().unwrap().ends_with(why));
            let refused = not_taken(1, Unsent::Refused(Because::Other));
            testing::tell(this, vec![refused], cx);
            assert!(this.state.editors.unsent().is_empty(), "it is not kept");
        });
    }

    #[gpui::test]
    fn going_on_with_a_changed_engine_asks_twice_while_text_would_be_lost(cx: &mut TestAppContext) {
        let workbench = typed(cx, true);
        workbench.update(cx, |this, cx| {
            let changed = Held::Changed {
                recorded: "e-old".into(),
                answered: "e-new".into(),
            };
            let held = vec![Event::Held(changed), Event::Disconnected("held".into())];
            testing::tell(this, held, cx);
            let id = this.machines.in_view().clone();
            machines::confirm(this, &id, cx);
            assert_eq!(
                this.state.editors.unsent().len(),
                1,
                "the first press only asks"
            );
            assert!(unsent::change_note(this, &id).is_some());
            machines::confirm(this, &id, cx);
            assert!(this.state.editors.unsent().is_empty());
        });
    }

    #[gpui::test]
    fn an_uninstall_asks_about_typed_text_before_its_command_starts(cx: &mut TestAppContext) {
        let workbench = typed_offline(cx);
        workbench.update(cx, |this, _| {
            this.uninstall = Uninstall::of(Way::Ask { afterwards: None });
            this.uninstall.ask();
        });
        let window = testing::draw(cx, &workbench);
        let started = Arc::new(AtomicUsize::new(0));
        let press = |window: &mut VisualTestContext, refused: bool| {
            let started = started.clone();
            let command = move |_, _| {
                started.fetch_add(1, Ordering::SeqCst);
                if refused {
                    Err(Refusal::OtherWindow(1))
                } else {
                    Ok(())
                }
            };
            workbench.update(window, |this, cx| {
                uninstall_ui::answer_with(this, false, command, cx);
            });
            window.run_until_parked();
        };

        press(window, false);
        assert_asking(window, &workbench);
        assert_eq!(started.load(Ordering::SeqCst), 0, "asked first");
        click(window, "quit-question-keep");
        assert_eq!(started.load(Ordering::SeqCst), 0, "kept: nothing starts");
        assert!(!workbench.update(window, |this, _| this.uninstall.working()));

        // A command that is refused takes the yes with it.
        press(window, true);
        click(window, "quit-question-quit");
        assert_eq!(started.load(Ordering::SeqCst), 1);
        assert_eq!(rule(window, &workbench), Quit::Open);

        press(window, false);
        assert_asking(window, &workbench);
        click(window, "quit-question-quit");
        assert_eq!(started.load(Ordering::SeqCst), 2);
        assert!(may_close(window, &workbench), "nothing is asked again");
    }

    #[gpui::test]
    fn what_an_input_method_is_still_composing_is_typed_text_too(cx: &mut TestAppContext) {
        let workbench = typed(cx, false);
        workbench.update(cx, |this, cx| testing::tell(this, vec![written()], cx));
        let window = testing::draw(cx, &workbench);
        // A composition lives only in the window the person is at.
        window.update(|window, _| window.activate_window());
        window.run_until_parked();
        workbench.update_in(window, |this, window, cx| {
            assert!(this.state.editors.unsent().is_empty());
            this.state.focus_pane("t");
            window.focus(&this.focus, cx);
            this.replace_and_mark_text_in_range(None, "e", None, window, cx);
            assert_eq!(this.preedit_of("t"), Some("e"), "it is being composed");
        });
        assert!(
            !may_close(window, &workbench),
            "it is committed and sent first"
        );
    }

    #[gpui::test]
    fn text_typed_on_a_machine_that_is_not_in_view_holds_the_quit_too(cx: &mut TestAppContext) {
        let workbench = typed_offline(cx);
        workbench.update(cx, |this, cx| {
            let other = this.machines.rows(None)[1].id.clone();
            crate::workbench::machines::switch(this, &other, cx);
            assert_ne!(*this.machines.in_view(), MachineId::local());
        });
        let window = testing::draw(cx, &workbench);
        ask(window, &workbench);
        assert_asking(window, &workbench);
    }

    #[gpui::test]
    fn closing_waits_for_an_uninstall_that_is_starting(cx: &mut TestAppContext) {
        let workbench = testing::window(cx, false);
        workbench.update(cx, |this, _| {
            crate::workbench::sheet_keys_tests::ask_to_uninstall(this);
        });
        let window = testing::draw(cx, &workbench);

        let start = |window: &mut VisualTestContext, refused: bool| {
            workbench.update(window, |this, cx| {
                let cmd = move |_, _| (!refused).then_some(()).ok_or(Refusal::OtherWindow(1));
                uninstall_ui::answer_with(this, false, cmd, cx);
            });
            assert!(!may_close(window, &workbench), "uninstall is working");
            window.update(|window, cx| {
                workbench.update(cx, |this, cx| request(this, window, cx));
            });
            assert!(workbench.read_with(window, |this, _| this.uninstall.working()));
            window.run_until_parked();
        };

        start(window, true);
        assert_eq!(rule(window, &workbench), Quit::Open);
        assert!(workbench.read_with(window, |this, _| {
            !this.uninstall.working()
                && this
                    .uninstall
                    .message()
                    .is_some_and(|(msg, problem)| problem && msg.ends_with('1'))
        }));

        start(window, false);
        assert!(may_close(window, &workbench));
    }
}
