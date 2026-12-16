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

/// What the avatar's pane must keep for the conversation, and what the avatar takes: the numbers
/// of the client that draws it, so that the rule is the same on every client.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Needs {
    /// The width the conversation needs to show its composer with the send button.
    pub conversation_width: f32,
    /// The height the conversation needs to show its transcript and its composer.
    pub conversation_height: f32,
    /// The height of what stands under the avatar's square: its line and its buttons.
    pub under: f32,
    /// The width of what stands under the avatar's square (its buttons in a row): the avatar is
    /// never narrower, or the buttons would be squeezed out of shape.
    pub under_width: f32,
    /// The room left at each side of the avatar, and above it.
    pub inset_x: f32,
    pub inset_y: f32,
    /// The side of the avatar at most, and at least.
    pub largest: f32,
    pub smallest: f32,
}

/// Where the avatar is and how big.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    pub dock: Dock,
    pub side: f32,
    /// The pane has no room for the avatar's line and buttons under it: they stand beside it, and
    /// the avatar is the smallest it gets.
    pub compact: bool,
}

/// Where a pane body of `width` by `height` points puts the avatar. Beside the conversation wins
/// whenever the pane can give the conversation the width its composer needs: the avatar is left of
/// it, as big as the room beside it allows. Only when even the smallest avatar does not fit there
/// is it above the conversation, as big as the height allows once the conversation has its
/// height; and when it does not fit there either it is the smallest, with its buttons beside it.
/// The smallest is the larger of `smallest` and `under_width`: an avatar narrower than its buttons
/// is not placed. The conversation never has less than it needs.
pub fn avatar_place(width: f32, height: f32, needs: &Needs) -> Place {
    let smallest = needs.smallest.max(needs.under_width);
    let side = needs
        .largest
        .min(width - needs.conversation_width - needs.inset_x)
        .min(height - 2.0 * needs.inset_y - needs.under);
    if side >= smallest {
        return Place {
            dock: Dock::Left,
            side,
            compact: false,
        };
    }
    let side = needs
        .largest
        .min(width - 2.0 * needs.inset_x)
        .min(height - needs.conversation_height - needs.inset_y - needs.under);
    if side >= smallest {
        return Place {
            dock: Dock::Top,
            side,
            compact: false,
        };
    }
    Place {
        dock: Dock::Top,
        side: needs.smallest,
        compact: true,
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
    fn the_avatar_is_placed_as_the_vector_says() {
        for case in cases("pane-header", "avatarPlace") {
            let name = case["name"].as_str().unwrap();
            let number = |value: &serde_json::Value, key: &str| value[key].as_f64().unwrap() as f32;
            let needs = &case["needs"];
            let needs = Needs {
                conversation_width: number(needs, "conversationWidth"),
                conversation_height: number(needs, "conversationHeight"),
                under: number(needs, "under"),
                under_width: number(needs, "underWidth"),
                inset_x: number(needs, "insetX"),
                inset_y: number(needs, "insetY"),
                largest: number(needs, "largest"),
                smallest: number(needs, "smallest"),
            };
            let place = avatar_place(number(&case, "width"), number(&case, "height"), &needs);
            let dock = match case["dock"].as_str().unwrap() {
                "left" => Dock::Left,
                _ => Dock::Top,
            };
            assert_eq!(place.dock, dock, "{name}");
            assert_eq!(place.side, number(&case, "side"), "{name}");
            assert_eq!(place.compact, case["compact"].as_bool().unwrap(), "{name}");
            // Whatever the place, the conversation keeps what it needs.
            let (kept_width, kept_height) = match place.dock {
                Dock::Left => (
                    number(&case, "width") - needs.inset_x - place.side,
                    number(&case, "height"),
                ),
                Dock::Top => {
                    let used =
                        needs.inset_y + place.side + if place.compact { 0.0 } else { needs.under };
                    (number(&case, "width"), number(&case, "height") - used)
                }
            };
            assert!(
                case["conversationShort"].as_bool().unwrap_or(false)
                    || (kept_width >= needs.conversation_width
                        && kept_height >= needs.conversation_height),
                "{name}"
            );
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
