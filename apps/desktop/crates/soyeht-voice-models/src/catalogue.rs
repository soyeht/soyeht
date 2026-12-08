//! The two voice models and the ONNX Runtime they run on, as the files that are downloaded, each at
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

/// One file of a wheel, and what it must be once taken out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WheelEntry {
    /// Its path inside the wheel.
    pub path: &'static str,
    pub name: &'static str,
    pub size: u64,
    pub sha256: &'static str,
}

/// The ONNX Runtime (MIT) of one system: the wheel of the project's own `onnxruntime` package on the
/// Python Package Index, which holds the runtime's library, its license and its notices. Only those
/// three files are taken out of it, and each is checked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PinnedRuntime {
    pub wheel: PinnedFile,
    /// The library, which `ort` loads, then the license and the third-party notices that go with it.
    pub library: WheelEntry,
    pub notices: [WheelEntry; 2],
}

/// The folder of the runtime under the store's root; it names the version.
pub const RUNTIME_DIRECTORY: &str = "onnxruntime-1.32.0";
pub const RUNTIME_NAME: &str = "ONNX Runtime";
pub const RUNTIME_LICENSE: &str = "MIT";
pub const RUNTIME_LICENSE_URL: &str = "https://opensource.org/license/mit";

/// The license and the notices of the Linux wheels, which are the same file in both of them.
#[cfg(target_os = "linux")]
const LINUX_NOTICES: [WheelEntry; 2] = [
    WheelEntry {
        path: "onnxruntime/LICENSE",
        name: "LICENSE",
        size: 1_073,
        sha256: "2f07c72751aed99790b8a4869cf2311df85a860b22ded05fa22803587a48922c",
    },
    WheelEntry {
        path: "onnxruntime/ThirdPartyNotices.txt",
        name: "ThirdPartyNotices.txt",
        size: 334_795,
        sha256: "d8696258afcf9df7827a5e01d6b6d55ee9b461b4e82020f5f48242deb9cc2270",
    },
];

/// The same for the Windows wheels.
#[cfg(windows)]
const WINDOWS_NOTICES: [WheelEntry; 2] = [
    WheelEntry {
        path: "onnxruntime/LICENSE",
        name: "LICENSE",
        size: 1_094,
        sha256: "c250d6278f0b47a6439fb7592b08b58a55eb9f535aa49a1db63211c3f982b674",
    },
    WheelEntry {
        path: "onnxruntime/ThirdPartyNotices.txt",
        name: "ThirdPartyNotices.txt",
        size: 341_120,
        sha256: "bf8073fd6a112ac2a656bb60799652127e881689e51d37ad20df446cd5188b2d",
    },
];

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
pub const RUNTIME: Option<PinnedRuntime> = Some(PinnedRuntime {
    wheel: PinnedFile {
        name: "onnxruntime-1.32.0-linux-x86_64.whl",
        url: "https://files.pythonhosted.org/packages/92/74/1f7c51522822e93aa91f633ebcd75688e2deebeca5901b2e6da8a8c5ad7c/onnxruntime-1.32.0-cp313-cp313-manylinux_2_28_x86_64.whl",
        size: 27_780_404,
        sha256: "02ea12a28c069ea8510093d95a7f6ff8126bfd9fc5c0d3381c03b80fb2b424ba",
    },
    library: WheelEntry {
        path: "onnxruntime/capi/libonnxruntime.so.1.32.0",
        name: "libonnxruntime.so.1.32.0",
        size: 34_824_680,
        sha256: "6c1585d1bbf45b0712ea4a21b705c5fcb4ba04ff2e30f1fbf81a49faf658638f",
    },
    notices: LINUX_NOTICES,
});

#[cfg(all(target_os = "linux", target_arch = "aarch64"))]
pub const RUNTIME: Option<PinnedRuntime> = Some(PinnedRuntime {
    wheel: PinnedFile {
        name: "onnxruntime-1.32.0-linux-aarch64.whl",
        url: "https://files.pythonhosted.org/packages/96/c7/26be6be3ebe42597a521645a7bb18701ce0716af87af0cd2c9281d2e84a5/onnxruntime-1.32.0-cp313-cp313-manylinux_2_28_aarch64.whl",
        size: 23_195_811,
        sha256: "54d02baff2df38777b4c3cc7af326406fe8b8a48f54720f4c446d2d327920a79",
    },
    library: WheelEntry {
        path: "onnxruntime/capi/libonnxruntime.so.1.32.0",
        name: "libonnxruntime.so.1.32.0",
        size: 27_165_936,
        sha256: "49852228a93995158b2a813d4df487d47a1b76b0eaa894507ef49e91b6d7954a",
    },
    notices: LINUX_NOTICES,
});

#[cfg(all(windows, target_arch = "x86_64"))]
pub const RUNTIME: Option<PinnedRuntime> = Some(PinnedRuntime {
    wheel: PinnedFile {
        name: "onnxruntime-1.32.0-win-x86_64.whl",
        url: "https://files.pythonhosted.org/packages/6f/ee/a776ccc71ba54de3739c20c7c815d9695c55db1d08e2b3c621452676c23f/onnxruntime-1.32.0-cp313-cp313-win_amd64.whl",
        size: 16_697_937,
        sha256: "c7f9aa98036ba2a47aa041a4a8c6d0a1f7bfe1bde44c131dcd15ce334f2f148d",
    },
    library: WheelEntry {
        path: "onnxruntime/capi/onnxruntime.dll",
        name: "onnxruntime.dll",
        size: 22_668_600,
        sha256: "bf0927ca8efb68ad67f6cad3851641dc78e21a687a3fd959ae262d3252e9fa0a",
    },
    notices: WINDOWS_NOTICES,
});

#[cfg(all(windows, target_arch = "aarch64"))]
pub const RUNTIME: Option<PinnedRuntime> = Some(PinnedRuntime {
    wheel: PinnedFile {
        name: "onnxruntime-1.32.0-win-arm64.whl",
        url: "https://files.pythonhosted.org/packages/9b/08/9474c3f1a098da173cfd91047e1c6badaf0cfb4f5bd5598c54581a24c6d2/onnxruntime-1.32.0-cp313-cp313-win_arm64.whl",
        size: 16_030_922,
        sha256: "29e4b0fdd3bea834ace358bd8c48641266ec327f730363ab0ab5d0ca574d38fe",
    },
    library: WheelEntry {
        path: "onnxruntime/capi/onnxruntime.dll",
        name: "onnxruntime.dll",
        size: 20_798_776,
        sha256: "c8121a5c99f7b07f3f9b4fd0ce0843d27a3446763644b1e9860b797bb2ded94f",
    },
    notices: WINDOWS_NOTICES,
});

/// A system with no pinned runtime (the Mac this is developed on) cannot install one.
#[cfg(not(any(
    all(
        target_os = "linux",
        any(target_arch = "x86_64", target_arch = "aarch64")
    ),
    all(windows, any(target_arch = "x86_64", target_arch = "aarch64"))
)))]
pub const RUNTIME: Option<PinnedRuntime> = None;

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
        if let Some(runtime) = RUNTIME {
            assert!(
                runtime
                    .wheel
                    .url
                    .starts_with("https://files.pythonhosted.org/")
            );
            for hash in [runtime.wheel.sha256, runtime.library.sha256]
                .into_iter()
                .chain(runtime.notices.iter().map(|entry| entry.sha256))
            {
                assert!(is_sha256(hash));
            }
        }
    }
}
