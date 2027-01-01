//! Stand-ins for the Core's three boundaries, for the shell tests and screen previews.
//!
//! The shipped binary wires [`crate::wiring`] instead. These exist so the `egui_kittest`
//! suite can drive a whole install offline:
//!
//! * [`DirectorySourceProvider`] handles the Local Repo case for real - a folder is a folder
//!   - and refuses the Upstream Cache, which would need the network.
//! * [`PlaceholderToolchainRunner`] writes a marker file instead of compiling, keeping the
//!   1.1 GB Toolchain Bootstrap and the multi-minute compile out of the fast suite.
//! * [`PlaceholderModpackAssembler`] writes marker dumps instead of merging databases,
//!   keeping SQLite work out of the shell suite.

use std::fs;
use std::path::{Path, PathBuf};

use civ5vp_core::{
    BoundaryError, BuildRequest, CacheState, Core, InstallationSource, MaterializedSource,
    ModpackAssembler, ModpackDatabaseJob, ProgressReporter, SourceProvider, Stage, ToolchainRunner,
};

/// What [`PlaceholderToolchainRunner`] writes where the Built DLL belongs.
pub const PLACEHOLDER_DLL_CONTENTS: &str =
    "Civ 5 VP Installer placeholder. This is NOT a compiled DLL - ticket 06 replaces it.\n";

/// What [`PlaceholderModpackAssembler`] writes where the database dumps belong.
pub const PLACEHOLDER_DUMP_CONTENTS: &str =
    "Civ 5 VP Installer placeholder. This is NOT a database dump.\n";

/// A Core wired to the placeholder boundaries.
pub fn core(work_dir: PathBuf) -> Core {
    Core::new(
        Box::new(DirectorySourceProvider),
        Box::new(PlaceholderToolchainRunner {
            build_dir: work_dir.join("build"),
            held: None,
        }),
        Box::new(PlaceholderModpackAssembler),
        work_dir,
    )
}

/// [`core`] whose DLL build waits while `held` is set, as a real compile takes its minutes -
/// and ends when the install is cancelled, as a real one does. For the shell's tests of Cancel.
pub fn core_holding_the_build(
    work_dir: PathBuf,
    held: std::sync::Arc<std::sync::atomic::AtomicBool>,
) -> Core {
    Core::new(
        Box::new(DirectorySourceProvider),
        Box::new(PlaceholderToolchainRunner {
            build_dir: work_dir.join("build"),
            held: Some(held),
        }),
        Box::new(PlaceholderModpackAssembler),
        work_dir,
    )
}

/// Serves a Local Repo exactly as it sits on disk - no git operation runs against it.
pub struct DirectorySourceProvider;

/// The version of the stand-in mod a catalogue download hands out: a test raises it to have
/// the author bring out a new one.
pub static STAND_IN_MOD_VERSION: std::sync::atomic::AtomicU32 =
    std::sync::atomic::AtomicU32::new(1);

impl SourceProvider for DirectorySourceProvider {
    /// The stand-in mod's mark: its version.
    fn catalogue_mod_mark(&self, _listed: &civ5vp_core::CatalogueMod) -> Option<String> {
        let version = STAND_IN_MOD_VERSION.load(std::sync::atomic::Ordering::SeqCst);
        Some(format!("stand-in {version}"))
    }

    /// A stand-in for the mod: its `.modinfo` and one file that says its version.
    fn fetch_catalogue_mod(
        &self,
        listed: &civ5vp_core::CatalogueMod,
        progress: &ProgressReporter,
    ) -> Result<civ5vp_core::FetchedMod, BoundaryError> {
        let version = STAND_IN_MOD_VERSION.load(std::sync::atomic::Ordering::SeqCst);
        progress.report(Stage::Fetch, format!("Downloading {}.", listed.name));
        let folder = std::env::temp_dir()
            .join(format!("civ5vp-stand-in-mods-{}", std::process::id()))
            .join(&listed.key);
        let written = (|| {
            let _ = std::fs::remove_dir_all(&folder);
            std::fs::create_dir_all(&folder)?;
            std::fs::write(
                folder.join(format!("{}.modinfo", listed.key)),
                format!(
                    "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<Mod id=\"{}\" \
                     version=\"{version}\">\n  <Properties>\n    <Name>{}</Name>\n    \
                     <AffectsSavedGames>1</AffectsSavedGames>\n  </Properties>\n</Mod>\n",
                    listed.id, listed.name
                ),
            )?;
            std::fs::write(folder.join("version.txt"), version.to_string())
        })();
        written
            .map(|()| civ5vp_core::FetchedMod {
                root: folder.clone(),
                mark: Some(format!("stand-in {version}")),
            })
            .map_err(|error: std::io::Error| {
            BoundaryError::new(
                "The stand-in mod could not be written.",
                format!("{}: {error}", folder.display()),
            )
        })
    }

    fn on_disk(&self, source: &InstallationSource) -> Option<PathBuf> {
        match source {
            InstallationSource::LocalRepo { path } => path.is_dir().then(|| path.clone()),
            InstallationSource::UpstreamCache { .. } => None,
        }
    }

    fn materialize(
        &self,
        source: &InstallationSource,
        progress: &ProgressReporter,
    ) -> Result<MaterializedSource, BoundaryError> {
        match source {
            InstallationSource::LocalRepo { path } => {
                if path.as_os_str().is_empty() {
                    return Err(BoundaryError::new(
                        "Choose the folder holding your Vox Populi checkout.",
                        "local repo path was empty",
                    ));
                }
                if !path.is_dir() {
                    return Err(BoundaryError::new(
                        format!(
                            "There is no folder at {}. Check the path and try again.",
                            path.display()
                        ),
                        format!("local repo path is not a directory: {}", path.display()),
                    ));
                }
                progress.report(
                    Stage::Fetch,
                    format!("Using the checkout at {}.", path.display()),
                );
                // Content-derived, like the real Local Repo provider - so the shell tests
                // exercise the same skip-and-rebuild behaviour the shipped installer has.
                let source_identity =
                    civ5vp_core::dll_source_identity(path).map_err(|unreadable| {
                        BoundaryError::new(
                            format!(
                                "A file in the repository could not be read: {}.",
                                unreadable.display()
                            ),
                            format!("unreadable while fingerprinting: {}", unreadable.display()),
                        )
                    })?;
                Ok(MaterializedSource {
                    root: path.clone(),
                    source_identity,
                    git_description: None,
                })
            }
            InstallationSource::UpstreamCache { .. } => Err(BoundaryError::new(
                "Downloading versions from GitHub is not available in this build yet. \
                 Point the installer at a local checkout instead.",
                "upstream cache provider arrives with ticket 04",
            )),
        }
    }

    fn available_versions(
        &self,
        _progress: &ProgressReporter,
    ) -> Result<civ5vp_core::VersionCatalog, BoundaryError> {
        Ok(fixture_version_catalog())
    }

    /// The 64-bit patch's releases a fixture GitHub would list: the page offers the patch
    /// for the fixture's newest Release, as the real one does for Vox Populi 5.5.
    fn patch64_releases(
        &self,
        _progress: &ProgressReporter,
    ) -> Result<civ5vp_core::Patch64Catalog, BoundaryError> {
        Ok(fixture_patch64_catalog())
    }

    /// A release's options, and nothing to install: a preview shows the patch's options page,
    /// and an install from it stops before the game is touched, as with no network.
    fn materialize_patch64(
        &self,
        release: &civ5vp_core::Patch64Release,
        _forty_three_civs: bool,
        _progress: &ProgressReporter,
    ) -> Result<civ5vp_core::Patch64Payload, BoundaryError> {
        Ok(civ5vp_core::Patch64Payload {
            release: release.clone(),
            packs: Vec::new(),
            options: fixture_patch64_options(),
            exe_builds: Vec::new(),
            runtime_minimum: None,
            changes_root: None,
        })
    }

    fn unofficial_versions(
        &self,
        releases: &[String],
        _progress: &ProgressReporter,
    ) -> Result<Vec<civ5vp_core::UnofficialVersion>, BoundaryError> {
        Ok(fixture_unofficial_versions(releases))
    }

    fn materialize_luajit(&self, progress: &ProgressReporter) -> Result<PathBuf, BoundaryError> {
        progress.report(Stage::Fetch, "Using a placeholder LuaJIT source tree.");
        placeholder_luajit_source()
    }
}

/// An empty stand-in for the pinned LuaJIT checkout: the two directories the build looks for
/// and nothing inside them. The fast suite must not clone LuaJIT, and the placeholder toolchain
/// runner never reads a byte of it.
fn placeholder_luajit_source() -> Result<PathBuf, BoundaryError> {
    let root = std::env::temp_dir().join("civ5vp-placeholder-luajit");
    for directory in ["src", "dynasm"] {
        fs::create_dir_all(root.join(directory)).map_err(|err| {
            BoundaryError::new(
                "Could not prepare the placeholder LuaJIT source folder.",
                format!("placeholder provider: {err}"),
            )
        })?;
    }
    Ok(root)
}

/// The unofficial list every offline surface shares: two changes after each Release named,
/// oldest range first, one of them with a summary far too long for any dropdown - the shape
/// the shell has to cope with.
pub fn fixture_unofficial_versions(releases: &[String]) -> Vec<civ5vp_core::UnofficialVersion> {
    let mut versions = Vec::new();
    // Oldest range first, the way the real provider builds it.
    for (index, release) in releases.iter().enumerate().rev() {
        let base = release.trim_start_matches("Release-").to_owned();
        let seed = char::from(b'c' + index as u8);
        versions.push(civ5vp_core::UnofficialVersion {
            label: format!("{base}.01"),
            summary: "Fix a promotion".to_owned(),
            commit: seed.to_string().repeat(40),
        });
        versions.push(civ5vp_core::UnofficialVersion {
            label: format!("{base}.02"),
            summary: "A very long commit message that certainly does not fit into the \
                      width of any dropdown a version picker could reasonably draw"
                .to_owned(),
            commit: char::from(b'A' + index as u8).to_string().repeat(40),
        });
    }
    versions
}

/// The catalog every offline surface shares - the fake provider, the screen previews - so
/// the shell tests and baselines can draw the picker without a socket.
pub fn fixture_version_catalog() -> civ5vp_core::VersionCatalog {
    civ5vp_core::VersionCatalog::from_remote_refs([
        ("refs/tags/Release-5.2", "b".repeat(40)),
        ("refs/tags/Release-5.1", "a".repeat(40)),
        ("refs/heads/master", "c".repeat(40)),
    ])
}

/// The 64-bit patch's releases a preview shows: one for the fixture catalog's newest Release,
/// as GitHub lists them. Previews never open a socket.
pub fn fixture_patch64_catalog() -> civ5vp_core::Patch64Catalog {
    let release = |label: &str, published: &str| civ5vp_core::Patch64Release {
        label: label.to_owned(),
        tag: label.to_owned(),
        vp_release: "Release-5.2".to_owned(),
        forty_three_civs: true,
        asset_name: format!("VP64-Patch-{label}-for-VP5.2.exe"),
        asset_url: String::new(),
        size: 0,
        sha256: None,
        published: published.to_owned(),
        prerelease: false,
        profile: None,
        package: None,
        needs_newer_launcher: false,
    };
    civ5vp_core::Patch64Catalog::new(vec![
        release("0.1b5h2", "2026-11-29T06:35:59Z"),
        release("0.1b5h1", "2026-11-28T19:47:02Z"),
    ])
}

/// A few of the 64-bit patch's options as its 0.1b5h2 installer lists them, for the preview
/// of its options: a locked switch with one under it, a choice, a range and a text.
pub fn fixture_patch64_options() -> Vec<civ5vp_core::Patch64OptionGroup> {
    use civ5vp_core::{Patch64Option, Patch64OptionGroup, Patch64OptionKind, Patch64ValueChoice};
    let option =
        |section: &str, key: &str, title: &str, default: i32, min: i32, max: i32| Patch64Option {
            section: section.to_owned(),
            key: key.to_owned(),
            title: title.to_owned(),
            help: format!("{title}."),
            default,
            installs_as: None,
            min,
            max,
            offer: None,
            kind: Patch64OptionKind::Switch,
            depth: 1,
            needs: None,
            locked: false,
            main_switch: false,
        };
    let choice = |low: i32, high: i32, caption: &str| Patch64ValueChoice {
        low,
        high,
        caption: caption.to_owned(),
    };
    vec![
        Patch64OptionGroup {
            section: "Renderer".to_owned(),
            options: vec![
                Patch64Option {
                    kind: Patch64OptionKind::Choice(vec![
                        choice(
                            -1,
                            -1,
                            "-1 = prevent gray tiles by caching the whole map (default)",
                        ),
                        choice(
                            0,
                            128,
                            "0 to 128 = only the tiles within that many rings of the screen",
                        ),
                    ]),
                    ..option(
                        "Renderer",
                        "BakedTileCameraRadius",
                        "How much of the map's terrain stays baked",
                        -1,
                        -1,
                        128,
                    )
                },
                Patch64Option {
                    locked: true,
                    ..option(
                        "Renderer",
                        "ServerRenderer",
                        "Server draws the map's terrain",
                        0,
                        0,
                        1,
                    )
                },
                Patch64Option {
                    depth: 2,
                    needs: Some("ServerRenderer".to_owned()),
                    // Off by the patch's default, on in the release's option set: what an
                    // install writes.
                    installs_as: Some(1),
                    ..option("Renderer", "ServerUnits", "Server draws the units", 0, 0, 1)
                },
            ],
        },
        Patch64OptionGroup {
            section: "Performance".to_owned(),
            options: vec![Patch64Option {
                kind: Patch64OptionKind::Choice(vec![
                    choice(0, 0, "0 = off (default)"),
                    choice(1, 1, "1 = on"),
                    choice(
                        2,
                        2,
                        "2 = on, but the next AI waits until the last moves are shown",
                    ),
                ]),
                ..option(
                    "Performance",
                    "AiSkipVisualDrain",
                    "AI players' turns end before last moves shown",
                    0,
                    0,
                    2,
                )
            }],
        },
        Patch64OptionGroup {
            section: "Extras".to_owned(),
            options: vec![
                Patch64Option {
                    main_switch: true,
                    ..option("Extras", "EnableBugfixes", "Bugfixes", 1, 0, 1)
                },
                Patch64Option {
                    depth: 2,
                    needs: Some("EnableBugfixes".to_owned()),
                    ..option(
                        "Extras",
                        "FixAirBases",
                        "Aircraft shown at their base after a move",
                        1,
                        0,
                        1,
                    )
                },
                Patch64Option {
                    main_switch: true,
                    ..option(
                        "Extras",
                        "EnableVisualAdditions",
                        "Visual additions",
                        0,
                        0,
                        1,
                    )
                },
                Patch64Option {
                    depth: 2,
                    needs: Some("EnableVisualAdditions".to_owned()),
                    ..option(
                        "Extras",
                        "QuickCombatAnimations",
                        "Quick combat animations",
                        0,
                        0,
                        1,
                    )
                },
            ],
        },
        Patch64OptionGroup {
            section: "Shell".to_owned(),
            options: vec![Patch64Option {
                kind: Patch64OptionKind::Text {
                    on_text: "[VP64] ".to_owned(),
                },
                ..option(
                    "Shell",
                    "WindowTitlePrefix",
                    "Show [VP64] in the window title",
                    1,
                    0,
                    1,
                )
            }],
        },
    ]
}

/// What [`PlaceholderToolchainRunner`] puts in the game for LuaJIT.
pub const PLACEHOLDER_LUAJIT: &str = "fake luajit engine, exporting luaJIT_version";

/// Writes a marker where the Built DLL belongs, so the rest of the pipeline can be exercised
/// without a 580 MB toolchain download and a multi-minute compile.
pub struct PlaceholderToolchainRunner {
    /// Stands in for the Toolchain Cache: once a build has run, the first-run note stops -
    /// the same life cycle the real runner has, so the shell tests can watch it disappear.
    build_dir: PathBuf,
    /// While set, a DLL build waits ([`core_holding_the_build`]).
    held: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
}

impl ToolchainRunner for PlaceholderToolchainRunner {
    fn build_dll(
        &self,
        request: &BuildRequest,
        progress: &ProgressReporter,
    ) -> Result<(), BoundaryError> {
        progress.report(
            Stage::Build,
            "Writing a placeholder DLL - no compiler runs in this build.",
        );
        while self
            .held
            .as_ref()
            .is_some_and(|held| held.load(std::sync::atomic::Ordering::SeqCst))
        {
            if progress.is_cancelled() {
                return Err(BoundaryError::new("Cancelled.", "cancelled by the player"));
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        fs::write(&request.output_path, PLACEHOLDER_DLL_CONTENTS).map_err(|err| {
            BoundaryError::new(
                format!(
                    "Could not write the DLL to {}. Check that the folder is writable.",
                    request.output_path.display()
                ),
                format!("placeholder runner write failed: {err}"),
            )
        })
    }

    fn build_luajit(
        &self,
        request: &civ5vp_core::LuaJitBuildRequest,
        progress: &ProgressReporter,
    ) -> Result<(), BoundaryError> {
        progress.report(Stage::Build, "Faking a LuaJIT build.");
        if let Some(parent) = request.output_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        fs::write(&request.output_path, PLACEHOLDER_LUAJIT).map_err(|err| {
            BoundaryError::new(
                "The LuaJIT engine could not be built.",
                format!("fake runner: {err}"),
            )
        })
    }

    fn toolchain_identity(&self) -> String {
        "placeholder-toolchain-0".to_owned()
    }

    /// As a launcher the release workflow built: LuaJIT comes ready-made, and only a DLL that
    /// is compiled needs the build tools.
    fn luajit_ready_made(&self) -> bool {
        true
    }

    /// The engine its install puts in the game, as a release launcher's would.
    fn ready_made_luajit(&self) -> Option<&[u8]> {
        Some(PLACEHOLDER_LUAJIT.as_bytes())
    }

    fn first_run_expectation(&self) -> Option<String> {
        if self
            .build_dir
            .join(civ5vp_core::BUILT_DLL_FILE_NAME)
            .is_file()
        {
            return None;
        }
        Some(
            "The first install downloads about 1.1 GB of build tools, once, and usually takes \
             10 to 25 minutes. Later installs take seconds to minutes."
                .to_owned(),
        )
    }

    /// Only a mod that changes the game's DLL has these downloaded without being asked for.
    fn patch64_first_run_expectation(&self) -> Option<String> {
        Some(
            "The first 64-bit build downloads about 1 GB of build tools, once.".to_owned(),
        )
    }

    /// Nothing here reads a flag file, so there is never an override to report.
    fn dll_flag_override(&self) -> Option<String> {
        None
    }
}

/// Believes any readable cache file is pristine unless it says "modded", and writes marker
/// dumps - the same shape the Core-seam fixture uses, so a shell test can stage a Modpack
/// without a database engine in the loop.
pub struct PlaceholderModpackAssembler;

impl ModpackAssembler for PlaceholderModpackAssembler {
    fn cache_state(&self, gameplay_db: &Path) -> Result<CacheState, BoundaryError> {
        let text = fs::read_to_string(gameplay_db).map_err(|err| {
            BoundaryError::new(
                "The game's database cache could not be read.",
                format!("placeholder assembler: {err}"),
            )
        })?;
        if text.contains("modded") {
            Ok(CacheState::Modded)
        } else {
            Ok(CacheState::Pristine)
        }
    }

    fn merge_and_dump(
        &self,
        job: &ModpackDatabaseJob,
        progress: &ProgressReporter,
    ) -> Result<civ5vp_core::MergeReport, BoundaryError> {
        progress.report(job.stage, "Placeholder database merge.");
        let write = |path: &Path| {
            fs::write(path, PLACEHOLDER_DUMP_CONTENTS).map_err(|err| {
                BoundaryError::new(
                    "The Modpack databases could not be written.",
                    format!("placeholder assembler: {err}"),
                )
            })
        };
        write(&job.gameplay_dump)?;
        write(&job.text_dump)?;
        Ok(civ5vp_core::MergeReport::default())
    }

    fn read_mod_ticks(
        &self,
        mods_database: &Path,
    ) -> Result<Option<Vec<civ5vp_core::ModTick>>, BoundaryError> {
        // The fake database is text, one row per line: `<id> <version> <enabled 0|1>`.
        let Ok(text) = fs::read_to_string(mods_database) else {
            return Ok(None);
        };
        let mut ticks: Vec<civ5vp_core::ModTick> = fake_rows(&text)
            .into_iter()
            .filter(|(_, _, enabled)| *enabled)
            .map(|(id, version, _)| civ5vp_core::ModTick { id, version })
            .collect();
        ticks.sort();
        Ok(Some(ticks))
    }

    fn write_mod_ticks(
        &self,
        mods_database: &Path,
        ticked: &[civ5vp_core::ModRegistration],
    ) -> Result<civ5vp_core::TicksWritten, BoundaryError> {
        let ticks: Vec<civ5vp_core::ModTick> = ticked.iter().map(|mod_| mod_.tick()).collect();
        let mut rows = fake_rows(&fs::read_to_string(mods_database).unwrap_or_default());
        let mut registered = Vec::new();
        for row in &mut rows {
            row.2 = false;
        }
        for tick in &ticks {
            match rows
                .iter_mut()
                .find(|(id, version, _)| *id == tick.id && *version == tick.version)
            {
                Some(row) => row.2 = true,
                None => {
                    rows.push((tick.id.clone(), tick.version, true));
                    registered.push(tick.clone());
                }
            }
        }
        let text: String = rows
            .iter()
            .map(|(id, version, enabled)| format!("{id} {version} {}\n", u8::from(*enabled)))
            .collect();
        if let Some(cache) = mods_database.parent() {
            let _ = fs::create_dir_all(cache);
        }
        fs::write(mods_database, text).map_err(|err| {
            BoundaryError::new(
                "Could not tick the mods in the Mods menu.",
                format!("placeholder assembler: {err}"),
            )
        })?;
        let mut ticked: Vec<civ5vp_core::ModTick> = rows
            .into_iter()
            .filter(|(_, _, enabled)| *enabled)
            .map(|(id, version, _)| civ5vp_core::ModTick { id, version })
            .collect();
        ticked.sort();
        registered.sort();
        Ok(civ5vp_core::TicksWritten { ticked, registered })
    }

    /// The fake rows name no folder, so the order here is that of the IDs: the ticked lines
    /// sorted by it, each into a place a ticked line held, the others where they were - as the
    /// SQLite writer renumbers only the ticked rows. Written only when that moves a line, so a
    /// shell test sees when the order is asked for and that one already in it is left alone.
    fn order_mod_ticks(&self, mods_database: &Path) -> Result<bool, BoundaryError> {
        let Ok(text) = fs::read_to_string(mods_database) else {
            return Ok(false);
        };
        let rows = fake_rows(&text);
        let mut ticked: Vec<&(String, u32, bool)> =
            rows.iter().filter(|(_, _, enabled)| *enabled).collect();
        ticked.sort();
        let mut sorted = ticked.into_iter();
        let ordered: Vec<&(String, u32, bool)> = rows
            .iter()
            .map(|row| if row.2 { sorted.next().unwrap_or(row) } else { row })
            .collect();
        if ordered.iter().copied().eq(rows.iter()) {
            return Ok(false);
        }
        let text: String = ordered
            .iter()
            .map(|(id, version, enabled)| format!("{id} {version} {}\n", u8::from(*enabled)))
            .collect();
        fs::write(mods_database, text).map_err(|err| {
            BoundaryError::new(
                "Could not put the mods ticked in the Mods menu in the order the game loads \
                 them. Press Play to start the game: Play puts them in that order first.",
                format!("placeholder assembler: {err}"),
            )
        })?;
        Ok(true)
    }

    fn untick_mods(
        &self,
        mods_database: &Path,
        held: &[String],
        _kept: &[civ5vp_core::ModRegistration],
    ) -> Result<civ5vp_core::ModsUnticked, BoundaryError> {
        // No order to keep: the fake's rows have no numbers.
        let Ok(text) = fs::read_to_string(mods_database) else {
            return Ok(civ5vp_core::ModsUnticked::default());
        };
        let mut rows = fake_rows(&text);
        let mut unticked = Vec::new();
        for row in &mut rows {
            if row.2 && held.contains(&row.0) {
                row.2 = false;
                unticked.push(row.0.clone());
            }
        }
        let text: String = rows
            .iter()
            .map(|(id, version, enabled)| format!("{id} {version} {}\n", u8::from(*enabled)))
            .collect();
        fs::write(mods_database, text).map_err(|err| {
            BoundaryError::new(
                "Could not untick the mods in the Mods menu.",
                format!("placeholder assembler: {err}"),
            )
        })?;
        let mut ticked: Vec<civ5vp_core::ModTick> = rows
            .into_iter()
            .filter(|(_, _, enabled)| *enabled)
            .map(|(id, version, _)| civ5vp_core::ModTick { id, version })
            .collect();
        ticked.sort();
        unticked.sort();
        unticked.dedup();
        Ok(civ5vp_core::ModsUnticked { unticked, ticked })
    }
}

/// The rows of a fake mods database: `<id> <version> <enabled 0|1>` per line.
fn fake_rows(text: &str) -> Vec<(String, u32, bool)> {
    text.lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            Some((
                fields.next()?.to_owned(),
                fields.next()?.parse().ok()?,
                fields.next()? == "1",
            ))
        })
        .collect()
}

/// The player's own mods a preview's extra-mod list shows, as `(folder, files)`: a plain
/// database mod, a minimap overlay and a reworked minimap panel that it hooks into, and a
/// map-generation hook with nothing in the selection to hook into.
const PREVIEW_MODS: [(&str, &[(&str, &str)]); 7] = [
    (
        "Better Minimap Overlay",
        &[
            (
                "Overlay.modinfo",
                "<Mod id=\"preview-overlay\" version=\"1\"><EntryPoints>\
                 <EntryPoint type=\"MiniMapOverlayAddin\" file=\"Overlay.lua\"/></EntryPoints></Mod>",
            ),
            ("Overlay.lua", ""),
            ("MinimapStyle.xml", ""),
        ],
    ),
    (
        "Even More Bonuses",
        &[(
            "Even More Bonuses.modinfo",
            "<Mod id=\"preview-bonuses\" version=\"1\"/>",
        )],
    ),
    (
        "Game Rules Rebalance",
        &[
            (
                "Rebalance.modinfo",
                "<Mod id=\"preview-rebalance\" version=\"1\"/>",
            ),
            ("CvGameCore_Expansion2.dll", ""),
        ],
    ),
    (
        "Realism Overhaul",
        &[
            (
                "Realism.modinfo",
                "<Mod id=\"preview-realism\" version=\"1\"/>",
            ),
            ("CvGameCore_Expansion2.dll", ""),
        ],
    ),
    (
        "Map Generation Hook",
        &[
            (
                "Hook.modinfo",
                "<Mod id=\"preview-hook\" version=\"1\"><EntryPoints>\
                 <EntryPoint type=\"PreMapGenScript\" file=\"Hook.lua\"/></EntryPoints></Mod>",
            ),
            ("Hook.lua", ""),
        ],
    ),
    (
        "Promotion Tree for VP",
        &[(
            "Promotion Tree.modinfo",
            "<Mod id=\"preview-promotions\" version=\"1\"><Dependencies>\
             <Mod id=\"8411a7a8-dad3-4622-a18e-fcc18324c799\" title=\"(2) Vox Populi\" />\
             </Dependencies></Mod>",
        )],
    ),
    (
        "Minimap Panel Rework",
        &[
            ("Panel.modinfo", "<Mod id=\"preview-panel\" version=\"1\"/>"),
            ("UI/MinimapStyle.xml", ""),
            (
                "UI/MiniMapPanel.lua",
                "local g_uiAddins = {};\n\
                 setmetatable(g_uiAddins, { __newindex = function(_, _, value)\n\
                 \tContextPtr:LoadNewContext(value);\n\
                 end });\n",
            ),
        ],
    ),
];

/// The extra-mod scan a preview states: [`PREVIEW_MODS`], read by the Core exactly as a real
/// MODS folder is, so the list a preview draws is the Core's ruling on it and not a guess.
///
/// The mods are written to a scratch folder for the read and removed straight after. The
/// scan keeps folder names and reasons, never paths, so the picture is the same wherever the
/// scratch folder was. Empty if the scratch folder cannot be written - a preview without its
/// list is still a preview.
pub fn preview_extra_mods() -> (civ5vp_core::ExtraModScan, civ5vp_core::LaunchList) {
    let scratch =
        std::env::temp_dir().join(format!("civ5vp-installer-preview-{}", std::process::id()));
    let written = PREVIEW_MODS.iter().all(|(folder, files)| {
        files.iter().all(|(file, contents)| {
            let path = scratch.join(folder).join(file);
            path.parent()
                .is_some_and(|parent| std::fs::create_dir_all(parent).is_ok())
                && std::fs::write(&path, contents).is_ok()
        })
    });
    let (scan, list) = if written {
        (
            civ5vp_core::ExtraModScan::of(&scratch),
            civ5vp_core::LaunchList::of(&civ5vp_core::GameFolders {
                mods: scratch.clone(),
                dlc: scratch.join("no-dlc"),
                text: scratch.join("no-text"),
                game_root: scratch.join("no-game"),
            }),
        )
    } else {
        Default::default()
    };
    let _ = std::fs::remove_dir_all(&scratch);
    (scan, list)
}

/// The mods a preview's Play panel lists, as `(folder, id, version, name, needs, blocks)`:
/// Vox Populi as an install leaves it, and three of the player's own, one of which cannot run
/// beside Vox Populi.
/// `(folder, id, version, name, needs, blocks)`.
type PreviewLaunchMod = (
    &'static str,
    &'static str,
    u32,
    &'static str,
    &'static [&'static str],
    &'static [&'static str],
);

const PREVIEW_LAUNCH_MODS: [PreviewLaunchMod; 7] = [
    (
        "(1) Community Patch",
        "d1b6328c-ff44-4b0d-aad7-c657f83610cd",
        152,
        "(1) Community Patch",
        &[],
        &[],
    ),
    (
        "(2) Vox Populi",
        "8411a7a8-dad3-4622-a18e-fcc18324c799",
        17,
        "(2) Vox Populi",
        &["d1b6328c-ff44-4b0d-aad7-c657f83610cd"],
        &[],
    ),
    (
        "(3a) VP - EUI Compatibility Files",
        "24923240-e4fb-4bf6-8f0e-6e5b6cf4d3c2",
        1,
        "(3a) VP - EUI Compatibility Files",
        &["8411a7a8-dad3-4622-a18e-fcc18324c799"],
        &[],
    ),
    (
        "(4a) Squads for VP",
        "3645dbca-bdfb-4d86-bdc5-46cb5a426cc2",
        1,
        "(4a) Squads for VP",
        &["8411a7a8-dad3-4622-a18e-fcc18324c799"],
        &[],
    ),
    (
        "Quest Log (v 2.9)",
        "bf32ad27-a978-4551-9f48-65d32d741b70",
        29,
        "Quest Log",
        &[],
        &[],
    ),
    (
        "UI - Small Resource Icons (v 4)",
        "dab4ce8a-73a5-4beb-81c1-808e4baf45a8",
        4,
        "UI - Small Resource Icons",
        &[],
        &[],
    ),
    (
        "Old Balance Overhaul (v 3)",
        "0c1b4e1d-5e7a-4f0a-9d63-3a2f1b7e9c44",
        3,
        "Old Balance Overhaul",
        &[],
        &["8411a7a8-dad3-4622-a18e-fcc18324c799"],
    ),
];

/// What a preview has ticked: Vox Populi, as after an install, and one of the player's own.
pub const PREVIEW_LAUNCH_PICKS: [&str; 5] = [
    "24923240-e4fb-4bf6-8f0e-6e5b6cf4d3c2",
    "3645dbca-bdfb-4d86-bdc5-46cb5a426cc2",
    "8411a7a8-dad3-4622-a18e-fcc18324c799",
    "bf32ad27-a978-4551-9f48-65d32d741b70",
    "d1b6328c-ff44-4b0d-aad7-c657f83610cd",
];

/// The Play panel's list for a preview, read by the Core from a scratch MODS folder written
/// for the purpose and gone again before this returns, as [`preview_extra_mods`] does.
pub fn preview_launch_list() -> civ5vp_core::LaunchList {
    let scratch = std::env::temp_dir().join(format!(
        "civ5vp-installer-preview-launch-{}",
        std::process::id()
    ));
    let written = PREVIEW_LAUNCH_MODS
        .iter()
        .all(|(folder, id, version, name, needs, blocks)| {
            let mods = |section: &str, ids: &[&str]| {
                if ids.is_empty() {
                    return String::new();
                }
                let lines: String = ids
                    .iter()
                    .map(|id| format!("    <Mod id=\"{id}\" minversion=\"0\" maxversion=\"999\" />\n"))
                    .collect();
                format!("  <{section}>\n{lines}  </{section}>\n")
            };
            let modinfo = format!(
                "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<Mod id=\"{id}\" version=\"{version}\">\n  \
                 <Properties>\n    <Name>{name}</Name>\n  </Properties>\n{}{}</Mod>\n",
                mods("Dependencies", needs),
                mods("Blocks", blocks),
            );
            let path = scratch.join("MODS").join(folder).join(format!("{folder}.modinfo"));
            path.parent()
                .is_some_and(|parent| std::fs::create_dir_all(parent).is_ok())
                && std::fs::write(&path, modinfo).is_ok()
        });
    let list = if written {
        civ5vp_core::LaunchList::of(&civ5vp_core::GameFolders {
            mods: scratch.join("MODS"),
            dlc: scratch.join("DLC"),
            text: scratch.join("Text"),
            game_root: scratch.join("game"),
        })
    } else {
        civ5vp_core::LaunchList::default()
    };
    let _ = std::fs::remove_dir_all(&scratch);
    list
}

/// The Proton prefix a preview's file browser is opened in, as the Core's ladder would have
/// worked it out on a real Linux machine. Kept here beside the tree it names.
pub const PREVIEW_BROWSER_DIRECTORY: &str = "/home/player/.local/share/Steam/steamapps/compatdata/8930/pfx/drive_c/users/steamuser\
     /Documents/My Games";

/// A fixed folder tree for the file browser to walk, so the browser's screen renders the same
/// PNG on every machine.
///
/// The real browser reads the real disk, which would make its snapshot baseline a picture of
/// whoever ran the suite. This is the same trick the rest of `placeholder` plays on the Core's
/// boundaries: a stand-in narrow enough that what is being verified - the layout, the theme,
/// the fact that a browser is up at all - is exactly what the picture shows.
pub fn preview_file_system() -> std::sync::Arc<dyn egui_file_dialog::FileSystem + Send + Sync> {
    std::sync::Arc::new(PreviewFileSystem)
}

/// The tree [`preview_file_system`] serves: a Proton prefix with the game's Documents folder
/// in it, plus the two neighbours a player would see beside it.
const PREVIEW_TREE: [(&str, &[&str]); 2] = [
    (
        PREVIEW_BROWSER_DIRECTORY,
        &["Sid Meier's Civilization 5", "Sid Meier's Civilization IV"],
    ),
    (
        "/home/player/.local/share/Steam/steamapps/compatdata/8930/pfx/drive_c/users/steamuser\
         /Documents/My Games/Sid Meier's Civilization 5",
        &["MODS", "ModUserData", "Text", "UserSettings.ini"],
    ),
];

struct PreviewFileSystem;

impl PreviewFileSystem {
    fn children(path: &Path) -> Option<&'static [&'static str]> {
        PREVIEW_TREE
            .iter()
            .find(|(directory, _)| Path::new(directory) == path)
            .map(|(_, children)| *children)
    }
}

impl egui_file_dialog::FileSystem for PreviewFileSystem {
    fn metadata(&self, _path: &Path) -> std::io::Result<egui_file_dialog::Metadata> {
        Ok(egui_file_dialog::Metadata::default())
    }

    fn is_dir(&self, path: &Path) -> bool {
        // Every listed name is a folder except the one file, which is there because a
        // Documents folder without `UserSettings.ini` is not one a player would recognise.
        Self::children(path).is_some()
            || (path.extension().is_none()
                && path
                    .parent()
                    .and_then(Self::children)
                    .is_some_and(|children| children.iter().any(|child| path.ends_with(child))))
    }

    fn is_file(&self, path: &Path) -> bool {
        path.extension().is_some()
    }

    fn read_dir(&self, path: &Path) -> std::io::Result<Vec<PathBuf>> {
        Ok(Self::children(path)
            .unwrap_or(&[])
            .iter()
            .map(|child| path.join(child))
            .collect())
    }

    fn get_disks(&self, _canonicalize_paths: bool) -> egui_file_dialog::Disks {
        egui_file_dialog::Disks::new(Vec::new())
    }

    fn is_path_hidden(&self, _path: &Path) -> bool {
        false
    }

    fn create_dir(&self, _path: &Path) -> std::io::Result<()> {
        Ok(())
    }

    fn user_dirs(&self, _canonicalize_paths: bool) -> Option<egui_file_dialog::UserDirectories> {
        Some(egui_file_dialog::UserDirectories::new(
            Some(PathBuf::from("/home/player")),
            None,
            None,
            None,
            None,
            None,
            None,
        ))
    }

    fn current_dir(&self) -> std::io::Result<PathBuf> {
        Ok(PathBuf::from("/home/player"))
    }
}
