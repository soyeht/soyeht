use super::*;
use soyeht_protocol::{AttachmentRef, attachment::attachment_frames};

/// The identifier of a new avatar, made from an uploaded picture.
pub fn create_avatar(client: &mut Client) -> Value {
    // What the avatar library checks of a picture: a PNG header with its size.
    let mut picture = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR".to_vec();
    picture.extend_from_slice(&64_u32.to_be_bytes());
    picture.extend_from_slice(&48_u32.to_be_bytes());
    picture.extend_from_slice(&[1; 16]);
    let reference = AttachmentRef {
        attachment_id: Uuid::new_v4().to_string(),
        mime_type: "image/png".into(),
        name: "face.png".into(),
        bytes: picture.len().to_string(),
    };
    for frame in attachment_frames(&reference, &picture).unwrap() {
        frame.write_to(&mut client.socket).unwrap();
    }
    client.call(
        "avatar.create",
        json!({"name":"Sabio","kind":"uploaded","picture":reference,"idempotencyKey":"avatar"}),
    )["avatar"]["avatarId"]
        .clone()
}
