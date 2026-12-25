//! The systems with no portal: Windows' own setting, and nothing elsewhere.

pub(super) async fn reduced() -> Option<bool> {
    soyeht_platform::motion::reduced()
}
