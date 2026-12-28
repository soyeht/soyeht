use super::*;

#[test]
fn unreported_cuts_long_title_at_char_boundary_and_remembers_it() {
    let state = PageState {
        url: "https://example.com/".into(),
        title: "é".repeat(limits::WEB_TITLE_BYTES),
        loading: false,
        ..PageState::default()
    };
    let (_, url, title) =
        unreported_from(&state, 1, &(String::new(), String::new())).expect("fits after cut");
    assert_eq!(title.len(), limits::WEB_TITLE_BYTES);
    assert_eq!(unreported_from(&state, 1, &(url, title)), None);
}

#[test]
fn unreported_skips_oversized_url_quietly_and_reports_the_next_valid_one() {
    let prev = ("https://example.com/".into(), "Example".into());
    let oversized = PageState {
        url: format!(
            "https://signin.test/?s={}",
            "a".repeat(limits::WEB_FIELD_BYTES)
        ),
        title: "Sign in".into(),
        loading: false,
        ..PageState::default()
    };
    assert_eq!(unreported_from(&oversized, 2, &prev), None);
    let next = PageState {
        url: "https://app.example.com/home".into(),
        title: "Home".into(),
        loading: false,
        ..PageState::default()
    };
    assert_eq!(
        unreported_from(&next, 3, &prev),
        Some((3, "https://app.example.com/home".into(), "Home".into()))
    );
}
