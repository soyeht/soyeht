//! The pane keys: split, move the focus, open a pane and close one from the keyboard. The keys are
//! `x-clientPolicy.paneShortcuts`, Command and Shift on the Mac and Control and Shift elsewhere,
//! the scheme of the older Soyeht app (ADR 0183); `shortcuts` spells them.
//!
//! A terminal still gets every key it had: Control and Shift together with these keys are the
//! window's, like Copy and Paste. A document that is edited as text keeps the arrows, which move
//! its selection, as the Mac's editor does.

use super::Workbench;
use crate::shortcuts;
use gpui::{Context, Div, InteractiveElement, KeyBinding, Stateful, actions};
use soyeht_client::layout::focus::Direction;
use soyeht_protocol::{WorkspacePaneLayoutAxis as Axis, client_policy::PaneShortcut};

actions!(
    soyeht,
    [
        SplitRight,
        SplitDown,
        FocusLeft,
        FocusRight,
        FocusUp,
        FocusDown,
        FocusNext,
        FocusPrevious,
        OpenNewPane,
        ClosePane,
        ZoomPane,
        NextWorkspace,
        PreviousWorkspace
    ]
);

/// The key bindings of every pane action.
pub(crate) fn bindings() -> Vec<KeyBinding> {
    PaneShortcut::ALL
        .into_iter()
        .map(|shortcut| {
            let keys = shortcuts::pane_binding(shortcut);
            let context = Some("Workbench");
            match shortcut {
                PaneShortcut::SplitRight => KeyBinding::new(&keys, SplitRight, context),
                PaneShortcut::SplitDown => KeyBinding::new(&keys, SplitDown, context),
                PaneShortcut::FocusLeft => KeyBinding::new(&keys, FocusLeft, context),
                PaneShortcut::FocusRight => KeyBinding::new(&keys, FocusRight, context),
                PaneShortcut::FocusUp => KeyBinding::new(&keys, FocusUp, context),
                PaneShortcut::FocusDown => KeyBinding::new(&keys, FocusDown, context),
                PaneShortcut::NextPane => KeyBinding::new(&keys, FocusNext, context),
                PaneShortcut::PreviousPane => KeyBinding::new(&keys, FocusPrevious, context),
                PaneShortcut::NewPane => KeyBinding::new(&keys, OpenNewPane, context),
                PaneShortcut::ClosePane => KeyBinding::new(&keys, ClosePane, context),
                PaneShortcut::ZoomPane => KeyBinding::new(&keys, ZoomPane, context),
                PaneShortcut::NextWorkspace => KeyBinding::new(&keys, NextWorkspace, context),
                PaneShortcut::PreviousWorkspace => {
                    KeyBinding::new(&keys, PreviousWorkspace, context)
                }
            }
        })
        .collect()
}

/// What a key asks for: the arrows and the steps move the focus, which a text claims.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Move {
    Toward(Direction),
    By(isize),
}

/// Whether a key that moves the focus belongs to the text under the cursor instead: a composer
/// that holds text keeps the arrows, which select it. `composer_is_empty` is `None` when the
/// focused pane has no composer.
pub(super) fn keeps_arrows_for_text(step: Move, composer_is_empty: Option<bool>) -> bool {
    matches!(step, Move::Toward(_)) && composer_is_empty == Some(false)
}

/// Gives the window's root the handler of every pane action while the keys mean something (the
/// agents' place with nothing over it), and of `OpenNewPane` wherever the "+" button acts. With no
/// handler an action is unavailable, so the Pane menu shows its items disabled and the key reaches
/// the text or the terminal under it.
pub(crate) fn handlers(
    element: Stateful<Div>,
    enabled: bool,
    new_pane: bool,
    switch_workspace: bool,
    cx: &mut Context<Workbench>,
) -> Stateful<Div> {
    let element = if new_pane {
        element.on_action(cx.listener(|this, _: &OpenNewPane, _, cx| this.open_new_pane_menu(cx)))
    } else {
        element
    };
    let element = if switch_workspace {
        element
            .on_action(cx.listener(|this, _: &NextWorkspace, w, cx| this.step_workspace(1, w, cx)))
            .on_action(
                cx.listener(|this, _: &PreviousWorkspace, w, cx| this.step_workspace(-1, w, cx)),
            )
    } else {
        element
    };
    if !enabled {
        return element;
    }
    element
        .on_action(
            cx.listener(|this, _: &SplitRight, _, cx| this.split_focused(Axis::Horizontal, cx)),
        )
        .on_action(cx.listener(|this, _: &SplitDown, _, cx| this.split_focused(Axis::Vertical, cx)))
        .on_action(cx.listener(|this, _: &FocusLeft, w, cx| {
            this.move_focus(Move::Toward(Direction::Left), w, cx)
        }))
        .on_action(cx.listener(|this, _: &FocusRight, w, cx| {
            this.move_focus(Move::Toward(Direction::Right), w, cx)
        }))
        .on_action(cx.listener(|this, _: &FocusUp, w, cx| {
            this.move_focus(Move::Toward(Direction::Up), w, cx)
        }))
        .on_action(cx.listener(|this, _: &FocusDown, w, cx| {
            this.move_focus(Move::Toward(Direction::Down), w, cx)
        }))
        .on_action(cx.listener(|this, _: &FocusNext, w, cx| this.move_focus(Move::By(1), w, cx)))
        .on_action(
            cx.listener(|this, _: &FocusPrevious, w, cx| this.move_focus(Move::By(-1), w, cx)),
        )
        .on_action(cx.listener(|this, _: &ClosePane, _, cx| this.close_focused(cx)))
        .on_action(cx.listener(|this, _: &ZoomPane, _, cx| this.zoom_focused(cx)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Keystroke, Modifiers};

    /// The keystroke GPUI delivers for a pane key on every system (`gpui_linux`'s `platform.rs`,
    /// `gpui_windows`' `keyboard.rs`, `gpui_macos`' `events.rs`): a symbol arrives as the character
    /// Shift makes of it with Shift dropped, a letter and an arrow keep their Shift.
    fn delivered(shortcut: PaneShortcut, on_mac: bool) -> Keystroke {
        let typed = shortcut.typed();
        let symbol = typed.chars().count() == 1 && typed != shortcut.key();
        Keystroke {
            modifiers: Modifiers {
                control: !on_mac,
                platform: on_mac,
                shift: !symbol,
                ..Modifiers::default()
            },
            key: if symbol { typed } else { shortcut.key() }.to_owned(),
            key_char: None,
        }
    }

    #[test]
    fn every_pane_key_is_one_binding_that_the_keystroke_the_system_delivers_matches() {
        assert_eq!(bindings().len(), PaneShortcut::ALL.len());
        for on_mac in [true, false] {
            for shortcut in PaneShortcut::ALL {
                let binding = shortcuts::pane_binding_on(shortcut, on_mac);
                let key_binding = KeyBinding::new(&binding, SplitRight, None);
                assert_eq!(
                    key_binding.match_keystrokes(&[delivered(shortcut, on_mac)]),
                    Some(false),
                    "{shortcut:?} on_mac={on_mac}: {binding}"
                );
                for other in PaneShortcut::ALL.iter().filter(|other| **other != shortcut) {
                    assert_eq!(
                        key_binding.match_keystrokes(&[delivered(*other, on_mac)]),
                        None,
                        "{binding} must not match {other:?}"
                    );
                }
                let pressed = Keystroke::parse(&binding).unwrap();
                assert_eq!(pressed.modifiers.platform, on_mac, "{binding}");
                assert_eq!(pressed.modifiers.control, !on_mac, "{binding}");
                assert!(!pressed.modifiers.alt, "{binding}");
            }
        }
    }

    #[test]
    fn the_symbol_keys_are_bound_as_gpui_delivers_them_on_every_system() {
        for (on_mac, window_key) in [(true, "cmd"), (false, "ctrl")] {
            let bound: Vec<String> = PaneShortcut::ALL
                .iter()
                .map(|shortcut| shortcuts::pane_binding_on(*shortcut, on_mac))
                .collect();
            for symbol in ["|", "_", "}", "{"] {
                let binding = format!("{window_key}-{symbol}");
                assert!(bound.contains(&binding), "{binding}");
            }
            for letter in ["w", "n", "left", "pagedown", "pageup"] {
                let binding = format!("{window_key}-shift-{letter}");
                assert!(bound.contains(&binding), "{binding}");
            }
        }
    }

    #[test]
    fn a_pane_key_never_takes_a_key_a_terminal_program_gets_or_another_key_of_the_window() {
        let own: Vec<String> = PaneShortcut::ALL.map(shortcuts::pane_binding).to_vec();
        let mut distinct = own.clone();
        distinct.sort();
        distinct.dedup();
        assert_eq!(distinct.len(), own.len());
        let others = [
            shortcuts::QUIT,
            shortcuts::OPEN_FOLDER,
            shortcuts::NEW_TERMINAL,
            shortcuts::PASTE,
            shortcuts::COPY,
            shortcuts::PROJECT_PANEL,
            shortcuts::CREATE_TASK,
            shortcuts::CREATE_AND_DISPATCH_TASK,
        ];
        for other in others {
            assert!(!own.contains(&other.binding()), "{}", other.binding());
        }
    }

    #[test]
    fn a_terminal_still_gets_the_control_shift_and_alt_keys_it_has_always_had() {
        let taken: Vec<Keystroke> = PaneShortcut::ALL
            .iter()
            .map(|shortcut| Keystroke::parse(&shortcuts::pane_binding(*shortcut)).unwrap())
            .collect();
        let held = |modifiers: &str| format!("{modifiers}-");
        // Ctrl+Shift+minus is Ctrl+_ (readline's undo) and Ctrl+Shift with an arrow is a
        // terminal program's own on Linux and Windows: the documented price of the scheme.
        for keys in [
            "b", "d", "w", "n", "left", "right", "up", "down", "[", "]", "\\", "-", "pagedown",
            "pageup",
        ] {
            for modifiers in ["ctrl", "alt", "shift", "ctrl-alt", "alt-shift"] {
                let pressed = Keystroke::parse(&format!("{}{keys}", held(modifiers))).unwrap();
                let key = pressed.unparse();
                assert!(
                    !taken.iter().any(|binding| binding.unparse() == key),
                    "{key} belongs to the terminal"
                );
            }
        }
        // The one chord a pane key takes on Linux and Windows is Control, with Shift unless the
        // symbol is already the shifted one.
        if !shortcuts::ON_MAC {
            assert!(
                taken
                    .iter()
                    .all(|binding| binding.modifiers.control && !binding.modifiers.alt)
            );
        }
    }

    #[test]
    fn the_arrows_stay_with_a_composer_that_holds_text() {
        let toward = Move::Toward(Direction::Left);
        assert!(keeps_arrows_for_text(toward, Some(false)));
        assert!(
            !keeps_arrows_for_text(toward, Some(true)),
            "an empty composer"
        );
        assert!(!keeps_arrows_for_text(toward, None), "no composer");
        assert!(
            !keeps_arrows_for_text(Move::By(1), Some(false)),
            "the steps are not text keys"
        );
    }

    #[test]
    fn the_labels_name_the_keys_of_the_bindings() {
        let on_mac = [
            (PaneShortcut::SplitRight, "\u{21e7}\u{2318}|"),
            (PaneShortcut::SplitDown, "\u{21e7}\u{2318}-"),
            (PaneShortcut::FocusLeft, "\u{21e7}\u{2318}\u{2190}"),
            (PaneShortcut::ClosePane, "\u{21e7}\u{2318}W"),
            (PaneShortcut::NextWorkspace, "\u{21e7}\u{2318}\u{21df}"),
            (PaneShortcut::PreviousWorkspace, "\u{21e7}\u{2318}\u{21de}"),
        ];
        let elsewhere = [
            (PaneShortcut::SplitRight, "Ctrl+Shift+|"),
            (PaneShortcut::SplitDown, "Ctrl+Shift+-"),
            (PaneShortcut::FocusLeft, "Ctrl+Shift+Left"),
            (PaneShortcut::ClosePane, "Ctrl+Shift+W"),
            (PaneShortcut::NextWorkspace, "Ctrl+Shift+Page Down"),
            (PaneShortcut::PreviousWorkspace, "Ctrl+Shift+Page Up"),
        ];
        for (shortcut, label) in if shortcuts::ON_MAC { on_mac } else { elsewhere } {
            assert_eq!(shortcuts::pane_label(shortcut), label);
        }
    }

    #[gpui::test]
    fn workspace_keys_cycle_tabs_and_wait_while_a_question_holds_the_keys(
        cx: &mut gpui::TestAppContext,
    ) {
        use super::super::{
            keyboard_tests::Person, machines::testing, sheet_keys_tests::ask_to_uninstall,
        };
        use crate::destination::Destination;

        cx.update(|cx| cx.bind_keys(bindings()));
        let mut person = Person::at(testing::agent_window(cx), cx);
        let mut two = testing::snapshot("agent");
        let mut second = two.workspaces[0].clone();
        second.workspace_id = "w2".into();
        two.workspaces.push(second);
        let mut its_pane = two.panes[0].clone();
        its_pane.pane_id = "t2".into();
        its_pane.workspace_id = "w2".into();
        two.panes.push(its_pane);
        person.is_told(soyeht_client::Event::Connected(two));
        person.does(|this, window, cx| this.choose_workspace("w", window, cx));

        let press = |person: &mut Person, shortcut, workspace: &str| {
            person.keys(&shortcuts::pane_binding(shortcut));
            person.sees(|this| this.state.selected_workspace_id().as_deref() == Some(workspace));
        };
        for (shortcut, workspace, pane) in [
            (PaneShortcut::NextWorkspace, "w2", "t2"),
            (PaneShortcut::NextWorkspace, "w", "t"),
            (PaneShortcut::PreviousWorkspace, "w2", "t2"),
        ] {
            press(&mut person, shortcut, workspace);
            person.types_in(|this, cx| this.input_focus(pane, cx));
        }

        // A question over the window, then the new-task form: the keys are theirs.
        person.does(|this, _, _| ask_to_uninstall(this));
        press(&mut person, PaneShortcut::NextWorkspace, "w2");
        person.does(|this, _, cx| {
            this.uninstall.cancel();
            this.select_destination(Destination::Tasks, cx);
            this.open_new_task(cx);
        });
        press(&mut person, PaneShortcut::PreviousWorkspace, "w2");
    }

    /// The arrows stay in a field of `pane` that has the keys and is not empty, and leave the
    /// pane otherwise. `pane` is the first of two, and `put` gives it the field.
    fn arrows_follow_the_field(
        cx: &mut gpui::TestAppContext,
        pane: soyeht_protocol::Pane,
        beside: soyeht_protocol::Pane,
        put: fn(&mut Workbench, gpui::Entity<crate::composer_field::ComposerField>),
    ) {
        use super::super::machines::testing;
        use gpui::Focusable;

        let mut shot = testing::snapshot("agent");
        shot.panes = vec![pane, beside];
        let wb = testing::window(cx, false);
        let field = wb.update(cx, |this, cx| {
            testing::tell(this, vec![soyeht_client::Event::Connected(shot)], cx);
            let field = crate::composer_field::new_field(this.theme.palette(), cx);
            put(this, field.clone());
            field
        });
        let window = testing::draw(cx, &wb);
        wb.update_in(window, |this, window, cx| {
            let handle = field.focus_handle(cx);
            let elsewhere = this.focus.clone();
            for (draft, keys, reached) in [
                ("hello world", &handle, "t"),
                ("hello world", &elsewhere, "t2"),
                ("", &handle, "t2"),
            ] {
                this.state.focus_pane("t");
                field.update(cx, |field, cx| field.replace(draft, cx));
                window.focus(keys, cx);
                this.move_focus(Move::Toward(Direction::Right), window, cx);
                assert_eq!(this.state.focused_pane().unwrap().pane_id, reached);
            }
            // Stepping by index always switches panes.
            this.state.focus_pane("t");
            field.update(cx, |field, cx| field.replace("hello", cx));
            this.move_focus(Move::By(1), window, cx);
            assert_eq!(this.state.focused_pane().unwrap().pane_id, "t2");
        });
    }

    fn pane_of(mode: &str, id: &str) -> soyeht_protocol::Pane {
        let mut pane = super::super::machines::testing::snapshot(mode)
            .panes
            .remove(0);
        pane.pane_id = id.into();
        pane
    }

    #[gpui::test]
    fn arrows_stay_in_a_focused_non_empty_web_address_bar(cx: &mut gpui::TestAppContext) {
        arrows_follow_the_field(
            cx,
            pane_of("web", "t"),
            pane_of("web", "t2"),
            |this, field| {
                this.panes.of("t").web.address = Some(field);
            },
        );
    }

    #[gpui::test]
    fn arrows_leave_a_writing_pane_unless_its_text_has_the_keys(cx: &mut gpui::TestAppContext) {
        let mut text = pane_of("writing", "t");
        text.writing_kind = Some(soyeht_protocol::WritingKind::Text);
        arrows_follow_the_field(cx, text, pane_of("agent", "t2"), |this, field| {
            this.panes.of("t").writing.field = Some(field);
        });
    }
}
