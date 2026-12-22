//! A link to an address of a remote machine's own (contract 22, section 7, rule 5). `localhost`
//! and the loopback addresses name the computer the program runs on, and in a remote terminal or a
//! remote agent's reply that is not this one.
//!
//! The address is read the way a browser reads it (the WHATWG URL rules, the `url` crate), so the
//! spellings a browser accepts for the same host are the same host here: `127.1`, `2130706433`,
//! `0x7f.0.0.1`, `0177.0.0.1`, `0`, `%6c%6f%63%61%6c%68%6f%73%74`, a full-width `ｌｏｃａｌｈｏｓｔ`,
//! `\` read as `/`, and credentials before the last `@`.

use soyeht_protocol::client_policy;
use std::net::{Ipv4Addr, Ipv6Addr};
use url::{Host, Url};

/// What a click on `address` does in a pane of a machine that is not this computer: the words for
/// where the address is when it is the machine's own, none when it can open here.
pub fn remote_own_address(address: &str) -> Option<&'static str> {
    // Text the URL rules reject names no host, so it is no address of the machine's own; nothing
    // opens it either, so there is no link here to refuse.
    let url = Url::parse(address).ok()?;
    let own = match url.host()? {
        Host::Domain(name) => is_own_name(name),
        Host::Ipv4(address) => is_own_v4(address),
        Host::Ipv6(address) => is_own_v6(address),
    };
    own.then_some(client_policy::MACHINE_LOCAL_ADDRESS)
}

/// `localhost` and every name under it name the machine. The parser has lower-cased the name and
/// removed what does not belong to it; a trailing dot is the same name.
fn is_own_name(name: &str) -> bool {
    let name = name.trim_end_matches('.');
    name == "localhost" || name.ends_with(".localhost")
}

/// The loopback network, the unspecified address and the rest of `0.0.0.0/8`, which reach the
/// machine's own services, and the link-local range, which is the machine's own link and never a
/// remote machine's service this computer could mean.
fn is_own_v4(address: Ipv4Addr) -> bool {
    address.is_loopback() || address.octets()[0] == 0 || address.is_link_local()
}

/// The same for IPv6: loopback, unspecified, link-local (`fe80::/10`), and an IPv4 address carried
/// in IPv6 (`::ffff:a.b.c.d`) that is one of the above.
fn is_own_v6(address: Ipv6Addr) -> bool {
    address.is_loopback()
        || address.is_unspecified()
        || address.is_unicast_link_local()
        || address.to_ipv4_mapped().is_some_and(is_own_v4)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::cases;

    #[test]
    fn a_remote_machines_own_address_is_not_opened_here_and_any_other_is() {
        for case in cases("own-address", "addresses") {
            let address = case["address"].as_str().unwrap();
            let expected = case["own"].as_bool().unwrap();
            assert_eq!(
                remote_own_address(address),
                expected.then_some(client_policy::MACHINE_LOCAL_ADDRESS),
                "{case}"
            );
        }
    }
}
