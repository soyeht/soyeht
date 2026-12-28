use super::*;
use soyeht_avatar::{package_hash, sha256_hex};
use soyeht_protocol::{AvatarBuild, AvatarPackageFile};
use std::cell::Cell;

/// An engine that serves one package from memory, in the ranges the wire allows.
struct Engine {
    files: Vec<(String, Vec<u8>)>,
    reads: Cell<usize>,
    /// Another byte at the end of every file: an engine that is wrong.
    flawed: bool,
}

impl PackageReader for Engine {
    fn read(&self, _: &str, _: &str, path: &str, offset: u64, length: usize) -> Result<Chunk> {
        self.reads.set(self.reads.get() + 1);
        let (_, data) = self.files.iter().find(|(name, _)| name == path).unwrap();
        let start = usize::try_from(offset).unwrap();
        let mut data = data[start..data.len().min(start + length)].to_vec();
        if self.flawed {
            data.reverse();
        }
        let size = self.files.iter().find(|(n, _)| n == path).unwrap().1.len();
        Ok(Chunk {
            size: size as u64,
            data,
        })
    }
}

fn sample(tag: u8) -> Engine {
    Engine {
        files: vec![
            (DOCUMENT.to_owned(), b"{}".to_vec()),
            // Larger than a range of the wire, so it is read in two.
            (
                "base.png".to_owned(),
                vec![tag; limits::ATTACHMENT_PAYLOAD_BYTES + 5],
            ),
            ("eyes/blink.png".to_owned(), vec![tag.wrapping_add(1); 30]),
        ],
        reads: Cell::new(0),
        flawed: false,
    }
}

fn avatar(engine: &Engine) -> Avatar {
    let listed: Vec<(&str, String)> = engine
        .files
        .iter()
        .map(|(path, data)| (path.as_str(), sha256_hex(data)))
        .collect();
    let hash = package_hash(listed.iter().map(|(p, s)| (*p, s.as_str())));
    let files = engine
        .files
        .iter()
        .zip(&listed)
        .map(|((path, data), (_, sha256))| AvatarPackageFile {
            path: path.clone(),
            bytes: data.len().to_string(),
            sha256: sha256.clone(),
        })
        .collect();
    let mut avatar: Avatar = serde_json::from_value(serde_json::json!({
        "avatarId": "a1", "name": "Ada", "kind": "uploaded",
        "sourceHash": "0".repeat(64), "createdAt": "2026-12-09T00:00:00Z"
    }))
    .unwrap();
    avatar.build = Some(AvatarBuild {
        state: "ready".into(),
        failure: None,
        package_hash: Some(hash),
        files: Some(files),
    });
    avatar
}

fn root(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("soyeht-packages-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    root
}

#[test]
fn a_package_is_read_in_ranges_checked_and_kept_where_the_panes_read_faces() {
    let (root, engine) = (root("kept"), sample(7));
    let packages = Packages::new(root.clone());
    let avatar = avatar(&engine);
    assert_eq!(packages.fetch(&avatar, &engine).unwrap(), Kept::Newly);
    let hash = avatar.build.as_ref().unwrap().package_hash.clone().unwrap();
    assert_eq!(engine.reads.get(), 4, "the large picture takes two ranges");
    assert_eq!(packages.kept_hash("a1"), Some(hash));
    assert!(root.join("a1/avatar.json").is_file());
    assert_eq!(
        fs::read(root.join("a1/eyes/blink.png")).unwrap(),
        vec![8; 30]
    );
    // A package that is kept is not read again, and a new one takes its place.
    assert_eq!(packages.fetch(&avatar, &engine).unwrap(), Kept::Already);
    assert_eq!(engine.reads.get(), 4);
    let newer = sample(2);
    packages.fetch(&self::avatar(&newer), &newer).unwrap();
    let hash = self::avatar(&newer).build.unwrap().package_hash.unwrap();
    assert_eq!(packages.kept_hash("a1"), Some(hash));
    assert_eq!(fs::read(root.join("a1/base.png")).unwrap()[0], 2);
    assert_eq!(
        fs::read_dir(&root).unwrap().count(),
        1,
        "nothing is left beside it"
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_package_that_does_not_check_out_is_not_kept_and_leaves_nothing_behind() {
    let (root, mut engine) = (root("refused"), sample(3));
    let packages = Packages::new(root.clone());
    let mut avatar = avatar(&engine);
    engine.flawed = true;
    let refused = packages.fetch(&avatar, &engine).unwrap_err();
    assert!(matches!(refused, Error::Invalid("file_mismatch")));
    assert_eq!(packages.kept_hash("a1"), None);
    assert_eq!(fs::read_dir(&root).map_or(0, Iterator::count), 0);
    // A listing that is not the package it is named for is refused before anything is read.
    engine.flawed = false;
    avatar.build.as_mut().unwrap().package_hash = Some("a".repeat(64));
    engine.reads.set(0);
    let refused = packages.fetch(&avatar, &engine).unwrap_err();
    assert!(matches!(refused, Error::Invalid("hash_mismatch")));
    assert_eq!(engine.reads.get(), 0);
    // An avatar id that is no folder name is refused too.
    avatar.avatar_id = "../x".into();
    assert!(packages.fetch(&avatar, &engine).is_err());
}

#[test]
fn the_packages_of_avatars_that_are_gone_are_removed_and_the_fixture_stays() {
    let (root, engine) = (root("prune"), sample(5));
    let packages = Packages::new(root.clone());
    packages.fetch(&avatar(&engine), &engine).unwrap();
    fs::create_dir_all(root.join(FIXTURE)).unwrap();
    fs::create_dir_all(root.join(format!("{INCOMING}x"))).unwrap();
    packages.prune(&HashSet::new());
    assert_eq!(packages.kept_hash("a1"), None);
    assert!(root.join(FIXTURE).is_dir());
    assert!(!root.join(format!("{INCOMING}x")).exists());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_missing_or_cut_file_is_fetched_again() {
    let (root, engine) = (root("incomplete"), sample(9));
    let (packages, avatar) = (Packages::new(root.clone()), avatar(&engine));
    assert_eq!(packages.fetch(&avatar, &engine).unwrap(), Kept::Newly);
    let (blink, base) = (root.join("a1/eyes/blink.png"), root.join("a1/base.png"));
    fs::remove_file(&blink).unwrap();
    assert_eq!(packages.fetch(&avatar, &engine).unwrap(), Kept::Newly);
    assert_eq!(fs::read(&blink).unwrap(), vec![10; 30]);
    fs::write(&base, [9u8; 3]).unwrap();
    assert_eq!(packages.fetch(&avatar, &engine).unwrap(), Kept::Newly);
    let got = fs::metadata(&base).unwrap().len() as usize;
    assert_eq!(got, limits::ATTACHMENT_PAYLOAD_BYTES + 5);
    fs::remove_dir_all(root).unwrap();
}
