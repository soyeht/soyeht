use super::*;

#[test]
fn shortening_a_links_text_sets_truncated() {
    let mut accumulator = Accumulator::default();
    let long = WebReadLink {
        text: "あ".repeat(limits::WEB_TOKEN_BYTES),
        href: "https://example.test/".into(),
    };
    accumulator.add(&[], &[long]);
    assert_eq!(accumulator.links().len(), 1);
    assert!(accumulator.links()[0].text.len() <= limits::WEB_TOKEN_BYTES);
    assert!(accumulator.truncated());
}
