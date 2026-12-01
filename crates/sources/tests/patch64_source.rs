//! The 64-bit patch's DLL source (ADR-0023), against a fixture fork rather than GitHub: fetched
//! into the Upstream Cache's repository, the folders the build reads written out beside it, and
//! checked against the patch's own lock. The real counterpart is `real_patch64_source.rs`.

mod support;

use std::fs;
use std::path::{Path, PathBuf};

use civ5vp_core::{Patch64Release, ProgressReporter, SourceProvider, Version};
use civ5vp_sources::{InstallationSources, IntroCache, LuaJitCache, Patch64Cache, UpstreamCache};
use support::{Patch64ForkFixture, UNCHANGED_ART_BYTES, materialized_files};

fn release(tag: &str) -> Patch64Release {
    Patch64Release {
        label: "0.1b5h2".to_owned(),
        tag: tag.to_owned(),
        vp_release: "Release-5.5".to_owned(),
        forty_three_civs: true,
        asset_name: "VP64-Patch-0.1b5h2-for-VP5.5.exe".to_owned(),
        asset_url: "http://127.0.0.1:9/never".to_owned(),
        size: 0,
        sha256: None,
        published: "2026-11-29T06:35:59Z".to_owned(),
        prerelease: true,
        profile: None,
    }
}

/// The provider as the installer wires it, with the fork as both upstream and the patch's
/// repository - a fork holds upstream's Releases.
fn sources(fixture: &Patch64ForkFixture, fork_url: &str) -> InstallationSources {
    let store = fixture.store();
    InstallationSources::new(
        UpstreamCache::new(store.join("upstream-cache"), fixture.url()),
        LuaJitCache::new(store.join("luajit")),
        IntroCache::with_url_base(store.join("intro"), "http://127.0.0.1:9"),
    )
    .with_patch64(Patch64Cache::new(store.join("patch64-cache")).with_fork_url(fork_url))
}

fn release_5_5_installed(fixture: &Patch64ForkFixture) {
    UpstreamCache::new(fixture.store().join("upstream-cache"), fixture.url())
        .materialize(
            &Version::Release("Release-5.5".to_owned()),
            &ProgressReporter::silent(),
        )
        .unwrap();
}

fn object_store_bytes(dir: &Path) -> u64 {
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    entries
        .filter_map(Result::ok)
        .map(|entry| match entry.metadata() {
            Ok(metadata) if metadata.is_dir() => object_store_bytes(&entry.path()),
            Ok(metadata) => metadata.len(),
            Err(_) => 0,
        })
        .sum()
}

fn cache_objects(fixture: &Patch64ForkFixture) -> u64 {
    object_store_bytes(&fixture.store().join("upstream-cache/.git/objects"))
}

fn source_root(fixture: &Patch64ForkFixture) -> PathBuf {
    fixture.store().join("patch64-cache/source")
}

#[test]
fn the_source_is_the_build_folders_of_the_fork_commit_and_the_tools_of_the_tag() {
    let fixture = Patch64ForkFixture::new();
    release_5_5_installed(&fixture);
    let working_tree = fixture.store().join("upstream-cache");
    let installed = materialized_files(&working_tree);

    let folder = sources(&fixture, &fixture.url())
        .materialize_patch64_source(
            &release("0.1b5h2"),
            &fixture.fork_commit(),
            None,
            &ProgressReporter::silent(),
        )
        .unwrap();

    assert_eq!(folder, source_root(&fixture).join(fixture.fork_commit()));
    assert_eq!(
        materialized_files(&folder),
        [
            "64bit/deps/dll.lock",
            "64bit/deps/third-party.lock",
            "64bit/tools/x64-dll/closedlib-stubs/FireWorks/fw_prelude.h",
            "64bit/tools/x64-dll/closedlib-stubs/common/stublog.cpp",
            "CvGameCoreDLLUtil/include/CustomModsGlobal.h",
            "CvGameCoreDLL_Expansion2/CvGame.cpp",
            "CvGameCoreDLL_Expansion2/CvGame.h",
            "CvGameCoreDLL_Expansion2/CvGameCoreDLL.def",
            "CvGameCoreDLL_Expansion2/VP64RenderEvents.h",
            "CvGameCoreDLL_Expansion2/notes.txt",
            "CvGameDatabase/include/Database.h",
            "CvLocalization/include/Localization.h",
            "CvWorldBuilderMap/include/WorldBuilderMap.h",
            "FirePlace/include/FireWorks/FDefNew.inl",
            "ThirdPartyLibs/Lua51/include/lua.h",
            "build_vp_clang.py",
        ]
    );
    // The fork commit's, not Release-5.5's, written as a Windows checkout holds it.
    assert_eq!(
        fs::read(folder.join("CvGameCoreDLL_Expansion2/CvGame.cpp")).unwrap(),
        b"int b;\r\n"
    );
    assert_eq!(
        fs::read(folder.join("64bit/deps/third-party.lock")).unwrap(),
        b"lua = 5.1\r\n"
    );
    // The Vox Populi version being installed is left as it was.
    assert_eq!(materialized_files(&working_tree), installed);
    assert_eq!(
        fs::read_to_string(working_tree.join("CvGameCoreDLL_Expansion2/CvGame.cpp")).unwrap(),
        "int a;\r\n"
    );
}

/// What Release-5.5 already brought - here half a megabyte of art no compressor shrinks - is
/// not sent again for the fork.
#[test]
fn a_cache_holding_the_release_is_sent_only_what_the_patch_changed() {
    let fixture = Patch64ForkFixture::new();
    let fork_commit = fixture.fork_commit();

    sources(&fixture, &fixture.url())
        .materialize_patch64_source(
            &release("0.1b5h2"),
            &fork_commit,
            None,
            &ProgressReporter::silent(),
        )
        .unwrap();
    let into_an_empty_cache = cache_objects(&fixture);
    fs::remove_dir_all(fixture.store()).unwrap();

    release_5_5_installed(&fixture);
    let before = cache_objects(&fixture);
    sources(&fixture, &fixture.url())
        .materialize_patch64_source(
            &release("0.1b5h2"),
            &fork_commit,
            None,
            &ProgressReporter::silent(),
        )
        .unwrap();
    let into_a_cache_with_the_release = cache_objects(&fixture) - before;

    println!(
        "empty cache: {into_an_empty_cache} bytes; holding Release-5.5: \
         {into_a_cache_with_the_release} bytes"
    );
    assert!(into_an_empty_cache > UNCHANGED_ART_BYTES as u64 / 2);
    assert!(
        into_a_cache_with_the_release < UNCHANGED_ART_BYTES as u64 / 4,
        "{into_a_cache_with_the_release} bytes came in beside Release-5.5"
    );
}

#[test]
fn a_complete_source_is_reused_without_asking_the_network() {
    let fixture = Patch64ForkFixture::new();
    let first = sources(&fixture, &fixture.url())
        .materialize_patch64_source(
            &release("0.1b5h2"),
            &fixture.fork_commit(),
            None,
            &ProgressReporter::silent(),
        )
        .unwrap();
    let probe = first.join("CvGameCoreDLL_Expansion2/notes.txt");
    fs::write(&probe, "left alone").unwrap();

    let offline = sources(&fixture, &fixture.unreachable_url());
    let again = offline
        .materialize_patch64_source(
            &release("0.1b5h2"),
            &fixture.fork_commit(),
            None,
            &ProgressReporter::silent(),
        )
        .unwrap();
    assert_eq!(again, first);
    assert_eq!(fs::read_to_string(&probe).unwrap(), "left alone");

    // Without its record of being finished, a folder is written again rather than trusted.
    fs::remove_file(source_root(&fixture).join(format!("{}.complete", fixture.fork_commit())))
        .unwrap();
    assert!(
        offline
            .materialize_patch64_source(
                &release("0.1b5h2"),
                &fixture.fork_commit(),
                None,
                &ProgressReporter::silent(),
            )
            .is_err()
    );
    sources(&fixture, &fixture.url())
        .materialize_patch64_source(
            &release("0.1b5h2"),
            &fixture.fork_commit(),
            None,
            &ProgressReporter::silent(),
        )
        .unwrap();
    assert_eq!(fs::read(&probe).unwrap(), b"not fingerprinted\r\n");
}

#[test]
fn a_fork_commit_that_is_not_a_full_commit_id_is_refused_before_anything_is_fetched() {
    let fixture = Patch64ForkFixture::new();
    let provider = sources(&fixture, &fixture.url());
    let full = fixture.fork_commit();
    for bad in [
        full[..9].to_owned(),
        full.to_uppercase(),
        "refs/heads/x64".to_owned(),
        format!("{full} "),
        String::new(),
    ] {
        let error = provider
            .materialize_patch64_source(&release("0.1b5h2"), &bad, None, &ProgressReporter::silent())
            .unwrap_err();
        assert!(
            error.message().contains("does not name the source"),
            "{bad:?}: {}",
            error.message()
        );
    }
    assert!(!fixture.store().join("upstream-cache").exists());
    assert!(!source_root(&fixture).exists());
}

/// The lock is the proof the folder is the release's source: a fingerprint that does not match
/// it, or a lock that pins another commit, leaves nothing behind.
#[test]
fn a_source_the_lock_does_not_vouch_for_is_refused() {
    let fixture = Patch64ForkFixture::new();
    let provider = sources(&fixture, &fixture.url());
    for (tag, why) in [
        ("bad-lock", "fingerprint"),
        ("other-commit", "names commit"),
    ] {
        let error = provider
            .materialize_patch64_source(
                &release(tag),
                &fixture.fork_commit(),
                None,
                &ProgressReporter::silent(),
            )
            .unwrap_err();
        assert!(
            error.message().contains("is not the source its release"),
            "{tag}: {}",
            error.message()
        );
        assert!(error.detail().contains(why), "{tag}: {}", error.detail());
        assert_eq!(
            fs::read_dir(source_root(&fixture)).unwrap().count(),
            0,
            "{tag} left something behind"
        );
    }

    // A commit the lock does vouch for but whose tree lacks the tools is not a source either.
    let error = provider
        .materialize_patch64_source(
            &release("Release-5.5"),
            &fixture.release_commit(),
            None,
            &ProgressReporter::silent(),
        )
        .unwrap_err();
    assert!(
        error
            .detail()
            .contains("64bit/tools/x64-dll/closedlib-stubs/"),
        "{}",
        error.detail()
    );
}

#[test]
fn a_tag_the_fork_does_not_have_is_reported_as_missing() {
    let fixture = Patch64ForkFixture::new();
    let error = sources(&fixture, &fixture.url())
        .materialize_patch64_source(
            &release("0.9-never"),
            &fixture.fork_commit(),
            None,
            &ProgressReporter::silent(),
        )
        .unwrap_err();
    assert!(
        error.message().contains("is not in its repository"),
        "{}",
        error.message()
    );
}

/// The newer way (0.1b5h3): the release's tag is the fork commit itself, with no `64bit/`
/// folder, and its manifest names the commit of the patch's own repository whose export tag
/// holds the build tools. They are read at that tag.
#[test]
fn the_tools_are_read_at_the_commit_the_manifest_names() {
    let fixture = Patch64ForkFixture::new();
    release_5_5_installed(&fixture);

    let folder = sources(&fixture, &fixture.url())
        .materialize_patch64_source(
            &release("0.1b5h3"),
            &fixture.fork_commit(),
            Some(support::FIXTURE_TOOLS_COMMIT),
            &ProgressReporter::silent(),
        )
        .unwrap();

    let files = materialized_files(&folder);
    assert!(files.contains(&"64bit/deps/dll.lock".to_owned()), "{files:?}");
    assert!(
        files.contains(&"64bit/tools/x64-dll/closedlib-stubs/common/stublog.cpp".to_owned()),
        "{files:?}"
    );
    assert_eq!(
        fs::read(folder.join("CvGameCoreDLL_Expansion2/CvGame.cpp")).unwrap(),
        b"int b;\r\n"
    );
    // Without the manifest's word the tag is all there is, and this one holds no tools.
    let fixture = Patch64ForkFixture::new();
    assert!(
        sources(&fixture, &fixture.url())
            .materialize_patch64_source(
                &release("0.1b5h3"),
                &fixture.fork_commit(),
                None,
                &ProgressReporter::silent(),
            )
            .is_err()
    );
}

/// Build tools the patch never exported are said to be that, by the tag they should be under.
#[test]
fn a_tools_commit_that_was_not_published_is_said_to_be_missing() {
    let fixture = Patch64ForkFixture::new();
    let unpublished = "76216dd32cccb997cde65a9644a453ad112da4bc";
    let error = sources(&fixture, &fixture.url())
        .materialize_patch64_source(
            &release("0.1b5h3"),
            &fixture.fork_commit(),
            Some(unpublished),
            &ProgressReporter::silent(),
        )
        .unwrap_err();
    assert!(
        error
            .message()
            .contains("has not published the build tools it was built with (the tag export/x64-76216dd)"),
        "{} | {}",
        error.message(),
        error.detail()
    );
}

/// A release cut from the patch's main branch holds its build tools at its own tag: the first
/// place looked in, whatever was or was not exported for it.
#[test]
fn the_tools_are_read_at_the_releases_tag_first() {
    let fixture = Patch64ForkFixture::new();
    let never_exported = "76216dd32cccb997cde65a9644a453ad112da4bc";
    let provider = sources(&fixture, &fixture.url());
    let request = || {
        provider.materialize_patch64_source(
            &release("0.1b5h2"),
            &fixture.fork_commit(),
            Some(never_exported),
            &ProgressReporter::silent(),
        )
    };

    let folder = request().unwrap();

    assert!(folder.join("64bit/deps/dll.lock").is_file());
    // And it is kept: asked for again with the repository gone, it is still the answer.
    let offline = sources(&fixture, &fixture.unreachable_url());
    assert_eq!(
        offline
            .materialize_patch64_source(
                &release("0.1b5h2"),
                &fixture.fork_commit(),
                Some(never_exported),
                &ProgressReporter::silent(),
            )
            .unwrap(),
        folder
    );
}

/// A release's tag whose tools do not vouch for the source is passed over for the exported
/// ones, which do.
#[test]
fn tools_the_lock_does_not_vouch_for_are_passed_over_for_the_exported_ones() {
    let fixture = Patch64ForkFixture::new();
    let folder = sources(&fixture, &fixture.url())
        .materialize_patch64_source(
            &release("bad-lock"),
            &fixture.fork_commit(),
            Some(support::FIXTURE_TOOLS_COMMIT),
            &ProgressReporter::silent(),
        )
        .unwrap();
    let lock = fs::read_to_string(folder.join("64bit/deps/dll.lock")).unwrap();
    assert!(!lock.contains(&"0".repeat(64)), "{lock}");
}

/// A manifest that names no tools commit, at a tag that holds none: said in those words, not
/// as a download that could not be unpacked.
#[test]
fn a_tag_without_the_tools_is_said_to_have_none() {
    let fixture = Patch64ForkFixture::new();
    let error = sources(&fixture, &fixture.url())
        .materialize_patch64_source(
            &release("0.1b5h3"),
            &fixture.fork_commit(),
            None,
            &ProgressReporter::silent(),
        )
        .unwrap_err();
    assert!(
        error
            .message()
            .contains("does not have its build tools at the tag 0.1b5h3"),
        "{}",
        error.message()
    );
}
