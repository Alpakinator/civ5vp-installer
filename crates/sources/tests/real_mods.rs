//! Real-network test of the catalogue's mods (ADR-0028): each is downloaded from where its
//! author keeps it, unpacked, and found to be the mod the catalogue names.
//!
//! `#[ignore]`d, never deleted: it downloads every mod of the catalogue - about 190 MiB on
//! 2026-12-01 - and proves what the fast suite cannot: that the links still lead to those
//! mods, and that what Dropbox sends, the .7z in it included, is unpacked.
//!
//! ```bash
//! cargo test --release -p civ5vp-sources --test real_mods -- --ignored --nocapture
//! ```

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use civ5vp_core::{ProgressReporter, SourceProvider};
use civ5vp_sources::{
    InstallationSources, IntroCache, LuaJitCache, ModsCache, UPSTREAM_URL, UpstreamCache,
};

fn scratch() -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join("real-mods");
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    path
}

fn files_under(folder: &Path) -> (usize, u64) {
    let (mut files, mut bytes) = (0, 0);
    let mut stack = vec![folder.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(dir).unwrap().flatten() {
            let metadata = entry.metadata().unwrap();
            if metadata.is_dir() {
                stack.push(entry.path());
            } else {
                files += 1;
                bytes += metadata.len();
            }
        }
    }
    (files, bytes)
}

#[test]
#[ignore = "downloads every mod of the catalogue from its author's Dropbox"]
fn every_mod_of_the_catalogue_is_downloaded_and_is_that_mod() {
    let store = scratch();
    let sources = InstallationSources::new(
        UpstreamCache::new(store.join("upstream-cache"), UPSTREAM_URL),
        LuaJitCache::new(store.join("luajit")),
        IntroCache::new(store.join("intro")),
    )
    .with_mods(ModsCache::new(store.join("mods-cache")));

    for listed in civ5vp_core::catalogue() {
        let started = Instant::now();
        let folder = sources
            .fetch_catalogue_mod(&listed, &ProgressReporter::silent())
            .unwrap_or_else(|error| panic!("{}: {} ({})", listed.key, error.message(), error.detail()));
        let modinfo = fs::read_dir(&folder)
            .unwrap()
            .flatten()
            .map(|entry| entry.path())
            .find(|path| path.extension().is_some_and(|extension| extension == "modinfo"))
            .expect("a .modinfo at the top of the folder handed back");
        let text = String::from_utf8_lossy(&fs::read(&modinfo).unwrap()).into_owned();
        let (files, bytes) = files_under(&folder);
        println!(
            "{}: {files} files, {} MiB in {:.1?}; {}",
            listed.key,
            bytes / (1024 * 1024),
            started.elapsed(),
            modinfo.file_name().unwrap().to_string_lossy()
        );
        assert!(
            text.to_ascii_lowercase().contains(&format!("id=\"{}\"", listed.id)),
            "{}: the download is another mod",
            listed.key
        );
    }
}
