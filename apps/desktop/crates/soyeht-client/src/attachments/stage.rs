//! Turns picked, dropped and pasted content into attachment drafts.

use super::{
    Draft, Rejection, Source, classify, image_prep,
    image_prep::{Prepared, Refusal},
};
use soyeht_protocol::{PromptAttachmentKind, limits::PROMPT_ATTACHMENT_BYTES};
use std::{
    fs::File,
    io::{Read, Seek},
    path::Path,
};

/// A file picked or dropped. Images are always sent as prepared bytes; another file is linked in
/// place when the engine runs on this machine (`link_host_files`), else sent as bytes.
pub fn stage_path(path: &Path, link_host_files: bool) -> Result<Draft, Rejection> {
    let name = path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    );
    let unreadable = || Rejection::Unreadable { name: name.clone() };
    let metadata = std::fs::metadata(path).map_err(|_| unreadable())?;
    if metadata.is_dir() {
        return Err(Rejection::Folder { name });
    }
    // Never open a pipe, socket or device: check that it is a regular file first.
    if !metadata.is_file() {
        return Err(unreadable());
    }
    let size = usize::try_from(metadata.len()).unwrap_or(usize::MAX);
    if size == 0 {
        return Err(Rejection::Empty { name });
    }
    let mut file = File::open(path).map_err(|_| unreadable())?;
    let (mut kind, mime_type) = classify(&name);
    if kind == PromptAttachmentKind::Image {
        match image_prep::prepare_from_file(&mut file, size) {
            Ok(prepared) => return Ok(image_draft(prepared, Some(&name))),
            Err(Refusal::TooManyPixels) => return Err(Rejection::TooLarge { name }),
            Err(Refusal::NotDecodable) => {
                // A file named as an image that cannot be decoded goes as an ordinary file.
                kind = PromptAttachmentKind::File;
                file.rewind().map_err(|_| unreadable())?;
            }
        }
    }
    if link_host_files {
        let canonical = soyeht_platform::fs::canonicalize(path).map_err(|_| unreadable())?;
        if let Some(host_path) = canonical.to_str() {
            return Ok(Draft::new(
                kind,
                name,
                mime_type,
                size,
                Source::HostFile(host_path.to_owned()),
                None,
            ));
        }
    }
    if size > PROMPT_ATTACHMENT_BYTES {
        return Err(Rejection::TooLarge { name });
    }
    let data = bytes_within_limit(file, &name).map_err(|_| unreadable())??;
    if data.is_empty() {
        return Err(Rejection::Empty { name });
    }
    Ok(Draft::new(
        kind,
        name,
        mime_type,
        data.len(),
        Source::Bytes(data),
        None,
    ))
}

/// All of `source`, at most one byte more of it read than an attachment holds.
fn bytes_within_limit(
    source: impl Read,
    name: &str,
) -> std::io::Result<Result<Vec<u8>, Rejection>> {
    let limit = PROMPT_ATTACHMENT_BYTES as u64;
    let mut data = Vec::new();
    source.take(limit + 1).read_to_end(&mut data)?;
    Ok(if data.len() > PROMPT_ATTACHMENT_BYTES {
        Err(Rejection::TooLarge {
            name: name.to_owned(),
        })
    } else {
        Ok(data)
    })
}

fn image_draft(prepared: Prepared, name: Option<&str>) -> Draft {
    Draft::new(
        PromptAttachmentKind::Image,
        image_prep::image_file_name(name, prepared.mime_type),
        prepared.mime_type.to_owned(),
        prepared.bytes.len(),
        Source::Bytes(prepared.bytes),
        prepared.thumbnail,
    )
}

/// An image from the clipboard, prepared for the agent with a thumbnail.
pub fn stage_image(data: &[u8]) -> Result<Draft, Rejection> {
    let name = || image_prep::IMAGE_FALLBACK_NAME.to_owned();
    match image_prep::prepare(data) {
        Ok(prepared) => Ok(image_draft(prepared, None)),
        Err(Refusal::TooManyPixels) => Err(Rejection::TooLarge { name: name() }),
        Err(Refusal::NotDecodable) => Err(Rejection::Unreadable { name: name() }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn too_large(name: &str) -> Rejection {
        Rejection::TooLarge {
            name: name.to_owned(),
        }
    }

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let folder = std::env::temp_dir().join(format!("soyeht-{tag}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn no_more_than_an_attachment_holds_is_read_of_a_source_that_keeps_giving() {
        let whole = std::io::repeat(1).take(PROMPT_ATTACHMENT_BYTES as u64);
        let data = bytes_within_limit(whole, "a").unwrap().unwrap();
        assert_eq!(data.len(), PROMPT_ATTACHMENT_BYTES);
        let one_more = std::io::repeat(1).take(PROMPT_ATTACHMENT_BYTES as u64 + 1);
        assert_eq!(
            bytes_within_limit(one_more, "a").unwrap(),
            Err(too_large("a"))
        );
        let endless = std::io::repeat(1);
        assert_eq!(
            bytes_within_limit(endless, "a").unwrap(),
            Err(too_large("a"))
        );
    }

    /// A named pipe is not a regular file and is refused at once without opening it.
    #[cfg(unix)]
    #[test]
    fn a_named_pipe_is_refused_without_blocking() {
        let folder = temp_dir("pipe");
        let pipe = folder.join("grown");
        let made = std::process::Command::new("mkfifo").arg(&pipe).status();
        assert!(made.unwrap().success());
        assert_eq!(
            stage_path(&pipe, false),
            Err(Rejection::Unreadable {
                name: "grown".into()
            })
        );
        assert_eq!(
            stage_path(&pipe, true),
            Err(Rejection::Unreadable {
                name: "grown".into()
            })
        );
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn an_empty_file_is_refused_on_both_local_and_remote() {
        let folder = temp_dir("empty");
        let empty = folder.join("blank.txt");
        std::fs::write(&empty, b"").unwrap();
        for link in [true, false] {
            assert_eq!(
                stage_path(&empty, link),
                Err(Rejection::Empty {
                    name: "blank.txt".into()
                })
            );
        }
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn an_unreadable_file_is_refused_when_added_also_when_linked() {
        use std::os::unix::fs::PermissionsExt;
        let folder = temp_dir("unreadable");
        let secret = folder.join("secret.txt");
        std::fs::write(&secret, b"hi").unwrap();
        std::fs::set_permissions(&secret, std::fs::Permissions::from_mode(0o000)).unwrap();
        // Root can still read 0000 files; only assert when open actually fails.
        if File::open(&secret).is_err() {
            for link in [true, false] {
                assert_eq!(
                    stage_path(&secret, link),
                    Err(Rejection::Unreadable {
                        name: "secret.txt".into()
                    })
                );
            }
        }
        std::fs::set_permissions(&secret, std::fs::Permissions::from_mode(0o644)).unwrap();
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn an_image_over_the_byte_limit_is_downscaled_on_local_and_remote() {
        let folder = temp_dir("big-bmp");
        let bmp = folder.join("huge.bmp");
        // 2200 x 1800 x 3 = 11.88 MB uncompressed BMP (> 10 MB PROMPT_ATTACHMENT_BYTES).
        let pixels = image::RgbImage::from_fn(2_200, 1_800, |x, y| {
            image::Rgb([(x % 251) as u8, (y % 241) as u8, 128])
        });
        image::DynamicImage::ImageRgb8(pixels)
            .write_to(&mut File::create(&bmp).unwrap(), image::ImageFormat::Bmp)
            .unwrap();
        assert!(std::fs::metadata(&bmp).unwrap().len() as usize > PROMPT_ATTACHMENT_BYTES);
        for link in [true, false] {
            let draft = stage_path(&bmp, link).unwrap();
            assert_eq!(draft.kind, PromptAttachmentKind::Image);
            assert!(matches!(draft.source, Source::Bytes(_)));
            assert!(draft.byte_count <= PROMPT_ATTACHMENT_BYTES);
            assert!(draft.thumbnail.is_some());
        }
        std::fs::remove_dir_all(&folder).unwrap();
    }

    fn png_crc(bytes: &[u8]) -> u32 {
        let mut crc = 0xffff_ffffu32;
        for &byte in bytes {
            crc ^= u32::from(byte);
            for _ in 0..8 {
                crc = if crc & 1 != 0 {
                    (crc >> 1) ^ 0xedb8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }

    #[test]
    fn an_image_over_the_pixel_limit_is_refused_from_its_header() {
        let folder = temp_dir("huge-pixels");
        let path = folder.join("bomb.png");
        // Minimal PNG signature + valid IHDR chunk declaring 7_072 x 7_072 (> 50M) pixels.
        let mut png = Vec::from(&b"\x89PNG\r\n\x1a\n"[..]);
        png.extend_from_slice(&13u32.to_be_bytes());
        let mut ihdr = Vec::from(&b"IHDR"[..]);
        ihdr.extend_from_slice(&7_072u32.to_be_bytes());
        ihdr.extend_from_slice(&7_072u32.to_be_bytes());
        ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
        let crc = png_crc(&ihdr);
        png.extend_from_slice(&ihdr);
        png.extend_from_slice(&crc.to_be_bytes());
        // Empty IDAT chunk so the PNG header reader stops at image data.
        png.extend_from_slice(&0u32.to_be_bytes());
        png.extend_from_slice(b"IDAT");
        png.extend_from_slice(&png_crc(b"IDAT").to_be_bytes());
        std::fs::write(&path, &png).unwrap();
        for link in [true, false] {
            assert_eq!(stage_path(&path, link), Err(too_large("bomb.png")));
        }
        assert_eq!(stage_image(&png), Err(too_large("Pasted image")));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_picture_with_a_wrong_extension_uses_its_content_format() {
        let folder = temp_dir("wrong-ext");
        let rgb = image::RgbImage::from_pixel(16, 16, image::Rgb([10, 20, 30]));
        let image = image::DynamicImage::ImageRgb8(rgb);

        let fake_png_bmp = folder.join("actually_bmp.png");
        image
            .write_to(
                &mut File::create(&fake_png_bmp).unwrap(),
                image::ImageFormat::Bmp,
            )
            .unwrap();
        let draft = stage_path(&fake_png_bmp, false).unwrap();
        assert!(matches!(
            draft.mime_type.as_str(),
            "image/png" | "image/jpeg"
        ));
        let Source::Bytes(bytes) = &draft.source else {
            panic!("prepared image is bytes");
        };
        assert_ne!(
            image::guess_format(bytes).unwrap(),
            image::ImageFormat::Bmp,
            "non-inline BMP content must be re-encoded"
        );

        let fake_png_jpeg = folder.join("actually_jpeg.png");
        image
            .write_to(
                &mut File::create(&fake_png_jpeg).unwrap(),
                image::ImageFormat::Jpeg,
            )
            .unwrap();
        let draft = stage_path(&fake_png_jpeg, false).unwrap();
        assert_eq!(draft.mime_type, "image/jpeg");
        assert_eq!(draft.name, "actually_jpeg.jpeg");
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn undecodable_image_files_go_as_ordinary_files() {
        let folder = temp_dir("undecodable-images");
        let cases = [
            (
                "vector.svg",
                b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>".as_slice(),
            ),
            ("broken.png", b"not a png at all".as_slice()),
            ("photo.heic", b"ftypheic-not-decoded-here".as_slice()),
        ];
        for (name, bytes) in cases {
            let path = folder.join(name);
            std::fs::write(&path, bytes).unwrap();
            for link in [true, false] {
                let draft = stage_path(&path, link).unwrap();
                assert_eq!(draft.kind, PromptAttachmentKind::File, "{name} link={link}");
                assert_eq!(draft.name, name);
            }
        }
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_non_utf8_path_is_sent_as_bytes_even_when_linking_host_files() {
        use std::os::unix::ffi::OsStrExt;
        let folder = temp_dir("non-utf8");
        let path = folder.join(std::ffi::OsStr::from_bytes(b"note-\xff.txt"));
        // APFS on macOS refuses non-UTF-8 file names; assert where the disk allows them.
        if std::fs::write(&path, b"hello").is_ok() {
            let draft = stage_path(&path, true).unwrap();
            assert_eq!(draft.source, Source::Bytes(b"hello".to_vec()));
        }
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
