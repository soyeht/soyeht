use crate::{Error, Result};
use soyeht_protocol::{ScreenplayElement, ScreenplayElementKind, ScreenplayScene, limits};
use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq)]
pub struct Screenplay {
    pub elements: Vec<ScreenplayElement>,
    pub scenes: Vec<ScreenplayScene>,
}

pub fn parse_screenplay(source: &str) -> Result<Screenplay> {
    if source.len() > limits::EDITOR_HISTORY_BYTES {
        return Err(Error::DocumentTooLarge);
    }
    let lines: Vec<&str> = source.lines().collect();
    let mut elements = Vec::new();
    let mut scenes = Vec::new();
    let mut heading_counts: HashMap<&str, u32> = HashMap::new();
    let mut current_scene = None;
    let mut previous_kind = None;
    for (line_index, raw) in lines.iter().enumerate() {
        let text = raw.trim();
        if text.is_empty() {
            if !matches!(
                previous_kind,
                Some(ScreenplayElementKind::Character | ScreenplayElementKind::Parenthetical)
            ) {
                previous_kind = None;
            }
            continue;
        }
        let after_blank = line_index == 0 || lines[line_index - 1].trim().is_empty();
        let kind = classify(
            text,
            previous_kind.as_ref(),
            after_blank,
            next_nonempty(&lines, line_index + 1),
        );
        let line = u32::try_from(line_index).map_err(|_| Error::DocumentTooLarge)?;
        if kind == ScreenplayElementKind::SceneHeading {
            let heading = text.trim_start_matches('.');
            let occurrence = heading_counts.entry(heading).or_insert(0);
            let scene_id = scene_id(heading, *occurrence);
            *occurrence = occurrence.saturating_add(1);
            scenes.push(scene(scene_id.clone(), scenes.len(), line, text)?);
            current_scene = Some(scene_id);
        }
        elements.push(ScreenplayElement {
            element_id: format!("element-{line}"),
            kind: kind.clone(),
            start_line: line,
            end_line: line,
            text: display_text(text, &kind).to_owned(),
            scene_id: current_scene.clone(),
        });
        if elements.len() > limits::WRITING_ELEMENTS {
            return Err(Error::ElementLimit);
        }
        previous_kind = Some(kind);
    }
    if scenes.len() > limits::WRITING_SCENES {
        return Err(Error::SceneLimit);
    }
    Ok(Screenplay { elements, scenes })
}

fn scene_id(heading: &str, occurrence: u32) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in heading.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("scene-{hash:016x}-{occurrence}")
}

pub fn advance_after(kind: &ScreenplayElementKind, tab: bool) -> ScreenplayElementKind {
    match (kind, tab) {
        (ScreenplayElementKind::SceneHeading, _) => ScreenplayElementKind::Action,
        (ScreenplayElementKind::Character, _) | (ScreenplayElementKind::Parenthetical, _) => {
            ScreenplayElementKind::Dialogue
        }
        (ScreenplayElementKind::Dialogue, true) => ScreenplayElementKind::Parenthetical,
        (ScreenplayElementKind::Dialogue, false) => ScreenplayElementKind::Character,
        (ScreenplayElementKind::Action, true) => ScreenplayElementKind::Character,
        (ScreenplayElementKind::Transition, _) | (ScreenplayElementKind::Shot, _) => {
            ScreenplayElementKind::SceneHeading
        }
        _ => ScreenplayElementKind::Action,
    }
}

fn classify(
    text: &str,
    previous: Option<&ScreenplayElementKind>,
    after_blank: bool,
    next: Option<&str>,
) -> ScreenplayElementKind {
    if scene_heading(text) {
        ScreenplayElementKind::SceneHeading
    } else if centered(text) {
        ScreenplayElementKind::Action
    } else if transition(text) {
        ScreenplayElementKind::Transition
    } else if text.starts_with("[action]") {
        ScreenplayElementKind::Action
    } else if text.starts_with('(') && text.ends_with(')') {
        ScreenplayElementKind::Parenthetical
    } else if colon_character(text, next)
        || (after_blank || text.starts_with('@')) && character(text, next)
    {
        ScreenplayElementKind::Character
    } else if matches!(
        previous,
        Some(
            ScreenplayElementKind::Character
                | ScreenplayElementKind::Parenthetical
                | ScreenplayElementKind::Dialogue
        )
    ) {
        ScreenplayElementKind::Dialogue
    } else if shot(text) {
        ScreenplayElementKind::Shot
    } else {
        ScreenplayElementKind::Action
    }
}

fn scene_heading(text: &str) -> bool {
    let upper = text.trim_start_matches('.').to_ascii_uppercase();
    ["INT.", "EXT.", "INT/EXT.", "EXT/INT.", "I/E.", "EST."]
        .iter()
        .any(|prefix| upper.starts_with(prefix))
}

fn centered(text: &str) -> bool {
    text.starts_with('>') && text.ends_with('<') && text.len() >= 2
}

fn transition(text: &str) -> bool {
    let clean = text.trim_matches('>');
    text.starts_with('>')
        || (is_all_caps(clean) && (clean.ends_with(" TO:") || clean.starts_with("FADE ")))
}

fn character(text: &str, next: Option<&str>) -> bool {
    let clean = text.trim_start_matches('@');
    let forced = text.starts_with('@');
    !clean.is_empty()
        && clean.len() <= 80
        && clean.chars().any(char::is_alphabetic)
        && (forced || is_all_caps(clean))
        && (forced || next.is_some())
        && !clean.ends_with(':')
        && !scene_heading(clean)
}

fn colon_character(text: &str, next: Option<&str>) -> bool {
    let Some(clean) = text.strip_suffix(':') else {
        return false;
    };
    let clean = clean.trim_start_matches('@').trim();
    let name = clean
        .split_once(" (")
        .map_or(clean, |(name, _)| name)
        .trim();
    next.is_some()
        && !name.is_empty()
        && name.len() <= 80
        && name.chars().any(char::is_alphabetic)
        && is_all_caps(name)
        && name
            .chars()
            .all(|value| value.is_alphanumeric() || " .'-".contains(value))
}

fn shot(text: &str) -> bool {
    text.len() <= 80 && is_all_caps(text) && text.ends_with(':')
}

/// In every script: a letter with no capital form, as in "Nº", does not count against the line.
fn is_all_caps(text: &str) -> bool {
    text == text.to_uppercase()
}

fn next_nonempty<'a>(lines: &'a [&str], start: usize) -> Option<&'a str> {
    lines[start..]
        .iter()
        .map(|line| line.trim())
        .find(|line| !line.is_empty())
}

fn display_text<'a>(text: &'a str, kind: &ScreenplayElementKind) -> &'a str {
    match kind {
        ScreenplayElementKind::SceneHeading => text.trim_start_matches('.'),
        ScreenplayElementKind::Character => text.trim_start_matches('@').trim_end_matches(':'),
        ScreenplayElementKind::Transition => text.trim_matches('>'),
        ScreenplayElementKind::Action => {
            text.strip_prefix("[action]").map_or(text, str::trim_start)
        }
        _ => text,
    }
}

fn scene(scene_id: String, ordinal: usize, line: u32, heading: &str) -> Result<ScreenplayScene> {
    Ok(ScreenplayScene {
        scene_id,
        ordinal: u32::try_from(ordinal).map_err(|_| Error::SceneLimit)?,
        heading: heading.trim_start_matches('.').to_owned(),
        line,
        reference_image: None,
        caption: None,
        prompt_idea: None,
        linked_beat_ids: Vec::new(),
    })
}
