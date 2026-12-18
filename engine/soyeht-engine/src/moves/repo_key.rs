//! The repository key of an origin (contract 26, section 2): what the engine computes from the
//! `origin` remote to decide what to show. It is a hint, never a proof: git proves a repository
//! is the same one (section 5.2).
//!
//! The key is the lower-case host, then the whole path with every segment kept (so the subgroups
//! of a hosting service work) and with `.git` and a trailing `/` removed, from a URL or from the
//! `user@host:path` form, credentials dropped. An origin that is a local path is the canonical
//! path with the prefix `file:`, which is what a bare repository on one host gives.

use std::path::Path;

const LOCAL_PREFIX: &str = "file:";

/// The key of `origin`, a local path resolved with the platform's canonical form.
pub(crate) fn of(origin: &str) -> String {
    with(origin, |path| {
        soyeht_platform::fs::canonicalize(Path::new(path)).map_or_else(
            |_| path.to_owned(),
            |found| found.to_string_lossy().into_owned(),
        )
    })
}

/// The key of `origin`, a local path resolved by `canonical`.
fn with(origin: &str, canonical: impl Fn(&str) -> String) -> String {
    let origin = origin.trim();
    if let Some(path) = local_path(origin) {
        return format!("{LOCAL_PREFIX}{}", canonical(path));
    }
    let (host, path) = split(origin);
    let path = path.trim_matches('/');
    let path = path
        .strip_suffix(".git")
        .unwrap_or(path)
        .trim_end_matches('/');
    format!("{}/{path}", host.to_lowercase())
}

/// The origin as a person may read it: a URL without the user and password it was written with.
/// The `user@host:path` form has no scheme and no password, only a user name that is the
/// service's own (`git@host`), so it stays as it is.
pub(crate) fn without_credentials(origin: &str) -> String {
    let origin = origin.trim();
    let Some((scheme, rest)) = origin.split_once("://") else {
        return origin.to_owned();
    };
    if scheme.eq_ignore_ascii_case("file") {
        return origin.to_owned();
    }
    let (authority, path) = rest.split_once('/').map_or((rest, ""), |(a, p)| (a, p));
    let host = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    if path.is_empty() {
        format!("{scheme}://{host}")
    } else {
        format!("{scheme}://{host}/{path}")
    }
}

/// The path of an origin that names a folder of this machine, in the forms git accepts: an
/// absolute path, a `file://` URL, a path relative to where the repository is, or a Windows drive.
fn local_path(origin: &str) -> Option<&str> {
    if let Some(rest) = origin.strip_prefix("file://") {
        // `file://localhost/srv/x` and `file:///srv/x` both name `/srv/x`.
        return Some(rest.strip_prefix("localhost").unwrap_or(rest));
    }
    let drive = origin.as_bytes();
    let windows_drive = drive.len() > 2
        && drive[0].is_ascii_alphabetic()
        && drive[1] == b':'
        && (drive[2] == b'/' || drive[2] == b'\\');
    (origin.starts_with('/')
        || origin.starts_with("./")
        || origin.starts_with("../")
        || windows_drive)
        .then_some(origin)
}

/// The host and the path of an origin that is not a local folder: a URL with a scheme, or the
/// `[user@]host:path` form. A port in a URL is not part of the key, and nor is the user.
fn split(origin: &str) -> (&str, &str) {
    if let Some((_, rest)) = origin.split_once("://") {
        let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
        let host = authority
            .rsplit_once('@')
            .map_or(authority, |(_, host)| host);
        let host = host.split_once(':').map_or(host, |(name, _)| name);
        return (host, path);
    }
    let (authority, path) = origin.split_once(':').unwrap_or((origin, ""));
    let host = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    (host, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn vector() -> Value {
        serde_json::from_str(include_str!("../../../../contracts/vectors/move.json")).unwrap()
    }

    #[test]
    fn every_origin_of_the_vector_has_its_key() {
        for case in vector()["repoKeys"].as_array().unwrap() {
            let name = case["name"].as_str().unwrap();
            let canonical = case["canonical"].as_str();
            let key = with(case["origin"].as_str().unwrap(), |path| {
                canonical.unwrap_or(path).to_owned()
            });
            assert_eq!(key, case["repoKey"].as_str().unwrap(), "{name}");
        }
    }

    #[test]
    fn a_port_and_a_user_are_not_part_of_the_key() {
        let canonical = |path: &str| path.to_owned();
        for origin in [
            "ssh://git@example.com:2222/team/app.git",
            "https://token@example.com:8443/team/app",
            "git@example.com:team/app.git/",
        ] {
            assert_eq!(with(origin, canonical), "example.com/team/app", "{origin}");
        }
    }

    #[test]
    fn a_file_url_is_a_local_path() {
        let canonical = |path: &str| format!("/real{path}");
        assert_eq!(
            with("file:///srv/git/app.git", canonical),
            "file:/real/srv/git/app.git"
        );
        assert_eq!(
            with("file://localhost/srv/git/app.git", canonical),
            "file:/real/srv/git/app.git"
        );
    }

    #[test]
    fn the_origin_shown_has_no_credentials() {
        assert_eq!(
            without_credentials("https://person:secret@github.com/soyeht/soyeht.git"),
            "https://github.com/soyeht/soyeht.git"
        );
        assert_eq!(
            without_credentials("ssh://git@github.com:22/soyeht/soyeht.git"),
            "ssh://github.com:22/soyeht/soyeht.git"
        );
        assert_eq!(
            without_credentials("git@github.com:soyeht/soyeht.git"),
            "git@github.com:soyeht/soyeht.git"
        );
        assert_eq!(without_credentials("/srv/git/app.git"), "/srv/git/app.git");
        assert_eq!(
            without_credentials("https://github.com"),
            "https://github.com"
        );
    }
}
