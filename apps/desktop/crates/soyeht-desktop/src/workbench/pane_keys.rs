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
        ClosePane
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

/// Gives the window's root the handler of every pane action.
pub(crate) fn handlers(element: Stateful<Div>, cx: &mut Context<Workbench>) -> Stateful<Div> {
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
        .on_action(cx.listener(|this, _: &OpenNewPane, _, cx| this.open_new_pane_menu(cx)))
        .on_action(cx.listener(|this, _: &ClosePane, _, cx| this.close_focused(cx)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::Keystroke;

    #[test]
    fn every_pane_key_is_one_binding_gpui_reads_with_the_scheme_modifiers() {
        let bindings = bindings();
        assert_eq!(bindings.len(), PaneShortcut::ALL.len());
        for shortcut in PaneShortcut::ALL {
            let pressed = Keystroke::parse(&shortcuts::pane_binding(shortcut)).unwrap();
            assert_eq!(pressed.key, shortcut.key(), "{shortcut:?}");
            assert!(pressed.modifiers.shift, "{shortcut:?}");
            assert_eq!(pressed.modifiers.platform, shortcuts::ON_MAC);
            assert_eq!(pressed.modifiers.control, !shortcuts::ON_MAC);
            assert!(!pressed.modifiers.alt);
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
        // A terminal gets Control alone (Ctrl+B, Ctrl+W, Ctrl+[ ...) and the arrows with Control
        // alone or with Shift alone: every pane key holds the window key and Shift together.
        for binding in own {
            assert!(binding.contains("-shift-"), "{binding}");
        }
    }

    #[test]
    fn a_terminal_still_gets_the_control_shift_and_alt_keys_it_has_always_had() {
        let taken: Vec<Keystroke> = PaneShortcut::ALL
            .iter()
            .map(|shortcut| Keystroke::parse(&shortcuts::pane_binding(*shortcut)).unwrap())
            .collect();
        let held = |modifiers: &str| format!("{modifiers}-");
        for keys in [
            "b", "d", "w", "n", "left", "right", "up", "down", "[", "]", "\\", "-",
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
        // The one chord a pane key takes on Linux and Windows is Control with Shift.
        if !shortcuts::ON_MAC {
            assert!(taken.iter().all(|binding| {
                binding.modifiers.control && binding.modifiers.shift && !binding.modifiers.alt
            }));
        }
    }

    #[test]
    fn the_labels_name_the_keys_of_the_bindings() {
        let on_mac = [
            (PaneShortcut::SplitRight, "\u{21e7}\u{2318}|"),
            (PaneShortcut::SplitDown, "\u{21e7}\u{2318}-"),
            (PaneShortcut::FocusLeft, "\u{21e7}\u{2318}\u{2190}"),
            (PaneShortcut::ClosePane, "\u{21e7}\u{2318}W"),
        ];
        let elsewhere = [
            (PaneShortcut::SplitRight, "Ctrl+Shift+|"),
            (PaneShortcut::SplitDown, "Ctrl+Shift+-"),
            (PaneShortcut::FocusLeft, "Ctrl+Shift+Left"),
            (PaneShortcut::ClosePane, "Ctrl+Shift+W"),
        ];
        for (shortcut, label) in if shortcuts::ON_MAC { on_mac } else { elsewhere } {
            assert_eq!(shortcuts::pane_label(shortcut), label);
        }
    }
}
