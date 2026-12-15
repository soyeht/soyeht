//! The surfaces of the window: the raised card, pill and button, the inset well, the pane shell,
//! and the flat floating surface of every menu, popover, tooltip and sheet. Only the pane shell and the active rail item (`elevation::RAIL`) are
//! raised by default; `elevation::FLAT` draws the face alone, and everything inside a pane is
//! flat (ADR 0189).

use crate::theme::{Palette, desktop, elevation::Elevation, floating, pane_shell};
use gpui::{BoxShadow, Div, Hsla, Styled, div, point, px, rgb};

fn inset_shadow(color: u32, offset: f32, blur: f32) -> BoxShadow {
    BoxShadow {
        color: rgb(color).into(),
        offset: point(px(offset), px(offset)),
        blur_radius: px(blur / 2.0),
        spread_radius: px(0.0),
        inset: true,
    }
}

/// A drop shadow of GPUI: `blur_radius` is the standard deviation of a Gaussian, half the blur
/// the design tokens give (the design tool's blur).
fn drop_shadow(color: u32, opacity: f32, offset: f32, sigma: f32) -> BoxShadow {
    BoxShadow {
        color: Hsla::from(rgb(color)).opacity(opacity),
        offset: point(px(offset), px(offset)),
        blur_radius: px(sigma),
        spread_radius: px(0.0),
        inset: false,
    }
}

/// Whether an elevation draws no shadow: `elevation::FLAT`, the default of a surface that is not
/// one of the two raised ones (the pane shell and the active rail item, ADR 0189).
fn is_flat(elevation: Elevation) -> bool {
    elevation.light_offset == 0.0
        && elevation.light_blur == 0.0
        && elevation.dark_offset == 0.0
        && elevation.dark_blur == 0.0
}

/// The shadows of a raised surface: `shadow_light` up and left, `shadow_dark` down and right
/// (`neoRaised`), none for a flat elevation.
///
/// The Mac stacks `.shadow(light).shadow(dark)`, so its dark shadow is also cast by the light
/// halo, over it, and SwiftUI blurs a little narrower than the radius it is given. Three GPUI
/// shadows stand in for it: the face's dark shadow, the light one, and the halo's dark shadow
/// over the light. The scales (`desktop::SHADOW_*`) were fitted against the Mac's renders of every
/// elevation on five face sizes, for the light palette; they hold, with half the error of a plain
/// offset pair, for the dark ones.
pub fn raised_shadows(palette: &Palette, elevation: Elevation) -> Vec<BoxShadow> {
    if is_flat(elevation) {
        return Vec::new();
    }
    let light = elevation.light_blur / 2.0;
    let dark = elevation.dark_blur / 2.0;
    let halo = light.hypot(dark);
    vec![
        drop_shadow(
            palette.shadow_dark,
            desktop::SHADOW_DARK_OPACITY,
            elevation.dark_offset * desktop::SHADOW_DARK_OFFSET_SCALE,
            dark * desktop::SHADOW_DARK_SIGMA_SCALE,
        ),
        drop_shadow(
            palette.shadow_light,
            1.0,
            -elevation.light_offset * desktop::SHADOW_LIGHT_OFFSET_SCALE,
            light * desktop::SHADOW_LIGHT_SIGMA_SCALE,
        ),
        drop_shadow(
            palette.shadow_dark,
            desktop::SHADOW_HALO_OPACITY,
            halo * desktop::SHADOW_HALO_OFFSET_SCALE,
            halo * desktop::SHADOW_HALO_SIGMA_SCALE,
        ),
    ]
}

/// A `face` surface lifted off its ground by `elevation`; a flat elevation draws the face alone.
pub fn raised(palette: &Palette, radius: f32, elevation: Elevation) -> Div {
    div()
        .bg(rgb(palette.face))
        .rounded(px(radius))
        .shadow(raised_shadows(palette, elevation))
}

/// A `well` surface pressed into the canvas: the selected tab (`neoWell`). The design tool's
/// blur is twice the depth.
pub fn well(palette: &Palette, radius: f32, depth: f32) -> Div {
    let surface = div().bg(rgb(palette.well)).rounded(px(radius)).shadow(vec![
        inset_shadow(palette.well_shadow, depth, depth * 2.0),
        inset_shadow(palette.well_rim, -depth, depth * 2.0),
    ]);
    match palette.well_lip {
        Some(lip) => surface.border_1().border_color(rgb(lip)),
        None => surface,
    }
}

/// How far the pane shell's shadows reach past the card (offset plus blur), as the Mac's
/// `PaneShellMetrics.halo`. Nothing around a pane may clip it.
pub const PANE_HALO: f32 = pane_shell::SHADOW_OFFSET + pane_shell::SHADOW_BLUR;

/// The shadows of the pane shell, exactly the approved frames' (`paneShell`): `shadow_dark` at
/// (offset, offset) and `shadow_light` at (-offset, -offset), both blurred by the token's blur,
/// each at full strength and cast by the card alone. The three-shadow stand-in of
/// [`raised_shadows`] adds a dark halo that made this shell deeper and wider than the approved
/// 5/10.
fn pane_shell_shadows(palette: &Palette) -> Vec<BoxShadow> {
    let sigma = pane_shell::SHADOW_BLUR / 2.0;
    vec![
        drop_shadow(palette.shadow_dark, 1.0, pane_shell::SHADOW_OFFSET, sigma),
        drop_shadow(palette.shadow_light, 1.0, -pane_shell::SHADOW_OFFSET, sigma),
    ]
}

/// The pane shell of the approved frames: the only raised surface a pane draws.
pub fn pane_shell(palette: &Palette) -> Div {
    div()
        .bg(rgb(palette.face))
        .rounded(px(pane_shell::CORNER_RADIUS))
        .shadow(pane_shell_shadows(palette))
}

/// What a floating surface is: a menu, popover or tooltip, or a sheet and Preferences. The two
/// differ in how far they lift (the `floating` tokens).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Float {
    Menu,
    Sheet,
}

/// The colour a floating surface casts and the scrim darkens with: the ink where the ink is darker
/// than the face (every light palette), the palette's own `well` where it is not (a dark
/// palette's ink is a light text colour, and a light shadow would read as a glow).
pub fn cast_color(palette: &Palette) -> u32 {
    if is_dark(palette) {
        palette.well
    } else {
        palette.ink
    }
}

/// Whether the palette is dark: its ink is lighter than its face. A shadow of the palette's own
/// `well` lifts a dark surface less than an ink one lifts a light one, so the floating opacities
/// have a stronger variant for it (`floating::DARK_*`).
fn is_dark(palette: &Palette) -> bool {
    let luminance = |color: u32| {
        let channel = |shift: u32| f32::from(((color >> shift) & 0xFF) as u8);
        0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
    };
    luminance(palette.ink) >= luminance(palette.face)
}

/// An ink shadow straight down: `blur` is the design tool's blur, twice GPUI's sigma.
fn cast_shadow(color: u32, opacity: f32, offset: f32, blur: f32) -> BoxShadow {
    BoxShadow {
        color: Hsla::from(rgb(color)).opacity(opacity),
        offset: point(px(0.0), px(offset)),
        blur_radius: px(blur / 2.0),
        spread_radius: px(0.0),
        inset: false,
    }
}

/// The two shadows of a floating surface: a tight ambient one and a soft key one below it.
fn floating_shadows(palette: &Palette, kind: Float) -> Vec<BoxShadow> {
    let dark = is_dark(palette);
    let (offset, blur, opacity) = match (kind, dark) {
        (Float::Menu, false) => (
            floating::MENU_OFFSET,
            floating::MENU_BLUR,
            floating::MENU_OPACITY,
        ),
        (Float::Menu, true) => (
            floating::MENU_OFFSET,
            floating::MENU_BLUR,
            floating::DARK_MENU_OPACITY,
        ),
        (Float::Sheet, false) => (
            floating::SHEET_OFFSET,
            floating::SHEET_BLUR,
            floating::SHEET_OPACITY,
        ),
        (Float::Sheet, true) => (
            floating::SHEET_OFFSET,
            floating::SHEET_BLUR,
            floating::DARK_SHEET_OPACITY,
        ),
    };
    let ambient = if dark {
        floating::DARK_AMBIENT_OPACITY
    } else {
        floating::AMBIENT_OPACITY
    };
    let color = cast_color(palette);
    vec![
        cast_shadow(
            color,
            ambient,
            floating::AMBIENT_OFFSET,
            floating::AMBIENT_BLUR,
        ),
        cast_shadow(color, opacity, offset, blur),
    ]
}

/// A floating surface (a menu, popover, tooltip, sheet or Preferences): flat `face`, a 1 px
/// hairline of `well` and one ink shadow below. Nothing inside it is raised or inset.
pub fn floating(palette: &Palette, kind: Float, radius: f32) -> Div {
    div()
        .bg(rgb(palette.face))
        .rounded(px(radius))
        .border_1()
        .border_color(rgb(palette.well))
        .shadow(floating_shadows(palette, kind))
}

/// The scrim behind a sheet: the cast colour over the whole window, stronger on a dark palette.
pub fn scrim(palette: &Palette) -> Hsla {
    let opacity = if is_dark(palette) {
        floating::DARK_SCRIM_OPACITY
    } else {
        floating::SCRIM_OPACITY
    };
    Hsla::from(rgb(cast_color(palette))).opacity(opacity)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{ThemeName, elevation};

    #[test]
    fn the_pane_shell_casts_the_approved_two_shadows_for_every_theme() {
        for theme in ThemeName::ALL {
            let palette = theme.palette();
            let shadows = pane_shell_shadows(palette);
            assert_eq!(shadows.len(), 2, "{}", theme.display_name());
            let (dark, light) = (&shadows[0], &shadows[1]);
            assert_eq!(dark.offset, point(px(5.0), px(5.0)));
            assert_eq!(light.offset, point(px(-5.0), px(-5.0)));
            for shadow in &shadows {
                assert_eq!(shadow.blur_radius, px(5.0));
                assert_eq!(shadow.spread_radius, px(0.0));
                assert!(!shadow.inset);
                assert_eq!(shadow.color.a, 1.0);
            }
        }
        assert_eq!(pane_shell::SHADOW_OFFSET, 5.0);
        assert_eq!(pane_shell::SHADOW_BLUR, 10.0);
    }

    #[test]
    fn a_floating_surface_casts_one_ink_shadow_below_and_no_light_halo() {
        for theme in ThemeName::ALL {
            let palette = theme.palette();
            for kind in [Float::Menu, Float::Sheet] {
                let shadows = floating_shadows(palette, kind);
                assert_eq!(shadows.len(), 2, "{}", theme.display_name());
                for shadow in &shadows {
                    assert_eq!(shadow.offset.x, px(0.0));
                    assert!(shadow.offset.y > px(0.0));
                    assert!(!shadow.inset);
                    assert!(shadow.color.a <= floating::DARK_SHEET_OPACITY);
                }
            }
        }
    }

    #[test]
    fn the_cast_color_is_the_dark_end_of_every_palette() {
        let luminance = |color: u32| {
            [16, 8, 0]
                .iter()
                .zip([0.2126, 0.7152, 0.0722])
                .map(|(shift, weight)| weight * f32::from(((color >> shift) & 0xFF) as u8))
                .sum::<f32>()
        };
        for theme in ThemeName::ALL {
            let palette = theme.palette();
            assert!(
                luminance(cast_color(palette)) < luminance(palette.face),
                "{}",
                theme.display_name()
            );
        }
    }

    #[test]
    fn a_dark_palette_casts_and_dims_more_than_a_light_one() {
        let dark = ThemeName::NeoDeepHarbor.palette();
        let light = ThemeName::DEFAULT.palette();
        assert!(is_dark(dark) && !is_dark(light));
        assert!(scrim(dark).a > scrim(light).a);
        for kind in [Float::Menu, Float::Sheet] {
            assert!(
                floating_shadows(dark, kind)[1].color.a > floating_shadows(light, kind)[1].color.a
            );
        }
    }

    #[test]
    fn a_flat_surface_casts_no_shadow_and_a_raised_one_does() {
        let palette = ThemeName::DEFAULT.palette();
        assert!(raised_shadows(palette, elevation::FLAT).is_empty());
        for raised in [elevation::RAIL, elevation::PANEL, elevation::BALLOON] {
            assert_eq!(raised_shadows(palette, raised).len(), 3);
        }
    }
}
