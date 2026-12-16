//! The vectors of the fetch rules, `avatar-package-fetch.json`: what a client checks of the listing
//! of a package and of each file it reads, before it keeps them. The Swift clients pass the file too.

use serde_json::{Value, json};

use super::read;
use crate::package::limits::{MAX_DOCUMENT_BYTES, MAX_FILE_BYTES, MAX_FILES, MAX_TOTAL_BYTES};
use crate::package::{Entry, FetchError, check_file, check_listing};

fn text(value: &Value, key: &str) -> String {
    value[key].as_str().unwrap_or_default().to_owned()
}

fn entries(files: &Value) -> Result<Vec<Entry>, FetchError> {
    let list = files.as_array().map_or(&[][..], Vec::as_slice);
    list.iter()
        .map(|f| Entry::from_wire(&text(f, "path"), &text(f, "bytes"), &text(f, "sha256")))
        .collect()
}

fn kind<T>(outcome: Result<T, FetchError>) -> &'static str {
    outcome.map_or_else(FetchError::kind, |_| "ok")
}

#[test]
fn vectors_fetch_file_matches_the_rules() {
    let file = read("avatar-package-fetch.json");
    let limits = json!({
        "files": MAX_FILES + 1,
        "fileBytes": MAX_FILE_BYTES,
        "documentBytes": MAX_DOCUMENT_BYTES,
        "pictureBytes": MAX_TOTAL_BYTES,
    });
    assert_eq!(file["limits"], limits);
    for case in file["listing"].as_array().expect("listing") {
        let wanted = text(case, "packageHash");
        let got = kind(entries(&case["files"]).and_then(|files| check_listing(&wanted, &files)));
        assert_eq!(got, case["expect"], "listing / {}", case["name"]);
    }
    for case in file["file"].as_array().expect("file") {
        let entry = entries(&json!([case["entry"]]))
            .expect("an entry")
            .remove(0);
        let got = kind(check_file(&entry, text(case, "data").as_bytes()));
        assert_eq!(got, case["expect"], "file / {}", case["name"]);
    }
}
