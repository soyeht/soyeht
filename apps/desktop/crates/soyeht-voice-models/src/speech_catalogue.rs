//! The pinned files of the two speech models: Whisper small, which listens, and Kokoro, which speaks
//! (ADR 0166, slice 8b). The same discipline as `catalogue`: each file is fetched at a pinned address
//! (a commit, never a branch) and kept only with the size and the SHA-256 written here; a new version
//! is a change to these numbers, reviewed with its license (`scripts/third_party/models.json`).
//!
//! - Whisper small (OpenAI, 244 million parameters, trained on 99 languages) as the int8 ONNX files of
//!   the `onnx-community/whisper-small` export: the encoder, the decoder with its cache, the
//!   tokenizer and the two small configuration files that name the special tokens and the shapes.
//!   It is the smallest Whisper whose Portuguese is good enough (`docs/contracts/20-voice-loop.md`
//!   gives the comparison with the base model).
//! - Kokoro 82M v1.0 (hexgrad, Apache-2.0) as the 8-bit ONNX file of the `onnx-community` export, its
//!   token table, the 28 English voices, and the pronunciation dictionaries of misaki (Apache-2.0) at
//!   a pinned commit: the American and the British gold and silver lists.

use crate::catalogue::{PinnedFile, PinnedModel};

pub const WHISPER_SMALL: PinnedModel = PinnedModel {
    id: "whisper-small",
    name: "Whisper (small)",
    directory: "whisper-small-int8-36050c46",
    license: "MIT",
    license_url: "https://github.com/openai/whisper/blob/main/LICENSE",
    commercial_use: true,
    size_description: "about 250 MB",
    files: &[
        PinnedFile {
            name: "encoder_model_int8.onnx",
            url: "https://huggingface.co/onnx-community/whisper-small/resolve/36050c46d777d46dc4b5f43f6d90574fc38f8732/onnx/encoder_model_int8.onnx",
            size: 92_326_127,
            sha256: "2601c9eb2d345c5916d4576d36f663a7c96589740fb2273828c48c3fc2c7db75",
        },
        PinnedFile {
            name: "decoder_model_merged_int8.onnx",
            url: "https://huggingface.co/onnx-community/whisper-small/resolve/36050c46d777d46dc4b5f43f6d90574fc38f8732/onnx/decoder_model_merged_int8.onnx",
            size: 156_750_845,
            sha256: "ec07c3cbb64172c39791e26ee870a65ac22b458c36722bfe2776b3dbf741e0c9",
        },
        PinnedFile {
            name: "tokenizer.json",
            url: "https://huggingface.co/onnx-community/whisper-small/resolve/36050c46d777d46dc4b5f43f6d90574fc38f8732/tokenizer.json",
            size: 2_480_466,
            sha256: "27fc476bfe7f17299480be2273fc0608e4d5a99aba2ab5dec5374b4482d1a566",
        },
        PinnedFile {
            name: "generation_config.json",
            url: "https://huggingface.co/onnx-community/whisper-small/resolve/36050c46d777d46dc4b5f43f6d90574fc38f8732/generation_config.json",
            size: 3_893,
            sha256: "f538b28220c6a6d6f1af1458d4141cacb4ef4963df3de98a19490440c412ddf0",
        },
        PinnedFile {
            name: "config.json",
            url: "https://huggingface.co/onnx-community/whisper-small/resolve/36050c46d777d46dc4b5f43f6d90574fc38f8732/config.json",
            size: 2_227,
            sha256: "457854d452f17661e197d74aee12b8e74fb75ba30ebfaa7426d0d61ea1e08a18",
        },
    ],
};

/// The place of each Whisper file in `WHISPER_SMALL.files`.
pub const WHISPER_ENCODER: usize = 0;
pub const WHISPER_DECODER: usize = 1;
pub const WHISPER_TOKENIZER: usize = 2;
pub const WHISPER_GENERATION: usize = 3;
pub const WHISPER_CONFIG: usize = 4;

/// 510 rows of 256 floats: the style of a voice for each length of the text, in tokens.
pub const VOICE_BYTES: u64 = 522_240;

/// A voice of Kokoro, one file, at the commit of the model repository.
macro_rules! voice {
    ($id:literal, $sha:literal) => {
        PinnedFile {
            name: concat!($id, ".bin"),
            url: concat!(
                "https://huggingface.co/onnx-community/Kokoro-82M-v1.0-ONNX/resolve/1939ad2a8e416c0acfeecc08a694d14ef25f2231/voices/",
                $id,
                ".bin"
            ),
            size: VOICE_BYTES,
            sha256: $sha,
        }
    };
}

/// The place of each file in `KOKORO.files`; the voices follow from `KOKORO_FIRST_VOICE`, in the
/// order of `KOKORO_VOICES`.
pub const KOKORO_MODEL: usize = 0;
pub const KOKORO_TOKENS: usize = 1;
pub const KOKORO_US_GOLD: usize = 2;
pub const KOKORO_US_SILVER: usize = 3;
pub const KOKORO_GB_GOLD: usize = 4;
pub const KOKORO_GB_SILVER: usize = 5;
pub const KOKORO_FIRST_VOICE: usize = 6;

pub const KOKORO: PinnedModel = PinnedModel {
    id: "kokoro",
    name: "Kokoro (English)",
    directory: "kokoro-82m-v1.0-q8-1939ad2a",
    license: "Apache-2.0",
    license_url: "https://www.apache.org/licenses/LICENSE-2.0",
    commercial_use: true,
    size_description: "about 120 MB",
    files: &[
        PinnedFile {
            name: "model_quantized.onnx",
            url: "https://huggingface.co/onnx-community/Kokoro-82M-v1.0-ONNX/resolve/1939ad2a8e416c0acfeecc08a694d14ef25f2231/onnx/model_quantized.onnx",
            size: 92_361_116,
            sha256: "fbae9257e1e05ffc727e951ef9b9c98418e6d79f1c9b6b13bd59f5c9028a1478",
        },
        PinnedFile {
            name: "tokenizer.json",
            url: "https://huggingface.co/onnx-community/Kokoro-82M-v1.0-ONNX/resolve/1939ad2a8e416c0acfeecc08a694d14ef25f2231/tokenizer.json",
            size: 3_497,
            sha256: "77a02c8e164413299b4b4c403b14f8e0e1c1b727db4d46a09d6327b861060a34",
        },
        PinnedFile {
            name: "us_gold.json",
            url: "https://raw.githubusercontent.com/hexgrad/misaki/fba1236595f2d2bf21d414ba6e57d25256afada3/misaki/data/us_gold.json",
            size: 3_000_469,
            sha256: "dc414872a49a28ae6c141463d502fd945f3b2fde040484fdc47d00cc4612686f",
        },
        PinnedFile {
            name: "us_silver.json",
            url: "https://raw.githubusercontent.com/hexgrad/misaki/fba1236595f2d2bf21d414ba6e57d25256afada3/misaki/data/us_silver.json",
            size: 3_099_517,
            sha256: "de8f67be911bb6c659187b4a65fd966b6a30e56350e0f790d763210b053ac475",
        },
        PinnedFile {
            name: "gb_gold.json",
            url: "https://raw.githubusercontent.com/hexgrad/misaki/fba1236595f2d2bf21d414ba6e57d25256afada3/misaki/data/gb_gold.json",
            size: 2_838_552,
            sha256: "29e62f4b60261c88f7f3c2c7811ca3825978948090b72d2b27d565b729282f71",
        },
        PinnedFile {
            name: "gb_silver.json",
            url: "https://raw.githubusercontent.com/hexgrad/misaki/fba1236595f2d2bf21d414ba6e57d25256afada3/misaki/data/gb_silver.json",
            size: 3_663_898,
            sha256: "48131e2d92ccc41655f4543e87e0f938e71463eb5a54be7f0693bb712ebb6bce",
        },
        voice!(
            "af_heart",
            "d583ccff3cdca2f7fae535cb998ac07e9fcb90f09737b9a41fa2734ec44a8f0b"
        ),
        voice!(
            "af_alloy",
            "c4a6b876047fd7fb472edf4ebd63cfac7c3b958a7cae7c106e8f038ca6308c45"
        ),
        voice!(
            "af_aoede",
            "4a004c33430762e2461eedb2013fad808ef4ab3121f5300f554476caf58d8361"
        ),
        voice!(
            "af_bella",
            "f69d836209b78eb8c66e75e3cda491e26ea838a3674257e9d4e5703cbaf55c8b"
        ),
        voice!(
            "af_jessica",
            "a240a5e3c15b43563d6e923bdca8ef5613a23471d9b77653694012435df23bd8"
        ),
        voice!(
            "af_kore",
            "9be5221b6a941c04b561959b8ff0b06e809444dcc4ab7e75a7b23606f691819e"
        ),
        voice!(
            "af_nicole",
            "cd2191ab31b914ed7b318416b0e4440fdf392ddad9106a060819aa600a64f59a"
        ),
        voice!(
            "af_nova",
            "18778272caa0d0eebaea251c35fd635f038434f9eee5e691d02a174bd328414f"
        ),
        voice!(
            "af_river",
            "00a2bcf82b1d86e8f19902ede58c65ccf6c0e43b44b7d74fad54e5d8933c9c30"
        ),
        voice!(
            "af_sarah",
            "4409fbc125afabacc615d94db5398d847006a737b0247d6892b7a9a0007a2f0a"
        ),
        voice!(
            "af_sky",
            "4435255c9744f3f31659e0d714ab7689bf65d9e77ec1cce060f083912614f0b9"
        ),
        voice!(
            "am_adam",
            "162b035ed91cfc48b6046982184c645f72edcdd1b82843347f605d7bf7b15716"
        ),
        voice!(
            "am_echo",
            "3968b92c3c4cd1c4416dbded36c13eaa388a90d5788d02a13e4d781f5f8cf3c3"
        ),
        voice!(
            "am_eric",
            "e8b5be17edd1e3636901ce7598baafe2dc8dd8ff707a0c23bf9e461add7e2832"
        ),
        voice!(
            "am_fenrir",
            "c27989f741f7ee34d273a39d8a595cc0837d35f5ced9a29b7cc162614616df43"
        ),
        voice!(
            "am_liam",
            "52403be32fd047c6a44517cb0bcd6b134f2a18baa73e70ef41651e0eab921ade"
        ),
        voice!(
            "am_michael",
            "1d1f21dd8da39c30705cd4c75d039d265e9bc4a2a93ed09bc9e1b1225eb95ba1"
        ),
        voice!(
            "am_onyx",
            "da5d135b424164916d75a68ffb4c2abce3d7d5ccc82dd1ee6cf447ce286145e6"
        ),
        voice!(
            "am_puck",
            "fcf73c989033e9233e0b98713eca600c8c74dcc1614b37009d5450ff4a2274a0"
        ),
        voice!(
            "am_santa",
            "61150cf726ab6c5ed7a99f90a304f91f5a72c00c592e89ec94e5df11c319227a"
        ),
        voice!(
            "bf_alice",
            "08afa6ba24da61ea5e8efa139e5aadc938d83f0a6da5a900adaf763ac1da5573"
        ),
        voice!(
            "bf_emma",
            "669fe0647f9dd04fcab92f1439a40eeb4c8b4ab1f82e4996fe3d918ce4a63b73"
        ),
        voice!(
            "bf_isabella",
            "3754352c4aaa46d17f27654ab7518d65b62ad6163a0f55a5f4330c2da2c4e94f"
        ),
        voice!(
            "bf_lily",
            "5e0ee32ebe64a467124976b14e69590746f1c4ce41a12b587a50c862edfea335"
        ),
        voice!(
            "bm_daniel",
            "6b3194bbceffb746733cbc22c8f593dd44e401a71d53895a2dca891bc595a1e8"
        ),
        voice!(
            "bm_fable",
            "f889083196807b4adb15e9204252165f503b8d33d3982e681c52443c49d798f1"
        ),
        voice!(
            "bm_george",
            "c4b235a4c1f2cd3b939fed08b899ce9385638b763f7b73a59616c4fc9bd6c9bc"
        ),
        voice!(
            "bm_lewis",
            "b8f671cef828c30e66fdf0b0756a76bba58f6bb3398cbbf27058642acbcedb97"
        ),
    ],
};
