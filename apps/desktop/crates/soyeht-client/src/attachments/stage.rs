//! Turns picked, dropped and pasted content into attachment drafts.

use super::{Draft, Rejection, Source, classify, image_prep, image_prep::Prepared};
use soyeht_protocol::{PromptAttachmentKind, limits::PROMPT_ATTACHMENT_BYTES};
use std::{fs::File, io::Read, path::Path};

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
    let size = usize::try_from(metadata.len()).unwrap_or(usize::MAX);
    let (kind, mime_type) = classify(&name);
    if kind == PromptAttachmentKind::Image
        && size <= PROMPT_ATTACHMENT_BYTES
        && let Ok(data) = read_within_limit(path, &name)
        && let Some(draft) = stage_image(&data, &mime_type, Some(&name))
    {
        return Ok(draft);
    }
    if link_host_files {
        let canonical = soyeht_platform::fs::canonicalize(path).map_err(|_| unreadable())?;
        return Ok(Draft::new(
            kind,
            name,
            mime_type,
            size,
            Source::HostFile(canonical.to_string_lossy().into_owned()),
            None,
        ));
    }
    if size > PROMPT_ATTACHMENT_BYTES {
        return Err(Rejection::TooLarge { name });
    }
    let data = read_within_limit(path, &name)?;
    Ok(Draft::new(
        kind,
        name,
        mime_type,
        data.len(),
        Source::Bytes(data),
        None,
    ))
}

/// The bytes of the file at `path`, refused when there are more than an attachment holds: a file
/// that grew after its size was read is not read past the limit.
fn read_within_limit(path: &Path, name: &str) -> Result<Vec<u8>, Rejection> {
    let unreadable = |_| Rejection::Unreadable {
        name: name.to_owned(),
    };
    let file = File::open(path).map_err(unreadable)?;
    bytes_within_limit(file, name).map_err(unreadable)?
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

/// An image from the clipboard, a drop or the photo library, prepared for the agent with a
/// thumbnail. `None` when the bytes are not a readable image.
pub fn stage_image(data: &[u8], mime_type: &str, name: Option<&str>) -> Option<Draft> {
    let Prepared {
        bytes,
        mime_type,
        thumbnail,
    } = image_prep::prepare(data, mime_type)?;
    Some(Draft::new(
        PromptAttachmentKind::Image,
        image_prep::image_file_name(name, mime_type),
        mime_type.to_owned(),
        bytes.len(),
        Source::Bytes(bytes),
        thumbnail,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn too_large(name: &str) -> Rejection {
        Rejection::TooLarge {
            name: name.to_owned(),
        }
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

    /// A named pipe says it holds nothing and gives what is written to it, as a file that grows
    /// after its size was read does.
    #[cfg(unix)]
    #[test]
    fn a_file_that_gives_more_than_its_size_said_is_refused() {
        use std::io::Write;
        let folder = std::env::temp_dir().join(format!("soyeht-grown-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let pipe = folder.join("grown");
        let made = std::process::Command::new("mkfifo").arg(&pipe).status();
        assert!(made.unwrap().success());
        let into = pipe.clone();
        let writer = std::thread::spawn(move || {
            let mut pipe = File::options().write(true).open(into).unwrap();
            // The reader closes at the limit, and the rest has nowhere to go.
            let _ = pipe.write_all(&vec![1; PROMPT_ATTACHMENT_BYTES + 2]);
        });
        let grown = stage_path(&pipe, false);
        writer.join().unwrap();
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(grown, Err(too_large("grown")));
    }
}
