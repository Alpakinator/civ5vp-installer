//! The Upstream Cache, against fixture repositories rather than the network.
//!
//! Everything here goes through the crate's public API: list the Versions, materialize one,
//! look at the files that appear. The real-upstream counterparts live in `real_upstream.rs`
//! and are `#[ignore]`d.

mod support;

use civ5vp_core::{ProgressReporter, Version};
use civ5vp_sources::UpstreamCache;
use support::{UpstreamFixture, materialized_files};

fn read(root: &std::path::Path, relative: &str) -> String {
    std::fs::read_to_string(root.join(relative)).unwrap()
}

#[test]
fn version_picker_lists_releases_newest_first() {
    let fixture = UpstreamFixture::new();
    let cache = UpstreamCache::new(fixture.cache_root(), fixture.url());

    let catalog = cache.list_versions(&ProgressReporter::silent()).unwrap();

    assert_eq!(catalog.releases(), fixture.release_tags());
    assert_eq!(
        catalog.newest_release(),
        Some(Version::Release("Release-2.0".to_owned()))
    );
}

#[test]
fn version_picker_reports_the_latest_development_version() {
    let fixture = UpstreamFixture::new();
    let cache = UpstreamCache::new(fixture.cache_root(), fixture.url());

    let catalog = cache.list_versions(&ProgressReporter::silent()).unwrap();

    assert_eq!(catalog.latest_development_version(), fixture.master_head());
}

/// For a checked-out Version the Build Fingerprint's source half derives from the git tree -
/// the tree id itself, so nothing is re-hashed and identical trees share it.
#[test]
fn the_source_identity_is_the_checked_out_tree() {
    let fixture = UpstreamFixture::new();
    let cache = UpstreamCache::new(fixture.cache_root(), fixture.url());
    let old = Version::Release("Release-1.0".to_owned());
    let new = Version::Release("Release-2.0".to_owned());

    let first = cache
        .materialize(&old, &ProgressReporter::silent())
        .unwrap();
    let again = cache
        .materialize(&old, &ProgressReporter::silent())
        .unwrap();
    let newer = cache
        .materialize(&new, &ProgressReporter::silent())
        .unwrap();

    assert!(first.source_identity.starts_with("git-tree:"));
    assert_eq!(first.source_identity.len(), "git-tree:".len() + 40);
    assert_eq!(first.source_identity, again.source_identity);
    assert_ne!(first.source_identity, newer.source_identity);
}

#[test]
fn materializing_a_release_checks_out_that_releases_files() {
    let fixture = UpstreamFixture::new();
    let cache = UpstreamCache::new(fixture.cache_root(), fixture.url());

    let root = cache
        .materialize(
            &Version::Release("Release-2.0".to_owned()),
            &ProgressReporter::silent(),
        )
        .unwrap()
        .root;

    assert_eq!(
        materialized_files(&root),
        [
            "(1) Community Patch/(1) Community Patch.modinfo",
            "(1) Community Patch/Kit/ReadMe.txt",
            "(2) Vox Populi/(2) Vox Populi.modinfo",
        ]
    );
    assert_eq!(
        read(&root, "(1) Community Patch/(1) Community Patch.modinfo"),
        "2.0"
    );
}

#[test]
fn a_release_can_be_named_without_its_prefix() {
    let fixture = UpstreamFixture::new();
    let cache = UpstreamCache::new(fixture.cache_root(), fixture.url());

    let root = cache
        .materialize(
            &Version::Release("2.0".to_owned()),
            &ProgressReporter::silent(),
        )
        .unwrap()
        .root;

    assert_eq!(
        read(&root, "(1) Community Patch/(1) Community Patch.modinfo"),
        "2.0"
    );
}

#[test]
fn materializing_the_latest_development_version_checks_out_master_head() {
    let fixture = UpstreamFixture::new();
    let cache = UpstreamCache::new(fixture.cache_root(), fixture.url());

    let root = cache
        .materialize(
            &Version::LatestDevelopmentVersion,
            &ProgressReporter::silent(),
        )
        .unwrap()
        .root;

    assert_eq!(
        read(&root, "(1) Community Patch/(1) Community Patch.modinfo"),
        "master"
    );
}

#[test]
fn an_arbitrary_ref_accepts_a_branch_name() {
    let fixture = UpstreamFixture::new();
    let cache = UpstreamCache::new(fixture.cache_root(), fixture.url());

    let root = cache
        .materialize(
            &Version::ArbitraryRef("experimental".to_owned()),
            &ProgressReporter::silent(),
        )
        .unwrap()
        .root;

    assert_eq!(
        read(&root, "(1) Community Patch/(1) Community Patch.modinfo"),
        "2.0"
    );
}

#[test]
fn an_arbitrary_ref_accepts_a_tag_name_that_is_not_a_release() {
    let fixture = UpstreamFixture::new();
    let cache = UpstreamCache::new(fixture.cache_root(), fixture.url());

    let root = cache
        .materialize(
            &Version::ArbitraryRef("experiment-42".to_owned()),
            &ProgressReporter::silent(),
        )
        .unwrap()
        .root;

    assert_eq!(
        read(&root, "(1) Community Patch/(1) Community Patch.modinfo"),
        "2.0"
    );
}

#[test]
fn switching_version_leaves_no_file_from_the_previous_version() {
    let fixture = UpstreamFixture::new();
    let cache = UpstreamCache::new(fixture.cache_root(), fixture.url());

    cache
        .materialize(
            &Version::Release("Release-1.0".to_owned()),
            &ProgressReporter::silent(),
        )
        .unwrap();
    let root = cache
        .materialize(
            &Version::Release("Release-2.0".to_owned()),
            &ProgressReporter::silent(),
        )
        .unwrap()
        .root;

    // `RetiredInLaterVersions.txt` exists only in Release-1.0.
    assert_eq!(
        materialized_files(&root),
        [
            "(1) Community Patch/(1) Community Patch.modinfo",
            "(1) Community Patch/Kit/ReadMe.txt",
            "(2) Vox Populi/(2) Vox Populi.modinfo",
        ]
    );
}

#[test]
fn switching_back_to_an_earlier_version_restores_its_files() {
    let fixture = UpstreamFixture::new();
    let cache = UpstreamCache::new(fixture.cache_root(), fixture.url());

    let mut root = std::path::PathBuf::new();
    for version in ["Release-1.0", "Release-2.0", "Release-1.0"] {
        root = cache
            .materialize(
                &Version::Release(version.to_owned()),
                &ProgressReporter::silent(),
            )
            .unwrap()
            .root;
    }

    assert_eq!(
        materialized_files(&root),
        [
            "(1) Community Patch/(1) Community Patch.modinfo",
            "(1) Community Patch/Kit/ReadMe.txt",
            "(1) Community Patch/RetiredInLaterVersions.txt",
        ]
    );
}

#[test]
fn materializing_the_same_version_twice_is_idempotent() {
    let fixture = UpstreamFixture::new();
    let cache = UpstreamCache::new(fixture.cache_root(), fixture.url());
    let version = Version::Release("Release-2.0".to_owned());

    let first = cache
        .materialize(&version, &ProgressReporter::silent())
        .unwrap()
        .root;
    let before = materialized_files(&first);
    let second = cache
        .materialize(&version, &ProgressReporter::silent())
        .unwrap()
        .root;

    assert_eq!(first, second);
    assert_eq!(before, materialized_files(&second));
}

#[test]
fn an_unknown_version_is_reported_as_such_and_the_cache_still_works() {
    let fixture = UpstreamFixture::new();
    let cache = UpstreamCache::new(fixture.cache_root(), fixture.url());
    cache
        .materialize(
            &Version::Release("Release-2.0".to_owned()),
            &ProgressReporter::silent(),
        )
        .unwrap();

    let failure = cache
        .materialize(
            &Version::Release("Release-9.9".to_owned()),
            &ProgressReporter::silent(),
        )
        .unwrap_err();

    assert!(
        failure.user_message().contains("Release-9.9"),
        "the message should name the version the user asked for: {}",
        failure.user_message()
    );
    // The Version that was already there is untouched, and asking for it again still works.
    let root = cache
        .materialize(
            &Version::Release("Release-2.0".to_owned()),
            &ProgressReporter::silent(),
        )
        .unwrap()
        .root;
    assert_eq!(
        read(&root, "(1) Community Patch/(1) Community Patch.modinfo"),
        "2.0"
    );
}

#[test]
fn a_failed_fetch_leaves_the_cache_consistent_and_a_retry_succeeds() {
    let fixture = UpstreamFixture::new();
    let version = Version::Release("Release-2.0".to_owned());

    // The upstream is unreachable - the cache directory may be created, but nothing else.
    let offline = UpstreamCache::new(fixture.cache_root(), fixture.unreachable_url());
    let failure = offline
        .materialize(&version, &ProgressReporter::silent())
        .unwrap_err();
    assert!(
        failure.user_message().contains("internet connection"),
        "a network failure should read like one: {}",
        failure.user_message()
    );
    assert_eq!(
        materialized_files(&fixture.cache_root()),
        Vec::<String>::new()
    );

    // Same cache directory, upstream back: the retry has to work rather than trip over
    // whatever the failed attempt left behind.
    let online = UpstreamCache::new(fixture.cache_root(), fixture.url());
    let root = online
        .materialize(&version, &ProgressReporter::silent())
        .unwrap()
        .root;
    assert_eq!(
        read(&root, "(1) Community Patch/(1) Community Patch.modinfo"),
        "2.0"
    );
}

/// Offline, a Release downloaded before is listed and installs, as it was downloaded: a tag
/// does not move (owner, 2026-12-07: offline, not even a mod could be added to a pack). What
/// was never downloaded, and what moves - the development version - still fails.
#[test]
fn offline_a_release_downloaded_before_is_listed_and_installs() {
    let fixture = UpstreamFixture::new();
    let old = Version::Release("Release-1.0".to_owned());
    UpstreamCache::new(fixture.cache_root(), fixture.url())
        .materialize(&old, &ProgressReporter::silent())
        .unwrap();

    let offline = UpstreamCache::new(fixture.cache_root(), fixture.unreachable_url());
    let catalog = offline.list_versions(&ProgressReporter::silent()).unwrap();
    assert!(catalog.offline());
    assert_eq!(catalog.releases(), ["Release-1.0"]);
    assert_eq!(catalog.newest_release(), Some(old.clone()));

    let root = offline
        .materialize(&old, &ProgressReporter::silent())
        .unwrap()
        .root;
    assert_eq!(
        read(&root, "(1) Community Patch/(1) Community Patch.modinfo"),
        "1.0"
    );
    // Its own DLL is used: a Release's commit is a Release commit by its tag.
    assert!(
        offline
            .shipped_dll_is_current(
                &old,
                "(1) Community Patch/CvGameCore_Expansion2.dll",
                &ProgressReporter::silent()
            )
            .unwrap()
    );

    for never in [
        Version::Release("Release-2.0".to_owned()),
        Version::LatestDevelopmentVersion,
    ] {
        assert!(
            offline
                .materialize(&never, &ProgressReporter::silent())
                .is_err(),
            "{never:?} installed offline"
        );
    }
}

#[test]
fn a_checkout_that_did_not_finish_is_redone_rather_than_trusted() {
    let fixture = UpstreamFixture::new();
    let cache = UpstreamCache::new(fixture.cache_root(), fixture.url());
    let version = Version::Release("Release-2.0".to_owned());
    let root = cache
        .materialize(&version, &ProgressReporter::silent())
        .unwrap()
        .root;

    // Exactly the state an interrupted checkout leaves: files half there, nothing recorded
    // as materialized.
    std::fs::remove_file(root.join(".git/civ5vp-materialized")).unwrap();
    std::fs::remove_dir_all(root.join("(2) Vox Populi")).unwrap();

    let root = cache
        .materialize(&version, &ProgressReporter::silent())
        .unwrap()
        .root;

    assert_eq!(
        materialized_files(&root),
        [
            "(1) Community Patch/(1) Community Patch.modinfo",
            "(1) Community Patch/Kit/ReadMe.txt",
            "(2) Vox Populi/(2) Vox Populi.modinfo",
        ]
    );
}

/// A Version is unpacked as `git` on Windows unpacks it, on every machine: those are the bytes
/// upstream's Release hashes into each `.modinfo` and the official installer ships. The
/// commit's `.gitattributes` decides where it speaks; every other text file gets `\r\n`, as
/// Git for Windows' `core.autocrlf = true` gives it; binary files are written as stored.
#[test]
fn a_version_is_unpacked_with_windows_line_ends() {
    let fixture = UpstreamFixture::new();
    let cache = UpstreamCache::new(fixture.cache_root(), fixture.url());

    let root = cache
        .materialize(
            &Version::ArbitraryRef("line-ends".to_owned()),
            &ProgressReporter::silent(),
        )
        .unwrap()
        .root;

    let bytes = |relative: &str| std::fs::read(root.join(relative)).unwrap();
    assert_eq!(bytes("(1) Community Patch/Named.lua"), b"a\r\nb\r\n");
    assert_eq!(
        bytes("(1) Community Patch/(1) Community Patch.modinfo"),
        b"<Mod>\r\n</Mod>\r\n"
    );
    assert_eq!(bytes("(2) Vox Populi/Unnamed.fxsxml"), b"a\r\nb\r\n");
    assert_eq!(bytes("(2) Vox Populi/AlreadyWindows.fxsxml"), b"a\r\nb\r\n");
    assert_eq!(bytes("(2) Vox Populi/Unix.sh"), b"a\nb\n");
    assert_eq!(bytes("(2) Vox Populi/Icon.ico"), b"a\nb\n");
    assert_eq!(bytes("(2) Vox Populi/Art.dds"), b"DDS \0a\nb\n");
}
