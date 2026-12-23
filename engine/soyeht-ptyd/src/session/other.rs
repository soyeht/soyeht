//! Systems whose supervisor starts with the session's values: nobody is asked.

use super::Answer;

#[derive(Default)]
pub(super) struct Manager {
    nothing: Answer,
}

impl Manager {
    pub(super) fn answer(&mut self) -> &Answer {
        &self.nothing
    }
}
