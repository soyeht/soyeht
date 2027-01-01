//! Every refusal of contract 26, section 7.2 that git decides, and what a move leaves behind.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::*;
use soyeht_vcs::carry::{self, CaptureRequest, Error, Operation, Refusal, capture, inspect};
use std::{fs, path::Path};

fn refusal(folder: &Path) -> Refusal {
    match inspect(folder, &rules()) {
        Err(Error::Refused(refusal)) => refusal,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

/// Two branches that disagree about the first line of `a.txt`.
fn diverged(source: &Path) {
    git(source, &["checkout", "-q", "-b", "other"]);
    write(source, "a.txt", "other\ntwo\nthree\n");
    git(source, &["commit", "-q", "-am", "other"]);
    git(source, &["checkout", "-q", "main"]);
    write(source, "a.txt", "main\ntwo\nthree\n");
    git(source, &["commit", "-q", "-am", "main"]);
}

#[test]
fn a_folder_that_is_not_a_repository() {
    let lab = Lab::new();
    assert_eq!(refusal(&lab.root), Refusal::NoRepository);
    assert_eq!(refusal(&lab.root.join("missing")), Refusal::NoRepository);
}

#[test]
fn a_branch_with_no_commit_and_a_detached_head() {
    let lab = Lab::new();
    let folder = lab.path("fresh");
    fs::create_dir_all(&folder).unwrap();
    git(&folder, &["init", "-q", "-b", "main"]);
    assert_eq!(refusal(&folder), Refusal::NoCommits);
    let pair = pair();
    git(&pair.source, &["checkout", "-q", "--detach"]);
    assert_eq!(refusal(&pair.source), Refusal::DetachedHead);
}

#[test]
fn a_repository_with_no_origin() {
    let pair = pair();
    git(&pair.source, &["remote", "remove", "origin"]);
    assert_eq!(refusal(&pair.source), Refusal::NoOrigin);
}

#[test]
fn a_merge_a_rebase_a_cherry_pick_a_revert_and_a_bisect_in_progress() {
    let pair = pair();
    let source = &pair.source;
    diverged(source);
    assert!(!git_ok(source, &["merge", "other"]));
    assert_eq!(refusal(source), Refusal::GitBusy(Operation::Merge));
    git(source, &["merge", "--abort"]);
    assert!(!git_ok(source, &["cherry-pick", "other"]));
    assert_eq!(refusal(source), Refusal::GitBusy(Operation::CherryPick));
    git(source, &["cherry-pick", "--abort"]);
    git(source, &["checkout", "-q", "other"]);
    assert!(!git_ok(source, &["rebase", "main"]));
    assert_eq!(refusal(source), Refusal::GitBusy(Operation::Rebase));
    git(source, &["rebase", "--abort"]);
    git(source, &["checkout", "-q", "main"]);
    write(source, "a.txt", "after\ntwo\nthree\n");
    git(source, &["commit", "-q", "-am", "later"]);
    assert!(!git_ok(source, &["revert", "--no-edit", "HEAD~1"]));
    assert_eq!(refusal(source), Refusal::GitBusy(Operation::Revert));
    git(source, &["revert", "--abort"]);
    git(source, &["bisect", "start"]);
    assert_eq!(refusal(source), Refusal::GitBusy(Operation::Bisect));
    git(source, &["bisect", "reset"]);
    assert!(inspect(source, &rules()).is_ok());
}

#[test]
fn unresolved_conflicts_with_no_operation_in_progress() {
    let pair = pair();
    let source = &pair.source;
    write(source, "a.txt", "stashed\ntwo\nthree\n");
    git(source, &["stash", "-q"]);
    write(source, "a.txt", "committed\ntwo\nthree\n");
    git(source, &["commit", "-q", "-am", "main"]);
    assert!(!git_ok(source, &["stash", "pop"]));
    assert_eq!(refusal(source), Refusal::Conflicts);
}

#[test]
fn a_repository_inside_the_project() {
    let pair = pair();
    let nested = pair.source.join("vendor/inner");
    fs::create_dir_all(&nested).unwrap();
    git(&nested, &["init", "-q", "-b", "main"]);
    write(&nested, "x.txt", "x\n");
    commit_all(&nested, "inner");
    assert_eq!(
        refusal(&pair.source),
        Refusal::NestedRepository("vendor/inner".to_owned())
    );
}

#[test]
fn a_submodule_with_work_that_only_this_machine_has() {
    let pair = pair();
    let source = &pair.source;
    let inside = add_library(&pair);
    assert!(
        inspect(source, &rules()).is_ok(),
        "a pushed submodule is carried as its pointer"
    );
    write(&inside, "lib.txt", "edited\n");
    assert_eq!(
        refusal(source),
        Refusal::SubmoduleUnpushed("vendor/library".to_owned())
    );
    git(&inside, &["commit", "-q", "-am", "local only"]);
    assert_eq!(
        refusal(source),
        Refusal::SubmoduleUnpushed("vendor/library".to_owned())
    );
    git(&inside, &["push", "-q", "origin", "HEAD:main"]);
    assert!(inspect(source, &rules()).is_ok());
}

const POINTER: &str = "version https://git-lfs.github.com/spec/v1\noid sha256:4d7a214614ab2935c943f9e0ff69d22eadbb8f32b1258daaa5e2ca24d17e2393\nsize 12345\n";

#[test]
fn git_lfs_content_that_the_remote_does_not_have() {
    let pair = pair();
    let source = &pair.source;
    write(
        source,
        ".gitattributes",
        "*.bin filter=lfs diff=lfs merge=lfs -text\n",
    );
    commit_all(source, "lfs attributes");
    git(source, &["push", "-q", "origin", "main"]);
    inspect(source, &rules()).unwrap();
    write(source, "extra.bin", "another\n");
    assert_eq!(
        refusal(source),
        Refusal::LfsUnpushed,
        "a new file that an attribute hands to LFS"
    );
    fs::remove_file(source.join("extra.bin")).unwrap();
    write(source, "pointer.dat", POINTER);
    commit_all(source, "a pointer only this machine has");
    assert_eq!(
        refusal(source),
        Refusal::LfsUnpushed,
        "a pointer in a commit the remote lacks"
    );
    git(source, &["push", "-q", "origin", "main"]);
    inspect(source, &rules()).unwrap();
    write(source, "asset.bin", "content\n");
    commit_all(source, "lfs tracked file");
    git(source, &["push", "-q", "origin", "main"]);
    write(source, "asset.bin", "changed content\n");
    assert_eq!(
        refusal(source),
        Refusal::LfsUnpushed,
        "a changed file the clean filter must make a pointer of"
    );
}

#[test]
fn work_over_the_limit_is_refused_with_its_size() {
    let pair = pair();
    let mut small = rules();
    small.limits.git_bytes = 3000;
    write(&pair.source, "one.txt", &"a".repeat(1900));
    write(&pair.source, "two.txt", &"b".repeat(1900));
    match inspect(&pair.source, &small) {
        Err(Error::Refused(Refusal::TooLarge { bytes, limit })) => {
            assert_eq!((bytes, limit), (3800, 3000));
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_bundle_over_the_limit_is_refused_and_leaves_nothing_behind() {
    let pair = pair();
    let source = &pair.source;
    let mut bytes = Vec::new();
    let mut state: u32 = 7;
    for _ in 0..20_000 {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        bytes.push((state >> 24) as u8);
    }
    fs::write(source.join("noise.bin"), &bytes).unwrap();
    commit_all(source, "noise");
    let mut small = rules();
    small.limits.git_bytes = 10_000;
    let bundle = pair.lab.path("big.bundle");
    let request = CaptureRequest {
        folder: source,
        move_id: MOVE_ID,
        bundle: &bundle,
    };
    match capture(&request, &small) {
        Err(Error::Refused(Refusal::TooLarge { bytes, limit })) => {
            assert!(bytes > limit && limit == 10_000);
        }
        other => panic!("{other:?}"),
    }
    assert!(!bundle.exists());
    assert!(git(source, &["for-each-ref", "refs/soyeht"]).is_empty());
}

#[test]
fn left_behind_files_are_listed_and_never_written_into_the_commits() {
    let pair = pair();
    let source = &pair.source;
    write(source, ".npmrc", "token=old\n");
    commit_all(source, "a tracked file with a secret name");
    git(source, &["push", "-q", "origin", "main"]);
    git(&pair.target, &["pull", "-q"]);
    write(source, ".npmrc", "token=NEW-SECRET\n");
    write(source, "new.key", "KEY-MATERIAL\n");
    git(source, &["add", "new.key"]);
    write(source, ".env", "A=1\n");
    write(source, "config/ID_rsa", "PRIVATE\n");
    write(source, "Cert.PEM", "CERT\n");
    write(source, ".ENVRC", "export X=1\n");
    write(source, "huge.txt", &"x".repeat(2500));
    write(source, "build/out.bin", "ignored\n");
    write(source, "debug.log", "ignored\n");
    write(source, "fine.txt", "travels\n");
    let mut wide = rules();
    wide.limits.listed_files = 50;
    let seen = inspect(source, &wide).unwrap();
    assert_eq!(seen.left_behind.ignored, 2);
    assert_eq!(seen.left_behind.large.names, ["huge.txt"]);
    assert_eq!(
        seen.left_behind.secrets.names,
        [
            ".ENVRC",
            ".env",
            ".npmrc",
            "Cert.PEM",
            "config/ID_rsa",
            "new.key"
        ]
    );
    let few = inspect(source, &rules()).unwrap();
    assert_eq!(few.left_behind.secrets.names.len(), 3);
    assert_eq!(few.left_behind.secrets.more, 3);

    let arrival = carry_over(&pair, &wide);
    let work = arrival.capture.work.clone().unwrap();
    let staged = arrival
        .capture
        .staged
        .clone()
        .unwrap_or_else(|| work.clone());
    for tree in [&work, &staged] {
        let listed = git(source, &["ls-tree", "-r", "--name-only", tree]);
        for name in [
            ".env",
            "config/ID_rsa",
            "Cert.PEM",
            ".ENVRC",
            "new.key",
            "huge.txt",
            "build/out.bin",
        ] {
            assert!(!listed.lines().any(|line| line == name), "{name} in {tree}");
        }
        assert_eq!(
            git(source, &["show", &format!("{tree}:.npmrc")]),
            "token=old"
        );
    }
    assert!(git(source, &["ls-tree", "-r", "--name-only", &work]).contains("fine.txt"));
    // The target's repository never held the secrets' bytes, nor does its worktree.
    for secret in [".env", "Cert.PEM", "new.key", ".npmrc"] {
        let id = git(source, &["hash-object", secret]);
        assert!(
            !git_ok(&pair.target, &["cat-file", "-e", &id]),
            "{secret} reached the target"
        );
    }
    assert_eq!(
        fs::read_to_string(arrival.worktree.join(".npmrc")).unwrap(),
        "token=old\n"
    );
    for name in [".env", "new.key", "huge.txt", "build", "Cert.PEM"] {
        assert!(!arrival.worktree.join(name).exists(), "{name}");
    }
    assert_eq!(
        fs::read_to_string(arrival.worktree.join("fine.txt")).unwrap(),
        "travels\n"
    );
    assert!(carry::check_paths(&pair.target, &wide, &arrival.received).is_ok());
}

#[test]
fn slow_ignored_walk_falls_back_on_timeout_and_unchanged_skips_it() {
    use std::sync::OnceLock;
    use std::time::Duration;

    static WRAPPER_DIR: OnceLock<std::path::PathBuf> = OnceLock::new();
    fn wrapped_probe() -> soyeht_platform::git::Probe {
        probe_prepending(WRAPPER_DIR.get().unwrap())
    }

    let pair = pair();
    let source = &pair.source;
    for i in 0..5 {
        write(source, &format!("build/f{i}.bin"), "ignored\n");
    }
    let bin = pair.lab.path("bin");
    let ignored_calls = pair.lab.path("ignored-calls");
    let slow_walk = format!(
        "case \" $* \" in\n\
  *\" --ignored \"*)\n\
    echo 1 >> '{}'\n\
    case \" $* \" in\n\
      *\" --directory \"*) ;;\n\
      *) sleep 30 ;;\n\
    esac ;;\n\
esac",
        ignored_calls.display(),
    );
    wrap_git(&bin, &slow_walk);
    WRAPPER_DIR.set(bin).unwrap();

    let mut slow_rules = rules();
    slow_rules.environment = wrapped_probe;
    slow_rules.limits.command =
        soyeht_process::Limits::new(Duration::from_secs(2), 64 * 1024 * 1024);

    let seen = inspect(source, &slow_rules).expect("timeout should fall back to --directory");
    assert_eq!(seen.left_behind.ignored, 1);

    let bundle = pair.lab.path("slow.bundle");
    let captured = capture(
        &CaptureRequest {
            folder: source,
            move_id: MOVE_ID,
            bundle: &bundle,
        },
        &slow_rules,
    )
    .unwrap();
    fs::write(&ignored_calls, "").unwrap();
    assert!(captured.unchanged(source, &slow_rules).unwrap());
    assert!(
        fs::read_to_string(&ignored_calls).unwrap().is_empty(),
        "Capture::unchanged must not walk ignored files"
    );
}

#[test]
fn staged_deletion_of_a_tracked_secret_stays_on_source_and_is_not_deleted_on_target() {
    let pair = pair();
    let source = &pair.source;
    write(source, ".env", "SECRET=1\n");
    commit_all(source, "tracked secret");
    git(source, &["push", "-q", "origin", "main"]);
    git(&pair.target, &["pull", "-q"]);
    git(source, &["rm", "-q", ".env"]);
    write(source, "fine.txt", "travels\n");
    let arrival = carry_over(&pair, &rules());
    assert_eq!(arrival.capture.left_behind.secrets.names, [".env"]);
    assert_eq!(
        fs::read_to_string(arrival.worktree.join(".env")).unwrap(),
        "SECRET=1\n"
    );
    assert_eq!(
        fs::read_to_string(arrival.worktree.join("fine.txt")).unwrap(),
        "travels\n"
    );
}

#[test]
fn failed_bundle_creation_cleans_up_kept_move_references() {
    let pair = pair();
    write(&pair.source, "a.txt", "changed\n");
    let missing_bundle = pair.lab.path("no-such-dir/move.bundle");
    let request = CaptureRequest {
        folder: &pair.source,
        move_id: MOVE_ID,
        bundle: &missing_bundle,
    };
    assert!(capture(&request, &rules()).is_err());
    assert!(git(&pair.source, &["for-each-ref", "refs/soyeht"]).is_empty());
}

#[test]
fn staged_change_reverted_in_worktree_is_counted_and_checked() {
    let pair = pair();
    let source = &pair.source;
    write(source, "staged-removed.txt", "staged only\n");
    write(source, "staged-removed.key", "SECRET=staged\n");
    git(source, &["add", "staged-removed.txt", "staged-removed.key"]);
    fs::remove_file(source.join("staged-removed.txt")).unwrap();
    fs::remove_file(source.join("staged-removed.key")).unwrap();
    write(source, "dir/b.txt", "both staged and worktree\n");
    git(source, &["add", "dir/b.txt"]);

    let seen = inspect(source, &rules()).unwrap();
    assert_eq!(seen.changed_files, 2);
    assert_eq!(seen.left_behind.secrets.names, ["staged-removed.key"]);
}
