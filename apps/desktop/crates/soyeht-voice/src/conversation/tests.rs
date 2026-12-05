use super::*;
use serde_json::json;
use std::{cell::RefCell, rc::Rc};

/// What a test sees of the loop the conversation made, and drives.
#[derive(Default)]
struct Probe {
    starts: Vec<bool>,
    stops: usize,
    replies: Vec<(String, bool, String)>,
    ended: usize,
    interrupts: usize,
    phase: Option<VoiceTurnPhase>,
    failure: Option<String>,
    refuse: Option<String>,
    outputs: Vec<LoopOutput>,
    made: usize,
}

struct FakeLoop(Rc<RefCell<Probe>>);

impl VoiceLoop for FakeLoop {
    fn start(&mut self, listens: bool) -> Result<(), String> {
        let mut probe = self.0.borrow_mut();
        if let Some(reason) = probe.refuse.clone() {
            return Err(reason);
        }
        probe.starts.push(listens);
        probe.phase = Some(VoiceTurnPhase::Waiting);
        Ok(())
    }
    fn stop(&mut self) {
        let mut probe = self.0.borrow_mut();
        probe.stops += 1;
        probe.phase = None;
    }
    fn reply_updated(&mut self, markdown: &str, is_final: bool, id: &str) {
        self.0
            .borrow_mut()
            .replies
            .push((markdown.to_owned(), is_final, id.to_owned()));
    }
    fn reply_ended(&mut self) {
        self.0.borrow_mut().ended += 1;
    }
    fn interrupt(&mut self) {
        self.0.borrow_mut().interrupts += 1;
    }
    fn phase(&self) -> VoiceTurnPhase {
        self.0.borrow().phase.unwrap_or(VoiceTurnPhase::Off)
    }
    fn failure(&self) -> Option<String> {
        self.0.borrow().failure.clone()
    }
    fn heard(&self) -> Option<StageVoice> {
        None
    }
    fn poll(&mut self) -> Vec<LoopOutput> {
        std::mem::take(&mut self.0.borrow_mut().outputs)
    }
}

fn talking() -> (Conversation, Rc<RefCell<Probe>>) {
    let probe = Rc::new(RefCell::new(Probe::default()));
    let made = Rc::clone(&probe);
    let factory: VoiceFactory = std::rc::Rc::new(move || {
        made.borrow_mut().made += 1;
        Box::new(FakeLoop(Rc::clone(&made)))
    });
    (Conversation::new(Some(factory), false), probe)
}

fn reply(id: &str, text: &str, complete: bool) -> TranscriptMessage {
    serde_json::from_value(json!({"localId": id, "generation": 1, "seq": "1",
        "role": "assistant", "kind": "message", "text": text, "complete": complete}))
    .unwrap()
}

fn look<'a>(messages: &'a [TranscriptMessage], active: Option<&'a str>) -> Look<'a> {
    Look {
        messages,
        current: true,
        active_prompt: active,
    }
}

/// Voice on, the pane read, and the loop started.
fn started(conversation: &mut Conversation, history: &[TranscriptMessage]) {
    assert_eq!(conversation.toggle_voice(), [Step::Follow(true)]);
    conversation.observe(look(history, None));
}

#[test]
fn a_conversation_with_no_voice_loop_works_and_says_nothing() {
    let mut conversation = Conversation::new(None, true);
    assert!(!conversation.can_talk());
    assert!(conversation.toggle_voice().is_empty());
    assert!(conversation.set_speak_replies(true).is_empty());
    assert!(conversation.set_stage_shown(true).is_empty());
    assert!(!conversation.voice_on());
    // The agent works: the face thinks, and nothing is followed or sent.
    let history = [reply("old", "Before.", true)];
    assert!(conversation.observe(look(&history, None)).is_empty());
    assert!(conversation.observe(look(&history, Some("p1"))).is_empty());
    assert_eq!(conversation.face(), Face::Thinking);
    conversation.observe(look(&history, None));
    assert_eq!(conversation.face(), Face::Idle);
    assert_eq!(conversation.heard(), None);
}

#[test]
fn voice_on_follows_the_pane_and_starts_the_loop_only_after_the_pane_was_read() {
    let (mut conversation, probe) = talking();
    assert_eq!(conversation.toggle_voice(), [Step::Follow(true)]);
    assert!(probe.borrow().starts.is_empty());
    // The pane's newest page has not been read yet: nothing is history yet, nothing starts.
    let history = [reply("old", "A reply from last week.", true)];
    conversation.observe(Look {
        current: false,
        ..look(&history, None)
    });
    assert!(probe.borrow().starts.is_empty());
    conversation.observe(look(&history, None));
    assert_eq!(probe.borrow().starts, [true]);
    assert!(conversation.voice_on());

    // The old reply is history; a new one is spoken, growing.
    let messages = [
        history[0].clone(),
        reply("m1", "Hello there, friend.", false),
    ];
    conversation.observe(look(&messages, Some("p1")));
    assert_eq!(
        probe.borrow().replies,
        [("Hello there, friend.".to_owned(), false, "m1".to_owned())]
    );
}

#[test]
fn a_turn_goes_out_as_a_prompt_and_says_how_much_of_the_reply_was_heard() {
    let (mut conversation, probe) = talking();
    started(&mut conversation, &[]);
    probe.borrow_mut().outputs = vec![
        LoopOutput::Turn {
            text: "no, the other".into(),
            heard: Some("I'd pick".into()),
        },
        LoopOutput::Turn {
            text: "ok".into(),
            heard: None,
        },
    ];
    let steps = conversation.observe(look(&[], None));
    assert_eq!(
        steps,
        [
            Step::Send(
                "(I spoke over your last reply. I heard only: \"I'd pick\")\nno, the other".into()
            ),
            Step::Send("ok".into()),
        ]
    );
}

#[test]
fn a_reply_that_is_cancelled_cancels_the_turn_and_no_late_word_of_it_is_spoken() {
    let (mut conversation, probe) = talking();
    started(&mut conversation, &[]);
    let first = [reply("m1", "The first words are these.", false)];
    conversation.observe(look(&first, Some("p1")));
    assert_eq!(probe.borrow().replies.len(), 1);

    probe.borrow_mut().outputs = vec![LoopOutput::CancelReply];
    assert_eq!(
        conversation.observe(look(&first, Some("p1"))),
        [Step::Cancel]
    );
    let late = [
        reply("m1", "The first words are these. And a late one.", false),
        reply("m2", "Another message of the cancelled turn.", false),
    ];
    conversation.observe(look(&late, Some("p1")));
    assert_eq!(probe.borrow().replies.len(), 1);
    // The agent leaves the cancelled turn: the next one is spoken.
    let next = [
        late[0].clone(),
        late[1].clone(),
        reply("m3", "The next answer.", true),
    ];
    conversation.observe(look(&next, Some("p2")));
    assert_eq!(probe.borrow().replies.last().unwrap().2, "m3");
}

#[test]
fn reading_aloud_with_voice_off_opens_no_microphone_and_is_muted_while_the_stage_is_hidden() {
    let (mut conversation, probe) = talking();
    // The preference is on but the stage is not shown: nothing starts.
    assert!(conversation.set_speak_replies(true).is_empty());
    assert_eq!(conversation.set_stage_shown(true), [Step::Follow(true)]);
    conversation.observe(look(&[], None));
    assert_eq!(probe.borrow().starts, [false]);
    assert_eq!(conversation.set_stage_shown(false), [Step::Follow(false)]);
    assert_eq!(probe.borrow().stops, 1);
    // A loop is made each time it starts.
    conversation.set_stage_shown(true);
    assert_eq!(probe.borrow().made, 2);
}

#[test]
fn the_face_listens_only_while_the_microphone_is_open_and_thinks_while_the_agent_works() {
    let (mut conversation, probe) = talking();
    started(&mut conversation, &[]);
    assert_eq!(conversation.face(), Face::Listening);
    conversation.observe(look(&[], Some("p1")));
    assert_eq!(conversation.face(), Face::Thinking);
    probe.borrow_mut().phase = Some(VoiceTurnPhase::Playing);
    conversation.observe(look(&[], Some("p1")));
    assert_eq!(conversation.face(), Face::Speaking);
    // A turn that ends with nothing to say ends the wait.
    conversation.observe(look(&[], None));
    assert_eq!(probe.borrow().ended, 1);
}

#[test]
fn a_loop_that_cannot_start_or_ends_by_itself_leaves_the_voice_off_with_the_reason() {
    let (mut conversation, probe) = talking();
    probe.borrow_mut().refuse = Some("There is no microphone to listen with.".into());
    conversation.toggle_voice();
    let steps = conversation.observe(look(&[], None));
    assert_eq!(steps, [Step::Follow(false)]);
    assert!(!conversation.voice_on());
    assert_eq!(
        conversation.notice(),
        Some("There is no microphone to listen with.")
    );

    // A device removed under a running loop.
    probe.borrow_mut().refuse = None;
    started(&mut conversation, &[]);
    assert!(conversation.voice_on());
    {
        let mut probe = probe.borrow_mut();
        probe.phase = None;
        probe.failure = Some("The audio device was removed.".into());
    }
    let steps = conversation.observe(look(&[], None));
    assert_eq!(steps, [Step::Follow(false)]);
    assert!(!conversation.voice_on());
    assert_eq!(conversation.notice(), Some("The audio device was removed."));
}

#[test]
fn a_pane_that_closes_stops_its_voice_and_a_click_interrupts_it() {
    let (mut conversation, probe) = talking();
    started(&mut conversation, &[]);
    conversation.interrupt();
    assert_eq!(probe.borrow().interrupts, 1);
    drop(conversation);
    assert_eq!(probe.borrow().stops, 1);
}
