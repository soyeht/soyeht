//! Reading a PNG into 8-bit RGBA: the one decoder the programs that look at a person's pictures
//! share (the frame check of `soyeht-image` and the avatar build). The caller gives the longest
//! side it takes, so each keeps its own limit and none has a decoder of its own.

use png::{ColorType, Decoder, Limits, Transformations};
use std::io::{BufRead, Seek};

/// What the decoder may allocate for one picture, in bytes.
const DECODE_BUDGET: usize = 128 * 1024 * 1024;

/// A picture as 8-bit RGBA, rows from the top.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rgba {
    pub width: u32,
    pub height: u32,
    /// `width * height * 4` bytes.
    pub pixels: Vec<u8>,
}

/// Why a picture was not read: a fixed phrase, never a path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecodeError {
    /// Not a PNG that the decoder reads, or one that needs more memory than it may take.
    Unreadable,
    /// Empty, or a side over the limit the caller gave.
    Size,
}

/// Decodes the PNG in `source`, whose sides must each be at most `max_side`. A 16-bit or palette
/// picture is expanded to 8 bits; a gray one is made RGB; a picture with no alpha is opaque.
pub fn decode_png(source: impl BufRead + Seek, max_side: u32) -> Result<Rgba, DecodeError> {
    let mut decoder = Decoder::new_with_limits(
        source,
        Limits {
            bytes: DECODE_BUDGET,
        },
    );
    decoder.set_transformations(Transformations::EXPAND | Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(|_| DecodeError::Unreadable)?;
    let (width, height) = (reader.info().width, reader.info().height);
    if width == 0 || height == 0 || width > max_side || height > max_side {
        return Err(DecodeError::Size);
    }
    let Some(size) = reader.output_buffer_size() else {
        return Err(DecodeError::Unreadable);
    };
    let mut buffer = vec![0u8; size];
    let frame = reader
        .next_frame(&mut buffer)
        .map_err(|_| DecodeError::Unreadable)?;
    let channels = frame.color_type.samples();
    let mut pixels = Vec::with_capacity(width as usize * height as usize * 4);
    for row in buffer.chunks(frame.line_size).take(height as usize) {
        for pixel in row.chunks_exact(channels).take(width as usize) {
            pixels.extend_from_slice(&match (frame.color_type, pixel) {
                (ColorType::Grayscale, [gray]) => [*gray, *gray, *gray, u8::MAX],
                (ColorType::GrayscaleAlpha, [gray, alpha]) => [*gray, *gray, *gray, *alpha],
                (ColorType::Rgb, [red, green, blue]) => [*red, *green, *blue, u8::MAX],
                (ColorType::Rgba, [red, green, blue, alpha]) => [*red, *green, *blue, *alpha],
                _ => return Err(DecodeError::Unreadable),
            });
        }
    }
    Ok(Rgba {
        width,
        height,
        pixels,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn encode(
        width: u32,
        height: u32,
        color: ColorType,
        depth: png::BitDepth,
        data: &[u8],
        palette: Option<&[u8]>,
    ) -> Vec<u8> {
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, width, height);
        encoder.set_color(color);
        encoder.set_depth(depth);
        if let Some(palette) = palette {
            encoder.set_palette(palette.to_vec());
        }
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(data).unwrap();
        writer.finish().unwrap();
        bytes
    }

    #[test]
    fn every_kind_of_png_comes_out_as_8_bit_rgba() {
        let rgb = encode(
            2,
            1,
            ColorType::Rgb,
            png::BitDepth::Eight,
            &[1, 2, 3, 4, 5, 6],
            None,
        );
        let one = decode_png(Cursor::new(rgb), 8).unwrap();
        assert_eq!(one.pixels, [1, 2, 3, 255, 4, 5, 6, 255]);
        // 16 bits a sample keep the high byte.
        let deep = encode(
            1,
            1,
            ColorType::Rgba,
            png::BitDepth::Sixteen,
            &[200, 9, 100, 9, 50, 9, 10, 9],
            None,
        );
        assert_eq!(
            decode_png(Cursor::new(deep), 8).unwrap().pixels,
            [200, 100, 50, 10]
        );
        let gray = encode(
            1,
            1,
            ColorType::GrayscaleAlpha,
            png::BitDepth::Eight,
            &[7, 8],
            None,
        );
        assert_eq!(
            decode_png(Cursor::new(gray), 8).unwrap().pixels,
            [7, 7, 7, 8]
        );
        // A palette picture is expanded through its palette.
        let indexed = encode(
            2,
            1,
            ColorType::Indexed,
            png::BitDepth::Eight,
            &[1, 0],
            Some(&[10, 20, 30, 40, 50, 60]),
        );
        assert_eq!(
            decode_png(Cursor::new(indexed), 8).unwrap().pixels,
            [40, 50, 60, 255, 10, 20, 30, 255]
        );
    }

    #[test]
    fn a_side_over_the_limit_and_bytes_that_are_not_a_png_are_refused() {
        let wide = encode(
            9,
            1,
            ColorType::Grayscale,
            png::BitDepth::Eight,
            &[0; 9],
            None,
        );
        assert_eq!(
            decode_png(Cursor::new(wide.clone()), 8),
            Err(DecodeError::Size)
        );
        assert!(decode_png(Cursor::new(wide), 9).is_ok());
        assert_eq!(
            decode_png(Cursor::new(b"not a png".to_vec()), 8),
            Err(DecodeError::Unreadable)
        );
    }
}
