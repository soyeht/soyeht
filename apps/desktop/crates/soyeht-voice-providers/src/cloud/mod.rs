//! The cloud providers: the person's own base URL, models and key, over the OpenAI-compatible audio
//! endpoints.

mod config;
mod error;
mod requests;
mod transport;

pub use config::{CloudSpeechConfiguration, default_languages};
pub use error::CloudSpeechError;
pub use requests::{
    CloudRequests, MAXIMUM_RECORDING_SECONDS, clamp_speed, primary_language, prompt,
};
#[cfg(test)]
pub(crate) use transport::fake;
pub use transport::{Body, CurlTransport, FormFile, Post, Reply, Transport, deadline};
