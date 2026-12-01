//! Real-network test of the 64-bit patch's DLL source (ADR-0023): release 0.1b5h2's fork commit
//! and tag fetched from `artemigkh/Community-Patch-DLL` into an Upstream Cache, once beside
//! Vox Populi's `Release-5.5` and once into an empty one, and the folders the build reads
//! written out and checked against the patch's own lock.
//!
//! `#[ignore]`d, never deleted: it downloads Release-5.5 (about 150 MiB) and takes minutes. Run
//! it with
//!
//! ```text
//! cargo test -p civ5vp-sources --test real_patch64_source -- --ignored --nocapture
//! ```
//!
//! It writes under `target/tmp/real-patch64-source/`, fresh every run. "Transferred" is how much
//! the cache's object store grew - an upper bound on the wire, as in `real_upstream.rs`.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use civ5vp_core::{ProgressReporter, SourceProvider, Version};
use civ5vp_sources::{
    InstallationSources, IntroCache, LuaJitCache, Patch64Cache, UPSTREAM_URL, UpstreamCache,
};

/// `built.fork_commit` in 0.1b5h2's `manifest.json`: Release-5.5 and 38 commits of the patch's.
const FORK_COMMIT: &str = "8459e414dd4d3c166ec89d16a27f299a910958c0";
/// `built.tools_commit` in the same manifest: the patch's tag `export/x64-c44bba5`, which holds
/// the folder `64bit/`.
const TOOLS_COMMIT: &str = "c44bba59477f9beac4094de76f155379ceeb97d8";

/// What the fork commit and the tag may add to a cache that holds Release-5.5.
///
/// Measured on 2026-11-29: 19.1 MiB in 11 s - 3.7 MiB for the fork commit's 38 commits of DLL
/// changes, 15.4 MiB for the tag's `64bit/` folder, of which the build reads about 90 KiB (git
/// cannot fetch part of a tree). Into an empty cache the same two fetches cost 162.1 MiB in
/// 68 s, Release-5.5 alone 146.6 MiB.
const BESIDE_THE_RELEASE_CEILING: u64 = 40 * 1024 * 1024;

fn scratch(name: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("real-patch64-source")
        .join(name);
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    path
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

fn mib(bytes: u64) -> String {
    format!("{:.1} MiB", bytes as f64 / (1024.0 * 1024.0))
}

fn sources(store: &Path) -> InstallationSources {
    InstallationSources::new(
        UpstreamCache::new(store.join("upstream-cache"), UPSTREAM_URL),
        LuaJitCache::new(store.join("luajit")),
        IntroCache::new(store.join("intro")),
    )
    .with_patch64(Patch64Cache::new(store.join("patch64-cache")))
}

#[test]
#[ignore = "downloads Release-5.5 and the 64-bit patch's source from GitHub"]
fn release_0_1b5h2s_source_is_fetched_beside_release_5_5_and_matches_its_lock() {
    let progress = ProgressReporter::silent();
    let release = Patch64Cache::new(scratch("catalog"))
        .releases(&progress)
        .unwrap()
        .find("Release-5.5", "0.1b5h2")
        .expect("0.1b5h2 for Vox Populi 5.5 is listed")
        .clone();
    println!("release {} at tag {}", release.label, release.tag);

    // Beside Release-5.5, as a player who installs Vox Populi 5.5 and compiles the patch's DLL.
    let store = scratch("beside-release-5.5");
    let objects = store.join("upstream-cache/.git/objects");
    let started = Instant::now();
    UpstreamCache::new(store.join("upstream-cache"), UPSTREAM_URL)
        .materialize(&Version::Release("Release-5.5".to_owned()), &progress)
        .unwrap();
    let release_bytes = object_store_bytes(&objects);
    println!(
        "Release-5.5 into an empty cache: {} in {:.1?}",
        mib(release_bytes),
        started.elapsed()
    );

    let provider = sources(&store);
    let (sender, events) = std::sync::mpsc::channel();
    let started = Instant::now();
    let folder = provider
        .materialize_patch64_source(&release, FORK_COMMIT, Some(TOOLS_COMMIT), &ProgressReporter::to_channel(sender))
        .unwrap();
    let beside = object_store_bytes(&objects) - release_bytes;
    println!(
        "the patch's source beside Release-5.5: {} in {:.1?}",
        mib(beside),
        started.elapsed()
    );
    for event in events.try_iter() {
        println!("  {}", event.message);
    }
    // The fingerprint check passed, or there would be no folder; say what it covered.
    let lock = fs::read_to_string(folder.join("64bit/deps/dll.lock")).unwrap();
    let fingerprint = lock
        .lines()
        .find(|line| line.starts_with("fingerprint"))
        .unwrap();
    println!("matched {fingerprint}");
    assert!(lock.contains(&format!("commit      = {FORK_COMMIT}")));
    for path in [
        "build_vp_clang.py",
        "CvGameCoreDLL_Expansion2/CvGameCoreDLL.def",
        "CvGameCoreDLL_Expansion2/VP64RenderEvents.h",
        "CvGameCoreDLLUtil/include/CustomModsGlobal.h",
        "ThirdPartyLibs/Lua51/include/lua.h",
        "64bit/tools/x64-dll/closedlib-stubs/common/stublog.cpp",
    ] {
        assert!(folder.join(path).is_file(), "{path}");
    }
    assert!(
        beside < BESIDE_THE_RELEASE_CEILING,
        "{} beside Release-5.5",
        mib(beside)
    );
    // Release-5.5 is still what the Upstream Cache's working tree holds.
    assert!(store.join("upstream-cache/(2) Vox Populi").is_dir());
    assert!(!store.join("upstream-cache/64bit").exists());

    let started = Instant::now();
    assert_eq!(
        provider
            .materialize_patch64_source(&release, FORK_COMMIT, Some(TOOLS_COMMIT), &progress)
            .unwrap(),
        folder
    );
    println!("again: {:.1?}", started.elapsed());

    // Into an empty cache, for comparison.
    let empty = scratch("empty-cache");
    let started = Instant::now();
    sources(&empty)
        .materialize_patch64_source(&release, FORK_COMMIT, Some(TOOLS_COMMIT), &progress)
        .unwrap();
    println!(
        "the patch's source into an empty cache: {} in {:.1?}",
        mib(object_store_bytes(
            &empty.join("upstream-cache/.git/objects")
        )),
        started.elapsed()
    );
}

/// `built.fork_commit` and `built.tools_commit` in 0.1b5h3's `manifest.json`. Its GitHub tag is
/// the fork commit, with no `64bit/` folder; the tools are under `export/x64-76216dd`, which
/// the patch pushed on 2026-12-01, a day after the release.
const H3_FORK_COMMIT: &str = "79e4e810066d7a0c12007f0427eb7b93e28e54f0";
const H3_TOOLS_COMMIT: &str = "76216dd32cccb997cde65a9644a453ad112da4bc";

#[test]
#[ignore = "downloads the 64-bit patch's source from GitHub"]
fn release_0_1b5h3s_source_is_fetched_through_its_export_tag_and_matches_its_lock() {
    let progress = ProgressReporter::silent();
    let release = Patch64Cache::new(scratch("catalog-h3"))
        .releases(&progress)
        .unwrap()
        .find("Release-5.5", "0.1b5h3")
        .expect("0.1b5h3 for Vox Populi 5.5 is listed")
        .clone();
    let store = scratch("h3-empty-cache");
    let started = Instant::now();
    let folder = sources(&store)
        .materialize_patch64_source(&release, H3_FORK_COMMIT, Some(H3_TOOLS_COMMIT), &progress)
        .unwrap();
    println!("the source of {}: {:.1?}, at {}", release.label, started.elapsed(), folder.display());

    let lock = fs::read_to_string(folder.join("64bit/deps/dll.lock")).unwrap();
    assert!(lock.contains(&format!("commit      = {H3_FORK_COMMIT}")));
    assert!(
        folder
            .join("64bit/tools/x64-dll/closedlib-stubs/common/stublog.cpp")
            .is_file()
    );
}

/// `built.fork_commit` and `built.tools_commit` in 0.1b6's `manifest.json`: the first release
/// cut from the main branch of the patch's repository, its own tag holding the folder
/// `64bit/` again (2026-12-01).
const B6_FORK_COMMIT: &str = "126d6de1a5a19f3cd556a7045314a57be31c8ffa";
const B6_TOOLS_COMMIT: &str = "ce806d321975f0bace340cab5a250257204abcce";

#[test]
#[ignore = "downloads the 64-bit patch's source from GitHub"]
fn release_0_1b6s_source_is_fetched_at_its_own_tag_and_matches_its_lock() {
    let progress = ProgressReporter::silent();
    let release = Patch64Cache::new(scratch("catalog-b6"))
        .releases(&progress)
        .unwrap()
        .find("Release-5.5", "0.1b6")
        .expect("0.1b6 for Vox Populi 5.5 is listed")
        .clone();
    let store = scratch("b6-empty-cache");
    let started = Instant::now();
    let folder = sources(&store)
        .materialize_patch64_source(&release, B6_FORK_COMMIT, Some(B6_TOOLS_COMMIT), &progress)
        .unwrap();
    println!("the source of {}: {:.1?}, at {}", release.label, started.elapsed(), folder.display());

    let lock = fs::read_to_string(folder.join("64bit/deps/dll.lock")).unwrap();
    assert!(lock.contains(&format!("commit      = {B6_FORK_COMMIT}")));
    let marker = fs::read_to_string(folder.with_extension("complete")).unwrap();
    assert!(marker.contains(" 0.1b6 "), "read at its own tag: {marker}");
}
