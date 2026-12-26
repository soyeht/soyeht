//! What a web pane says of who is driving it: the Mac's `WebControlBadge`, with the `badges` of
//! `contracts/vectors/web-control.json`.

use soyeht_protocol::{
    client_policy::{WEB_AGENT_DRIVING, WEB_AGENT_DRIVING_NO_HOST},
    web::host_of,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Badge {
    Nothing,
    /// The person took the pane from an agent: the hand-back button.
    YourTurn,
    /// An agent drives the pane, in these words.
    AgentDriving(String),
}

impl Badge {
    /// The site named is the one the engine said, else the one of the page's address.
    pub fn of(
        person_has_control: bool,
        agent_active: bool,
        domain: Option<&str>,
        address: &str,
    ) -> Self {
        if person_has_control {
            return Self::YourTurn;
        }
        if !agent_active {
            return Self::Nothing;
        }
        let host = domain.map(str::to_owned).or_else(|| host_of(address));
        let host = host.as_deref().unwrap_or(WEB_AGENT_DRIVING_NO_HOST);
        Self::AgentDriving(WEB_AGENT_DRIVING.replace("{host}", host))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::cases;

    #[test]
    fn the_pane_says_who_drives_it_as_the_vector_says() {
        let all = cases("web-control", "badges");
        assert!(!all.is_empty());
        for case in all {
            let badge = Badge::of(
                case["personHasControl"].as_bool().unwrap(),
                case["agentActive"].as_bool().unwrap(),
                case["domain"].as_str(),
                case["address"].as_str().unwrap(),
            );
            let expected = match case["badge"].as_str().unwrap() {
                "none" => Badge::Nothing,
                "yourTurn" => Badge::YourTurn,
                "agentDriving" => Badge::AgentDriving(case["text"].as_str().unwrap().to_owned()),
                other => panic!("unknown badge {other}"),
            };
            assert_eq!(badge, expected, "{}", case["name"]);
        }
    }
}
