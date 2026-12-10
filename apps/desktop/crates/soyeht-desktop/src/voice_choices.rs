//! What the avatar screen offers for hearing and for voice (ADR 0166 section 8): the providers of
//! the voice catalogue, each with what it still needs, as `soyeht_client::avatar_settings::Choices`.
//! The catalogue is the only list of providers; nothing here knows one by name.

use soyeht_client::avatar_settings::{
    Choices, HearingOption, ProviderRow, VoiceChoice, VoiceOption,
};
use soyeht_voice_providers::{Availability, ProviderInfo, VoiceCatalogue, research_label};
use std::collections::HashSet;

/// The two lists of the screen, as they stand when `installed` are the models on disk. A provider
/// whose model is not installed is listed with `needs_model`, one that cannot run on this system
/// with its reason. Cloud providers keep their key in a file, which the availability reads: this
/// runs on a thread that may wait, never on the window's.
pub(crate) fn choices_of(catalogue: &VoiceCatalogue, installed: &HashSet<&'static str>) -> Choices {
    Choices {
        hearing: catalogue
            .recognizers()
            .iter()
            .map(|provider| HearingOption {
                row: row_of(
                    &provider.info,
                    catalogue.recognizer_availability(provider),
                    installed,
                ),
                languages: provider.languages.clone(),
            })
            .collect(),
        voices: catalogue
            .synthesizers()
            .iter()
            .map(|provider| VoiceOption {
                row: row_of(
                    &provider.info,
                    catalogue.synthesizer_availability(provider),
                    installed,
                ),
                voices: provider
                    .voices
                    .iter()
                    .map(|voice| VoiceChoice {
                        id: voice.id.clone(),
                        name: voice.name.clone(),
                        language: voice.language.clone(),
                    })
                    .collect(),
            })
            .collect(),
    }
}

fn row_of(
    info: &ProviderInfo,
    availability: Availability,
    installed: &HashSet<&'static str>,
) -> ProviderRow {
    ProviderRow {
        id: info.id.clone(),
        name: info.name.clone(),
        summary: info.summary.clone(),
        unavailable_reason: match availability {
            Availability::Available => None,
            Availability::Unavailable(reason) => Some(reason),
        },
        needs_model: info
            .model
            .is_some_and(|model| !installed.contains(model.id)),
        disclosure: info.cloud.as_ref().map(|cloud| cloud.disclosure()),
        license_label: research_label(&[&info.license]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use soyeht_voice_models::{VoiceModelStore, speech_catalogue::KOKORO};
    use soyeht_voice_providers::FileKeyVault;
    use std::sync::Arc;

    fn catalogue() -> VoiceCatalogue {
        let folder = std::env::temp_dir().join("soyeht-voice-choices-test");
        VoiceCatalogue::new(
            Arc::new(VoiceModelStore::new(folder.join("models"))),
            Arc::new(FileKeyVault::new(folder.join("keys"))),
            &[],
        )
    }

    #[test]
    fn an_on_device_provider_is_listed_with_its_model_missing_until_it_is_installed() {
        let catalogue = catalogue();
        let none = choices_of(&catalogue, &HashSet::new());
        assert!(!none.voices.is_empty() && !none.hearing.is_empty());
        let kokoro = none.voice_option(KOKORO.id).unwrap();
        assert!(kokoro.row.needs_model && !kokoro.row.is_usable());
        assert!(!kokoro.voices.is_empty());
        let installed = HashSet::from([KOKORO.id]);
        let some = choices_of(&catalogue, &installed);
        let kokoro = &some.voice_option(KOKORO.id).unwrap().row;
        assert!(!kokoro.needs_model);
        // Whether it can run is the system's: a system with a runtime says nothing against it.
        assert_eq!(kokoro.is_usable(), kokoro.unavailable_reason.is_none());
        assert_eq!(kokoro.disclosure, None);
    }
}
