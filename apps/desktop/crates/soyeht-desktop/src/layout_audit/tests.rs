//! The audit itself: every view at every size, free of collisions.

use super::{
    capture::Frame,
    rules::{self, Rect, Rules},
    scenes::{self, SIZES},
};
use serde_json::Value;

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
                // The smallest window scrolls a long menu, as it does its panes.
                if size.0 >= 1000.0 {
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

/// Every view at every size. One test and not one per size: the platform of a headless window is
/// one per process, and tests that run side by side abort it.
#[test]
fn no_view_collides_at_any_size() {
    let mut report = Vec::new();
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
