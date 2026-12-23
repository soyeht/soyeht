//! Text a remote engine sends that the window shows (contract 22, section 6): the machine's name
//! and user are scrubbed before they are drawn, by the rule of `soyeht_protocol::text`, which the
//! command line applies too.

pub use soyeht_protocol::text::scrub;
