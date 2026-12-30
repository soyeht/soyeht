//! How the cloud providers are reached: one POST, through the bounded runner's `curl`
//! (`soyeht_process::curl`, the one place that builds a `curl` command line), so a test can answer in
//! place of a provider. The real transport keeps the key off the command line, follows no redirect
//! (the address is one the person entered, so a recording, a text or a key is never sent anywhere
//! else), refuses an answer past the limit, and holds the whole request to a deadline that grows with
//! what is uploaded.

use super::error::CloudSpeechError;
use soyeht_platform::fs::{WriteMode, ensure_private_dir, write_atomic};
use soyeht_platform::secret::Secret;
use soyeht_process::Error as ProcessError;
use soyeht_process::curl::{Request, SendError, system_program};
use soyeht_protocol::client_policy::{
    VOICE_CLOUD_DEADLINE_BASE_SECONDS, VOICE_CLOUD_DEADLINE_CEILING_SECONDS,
    VOICE_CLOUD_MAX_RESPONSE_BYTES, VOICE_CLOUD_UPLOAD_BYTES_PER_SECOND,
};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// The recording of a request, as a file of a multipart form.
#[derive(Clone)]
pub struct FormFile {
    pub field: &'static str,
    pub name: &'static str,
    pub content_type: &'static str,
    pub bytes: Vec<u8>,
}

#[derive(Clone)]
pub enum Body {
    Json(String),
    Form {
        fields: Vec<(String, String)>,
        file: FormFile,
    },
}

#[derive(Clone)]
pub struct Post {
    pub url: String,
    /// Sent as `Authorization: Bearer`, when the provider takes a key.
    pub key: Option<Secret>,
    pub body: Body,
}

impl Post {
    /// How many bytes go out, for the deadline.
    fn uploaded(&self) -> usize {
        match &self.body {
            Body::Json(json) => json.len(),
            Body::Form { fields, file } => {
                file.bytes.len()
                    + fields
                        .iter()
                        .map(|(name, value)| name.len() + value.len())
                        .sum::<usize>()
            }
        }
    }
}

#[derive(Debug)]
pub struct Reply {
    pub status: u16,
    pub body: Vec<u8>,
}

pub trait Transport: Send + Sync {
    fn post(&self, post: &Post) -> Result<Reply, CloudSpeechError>;
}

/// The time a request of `bytes` may take, from start to end: 120 s, plus one second for every 64 KiB
/// of the body (an uplink of 64 KiB/s, about half a megabit, is assumed at the least), and never more
/// than an hour. A ten-minute recording is about 19 MB and so gets about seven minutes; a text, two.
pub fn deadline(bytes: usize) -> Duration {
    let upload = bytes as f64 / VOICE_CLOUD_UPLOAD_BYTES_PER_SECOND as f64;
    let seconds = VOICE_CLOUD_DEADLINE_BASE_SECONDS as f64 + upload;
    Duration::from_secs_f64(seconds.min(VOICE_CLOUD_DEADLINE_CEILING_SECONDS as f64))
}

/// How old a recording left in the folder is before the next start removes it: no request of this
/// process outlives it.
const LEFTOVER: Duration = Duration::from_secs(3_600);

/// The real network. The recordings it sends are written, for `curl` to read, in a folder of the
/// app's own that only the person can read.
pub struct CurlTransport {
    folder: PathBuf,
}

impl CurlTransport {
    /// A transport that keeps its recordings in `folder`, which it makes, and in which it removes
    /// what an earlier run left behind (a crash between the write and the removal).
    pub fn new(folder: PathBuf) -> Self {
        if let Ok(entries) = std::fs::read_dir(&folder) {
            for entry in entries.flatten() {
                let old = matches!(
                    entry
                        .metadata()
                        .and_then(|metadata| metadata.modified())
                        .map(|modified| modified.elapsed()),
                    Ok(Ok(age)) if age > LEFTOVER
                );
                if old && entry.path().extension().is_some_and(|ext| ext == "wav") {
                    remove(&entry.path());
                }
            }
        }
        Self { folder }
    }
}

/// Removes a recording; a failure is logged by its kind, and a file that is already gone is not one.
fn remove(path: &Path) {
    if let Err(error) = std::fs::remove_file(path)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        soyeht_platform::log::failure("voice.upload_not_removed", &error);
    }
}

/// A recording written for `curl` to read, removed when it is dropped.
struct Upload(PathBuf);

impl Upload {
    fn write(folder: &Path, bytes: &[u8]) -> Result<Self, CloudSpeechError> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        ensure_private_dir(folder).map_err(|_| {
            soyeht_platform::log::event("voice.upload_not_written", &[("kind", "private_dir")]);
            CloudSpeechError::UploadWrite
        })?;
        // The folder is shared by the app's processes: a name of this process's own.
        let name = format!(
            "{}-{}.wav",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let path = folder.join(name);
        write_atomic(&path, bytes, WriteMode::OwnerOnly).map_err(|error| {
            soyeht_platform::log::failure("voice.upload_not_written", &error);
            CloudSpeechError::UploadWrite
        })?;
        Ok(Self(path))
    }
}

impl Drop for Upload {
    fn drop(&mut self) {
        // The file is the recording of the person: it must not stay.
        remove(&self.0);
    }
}

fn unusable(_: soyeht_process::curl::Invalid) -> CloudSpeechError {
    CloudSpeechError::InvalidConfiguration("The address or the key cannot be sent in a request.")
}

impl Transport for CurlTransport {
    fn post(&self, post: &Post) -> Result<Reply, CloudSpeechError> {
        let mut request = Request::new(&post.url).map_err(unusable)?;
        if post.url.starts_with("https://") {
            request = request.https_only();
        }
        if let Some(key) = &post.key {
            request = request.bearer(key).map_err(unusable)?;
        }
        let upload;
        request = match &post.body {
            Body::Json(json) => request.json_body(json).map_err(unusable)?,
            Body::Form { fields, file } => {
                for (name, value) in fields {
                    request = request.form_text(name, value).map_err(unusable)?;
                }
                upload = Upload::write(&self.folder, &file.bytes)?;
                request
                    .form_file(file.field, &upload.0, file.name, file.content_type)
                    .map_err(unusable)?
            }
        };
        let response = request
            .send(
                &system_program(),
                deadline(post.uploaded()),
                VOICE_CLOUD_MAX_RESPONSE_BYTES,
            )
            .map_err(|failure| match failure {
                // curl's own exit code for a request that ran past its time.
                SendError::Exit(Some(28)) | SendError::Run(ProcessError::TimedOut { .. }) => {
                    CloudSpeechError::TimedOut
                }
                SendError::Run(ProcessError::Cancelled { .. }) => CloudSpeechError::Cancelled,
                SendError::Run(ProcessError::OutputTooLarge { .. }) => {
                    CloudSpeechError::ResponseTooLarge
                }
                _ => CloudSpeechError::Unreachable,
            })?;
        Ok(Reply {
            status: response.status,
            body: response.body,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::fake::serve;
    use super::*;

    fn transport() -> CurlTransport {
        CurlTransport::new(
            std::env::temp_dir().join(format!("soyeht-voice-test-uploads-{}", std::process::id())),
        )
    }

    fn json(url: &str, key: Option<&str>) -> Post {
        Post {
            url: url.to_owned(),
            key: key.map(Secret::new),
            body: Body::Json("{\"input\": \"hello\"}".to_owned()),
        }
    }

    #[test]
    fn a_post_goes_with_its_key_and_its_body_and_the_status_and_the_answer_come_back() {
        let (url, handle) = serve(200, b"spoken".to_vec());
        let reply = transport().post(&json(&url, Some("sk-test-1"))).unwrap();
        assert_eq!((reply.status, reply.body.as_slice()), (200, &b"spoken"[..]));
        let request = handle.join().unwrap();
        assert!(request.starts_with("POST /v1/audio/speech"), "{request}");
        assert!(request.contains("Authorization: Bearer sk-test-1"));
        assert!(request.contains("Content-Type: application/json"));
        assert!(request.ends_with("{\"input\": \"hello\"}"));
    }

    #[test]
    fn a_form_goes_with_its_fields_and_its_recording() {
        let (url, handle) = serve(200, b"{}".to_vec());
        let post = Post {
            url,
            key: None,
            body: Body::Form {
                fields: vec![("model".to_owned(), "listen-1".to_owned())],
                file: FormFile {
                    field: "file",
                    name: "audio.wav",
                    content_type: "audio/wav",
                    bytes: b"RIFF-the-recording".to_vec(),
                },
            },
        };
        assert_eq!(transport().post(&post).unwrap().status, 200);
        let request = handle.join().unwrap();
        assert!(
            request.contains("name=\"model\"\r\n\r\nlisten-1"),
            "{request}"
        );
        assert!(request.contains("name=\"file\"; filename=\"audio.wav\""));
        assert!(request.contains("Content-Type: audio/wav"));
        assert!(request.contains("RIFF-the-recording"));
        assert!(!request.contains("Authorization"));
    }

    #[test]
    fn a_recording_written_for_curl_is_owner_only_and_is_removed_when_the_request_ends() {
        let upload = Upload::write(&transport().folder, b"the recording").unwrap();
        let file = std::fs::File::open(&upload.0).unwrap();
        assert!(soyeht_platform::fs::file_is_owner_only(&file).unwrap());
        assert_eq!(std::fs::read(&upload.0).unwrap(), b"the recording");
        let path = upload.0.clone();
        drop(file);
        drop(upload);
        assert!(!path.exists());
    }

    #[test]
    fn a_redirect_is_not_followed_and_a_refusal_is_the_status() {
        let (url, handle) = serve(302, Vec::new());
        assert_eq!(transport().post(&json(&url, None)).unwrap().status, 302);
        handle.join().unwrap();
        let (url, handle) = serve(500, b"no".to_vec());
        assert_eq!(transport().post(&json(&url, None)).unwrap().status, 500);
        handle.join().unwrap();
    }

    #[test]
    fn nothing_is_there_to_answer() {
        // Port 1 is reserved and nothing listens on it, so a connection is refused. A port taken from a
        // listener that was dropped is not safe: another test's `serve` can be handed the same one before
        // the request goes, answers it, and the test is told something is there (and the other test's own
        // request finds its server gone).
        let url = "http://127.0.0.1:1/v1/audio/speech";
        assert_eq!(
            transport().post(&json(url, None)).unwrap_err(),
            CloudSpeechError::Unreachable
        );
    }

    #[test]
    fn a_recording_is_sent_from_a_folder_whose_name_is_not_ascii() {
        let folder = std::env::temp_dir().join(format!(
            "soyeht-voz-pt\u{e7}\u{e3}o-\u{4e0a}-{}",
            std::process::id()
        ));
        let (url, handle) = serve(200, b"{}".to_vec());
        let post = Post {
            url,
            key: None,
            body: Body::Form {
                fields: Vec::new(),
                file: FormFile {
                    field: "file",
                    name: "audio.wav",
                    content_type: "audio/wav",
                    bytes: b"RIFF-the-recording".to_vec(),
                },
            },
        };
        assert_eq!(
            CurlTransport::new(folder.clone())
                .post(&post)
                .unwrap()
                .status,
            200
        );
        assert!(handle.join().unwrap().contains("RIFF-the-recording"));
        drop(std::fs::remove_dir_all(folder));
    }

    #[test]
    fn a_recording_an_earlier_run_left_behind_is_removed_at_the_start_and_a_fresh_one_is_not() {
        let folder =
            std::env::temp_dir().join(format!("soyeht-voice-sweep-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (old, fresh, other) = (
            folder.join("1.wav"),
            folder.join("2.wav"),
            folder.join("note.txt"),
        );
        for path in [&old, &fresh, &other] {
            std::fs::write(path, b"x").unwrap();
        }
        let long_ago = std::time::SystemTime::now() - Duration::from_secs(2 * 3_600);
        std::fs::File::options()
            .write(true)
            .open(&old)
            .unwrap()
            .set_modified(long_ago)
            .unwrap();
        std::fs::File::options()
            .write(true)
            .open(&other)
            .unwrap()
            .set_modified(long_ago)
            .unwrap();
        CurlTransport::new(folder.clone());
        assert!(!old.exists() && fresh.exists() && other.exists());
        drop(std::fs::remove_dir_all(folder));
    }

    #[test]
    fn a_key_that_cannot_be_a_header_is_refused_before_anything_is_sent() {
        let post = json(
            "https://speech.example.com/v1/audio/speech",
            Some("sk\"quote"),
        );
        assert!(matches!(
            transport().post(&post),
            Err(CloudSpeechError::InvalidConfiguration(_))
        ));
    }

    #[test]
    fn a_recording_that_cannot_be_saved_reports_its_own_error() {
        let blocker = std::env::temp_dir().join(format!(
            "soyeht-voice-upload-blocked-{}",
            std::process::id()
        ));
        std::fs::write(&blocker, b"not a folder").unwrap();
        let error = Upload::write(&blocker, b"audio").err();
        drop(std::fs::remove_file(&blocker));
        assert_eq!(error, Some(CloudSpeechError::UploadWrite));
        let text = error.unwrap().to_string();
        assert!(
            text.contains("could not be saved") && text.contains("free space"),
            "{text}"
        );
    }
}

#[cfg(test)]
pub(crate) mod fake {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::Mutex;

    /// Answers one request with `status` and `body`, and gives back what it received.
    pub(crate) fn serve(status: u16, body: Vec<u8>) -> (String, std::thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!(
            "http://127.0.0.1:{}/v1/audio/speech",
            listener.local_addr().unwrap().port()
        );
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut received = Vec::new();
            let mut chunk = [0_u8; 8192];
            loop {
                let count = stream.read(&mut chunk).unwrap();
                received.extend_from_slice(&chunk[..count]);
                let text = String::from_utf8_lossy(&received).into_owned();
                let Some((head, rest)) = text.split_once("\r\n\r\n") else {
                    continue;
                };
                let length = head
                    .lines()
                    .find_map(|line| {
                        line.to_lowercase()
                            .strip_prefix("content-length:")
                            .map(|v| v.trim().parse::<usize>().unwrap())
                    })
                    .unwrap_or(0);
                if count == 0 || rest.len() >= length {
                    break;
                }
            }
            write!(
                stream,
                "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            )
            .unwrap();
            stream.write_all(&body).unwrap();
            String::from_utf8_lossy(&received).into_owned()
        });
        (url, handle)
    }

    /// Answers every request with one scripted answer and keeps what it was asked.
    pub(crate) struct Fake {
        pub(crate) answer: Result<(u16, Vec<u8>), CloudSpeechError>,
        pub(crate) seen: Mutex<Vec<Post>>,
    }

    impl Fake {
        pub(crate) fn answering(status: u16, body: &[u8]) -> Self {
            Self {
                answer: Ok((status, body.to_vec())),
                seen: Mutex::new(Vec::new()),
            }
        }
    }

    impl Transport for Fake {
        fn post(&self, post: &Post) -> Result<Reply, CloudSpeechError> {
            self.seen.lock().unwrap().push(post.clone());
            self.answer
                .clone()
                .map(|(status, body)| Reply { status, body })
        }
    }
}
