//! A headless window whose frames are read instead of shown. GPUI hands the finished frame of a
//! window to a renderer; this one keeps what the frame holds (the glyphs, the icons and the
//! opaque shapes, with their areas, clips and drawing order) and draws nothing. The text is
//! shaped by the real text system of the system the test runs on, with the application's own
//! fonts, so a line is as wide here as it is in the window.

use super::rules::{Cover, Mark, Pane, Rect};
use gpui::{
    AtlasKey, AtlasTextureId, AtlasTextureKind, AtlasTile, Bounds, DevicePixels, FontId, GlyphId,
    PlatformAtlas, PlatformHeadlessRenderer, PlatformTextSystem, ScaledPixels, Scene, Size, TileId,
};
use std::{
    borrow::Cow,
    cell::RefCell,
    collections::HashMap,
    rc::Rc,
    sync::{Arc, Mutex, PoisonError},
};

/// The opacity under which a sprite is not seen.
const INVISIBLE: f32 = 0.05;

/// The corner radius of a pane's shell, and the least a shell measures across: what the cards
/// inside a pane draw is smaller.
const SHELL_RADIUS: f32 = crate::theme::pane_shell::CORNER_RADIUS;
const SHELL_MINIMUM: f32 = 120.0;

/// What one frame drew: the marks, and for a glyph the character it paints.
#[derive(Default)]
pub(super) struct Frame {
    pub marks: Vec<Mark>,
    pub glyphs: Vec<Option<char>>,
    pub covers: Vec<Cover>,
    /// The gradients a scroller draws over an end that has more behind it.
    pub fades: Vec<Rect>,
    /// The raised shells of the panes, as the frame paints them.
    pub shells: Vec<Rect>,
    /// What the workbench says each pane was given: its slot and the box of its body.
    pub panes: Vec<Pane>,
}

/// For each font, the character each of its glyphs paints.
type Fonts = HashMap<usize, HashMap<u32, char>>;

/// The tiles the atlas handed out: which glyph (of which font) each one is.
#[derive(Default)]
struct Tiles {
    next: u32,
    by_key: HashMap<AtlasKey, AtlasTile>,
    glyph_of: HashMap<u32, (FontId, GlyphId)>,
}

/// A sprite atlas that keeps no pixels, only the size of each tile and what the tile is.
pub(super) struct Atlas {
    tiles: Mutex<Tiles>,
}

impl PlatformAtlas for Atlas {
    fn get_or_insert_with<'a>(
        &self,
        key: &AtlasKey,
        build: &mut dyn FnMut() -> gpui::Result<Option<(Size<DevicePixels>, Cow<'a, [u8]>)>>,
    ) -> gpui::Result<Option<AtlasTile>> {
        if let Some(tile) = self
            .tiles
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .by_key
            .get(key)
        {
            return Ok(Some(*tile));
        }
        let Some((size, _)) = build()? else {
            return Ok(None);
        };
        let mut tiles = self.tiles.lock().unwrap_or_else(PoisonError::into_inner);
        tiles.next += 1;
        let tile = AtlasTile {
            texture_id: AtlasTextureId {
                index: 0,
                kind: AtlasTextureKind::Monochrome,
            },
            tile_id: TileId(tiles.next),
            padding: 0,
            bounds: Bounds {
                origin: Default::default(),
                size,
            },
        };
        if let AtlasKey::Glyph(glyph) = key {
            let next = tiles.next;
            tiles.glyph_of.insert(next, (glyph.font_id, glyph.glyph_id));
        }
        tiles.by_key.insert(key.clone(), tile);
        Ok(Some(tile))
    }

    fn remove(&self, key: &AtlasKey) {
        self.tiles
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .by_key
            .remove(key);
    }
}

/// The renderer a headless window is given: it keeps the latest frame in `frame`.
pub(super) struct Reader {
    atlas: Arc<Atlas>,
    text: Arc<dyn PlatformTextSystem>,
    scale: f32,
    pub frame: Rc<RefCell<Frame>>,
}

impl Reader {
    /// A reader of frames at `scale` device pixels to the point, shaped by `text`.
    pub fn new(text: Arc<dyn PlatformTextSystem>, scale: f32) -> Reader {
        Reader {
            atlas: Arc::new(Atlas {
                tiles: Mutex::new(Tiles::default()),
            }),
            text,
            scale,
            frame: Rc::default(),
        }
    }

    /// The same reader, for another window: it shares the atlas and the frame.
    pub fn another(&self) -> Reader {
        Reader {
            atlas: self.atlas.clone(),
            text: self.text.clone(),
            scale: self.scale,
            frame: self.frame.clone(),
        }
    }

    fn rect(&self, bounds: &Bounds<ScaledPixels>) -> Rect {
        let at = |value: ScaledPixels| value.0 / self.scale;
        Rect {
            x: at(bounds.origin.x),
            y: at(bounds.origin.y),
            w: at(bounds.size.width),
            h: at(bounds.size.height),
        }
    }

    /// The character a glyph paints. The text system maps characters to glyphs, so each font's
    /// table is made once by asking for the characters text is written in.
    fn character(&self, font: FontId, glyph: GlyphId, fonts: &mut Fonts) -> Option<char> {
        fonts
            .entry(font.0)
            .or_insert_with(|| {
                // From the last character down, so that of two that share a glyph the common
                // one is kept.
                (0x21u32..0x2FFF)
                    .rev()
                    .filter_map(char::from_u32)
                    .filter_map(|ch| Some((self.text.glyph_for_char(font, ch)?.0, ch)))
                    .collect()
            })
            .get(&glyph.0)
            .copied()
    }

    fn keep(&self, scene: &Scene) {
        let mut frame = Frame::default();
        let mut fonts = Fonts::new();
        let mut sprites = Vec::new();
        sprites.extend(scene.monochrome_sprites.iter().map(|sprite| {
            let (bounds, mask) = (sprite.bounds, sprite.content_mask.bounds);
            (bounds, mask, sprite.order, sprite.tile, sprite.color.a)
        }));
        for sprite in &scene.subpixel_sprites {
            let (bounds, mask) = (sprite.bounds, sprite.content_mask.bounds);
            sprites.push((bounds, mask, sprite.order, sprite.tile, sprite.color.a));
        }
        for (bounds, mask, order, tile, alpha) in sprites {
            // What is painted with no opacity (a button that shows on hover) is not on screen.
            if alpha < INVISIBLE {
                continue;
            }
            let glyph = self
                .atlas
                .tiles
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .glyph_of
                .get(&tile.tile_id.0)
                .copied();
            frame
                .glyphs
                .push(glyph.and_then(|(font, id)| self.character(font, id, &mut fonts)));
            frame.marks.push(Mark {
                rect: self.rect(&bounds),
                mask: self.rect(&mask),
                order,
            });
        }
        // An icon is painted as a sprite too; a picture is a mark of its own.
        for sprite in scene
            .polychrome_sprites
            .iter()
            .filter(|sprite| sprite.opacity >= INVISIBLE)
        {
            frame.glyphs.push(None);
            frame.marks.push(Mark {
                rect: self.rect(&sprite.bounds),
                mask: self.rect(&sprite.content_mask.bounds),
                order: sprite.order,
            });
        }
        frame.covers = scene
            .quads
            .iter()
            .filter(|quad| {
                quad.background
                    .as_solid()
                    .is_some_and(|color| color.a >= 0.99)
            })
            .map(|quad| Cover {
                rect: self.rect(&quad.bounds),
                order: quad.order,
            })
            .collect();
        frame.fades = scene
            .quads
            .iter()
            .filter(|quad| quad.background.as_solid().is_none())
            .map(|quad| self.rect(&quad.bounds))
            .collect();
        frame.shells = scene
            .quads
            .iter()
            .filter(|quad| quad.background.as_solid().is_some())
            .filter(|quad| (quad.corner_radii.top_left.0 / self.scale - SHELL_RADIUS).abs() < 0.5)
            .map(|quad| self.rect(&quad.bounds))
            .filter(|shell| shell.w >= SHELL_MINIMUM && shell.h >= SHELL_MINIMUM)
            .collect();
        *self.frame.borrow_mut() = frame;
    }
}

impl PlatformHeadlessRenderer for Reader {
    fn render_scene_to_image(
        &mut self,
        scene: &Scene,
        _size: Size<DevicePixels>,
    ) -> gpui::Result<image::RgbaImage> {
        self.keep(scene);
        Ok(image::RgbaImage::new(1, 1))
    }

    fn render_scene(&mut self, scene: &Scene, _size: Size<DevicePixels>) -> gpui::Result<()> {
        self.keep(scene);
        Ok(())
    }

    fn sprite_atlas(&self) -> Arc<dyn PlatformAtlas> {
        self.atlas.clone()
    }
}
