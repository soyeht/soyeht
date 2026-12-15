//! How a terminal's header names its folder, how the composer names a model, and which side of an
//! avatar pane the avatar is on: rules the Mac follows too (`contracts/vectors/pane-header.json`).

/// Which side of an avatar pane the avatar is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dock {
    /// Beside the conversation, which has the room that is left.
    Left,
    /// Above the conversation.
    Top,
}

/// The side a pane body of `width` by `height` points puts the avatar on: left when it is wider
/// than it is tall.
pub fn avatar_dock(width: f32, height: f32) -> Dock {
    if width > height {
        Dock::Left
    } else {
        Dock::Top
    }
}

/// The folder a terminal works in as its header shows it: the user's home is written "~".
pub fn cwd_label(path: &str, home: Option<&str>) -> String {
    let Some(home) = home.map(|home| home.trim_end_matches(['/', '\\'])) else {
        return path.to_owned();
    };
    if home.is_empty() {
        return path.to_owned();
    }
    match path.strip_prefix(home) {
        Some("") => "~".to_owned(),
        Some(rest) if rest.starts_with(['/', '\\']) => format!("~{rest}"),
        _ => path.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::cases;

    #[test]
    fn a_folder_is_named_as_the_vector_says() {
        for case in cases("pane-header", "cwd") {
            let name = case["name"].as_str().unwrap();
            assert_eq!(
                cwd_label(case["path"].as_str().unwrap(), case["home"].as_str()),
                case["label"].as_str().unwrap(),
                "{name}"
            );
        }
    }

    #[test]
    fn the_avatar_docks_as_the_vector_says() {
        for case in cases("pane-header", "avatarDock") {
            let name = case["name"].as_str().unwrap();
            let dock = avatar_dock(
                case["width"].as_f64().unwrap() as f32,
                case["height"].as_f64().unwrap() as f32,
            );
            let expected = match case["dock"].as_str().unwrap() {
                "left" => Dock::Left,
                _ => Dock::Top,
            };
            assert_eq!(dock, expected, "{name}");
        }
    }

    #[test]
    fn a_model_is_named_as_the_vector_says() {
        for case in cases("pane-header", "modelLabel") {
            let name = case["name"].as_str().unwrap();
            assert_eq!(
                crate::agent::model_label(case["model"].as_str().unwrap()),
                case["label"].as_str().unwrap(),
                "{name}"
            );
        }
    }
}
