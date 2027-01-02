//! The audit itself: every view at every size, free of collisions.

use super::{
    capture::Frame,
    rules::{self, Rect, Rules},
    scenes::{self, SIZES},
};
use crate::{
    move_ui,
    open_menu::Menu,
    workbench::{
        Workbench,
        machines::{self, testing},
    },
};
use gpui::Context;
use serde_json::{Value, json};
use soyeht_client::{Event, keep_awake::text, machines::MachineId};
use soyeht_protocol::client_policy::{MACHINE_REMOVE_MOVE_AWAY, MACHINE_REMOVE_MOVE_OPEN};

mod alone;
mod paused;

const VECTORS: &str = include_str!("../../../../../../contracts/vectors/layout-overlap.json");

/// What the frame reads: for each glyph in sight, the glyphs that are level with it inside the
/// same clip, left to right. A space paints nothing, so there is none. The marks of a frame are
/// not in reading order (the renderer draws the glyphs of one kind together), and the text of a
/// menu shares its heights with what is beside it, which the clip keeps apart.
fn lines_read(frame: &Frame) -> Vec<String> {
    let in_sight = |index: &usize| {
        let mark = &frame.marks[*index];
        mark.rect.intersect(&mark.mask).is_some_and(|seen| {
            !frame
                .covers
                .iter()
                .any(|cover| cover.order > mark.order && cover.rect.contains(&seen))
        })
    };
    let seen: Vec<usize> = (0..frame.marks.len())
        .filter(|index| frame.glyphs[*index].is_some())
        .filter(in_sight)
        .collect();
    seen.iter()
        .map(|anchor| {
            let at = &frame.marks[*anchor];
            let mut line: Vec<&usize> = seen
                .iter()
                .filter(|other| {
                    let mark = &frame.marks[**other];
                    let shared =
                        at.rect.bottom().min(mark.rect.bottom()) - at.rect.y.max(mark.rect.y);
                    mark.mask == at.mask && shared >= 0.5 * at.rect.h.min(mark.rect.h)
                })
                .collect();
            line.sort_by(|a, b| frame.marks[**a].rect.x.total_cmp(&frame.marks[**b].rect.x));
            line.iter()
                .filter_map(|index| frame.glyphs[**index])
                .collect()
        })
        .collect()
}

/// The texts that were cut down to their ellipsis, each told by what is level with it: a cut text
/// has a clip of its own.
fn only_dots(frame: &Frame) -> Vec<String> {
    let alone = |mask| (frame.marks.iter().filter(|other| other.mask == mask)).count() == 1;
    (0..frame.marks.len())
        .filter(|index| frame.glyphs[*index] == Some('\u{2026}'))
        .filter(|index| alone(frame.marks[*index].mask))
        .map(|index| {
            let at = frame.marks[index].rect;
            let mut level: Vec<(f32, char)> = (frame.marks.iter().zip(&frame.glyphs))
                .filter(|(mark, _)| mark.rect.y < at.bottom() && at.y < mark.rect.bottom())
                .filter_map(|(mark, glyph)| Some((mark.rect.x, (*glyph)?)))
                .collect();
            level.sort_by(|a, b| a.0.total_cmp(&b.0));
            level.into_iter().map(|(_, glyph)| glyph).collect()
        })
        .collect()
}

/// The text a mark belongs to, for a finding to say where it is: the marks on its line that run
/// into it, left to right.
fn line_of(frame: &Frame, index: usize) -> String {
    let at = &frame.marks[index].rect;
    let centre = at.y + at.h / 2.0;
    let mut line: Vec<usize> = (0..frame.marks.len())
        .filter(|other| {
            let rect = &frame.marks[*other].rect;
            (rect.y + rect.h / 2.0 - centre).abs() < at.h * 0.4
        })
        .collect();
    line.sort_by(|a, b| frame.marks[*a].rect.x.total_cmp(&frame.marks[*b].rect.x));
    let Some(position) = line.iter().position(|other| *other == index) else {
        return String::new();
    };
    let near = |from: usize, to: usize| {
        let (first, second) = (&frame.marks[line[from]].rect, &frame.marks[line[to]].rect);
        second.x - first.right() < at.h
    };
    let (mut start, mut end) = (position, position);
    while start > 0 && near(start - 1, start) {
        start -= 1;
    }
    while end + 1 < line.len() && near(end, end + 1) {
        end += 1;
    }
    line[start..=end]
        .iter()
        .map(|mark| frame.glyphs[*mark].unwrap_or('\u{25a1}'))
        .collect()
}

fn place(frame: &Frame, index: usize) -> String {
    let rect = &frame.marks[index].rect;
    format!(
        "\"{}\" at {:.0},{:.0} ({:.0}x{:.0})",
        line_of(frame, index),
        rect.x,
        rect.y,
        rect.w,
        rect.h
    )
}

/// Every collision in a frame, one line each.
fn collisions(frame: &Frame, window: &Rect, rules: &Rules) -> Vec<String> {
    let mut found: Vec<String> = rules::overlaps(&frame.marks, &frame.covers, &frame.fades, rules)
        .into_iter()
        .map(|(a, b)| format!("overlap {} / {}", place(frame, a), place(frame, b)))
        .collect();
    found.extend(
        rules::clipped(&frame.marks, &frame.fades, window, rules)
            .into_iter()
            // The ellipsis of a line with no room for it is the end of that line: nothing is lost.
            .filter(|(index, _)| frame.glyphs[*index] != Some('\u{2026}'))
            .map(|(index, side)| format!("cut off at the {side:?}: {}", place(frame, index))),
    );
    found.extend(
        rules::spilled(&frame.marks, &frame.panes, rules)
            .into_iter()
            .map(|(index, _)| format!("outside its pane: {}", place(frame, index))),
    );
    found.extend(
        rules::displaced(&frame.panes, rules)
            .into_iter()
            .map(|pane| {
                let body = &frame.panes[pane].body;
                format!(
                    "the body of a pane lies outside its slot: {:.0},{:.0} ({:.0}x{:.0})",
                    body.x, body.y, body.w, body.h
                )
            }),
    );
    found.sort();
    found.dedup();
    found
}

/// Every view at `size`: the findings, one line each.
fn audit(size: (f32, f32)) -> Vec<String> {
    let vectors: Value = serde_json::from_str(VECTORS).unwrap();
    let rules = Rules::from_vector(&vectors["rules"]);
    let window = Rect {
        x: 0.0,
        y: 0.0,
        w: size.0,
        h: size.1,
    };
    let mut report = Vec::new();
    for scene in scenes::all() {
        match scenes::render(&scene, size) {
            Ok(frame) => {
                // The smallest window scrolls its panes out of sight, so only the others must show
                // them all.
                if scene.bodies > 0 && size.0 >= 1000.0 && frame.panes.len() != scene.bodies {
                    report.push(format!(
                        "{}: the check of the panes' bodies saw {} panes, not {}",
                        scene.name,
                        frame.panes.len(),
                        scene.bodies
                    ));
                }
                // With this much room a name is cut at its end at most, never down to its dots.
                if size.0 >= 1000.0 {
                    report.extend(only_dots(&frame).iter().map(|line| {
                        format!("{}: {line:?} has a text with only its ellipsis", scene.name)
                    }));
                }
                // The smallest window scrolls a long menu, as it does its panes.
                if size.0 >= 1000.0 && !scene.shows.is_empty() {
                    let lines = lines_read(&frame);
                    report.extend(
                        scene
                            .shows
                            .iter()
                            .filter(|text| {
                                let inked: String = text.split_whitespace().collect();
                                !lines.iter().any(|line| line.contains(&inked))
                            })
                            .map(|text| format!("{}: {text:?} is not painted", scene.name)),
                    );
                }
                report.extend(
                    collisions(&frame, &window, &rules)
                        .into_iter()
                        .map(|line| format!("{}: {line}", scene.name)),
                );
            }
            Err(error) => report.push(format!("{}: {error}", scene.name)),
        }
    }
    report
}

/// What the window does with the sheet of "Move to...": the pane's menu opens it over the
/// computers the window reaches, none of which answers here, and closing it before "Move" ends it.
fn the_move_sheet_opens_asks_and_closes() -> Result<(), String> {
    let mut window = scenes::moves_window((1280.0, 800.0))?;
    let mut opened = false;
    window.settled()?;
    window.update(|wb, _, cx| crate::move_ui::open(wb, "aria", cx))?;
    window.update(|wb, _, _| opened = wb.moving.is_some())?;
    if !opened {
        return Err("the pane's menu did not open the sheet".into());
    }
    let mut failed = false;
    for _ in 0..100 {
        window.settled()?;
        window.update(|wb, _, _| {
            failed = wb.moving.as_ref().is_some_and(|ui| {
                ui.sheet.candidates.len() == 1
                    && ui.sheet.candidates[0].readiness == soyeht_client::r#move::Readiness::Failed
            })
        })?;
        if failed {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    if !failed {
        return Err("the computer that does not answer was never marked as such".into());
    }
    window.update(|wb, _, cx| crate::move_ui::act(wb, crate::move_ui::Act::Close, cx))?;
    let mut closed = false;
    window.update(|wb, _, _| closed = wb.moving.is_none())?;
    if closed {
        Ok(())
    } else {
        Err("closing the sheet before Move left the move open".into())
    }
}

/// What the window does with "Bring it back" on the record of a pane: the sheet opens over the
/// computer the session went to and cancels the move, and a pause over it closes, because the
/// record is where the person finds the move again.
fn bring_it_back_opens_on_the_record_and_closes_where_the_record_finds_it() -> Result<(), String> {
    let mut window = settled_moves_window()?;
    let mut opened = None;
    window.update(|wb, _, cx| {
        crate::move_ui::bring_back(wb, "codex", cx);
        opened = wb.moving.as_ref().map(|ui| {
            (
                ui.sheet.move_id.clone(),
                matches!(ui.sheet.stage, soyeht_client::r#move::Stage::Moving { .. }),
            )
        });
    })?;
    if opened != Some((Some("mv-record".to_owned()), true)) {
        return Err(format!(
            "Bring it back did not open on the record: {opened:?}"
        ));
    }
    let mut stayed = false;
    window.update(|wb, _, cx| {
        pause(wb);
        crate::move_ui::act(wb, crate::move_ui::Act::Close, cx);
        stayed = wb.moving.is_some();
    })?;
    if stayed {
        Err("a pause over the record could not be closed".into())
    } else {
        Ok(())
    }
}

/// The window on the recorded state with moves, once it has drawn.
fn settled_moves_window() -> Result<super::Render, String> {
    let mut window = scenes::moves_window((1280.0, 800.0))?;
    window.settled()?;
    Ok(window)
}

/// What `act` found in a window on the recorded state with moves, which draws again after it.
fn found_in_a_window<T>(
    act: impl FnOnce(&mut Workbench, &mut Vec<T>, &mut Context<Workbench>),
) -> Result<Vec<T>, String> {
    let (mut window, mut found) = (settled_moves_window()?, Vec::new());
    window.update(|wb, _, cx| act(wb, &mut found, cx))?;
    window.settled()?;
    Ok(found)
}

/// The carrier of the move in view says that the session runs nowhere and the person decides.
fn pause(wb: &mut Workbench) {
    use soyeht_client::r#move::{Outcome, Pause, Update};
    if let Some(held) = wb.moving.as_mut() {
        held.told(Update::Ended {
            index: 0,
            outcome: Outcome::Paused(Pause::Nowhere),
        });
    }
}

/// Puts the other machine of the window in view.
fn to_the_other(wb: &mut Workbench, cx: &mut Context<Workbench>) {
    let other = the_other(wb);
    machines::switch(wb, &other, cx);
}

/// The machine of the window that is not in view.
fn the_other(wb: &Workbench) -> MachineId {
    let rows = wb.machines.rows(None).into_iter();
    let mut others = rows.filter(|row| !row.in_view).map(|row| row.id);
    others.next().unwrap_or_else(MachineId::local)
}

/// Presses "Remove this machine" and answers its question.
fn remove(wb: &mut Workbench, id: &MachineId, cx: &mut Context<Workbench>) {
    for _ in 0..2 {
        machines::form::remove(wb, id, 1, cx);
    }
}

/// The letters the window shows once it has drawn.
fn shown(window: &mut super::Render) -> Result<Vec<String>, String> {
    Ok(painted(&seen(window.settled()?)))
}

/// The sheet stays with the machine it was opened on: another machine in view has none, what the
/// carrier says meanwhile reaches the sheet, and it is there when the machine is back.
fn an_open_move_waits_for_its_machine_to_be_back_in_view() -> Result<(), String> {
    let mut window = settled_moves_window()?;
    window.update(|wb, _, cx| {
        move_ui::open(wb, "aria", cx);
        // Before the answer of the computer it asks can be heard.
        to_the_other(wb, cx);
    })?;
    let mut carried_over = true;
    for _ in 0..25 {
        window.settled()?;
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    window.update(|wb, _, _| carried_over = wb.moving.is_some())?;
    window.update(|wb, _, cx| to_the_other(wb, cx))?;
    window.settled()?;
    let mut answer = None;
    window.update(|wb, _, _| {
        let held = wb.moving.as_ref().filter(|held| held.shown);
        answer = held.map(|held| held.sheet.candidates[0].readiness.clone());
    })?;
    match (carried_over, answer) {
        (false, Some(soyeht_client::r#move::Readiness::Failed)) => Ok(()),
        found => Err(format!("the sheet did not wait for its machine: {found:?}")),
    }
}

/// With another machine in view its panes are what moves: the row works, the sheet offers this
/// computer, and "Bring it back" asks the computer the record names.
fn a_move_starts_from_the_machine_in_view() -> Result<(), String> {
    let found = found_in_a_window(|wb, found, cx| {
        to_the_other(wb, cx);
        let mut snapshot = testing::snapshot("agent");
        testing::tell(wb, vec![Event::Connected(snapshot.clone())], cx);
        found.push(format!("{:?}", move_ui::entry(wb, &snapshot.panes[0])));
        move_ui::open(wb, "t", cx);
        let names = wb.moving.take().map(|held| held.sheet.candidates);
        found.extend(names.into_iter().flatten().map(|computer| computer.name));
        snapshot.panes[0].r#move =
            serde_json::from_value(json!({"moveId": "m", "state": "committed",
            "peer": {"engineId": "e-this", "name": "This computer"}}))
            .ok();
        testing::tell(wb, vec![Event::Connected(snapshot)], cx);
        move_ui::bring_back(wb, "t", cx);
        // The banner of the other end does not call it unfinished either.
        to_the_other(wb, cx);
        found.extend(move_ui::driven(wb).into_iter().map(str::to_owned));
        // Its carrier asks two computers that never answer: it is not left asking.
        to_the_other(wb, cx);
        move_ui::act(wb, move_ui::Act::Cancel, cx);
    })?;
    if found == ["Enabled", "This computer", "m"] {
        Ok(())
    } else {
        Err(format!("the machine in view is not the source: {found:?}"))
    }
}

/// A move that waits for the person while its machine is not in view shows them no sheet: the
/// banner of the machine that is in view says that it did not finish. One that runs waits for
/// nobody, and is not called unfinished.
fn a_move_paused_out_of_view_is_told_by_the_banner_of_the_other_computer() -> Result<(), String> {
    let found = found_in_a_window(|wb, found, cx| {
        for paused in [false, true] {
            move_ui::bring_back(wb, "codex", cx);
            if paused {
                pause(wb);
            }
            to_the_other(wb, cx);
            let mut snapshot = testing::snapshot("agent");
            snapshot.moves = serde_json::from_value(json!([{"moveId": "mv-record",
                "side": "target", "state": "arrived", "paneId": "t",
                "peer": {"engineId": "e-this", "name": "This computer"}}]))
            .unwrap_or_default();
            testing::tell(wb, vec![Event::Connected(snapshot)], cx);
            let open = wb
                .state
                .unfinished_moves(&move_ui::driven(wb), &wb.machines.in_view_name());
            found.push(open.into_iter().map(|open| open.text).collect::<Vec<_>>());
            to_the_other(wb, cx);
            move_ui::act(wb, move_ui::Act::Cancel, cx);
        }
    })?;
    match &found[..] {
        [running, paused] if running.is_empty() && paused.concat().contains("Studio") => Ok(()),
        _ => Err(format!(
            "the banner is not of the paused move alone: {found:?}"
        )),
    }
}

/// "Move to..." over `pane`, whose move has begun when `begun`.
fn open_over(wb: &mut Workbench, pane: &str, begun: bool, cx: &mut Context<Workbench>) {
    move_ui::open(wb, pane, cx);
    if let Some(held) = wb.moving.as_mut().filter(|_| begun) {
        held.sheet.begin();
    }
}

/// The move in view stops, and the person presses "Try again".
fn stops_and_is_tried_again(wb: &mut Workbench, cx: &mut Context<Workbench>) {
    use soyeht_client::r#move::{Cause, Outcome, Update};
    let (cause, try_again) = (Cause::ChangedSinceCapture, true);
    let outcome = Outcome::Stopped { cause, try_again };
    if let Some(held) = wb.moving.as_mut() {
        held.told(Update::Ended { index: 0, outcome });
    }
    move_ui::act(wb, move_ui::Act::Back, cx);
}

/// The person accepts another engine on a machine: a sheet that lists the one it had is closed,
/// in view or not, so that "Move" cannot name an engine that is gone. A sheet opened then lists
/// the engine that answers, and so does the one "Try again" opens over a move that had begun.
fn a_computer_that_changed_its_engine_ends_the_sheets_that_list_it() -> Result<(), String> {
    let mut found = Vec::new();
    for (sheet_in_view, begun) in [(true, false), (false, false), (true, true)] {
        found.extend(found_in_a_window(|wb, found, cx| {
            open_over(wb, "aria", begun, cx);
            to_the_other(wb, cx);
            let studio = wb.machines.in_view().clone();
            testing::tell(wb, answers_with_another("e-studio"), cx);
            if sheet_in_view {
                to_the_other(wb, cx);
            }
            machines::confirm(wb, &studio, cx);
            if !sheet_in_view {
                to_the_other(wb, cx);
            }
            found.push(wb.moving.is_none().to_string());
            if wb.moving.is_some() {
                stops_and_is_tried_again(wb, cx);
            } else {
                move_ui::open(wb, "aria", cx);
            }
            let listed = wb.moving.take().map(|held| held.sheet.candidates);
            found.extend(listed.into_iter().flatten().map(|it| it.engine_id));
        })?);
    }
    if found == ["true", "e-new", "true", "e-new", "false", "e-new"] {
        Ok(())
    } else {
        Err(format!(
            "a sheet still names the engine that is gone: {found:?}"
        ))
    }
}

/// Removing a machine ends the moves to it: a sheet that lists it closes, one of a move that has
/// begun stays to say how that ended, and "Try again" has no computer left to open it over.
fn a_machine_that_is_removed_ends_its_moves() -> Result<(), String> {
    let mut found = Vec::new();
    for begun in [false, true] {
        found.extend(found_in_a_window(|wb, found, cx| {
            let studio = the_other(wb);
            open_over(wb, "aria", begun, cx);
            remove(wb, &studio, cx);
            found.push((wb.moving.is_some(), wb.computers.others.len()));
            if wb.moving.is_some() {
                stops_and_is_tried_again(wb, cx);
                found.push((wb.moving.is_some(), wb.machines.parked_moves().count()));
            }
        })?);
    }
    if found == [(false, 0), (true, 0), (false, 0)] {
        Ok(())
    } else {
        Err(format!("a move names a machine that is gone: {found:?}"))
    }
}

/// Whether a line painted begins `sentence`, which a list breaks into lines.
fn begins(lines: &[String], sentence: &str) -> bool {
    let sentence = letters(sentence);
    lines
        .iter()
        .any(|line| sentence.starts_with(line.as_str()) && line.len() > 9)
}

/// The other machine in view, whose agent has begun a move that waits for the person when
/// `paused`. The sheet is hidden while the move runs, so that the list can be opened.
fn moving_from_the_other(
    wb: &mut Workbench,
    paused: bool,
    cx: &mut Context<Workbench>,
) -> MachineId {
    to_the_other(wb, cx);
    testing::tell(wb, vec![Event::Connected(testing::snapshot("agent"))], cx);
    open_over(wb, "t", true, cx);
    if paused {
        pause(wb);
    } else {
        move_ui::act(wb, move_ui::Act::Close, cx);
    }
    wb.machines.in_view().clone()
}

/// The first press of "Remove this machine" on one that is away, while a move that starts there is
/// open, says under the button what is left open.
fn a_machine_that_is_away_is_asked_about_with_the_move_it_leaves() -> Result<(), String> {
    let mut window = settled_moves_window()?;
    window.update(|wb, _, cx| {
        let studio = moving_from_the_other(wb, false, cx);
        testing::tell(wb, vec![Event::Disconnected("lost".into())], cx);
        wb.toggle_menu(Menu::Machines, cx);
        machines::form::remove(wb, &studio, 1, cx);
    })?;
    let lines = shown(&mut window)?;
    if begins(&lines, MACHINE_REMOVE_MOVE_AWAY) {
        Ok(())
    } else {
        Err(format!("nothing says that the move stays open: {lines:?}"))
    }
}

/// A machine is not removed while a move that starts there runs or waits for the person, in view or
/// not: the list says why, and the move is as it was. Once the move is over the machine goes.
fn a_machine_a_move_starts_from_is_not_removed() -> Result<(), String> {
    use soyeht_client::r#move::{Cause, Outcome, Update};
    for (paused, in_view) in [(false, true), (false, false), (true, false)] {
        let mut window = settled_moves_window()?;
        let (mut kept, mut gone) = (false, false);
        window.update(|wb, _, cx| {
            let studio = moving_from_the_other(wb, paused, cx);
            if !in_view {
                to_the_other(wb, cx);
            }
            wb.toggle_menu(Menu::Machines, cx);
            for _ in 0..3 {
                machines::form::remove(wb, &studio, 1, cx);
            }
            let held = machines::moving_of(wb, &studio).and_then(|(held, _)| held.as_ref());
            kept = held.is_some_and(|held| held.has_begun() && held.is_paused() == paused);
        })?;
        let lines = shown(&mut window)?;
        let said = begins(&lines, MACHINE_REMOVE_MOVE_OPEN);
        window.update(|wb, _, cx| {
            let studio = wb.machines.rows(None)[1].id.clone();
            let (cause, try_again) = (Cause::Cancelled, false);
            let outcome = Outcome::Stopped { cause, try_again };
            if let Some((Some(held), _)) = machines::moving_of(wb, &studio) {
                held.told(Update::Ended { index: 0, outcome });
            }
            remove(wb, &studio, cx);
            gone = !wb.machines.has_remote();
        })?;
        if (kept, said, gone) != (true, true, true) {
            return Err(format!(
                "a machine a move starts from (paused {paused}, in view {in_view}): \
                 kept {kept}, said {said}, then gone {gone}: {lines:?}"
            ));
        }
    }
    Ok(())
}

/// A move of `pane` runs to the other computer of the window, which "Move" was pressed for.
fn move_from(wb: &mut Workbench, pane: &str, cx: &mut Context<Workbench>) {
    open_over(wb, pane, true, cx);
    if let Some(held) = wb.moving.as_mut() {
        held.sheet.chosen = Some(0);
    }
}

fn shows(lines: &[String], text: &str) -> bool {
    let sought = letters(text);
    lines.iter().any(|line| line.contains(&sought))
}

/// Another engine answers on the machine that had `recorded`.
fn answers_with_another(recorded: &str) -> Vec<Event> {
    let (recorded, answered) = (recorded.into(), "e-new".into());
    let changed = soyeht_client::machines::Held::Changed { recorded, answered };
    vec![Event::Held(changed), Event::Disconnected("held".into())]
}

/// Every view at every size. One test and not one per size: the platform of a headless window is
/// one per process, and tests that run side by side abort it.
#[test]
fn no_view_collides_at_any_size() {
    the_keep_awake_views_are_in_the_frames_the_audit_reads();
    let mut report = Vec::new();
    report.extend(the_move_sheet_opens_asks_and_closes().err());
    report.extend(bring_it_back_opens_on_the_record_and_closes_where_the_record_finds_it().err());
    report.extend(an_open_move_waits_for_its_machine_to_be_back_in_view().err());
    report.extend(a_move_starts_from_the_machine_in_view().err());
    report.extend(a_move_paused_out_of_view_is_told_by_the_banner_of_the_other_computer().err());
    report.extend(a_computer_that_changed_its_engine_ends_the_sheets_that_list_it().err());
    report.extend(a_machine_that_is_removed_ends_its_moves().err());
    report.extend(a_machine_a_move_starts_from_is_not_removed().err());
    report.extend(a_machine_that_is_away_is_asked_about_with_the_move_it_leaves().err());
    report.extend(alone::a_move_with_no_computer_to_ask_is_ended_from_its_pane().err());
    report
        .extend(paused::a_pause_over_a_computer_that_left_says_what_stays_open_and_closes().err());
    report.extend(paused::a_paused_move_does_not_keep_a_source_that_never_answers().err());
    report.extend(paused::a_closed_pause_stays_closed_and_its_pane_shows_the_move().err());
    report.extend(paused::escape_closes_the_move_sheet_over_a_composer().err());
    for size in SIZES {
        report.extend(
            audit(size)
                .into_iter()
                .map(|line| format!("{}x{}: {line}", size.0, size.1)),
        );
    }
    assert!(
        report.is_empty(),
        "{} collisions:\n{}",
        report.len(),
        report.join("\n")
    );
}

/// Drops blanks and the placeholders `line_of` puts in. A space is a sprite on macOS (read as
/// U+2029) and nothing on Linux, so sentences are compared with every blank removed.
fn letters(text: &str) -> String {
    text.chars()
        .filter(|ch| !ch.is_whitespace() && *ch != '\u{25a1}')
        .collect()
}

/// The frame without what is not seen, so that a popover is read without the text of the pane
/// under it, which would otherwise share its lines.
fn seen(mut frame: Frame) -> Frame {
    (frame.marks, frame.glyphs) = std::mem::take(&mut frame.marks)
        .into_iter()
        .zip(std::mem::take(&mut frame.glyphs))
        .filter(|(mark, _)| !rules::hidden(mark, &frame.covers))
        .unzip();
    frame
}

/// The letters of the lines of text a frame shows, as `line_of` reads them.
fn painted(frame: &Frame) -> Vec<String> {
    let mut lines: Vec<String> = (0..frame.marks.len())
        .map(|index| letters(&line_of(frame, index)))
        .collect();
    lines.sort();
    lines.dedup();
    lines
}

/// The audit must see the popover and the panel: a scene that drew nothing of them would pass.
/// It runs inside the audit's test, since two headless windows at once abort the process.
fn the_keep_awake_views_are_in_the_frames_the_audit_reads() {
    let said = |name: &str| {
        let scene = scenes::all()
            .into_iter()
            .find(|scene| scene.name == name)
            .unwrap();
        painted(&seen(scenes::render(&scene, SIZES[0]).unwrap()))
    };
    let lacks = |lines: &[String], sentence: &str| {
        let sought = letters(sentence);
        !lines.iter().any(|line| line.contains(&sought))
    };
    let popover = said("the keep-awake popover paused at the floor");
    for sentence in [
        text::TITLE,
        text::BATTERY_FLOOR_ONLY,
        "Paused: battery at 19%.",
    ] {
        assert!(
            !lacks(&popover, sentence),
            "the popover lacks {sentence:?}: {popover:#?}"
        );
    }
    let panel = said("the keep-awake panel of setup held, with the notes");
    for sentence in [text::TITLE, text::BATTERY_FLOOR_ONLY] {
        assert!(
            !lacks(&panel, sentence),
            "the panel lacks {sentence:?}: {panel:#?}"
        );
    }
}
