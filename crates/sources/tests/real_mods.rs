//! Real-network test of the catalogue's mods (ADR-0028): each is downloaded from where its
//! author keeps it, unpacked, and found to be the mod the catalogue names.
//!
//! `#[ignore]`d, never deleted: it downloads every mod of the catalogue - about 190 MiB on
//! 2026-12-01 - and proves what the fast suite cannot: that the links still lead to those
//! mods, and that what Dropbox sends, the .7z in it included, is unpacked.
//!
//! ```bash
//! cargo test --release -p civ5vp-sources --test real_mods every_mod -- --ignored --nocapture
//! ```
//!
//! And for a mod that is to be added: whether its link gives the installer a mod, and the
//! block to put in `assets/mods-catalogue.txt` if it does.
//!
//! ```bash
//! CIV5VP_MOD_LINK="https://github.com/<user>/<repo>" \
//!   cargo test --release -p civ5vp-sources --test real_mods a_link -- --ignored --nocapture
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
        let fetched = sources
            .fetch_catalogue_mod(&listed, &ProgressReporter::silent())
            .unwrap_or_else(|error| panic!("{}: {} ({})", listed.key, error.message(), error.detail()));
        // Asked again without a download, the mark is the one that came with the files.
        assert_eq!(sources.catalogue_mod_mark(&listed), fetched.mark, "{}", listed.key);
        println!("{}: marked {:?}", listed.key, fetched.mark);
        let folder = fetched.root;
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

/// What stands between `before` and `after` in `text`, the first time.
fn between<'a>(text: &'a str, before: &str, after: &str) -> Option<&'a str> {
    let rest = &text[text.find(before)? + before.len()..];
    Some(rest[..rest.find(after)?].trim())
}

#[test]
#[ignore = "downloads the mod at CIV5VP_MOD_LINK"]
fn a_link_gives_the_installer_a_mod() {
    let link = std::env::var("CIV5VP_MOD_LINK").expect("set CIV5VP_MOD_LINK");
    let store = scratch();
    let sources = InstallationSources::new(
        UpstreamCache::new(store.join("upstream-cache"), UPSTREAM_URL),
        LuaJitCache::new(store.join("luajit")),
        IntroCache::new(store.join("intro")),
    )
    .with_mods(ModsCache::new(store.join("mods-cache")));
    let asked = civ5vp_core::CatalogueMod {
        key: "a-link".to_owned(),
        name: "the mod at the link".to_owned(),
        by: String::new(),
        id: String::new(),
        download: link.clone(),
    };
    let fetched = sources
        .fetch_catalogue_mod(&asked, &ProgressReporter::silent())
        .unwrap_or_else(|error| panic!("{} ({})", error.message(), error.detail()));
    match &fetched.mark {
        Some(mark) => println!("New versions are seen without a download, by its mark: {mark}"),
        None => println!(
            "The place it is kept gives no mark: a new version is seen only by downloading it."
        ),
    }
    let folder = fetched.root;
    let modinfo = fs::read_dir(&folder)
        .unwrap()
        .flatten()
        .map(|entry| entry.path())
        .find(|path| path.extension().is_some_and(|extension| extension == "modinfo"))
        .expect("a .modinfo at the top of the folder handed back");
    let text = String::from_utf8_lossy(&fs::read(&modinfo).unwrap()).into_owned();
    let tag = between(&text, "<Mod ", ">").expect("a <Mod> tag");
    let id = between(tag, "id=\"", "\"").expect("an ID").to_ascii_lowercase();
    let version = between(tag, "version=\"", "\"").expect("a version");
    let name = between(&text, "<Name>", "</Name>").unwrap_or("?");
    let by = between(&text, "<Authors>", "</Authors>").unwrap_or("?");
    let saves = between(&text, "<AffectsSavedGames>", "</AffectsSavedGames>").unwrap_or("not said");
    let (files, bytes) = files_under(&folder);
    println!(
        "It is a mod: {files} files, {} KiB, version {version}, AffectsSavedGames {saves}, in \
         the folder \"{}\".\n\n[key-of-your-choosing]\nname = {name}\nby = {by}\nid = {id}\n\
         download = {link}\n",
        bytes / 1024,
        folder.file_name().unwrap().to_string_lossy()
    );
}
