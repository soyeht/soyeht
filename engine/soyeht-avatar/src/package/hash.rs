//! The hash of a package (contract 19 section 7): the one formula the program that builds a package
//! and the engine that checks the report of that program share.

use sha2::{Digest, Sha256};

/// The hash of a package: the SHA-256 of the lines `path`, then the SHA-256 of the file, of every
/// file in the order of their paths. It changes when any byte of any file does. `files` are each
/// file's path and its SHA-256 as lowercase hexadecimal, in any order.
pub fn package_hash<'a>(files: impl IntoIterator<Item = (&'a str, &'a str)>) -> String {
    let mut lines: Vec<(&str, &str)> = files.into_iter().collect();
    lines.sort_unstable();
    let listing: String = lines
        .iter()
        .map(|(path, sha256)| format!("{path}\n{sha256}\n"))
        .collect();
    sha256_hex(listing.as_bytes())
}

/// The SHA-256 of `bytes` as lowercase hexadecimal.
pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_order_the_files_come_in_does_not_change_the_hash_and_a_byte_does() {
        let a = ("a.png", "00");
        let b = ("avatar.json", "ff");
        assert_eq!(package_hash([a, b]), package_hash([b, a]));
        assert_ne!(
            package_hash([a, b]),
            package_hash([a, ("avatar.json", "fe")])
        );
    }
}
