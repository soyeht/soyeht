//! The pure rules of an avatar pane (ADR 0166 section 7; contract 20, section 6): what the avatar's
//! face shows, what the agent is told when the person talks over it, which of the agent's messages
//! are replies, and which of them are said aloud. The Apple clients implement the same rules, and
//! both pass `contracts/vectors/avatar-pane.json`.

use crate::VoiceTurnPhase;
use soyeht_protocol::{TranscriptKind, TranscriptMessage, TranscriptRole};
use std::collections::{HashMap, HashSet};

/// What the avatar's face shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Face {
    Idle,
    Listening,
    Thinking,
    Speaking,
}

/// What the face shows. A person who talks is listened to; a reply that plays is spoken; a turn
/// that runs is thought about, whether it came by voice or by keyboard. The machine of a loop that
/// only speaks is "listening" while it waits, which is not a face that listens: nobody is heard.
pub fn face(phase: VoiceTurnPhase, hears_person: bool, agent_working: bool) -> Face {
    use VoiceTurnPhase::{
        Deciding, Finalizing, Hearing, Off, Playing, Probing, ProbingWait, Waiting, WaitingReply,
    };
    match phase {
        Playing | Probing => Face::Speaking,
        Finalizing | WaitingReply | ProbingWait => Face::Thinking,
        Hearing | Deciding if hears_person => Face::Listening,
        Waiting if hears_person && !agent_working => Face::Listening,
        Hearing | Deciding | Waiting | Off if agent_working => Face::Thinking,
        Hearing | Deciding | Waiting | Off => Face::Idle,
    }
}

/// Which of the voice session's modes the pane wants: the microphone open (a conversation by
/// voice), the speaker alone (replies read aloud while the person types), or none. Voice outranks
/// reading aloud, and a stage that is not shown is muted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Off,
    Speaking,
    Listening,
}

pub fn mode(voice_on: bool, speak_replies: bool, stage_shown: bool) -> Mode {
    if voice_on {
        Mode::Listening
    } else if speak_replies && stage_shown {
        Mode::Speaking
    } else {
        Mode::Off
    }
}

/// What the line under the stage says, and whether it is a notice: why the voice is not running,
/// or what the avatar is doing. Nothing while it is idle: the conversation below is the place for
/// words.
pub fn caption(face: Face, notice: Option<&str>) -> Option<(String, bool)> {
    if let Some(notice) = notice {
        return Some((notice.to_owned(), true));
    }
    let word = match face {
        Face::Idle => return None,
        Face::Listening => "Listening",
        Face::Thinking => "Thinking",
        Face::Speaking => "Speaking",
    };
    Some((word.to_owned(), false))
}

/// The words that go to the agent for a turn the person spoke. When the person talked over a
/// reply, the agent is told how much of it was heard: what was said after that was not.
pub fn prompt_for(text: &str, heard_of_interrupted_reply: Option<&str>) -> String {
    match heard_of_interrupted_reply {
        None => text.to_owned(),
        Some("") => {
            format!("(I spoke over your last reply before hearing any of it.)\n{text}")
        }
        Some(heard) => {
            format!("(I spoke over your last reply. I heard only: \"{heard}\")\n{text}")
        }
    }
}

/// One message of the avatar as it grows: the shape a pane gives a voice loop, and a relay that
/// carries the avatar's words somewhere else takes. `id` names the message: updates of one id are
/// one reply, and `is_final` says it will not grow.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaneReply {
    pub id: String,
    pub markdown: String,
    pub is_final: bool,
}

/// A message the agent wrote to the person: not a thought, a tool call, another agent's message or
/// a subagent's.
fn is_reply(message: &TranscriptMessage) -> bool {
    message.role == TranscriptRole::Assistant
        && message.kind == TranscriptKind::Message
        && message.subagent_id.is_none()
}

fn reply_ids(messages: &[TranscriptMessage]) -> impl Iterator<Item = &str> {
    messages
        .iter()
        .filter(|message| is_reply(message))
        .map(|message| message.local_id.as_str())
}

/// The order of a message in its pane's transcript, when it says so.
fn seq_of(message: &TranscriptMessage) -> Option<u64> {
    message.seq.parse().ok()
}

/// The replies of a transcript, as the updates that came since the last look. What the transcript
/// held when the diff was made is history and is not reported again, and neither is a reply that
/// is first seen from before the newest message the diff had seen: an earlier page of the
/// conversation merged in front ("Load earlier") is older than what is happening now.
#[derive(Debug, Clone, Default)]
pub struct ReplyDiff {
    seen: HashMap<String, (usize, bool)>,
    /// The highest `seq` of any message seen so far; none until one has been (the engine's first
    /// `seq` is 0, so a number cannot stand for "nothing").
    newest: Option<u64>,
}

impl ReplyDiff {
    pub fn with_history(history: &[TranscriptMessage]) -> Self {
        let seen = history
            .iter()
            .filter(|message| is_reply(message))
            .map(|message| {
                (
                    message.local_id.clone(),
                    (message.text.len(), message.complete),
                )
            })
            .collect();
        let newest = history.iter().filter_map(seq_of).max();
        Self { seen, newest }
    }

    /// Whether the reply `id` was seen before: a pane read again holds replies it had not.
    pub fn knows(&self, id: &str) -> bool {
        self.seen.contains_key(id)
    }

    /// The replies that grew or finished since the last call, in the order of the transcript.
    pub fn updates(&mut self, messages: &[TranscriptMessage]) -> Vec<PaneReply> {
        let mut changed = Vec::new();
        let before = self.newest;
        for message in messages {
            let seq = seq_of(message);
            self.newest = self.newest.max(seq);
            if !is_reply(message) {
                continue;
            }
            let now = (message.text.len(), message.complete);
            // The id is copied only for a reply seen for the first time: a look at a long
            // transcript every frame costs lookups, not allocations.
            match self.seen.get_mut(message.local_id.as_str()) {
                Some(known) if *known == now => continue,
                Some(known) => *known = now,
                None => {
                    self.seen.insert(message.local_id.clone(), now);
                    // First seen, but older than what was already there: history, not news.
                    if seq.zip(before).is_some_and(|(seq, before)| seq <= before) {
                        continue;
                    }
                }
            }
            if now.0 > 0 {
                changed.push(PaneReply {
                    id: message.local_id.clone(),
                    markdown: message.text.clone(),
                    is_final: message.complete,
                });
            }
        }
        changed
    }
}

/// Which updates of the replies are spoken. A reply that was in the transcript when the voice began
/// is history. A reply that was cancelled is never spoken, nor is anything else of the turn that
/// was cancelled: the loop knows no more than the ids it has seen, so the pane drops the messages
/// of that turn, new ids included, until the agent has left it (contract 20, section 3).
#[derive(Debug, Clone, Default)]
pub struct SpeechGate {
    skipped: HashSet<String>,
    cancelled_prompt: Option<String>,
}

impl SpeechGate {
    /// The voice begins: what the transcript holds is not said. A cancelled turn stays cancelled
    /// until the agent has left it, a voice that began in between included (`admits` forgets it).
    pub fn begin(&mut self, messages: &[TranscriptMessage]) {
        self.skipped.extend(reply_ids(messages).map(str::to_owned));
    }

    /// The pane was read again (a connection began, a session started): the replies it holds that
    /// `diff` had not seen are history, whatever they say, and are not spoken. A reply the voice was
    /// speaking stays in, and so does a cancellation: the voice goes on with what it knew.
    pub fn skip_unknown(&mut self, messages: &[TranscriptMessage], diff: &ReplyDiff) {
        self.skipped.extend(
            reply_ids(messages)
                .filter(|id| !diff.knows(id))
                .map(str::to_owned),
        );
    }

    /// The reply was cancelled while the agent ran `active_prompt` (none when it had finished).
    pub fn cancel(&mut self, messages: &[TranscriptMessage], active_prompt: Option<&str>) {
        self.skipped.extend(reply_ids(messages).map(str::to_owned));
        self.cancelled_prompt = active_prompt.map(str::to_owned);
    }

    pub fn admits(&mut self, id: &str, active_prompt: Option<&str>) -> bool {
        if let Some(cancelled) = &self.cancelled_prompt {
            if active_prompt == Some(cancelled.as_str()) {
                self.skipped.insert(id.to_owned());
            } else {
                self.cancelled_prompt = None;
            }
        }
        !self.skipped.contains(id)
    }
}
