use crate::{Error, Result};
use soyeht_protocol::{WritingSlide, limits};

pub fn segment_slides(source: &str) -> Result<Vec<WritingSlide>> {
    if source.len() > limits::EDITOR_HISTORY_BYTES {
        return Err(Error::DocumentTooLarge);
    }
    let lines: Vec<&str> = source.lines().collect();
    let ranges = slide_ranges(&lines);
    if ranges.len() > limits::WRITING_SLIDES {
        return Err(Error::SlideLimit);
    }
    ranges
        .into_iter()
        .enumerate()
        .map(|(index, (start, end))| slide(&lines, index, start, end))
        .collect()
}

fn slide_ranges(lines: &[&str]) -> Vec<(usize, usize)> {
    let mut ranges = Vec::new();
    let mut start = 0usize;
    let mut index = 0usize;
    let mut fence = None;
    while index < lines.len() {
        if let Some((marker, count)) = fence {
            if fence_close(lines[index], marker, count) {
                fence = None;
            }
            index += 1;
            continue;
        }
        if let Some(opened) = fence_open(lines[index]) {
            fence = Some(opened);
            index += 1;
            continue;
        }
        if lines[index].trim() == "---" {
            push_nonempty(lines, &mut ranges, start, index);
            start = index + 1;
            index += 1;
            continue;
        }
        if lines[index].trim().is_empty() {
            let blank_start = index;
            while index < lines.len() && lines[index].trim().is_empty() {
                index += 1;
            }
            if index.saturating_sub(blank_start) >= 2 {
                push_nonempty(lines, &mut ranges, start, blank_start);
                start = index;
            }
            continue;
        }
        index += 1;
    }
    push_nonempty(lines, &mut ranges, start, lines.len());
    if ranges.is_empty() {
        ranges.push((0, 0));
    }
    ranges
}

fn push_nonempty(lines: &[&str], ranges: &mut Vec<(usize, usize)>, start: usize, end: usize) {
    let first = (start..end).find(|index| !lines[*index].trim().is_empty());
    let last = (start..end)
        .rev()
        .find(|index| !lines[*index].trim().is_empty());
    if let (Some(first), Some(last)) = (first, last) {
        ranges.push((first, last + 1));
    }
}

fn slide(lines: &[&str], index: usize, start: usize, end: usize) -> Result<WritingSlide> {
    let mut fence = None;
    let mut heading_index = None;
    let mut images = Vec::new();
    for (offset, text) in lines[start..end].iter().enumerate() {
        let line = start + offset;
        if let Some((marker, count)) = fence {
            if fence_close(text, marker, count) {
                fence = None;
            }
            continue;
        }
        if let Some(opened) = fence_open(text) {
            fence = Some(opened);
            continue;
        }
        if heading_index.is_none() && heading(text).is_some() {
            heading_index = Some(line);
        }
        collect_image_paths(text, &mut images);
    }
    let heading = heading_index
        .and_then(|line| heading(lines[line]))
        .unwrap_or_default()
        .to_owned();
    let notes = (start..end)
        .filter(|line| Some(*line) != heading_index)
        .map(|line| lines[line])
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_owned();
    if heading.len() > 4096 || notes.len() > limits::WRITING_SUGGESTION_BYTES {
        return Err(Error::DocumentTooLarge);
    }
    Ok(WritingSlide {
        index: u32::try_from(index).map_err(|_| Error::SlideLimit)?,
        start_line: u32::try_from(start).map_err(|_| Error::DocumentTooLarge)?,
        end_line: u32::try_from(end).map_err(|_| Error::DocumentTooLarge)?,
        heading,
        image_paths: images,
        notes,
    })
}

fn fence_open(line: &str) -> Option<(char, usize)> {
    let trimmed = line.trim_start();
    let marker = trimmed
        .chars()
        .next()
        .filter(|&ch| ch == '`' || ch == '~')?;
    let count = trimmed
        .bytes()
        .take_while(|&byte| byte == marker as u8)
        .count();
    if count < 3 || (marker == '`' && trimmed[count..].contains('`')) {
        return None;
    }
    Some((marker, count))
}

fn fence_close(line: &str, marker: char, open_count: usize) -> bool {
    let trimmed = line.trim_start();
    let count = trimmed
        .bytes()
        .take_while(|&byte| byte == marker as u8)
        .count();
    count >= open_count && trimmed[count..].trim().is_empty()
}

fn heading(line: &str) -> Option<&str> {
    let trimmed = line.trim_start();
    let body = trimmed.trim_start_matches('#');
    (body.len() < trimmed.len() && body.starts_with(' ')).then(|| body.trim())
}

fn collect_image_paths(line: &str, paths: &mut Vec<String>) {
    let mut rest = line;
    while let Some(open) = rest.find("![") {
        rest = &rest[open + 2..];
        let Some(close_label) = rest.find("](") else {
            break;
        };
        rest = &rest[close_label + 2..];
        let Some(close_path) = rest.find(')') else {
            break;
        };
        let path = &rest[..close_path];
        if !path.is_empty() && path.len() <= 4096 {
            paths.push(path.to_owned());
        }
        rest = &rest[close_path + 1..];
    }
}
