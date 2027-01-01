//! The conversation with a workspace's avatar, as the Windows and Linux app holds it (contract 20,
//! section 6): which of voice and reading aloud is on, when the loop starts and stops, what the
//! face shows, and what of the agent's replies is said. The rules are those of `pane`; this wires
//! them to a voice session through the `VoiceSession` seam and holds no clock, window or audio of its
//! own, so a pane works with no voice at all and the loop of slice 8a plugs in without a change
//! here.

use crate::{
    Face, Help, Remedy, ReplyDiff, SpeechGate, System, VoiceTurnPhase,
    pane::{Mode, face, mode, prompt_for},
};
use soyeht_protocol::{TranscriptKind, TranscriptMessage, TranscriptRole};

/// The avatar's own voice as the stage hears it: where the audio that plays now is in its clip,
/// and how loud it is (0 to 1, a root-mean-square level of samples in -1 to 1).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StageVoice {
    pub position: f64,
    pub level: f32,
}

/// What a voice session tells the pane, in the order it happened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoopOutput {
    /// The person finished a turn: send it to the agent. `heard` is how much of the reply the
    /// person talked over was played, or none when they did not.
    Turn { text: String, heard: Option<String> },
    /// The agent's reply is no longer wanted (the person spoke, or stopped it): cancel it.
    CancelReply,
}

/// What a voice session is made from: the avatar's binding as the client reads it (contract 19),
/// the hearing provider and language and the voice (the binding's, else the avatar's own). The
/// session is made when it starts, from the avatar as it is then, so a voice or a language the
/// person changed is the next start's.
pub type SessionConfig = soyeht_client::avatars::AvatarVoiceChoice;

/// Asks the window to look at the pane again. The session's own threads call it when something
/// happened that the window has not seen (a turn, a failure, the sentence that plays), since the
/// window only looks when it draws. It may be called from any thread and never blocks.
pub type Wake = std::sync::Arc<dyn Fn() + Send + Sync>;

/// The voice session of an avatar pane: the microphone, the models and the turn machine decide when
/// the person has spoken, and the agent's replies are cut into sentences and spoken. The voice loop
/// of the app (audio, models) implements it; a test passes its own.
///
/// **Nothing here may block.** The conversation calls `listen`, `speak_only`, `stop` and the rest
/// from the window's drawing, so each returns at once: a permission to ask, a device to open or a
/// thread to join happens behind the call, and its outcome is `phase` and `failure`.
pub trait VoiceSession {
    /// Starts the session with the microphone open: the person is heard and may talk over the
    /// avatar. A refusal that is known at once is the error; one that comes later (the permission
    /// prompt, a device that is not there) is `failure` with a phase that is `Off`.
    fn listen(&mut self) -> Result<(), String>;
    /// Starts the session with the speaker alone: nothing is heard and nothing is asked of the
    /// person; the replies are read aloud while they type (Swift's `startSpeaking`).
    fn speak_only(&mut self) -> Result<(), String>;
    /// Stops playback and listening. The agent's work is not cancelled.
    fn stop(&mut self);
    /// The message `id` of the avatar has grown to `markdown`, whole when `is_final`.
    fn reply_updated(&mut self, markdown: &str, is_final: bool, id: &str);
    /// The reply to the person's turn ended with nothing to say, or the engine did not take the
    /// turn: the wait is over.
    fn reply_ended(&mut self);
    /// Whether the agent is waiting for the person's answer (a permission or a question).
    fn set_awaiting_answer(&mut self, _awaiting: bool) {}
    /// The person pressed the key or clicked to stop the avatar.
    fn interrupt(&mut self);
    fn phase(&self) -> VoiceTurnPhase;
    /// Why the last thing failed, until the next turn starts.
    fn failure(&self) -> Option<String>;
    /// What the person can do about `failure`, when there is something.
    fn help(&self) -> Option<Help> {
        None
    }
    /// The two together, read at one moment: a failure that arrives between two reads must not lose
    /// its help.
    fn failure_and_help(&self) -> (Option<String>, Option<Help>) {
        (self.failure(), self.help())
    }
    /// The sentence that plays, or none.
    fn heard(&self) -> Option<StageVoice>;
    /// What happened since the last call.
    fn poll(&mut self) -> Vec<LoopOutput>;
}

/// Makes a session when one starts, from the avatar as it is then; the `Wake` is the session's way
/// to ask the window to look again.
pub type SessionFactory = std::rc::Rc<dyn Fn(&SessionConfig, Wake) -> Box<dyn VoiceSession>>;

/// What the pane asks the window to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// Follow the pane's conversation (its growing replies are not skipped while it is not on
    /// screen), or stop.
    Follow(bool),
    /// Send `text` as the pane's next prompt. `spoken` is what the person said, without the line
    /// that tells the agent how much of its reply was heard: the engine gives it back as typed
    /// when it does not take the prompt.
    Send { text: String, spoken: String },
    /// Cancel the agent's turn.
    Cancel,
    /// Take the waiting prompt of this id, and no other, out of the queue. One that no longer
    /// waits changes nothing.
    Remove(String),
}

/// What the window sees of the pane when it looks.
#[derive(Debug, Clone, Copy)]
pub struct Look<'a> {
    pub messages: &'a [TranscriptMessage],
    /// The newest page was read since the pane was followed: the messages are current.
    pub current: bool,
    /// Changes each time the pane is read again for a reason of its own. A look that finds it
    /// changed with the messages current has missed the read: it landed between two looks.
    pub epoch: u64,
    /// The prompt the agent is working on, or none.
    pub active_prompt: Option<&'a str>,
    /// At least one prompt waits in the pane's queue.
    pub queued_prompts: bool,
    /// A permission request or a question from the agent is waiting for the person's answer.
    pub awaiting_answer: bool,
    /// What a session started now is made from.
    pub config: &'a SessionConfig,
}

/// A turn the person said that was sent and is not yet known to have begun.
struct Spoken {
    /// The prompt as sent.
    sent: String,
    /// What the person said.
    said: String,
    /// The engine's id of it, once the engine took it.
    prompt: Option<String>,
}

pub struct Conversation {
    factory: Option<SessionFactory>,
    /// Handed to every session, to ask the window to look again.
    wake: Wake,
    voice: Option<Box<dyn VoiceSession>>,
    voice_on: bool,
    speak_replies: bool,
    stage_shown: bool,
    mode: Mode,
    /// The loop was asked to start, once the pane has been read as history.
    started: bool,
    ran_once: bool,
    /// What the running session was made from: a change restarts it.
    active_config: Option<SessionConfig>,
    following: bool,
    /// The pane has been read since it began to be followed (or since it was read again).
    caught_up: bool,
    /// The diff and the gate were made for this follow: a later read adds to them.
    baselined: bool,
    /// The read epoch the last baseline or read saw.
    epoch: u64,
    working: bool,
    /// A reconnect landed while a prompt waited in line: the wait ends once neither runs nor waits.
    reread_waiting: bool,
    /// What the running session was last told about `awaiting_answer`.
    awaiting_answer: bool,
    /// The prompt the agent was working on at the last look.
    prompt: Option<String>,
    diff: ReplyDiff,
    gate: SpeechGate,
    notice: Option<String>,
    /// What the person can do about `notice`, when there is something: its button follows from it.
    notice_help: Option<Help>,
    /// The engine did not take a message: shown until the next turn begins, whatever the session
    /// does meanwhile.
    refusal: Option<String>,
    /// The turns sent and not yet known to have begun, oldest first.
    spoken: Vec<Spoken>,
    /// The words the person stopped as they waited. Their turn may begin before the engine
    /// is asked to take them out, which then takes nothing: it is cancelled when it is seen to run.
    stopping: Vec<Spoken>,
    /// A turn ended while other words still waited: the wait for a reply is over once none do.
    /// Words wait while the engine has not answered for them or has them in its queue; those it
    /// took and no longer queues are not waited for, as their turn may have passed unseen.
    reply_over: bool,
    face: Face,
}

impl Conversation {
    /// A conversation with no voice: the face shows what the agent does, and nothing is spoken.
    /// `factory` makes the session when there is one, and gives it `wake`.
    pub fn new(factory: Option<SessionFactory>, wake: Wake, speak_replies: bool) -> Self {
        Self {
            factory,
            wake,
            voice: None,
            voice_on: false,
            speak_replies,
            stage_shown: false,
            mode: Mode::Off,
            started: false,
            ran_once: false,
            active_config: None,
            following: false,
            caught_up: false,
            baselined: false,
            epoch: 0,
            working: false,
            reread_waiting: false,
            awaiting_answer: false,
            prompt: None,
            diff: ReplyDiff::default(),
            gate: SpeechGate::default(),
            notice: None,
            notice_help: None,
            refusal: None,
            spoken: Vec::new(),
            stopping: Vec::new(),
            reply_over: false,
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

    /// Why the voice is not running, or what the engine did not take, in words for the person.
    pub fn notice(&self) -> Option<&str> {
        self.refusal.as_deref().or(self.notice.as_deref())
    }

    /// The button that goes with the notice, when the notice is a failure the person can fix in a
    /// page of the system's settings or at an official download (`guidance`).
    pub fn remedy(&self) -> Option<Remedy> {
        self.remedy_on(System::current())
    }

    pub(crate) fn remedy_on(&self, system: System) -> Option<Remedy> {
        // A refusal of the engine, which the notice puts before the voice's own, has no button.
        if self.refusal.is_some() {
            return None;
        }
        self.notice_help.and_then(|help| help.remedy(system))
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
        self.notice_help = None;
        self.refusal = None;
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

    /// The engine took the turn the person said as `typed`, as its prompt `prompt`.
    pub fn turn_taken(&mut self, typed: &str, prompt: &str) {
        let sent = |turn: &Spoken| turn.prompt.is_none() && turn.said == typed;
        if let Some(index) = self.spoken.iter().position(sent) {
            if self.prompt.as_deref() == Some(prompt) {
                self.spoken.remove(index);
            } else {
                self.spoken[index].prompt = Some(prompt.to_owned());
            }
        }
    }

    /// The request to take the prompt `prompt` out of the queue failed. The person saw it and sees
    /// the words wait: their turn is not cancelled later, and the next stop asks again.
    pub fn removal_failed(&mut self, prompt: &str) {
        let asked = |turn: &Spoken| turn.prompt.as_deref() == Some(prompt);
        if let Some(index) = self.stopping.iter().position(asked) {
            let turn = self.stopping.remove(index);
            self.spoken.insert(0, turn);
        }
    }

    /// The engine did not take the turn the person said as `typed` (it gave it back): the wait for
    /// its reply is over, and the reason shows until the next turn begins. A message the person
    /// typed is no business of the voice and is not this.
    pub fn turn_refused(&mut self, typed: &str) {
        let Some(sent) = self.spoken.iter().position(|turn| turn.said == typed) else {
            return;
        };
        self.spoken.remove(sent);
        self.refusal = Some("The engine did not take what you said.".to_owned());
        self.reply_over = false;
        if let Some(voice) = &mut self.voice {
            voice.reply_ended();
        }
    }

    /// The person pressed the key or clicked to stop the avatar.
    pub fn interrupt(&mut self) {
        if let Some(voice) = &mut self.voice {
            voice.interrupt();
        }
    }

    fn wanted(&self) -> Mode {
        if self.can_talk() {
            mode(self.voice_on, self.speak_replies, self.stage_shown)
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
        self.mode = wanted;
        self.clear_session();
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
        self.baselined = false;
        vec![Step::Follow(wanted)]
    }

    /// Looks at the pane: called whenever the window draws or the pane changes.
    pub fn observe(&mut self, look: Look<'_>) -> Vec<Step> {
        let mut steps = Vec::new();
        let reread = self.sync_read(&look);
        let busy = look.active_prompt.is_some();
        let reread_done = (reread || self.reread_waiting) && !busy && !look.queued_prompts;
        if reread_done {
            self.spoken.clear();
        }
        self.reread_waiting = (reread || self.reread_waiting) && !busy && look.queued_prompts;
        self.start_loop(&look, &mut steps);
        self.sync_awaiting_answer(&look);
        self.take_from_loop(&look, &mut steps);
        if let Some(active) = look.active_prompt
            && let Some(index) = self
                .stopping
                .iter()
                .position(|turn| turn.prompt.as_deref() == Some(active))
        {
            self.stopping.remove(index);
            if !steps.contains(&Step::Cancel) {
                self.gate.cancel(look.messages, look.active_prompt);
                steps.push(Step::Cancel);
            }
        }
        self.watch_loop(&mut steps);
        let fed_reply = self.feed_replies(&look);
        if let Some(began) = look
            .active_prompt
            .filter(|prompt| self.prompt.as_deref() != Some(*prompt))
        {
            self.turn_began(began, look.messages);
        }
        if self.prompt.as_deref() != look.active_prompt {
            self.prompt = look.active_prompt.map(str::to_owned);
        }
        let before_prune = self.spoken.len();
        self.spoken.retain(|turn| {
            turn.prompt
                .as_deref()
                .is_none_or(|id| look.active_prompt == Some(id) || !has_prompt(look.messages, id))
        });
        let pruned = self.spoken.len() < before_prune;
        if pruned {
            self.refusal = None;
        }
        let ended = self.reply_over || self.working || reread_done || pruned;
        self.reply_over = self.voice.is_some() && !busy && ended;
        if self.reply_over
            && !look.queued_prompts
            && self.spoken.iter().all(|turn| turn.prompt.is_some())
            && let Some(voice) = &mut self.voice
        {
            voice.reply_ended();
            self.reply_over = false;
        }
        self.working = busy;
        self.maybe_restart(&look, fed_reply, &mut steps);
        self.face = self.face_of(busy);
        steps
    }

    fn sync_read(&mut self, look: &Look<'_>) -> bool {
        if self.following && self.caught_up && !look.current {
            // The pane is being read again (a connection began, a session started): until the page
            // lands, what it holds is not what happened.
            self.caught_up = false;
        }
        if self.following && !self.caught_up && look.current {
            let reread = if self.baselined {
                // Read again: a reply first seen in this read is history, but the one the voice
                // was speaking, and a cancellation, go on.
                self.gate.skip_unknown(look.messages, &self.diff);
                true
            } else {
                // What the pane held when it began to be followed is history, neither reported nor
                // spoken; the loop starts after it has been read.
                self.diff = ReplyDiff::with_history(look.messages);
                self.gate.begin(look.messages);
                self.baselined = true;
                false
            };
            self.caught_up = true;
            self.epoch = look.epoch;
            reread
        } else if self.following && self.caught_up && look.current && look.epoch != self.epoch {
            // The read began and landed between two looks: it is read again all the same.
            self.gate.skip_unknown(look.messages, &self.diff);
            self.epoch = look.epoch;
            true
        } else {
            false
        }
    }

    fn sync_awaiting_answer(&mut self, look: &Look<'_>) {
        if self.awaiting_answer == look.awaiting_answer {
            return;
        }
        self.awaiting_answer = look.awaiting_answer;
        if self.started
            && let Some(voice) = &mut self.voice
        {
            voice.set_awaiting_answer(look.awaiting_answer);
        }
    }

    fn feed_replies(&mut self, look: &Look<'_>) -> bool {
        if !self.caught_up {
            return false;
        }
        let mut fed = false;
        for reply in self.diff.updates(look.messages) {
            if self.started
                && self.gate.admits(&reply.id, look.active_prompt)
                && let Some(voice) = &mut self.voice
            {
                voice.reply_updated(&reply.markdown, reply.is_final, &reply.id);
                fed = true;
            }
        }
        fed
    }

    /// A changed setting takes effect once the loop is at rest, after any finished turn is taken.
    fn maybe_restart(&mut self, look: &Look<'_>, fed_reply: bool, steps: &mut Vec<Step>) {
        if !self.started
            || self.active_config.as_ref() == Some(look.config)
            || !self.at_rest(look, fed_reply)
        {
            return;
        }
        if let Some(voice) = &mut self.voice {
            voice.stop();
        }
        self.voice = None;
        self.started = false;
        self.ran_once = false;
        self.active_config = None;
        self.start_loop(look, steps);
    }

    fn at_rest(&self, look: &Look<'_>, fed_reply: bool) -> bool {
        let phase = self
            .voice
            .as_ref()
            .map_or(VoiceTurnPhase::Off, |voice| voice.phase());
        phase == VoiceTurnPhase::Waiting
            && look.active_prompt.is_none()
            && !look.queued_prompts
            && self.spoken.is_empty()
            && !fed_reply
    }

    /// The agent began the turn `prompt`: the engine took one of the turns sent, and what it
    /// refused before is over. A turn of the person's own typing (its message is there and says
    /// something else than what was sent) is none of the voice's.
    fn turn_began(&mut self, prompt: &str, messages: &[TranscriptMessage]) {
        self.refusal = None;
        let said = messages.iter().rev().find(|message| {
            message.role == TranscriptRole::User
                && message.kind == TranscriptKind::Message
                && message.prompt_id.as_deref() == Some(prompt)
        });
        let taken = self
            .spoken
            .iter()
            .position(|turn| match (&turn.prompt, said) {
                (Some(id), _) => id == prompt,
                (None, Some(message)) => turn.sent.trim() == message.text.trim(),
                (None, None) => false,
            });
        if let Some(taken) = taken {
            self.spoken.remove(taken);
        }
    }

    fn start_loop(&mut self, look: &Look<'_>, steps: &mut Vec<Step>) {
        if self.started || self.mode == Mode::Off || !self.caught_up {
            return;
        }
        // The session is made here, from what the pane says the avatar is now.
        if self.voice.is_none() {
            self.voice = self
                .factory
                .as_ref()
                .map(|factory| factory(look.config, std::sync::Arc::clone(&self.wake)));
        }
        let Some(voice) = &mut self.voice else {
            return;
        };
        self.gate.begin(look.messages);
        self.started = true;
        self.active_config = Some(look.config.clone());
        let started = if self.mode == Mode::Listening {
            voice.listen()
        } else {
            voice.speak_only()
        };
        if let Err(reason) = started {
            self.notice = Some(reason);
            self.notice_help = None;
            // A voice that cannot start replaces any earlier engine refusal so the failure shows.
            self.refusal = None;
            self.end_voice();
            steps.extend(self.settle());
        } else {
            self.awaiting_answer = look.awaiting_answer;
            if look.awaiting_answer {
                voice.set_awaiting_answer(true);
            }
        }
    }

    fn take_from_loop(&mut self, look: &Look<'_>, steps: &mut Vec<Step>) {
        let Some(voice) = &mut self.voice else {
            return;
        };
        for output in voice.poll() {
            match output {
                LoopOutput::Turn { text, heard } => {
                    let sent = prompt_for(&text, heard.as_deref());
                    steps.push(Step::Send {
                        text: sent.clone(),
                        spoken: text.clone(),
                    });
                    self.spoken.push(Spoken {
                        sent,
                        said: text,
                        prompt: None,
                    });
                }
                LoopOutput::CancelReply => {
                    // Words spoken while a permission or a question waits never cancel the turn.
                    if !look.awaiting_answer {
                        self.gate.cancel(look.messages, look.active_prompt);
                        steps.extend(self.stop_turn(look));
                    }
                }
            }
        }
    }

    /// What the person's stop asks of the engine. Their last words, while they wait, are taken out
    /// alone, so that no message in front of them is. Otherwise the turn that runs is cancelled, or
    /// the words whose prompt has no id yet. Often there is neither and only the voice plays: a
    /// cancel would then take the next waiting message, which nobody asked for.
    fn stop_turn(&mut self, look: &Look<'_>) -> Option<Step> {
        let Some(last) = self.spoken.pop() else {
            return look.active_prompt.map(|_| Step::Cancel);
        };
        // With no turn running, to take the words out is right whether theirs began or not.
        let began = |id: &str| {
            look.active_prompt
                .is_some_and(|active| active == id || has_prompt(look.messages, id))
        };
        let Some(prompt) = last.prompt.clone().filter(|id| !began(id)) else {
            return Some(Step::Cancel);
        };
        self.stopping.push(last);
        Some(Step::Remove(prompt))
    }

    /// The loop's own failures show, and a loop that ended by itself (a device removed) ends the
    /// conversation.
    fn watch_loop(&mut self, steps: &mut Vec<Step>) {
        let Some(voice) = &self.voice else {
            return;
        };
        let phase = voice.phase();
        let (failure, help) = voice.failure_and_help();
        if self.mode != Mode::Off {
            self.notice = failure.clone();
            self.notice_help = help;
        }
        if !self.started {
            return;
        }
        if phase != VoiceTurnPhase::Off {
            self.ran_once = true;
        } else if self.ran_once || failure.is_some() {
            if failure.is_some() {
                // Ending on a failure must not stay hidden behind an earlier engine refusal.
                self.refusal = None;
            }
            self.notice = failure;
            self.notice_help = help;
            self.end_voice();
            steps.extend(self.settle());
        }
    }

    fn end_voice(&mut self) {
        match self.mode {
            Mode::Listening => self.voice_on = false,
            Mode::Speaking => self.speak_replies = false,
            Mode::Off => {}
        }
        self.mode = Mode::Off;
        self.clear_session();
    }

    fn clear_session(&mut self) {
        self.voice = None;
        self.started = false;
        self.ran_once = false;
        self.active_config = None;
        self.reread_waiting = false;
        self.reply_over = false;
        self.spoken.clear();
        self.stopping.clear();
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

fn has_prompt(messages: &[TranscriptMessage], id: &str) -> bool {
    messages
        .iter()
        .any(|message| message.prompt_id.as_deref() == Some(id))
}

#[cfg(test)]
mod tests;
