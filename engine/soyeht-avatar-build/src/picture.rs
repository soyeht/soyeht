//! Pictures and the small image operations the build needs, in plain Rust: a PNG in and out, an
//! 8-bit RGB picture, a float plane (a gray picture or a mask) and the blur, the resampling and the
//! sampling the compositing and the landmark crop use. Nothing here knows about faces.

use crate::error::{Error, Result};
use png::{ColorType, Decoder, Limits, Transformations};
use soyeht_protocol::limits;
use std::io::Cursor;

/// The largest side a source picture may have before it is made smaller: the library's own limit
/// (`avatarPictureDimension`), larger than the package's.
const MAX_INPUT_SIDE: u32 = limits::AVATAR_PICTURE_DIMENSION as u32;
/// The least opacity (of 255) a pixel may have: an image model's PNG often carries an alpha channel
/// of 253 or 254, which is not transparency; a pixel more see-through than this is.
const LEAST_OPAQUE: u8 = 224;
/// What the decoder may allocate for one picture (bytes).
const DECODE_BUDGET: usize = 128 * 1024 * 1024;

/// An 8-bit RGB picture. A picture that carries transparency is refused when it is read: a face
/// on a see-through background has no colour to draw there.
#[derive(Debug, Clone, PartialEq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    /// `width * height * 3` bytes, rows from the top.
    pub rgb: Vec<u8>,
}

impl Picture {
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            rgb: vec![0; width as usize * height as usize * 3],
        }
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        let unreadable = |_| Error::Picture("not a PNG that can be read");
        let mut decoder = Decoder::new_with_limits(
            Cursor::new(bytes),
            Limits {
                bytes: DECODE_BUDGET,
            },
        );
        decoder.set_transformations(Transformations::EXPAND | Transformations::STRIP_16);
        let mut reader = decoder.read_info().map_err(unreadable)?;
        let (width, height) = (reader.info().width, reader.info().height);
        if width == 0 || height == 0 || width > MAX_INPUT_SIDE || height > MAX_INPUT_SIDE {
            return Err(Error::Picture("empty or larger than the library takes"));
        }
        let size = reader
            .output_buffer_size()
            .ok_or(Error::Picture("larger than memory allows"))?;
        let mut buffer = vec![0; size];
        let frame = reader.next_frame(&mut buffer).map_err(unreadable)?;
        let channels = match frame.color_type {
            ColorType::Grayscale => 1,
            ColorType::GrayscaleAlpha => 2,
            ColorType::Rgb => 3,
            ColorType::Rgba => 4,
            ColorType::Indexed => {
                return Err(Error::Picture("an indexed picture was not expanded"));
            }
        };
        let mut picture = Picture::new(width, height);
        let mut out = picture.rgb.as_chunks_mut::<3>().0.iter_mut();
        for row in buffer.chunks(frame.line_size).take(height as usize) {
            for pixel in row.chunks_exact(channels).take(width as usize) {
                let (rgb, alpha) = match *pixel {
                    [gray] => ([gray; 3], 255),
                    [gray, alpha] => ([gray; 3], alpha),
                    [red, green, blue] => ([red, green, blue], 255),
                    [red, green, blue, alpha] => ([red, green, blue], alpha),
                    _ => return Err(Error::Picture("a pixel with an unexpected size")),
                };
                if alpha < LEAST_OPAQUE {
                    return Err(Error::Picture("transparent: flatten it onto a background"));
                }
                if let Some(slot) = out.next() {
                    slot.copy_from_slice(&rgb);
                }
            }
        }
        Ok(picture)
    }

    /// The picture as a PNG: 8-bit RGB, the compression a package wants (small, not slow).
    pub fn encode(&self) -> Result<Vec<u8>> {
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, self.width, self.height);
        encoder.set_color(ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Balanced);
        let failed = |_| Error::Picture("could not be written as a PNG");
        let mut writer = encoder.write_header().map_err(failed)?;
        writer.write_image_data(&self.rgb).map_err(failed)?;
        writer.finish().map_err(failed)?;
        Ok(bytes)
    }

    fn offset(&self, x: u32, y: u32) -> usize {
        (y as usize * self.width as usize + x as usize) * 3
    }

    pub fn pixel(&self, x: u32, y: u32) -> [u8; 3] {
        let at = self.offset(x, y);
        [self.rgb[at], self.rgb[at + 1], self.rgb[at + 2]]
    }

    pub fn set_pixel(&mut self, x: u32, y: u32, value: [u8; 3]) {
        let at = self.offset(x, y);
        self.rgb[at..at + 3].copy_from_slice(&value);
    }

    /// The rectangle `x, y, width, height`, which must lie inside the picture.
    pub fn crop(&self, rect: [u32; 4]) -> Result<Picture> {
        let [x, y, w, h] = rect;
        if w == 0 || h == 0 || x + w > self.width || y + h > self.height {
            return Err(Error::FaceNearEdge);
        }
        let mut out = Picture::new(w, h);
        for row in 0..h {
            let from = self.offset(x, y + row);
            let to = out.offset(0, row);
            out.rgb[to..to + w as usize * 3]
                .copy_from_slice(&self.rgb[from..from + w as usize * 3]);
        }
        Ok(out)
    }

    /// The picture made smaller to `width` by `height` pixels: each pixel is the average of the
    /// box it covers in this one (no pixel is skipped, so a thin line survives).
    pub fn shrink(&self, width: u32, height: u32) -> Picture {
        let mut out = Picture::new(width, height);
        let (sx, sy) = (
            f64::from(self.width) / f64::from(width),
            f64::from(self.height) / f64::from(height),
        );
        for y in 0..height {
            let (y0, y1) = (f64::from(y) * sy, f64::from(y + 1) * sy);
            for x in 0..width {
                let (x0, x1) = (f64::from(x) * sx, f64::from(x + 1) * sx);
                let mut sum = [0.0f64; 3];
                let mut weight = 0.0;
                for yy in (y0.floor() as u32)..(y1.ceil() as u32).min(self.height) {
                    let wy = (f64::from(yy + 1).min(y1) - f64::from(yy).max(y0)).max(0.0);
                    for xx in (x0.floor() as u32)..(x1.ceil() as u32).min(self.width) {
                        let w = wy * (f64::from(xx + 1).min(x1) - f64::from(xx).max(x0)).max(0.0);
                        let p = self.pixel(xx, yy);
                        for c in 0..3 {
                            sum[c] += w * f64::from(p[c]);
                        }
                        weight += w;
                    }
                }
                if weight > 0.0 {
                    out.set_pixel(
                        x,
                        y,
                        sum.map(|v| (v / weight).round().clamp(0.0, 255.0) as u8),
                    );
                }
            }
        }
        out
    }

    /// The picture as a gray plane (the weights of the usual luma).
    pub fn gray(&self) -> Plane {
        let v = self
            .rgb
            .as_chunks::<3>()
            .0
            .iter()
            .map(|p| 0.299 * f32::from(p[0]) + 0.587 * f32::from(p[1]) + 0.114 * f32::from(p[2]))
            .collect();
        Plane {
            width: self.width as usize,
            height: self.height as usize,
            v,
        }
    }

    /// The colour at a real position, by bilinear sampling, with the edge repeated outside.
    pub fn sample(&self, x: f64, y: f64) -> [f64; 3] {
        let (w, h) = (self.width as usize, self.height as usize);
        let (fx, fy) = (x.clamp(0.0, (w - 1) as f64), y.clamp(0.0, (h - 1) as f64));
        let (x0, y0) = (fx.floor() as usize, fy.floor() as usize);
        let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
        let (tx, ty) = (fx - x0 as f64, fy - y0 as f64);
        let at = |xx: usize, yy: usize, c: usize| f64::from(self.rgb[(yy * w + xx) * 3 + c]);
        [0, 1, 2].map(|c| {
            let top = at(x0, y0, c) * (1.0 - tx) + at(x1, y0, c) * tx;
            let bottom = at(x0, y1, c) * (1.0 - tx) + at(x1, y1, c) * tx;
            top * (1.0 - ty) + bottom * ty
        })
    }
}

/// A plane of floats: a gray picture, a mask, a gradient.
#[derive(Debug, Clone, PartialEq)]
pub struct Plane {
    pub width: usize,
    pub height: usize,
    pub v: Vec<f32>,
}

impl Plane {
    pub fn zeros(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            v: vec![0.0; width * height],
        }
    }

    pub fn at(&self, x: usize, y: usize) -> f32 {
        self.v[y * self.width + x]
    }

    /// The value at a real position, bilinear, edge repeated.
    pub fn sample(&self, x: f64, y: f64) -> f32 {
        let (fx, fy) = (
            x.clamp(0.0, (self.width - 1) as f64),
            y.clamp(0.0, (self.height - 1) as f64),
        );
        let (x0, y0) = (fx.floor() as usize, fy.floor() as usize);
        let (x1, y1) = ((x0 + 1).min(self.width - 1), (y0 + 1).min(self.height - 1));
        let (tx, ty) = ((fx - x0 as f64) as f32, (fy - y0 as f64) as f32);
        let top = self.at(x0, y0) * (1.0 - tx) + self.at(x1, y0) * tx;
        let bottom = self.at(x0, y1) * (1.0 - tx) + self.at(x1, y1) * tx;
        top * (1.0 - ty) + bottom * ty
    }

    /// A Gaussian blur of standard deviation `sigma`, the edge mirrored.
    pub fn blur(&self, sigma: f64) -> Plane {
        if sigma <= 0.0 {
            return self.clone();
        }
        let radius = (sigma * 4.0).ceil() as isize;
        let mut kernel: Vec<f32> = (-radius..=radius)
            .map(|k| (-(k * k) as f64 / (2.0 * sigma * sigma)).exp() as f32)
            .collect();
        let total: f32 = kernel.iter().sum();
        kernel.iter_mut().for_each(|k| *k /= total);
        let mirror = |i: isize, n: usize| -> usize {
            let n = n as isize;
            let mut i = i;
            if n == 1 {
                return 0;
            }
            while i < 0 || i >= n {
                i = if i < 0 { -i } else { 2 * (n - 1) - i };
            }
            i as usize
        };
        let mut across = Plane::zeros(self.width, self.height);
        for y in 0..self.height {
            for x in 0..self.width {
                let mut sum = 0.0;
                for (k, weight) in kernel.iter().enumerate() {
                    let xx = mirror(x as isize + k as isize - radius, self.width);
                    sum += weight * self.v[y * self.width + xx];
                }
                across.v[y * self.width + x] = sum;
            }
        }
        let mut down = Plane::zeros(self.width, self.height);
        for y in 0..self.height {
            for x in 0..self.width {
                let mut sum = 0.0;
                for (k, weight) in kernel.iter().enumerate() {
                    let yy = mirror(y as isize + k as isize - radius, self.height);
                    sum += weight * across.v[yy * self.width + x];
                }
                down.v[y * self.width + x] = sum;
            }
        }
        down
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rgba(width: u32, height: u32, alpha: u8) -> Vec<u8> {
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, width, height);
        encoder.set_color(ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        let data: Vec<u8> = (0..width * height)
            .flat_map(|i| [(i % 251) as u8, 7, 9, alpha])
            .collect();
        writer.write_image_data(&data).unwrap();
        writer.finish().unwrap();
        bytes
    }

    #[test]
    fn a_picture_survives_a_round_trip_and_a_model_s_almost_opaque_alpha_is_not_transparency() {
        let one = Picture::decode(&rgba(40, 30, 254)).unwrap();
        assert_eq!((one.width, one.height), (40, 30));
        assert_eq!(Picture::decode(&one.encode().unwrap()).unwrap(), one);
        assert!(matches!(
            Picture::decode(&rgba(40, 30, 100)),
            Err(Error::Picture(reason)) if reason.starts_with("transparent")
        ));
        assert!(matches!(
            Picture::decode(b"not a png"),
            Err(Error::Picture(_))
        ));
    }

    #[test]
    fn shrinking_averages_the_pixels_a_new_pixel_covers() {
        let mut picture = Picture::new(4, 2);
        for x in 0..4 {
            picture.set_pixel(x, 0, [(x * 60) as u8, 0, 0]);
            picture.set_pixel(x, 1, [(x * 60) as u8, 100, 200]);
        }
        let small = picture.shrink(2, 1);
        assert_eq!(small.pixel(0, 0), [30, 50, 100]);
        assert_eq!(small.pixel(1, 0), [150, 50, 100]);
    }

    #[test]
    fn a_blur_keeps_the_mean_and_a_crop_must_lie_inside() {
        let mut plane = Plane::zeros(31, 31);
        plane.v[15 * 31 + 15] = 81.0;
        let soft = plane.blur(1.5);
        let total: f32 = soft.v.iter().sum();
        assert!((total - 81.0).abs() < 0.5, "{total}");
        assert!(soft.at(15, 15) < 81.0 && soft.at(15, 15) > soft.at(0, 0));
        let picture = Picture::new(10, 10);
        assert!(picture.crop([2, 2, 8, 8]).is_ok());
        assert!(picture.crop([2, 2, 9, 8]).is_err());
    }
}
