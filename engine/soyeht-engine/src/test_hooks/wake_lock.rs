//! A wake lock that keeps nothing awake, on a computer on mains power: a test of the running
//! engine sees what it would hold without touching the machine it runs on.

use crate::keep_awake::{Applied, AwakePort};
use soyeht_platform::power::{Error, Source};

pub(super) struct StandIn;

impl AwakePort for StandIn {
    fn apply(&mut self, hold: bool) -> Result<Applied, Error> {
        Ok(Applied {
            held: hold,
            lid_covered: hold,
        })
    }

    fn source(&mut self) -> Source {
        Source::MAINS
    }
}
