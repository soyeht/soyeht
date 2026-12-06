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
    /// What the last session was made from, and the wake it was given.
    config: Option<SessionConfig>,
    wake: Option<Wake>,
}

struct FakeLoop(Rc<RefCell<Probe>>);

impl FakeLoop {
    fn start(&mut self, listens: bool) -> Result<(), String> {
        let mut probe = self.0.borrow_mut();
        if let Some(reason) = probe.refuse.clone() {
            return Err(reason);
        }
        probe.starts.push(listens);
        probe.phase = Some(VoiceTurnPhase::Waiting);
        Ok(())
    }
}

impl VoiceSession for FakeLoop {
    fn listen(&mut self) -> Result<(), String> {
        self.start(true)
    }
    fn speak_only(&mut self) -> Result<(), String> {
        self.start(false)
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
    talking_with(no_wake())
}

fn talking_with(wake: Wake) -> (Conversation, Rc<RefCell<Probe>>) {
    let probe = Rc::new(RefCell::new(Probe::default()));
    let made = Rc::clone(&probe);
    let factory: SessionFactory = Rc::new(move |config, wake| {
        let mut probe = made.borrow_mut();
        probe.made += 1;
        probe.config = Some(config.clone());
        probe.wake = Some(wake);
        drop(probe);
        Box::new(FakeLoop(Rc::clone(&made)))
    });
    (Conversation::new(Some(factory), wake, false), probe)
}

fn no_wake() -> Wake {
    std::sync::Arc::new(|| {})
}

/// What a session is made from when the avatar has no voice of its own.
static PLAIN: SessionConfig = SessionConfig {
    hearing_provider: None,
    language: None,
    voice_provider: None,
    voice: None,
};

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
        config: &PLAIN,
    }
}

/// Voice on, the pane read, and the loop started.
fn started(conversation: &mut Conversation, history: &[TranscriptMessage]) {
    assert_eq!(conversation.toggle_voice(), [Step::Follow(true)]);
    conversation.observe(look(history, None));
}

#[test]
fn a_conversation_with_no_voice_loop_works_and_says_nothing() {
    let mut conversation = Conversation::new(None, no_wake(), true);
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

#[test]
fn a_session_is_made_from_the_avatar_as_it_is_then_and_given_a_way_to_wake_the_window() {
    let woke = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counter = std::sync::Arc::clone(&woke);
    let (mut conversation, probe) = talking_with(std::sync::Arc::new(move || {
        counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }));
    let spoken = SessionConfig {
        hearing_provider: Some("apple".into()),
        language: Some("pt-BR".into()),
        voice_provider: Some("kokoro".into()),
        voice: Some("af_heart".into()),
    };
    let history: [TranscriptMessage; 0] = [];
    // The window says what the avatar is, then the person starts the voice.
    conversation.observe(Look {
        config: &spoken,
        ..look(&history, None)
    });
    conversation.toggle_voice();
    assert_eq!(probe.borrow().config.as_ref(), Some(&spoken));
    // The session's own thread asks for a look through the wake it was handed.
    let handed = probe.borrow().wake.clone().unwrap();
    std::thread::spawn(move || handed()).join().unwrap();
    assert_eq!(woke.load(std::sync::atomic::Ordering::SeqCst), 1);
}

#[test]
fn a_turn_the_engine_did_not_take_ends_the_wait_and_says_so() {
    let (mut conversation, probe) = talking();
    started(&mut conversation, &[]);
    conversation.turn_refused();
    assert_eq!(probe.borrow().ended, 1);
    assert_eq!(
        conversation.notice(),
        Some("The engine did not take your message.")
    );
}
