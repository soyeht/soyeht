use super::*;
use soyeht_protocol::{PromptAttachmentKind, PromptOrigin, PromptStatus};

fn waiting(text: &str, files: &[&str]) -> PromptItem {
    let described = |name: &&str| PromptAttachment {
        kind: PromptAttachmentKind::File,
        name: (*name).into(),
        mime_type: "text/plain".into(),
        bytes: "12".into(),
        attachment_id: None,
        data: None,
        path: None,
        thumbnail: None,
    };
    PromptItem {
        prompt_id: "of-the-source".into(),
        text: text.into(),
        origin: PromptOrigin::Human,
        status: PromptStatus::Queued,
        queued_at: "2026-01-01T00:00:00Z".into(),
        generation: None,
        attachments: (!files.is_empty()).then(|| files.iter().map(described).collect()),
        agent_message: None,
    }
}

#[test]
fn a_prompt_that_waited_says_which_of_its_files_did_not_move() {
    let long = "x".repeat(limits::PROMPT_BYTES);
    let mut document = Document {
        version: TRANSCRIPT_VERSION,
        messages: Vec::new(),
        queue: vec![
            waiting("Check these", &["shot.png", "two\nlines.md"]),
            waiting("No files", &[]),
            waiting(&long, &["shot.png"]),
        ],
    };
    let mut state = crate::agents::state::tests::state();

    hold_queue(&mut state, &mut document, "2026-01-01T00:00:01Z").unwrap();

    let texts: Vec<&str> = state.queue.iter().map(|prompt| &*prompt.text).collect();
    let noted = "Check these\n\n(Attached files that did not move: shot.png, two lines.md)";
    assert_eq!(texts, [noted, "No files", &long]);
    assert!(
        state
            .queue
            .iter()
            .all(|prompt| prompt.attachments.is_none())
    );
    assert!(state.queue_paused);
}
