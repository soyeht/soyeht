//! What the hearing list and the voice list of the avatar screen offer: the providers of the
//! catalogue, each with what the person must know before choosing it (ADR 0166 section 8). The
//! window makes them from the voice catalogue and says nothing of a provider by name.

/// One choice of a list: a provider, and what it needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderRow {
    pub id: String,
    pub name: String,
    pub summary: String,
    /// Why this device cannot use the provider now (a runtime it has not, a key it lacks).
    pub unavailable_reason: Option<String>,
    /// The provider has a model that is not installed.
    pub needs_model: bool,
    /// What leaves the device when the provider is used, for a cloud provider.
    pub disclosure: Option<String>,
    /// "Research use only (..)" when the terms do not allow commercial use.
    pub license_label: Option<String>,
}

impl ProviderRow {
    /// The provider can be chosen: it runs here and has what it needs.
    pub fn is_usable(&self) -> bool {
        self.unavailable_reason.is_none() && !self.needs_model
    }

    /// The provider a workspace names that this device does not have: set up on another device. It
    /// is shown as chosen and blocks nothing: the binding keeps naming it until the person chooses
    /// another one here.
    pub fn elsewhere(id: &str) -> Self {
        Self {
            id: id.to_owned(),
            name: "Set up on another device".to_owned(),
            summary: "This workspace uses a provider that this device does not have. It keeps working where it was set up. Choose another here to change it.".to_owned(),
            unavailable_reason: Some("Not set up on this device.".to_owned()),
            needs_model: false,
            disclosure: None,
            license_label: None,
        }
    }
}

/// A recognizer of the catalogue with the languages it can be told.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HearingOption {
    pub row: ProviderRow,
    /// BCP 47 tags; recognizing with none chosen is the recognizer's own detection.
    pub languages: Vec<String>,
}

/// One voice of a provider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceChoice {
    pub id: String,
    pub name: String,
    pub language: String,
}

/// A synthesizer of the catalogue with its voices, the default one first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceOption {
    pub row: ProviderRow,
    pub voices: Vec<VoiceChoice>,
}

/// Every provider this device lists, for the two lists of the screen.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Choices {
    pub hearing: Vec<HearingOption>,
    pub voices: Vec<VoiceOption>,
}

impl Choices {
    pub fn hearing_option(&self, id: &str) -> Option<&HearingOption> {
        self.hearing.iter().find(|option| option.row.id == id)
    }

    pub fn voice_option(&self, id: &str) -> Option<&VoiceOption> {
        self.voices.iter().find(|option| option.row.id == id)
    }

    /// What the hearing picker offers: the providers that work here now, and the one chosen,
    /// whatever its state, so the person sees why a choice that stopped working blocks Save.
    pub fn hearing_choices(&self, chosen: &str) -> Vec<ProviderRow> {
        offered(self.hearing.iter().map(|option| &option.row), chosen)
    }

    /// What the voice picker offers: see `hearing_choices`.
    pub fn voice_choices(&self, chosen: &str) -> Vec<ProviderRow> {
        offered(self.voices.iter().map(|option| &option.row), chosen)
    }
}

/// The usable rows, and the chosen provider whatever its state: one this device knows keeps its
/// reason, one it does not know is a row of its own.
fn offered<'a>(rows: impl Iterator<Item = &'a ProviderRow>, chosen: &str) -> Vec<ProviderRow> {
    let rows: Vec<&ProviderRow> = rows.collect();
    let mut offered: Vec<ProviderRow> = rows
        .iter()
        .filter(|row| row.is_usable() || row.id == chosen)
        .map(|row| (*row).clone())
        .collect();
    if !chosen.is_empty() && !rows.iter().any(|row| row.id == chosen) {
        offered.push(ProviderRow::elsewhere(chosen));
    }
    offered
}
