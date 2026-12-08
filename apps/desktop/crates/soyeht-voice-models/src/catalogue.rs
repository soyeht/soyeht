//! The voice models, as the files that are downloaded, each at
//! a pinned address and checked against its size and its SHA-256 (the same discipline as the Apple
//! clients' `PinnedModelDownload.swift`). A new version of a file is a change to these numbers,
//! reviewed with its license (`scripts/third_party/models.json`).
//!
//! ADR 0166 names Silero VAD v5 and Smart Turn v3.2; the Apple clients run the CoreML conversions of
//! Silero 6.2.1 and Smart Turn 3.2. These are the ONNX files of the same two versions, which are not
//! the same files: the vectors (`contracts/vectors/voice-front-end.json`) are what the clients share.

/// One file to download, and what it must be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PinnedFile {
    /// The name it is kept under, in the folder of its model.
    pub name: &'static str,
    pub url: &'static str,
    pub size: u64,
    pub sha256: &'static str,
}

/// A model that the person installs: opt-in, nothing is downloaded before they say so.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PinnedModel {
    pub id: &'static str,
    pub name: &'static str,
    /// The folder of the model under the store's root; it names the version.
    pub directory: &'static str,
    /// The SPDX identifier of the license, and where its text is.
    pub license: &'static str,
    pub license_url: &'static str,
    pub commercial_use: bool,
    pub size_description: &'static str,
    /// The files of the model; the first is the one the runtime loads, and the model is installed
    /// only when every one of them is.
    pub files: &'static [PinnedFile],
}

/// Silero VAD 6.2.1 (MIT): the speech probability of every 32 ms of audio. The file is the one of the
/// project's own repository at the commit of its `v6.2.1` tag.
pub const SILERO_VAD: PinnedModel = PinnedModel {
    id: "silero",
    name: "Silero VAD",
    directory: "silero-vad-6.2.1",
    license: "MIT",
    license_url: "https://opensource.org/license/mit",
    commercial_use: true,
    size_description: "about 2 MB",
    files: &[PinnedFile {
        name: "silero_vad.onnx",
        url: "https://raw.githubusercontent.com/snakers4/silero-vad/7e30209a3e901f9842f81b225f3e93d8199902b1/src/silero_vad/data/silero_vad.onnx",
        size: 2_327_524,
        sha256: "1a153a22f4509e292a94e67d6f9b85e8deb25b4988682b7e174c65279d8788e3",
    }],
};

/// Smart Turn 3.2 (BSD-2-Clause): the probability that the person has finished, read from the last
/// eight seconds. The CPU file of the model repository (int8, about 8 MB) at a pinned commit.
pub const SMART_TURN: PinnedModel = PinnedModel {
    id: "smart-turn",
    name: "Smart Turn",
    directory: "smart-turn-3.2",
    license: "BSD-2-Clause",
    license_url: "https://opensource.org/license/bsd-2-clause",
    commercial_use: true,
    size_description: "about 9 MB",
    files: &[PinnedFile {
        name: "smart-turn-v3.2-cpu.onnx",
        url: "https://huggingface.co/pipecat-ai/smart-turn-v3/resolve/f766f81d3cfdf7737ac64aad813d91bbfd56bf93/smart-turn-v3.2-cpu.onnx",
        size: 8_679_182,
        sha256: "2bb026316b14a660486a75b1733cd3fbab8c2fd0314dc9af7be49f8cca967e4f",
    }],
};

// The ONNX Runtime the models run on is `soyeht-onnx-runtime`'s: its pins are
// `scripts/third_party/onnxruntime.json`, one source for the avatar build and these models.

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_pin_is_a_sha256_and_a_model_address_names_a_commit_not_a_branch() {
        let is_sha256 =
            |hash: &str| hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit());
        let models = [
            SILERO_VAD,
            SMART_TURN,
            crate::speech_catalogue::WHISPER_SMALL,
            crate::speech_catalogue::KOKORO,
        ];
        for model in &models {
            for file in model.files {
                assert!(is_sha256(file.sha256), "{}", file.name);
                assert!(file.url.starts_with("https://"), "{}", file.name);
                // A branch moves under the pin; a commit is forty hexadecimal digits in the address.
                let at_a_commit = file.url.split('/').any(|part| {
                    part.len() == 40 && part.bytes().all(|byte| byte.is_ascii_hexdigit())
                });
                assert!(at_a_commit, "{}", file.name);
            }
            let mut names: Vec<_> = model.files.iter().map(|file| file.name).collect();
            names.sort_unstable();
            names.dedup();
            assert_eq!(names.len(), model.files.len(), "{}", model.id);
        }
    }
}
