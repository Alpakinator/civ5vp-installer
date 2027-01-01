//! Mods that change the game's DLL (ADR-0048): their source is merged over the 64-bit patch's,
//! one DLL is compiled from it, and what cannot be joined is refused before the game is touched.

mod support;

use std::fs;

use civ5vp_core::{
    BuildConfiguration, Core, DeploymentState, DllSource, ExtraModScan, Flavor, FortyThreeCivs,
    InstallConfiguration, InstallMode, InstallationSource, LuaJitEngine, Patch64Catalog,
    Patch64Choice, Patch64Lookup, ProgressReporter, Version,
};
use support::{
    FIXTURE_EXE_STAMP, FixtureModpackAssembler, FixtureSourceProvider, GameFixture,
    MarkerToolchainRunner, PATCH64_DLL_MARKER, miniature_repo, patch64_payload, patch64_release,
    plant_exe, sha256_of,
};

const COMMIT: &str = "27ff3693a29a572ec31d1f96c1fa042b9eacd459";
const PLOT: &str = "CvGameCoreDLL_Expansion2/CvPlot.cpp";
const HOME: &str = "MODS/(1) Community Patch";
const X64: &str = "MODS/(1) Community Patch/VP64/CvGameCore_Expansion2_x64.dll";

struct Setup {
    game: GameFixture,
    core: Core,
    _packs: tempfile::TempDir,
}

/// Two releases of the 64-bit patch for Vox Populi 2.0, and an older one for 1.9.
fn releases() -> Patch64Catalog {
    Patch64Catalog::new(vec![
        patch64_release("0.1b5h2", "Release-2.0", "2026-11-29T06:35:59Z"),
        patch64_release("0.1b5h1", "Release-2.0", "2026-11-28T06:35:59Z"),
        patch64_release("0.1b4", "Release-1.9", "2026-11-20T06:35:59Z"),
    ])
}

fn setup() -> Setup {
    setup_with(releases(), None)
}

/// The same for other releases, with the changes to Vox Populi's files they bring.
fn setup_with(releases: Patch64Catalog, changes: Option<&std::path::Path>) -> Setup {
    let game = GameFixture::new();
    plant_exe(
        &game.game_root().join("CivilizationV_DX11.exe"),
        FIXTURE_EXE_STAMP,
    );
    game.plant("config.ini", "[DisableSystems]\r\nDecal = 0\r\n");
    let packs = tempfile::tempdir().unwrap();
    let repo = miniature_repo();
    let mut payload = patch64_payload(
        packs.path(),
        &repo.join("(1) Community Patch/CvGameCore_Expansion2.dll"),
        &repo.join("(3b) 43 Civs Community Patch/CvGameCore_Expansion2.dll"),
    );
    // The server the manifest names, and the compositor with its pairing.
    for pack in &mut payload.packs {
        let mut put = |relative: &str, text: &str| {
            fs::write(pack.root.join(relative), text).unwrap();
            pack.files.retain(|(known, _)| known != relative);
            pack.files.push((relative.to_owned(), sha256_of(text.as_bytes())));
        };
        put("VP64/VP64Server.exe", "the release's server");
        put("shell_composite.dll", "the release's compositor");
        put("shell_composite.sha256", "proxy 0\ncomposite 0\n");
        let manifest = fs::read_to_string(pack.root.join("VP64/manifest.json")).unwrap();
        put(
            "VP64/manifest.json",
            &manifest.replace(
                "\"built\":",
                &format!(
                    "\"files\": {{\"VP64Server.exe\": \"{}\"}},\n  \"built\":",
                    sha256_of(b"the release's server")
                ),
            ),
        );
    }
    payload.changes_root = changes.map(std::path::Path::to_path_buf);
    let core = Core::new(
        Box::new(FixtureSourceProvider::at_a_release_commit(repo).with_patch64(
            releases,
            payload,
        )),
        Box::new(MarkerToolchainRunner),
        Box::new(FixtureModpackAssembler::ignored()),
        game.work_dir(),
    );
    Setup {
        game,
        core,
        _packs: packs,
    }
}

fn configuration(mods: &[&str]) -> InstallConfiguration {
    InstallConfiguration {
        source: InstallationSource::UpstreamCache {
            version: Version::Release("Release-2.0".to_owned()),
        },
        flavor: Flavor::VoxPopuli {
            eui: civ5vp_core::Eui::Disabled,
        },
        forty_three_civs: FortyThreeCivs::Disabled,
        build_configuration: BuildConfiguration::Release,
        install_mode: InstallMode::Mods,
        extra_mods: mods.iter().map(|name| (*name).to_owned()).collect(),
        luajit: LuaJitEngine::Stock,
        menu_theme: civ5vp_core::MenuTheme::Stock,
        dll_source: DllSource::ShippedWhenCurrent,
        patch64: Patch64Choice::newest(),
    }
}

/// A DLL mod in MODS, in a folder of its name, made for `made_for`, with `files` in its source.
fn plant_mod(setup: &Setup, name: &str, id: &str, made_for: &str, more: &str, files: &[(&str, &str)]) {
    setup.game.plant(
        &format!("MODS/{name}/{name}.modinfo"),
        &format!(
            "<Mod id=\"{id}\" version=\"1\"><Properties><Name>{name}</Name></Properties></Mod>"
        ),
    );
    setup.game.plant(
        &format!("MODS/{name}/DllSource/dll-mod.txt"),
        &format!("# {name}\nformat = 1\nmade-for = {made_for}\ncommit = {COMMIT}\nneeds-64-bit = yes\n{more}"),
    );
    for (path, text) in files {
        setup.game.plant(&format!("MODS/{name}/DllSource/{path}"), text);
    }
}

fn install(setup: &Setup, configuration: &InstallConfiguration) -> Result<(), String> {
    let plan = setup
        .core
        .plan(configuration, &setup.game.folders())
        .map_err(|error| error.user_message())?;
    setup
        .core
        .execute(&plan, &ProgressReporter::silent())
        .map(|_| ())
        .map_err(|error| error.user_message())
}

/// A refusal leaves nothing of an install behind.
fn assert_untouched(setup: &Setup) {
    assert!(!setup.game.game_root().join(HOME).exists());
}

#[test]
fn two_mods_are_merged_into_one_dll_in_either_folder_order() {
    let mut dlls = Vec::new();
    for (first, second) in [("A mod", "B mod"), ("Z mod", "B mod")] {
        let setup = setup();
        plant_mod(&setup, first, "aaaa", "0.1b5h2", "", &[(PLOT, "FIRST\nsecond\nthird\nlast\n")]);
        plant_mod(
            &setup,
            second,
            "bbbb",
            "0.1b5h2",
            "",
            &[
                (PLOT, "first\r\nsecond\r\nTHIRD\r\nlast\r\n"),
                ("CvGameCoreDLL_Expansion2/CvForts.cpp", "new\n"),
                ("CvGameCoreDLL_Expansion2/CvForts.h", "new\n"),
            ],
        );
        install(&setup, &configuration(&[first, second])).unwrap();
        let dll = setup.game.read(X64);
        assert!(dll.starts_with(PATCH64_DLL_MARKER), "{dll}");
        assert!(dll.ends_with("FIRST\r\nsecond\r\nTHIRD\r\nlast\r\n"), "{dll}");
        assert!(
            dll.contains("added [\"CvGameCoreDLL_Expansion2/CvForts.cpp\"]"),
            "a new source file is compiled, a new header is not: {dll}"
        );
        dlls.push(dll);
    }
    assert_eq!(dlls[0], dlls[1], "what the folders are called makes no other DLL");
}

/// The proxy's list of functions it may answer itself was audited for the release's source.
#[test]
fn a_merged_dll_goes_in_with_an_empty_purity_table_and_its_hashes() {
    let setup = setup();
    plant_mod(&setup, "Forts", "aaaa", "0.1b5h2", "", &[(PLOT, "FIRST\nsecond\nthird\nlast\n")]);
    install(&setup, &configuration(&["Forts"])).unwrap();

    let dll = sha256_of(setup.game.read(X64).as_bytes());
    let purity = setup.game.read(&format!("{HOME}/VP64/purity.tsv"));
    let lines: Vec<&str> = purity.split('\n').collect();
    assert_eq!(lines[0], "# vp64-purity 1");
    assert_eq!(lines[1], format!("dll_sha256\t{dll}"));
    assert!(lines[2].starts_with("derived_from\t-\tmods."), "{purity}");
    assert_eq!(lines.len(), 4, "nothing after the third line: {purity}");
    let manifest = setup.game.read(&format!("{HOME}/VP64/manifest.json"));
    assert!(manifest.contains(&dll), "{manifest}");
    assert!(manifest.contains(&sha256_of(purity.as_bytes())), "{manifest}");
    assert!(manifest.contains("\"origin\": \"local: Vox Populi Launcher mods."), "{manifest}");
    assert_eq!(
        setup.game.read(&format!("{HOME}/VP64/VP64Server.exe")),
        "the release's server"
    );
}

#[test]
fn a_mod_made_for_another_release_is_merged_from_what_it_was_made_from() {
    let setup = setup();
    // Made when the last line read "last before"; the release has "last".
    plant_mod(&setup, "Forts", "aaaa", "0.1b5h1", "", &[(PLOT, "FIRST\nsecond\nthird\nlast before\n")]);
    install(&setup, &configuration(&["Forts"])).unwrap();
    assert!(setup.game.read(X64).ends_with("FIRST\r\nsecond\r\nthird\r\nlast\r\n"));

    let setup = self::setup();
    plant_mod(&setup, "Forts", "aaaa", "0.1b5h1", "", &[(PLOT, "first\nsecond\nthird\nMINE\n")]);
    let error = install(&setup, &configuration(&["Forts"])).unwrap_err();
    assert!(error.contains("it is made for 0.1b5h1") && error.contains("CvPlot.cpp"), "{error}");
    assert_untouched(&setup);
}

#[test]
fn two_mods_that_change_the_same_line_are_refused_by_name() {
    let setup = setup();
    plant_mod(&setup, "Forts", "aaaa", "0.1b5h2", "", &[(PLOT, "ONE\nsecond\nthird\nlast\n")]);
    plant_mod(&setup, "Walls", "bbbb", "0.1b5h2", "", &[(PLOT, "TWO\nsecond\nthird\nlast\n")]);
    let error = install(&setup, &configuration(&["Forts", "Walls"])).unwrap_err();
    assert!(
        error.contains("\"Forts\" and \"Walls\" cannot be used together")
            && error.contains("CvPlot.cpp")
            && error.contains("Untick one"),
        "{error}"
    );
    assert_untouched(&setup);

    // One deletes what the other changes.
    let setup = self::setup();
    plant_mod(&setup, "Forts", "aaaa", "0.1b5h2", "", &[(PLOT, "ONE\nsecond\nthird\nlast\n")]);
    plant_mod(&setup, "Walls", "bbbb", "0.1b5h2", &format!("delete = {PLOT}\n"), &[]);
    let error = install(&setup, &configuration(&["Forts", "Walls"])).unwrap_err();
    assert!(error.contains("cannot be used together"), "{error}");
}

/// "Compile the DLL myself" falls back to the release's DLL; an install with mods that are only
/// in the compiled one must not.
#[test]
fn a_merged_source_that_does_not_compile_ends_the_install() {
    let setup = setup();
    plant_mod(&setup, "Forts", "aaaa", "0.1b5h2", "", &[(PLOT, "does not compile\nsecond\nthird\nlast\n")]);
    let error = install(&setup, &configuration(&["Forts"])).unwrap_err();
    assert!(
        error.contains("could not be built with \"Forts\"") && error.contains("does not compile"),
        "{error}"
    );
    assert_untouched(&setup);
}

#[test]
fn the_programs_a_mod_brings_replace_the_patchs_and_are_stamped() {
    let setup = setup();
    let (server, compositor) = ("the mod's server", "the mod's compositor");
    let parts = format!(
        "part = VP64Server.exe {}\npart = shell_composite.dll {}\n",
        sha256_of(server.as_bytes()),
        sha256_of(compositor.as_bytes())
    );
    plant_mod(
        &setup,
        "Forts",
        "aaaa",
        "0.1b5h2",
        &parts,
        &[
            ("CvGameCoreDLLUtil/include/CvDllInterfaces.h", "new\n"),
            ("parts/VP64Server.exe", server),
            ("parts/shell_composite.dll", compositor),
        ],
    );
    install(&setup, &configuration(&["Forts"])).unwrap();
    let game = &setup.game;
    assert_eq!(game.read(&format!("{HOME}/VP64/VP64Server.exe")), server);
    assert_eq!(game.read(&format!("{HOME}/shell_composite.dll")), compositor);
    let manifest = game.read(&format!("{HOME}/VP64/manifest.json"));
    assert!(manifest.contains(&sha256_of(server.as_bytes())), "{manifest}");
    assert!(!manifest.contains(&sha256_of(b"the release's server")), "{manifest}");
    let pairing = game.read(&format!("{HOME}/shell_composite.sha256"));
    let proxy = sha256_of(game.read(&format!("{HOME}/CvGameCore_Expansion2.dll")).as_bytes());
    assert!(pairing.contains(&format!("proxy {proxy}\n")), "{pairing}");
    assert!(
        pairing.contains(&format!("composite {}\n", sha256_of(compositor.as_bytes()))),
        "{pairing}"
    );

    // One that is not what its author packed.
    game.plant("MODS/Forts/DllSource/parts/VP64Server.exe", "cut short");
    let error = install(&setup, &configuration(&["Forts"])).unwrap_err();
    assert!(error.contains("is damaged"), "{error}");
}

/// The patch's fixes to Vox Populi's files go by the DLL Vox Populi ships, which a mod's own
/// 32-bit program takes the place of.
#[test]
fn the_patchs_fixes_to_vox_populi_go_in_beside_a_mods_programs() {
    let changed = "(2) Vox Populi/(2) Vox Populi.modinfo";
    let repo = miniature_repo();
    let changes = tempfile::tempdir().unwrap();
    fs::create_dir_all(changes.path().join("(2) Vox Populi")).unwrap();
    fs::write(changes.path().join(changed), "fixed").unwrap();
    let mut newest = patch64_release("0.1b5h2", "Release-2.0", "2026-11-29T06:35:59Z");
    newest.package = Some(std::sync::Arc::new(civ5vp_core::Patch64Package {
        label: "0.1b5h2".to_owned(),
        vp_release: "Release-2.0".to_owned(),
        text: "{}".to_owned(),
        file_changes: vec![civ5vp_core::Patch64FileChange {
            root: civ5vp_core::Patch64FileRoot::Mods,
            path: changed.to_owned(),
            before: Some(sha256_of(&fs::read(repo.join(changed)).unwrap())),
            after: sha256_of(b"fixed"),
            modpack_ui_copy: None,
            from: changed.to_owned(),
            pull_requests: Vec::new(),
        }],
        file_changes_dlls: vec![sha256_of(
            &fs::read(repo.join("(1) Community Patch/CvGameCore_Expansion2.dll")).unwrap(),
        )],
        ..civ5vp_core::Patch64Package::default()
    }));
    let setup = setup_with(Patch64Catalog::new(vec![newest]), Some(changes.path()));
    let proxy = "a proxy of the mod's";
    plant_mod(
        &setup,
        "Programs",
        "11111111-1111-1111-1111-111111111111",
        "0.1b5h2",
        &format!("part = CvGameCore_Expansion2.dll {}\n", sha256_of(proxy.as_bytes())),
        &[("parts/CvGameCore_Expansion2.dll", proxy)],
    );
    install(&setup, &configuration(&["Programs"])).unwrap();
    assert_eq!(
        setup.game.read(&format!("{HOME}/CvGameCore_Expansion2.dll")),
        proxy
    );
    assert_eq!(setup.game.read(&format!("MODS/{changed}")), "fixed");
}

/// Compile the ready-made DLL of the mod `name`, as its author does, and put one in its place
/// that no compile here makes.
fn plant_ready_dll(setup: &Setup, name: &str) {
    let plan = setup.core.plan(&configuration(&[name]), &setup.game.folders()).unwrap();
    let ready = setup.core.make_ready_dll(&plan, &ProgressReporter::silent()).unwrap();
    assert_untouched(setup);
    let compiled = fs::read(&ready).unwrap();
    fs::write(&ready, READY).unwrap();
    let descriptor = format!("MODS/{name}/DllSource/dll-mod.txt");
    let text = setup.game.read(&descriptor);
    assert!(text.contains("\ndll = 22 "), "{text}");
    let text = text.replace(&sha256_of(&compiled), &sha256_of(READY.as_bytes()));
    setup.game.plant(&descriptor, &text);
}

const READY: &str = "the DLL the mod's author compiled";

fn compiles(setup: &Setup, configuration: &InstallConfiguration) -> bool {
    ExtraModScan::of(&setup.game.folders().mods)
        .compiles_for_dll_mods(configuration, Patch64Lookup::Ready(&releases()))
}

/// The DLL a mod brings ready-made is exactly the one with that mod, for the release it is made
/// for. With that and nothing else ticked nobody compiles.
#[test]
fn a_ready_made_dll_goes_in_when_it_is_the_one_an_install_would_compile() {
    let setup = setup();
    // For the older release, which "Latest" takes for a mod with programs of its own.
    let part = format!("part = VP64Server.exe {}\n", sha256_of(b"s"));
    let files = [(PLOT, "FIRST\nsecond\nthird\nlast\n"), ("parts/VP64Server.exe", "s")];
    plant_mod(&setup, "Forts", "aaaa", "0.1b5h1", &part, &files);
    let chosen = configuration(&["Forts"]);
    assert!(compiles(&setup, &chosen));
    plant_ready_dll(&setup, "Forts");
    assert!(!compiles(&setup, &chosen));
    assert!(!compiles(&setup, &configuration(&[])), "no DLL mod, nothing to compile for");

    install(&setup, &chosen).unwrap();
    assert_eq!(setup.game.read(X64), READY);
    let purity = setup.game.read(&format!("{HOME}/VP64/purity.tsv"));
    assert!(purity.contains(&sha256_of(READY.as_bytes())), "{purity}");
    let manifest = setup.game.read(&format!("{HOME}/VP64/manifest.json"));
    assert!(manifest.contains(&sha256_of(READY.as_bytes())), "{manifest}");
    assert_eq!(setup.game.read(&format!("{HOME}/VP64/VP64Server.exe")), "s");
    assert_eq!(
        setup.core.installed_configuration(&setup.game.folders()).unwrap().extra_mods,
        ["Forts"]
    );
}

/// In every other case it would be another DLL, so that one is compiled.
#[test]
fn a_ready_made_dll_stays_out_when_an_install_would_compile_another() {
    let mod_text = "FIRST\nsecond\nthird\nlast\n";
    let with_ready = || {
        let setup = setup();
        plant_mod(&setup, "Forts", "aaaa", "0.1b5h2", "", &[(PLOT, mod_text)]);
        plant_ready_dll(&setup, "Forts");
        setup
    };
    let compiled = |setup: &Setup, chosen: &InstallConfiguration| {
        install(setup, chosen).unwrap();
        let dll = setup.game.read(X64);
        assert!(dll.starts_with(PATCH64_DLL_MARKER) && dll.contains("FIRST"), "{dll}");
        dll
    };

    let setup = with_ready();
    install(&setup, &configuration(&["Forts"])).unwrap();
    assert_eq!(setup.game.read(X64), READY, "what the cases below differ from");

    let setup = with_ready();
    plant_mod(&setup, "Walls", "bbbb", "0.1b5h2", "", &[(PLOT, "first\nsecond\nTHIRD\nlast\n")]);
    let both = configuration(&["Forts", "Walls"]);
    assert!(compiles(&setup, &both));
    assert!(compiled(&setup, &both).contains("THIRD"));

    let setup = with_ready();
    let mut chosen = configuration(&["Forts"]);
    chosen.dll_source = DllSource::AlwaysCompile;
    assert!(compiles(&setup, &chosen));
    compiled(&setup, &chosen);

    // Only the DLL for 22 civilizations was made.
    let setup = with_ready();
    let mut chosen = configuration(&["Forts"]);
    chosen.forty_three_civs = FortyThreeCivs::Enabled;
    assert!(compiles(&setup, &chosen));
    compiled(&setup, &chosen);

    let setup = with_ready();
    let mut chosen = configuration(&["Forts"]);
    chosen.patch64 = Patch64Choice::SixtyFourBit { release: "0.1b5h1".to_owned() };
    assert!(compiles(&setup, &chosen));

    // The source was changed after the DLL was made from it; other line ends are no change.
    let setup = with_ready();
    let plot = format!("MODS/Forts/DllSource/{PLOT}");
    setup.game.plant(&plot, &mod_text.replace('\n', "\r\n"));
    install(&setup, &configuration(&["Forts"])).unwrap();
    assert_eq!(setup.game.read(X64), READY);
    setup.game.plant(&plot, "FIRST\nSECOND\nthird\nlast\n");
    assert!(compiled(&setup, &configuration(&["Forts"])).contains("SECOND"));
}

#[test]
fn a_damaged_ready_made_dll_is_refused() {
    let setup = setup();
    plant_mod(&setup, "Forts", "aaaa", "0.1b5h2", "", &[(PLOT, "FIRST\nsecond\nthird\nlast\n")]);
    plant_ready_dll(&setup, "Forts");
    let ready = "MODS/Forts/DllSource/ready/CvGameCore_Expansion2_x64.dll";
    setup.game.plant(ready, "cut short");
    let error = install(&setup, &configuration(&["Forts"])).unwrap_err();
    assert!(error.contains("is damaged"), "{error}");
    assert_untouched(&setup);
    fs::remove_file(setup.game.game_root().join(ready)).unwrap();
    let reason = refusal(&setup, &configuration(&["Forts"]), "Forts").unwrap();
    assert!(reason.contains("has no CvGameCore_Expansion2_x64.dll"), "{reason}");
}

/// Made again, a ready-made DLL replaces its line and leaves the other's.
#[test]
fn both_ready_made_dlls_are_named_once() {
    let setup = setup();
    plant_mod(&setup, "Forts", "aaaa", "0.1b5h2", "", &[(PLOT, "FIRST\nsecond\nthird\nlast\n")]);
    for civs in [FortyThreeCivs::Disabled, FortyThreeCivs::Enabled, FortyThreeCivs::Disabled] {
        let mut chosen = configuration(&["Forts"]);
        chosen.forty_three_civs = civs;
        let plan = setup.core.plan(&chosen, &setup.game.folders()).unwrap();
        setup.core.make_ready_dll(&plan, &ProgressReporter::silent()).unwrap();
    }
    let text = setup.game.read("MODS/Forts/DllSource/dll-mod.txt");
    assert_eq!(text.matches("dll = ").count(), 2, "{text}");
    for civs in [FortyThreeCivs::Disabled, FortyThreeCivs::Enabled] {
        let mut chosen = configuration(&["Forts"]);
        chosen.forty_three_civs = civs;
        assert!(!compiles(&setup, &chosen));
        install(&setup, &chosen).unwrap();
    }
}

fn refusal(setup: &Setup, configuration: &InstallConfiguration, name: &str) -> Option<String> {
    ExtraModScan::of(&setup.game.folders().mods)
        .dll_mod_refusals(configuration, Patch64Lookup::Ready(&releases()))
        .into_iter()
        .find(|refused| refused.name == name)
        .map(|refused| refused.reason)
}

/// What the page says beside the mod, and the install says again.
#[test]
fn a_mod_that_cannot_go_in_is_refused_with_the_reason() {
    let part = format!("part = VP64Server.exe {}\n", sha256_of(b"s"));
    /// Made for, more descriptor lines, files, and the reason expected.
    type Case<'a> = (&'a str, &'a str, &'a [(&'a str, &'a str)], &'a str);
    let cases: [Case<'_>; 8] = [
        ("0.1b5h2", "", &[("README.md", "x")], "which the DLL is not built from"),
        ("0.1b5h2", "delete = CvGameCoreDLL_Expansion2/../../x\n", &[], "which the DLL is not built from"),
        ("0.1b5h2", "shape = round\n", &[(PLOT, "x")], "unknown line \"shape\""),
        ("0.1b5h2", "", &[("CvGameCoreDLLUtil/include/CvEnums.h", "x")], "does not bring those programs"),
        ("0.1b5h2", "part = VP64Server.exe 00\n", &[(PLOT, "x")], "has no VP64Server.exe"),
        ("0.1b4", &part, &[("parts/VP64Server.exe", "s")], "for Vox Populi 1.9: under More options, pick 1.9"),
        ("0.1b3", &part, &[("parts/VP64Server.exe", "s")], "cannot be downloaded"),
        ("0.1b5h2", "", &[], "changes nothing"),
    ];
    for (made_for, more, files, expected) in cases {
        let setup = setup();
        plant_mod(&setup, "Forts", "aaaa", made_for, more, files);
        let chosen = configuration(&["Forts"]);
        let reason = refusal(&setup, &chosen, "Forts").unwrap_or_default();
        assert!(reason.contains(expected), "{expected}: {reason}");
        let error = install(&setup, &chosen).unwrap_err();
        assert!(error.contains(expected), "{expected}: {error}");
        assert_untouched(&setup);
    }
}

/// A mod with programs for an older release than the newest: "Latest" takes that release, the
/// game is up to date with it, and a release picked by name stays as picked.
#[test]
fn the_latest_patch_is_the_one_a_mod_with_programs_is_made_for() {
    let setup = setup();
    let part = format!("part = VP64Server.exe {}\n", sha256_of(b"s"));
    plant_mod(&setup, "Forts", "aaaa", "0.1b5h1", &part, &[("parts/VP64Server.exe", "s")]);
    let releases = releases();
    let lookup = Patch64Lookup::Ready(&releases);
    let mods = &setup.game.folders().mods;
    let mut chosen = configuration(&["Forts"]);

    let taken = ExtraModScan::of(mods).patch64_for_a_mod(&chosen, lookup).unwrap();
    assert_eq!((taken.folder.as_str(), taken.release.as_str()), ("Forts", "0.1b5h1"));
    assert_eq!(refusal(&setup, &chosen, "Forts"), None);
    assert_eq!(ExtraModScan::of(mods).patch64_for_a_mod(&configuration(&[]), lookup), None);
    assert_eq!(ExtraModScan::of(mods).patch64_for_a_mod(&chosen, Patch64Lookup::Pending), None);

    chosen.patch64 = Patch64Choice::SixtyFourBit { release: "0.1b5h2".to_owned() };
    assert_eq!(ExtraModScan::of(mods).patch64_for_a_mod(&chosen, lookup), None);
    let expected = "0.1b5h2 is picked: under More options, pick 0.1b5h1 or the latest";
    assert!(refusal(&setup, &chosen, "Forts").unwrap().contains(expected));
    assert!(install(&setup, &chosen).unwrap_err().contains(expected));
    assert_untouched(&setup);

    install(&setup, &configuration(&["Forts"])).unwrap();
    let installed = setup.core.installed_configuration(&setup.game.folders()).unwrap();
    assert_eq!(installed.extra_mods, ["Forts"]);
    assert_eq!(installed.patch64, taken.choice, "an install that takes the latest does the same");
    chosen.patch64 = taken.choice;
    assert_eq!(
        setup.core.deployment_state_with(&chosen, &setup.game.folders(), Some(&releases)),
        DeploymentState::Current,
        "the newer release is not offered over it"
    );
}

#[test]
fn a_dll_mod_needs_64_bit_and_only_one_may_bring_programs() {
    let setup = setup();
    let part = format!("part = VP64Server.exe {}\n", sha256_of(b"s"));
    for (name, id) in [("Forts", "aaaa"), ("Walls", "bbbb")] {
        plant_mod(&setup, name, id, "0.1b5h2", &part, &[("parts/VP64Server.exe", "s")]);
    }
    let mut chosen = configuration(&["Forts", "Walls"]);
    assert_eq!(refusal(&setup, &chosen, "Forts"), None);
    let reason = refusal(&setup, &chosen, "Walls").unwrap();
    assert!(reason.contains("so does Forts: only one can"), "{reason}");
    let error = install(&setup, &chosen).unwrap_err();
    assert!(error.contains("so does Forts: only one can"), "{error}");

    chosen.patch64 = Patch64Choice::ThirtyTwoBit;
    chosen.extra_mods = vec!["Forts".to_owned()];
    assert!(refusal(&setup, &chosen, "Forts").unwrap().contains("choose 64-bit"));
    assert!(install(&setup, &chosen).unwrap_err().contains("choose 64-bit"));
    assert_untouched(&setup);
}

/// A mod in the Mods menu is ticked at Play, but the DLL is installed: ticking, unticking or
/// updating one that changes the DLL is something to install.
#[test]
fn the_main_button_installs_when_the_dll_mods_differ() {
    let setup = setup();
    let folders = setup.game.folders();
    plant_mod(&setup, "Forts", "aaaa", "0.1b5h2", "", &[(PLOT, "FIRST\nsecond\nthird\nlast\n")]);
    setup.game.plant("MODS/Plain/Plain.modinfo", "<Mod id=\"cccc\" version=\"1\"></Mod>");
    let (with, without) = (configuration(&["Forts"]), configuration(&[]));
    install(&setup, &with).unwrap();
    let state = |chosen: &InstallConfiguration| setup.core.deployment_state(chosen, &folders);
    assert_eq!(state(&with), DeploymentState::Current);
    assert_eq!(state(&configuration(&["Forts", "Plain"])), DeploymentState::Current);
    assert_eq!(state(&without), DeploymentState::OtherChoices);

    setup.game.plant(&format!("MODS/Forts/DllSource/{PLOT}"), "SECOND TRY\nsecond\nthird\nlast\n");
    assert_eq!(state(&with), DeploymentState::OtherChoices);

    install(&setup, &without).unwrap();
    assert_eq!(state(&without), DeploymentState::Current);
    assert_eq!(state(&with), DeploymentState::OtherChoices);
    assert_eq!(setup.game.read(X64), support::FIXTURE_X64_DLL, "the release's DLL is back");
}

#[test]
fn a_modpack_carries_the_dll_but_not_the_mods_source() {
    let setup = setup();
    for file in ["InGame", "CityView/CityView", "LeaderHead/LeaderHeadRoot"] {
        setup.game.plant(&format!("DLC/Expansion2/UI/InGame/{file}.lua"), "-- base\n");
    }
    setup.game.plant("cache/Civ5DebugDatabase.db", "pristine base");
    setup.game.plant("cache/Localization-Merged.db", "pristine text");
    plant_mod(&setup, "Forts", "aaaa", "0.1b5h2", "", &[(PLOT, "FIRST\nsecond\nthird\nlast\n")]);
    let mut chosen = configuration(&["Forts"]);
    chosen.install_mode = InstallMode::Modpack;
    install(&setup, &chosen).unwrap();
    let pack = setup.game.folders().dlc.join("VP_MODPACK/Mods");
    assert!(
        fs::read_to_string(pack.join("(1) Community Patch/VP64/CvGameCore_Expansion2_x64.dll"))
            .unwrap()
            .contains("FIRST")
    );
    assert!(pack.join("Forts/Forts.modinfo").is_file());
    assert!(!pack.join("Forts/DllSource").exists());
    assert_eq!(
        setup.core.deployment_state(&chosen, &setup.game.folders()),
        DeploymentState::Current
    );
}
