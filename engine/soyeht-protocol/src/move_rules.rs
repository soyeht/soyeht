// Generated from contracts/protocol.json. Do not edit.
/// The names of the files a move never carries, because they look like secrets (contract 26,
/// section 5.4). A name is compared without regard to case, and `*` stands for any run of
/// characters, so `.env.*` is `.env.local`.
pub const SECRET_NAMES: [&str; 16] = [
    ".env",
    ".env.*",
    ".envrc",
    ".netrc",
    ".npmrc",
    ".pypirc",
    ".git-credentials",
    "id_*",
    "*.pem",
    "*.key",
    "*.p12",
    "*.pfx",
    "*.jks",
    "*.tfvars",
    "credentials*",
    "*.token",
];
