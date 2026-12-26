//! What a terminal's output gets from the engine when the shell it had is gone and a new one takes
//! its place (ADR 0224): the end of the old program's modes, and a line of its own for the new shell.

use crate::{
    core::Core,
    errors::{self, Result},
    model::RunningPane,
    terminal_writes,
};
use soyeht_store::segments::SharedRecord;
use std::sync::Arc;

/// Written after the last output of a process that is gone. The old program had no chance to undo
/// what it asked for, and the new shell takes the terminal to be as new, its cursor at the start of
/// a line. In order: CAN ends a sequence that was cut short; the normal screen, by the form that
/// leaves its cursor where it is (`?1049l` would move it to a saved place when no full screen
/// program ran); the whole screen scrolls, with the cursor kept over the change; the keys, the
/// mouse, the focus reports, the paste, inserting, line feeds and inverted colours as in a new
/// terminal; wrapping and the cursor on; plain keypad, letters and colours. Then a line of its own,
/// and nothing left below it. Rows counted from the scroll region (`?6h`) stay so, since ending it
/// moves the cursor: with the whole screen as the region it changes nothing.
const AFTER_A_LOST_PROCESS: &[u8] = b"\x18\x1b[?47l\x1b7\x1b[r\x1b8\
    \x1b[?1l\x1b[?9l\x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1004l\x1b[?1005l\x1b[?1006l\x1b[?1015l\
    \x1b[?2004l\x1b[4l\x1b[20l\x1b[?5l\x1b[?7h\x1b[?25h\x1b>\x0f\x1b(B\x1b[0m\r\n\x1b[J";

/// Where the output of the process pane `id` lost ends once it has its ending: the position the new
/// process starts at. A process that wrote nothing left nothing to end.
pub(crate) fn end_of_lost_output(running: &RunningPane) -> u64 {
    let written = running.screen.next_offset();
    if written == running.stored.sequence_base {
        return written;
    }
    written + AFTER_A_LOST_PROCESS.len() as u64
}

/// Writes the ending up to `end`, which [`end_of_lost_output`] gave. It comes after the pane is saved
/// with its new start: a save that fails is made again at the next connection, and would write the
/// ending twice.
pub(crate) fn end_lost_output(core: &mut Core, id: &str, end: u64) -> Result<()> {
    let running = errors::invariant(
        core.panes.get_mut(id),
        "A pane without a screen lost its process",
    )?;
    let offset = running.screen.next_offset();
    if offset == end {
        return Ok(());
    }
    running.screen.append_deferred(SharedRecord::Data {
        offset,
        bytes: Arc::new(AFTER_A_LOST_PROCESS.to_vec()),
    })?;
    terminal_writes::owe(core, id);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        core::Registry,
        screen::Screen,
        supervisor_handle::Supervisor,
        test_panes::{Answering, core_with_workspace, insert_terminal_pane, pty_spawn},
        test_paths::Folder,
    };
    use soyeht_ptyd::wire::{Instance, Request, Response};

    /// What a new zsh writes first: its mark for a last line with no line feed, blanks to the edge,
    /// and the prompt over the mark.
    fn new_shell(cols: usize) -> Vec<u8> {
        let mut bytes = b"\x1b[7m%\x1b[27m".to_vec();
        bytes.extend(std::iter::repeat_n(b' ', cols - 1));
        bytes.extend_from_slice(b"\r \r\x1b[Juser % ");
        bytes
    }

    fn after(old: &[u8]) -> vt100::Parser {
        let mut parser = vt100::Parser::new(6, 20, 50);
        parser.process(old);
        parser.process(AFTER_A_LOST_PROCESS);
        parser.process(&new_shell(20));
        parser
    }

    fn rows(parser: &vt100::Parser) -> Vec<String> {
        let rows = parser.screen().rows(0, 20);
        rows.map(|row| row.trim_end().to_owned())
            .filter(|row| !row.is_empty())
            .collect()
    }

    #[test]
    fn a_new_shell_leaves_no_mark_on_the_old_prompt() {
        assert_eq!(rows(&after(b"one\r\nuser % ")), ["one", "user %", "user %"]);
    }

    #[test]
    fn a_full_screen_program_that_was_lost_leaves_the_screen_before_it() {
        let parser = after(
            b"one\r\nuser % vi\r\n\x1b[?1049h\x1b[?1h\x1b=\x1b[?1002h\x1b[?1006h\x1b[?2004h\
              \x1b[?25l\x1b[2;4r\x1b[31mtext\x1b[5;5H\x1b[3",
        );
        assert_eq!(rows(&parser), ["one", "user % vi", "user %"]);
        let screen = parser.screen();
        assert!(!screen.alternate_screen() && !screen.hide_cursor());
        assert!(!screen.application_cursor() && !screen.application_keypad());
        assert!(!screen.bracketed_paste());
        assert_eq!(screen.mouse_protocol_mode(), vt100::MouseProtocolMode::None);
        assert_eq!(screen.fgcolor(), vt100::Color::Default);
    }

    #[test]
    fn a_region_and_colours_on_the_normal_screen_end_and_the_text_stays() {
        let mut parser = after(b"one\r\ntwo\r\nthree\x1b[1;2r\x1b[3;6H\x1b[31m");
        assert_eq!(rows(&parser), ["one", "two", "three", "user %"]);
        assert_eq!(parser.screen().fgcolor(), vt100::Color::Default);
        parser.process(b"\r\n4\r\n5\r\n6");
        assert_eq!(rows(&parser), ["two", "three", "user %", "4", "5", "6"]);
    }

    /// The output of a pane that had written `old`, after a supervisor with `running` is found, and
    /// where the output of its process starts.
    fn output_after_a_reconnect(old: &[u8], running: Vec<Instance>) -> (Vec<u8>, u64) {
        let (mut core, directory) = core_with_workspace("workspace");
        let _folder = Folder::new(directory.clone());
        let pane = insert_terminal_pane(&mut core, &directory, "shell", false);
        let mut screen = Screen::open(&directory.join("recorded"), true).unwrap();
        if !old.is_empty() {
            screen.append_data_flushed(0, old.to_vec()).unwrap();
        }
        core.panes.get_mut(&pane).unwrap().screen = screen;
        let supervisor = Supervisor::new(Box::new(Answering(move |request| {
            Ok(match request {
                Request::PendingInputs => Response::InputReceipts(Vec::new()),
                Request::List => Response::Instances(running.clone()),
                Request::Spawn(spawn) => Response::Instance(Instance {
                    spawn,
                    ..shell("new")
                }),
                _ => Response::Ok,
            })
        })));
        let registry = Registry::read(&supervisor).unwrap();
        core.adopt_registry(supervisor, registry).unwrap();
        core.apply_background();
        // What the next engine reads.
        let screen = Screen::open(&directory.join("recorded"), true).unwrap();
        let end = screen.next_offset();
        let mut output = Vec::new();
        for record in screen.read(0, end, usize::MAX).unwrap() {
            if let soyeht_store::segments::Record::Data { bytes, .. } = record {
                output.extend_from_slice(&bytes);
            }
        }
        (output, core.panes[&pane].stored.sequence_base)
    }

    fn shell(instance_id: &str) -> Instance {
        Instance {
            instance_id: instance_id.into(),
            supervisor_id: "answering".into(),
            spawn: pty_spawn("shell-key"),
            pid: 7,
            closed: false,
            exit_code: None,
        }
    }

    #[test]
    fn a_shell_that_wrote_nothing_gets_no_ending() {
        let (mut core, directory) = core_with_workspace("workspace");
        let _folder = Folder::new(directory.clone());
        let pane = insert_terminal_pane(&mut core, &directory, "shell", false);
        let running = core.panes.get_mut(&pane).unwrap();
        running
            .screen
            .append_data_flushed(0, b"user % ".to_vec())
            .unwrap();
        let end = end_of_lost_output(running);
        running.stored.sequence_base = end;
        end_lost_output(&mut core, &pane, end).unwrap();
        // The new shell is lost before its first byte.
        assert_eq!(end_of_lost_output(&core.panes[&pane]), end);
        end_lost_output(&mut core, &pane, end).unwrap();
        assert_eq!(core.panes[&pane].screen.next_offset(), end);
    }

    #[test]
    fn only_a_shell_that_was_lost_gets_an_end_and_the_new_one_starts_behind_it() {
        let (output, start) = output_after_a_reconnect(b"user % ", Vec::new());
        assert_eq!(output, [b"user % ", AFTER_A_LOST_PROCESS].concat());
        assert_eq!(start, output.len() as u64);

        let still_there = output_after_a_reconnect(b"user % ", vec![shell("shell-instance")]);
        assert_eq!(still_there, (b"user % ".to_vec(), 0));
        assert_eq!(output_after_a_reconnect(b"", Vec::new()), (Vec::new(), 0));
    }
}
