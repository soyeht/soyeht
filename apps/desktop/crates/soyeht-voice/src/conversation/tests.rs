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
    help: Option<Help>,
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
    fn help(&self) -> Option<Help> {
        self.0.borrow().help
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

/// A reply of the agent. Its place in the transcript follows its name: `old` first, then `m1`, `m2`.
fn reply(id: &str, text: &str, complete: bool) -> TranscriptMessage {
    let seq = id
        .trim_start_matches(char::is_alphabetic)
        .parse::<u64>()
        .map_or(1, |number| number + 1);
    serde_json::from_value(
        json!({"localId": id, "generation": 1, "seq": seq.to_string(),
        "role": "assistant", "kind": "message", "text": text, "complete": complete}),
    )
    .unwrap()
}

fn look<'a>(messages: &'a [TranscriptMessage], active: Option<&'a str>) -> Look<'a> {
    Look {
        messages,
        current: true,
        epoch: 0,
        active_prompt: active,
        queue: &[],
        config: &PLAIN,
    }
}

/// What the window sees of a pane it has just begun to follow: its view is new and has read
/// nothing, so it is not current, whatever it holds.
fn unread<'a>(messages: &'a [TranscriptMessage], active: Option<&'a str>) -> Look<'a> {
    Look {
        current: false,
        ..look(messages, active)
    }
}

/// Voice on, in the window's order: the person presses the button, the window follows the pane
/// (its view is not current until the newest page lands), the page lands, and the loop starts.
fn started(conversation: &mut Conversation, history: &[TranscriptMessage]) {
    assert_eq!(conversation.toggle_voice(), [Step::Follow(true)]);
    conversation.observe(unread(&[], None));
    conversation.observe(look(history, None));
}

/// A conversation by voice, started on an empty pane, and the loop it made.
fn talking_started() -> (Conversation, Rc<RefCell<Probe>>) {
    let (mut conversation, probe) = talking();
    started(&mut conversation, &[]);
    (conversation, probe)
}

/// A turn the loop hands over, with nothing heard of an interrupted reply.
fn turn(text: &str) -> LoopOutput {
    LoopOutput::Turn {
        text: text.into(),
        heard: None,
    }
}

/// A reply said before, that the conversation has seen and spoken.
fn said_before(conversation: &mut Conversation) -> [TranscriptMessage; 1] {
    let before = [reply("m1", "Said before.", true)];
    conversation.observe(look(&before, None));
    before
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
            Step::Send {
                text: "(I spoke over your last reply. I heard only: \"I'd pick\")\nno, the other"
                    .into(),
                spoken: "no, the other".into()
            },
            Step::Send {
                text: "ok".into(),
                spoken: "ok".into()
            },
        ]
    );
}

/// The voice still plays when the turn is over: what is stopped is the voice, and the message that
/// waits for the next turn is not taken. The loop asks for the cancel all the same, also when the
/// turn ended just before.
#[test]
fn a_voice_stopped_after_its_turn_cancels_nothing_and_the_next_turn_is_spoken() {
    let (mut conversation, probe) = talking();
    started(&mut conversation, &[]);
    let whole = [reply("m1", "The first words are these.", true)];
    conversation.observe(look(&whole, Some("p1")));

    probe.borrow_mut().outputs = vec![LoopOutput::CancelReply];
    assert!(conversation.observe(look(&whole, None)).is_empty());
    let next = [whole[0].clone(), reply("m2", "The next answer.", true)];
    conversation.observe(look(&next, Some("p2")));
    assert_eq!(probe.borrow().replies.last().unwrap().2, "m2");
}

/// The person says "read it" and stops before its turn begins: what the stop asks while `queue`
/// waits, once the engine took the words as `taken`.
fn stopped_before_the_turn(
    taken: Option<&str>,
    queue: &[&str],
    active: Option<&str>,
) -> (Vec<Step>, Conversation) {
    let (mut conversation, probe) = talking_started();
    probe.borrow_mut().outputs = vec![turn("read it")];
    conversation.observe(look(&[], None));
    if let Some(prompt) = taken {
        conversation.turn_taken("read it", prompt);
    }
    let waiting = |id: &&str| {
        serde_json::from_value(json!({"promptId": id, "text": "", "origin": "human",
            "status": "queued", "queuedAt": "2026-12-24T10:00:00Z"}))
        .unwrap()
    };
    let queue: Vec<soyeht_protocol::PromptItem> = queue.iter().map(waiting).collect();
    probe.borrow_mut().outputs = vec![LoopOutput::CancelReply];
    let steps = conversation.observe(Look {
        queue: &queue,
        ..look(&[], active)
    });
    // They are answered for: a second stop asks nothing.
    probe.borrow_mut().outputs = vec![LoopOutput::CancelReply];
    assert!(conversation.observe(look(&[], None)).is_empty());
    (steps, conversation)
}

#[test]
fn words_stopped_before_their_turn_are_taken_out_alone_or_cancelled_on_their_way() {
    let taken_out = [Step::Remove("p2".into())];
    let waits = ["other", "p2"];
    let (steps, mut conversation) = stopped_before_the_turn(Some("p2"), &waits, None);
    assert_eq!(steps, taken_out);
    // The removal came too late: the turn begins and is cancelled, once, and no other is.
    let mut seen = |active| conversation.observe(look(&[], Some(active)));
    assert!(seen("other").is_empty());
    assert_eq!(seen("p2"), [Step::Cancel]);
    assert!(seen("p2").is_empty());

    let (behind, _) = stopped_before_the_turn(Some("p2"), &waits, Some("p1"));
    assert_eq!(behind, taken_out);
    // The queue the window holds may still name the prompt whose turn has begun.
    let (begun, _) = stopped_before_the_turn(Some("p2"), &waits, Some("p2"));
    assert_eq!(begun, [Step::Cancel]);
    assert_eq!(stopped_before_the_turn(None, &[], None).0, [Step::Cancel]);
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
    // The stage is shown: the window follows the pane, and the new view has read nothing.
    assert_eq!(conversation.set_stage_shown(true), [Step::Follow(true)]);
    conversation.observe(unread(&[], None));
    assert!(probe.borrow().starts.is_empty());
    conversation.observe(look(&[], None));
    assert_eq!(probe.borrow().starts, [false]);
    assert_eq!(conversation.set_stage_shown(false), [Step::Follow(false)]);
    assert_eq!(probe.borrow().stops, 1);
    // A session is made each time one starts.
    assert_eq!(conversation.set_stage_shown(true), [Step::Follow(true)]);
    conversation.observe(unread(&[], None));
    conversation.observe(look(&[], None));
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
fn a_failure_the_person_can_fix_in_the_systems_settings_comes_with_its_button() {
    let (mut conversation, probe) = talking_started();
    {
        let mut probe = probe.borrow_mut();
        probe.phase = None;
        probe.failure = Some(Help::MicrophoneDenied.text(System::current()));
        probe.help = Some(Help::MicrophoneDenied);
    }
    conversation.observe(look(&[], None));
    assert_eq!(
        conversation.notice(),
        Some(Help::MicrophoneDenied.text(System::current()).as_str())
    );
    // The button is the one of the kind of failure, on each system.
    let windows = conversation.remedy_on(System::Windows).unwrap();
    assert_eq!(windows.label, "Open microphone settings");
    assert_eq!(windows.address, "ms-settings:privacy-microphone");
    assert_eq!(conversation.remedy_on(System::Linux), None);
    assert_eq!(conversation.remedy().is_some(), cfg!(windows));
    // The same words with no kind behind them have no button, and the next start clears the help.
    {
        let mut probe = probe.borrow_mut();
        probe.failure = None;
        probe.help = None;
    }
    started(&mut conversation, &[]);
    assert_eq!(conversation.remedy_on(System::Windows), None);
    {
        let mut probe = probe.borrow_mut();
        probe.phase = None;
        probe.failure = Some(Help::MicrophoneDenied.text(System::Windows));
        probe.help = None;
    }
    conversation.observe(look(&[], None));
    assert_eq!(conversation.remedy_on(System::Windows), None);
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
fn the_first_session_is_made_from_what_the_pane_says_the_avatar_is_at_its_first_look() {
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
    // The person presses the button before the window has looked at the pane at all.
    assert_eq!(conversation.toggle_voice(), [Step::Follow(true)]);
    conversation.observe(Look {
        config: &spoken,
        ..unread(&history, None)
    });
    conversation.observe(Look {
        config: &spoken,
        ..look(&history, None)
    });
    assert_eq!(probe.borrow().config.as_ref(), Some(&spoken));
    assert_eq!(probe.borrow().made, 1);
    // The session is given the conversation's own wake: calling it from its thread wakes the window.
    let handed = probe.borrow().wake.clone().unwrap();
    std::thread::spawn(move || handed()).join().unwrap();
    assert_eq!(woke.load(std::sync::atomic::Ordering::SeqCst), 1);
}

#[test]
fn a_spoken_turn_the_engine_gave_back_ends_the_wait_and_the_reason_stays_until_a_turn_begins() {
    let (mut conversation, probe) = talking();
    started(&mut conversation, &[]);
    probe.borrow_mut().outputs = vec![LoopOutput::Turn {
        text: "run the tests".into(),
        heard: None,
    }];
    conversation.observe(look(&[], None));
    // A message the person typed that the engine gave back is not a turn of the voice.
    conversation.turn_refused("something typed");
    assert_eq!(probe.borrow().ended, 0);
    assert_eq!(conversation.notice(), None);

    conversation.turn_refused("run the tests");
    assert_eq!(probe.borrow().ended, 1);
    let reason = "The engine did not take what you said.";
    assert_eq!(conversation.notice(), Some(reason));
    // No look, with or without a session, erases it.
    for _ in 0..3 {
        conversation.observe(look(&[], None));
        assert_eq!(conversation.notice(), Some(reason));
    }
    // The next turn that begins does, whether it came by voice or by keyboard.
    conversation.observe(look(&[], Some("p1")));
    assert_eq!(conversation.notice(), None);
}

#[test]
fn what_the_agent_said_while_the_connection_was_away_is_history_once_the_pane_is_read_again() {
    let (mut conversation, probe) = talking_started();
    let before = said_before(&mut conversation);
    let spoken = probe.borrow().replies.len();
    assert_eq!(spoken, 1);
    // A connection begins: the pane is read again and is not current until the page lands.
    conversation.observe(unread(&before, None));
    // The page brings a reply that finished while nobody was connected, and the one now arriving.
    let after = [before[0].clone(), reply("m2", "Finished while away.", true)];
    conversation.observe(look(&after, None));
    assert_eq!(probe.borrow().replies.len(), spoken);
    let now = [
        after[0].clone(),
        after[1].clone(),
        reply("m3", "Said now.", true),
    ];
    conversation.observe(look(&now, Some("p1")));
    assert_eq!(probe.borrow().replies.last().unwrap().2, "m3");
}

/// The replies the voice was handed, by id.
fn heard_ids(probe: &Rc<RefCell<Probe>>) -> Vec<String> {
    probe.borrow().replies.iter().map(|r| r.2.clone()).collect()
}

#[test]
fn a_reply_being_spoken_when_the_connection_dropped_goes_on_and_one_that_began_away_is_history() {
    let (mut conversation, probe) = talking();
    started(&mut conversation, &[]);
    let streaming = [reply("m1", "First sentence.", false)];
    conversation.observe(look(&streaming, Some("p1")));
    assert_eq!(heard_ids(&probe), ["m1"]);
    // The connection drops and begins again: the pane is read, and the page brings the rest of the
    // reply and another one that began and ended while nobody was connected.
    conversation.observe(unread(&streaming, Some("p1")));
    let page = [
        reply("m1", "First sentence. Second sentence.", false),
        reply("m2", "Said while away.", true),
    ];
    conversation.observe(look(&page, Some("p1")));
    let finished = [
        reply("m1", "First sentence. Second sentence. Done.", true),
        page[1].clone(),
    ];
    conversation.observe(look(&finished, None));
    let heard: Vec<(String, bool)> = probe
        .borrow()
        .replies
        .iter()
        .map(|r| (r.2.clone(), r.1))
        .collect();
    assert_eq!(
        heard,
        [
            ("m1".to_owned(), false),
            ("m1".to_owned(), false),
            ("m1".to_owned(), true)
        ],
        "the reply goes on to its end and the one that began away is not spoken"
    );
}

/// The agent is in p1, the reply has begun and the person talks over it: the turn is cancelled.
fn cancelled_turn(
    conversation: &mut Conversation,
    probe: &Rc<RefCell<Probe>>,
) -> [TranscriptMessage; 1] {
    let streaming = [reply("m1", "Going on and on.", false)];
    conversation.observe(look(&streaming, Some("p1")));
    probe.borrow_mut().outputs = vec![LoopOutput::CancelReply];
    assert_eq!(
        conversation.observe(look(&streaming, Some("p1"))),
        [Step::Cancel]
    );
    streaming
}

/// The cancelled turn goes on with another message, which is not spoken; the next turn is.
fn the_cancelled_turn_goes_on_and_the_next_is_spoken(
    conversation: &mut Conversation,
    probe: &Rc<RefCell<Probe>>,
) {
    let more = [
        reply("m1", "Going on and on and on.", false),
        reply("m2", "Another message of the same turn.", true),
    ];
    conversation.observe(look(&more, Some("p1")));
    assert_eq!(heard_ids(probe), ["m1"], "nothing of the cancelled turn");
    let next = [more[0].clone(), more[1].clone(), reply("m3", "Next.", true)];
    conversation.observe(look(&next, Some("p2")));
    assert_eq!(heard_ids(probe), ["m1", "m3"]);
}

#[test]
fn a_turn_cancelled_before_a_read_of_the_pane_stays_cancelled() {
    let (mut conversation, probe) = talking();
    started(&mut conversation, &[]);
    let streaming = cancelled_turn(&mut conversation, &probe);
    conversation.observe(unread(&streaming, Some("p1")));
    // The same turn goes on after the read, with another message that is first seen afterwards.
    the_cancelled_turn_goes_on_and_the_next_is_spoken(&mut conversation, &probe);
}

#[test]
fn a_turn_cancelled_stays_cancelled_when_the_microphone_goes_off_in_the_same_turn() {
    let (mut conversation, probe) = talking();
    conversation.set_speak_replies(true);
    conversation.set_stage_shown(true);
    conversation.observe(unread(&[], None));
    conversation.observe(look(&[], None));
    conversation.toggle_voice();
    conversation.observe(look(&[], None));
    let streaming = cancelled_turn(&mut conversation, &probe);
    // The microphone goes off while p1 is still active: the voice that only reads begins.
    conversation.toggle_voice();
    conversation.observe(look(&streaming, Some("p1")));
    assert_eq!(probe.borrow().starts, [false, true, false]);
    the_cancelled_turn_goes_on_and_the_next_is_spoken(&mut conversation, &probe);
}

#[test]
fn a_voice_turned_on_off_and_on_before_the_pane_is_read_makes_one_loop() {
    let (mut conversation, probe) = talking();
    assert_eq!(conversation.toggle_voice(), [Step::Follow(true)]);
    assert_eq!(conversation.toggle_voice(), [Step::Follow(false)]);
    assert_eq!(conversation.toggle_voice(), [Step::Follow(true)]);
    conversation.observe(unread(&[], None));
    conversation.observe(look(&[], None));
    let probe = probe.borrow();
    assert_eq!((probe.made, probe.stops), (1, 0));
    assert_eq!(probe.starts, [true]);
}

#[test]
fn a_session_replayed_by_the_engine_is_read_as_history_not_as_new_replies() {
    let (mut conversation, probe) = talking_started();
    let before = said_before(&mut conversation);
    assert_eq!(heard_ids(&probe), ["m1"]);
    // The engine loads the session again: its transcript is the replay, with ids of its own and
    // higher numbers. The view is read again, and none of it was said just now.
    conversation.observe(unread(&before, None));
    let replay = [
        reply("m10", "Said before.", true),
        reply("m11", "Said before too.", true),
    ];
    conversation.observe(look(&replay, None));
    assert_eq!(heard_ids(&probe), ["m1"]);
    let live = [
        replay[0].clone(),
        replay[1].clone(),
        reply("m12", "Now.", true),
    ];
    conversation.observe(look(&live, Some("p1")));
    assert_eq!(heard_ids(&probe), ["m1", "m12"]);
}

#[test]
fn two_turns_sent_in_one_look_are_told_apart_when_the_engine_takes_one_and_gives_back_the_other() {
    let (mut conversation, probe) = talking_started();
    probe.borrow_mut().outputs = vec![turn("first"), turn("second")];
    conversation.observe(look(&[], None));
    // The engine takes the first: its turn begins.
    conversation.observe(look(&[], Some("p1")));
    // It gives back the second, and a message typed that says the same as the first is no refusal
    // of the voice.
    conversation.turn_refused("first");
    assert_eq!(probe.borrow().ended, 0);
    conversation.turn_refused("second");
    assert_eq!(probe.borrow().ended, 1);
    assert_eq!(
        conversation.notice(),
        Some("The engine did not take what you said.")
    );
}

/// The window's look at a pane that was read again (`epoch` changed) before the look: the read
/// began and landed between two draws, so no look found the view not current.
fn read_again<'a>(
    messages: &'a [TranscriptMessage],
    active: Option<&'a str>,
    epoch: u64,
) -> Look<'a> {
    Look {
        epoch,
        ..look(messages, active)
    }
}

#[test]
fn a_connection_that_began_and_whose_page_landed_between_two_looks_is_read_again_all_the_same() {
    let (mut conversation, probe) = talking_started();
    let before = said_before(&mut conversation);
    let page = [before[0].clone(), reply("m2", "Finished while away.", true)];
    // No look found the view not current: only the epoch changed.
    conversation.observe(read_again(&page, None, 1));
    assert_eq!(heard_ids(&probe), ["m1"]);
    let now = [page[0].clone(), page[1].clone(), reply("m3", "Now.", true)];
    conversation.observe(read_again(&now, Some("p1"), 1));
    assert_eq!(heard_ids(&probe), ["m1", "m3"]);
}

#[test]
fn a_session_replayed_and_read_between_two_looks_is_history_not_new_replies() {
    let (mut conversation, probe) = talking_started();
    said_before(&mut conversation);
    let replay = [
        reply("m10", "Said before.", true),
        reply("m11", "Said before too.", true),
    ];
    conversation.observe(read_again(&replay, None, 1));
    assert_eq!(heard_ids(&probe), ["m1"]);
}

#[test]
fn the_reply_being_spoken_goes_on_when_the_read_landed_between_two_looks() {
    let (mut conversation, probe) = talking_started();
    conversation.observe(look(&[reply("m1", "First sentence.", false)], Some("p1")));
    let grown = [
        reply("m1", "First sentence. Second sentence.", false),
        reply("m2", "Said while away.", true),
    ];
    conversation.observe(read_again(&grown, Some("p1"), 1));
    assert_eq!(heard_ids(&probe), ["m1", "m1"]);
}

/// A message the person typed or spoke, as the pane holds it once the engine took it.
fn said(prompt: &str, text: &str) -> TranscriptMessage {
    serde_json::from_value(
        json!({"localId": format!("u-{prompt}"), "generation": 1, "seq": "1",
        "role": "user", "kind": "message", "text": text, "complete": true, "promptId": prompt}),
    )
    .unwrap()
}

#[test]
fn two_turns_that_follow_each_other_with_no_idle_between_are_both_taken() {
    let (mut conversation, probe) = talking_started();
    probe.borrow_mut().outputs = vec![turn("first"), turn("second")];
    conversation.observe(look(&[], None));
    // The agent goes from the first turn to the second with no look at it idle.
    conversation.observe(look(&[said("p1", "first")], Some("p1")));
    conversation.observe(look(
        &[said("p1", "first"), said("p2", "second")],
        Some("p2"),
    ));
    // A message typed later that says the same as one of them is no refusal of the voice.
    conversation.turn_refused("second");
    conversation.turn_refused("first");
    assert_eq!(probe.borrow().ended, 0);
    assert_eq!(conversation.notice(), None);
}

#[test]
fn a_turn_the_person_typed_is_not_one_the_voice_sent() {
    let (mut conversation, probe) = talking_started();
    probe.borrow_mut().outputs = vec![turn("spoken")];
    conversation.observe(look(&[], None));
    // The typed turn goes first; the spoken one is queued behind it.
    conversation.observe(look(&[said("p1", "typed")], Some("p1")));
    conversation.turn_refused("spoken");
    assert_eq!(probe.borrow().ended, 1, "the spoken turn is still waiting");
}

#[test]
fn a_turn_the_engine_took_waits_while_another_begins_whose_message_is_not_seen() {
    let (mut conversation, probe) = talking_started();
    probe.borrow_mut().outputs = vec![turn("spoken")];
    conversation.observe(look(&[], None));
    conversation.turn_taken("spoken", "p2");
    conversation.observe(look(&[], Some("p1")));
    probe.borrow_mut().outputs = vec![LoopOutput::CancelReply];
    let steps = conversation.observe(look(&[], None));
    assert_eq!(steps, [Step::Remove("p2".into())]);
}
