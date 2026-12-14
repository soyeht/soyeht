//! A link to an address of a remote machine's own (contract 22, section 7, rule 5). `localhost` and
//! the loopback addresses name the computer the program runs on, and in a remote terminal or a
//! remote agent's reply that is not this one.

use soyeht_protocol::client_policy;
use std::net::IpAddr;

/// What a click on `address` does in a pane of a machine that is not this computer: the words for
/// where the address is when it is the machine's own, none when it can open here.
pub fn remote_own_address(address: &str) -> Option<&'static str> {
    is_own(host_of(address)?).then_some(client_policy::MACHINE_LOCAL_ADDRESS)
}

/// The host of `address`: what comes after the scheme and any credentials, before the port, the
/// path, the query or the fragment.
fn host_of(address: &str) -> Option<&str> {
    let (_, rest) = address.split_once("://")?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..end];
    let host = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    match host.strip_prefix('[') {
        Some(bracketed) => bracketed.split_once(']').map(|(inside, _)| inside),
        None => Some(host.split_once(':').map_or(host, |(name, _)| name)),
    }
}

fn is_own(host: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if host == "localhost" || host.ends_with(".localhost") {
        return true;
    }
    match host.parse::<IpAddr>() {
        Ok(IpAddr::V4(address)) => address.is_loopback() || address.is_unspecified(),
        Ok(IpAddr::V6(address)) => {
            address.is_loopback()
                || address.is_unspecified()
                || address
                    .to_ipv4_mapped()
                    .is_some_and(|mapped| mapped.is_loopback())
        }
        Err(_) => false,
    }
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
