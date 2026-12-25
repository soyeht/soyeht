//! Git LFS keeps a large file's content on a server and a small pointer in the repository. A
//! pointer that only this machine has points at content only this machine can give, so the move
//! refuses it; a pointer the arrival holds is the person's to fetch, and they are told. Nothing
//! here starts `git lfs`: the pointers are read as text.

use super::{Refusal, Result, git::Git, git::names_of, rules::Rules, source::Source};
use soyeht_platform::log;
use std::{fs, io::ErrorKind, net::Ipv6Addr, path::Path};

const POINTER_START: &[u8] = b"version https://git-lfs.github.com/spec/v1";
/// A pointer is a few lines; a blob larger than this is not one.
const POINTER_BYTES: u64 = 1024;

/// Refuses a move that would carry LFS content the remote does not have: a changed file that an
/// attribute hands to LFS (its clean filter is off, so the pointer would never be made), or a
/// pointer in a commit the remote lacks.
pub(super) fn check(source: &Source, changed: &[String]) -> Result<()> {
    if uses_lfs(source, changed)? || unpushed_pointer(source)? {
        return Err(Refusal::LfsUnpushed.into());
    }
    Ok(())
}

fn uses_lfs(source: &Source, changed: &[String]) -> Result<bool> {
    let present: Vec<&String> = changed
        .iter()
        .filter(|path| fs::symlink_metadata(source.git.root().join(path)).is_ok())
        .collect();
    if present.is_empty() {
        return Ok(false);
    }
    let mut input = Vec::new();
    for path in present {
        input.extend_from_slice(path.as_bytes());
        input.push(0);
    }
    Ok(!handed_to_lfs(&source.git, input)?.is_empty())
}

/// Of the NUL-terminated `paths`, those an attribute hands to Git LFS.
fn handed_to_lfs(git: &Git, paths: Vec<u8>) -> Result<Vec<String>> {
    let printed = git
        .call(["check-attr", "-z", "--stdin", "filter"])
        .input(paths)
        .run()?;
    let fields: Vec<&[u8]> = printed.stdout.split(|byte| *byte == 0).collect();
    let mut found = Vec::new();
    for entry in fields.chunks(3) {
        if entry.get(2) == Some(&&b"lfs"[..]) {
            found.extend(names_of(entry[0])?);
        }
    }
    Ok(found)
}

/// What a checkout that downloads nothing left for the person to fetch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LfsLeft {
    /// The host the project's `.lfsconfig` names as the server, when it names one that can be
    /// shown without doubt. It is what the file asks for: the target's own git configuration can
    /// override it, and is not read.
    pub server: Option<String>,
}

/// Whether `worktree` holds Git LFS pointers where its files should be, as an arrival's does.
pub fn pointers_left(worktree: &Path, rules: &Rules) -> Result<Option<LfsLeft>> {
    let worktree = soyeht_platform::fs::canonicalize(worktree)?;
    let git = Git::open_arrival(&worktree, rules.environment, rules.limits.command)?;
    // Untracked files too: what was new on the source arrives untracked.
    let present = git
        .call([
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
        ])
        .run()?;
    if present.stdout.is_empty() {
        return Ok(None);
    }
    let held = handed_to_lfs(&git, present.stdout)?
        .iter()
        .any(|path| is_pointer(&worktree.join(path)));
    if !held {
        return Ok(None);
    }
    Ok(Some(LfsLeft {
        // The pointers are told whatever the project's file holds: the words for a server that
        // is not named say how to see it.
        server: server_of(&git).unwrap_or_else(|error| {
            log::failure("engine.move_lfs_server_not_read", &error);
            None
        }),
    }))
}

/// A file that cannot be read, or is not a file, is not a pointer.
fn is_pointer(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| meta.is_file() && meta.len() <= POINTER_BYTES)
        && fs::read(path).is_ok_and(|content| content.starts_with(POINTER_START))
}

/// The host of the address the project's `.lfsconfig` gives `git lfs pull`, taken from where
/// git-lfs 3.7 takes the file: the worktree, else the index, else `HEAD`.
fn server_of(git: &Git) -> Result<Option<String>> {
    let sources: &[[&str; 2]] = match fs::symlink_metadata(git.root().join(".lfsconfig")) {
        Ok(meta) if meta.is_file() => &[["--file", ".lfsconfig"]],
        Err(error) if error.kind() == ErrorKind::NotFound => {
            &[["--blob", ":.lfsconfig"], ["--blob", "HEAD:.lfsconfig"]]
        }
        // A link or a folder: git-lfs follows a link, to a file that is not shown here.
        _ => return Ok(None),
    };
    for &[kind, name] in sources {
        // With the includes, as git-lfs reads it.
        let listed = git
            .call(["config", "--includes", kind, name, "--list"])
            .run_any()?;
        if listed.status.success() {
            let listing = String::from_utf8_lossy(&listed.stdout);
            return Ok(address_in(&listing).and_then(host_of));
        }
    }
    Ok(None)
}

/// The `lfs.url` in what `git config --list` prints, read line by line as git-lfs reads it: a
/// value with a line break gives lines of its own, and the last one wins. git-lfs asks it for
/// every remote. A remote's own `lfsurl` is asked only when the branch follows that remote, so
/// it names no host here.
fn address_in(listing: &str) -> Option<&str> {
    listing
        .split('\n')
        .filter_map(|line| line.strip_prefix("lfs.url="))
        .next_back()
}

/// The schemes git-lfs reads as a URL. It takes the first word of any other as an ssh host.
const URL_SCHEMES: [&str; 6] = ["https", "http", "ssh", "git+ssh", "ssh+git", "git"];

/// The longest name a host can have, with its port.
const HOST_CHARACTERS: usize = 253;

/// The host (and port) of a Git LFS address, as the person reads where a request goes: a URL, or
/// the `user@host:path` form of ssh. An address that could be read as more than one host gives
/// none.
fn host_of(address: &str) -> Option<String> {
    // git-lfs contacts nobody for an escape it cannot read.
    if !address
        .bytes()
        .all(|byte| byte.is_ascii_graphic() && byte != b'%')
    {
        return None;
    }
    let (user, host) = match address.split_once("://") {
        Some((scheme, rest)) => {
            URL_SCHEMES
                .iter()
                .find(|known| known.eq_ignore_ascii_case(scheme))?;
            let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
            authority.rsplit_once('@').unwrap_or(("", authority))
        }
        None => {
            let (before, path) = address.split_once(':')?;
            if path.contains(['@', ':']) || before.contains('/') {
                return None;
            }
            let (user, host) = before.split_once('@').unwrap_or(("", before));
            // A single letter is a drive, and `https:x` is a URL to git-lfs.
            let scheme = URL_SCHEMES
                .iter()
                .chain(&["file"])
                .any(|known| known.eq_ignore_ascii_case(host));
            (user, Some(host).filter(|host| host.len() > 1 && !scheme)?)
        }
    };
    let plain_user = user.chars().all(|character| {
        character.is_ascii_alphanumeric() || "-._~!$&'()*+,;=:".contains(character)
    });
    (plain_user && host.len() <= HOST_CHARACTERS && is_host(host)).then(|| host.to_owned())
}

/// Whether `host` is a name or a bracketed address, with or without a port.
fn is_host(host: &str) -> bool {
    let (name, port, others) = match host.strip_prefix('[') {
        Some(bracketed) => {
            // git-lfs takes only an IPv6 address in brackets, and reads another host otherwise.
            let address = bracketed
                .split_once(']')
                .filter(|(name, _)| name.parse::<Ipv6Addr>().is_ok());
            let Some((name, port)) = address else {
                return false;
            };
            (name, port, ":.")
        }
        None => {
            let (name, port) = host.split_at(host.find(':').unwrap_or(host.len()));
            (name, port, "-._")
        }
    };
    let digits = |digits: &str| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit());
    !name.is_empty()
        && name
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || others.contains(character))
        && (port.is_empty() || port.strip_prefix(':').is_some_and(digits))
}

fn unpushed_pointer(source: &Source) -> Result<bool> {
    let listed = source
        .git
        .call([
            "rev-list",
            "--objects",
            &source.head,
            "--not",
            "--remotes=origin",
        ])
        .run()?;
    let mut names = Vec::new();
    for line in listed.stdout.split(|byte| *byte == b'\n') {
        let id = line.split(|byte| *byte == b' ').next().unwrap_or_default();
        names.extend_from_slice(id);
        names.push(b'\n');
    }
    let sizes = source
        .git
        .call([
            "cat-file",
            "--batch-check=%(objecttype) %(objectsize) %(objectname)",
        ])
        .input(names)
        .run()?;
    let mut small = Vec::new();
    for line in String::from_utf8_lossy(&sizes.stdout).lines() {
        let mut fields = line.split(' ');
        let (Some("blob"), Some(size), Some(id)) = (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        if size.parse::<u64>().is_ok_and(|size| size <= POINTER_BYTES) {
            small.extend_from_slice(id.as_bytes());
            small.push(b'\n');
        }
    }
    if small.is_empty() {
        return Ok(false);
    }
    let bodies = source
        .git
        .call(["cat-file", "--batch"])
        .input(small)
        .run()?;
    Ok(any_pointer(&bodies.stdout))
}

/// Whether one body of `cat-file --batch` output (`<id> blob <size>`, the content, a newline)
/// starts a pointer.
fn any_pointer(mut rest: &[u8]) -> bool {
    while let Some(newline) = rest.iter().position(|byte| *byte == b'\n') {
        let size = String::from_utf8_lossy(&rest[..newline])
            .split(' ')
            .nth(2)
            .and_then(|size| size.parse::<usize>().ok());
        let (Some(size), Some(body)) = (size, rest.get(newline + 1..)) else {
            return false;
        };
        let Some(content) = body.get(..size) else {
            return false;
        };
        if content.starts_with(POINTER_START) {
            return true;
        }
        rest = body.get(size + 1..).unwrap_or_default();
    }
    false
}

#[cfg(test)]
mod tests {
    use super::{address_in, host_of};

    #[test]
    fn the_host_of_an_address_is_what_a_request_would_reach_or_nothing() {
        for (address, host) in [
            (
                "https://token@files.example.invalid:8443/repo?x=1",
                Some("files.example.invalid:8443"),
            ),
            (
                "HTTPS://Files.example.invalid/",
                Some("Files.example.invalid"),
            ),
            ("http://[::1]:8443/store", Some("[::1]:8443")),
            ("ssh://git@host.example/org/repo", Some("host.example")),
            ("git@host.example:org/repo", Some("host.example")),
            ("host.example:org/repo", Some("host.example")),
            ("http://good.example@evil.example/", Some("evil.example")),
            // More than one host could be read out of these.
            ("evil.example:x\nhttps://good.example/", None),
            ("a:b@evil.example:repo", None),
            ("user@a@evil.example:repo", None),
            ("https://a@good.example@evil.example/", None),
            ("https://good.example\\@evil.example/", None),
            ("foo://bar.example/", None),
            ("x:y://bar.example/", None),
            ("ext::sh", None),
            ("C:\\store", None),
            ("https:evil.example", None),
            ("file:store", None),
            ("https://:8443/", None),
            ("https://files.example.invalid:x/", None),
            ("https://[::1/", None),
            ("https://[evil.example]/", None),
            ("https://[1.2.3.4]/", None),
            ("https://good.example/%zz", None),
            ("https://good.example/x#%zz", None),
            ("ssh://good.example/%zz", None),
            ("https://\u{e9}vil.example/", None),
            ("https://a b.example/", None),
            ("https://%65vil.example/", None),
            ("file:///var/store", None),
            ("../store", None),
            ("./a:b", None),
            ("/var/a:b", None),
            ("", None),
        ] {
            assert_eq!(host_of(address).as_deref(), host, "{address}");
        }
        let long = format!("https://{}.example/", "a".repeat(250));
        assert_eq!(host_of(&long), None, "a name cut short is another name");
    }

    #[test]
    fn the_address_is_the_one_git_lfs_takes_from_the_listing() {
        for (listing, address) in [
            ("lfs.url=https://a/\n", Some("https://a/")),
            (
                "lfs.url=https://a/\nlfs.url=https://b/\n",
                Some("https://b/"),
            ),
            // A value with a line break: git-lfs reads its second line as a setting.
            (
                "lfs.url=https://a/\nx.y=\nlfs.url=https://b/\n",
                Some("https://b/"),
            ),
            (
                "remote.origin.lfsurl=https://o/\nlfs.url=https://a/\n",
                Some("https://a/"),
            ),
            ("remote.origin.lfsurl=https://o/\n", None),
            ("lfs.locksverify=false\n", None),
        ] {
            assert_eq!(address_in(listing), address, "{listing}");
        }
    }
}
