use crate::GitEnvironment;
use std::time::Duration;

/// Every number the carry module obeys. The caller passes them: the crate holds none.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// An untracked file larger than this stays behind.
    pub file_bytes: u64,
    /// The most a bundle (and the estimate of the work) may weigh.
    pub git_bytes: u64,
    /// The most names a listing holds; the rest are counted.
    pub listed_files: usize,
    /// The longest name a listing holds; a longer one is cut.
    pub listed_name_bytes: usize,
    /// The deadline and the output budget of each git command.
    pub command: soyeht_process::Limits,
    /// The longest a fetch from the target's own origin may take.
    pub fetch_timeout: Duration,
}

/// Who the commits of a move are by. A person may have no identity configured, and the move
/// must not depend on one.
#[derive(Clone, Debug)]
pub struct Author {
    pub name: String,
    pub email: String,
}

/// The names, limits and identity every call of the carry module takes.
#[derive(Clone, Debug)]
pub struct Rules {
    pub limits: Limits,
    pub author: Author,
    secrets: SecretNames,
    /// Whether the machine writes names without regard to case, as the caller knows it for the
    /// folder it makes worktrees in. `None` is the fallback: the module asks the file system, by
    /// writing and removing a hidden file in the folder above the repository.
    pub fold_case: Option<bool>,
    /// Where git and the programs git starts are looked up.
    pub environment: GitEnvironment,
}

impl Rules {
    pub fn new<I, S>(
        limits: Limits,
        author: Author,
        secret_names: I,
        fold_case: Option<bool>,
        environment: GitEnvironment,
    ) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        Self {
            limits,
            author,
            secrets: SecretNames::new(secret_names),
            fold_case,
            environment,
        }
    }

    pub(super) fn is_secret(&self, path: &str) -> bool {
        self.secrets.matches(path)
    }
}

/// Patterns on a file's name, compared without regard to case. `*` matches any run of
/// characters, and a pattern holds nothing else special.
#[derive(Clone, Debug)]
struct SecretNames {
    patterns: Vec<String>,
}

impl SecretNames {
    fn new<I, S>(patterns: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        Self {
            patterns: patterns
                .into_iter()
                .map(|pattern| pattern.as_ref().to_lowercase())
                .collect(),
        }
    }

    /// The name is the last component of the path.
    fn matches(&self, path: &str) -> bool {
        let name = path.rsplit('/').next().unwrap_or(path).to_lowercase();
        self.patterns.iter().any(|pattern| glob(pattern, &name))
    }
}

fn glob(pattern: &str, text: &str) -> bool {
    let mut parts = pattern.split('*');
    let first = parts.next().unwrap_or_default();
    let Some(mut rest) = text.strip_prefix(first) else {
        return false;
    };
    let mut tail: Vec<&str> = parts.collect();
    let Some(last) = tail.pop() else {
        return rest.is_empty();
    };
    for part in tail {
        match rest.find(part) {
            Some(at) => rest = &rest[at + part.len()..],
            None => return false,
        }
    }
    rest.ends_with(last)
}

/// Names for a person to read: at most `listed_files` of them, each cut to `listed_name_bytes`,
/// and how many more there were.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Listing {
    pub names: Vec<String>,
    pub more: usize,
}

impl Listing {
    pub(super) fn of(mut names: Vec<String>, limits: &Limits) -> Self {
        names.sort();
        names.dedup();
        let more = names.len().saturating_sub(limits.listed_files);
        names.truncate(limits.listed_files);
        let names = names
            .iter()
            .map(|name| cut(name, limits.listed_name_bytes))
            .collect();
        Self { names, more }
    }
}

/// `name` cut to at most `bytes` bytes, at a character boundary.
pub(super) fn cut(name: &str, bytes: usize) -> String {
    let mut end = bytes.min(name.len());
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    name[..end].to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(patterns: &[&str]) -> SecretNames {
        SecretNames::new(patterns)
    }

    #[test]
    fn a_pattern_matches_the_name_without_regard_to_case() {
        let secrets = names(&[".env", ".env.*", "id_*", "*.pem", "credentials*"]);
        for hit in [
            ".env",
            ".ENV",
            "config/.Env.local",
            "a/b/ID_rsa",
            "x/Server.PEM",
            "Credentials.json",
            "credentials",
        ] {
            assert!(secrets.matches(hit), "{hit}");
        }
        for miss in [
            ".environment",
            "env",
            "idea",
            "pem",
            "dir.pem/readme",
            "a.pem.txt",
        ] {
            assert!(!secrets.matches(miss), "{miss}");
        }
    }

    #[test]
    fn a_star_in_the_middle_and_two_stars_work() {
        let secrets = names(&["a*b*c"]);
        assert!(secrets.matches("abc"));
        assert!(secrets.matches("aXbYc"));
        assert!(!secrets.matches("acb"));
        assert!(!secrets.matches("ab"));
    }

    #[test]
    fn a_listing_is_sorted_cut_and_counted() {
        let limits = Limits {
            file_bytes: 1,
            git_bytes: 1,
            listed_files: 2,
            listed_name_bytes: 4,
            command: soyeht_process::Limits::new(Duration::from_secs(1), 1),
            fetch_timeout: Duration::from_secs(1),
        };
        let listing = Listing::of(
            vec!["ccccc".into(), "aé".into(), "bbbbbb".into(), "aé".into()],
            &limits,
        );
        assert_eq!(listing.names, ["aé", "bbbb"]);
        assert_eq!(listing.more, 1);
        assert_eq!(cut("éé", 3), "é");
    }
}
