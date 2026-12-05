//! The conversation with a workspace's avatar, as the Windows and Linux app holds it (contract 20,
//! section 6): which of voice and reading aloud is on, when the loop starts and stops, what the
//! face shows, and what of the agent's replies is said. The rules are those of `pane`; this wires
//! them to a voice loop through the `VoiceLoop` seam and holds no clock, window or audio of its
//! own, so a pane works with no voice at all and the loop of slice 8a plugs in without a change
//! here.

use crate::{
    Face, ReplyDiff, SpeechGate, VoiceTurnPhase,
    pane::{face, prompt_for},
};
use soyeht_protocol::TranscriptMessage;

/// The avatar's own voice as the stage hears it: where the audio that plays now is in its clip,
/// and how loud it is (0 to 1, a root-mean-square level of samples in -1 to 1).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StageVoice {
    pub position: f64,
    pub level: f32,
}

/// What a voice loop tells the pane, in the order it happened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoopOutput {
    /// The person finished a turn: send it to the agent. `heard` is how much of the reply the
    /// person talked over was played, or none when they did not.
    Turn { text: String, heard: Option<String> },
    /// The agent's reply is no longer wanted (the person spoke, or stopped it): cancel it.
    CancelReply,
}

/// The voice loop of an avatar pane: the microphone, the models and the turn machine decide when
/// the person has spoken, and the agent's replies are cut into sentences and spoken. The loop of
/// the app (audio, models) implements it; a test passes its own.
pub trait VoiceLoop {
    /// Starts the loop. With `listens` the microphone is open; without it only the replies are
    /// spoken, and nothing is asked of the person. A permission that is refused, or a device that
    /// is not there, is the loop's `failure` and a phase that is `Off`.
    fn start(&mut self, listens: bool) -> Result<(), String>;
    /// Stops playback and listening. The agent's work is not cancelled.
    fn stop(&mut self);
    /// The message `id` of the avatar has grown to `markdown`, whole when `is_final`.
    fn reply_updated(&mut self, markdown: &str, is_final: bool, id: &str);
    /// The reply to the person's turn ended with nothing to say.
    fn reply_ended(&mut self);
    /// The person pressed the key or clicked to stop the avatar.
    fn interrupt(&mut self);
    fn phase(&self) -> VoiceTurnPhase;
    /// Why the last thing failed, until the next turn starts.
    fn failure(&self) -> Option<String>;
    /// The sentence that plays, or none.
    fn heard(&self) -> Option<StageVoice>;
    /// What happened since the last call.
    fn poll(&mut self) -> Vec<LoopOutput>;
}

/// Makes a loop when one starts, from the avatar as it is then.
pub type VoiceFactory = std::rc::Rc<dyn Fn() -> Box<dyn VoiceLoop>>;

/// What the pane asks the window to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// Follow the pane's conversation (its growing replies are not skipped while it is not on
    /// screen), or stop.
    Follow(bool),
    /// Send these words as the pane's next prompt.
    Send(String),
    /// Cancel the agent's turn.
    Cancel,
}

/// What the window sees of the pane when it looks.
#[derive(Debug, Clone, Copy)]
pub struct Look<'a> {
    pub messages: &'a [TranscriptMessage],
    /// The newest page was read since the pane was followed: the messages are current.
    pub current: bool,
    /// The prompt the agent is working on, or none.
    pub active_prompt: Option<&'a str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Off,
    Speaking,
    Listening,
}

pub struct Conversation {
    factory: Option<VoiceFactory>,
    voice: Option<Box<dyn VoiceLoop>>,
    voice_on: bool,
    speak_replies: bool,
    stage_shown: bool,
    mode: Mode,
    /// The loop was asked to start, once the pane has been read as history.
    started: bool,
    ran_once: bool,
    following: bool,
    caught_up: bool,
    working: bool,
    diff: ReplyDiff,
    gate: SpeechGate,
    notice: Option<String>,
    face: Face,
}

impl Conversation {
    /// A conversation with no voice: the face shows what the agent does and the replies are
    /// reported, and nothing is spoken. `factory` makes the loop when there is one.
    pub fn new(factory: Option<VoiceFactory>, speak_replies: bool) -> Self {
        Self {
            factory,
            voice: None,
            voice_on: false,
            speak_replies,
            stage_shown: false,
            mode: Mode::Off,
            started: false,
            ran_once: false,
            following: false,
            caught_up: false,
            working: false,
            diff: ReplyDiff::default(),
            gate: SpeechGate::default(),
            notice: None,
            face: Face::Idle,
        }
    }

    /// Whether this build can talk: a loop is plugged in.
    pub fn can_talk(&self) -> bool {
        self.factory.is_some()
    }

    pub fn voice_on(&self) -> bool {
        self.voice_on
    }

    pub fn speak_replies(&self) -> bool {
        self.speak_replies
    }

    pub fn face(&self) -> Face {
        self.face
    }

    /// Why the voice is not running, in words for the person, until the next attempt.
    pub fn notice(&self) -> Option<&str> {
        self.notice.as_deref()
    }

    /// The avatar's voice as the stage hears it now.
    pub fn heard(&self) -> Option<StageVoice> {
        self.voice.as_ref().and_then(|voice| voice.heard())
    }

    /// The microphone button: a conversation by voice starts, or ends. Without a loop it does
    /// nothing.
    pub fn toggle_voice(&mut self) -> Vec<Step> {
        if !self.can_talk() {
            return Vec::new();
        }
        self.voice_on = !self.voice_on;
        self.notice = None;
        self.reconcile()
    }

    /// The speaker button.
    pub fn set_speak_replies(&mut self, on: bool) -> Vec<Step> {
        self.speak_replies = on;
        self.reconcile()
    }

    /// The stage is shown or not: a stage that is not shown does not read the replies aloud.
    pub fn set_stage_shown(&mut self, shown: bool) -> Vec<Step> {
        if self.stage_shown == shown {
            return Vec::new();
        }
        self.stage_shown = shown;
        self.reconcile()
    }

    /// The person pressed the key or clicked to stop the avatar.
    pub fn interrupt(&mut self) {
        if let Some(voice) = &mut self.voice {
            voice.interrupt();
        }
    }

    fn wanted(&self) -> Mode {
        if !self.can_talk() {
            Mode::Off
        } else if self.voice_on {
            Mode::Listening
        } else if self.speak_replies && self.stage_shown {
            Mode::Speaking
        } else {
            Mode::Off
        }
    }

    fn reconcile(&mut self) -> Vec<Step> {
        let wanted = self.wanted();
        if wanted == self.mode {
            return Vec::new();
        }
        if let Some(voice) = &mut self.voice {
            voice.stop();
        }
        self.voice = None;
        self.mode = wanted;
        self.started = false;
        self.ran_once = false;
        // A loop is made when it starts, from the avatar as it is then.
        if wanted != Mode::Off
            && let Some(factory) = &self.factory
        {
            self.voice = Some(factory());
        }
        self.settle()
    }

    /// Follows the pane while something wants its replies, and not otherwise.
    fn settle(&mut self) -> Vec<Step> {
        let wanted = self.mode != Mode::Off;
        if wanted == self.following {
            return Vec::new();
        }
        self.following = wanted;
        self.caught_up = false;
        vec![Step::Follow(wanted)]
    }

    /// Looks at the pane: called whenever the window draws or the pane changes.
    pub fn observe(&mut self, look: Look<'_>) -> Vec<Step> {
        let mut steps = Vec::new();
        if self.following && !self.caught_up && look.current {
            // What the pane held when it began to be followed is history, neither reported nor
            // spoken; the loop starts after it has been read.
            self.diff = ReplyDiff::with_history(look.messages);
            self.gate.begin(look.messages);
            self.caught_up = true;
        }
        self.start_loop(&look, &mut steps);
        self.take_from_loop(&look, &mut steps);
        self.watch_loop(&mut steps);
        if self.caught_up {
            for reply in self.diff.updates(look.messages) {
                if self.started
                    && self.gate.admits(&reply.id, look.active_prompt)
                    && let Some(voice) = &mut self.voice
                {
                    voice.reply_updated(&reply.markdown, reply.is_final, &reply.id);
                }
            }
        }
        let busy = look.active_prompt.is_some();
        if self.working
            && !busy
            && let Some(voice) = &mut self.voice
        {
            voice.reply_ended();
        }
        self.working = busy;
        self.face = self.face_of(busy);
        steps
    }

    fn start_loop(&mut self, look: &Look<'_>, steps: &mut Vec<Step>) {
        if self.started || self.mode == Mode::Off || !self.caught_up {
            return;
        }
        let Some(voice) = &mut self.voice else {
            return;
        };
        self.gate.begin(look.messages);
        self.started = true;
        if let Err(reason) = voice.start(self.mode == Mode::Listening) {
            self.notice = Some(reason);
            self.end_voice();
            steps.extend(self.settle());
        }
    }

    fn take_from_loop(&mut self, look: &Look<'_>, steps: &mut Vec<Step>) {
        let Some(voice) = &mut self.voice else {
            return;
        };
        for output in voice.poll() {
            match output {
                LoopOutput::Turn { text, heard } => {
                    steps.push(Step::Send(prompt_for(&text, heard.as_deref())));
                }
                LoopOutput::CancelReply => {
                    self.gate.cancel(look.messages, look.active_prompt);
                    steps.push(Step::Cancel);
                }
            }
        }
    }

    /// The loop's own failures show, and a loop that ended by itself (a device removed) ends the
    /// conversation.
    fn watch_loop(&mut self, steps: &mut Vec<Step>) {
        let Some(voice) = &self.voice else {
            return;
        };
        let (phase, failure) = (voice.phase(), voice.failure());
        if self.mode != Mode::Off {
            self.notice = failure.clone();
        }
        if !self.started {
            return;
        }
        if phase != VoiceTurnPhase::Off {
            self.ran_once = true;
        } else if self.ran_once || failure.is_some() {
            self.notice = failure;
            self.end_voice();
            steps.extend(self.settle());
        }
    }

    fn end_voice(&mut self) {
        if self.mode == Mode::Listening {
            self.voice_on = false;
        }
        self.mode = Mode::Off;
        self.started = false;
        self.voice = None;
    }

    fn face_of(&self, agent_working: bool) -> Face {
        let (phase, hears) = match &self.voice {
            Some(voice) if self.started => (voice.phase(), self.mode == Mode::Listening),
            _ => (VoiceTurnPhase::Off, false),
        };
        face(phase, hears, agent_working)
    }
}

impl Drop for Conversation {
    fn drop(&mut self) {
        // A pane that closes takes its voice with it.
        if let Some(voice) = &mut self.voice {
            voice.stop();
        }
    }
}

#[cfg(test)]
mod tests;
