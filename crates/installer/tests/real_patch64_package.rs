//! A real release of the 64-bit patch from a folder on this machine - its `vp64-package.json`,
//! its zips and its installer - through the real Core into throwaway game folders (ADR-0050).
//! Nothing is asked of GitHub: a server on localhost stands in for it, and Vox Populi comes from
//! a local git repository with the Release's tag.
//!
//! `#[ignore]`d. Each case leaves three games behind, `32-bit` as it is before the patch,
//! `64-bit`, made the same way and then installed over with the patch, and `back`, 32-bit again
//! after that, which has to be the first to the byte but for the player's `VP64Options.ini`. Run the patch's own installer over the
//! first, and the first two should hold the same files.
//!
//! ```bash
//! CIV5VP_PATCH64_RELEASE=/path/to/the/release's/files \
//! CIV5VP_PATCH64_LABEL=0.1b10 \
//! CIV5VP_VOX_POPULI=/path/to/a/clone/with/the/tag \
//! CIV5VP_TEST_ROOT=/path/to/an/empty/folder \
//!   cargo test -p civ5vp-installer --test real_patch64_package -- --ignored --nocapture
//! ```
//!
//! `CIV5VP_CASE=modpack-std` makes one of the four cases alone, `CIV5VP_NO_EUI=1` without EUI.

use std::collections::BTreeSet;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::mpsc;

use civ5vp_core::{
    BoundaryError, BuildConfiguration, CacheState, Core, DllSource, Flavor, FortyThreeCivs,
    GameFolders, InstallConfiguration, InstallMode, InstallationSource, KnownExeBuild,
    LuaJitEngine, MergeReport, ModRegistration, ModTick, ModpackAssembler, ModpackDatabaseJob,
    ModsUnticked, PATCH64_REPOSITORY, Patch64Choice, Patch64Lookup, Patch64OptionGroup,
    Patch64OptionKind, Patch64Status, ProgressReporter, TicksWritten, Version,
};
use civ5vp_sources::{InstallationSources, LuaJitCache, Patch64Cache, UpstreamCache};
use civ5vp_toolchain::BootstrappedToolchain;

fn env_path(name: &str) -> PathBuf {
    std::env::var_os(name).map_or_else(|| panic!("set {name}"), PathBuf::from)
}

/// The Modpack's databases are not what this is about, and the game's own are needed to merge
/// them: a pack gets empty dumps, the same in both games.
struct NoDatabases;

impl ModpackAssembler for NoDatabases {
    fn cache_state(&self, _gameplay_db: &Path) -> Result<CacheState, BoundaryError> {
        Ok(CacheState::Pristine)
    }

    fn merge_and_dump(
        &self,
        job: &ModpackDatabaseJob,
        _progress: &ProgressReporter,
    ) -> Result<MergeReport, BoundaryError> {
        for dump in [&job.gameplay_dump, &job.text_dump] {
            fs::write(dump, "").unwrap();
        }
        Ok(MergeReport::default())
    }

    fn read_mod_ticks(&self, _database: &Path) -> Result<Option<Vec<ModTick>>, BoundaryError> {
        Ok(None)
    }

    fn write_mod_ticks(
        &self,
        _database: &Path,
        _ticked: &[ModRegistration],
    ) -> Result<TicksWritten, BoundaryError> {
        panic!("nothing is launched here")
    }

    fn untick_mods(
        &self,
        _database: &Path,
        _held: &[String],
        _kept: &[ModRegistration],
    ) -> Result<ModsUnticked, BoundaryError> {
        panic!("nothing is launched here")
    }
}

/// The release in `folder` as GitHub answers for it, under `label`, without the file `without`.
/// Returns the server's address.
fn serve(folder: PathBuf, label: &str, without: &str) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let assets: Vec<String> = fs::read_dir(&folder)
        .unwrap()
        .flatten()
        .filter(|entry| entry.path().is_file())
        .map(|entry| (entry.file_name().into_string().unwrap(), entry))
        .filter(|(name, _)| name != without)
        .map(|(name, entry)| {
            format!(
                r#"{{"name":"{name}","size":{},"digest":null,"browser_download_url":"{base}/files/{name}"}}"#,
                entry.metadata().unwrap().len()
            )
        })
        .collect();
    let releases = format!(
        r#"[{{"tag_name":"{label}","draft":false,"prerelease":false,"published_at":"2026-12-20T00:00:00Z","assets":[{}]}}]"#,
        assets.join(",")
    );
    let listing = format!("/repos/{PATCH64_REPOSITORY}/releases");
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut request = String::new();
            let _ = reader.read_line(&mut request);
            let mut line = String::new();
            while reader.read_line(&mut line).unwrap_or(0) > 2 {
                line.clear();
            }
            let path = request.split(' ').nth(1).unwrap_or_default();
            let body = if path.starts_with(&listing) {
                Some(releases.clone().into_bytes())
            } else {
                path.strip_prefix("/files/")
                    .filter(|name| !name.contains(['/', '\\', '%']))
                    .and_then(|name| fs::read(folder.join(name)).ok())
            };
            let status = if body.is_some() {
                "200 OK"
            } else {
                "404 Not Found"
            };
            let body = body.unwrap_or_default();
            let _ = write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(&body);
        }
    });
    base
}

fn printing_progress() -> ProgressReporter {
    let (sender, receiver) = mpsc::channel::<civ5vp_core::ProgressEvent>();
    std::thread::spawn(move || {
        for event in receiver {
            println!("[{:?}] {}", event.stage, event.message);
        }
    });
    ProgressReporter::to_channel(sender)
}

/// A program file with only the header fields an EXE build is known by.
fn plant_exe(path: &Path, build: &KnownExeBuild) {
    let mut bytes = vec![0_u8; 512];
    bytes[0..2].copy_from_slice(b"MZ");
    bytes[0x3C..0x40].copy_from_slice(&0x40_u32.to_le_bytes());
    bytes[0x40..0x44].copy_from_slice(b"PE\0\0");
    bytes[0x48..0x4C].copy_from_slice(&build.time_date_stamp.to_le_bytes());
    bytes[0x58..0x5A].copy_from_slice(&0x10b_u16.to_le_bytes());
    bytes[0x90..0x94].copy_from_slice(&build.size_of_image.to_le_bytes());
    fs::write(path, bytes).unwrap();
}

/// A game before its first install, with settings of a player in its files.
fn plant_game(at: &Path, build: &KnownExeBuild) -> GameFolders {
    assert!(!at.exists(), "{} is there already", at.display());
    let documents = at.join("mg");
    let folders = GameFolders {
        mods: documents.join("MODS"),
        dlc: at.join("game/Assets/DLC"),
        text: documents.join("Text"),
        game_root: at.join("game"),
    };
    for dir in [
        &folders.mods,
        &folders.text,
        &folders.dlc.join("Expansion2"),
        &folders.dlc.join("DLC_01"),
        &documents.join("cache"),
    ] {
        fs::create_dir_all(dir).unwrap();
    }
    plant_exe(&folders.game_root.join("CivilizationV_DX11.exe"), build);
    for (name, text) in [
        (
            "config.ini",
            "[DisableSystems]\r\nOverlayDebug = 1\r\nDecal = 0\r\nForest = 0\r\nFOW = 0\r\n\
             FluidFOW = 0\r\nDistanceFog = 0\r\nYieldIcons = 0\r\nColorKeyEdit = 1\r\n\
             Waves = 0\r\nTerrain = 0\r\n\r\n[Player]\r\nKept = 1\r\n",
        ),
        (
            "GraphicsSettingsDX11.ini",
            "[GraphicsDetailSettings]\r\nTerrainDetailLevel = 2\r\nTerrain64Chunks = 64\r\n",
        ),
        ("cache/Civ5DebugDatabase.db", ""),
        ("cache/Localization-Merged.db", ""),
    ] {
        fs::write(documents.join(name), text).unwrap();
    }
    // The files of the game a modpack's own copies are made from.
    for name in [
        "UI/InGame/InGame.lua",
        "UI/InGame/CityView/CityView.lua",
        "UI/InGame/LeaderHead/LeaderHeadRoot.lua",
    ] {
        let path = folders.dlc.join("Expansion2").join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "-- a stand-in\r\n").unwrap();
    }
    folders
}

/// Every file under `game` by its path, with its SHA-256.
fn files_of(game: &Path) -> std::collections::BTreeMap<PathBuf, String> {
    let (mut folders, mut files) = (vec![game.to_path_buf()], std::collections::BTreeMap::new());
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                folders.push(path);
            } else {
                let sha = civ5vp_core::sha256_hex_of_file(&path).unwrap();
                files.insert(path.strip_prefix(game).unwrap().to_path_buf(), sha);
            }
        }
    }
    files
}

#[test]
#[ignore = "needs a release of the patch and a clone of Vox Populi on this machine"]
fn a_release_installs_from_its_package_in_both_forms_and_for_both_dlls() {
    let release_folder = env_path("CIV5VP_PATCH64_RELEASE");
    let label = std::env::var("CIV5VP_PATCH64_LABEL").expect("set CIV5VP_PATCH64_LABEL");
    let root = env_path("CIV5VP_TEST_ROOT");
    let store = root.join("store");
    fs::create_dir_all(&store).unwrap();
    let github = serve(release_folder, &label, "");
    let core = Core::new(
        Box::new(
            InstallationSources::new(
                UpstreamCache::new(
                    store.join("upstream-cache"),
                    env_path("CIV5VP_VOX_POPULI").to_str().unwrap(),
                )
                .with_repository_api(format!("{github}/repos/vox-populi")),
                LuaJitCache::new(store.join("luajit-cache")),
            )
            .with_patch64(Patch64Cache::with_url_bases(
                store.join("patch64-cache"),
                &github,
                &github,
            )),
        ),
        Box::new(BootstrappedToolchain::new(store.join("toolchain-cache"))),
        Box::new(NoDatabases),
        store.clone(),
    );
    let progress = printing_progress();
    let catalog = core.patch64_releases(&progress).unwrap();
    let release = catalog.releases().first().expect("the release is listed");
    let package = release
        .package
        .as_ref()
        .expect("it has a vp64-package.json");
    println!(
        "{} for {}: {} options, {} file changes",
        release.label,
        release.vp_release,
        package
            .options
            .iter()
            .map(|group| group.options.len())
            .sum::<usize>(),
        package.file_changes.len()
    );
    let build = package.exe_builds.iter().find(|build| build.ready).unwrap();

    for (form, install_mode) in [
        ("mods", InstallMode::Mods),
        ("modpack", InstallMode::Modpack),
    ] {
        for (variant, forty_three_civs) in [
            ("std", FortyThreeCivs::Disabled),
            ("m43", FortyThreeCivs::Enabled),
        ] {
            let case = root.join(format!("{form}-{variant}"));
            if std::env::var("CIV5VP_CASE").is_ok_and(|only| !case.ends_with(only)) {
                continue;
            }
            for (name, with_the_patch) in [("32-bit", false), ("64-bit", true), ("back", true)] {
                println!("== {form} {variant} {name}");
                let folders = plant_game(&case.join(name), build);
                let mut configuration = InstallConfiguration {
                    source: InstallationSource::UpstreamCache {
                        version: Version::Release(release.vp_release.clone()),
                    },
                    flavor: if std::env::var_os("CIV5VP_NO_EUI").is_some() {
                        Flavor::VoxPopuli { eui: civ5vp_core::Eui::Disabled }
                    } else {
                        Flavor::suggested()
                    },
                    forty_three_civs,
                    build_configuration: BuildConfiguration::Release,
                    install_mode,
                    extra_mods: Vec::new(),
                    luajit: LuaJitEngine::Stock,
                    menu_theme: civ5vp_core::MenuTheme::Stock,
                    dll_source: DllSource::ShippedWhenCurrent,
                    patch64: Patch64Choice::ThirtyTwoBit,
                };
                let install = |configuration: &InstallConfiguration| {
                    let plan = core.plan(configuration, &folders).unwrap_or_else(|error| {
                        panic!("{}\n  {}", error.user_message(), error.log_detail())
                    });
                    core.execute(&plan, &progress).unwrap_or_else(|error| {
                        panic!("{}\n  {}", error.user_message(), error.log_detail())
                    });
                };
                install(&configuration);
                if !with_the_patch {
                    continue;
                }
                configuration.patch64 = Patch64Choice::newest();
                assert!(
                    core.patch64_offer(&configuration, Patch64Lookup::Ready(&catalog))
                        .release()
                        .is_some()
                );
                install(&configuration);
                assert_eq!(
                    core.patch64_status(&folders),
                    Patch64Status::On {
                        label: Some(release.label.clone())
                    }
                );
                let fixed = |change: &civ5vp_core::Patch64FileChange| {
                    let pack = folders.dlc.join("VP_MODPACK");
                    let mods = match install_mode {
                        InstallMode::Mods => folders.mods.clone(),
                        InstallMode::Modpack => pack.join("Mods"),
                    };
                    let root = match change.root {
                        civ5vp_core::Patch64FileRoot::Mods => &mods,
                        civ5vp_core::Patch64FileRoot::Dlc => &folders.dlc,
                        civ5vp_core::Patch64FileRoot::Text => &folders.text,
                    };
                    let ui = change.modpack_ui_copy.as_ref().map(|name| pack.join("UI").join(name));
                    [Some(root.join(&change.path)), ui].into_iter().flatten().any(|path| {
                        path.is_file()
                            && civ5vp_core::sha256_hex_of_file(&path).unwrap() == change.after
                    })
                };
                let (in_place, not): (Vec<_>, Vec<_>) =
                    package.file_changes.iter().partition(|change| fixed(change));
                println!("{} of Vox Populi's files are changed", in_place.len());
                for change in not {
                    println!("  not changed: {}", change.path);
                }
                if name == "back" {
                    configuration.patch64 = Patch64Choice::ThirtyTwoBit;
                    install(&configuration);
                    let (first, mut again) =
                        (files_of(&case.join("32-bit")), files_of(&case.join("back")));
                    assert!(again.remove(Path::new("mg/VP64Options.ini")).is_some());
                    let differs: Vec<&PathBuf> = first
                        .keys()
                        .chain(again.keys())
                        .filter(|path| first.get(*path) != again.get(*path))
                        .collect();
                    assert!(differs.is_empty(), "{differs:?}");
                }
            }
        }
    }
}

/// The same options from the file as from the compiled script of the installer beside it.
#[test]
#[ignore = "needs a release of the patch on this machine"]
fn the_options_of_the_package_are_those_of_the_installer() {
    let release_folder = env_path("CIV5VP_PATCH64_RELEASE");
    let label = std::env::var("CIV5VP_PATCH64_LABEL").expect("set CIV5VP_PATCH64_LABEL");
    let store = env_path("CIV5VP_TEST_ROOT").join("options-store");
    let options = |name: &str, without: &str| -> Vec<Patch64OptionGroup> {
        let github = serve(release_folder.clone(), &label, without);
        let cache = Patch64Cache::with_url_bases(store.join(name), &github, &github);
        let sources = InstallationSources::new(
            UpstreamCache::new(store.join("none"), "none"),
            LuaJitCache::new(store.join("none")),
        )
        .with_patch64(cache);
        let core = Core::new(
            Box::new(sources),
            Box::new(BootstrappedToolchain::new(store.join("none"))),
            Box::new(NoDatabases),
            store.clone(),
        );
        let silent = ProgressReporter::silent();
        let catalog = core.patch64_releases(&silent).unwrap();
        let release = catalog.releases().first().unwrap();
        assert_eq!(release.package.is_some(), without.is_empty());
        core.patch64_option_tree(release, &silent).unwrap()
    };
    let package = options("package", "");
    let installer = options("installer", "vp64-package.json");
    // The two are in different orders; what an option is must be the same.
    let lines = |groups: &[Patch64OptionGroup]| -> BTreeSet<String> {
        groups
            .iter()
            .flat_map(|group| {
                group.options.iter().map(|option| {
                    // An install that writes the default, and one that writes nothing.
                    let mut option = option.clone();
                    option.installs_as.get_or_insert(option.default);
                    // The installer's page has the value it offers behind the last caption
                    // ("...|3"), which reading its script leaves there; the file has it apart.
                    if let Patch64OptionKind::Choice(lines) = &mut option.kind {
                        for line in lines {
                            if let Some((caption, offer)) = line.caption.rsplit_once('|')
                                && let Ok(offer) = offer.parse()
                            {
                                option.offer = Some(offer);
                                line.caption = caption.to_owned();
                            }
                        }
                    }
                    format!("[{}] {option:?}", group.section)
                })
            })
            .collect()
    };
    let (package, installer) = (lines(&package), lines(&installer));
    println!(
        "{} options from the file, {} from the installer",
        package.len(),
        installer.len()
    );
    assert!(!package.is_empty());
    let only: Vec<&String> = package.symmetric_difference(&installer).collect();
    assert!(only.is_empty(), "{only:#?}");
}
