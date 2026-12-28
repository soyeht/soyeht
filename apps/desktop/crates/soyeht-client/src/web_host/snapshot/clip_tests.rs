use super::*;
use soyeht_protocol::WebRect;

#[test]
fn multibyte_node_fields_are_clipped_in_bytes_and_set_truncated() {
    let wide = |limit: usize| "あ".repeat(limit / 2);
    let node = WebSnapshotNode {
        r#ref: "e1".into(),
        role: wide(limits::WEB_TOKEN_BYTES),
        name: wide(limits::WEB_LABEL_BYTES),
        state: wide(limits::WEB_LABEL_BYTES),
        value: Some(wide(limits::WEB_FIELD_BYTES)),
        rect: WebRect {
            x: 0,
            y: 0,
            width: 10,
            height: 10,
        },
        parent_ref: None,
    };
    let (nodes, truncated) = bounded(Capture {
        nodes: vec![node],
        truncated: false,
    });
    assert!(truncated);
    assert_eq!(nodes.len(), 1);
    assert!(nodes[0].role.len() <= limits::WEB_TOKEN_BYTES);
    assert!(nodes[0].name.len() <= limits::WEB_LABEL_BYTES);
    assert!(nodes[0].state.len() <= limits::WEB_LABEL_BYTES);
    assert!(nodes[0].value.as_deref().unwrap().len() <= limits::WEB_FIELD_BYTES);
}
