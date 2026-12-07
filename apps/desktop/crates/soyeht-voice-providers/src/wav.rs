//! The WAV container, the one audio format the cloud speech endpoints share: the recording that goes
//! out as 16-bit PCM, and the speech that comes back as 16-bit PCM or 32-bit float. The rules are the
//! Apple clients' (`WaveAudio`), and both pass the cases of `contracts/vectors/voice-providers.json`.

/// The rate a recording is sent at: what the Whisper-class models are trained on.
pub const RECORDING_SAMPLE_RATE: u32 = 16_000;
/// The rates a provider's speech may have; anything else is not speech this client plays.
const SPEECH_RATES: std::ops::RangeInclusive<u32> = 8_000..=192_000;

/// A 16-bit mono PCM file with `samples`, clamped to -1 to 1.
pub fn encode(samples: &[f32], sample_rate: u32) -> Vec<u8> {
    let payload = samples.len() * 2;
    let mut bytes = Vec::with_capacity(44 + payload);
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(
        &u32::try_from(36 + payload)
            .unwrap_or(u32::MAX)
            .to_le_bytes(),
    );
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16_u32.to_le_bytes());
    bytes.extend_from_slice(&1_u16.to_le_bytes());
    bytes.extend_from_slice(&1_u16.to_le_bytes());
    bytes.extend_from_slice(&sample_rate.to_le_bytes());
    bytes.extend_from_slice(&(sample_rate.saturating_mul(2)).to_le_bytes());
    bytes.extend_from_slice(&2_u16.to_le_bytes());
    bytes.extend_from_slice(&16_u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&u32::try_from(payload).unwrap_or(u32::MAX).to_le_bytes());
    for sample in samples {
        let level = if sample.is_finite() {
            sample.clamp(-1.0, 1.0)
        } else {
            0.0
        };
        // Rounded to the nearest, away from zero at the half, as the Apple clients do.
        bytes.extend_from_slice(&((level * 32_767.0).round() as i16).to_le_bytes());
    }
    bytes
}

/// Why a file is not speech this client plays; the texts are fixed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaveError {
    NotWave,
    NoFormat,
    NoData,
    InvalidFormat,
    /// A format other than 16-bit PCM and 32-bit float: its tag and its bits.
    Unsupported(u16, usize),
    NoAudio,
}

impl WaveError {
    /// What the person is told, as the Apple clients say it.
    pub fn reason(self) -> String {
        match self {
            Self::NotWave => "not a WAV file".to_owned(),
            Self::NoFormat => "no format".to_owned(),
            Self::NoData => "no audio data".to_owned(),
            Self::InvalidFormat => "invalid format".to_owned(),
            Self::Unsupported(tag, bits) => format!("format {tag} with {bits} bits"),
            Self::NoAudio => "no audio".to_owned(),
        }
    }
}

/// The audio of a file: mono samples and their rate.
#[derive(Debug, Clone, PartialEq)]
pub struct Decoded {
    pub samples: Vec<f32>,
    pub sample_rate: u32,
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

struct Format {
    tag: u16,
    channels: usize,
    sample_rate: u32,
    bits: usize,
}

/// The first channel of a PCM (16-bit) or IEEE float (32-bit) file; a sample that is not a number
/// becomes silence and one beyond full scale is clamped.
pub fn decode(bytes: &[u8]) -> Result<Decoded, WaveError> {
    if bytes.len() < 12 || !bytes.starts_with(b"RIFF") || &bytes[8..12] != b"WAVE" {
        return Err(WaveError::NotWave);
    }
    let mut format: Option<Format> = None;
    let mut offset = 12;
    while offset + 8 <= bytes.len() {
        let name = &bytes[offset..offset + 4];
        let declared = u32_at(bytes, offset + 4).ok_or(WaveError::NoData)? as usize;
        let body = offset + 8;
        if name == b"fmt " && body + 16 <= bytes.len() {
            format = Some(Format {
                tag: u16_at(bytes, body).ok_or(WaveError::NoFormat)?,
                channels: usize::from(u16_at(bytes, body + 2).ok_or(WaveError::NoFormat)?),
                sample_rate: u32_at(bytes, body + 4).ok_or(WaveError::NoFormat)?,
                bits: usize::from(u16_at(bytes, body + 14).ok_or(WaveError::NoFormat)?),
            });
        } else if name == b"data" {
            let format = format.ok_or(WaveError::NoFormat)?;
            // A streamed file declares a size it does not have: read to the end of the bytes.
            let end = if declared == u32::MAX as usize {
                bytes.len()
            } else {
                (body + declared).min(bytes.len())
            };
            return speech(&format, &bytes[body..end.max(body)]);
        }
        offset = body + declared + (declared & 1);
    }
    Err(WaveError::NoData)
}

fn speech(format: &Format, body: &[u8]) -> Result<Decoded, WaveError> {
    let frame = format.channels * format.bits / 8;
    if format.channels == 0 || frame == 0 || !SPEECH_RATES.contains(&format.sample_rate) {
        return Err(WaveError::InvalidFormat);
    }
    let samples: Vec<f32> = match (format.tag, format.bits) {
        (1, 16) => body
            .chunks_exact(frame)
            .map(|at| f32::from(i16::from_le_bytes([at[0], at[1]])) / 32_768.0)
            .collect(),
        (3, 32) => body
            .chunks_exact(frame)
            .map(|at| {
                let value = f32::from_le_bytes([at[0], at[1], at[2], at[3]]);
                if value.is_finite() {
                    value.clamp(-1.0, 1.0)
                } else {
                    0.0
                }
            })
            .collect(),
        _ => return Err(WaveError::Unsupported(format.tag, format.bits)),
    };
    if samples.is_empty() {
        return Err(WaveError::NoAudio);
    }
    Ok(Decoded {
        samples,
        sample_rate: format.sample_rate,
    })
}
