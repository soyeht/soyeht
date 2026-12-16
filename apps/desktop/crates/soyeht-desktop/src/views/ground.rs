//! The ground behind a scroller, which its end fades dissolve into.

use crate::theme::Palette;

/// The ground a scroller's end fades dissolve into: the color of what is behind the scroller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ground {
    /// The window and its chrome: the stage the panes stand on, the tab strip.
    Window,
    /// A flat well inside a pane.
    Canvas,
    /// The face of a pane's card: what a scroller inside a pane that has no well of its own
    /// stands on.
    Face,
}

impl Ground {
    pub fn color(self, palette: &Palette) -> u32 {
        match self {
            Ground::Window => palette.window,
            Ground::Canvas => palette.canvas,
            Ground::Face => palette.face,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Ground;
    use crate::theme::ThemeName;

    #[test]
    fn the_stage_fades_into_the_window_a_well_into_the_canvas_and_a_card_into_its_face() {
        for theme in ThemeName::ALL {
            let palette = theme.palette();
            assert_eq!(Ground::Window.color(palette), palette.window);
            assert_eq!(Ground::Canvas.color(palette), palette.canvas);
            assert_eq!(Ground::Face.color(palette), palette.face);
            assert_ne!(Ground::Window.color(palette), Ground::Canvas.color(palette));
            assert_ne!(Ground::Window.color(palette), Ground::Face.color(palette));
        }
    }
}
