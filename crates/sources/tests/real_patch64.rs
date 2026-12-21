//! Real-network test of the Vox Populi 64-bit patch's releases (ADR-0022): the list from
//! GitHub, and release 0.1b5h2 downloaded (about 20 MB), checked and unpacked.
//!
//! `#[ignore]`d, never deleted. Run it with
//!
//! ```text
//! cargo test -p civ5vp-sources --test real_patch64 -- --ignored --nocapture
//! ```
//!
//! It writes under `target/tmp/`. A second run reuses the download and the unpack.

use std::path::Path;

use civ5vp_core::{Patch64OptionKind, ProgressReporter};
use civ5vp_sources::Patch64Cache;

#[test]
#[ignore = "downloads the 64-bit patch from GitHub"]
fn release_0_1b5h2_is_listed_downloaded_and_unpacked() {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("patch64-cache");
    let cache = Patch64Cache::new(root);
    let progress = ProgressReporter::silent();

    let catalog = cache.releases(&progress).unwrap();
    for release in catalog.releases() {
        println!(
            "{} for {} (43 civs: {}) {} sha256 {:?}",
            release.label,
            release.vp_release,
            release.forty_three_civs,
            release.asset_name,
            release.sha256
        );
    }
    let release = catalog
        .find("Release-5.5", "0.1b5h2")
        .expect("0.1b5h2 for Vox Populi 5.5 is listed")
        .clone();
    assert_eq!(
        release.sha256.as_deref(),
        Some("366edec2818b2b21e60232f9f13415c7a90641415356e3255491ee20073a1aee"),
        "from the release's SHA256SUMS.txt"
    );
    assert!(
        catalog
            .find("Release-5.4.8", "0.1b5")
            .is_some_and(|older| !older.forty_three_civs),
        "the std-only installer for 5.4.8"
    );

    let payload = cache.materialize(&release, false, &progress).unwrap();
    assert_eq!(payload.packs.len(), 2);
    let std = payload
        .packs
        .iter()
        .find(|pack| !pack.forty_three_civs)
        .unwrap();
    assert!(
        std.accepted_dlls
            .iter()
            .any(|sha| sha == "fd2fc01f337df5f0f3b0ad839e6cf270d229cb1a3062a7bd22370216052715e7"),
        "Vox Populi 5.5's own DLL: {:?}",
        std.accepted_dlls
    );
    for file in [
        "CvGameCore_Expansion2.dll",
        "vp64helper.exe",
        "vpproxy.ini",
        "VP64/server.exe",
        "VP64/CvGameCore_Expansion2_x64.dll",
    ] {
        assert!(
            std.files.iter().any(|(path, _)| path == file),
            "{file} in {:?}",
            std.files
        );
        assert!(std.root.join(file).is_file(), "{file} unpacked");
    }
    assert!(!std.release_options.is_empty());

    let options: Vec<_> = payload
        .options
        .iter()
        .flat_map(|group| &group.options)
        .collect();
    println!(
        "{} options in {} groups",
        options.len(),
        payload.options.len()
    );
    let renderer = options
        .iter()
        .find(|option| option.key == "ServerRenderer")
        .expect("ServerRenderer");
    assert!(renderer.locked);
    let air = options
        .iter()
        .find(|option| option.key == "FixAirBases")
        .expect("FixAirBases");
    assert_eq!(air.default, 1);
    assert_eq!(air.kind, Patch64OptionKind::Switch);

    let build = payload
        .exe_builds
        .iter()
        .find(|build| build.steam_build == "26577625")
        .expect("Steam build 26577625");
    assert_eq!(build.time_date_stamp, 0x6AF3_837D);
    assert_eq!(build.size_of_image, 0x063A_2000);
    assert!(build.ready);
    assert_eq!(payload.runtime_minimum.as_deref(), Some("14.43.34808"));

    // The second time, nothing is downloaded or unpacked again, and the answer is the same.
    assert_eq!(cache.materialize(&release, false, &progress).unwrap(), payload);
}

/// The profile 0.1b5h2's DLL was compiled with: listed with the release, vouched for by its
/// `SHA256SUMS.txt`, downloaded once and checked (11 MB).
#[test]
#[ignore = "downloads the 64-bit patch's profile from GitHub"]
fn release_0_1b5h2s_profile_is_listed_downloaded_and_checked() {
    const FORK_COMMIT: &str = "8459e414dd4d3c166ec89d16a27f299a910958c0";
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("patch64-cache");
    let cache = Patch64Cache::new(root);
    let progress = ProgressReporter::silent();

    let catalog = cache.releases(&progress).unwrap();
    let release = catalog
        .find("Release-5.5", "0.1b5h2")
        .expect("0.1b5h2 for Vox Populi 5.5 is listed")
        .clone();
    let profile = release.profile.as_deref().expect("0.1b5h2 has a profile");
    println!("{} {} bytes sha256 {:?}", profile.asset_name, profile.size, profile.sha256);
    assert_eq!(profile.asset_name, "vp64-8459e414d.profdata");
    assert!(profile.is_for(FORK_COMMIT));

    let path = cache
        .profile(&release, FORK_COMMIT, &progress)
        .unwrap()
        .expect("the profile of this source");
    assert_eq!(std::fs::metadata(&path).unwrap().len(), profile.size);
    // IndexedInstrProf's magic: what `llvm-profdata merge` writes.
    assert_eq!(&std::fs::read(&path).unwrap()[..8], b"\xfflprofi\x81");
    assert_eq!(
        cache.profile(&release, FORK_COMMIT, &progress).unwrap(),
        Some(path),
        "kept: a second ask downloads nothing"
    );
    assert_eq!(
        cache
            .profile(&release, "79e4e810066d7a0c12007f0427eb7b93e28e54f0", &progress)
            .unwrap(),
        None,
        "not the profile of another source"
    );
    // The releases before it have none.
    assert!(
        catalog
            .find("Release-5.5", "0.1b5h1")
            .is_some_and(|older| older.profile.is_none())
    );
}
