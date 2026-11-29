//! Versions laid out the way upstream packaged its Releases before 4.9 (`SourceLayout`).
//!
//! Each era's reference is its own InnoSetup script, committed beside the mods. The fixtures are
//! miniatures of two Releases: `release-3.0` for 2.0 to 4.8.1, whose DLC folders and tips sit
//! under `Vox Populi Installer Files/`, and `release-1.0` for 1.x, whose mods are ModBuddy
//! projects, two of them without a `.modinfo` (ADR-0016). As in `matrix.rs`, each test asserts
//! the complete resulting tree.

mod support;

use std::fs;
use std::path::{Path, PathBuf};

use civ5vp_core::{
    BuildConfiguration, ClaimedFolder, Core, DllSource, Eui, Flavor, FortyThreeCivs,
    InstallConfiguration, InstallError, InstallMode, InstallationSource, LuaJitEngine,
    ProgressReporter, Version,
};
use support::{
    FixtureModpackAssembler, FixtureSourceProvider, GameFixture, MarkerToolchainRunner,
    miniature_repo,
};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn configuration(release: &str, flavor: Flavor, civs: FortyThreeCivs) -> InstallConfiguration {
    InstallConfiguration {
        source: InstallationSource::UpstreamCache {
            version: Version::Release(release.to_owned()),
        },
        flavor,
        forty_three_civs: civs,
        build_configuration: BuildConfiguration::Release,
        install_mode: InstallMode::Mods,
        extra_mods: Vec::new(),
        luajit: LuaJitEngine::Stock,
        menu_theme: civ5vp_core::MenuTheme::Stock,
        opening_movie: civ5vp_core::OpeningMovie::Stock,
        dll_source: DllSource::ShippedWhenCurrent,
        patch64: civ5vp_core::Patch64Choice::ThirtyTwoBit,
    }
}

/// A Core over `root` standing in for a Release commit, whose checked-in DLLs are current -
/// as every Release from 1.0 to 4.8.1 refreshed its own.
fn core_over(game: &GameFixture, root: &Path) -> Core {
    Core::new(
        Box::new(FixtureSourceProvider::at_a_release_commit(
            root.to_path_buf(),
        )),
        Box::new(MarkerToolchainRunner),
        Box::new(FixtureModpackAssembler::ignored()),
        game.work_dir(),
    )
}

fn install(
    game: &GameFixture,
    root: &Path,
    configuration: &InstallConfiguration,
) -> Result<civ5vp_core::InstallOutcome, InstallError> {
    let core = core_over(game, root);
    let plan = core.plan(configuration, &game.folders()).unwrap();
    core.execute(&plan, &ProgressReporter::silent())
}

fn sorted(mut files: Vec<&str>) -> Vec<String> {
    files.sort_unstable();
    files.into_iter().map(str::to_owned).collect()
}

fn copy_tree(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap().path();
        let target = to.join(entry.file_name().unwrap());
        if entry.is_dir() {
            copy_tree(&entry, &target);
        } else {
            fs::copy(&entry, &target).unwrap();
        }
    }
}

const VOX_POPULI: Flavor = Flavor::VoxPopuli { eui: Eui::Disabled };
const VOX_POPULI_WITH_EUI: Flavor = Flavor::VoxPopuli { eui: Eui::Enabled };

// --- 1.x: ModBuddy projects ------------------------------------------------------------------

/// The Community Patch alone, from 1.0: the project folder `Community Patch` deployed as
/// `(1) Community Patch`, Lua and all (`CP LUA` was the official installer's copy of the same
/// folder), with the `.modinfo` 1.0 never committed written as ModBuddy would have - exactly
/// what upstream's generator writes for it. The DLL is the one the Release shipped.
#[test]
fn release_1_0_community_patch_gets_the_modinfo_modbuddy_would_have_built() {
    let game = GameFixture::new();
    let root = fixture("release-1.0");
    install(
        &game,
        &root,
        &configuration(
            "Release-1.0",
            Flavor::CommunityPatch,
            FortyThreeCivs::Disabled,
        ),
    )
    .unwrap();

    assert_eq!(
        game.files(),
        sorted(vec![
            "MODS/(1) Community Patch/(1) Community Patch (v 94).modinfo",
            "MODS/(1) Community Patch/Core Files/Core Tables/CommunityOptionsTable.sql",
            "MODS/(1) Community Patch/CvGameCore_Expansion2.dll",
            "MODS/(1) Community Patch/CvGameCore_Expansion2.dll.fingerprint",
            "MODS/(1) Community Patch/LUA/CityView.lua",
        ])
    );
    let written = fs::read(
        game.game_root()
            .join("MODS/(1) Community Patch/(1) Community Patch (v 94).modinfo"),
    )
    .unwrap();
    let oracle =
        fs::read(fixture("modbuddy-oracle").join("(1) Community Patch (v 94).modinfo.generated"))
            .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&written),
        String::from_utf8_lossy(&oracle)
    );
    assert_eq!(written, oracle);
    assert_eq!(
        game.read("MODS/(1) Community Patch/CvGameCore_Expansion2.dll"),
        "the DLL Release-1.0 ships\n"
    );
}

/// Vox Populi from 1.0 is eight mods. The interface is `(6b)`'s alone, so `(1)` and `(2)` lose
/// their `LUA`, and the modinfos written for them do not list it. The Community Balance
/// Overhaul is today's `(2)` by mod ID, and deploys where `(2)` does; the Promotion mods take
/// the names they last had. `(7c) Leugi's Israel` is in the repository and in no install.
#[test]
fn release_1_0_vox_populi_is_eight_mods_with_the_interface_in_6b() {
    let game = GameFixture::new();
    let root = fixture("release-1.0");
    let outcome = install(
        &game,
        &root,
        &configuration("Release-1.0", VOX_POPULI, FortyThreeCivs::Disabled),
    )
    .unwrap();

    const NO_EUI: &str = "MODS/(6b) Vox Populi - Compatibility Files (No-EUI)";
    assert_eq!(
        game.files(),
        sorted(vec![
            "MODS/(1) Community Patch/(1) Community Patch (v 94).modinfo",
            "MODS/(1) Community Patch/Core Files/Core Tables/CommunityOptionsTable.sql",
            "MODS/(1) Community Patch/CvGameCore_Expansion2.dll",
            "MODS/(1) Community Patch/CvGameCore_Expansion2.dll.fingerprint",
            "MODS/(2) Vox Populi/(2) Community Balance Overhaul (v 13).modinfo",
            "MODS/(2) Vox Populi/Balance Changes/Balance.sql",
            "MODS/(3) CSD for VP/City-State Diplomacy Mod (CSD) for Brave New World (v 27).modinfo",
            "MODS/(3) CSD for VP/CSD.sql",
            "MODS/(4) Civ IV Diplomatic Features/(4) C4DF - CBP (v 11).modinfo",
            "MODS/(4) Civ IV Diplomatic Features/C4DF.sql",
            "MODS/(4a) Promotion Icons for VP/Icons.sql",
            "MODS/(4a) Promotion Icons for VP/promotion_icons_vp.modinfo",
            "MODS/(4a) UI - Promotion Tree for VP/Promotion Tree (v 22).modinfo",
            "MODS/(4a) UI - Promotion Tree for VP/PromotionTree.lua",
            "MODS/(5) More Luxuries/Luxuries.sql",
            "MODS/(5) More Luxuries/More Luxuries (v 155).modinfo",
            &format!(
                "{NO_EUI}/(6b) Community Balance Overhaul - Compatibility Files (No-EUI) (v 1).modinfo"
            ),
            &format!("{NO_EUI}/CSD/CSDCompatibility.sql"),
            &format!("{NO_EUI}/LUA/TopPanel.lua"),
        ])
    );
    assert_eq!(
        outcome.deployed,
        vec![
            ClaimedFolder::CommunityPatch,
            ClaimedFolder::VoxPopuli,
            ClaimedFolder::NoEuiCompatibilityFiles,
            ClaimedFolder::CityStateDiplomacy,
            ClaimedFolder::CivIvDiplomaticFeatures,
            ClaimedFolder::MoreLuxuries,
            ClaimedFolder::PromotionIcons,
            ClaimedFolder::PromotionTree,
        ]
    );

    let community_patch = game.read("MODS/(1) Community Patch/(1) Community Patch (v 94).modinfo");
    // The DLL is placed by Sync, not copied with the folder, and is listed all the same:
    // without `SetDllPath` the game would not load it.
    assert!(community_patch.contains("<SetDllPath>CvGameCore_Expansion2.dll</SetDllPath>"));
    assert!(community_patch.contains(">CvGameCore_Expansion2.dll</File>"));
    assert!(!community_patch.contains("LUA/CityView.lua"));
    let overhaul = game.read("MODS/(2) Vox Populi/(2) Community Balance Overhaul (v 13).modinfo");
    assert!(overhaul.contains(r#"<Mod id="8411a7a8-dad3-4622-a18e-fcc18324c799" version="13">"#));
    assert!(!overhaul.contains("LUA/TopPanel.lua"));
    assert!(!overhaul.contains("INSTRUCTIONS.txt"));
    // An action naming a file the project does not have is not written.
    let no_eui = game.read(&format!(
        "{NO_EUI}/(6b) Community Balance Overhaul - Compatibility Files (No-EUI) (v 1).modinfo"
    ));
    assert!(no_eui.contains("<UpdateDatabase>CSD/CSDCompatibility.sql</UpdateDatabase>"));
    assert!(!no_eui.contains("NeededText"));
}

/// With EUI, `(6a)` - today's `(3a)` by mod ID, its project one folder down in 1.0 - replaces
/// `(6b)`, and `UI_bc1` comes from the installer-files folder of the day.
#[test]
fn release_1_0_with_eui_deploys_6a_and_ui_bc1() {
    let game = GameFixture::new();
    let root = fixture("release-1.0");
    install(
        &game,
        &root,
        &configuration("Release-1.0", VOX_POPULI_WITH_EUI, FortyThreeCivs::Disabled),
    )
    .unwrap();

    let files = game.files();
    const EUI: &str = "MODS/(3a) VP - EUI Compatibility Files";
    for expected in [
        format!("{EUI}/(6a) Community Balance Overhaul - Compatibility Files (EUI) (v 1).modinfo"),
        format!("{EUI}/CSD/CSDCompatibility.sql"),
        format!("{EUI}/LUA/EUI_core_library.lua"),
        "DLC/UI_bc1/CityView/CityView.lua".to_owned(),
    ] {
        assert!(
            files.contains(&expected),
            "{expected} missing from {files:#?}"
        );
    }
    assert!(
        !files.iter().any(|file| file.contains("(6b)")
            || file.starts_with("MODS/(1) Community Patch/LUA/")
            || file.starts_with("MODS/(2) Vox Populi/LUA/")),
        "{files:#?}"
    );
}

/// 1.0 to 1.1 never committed EUI's three `.Civ5Pkg` files - the official installer copied
/// `UI_bc1` from a developer's own folder, which had them - and without them the game loads
/// none of EUI's art ("Unable to load texture [TopPanelGoldenAge.dds]"). They never changed
/// upstream, so the installer adds them, byte for byte as 1.1.1 committed them.
#[test]
fn release_1_0_with_eui_gets_the_packages_its_ui_bc1_lacks() {
    let game = GameFixture::new();
    let root = fixture("release-1.0");
    install(
        &game,
        &root,
        &configuration("Release-1.0", VOX_POPULI_WITH_EUI, FortyThreeCivs::Disabled),
    )
    .unwrap();

    for (package, size) in [("EUI_0", 1178), ("EUI_1", 1158), ("EUI_2", 1158)] {
        let bytes = fs::read(
            game.game_root()
                .join(format!("DLC/UI_bc1/{package}.Civ5Pkg")),
        )
        .unwrap();
        assert_eq!(bytes.len(), size, "{package}");
        let text = String::from_utf8(bytes).unwrap();
        assert!(text.contains("<Directory>TopPanel</Directory>"), "{text}");
    }
}

/// A `UI_bc1` that carries its own packages, as every Release from 1.1.1 does, is deployed as
/// it came: nothing is added or replaced.
#[test]
fn a_ui_bc1_with_its_own_packages_is_left_as_it_is() {
    let game = GameFixture::new();
    install(
        &game,
        &fixture("release-3.0"),
        &configuration("Release-3.0", VOX_POPULI_WITH_EUI, FortyThreeCivs::Disabled),
    )
    .unwrap();

    assert_eq!(
        game.read("DLC/UI_bc1/EUI_0.Civ5Pkg"),
        "fixture: release 3.0 EUI_0 package\n"
    );
}

#[test]
fn release_1_0_refuses_43_civs_before_touching_the_game() {
    let game = GameFixture::new();
    game.plant(
        "MODS/(1) Community Patch/earlier.modinfo",
        "an earlier install",
    );
    let root = fixture("release-1.0");

    let error = install(
        &game,
        &root,
        &configuration("Release-1.0", VOX_POPULI, FortyThreeCivs::Enabled),
    )
    .unwrap_err();

    assert!(
        matches!(error, InstallError::UnsupportedConfiguration { .. }),
        "{error:?}"
    );
    assert!(error.user_message().contains("43 Civs"));
    assert_eq!(
        game.files(),
        vec!["MODS/(1) Community Patch/earlier.modinfo".to_owned()]
    );
}

// --- 2.0 to 4.8.1: the installer-files folder ------------------------------------------------

/// Vox Populi from 3.0: VPUI and the tips from `Vox Populi Installer Files/`, and the two
/// Promotion mods it still shipped - `(4b)` under the name the Tree last had, `(4a) UI -`.
#[test]
fn release_3_0_vox_populi_takes_vpui_and_the_tips_from_the_installer_files() {
    let game = GameFixture::new();
    let root = fixture("release-3.0");
    install(
        &game,
        &root,
        &configuration("Release-3.0", VOX_POPULI, FortyThreeCivs::Disabled),
    )
    .unwrap();

    assert_eq!(
        game.files(),
        sorted(vec![
            "DLC/VPUI/FrontEnd/FrontEnd.lua",
            "MODS/(1) Community Patch/(1) Community Patch (v 111).modinfo",
            "MODS/(1) Community Patch/Core Files/Core.sql",
            "MODS/(1) Community Patch/CvGameCore_Expansion2.dll",
            "MODS/(1) Community Patch/CvGameCore_Expansion2.dll.fingerprint",
            "MODS/(1) Community Patch/LUA/CityView.lua",
            "MODS/(2) Vox Populi/(2) Vox Populi (v 16).modinfo",
            "MODS/(2) Vox Populi/Balance Changes/Balance.sql",
            "MODS/(2) Vox Populi/LUA/TopPanel.lua",
            "MODS/(4a) Promotion Icons for VP/(4a) Promotion Icons for VP (v 4).modinfo",
            "MODS/(4a) Promotion Icons for VP/Icons.sql",
            "MODS/(4a) UI - Promotion Tree for VP/(4b) UI - Promotion Tree for VP (v 22).modinfo",
            "MODS/(4a) UI - Promotion Tree for VP/PromotionTree.lua",
            "Text/VPUI_tips_en_us.xml",
        ])
    );
    assert_eq!(
        game.read("MODS/(1) Community Patch/CvGameCore_Expansion2.dll"),
        "the DLL Release-3.0 ships\n"
    );
}

/// EUI and 43 Civs from 3.0: `UI_bc1` from the installer files, `(3a)` from the folder it was
/// named `(3a) EUI Compatibility Files` in, and the 43-civ DLL `(3b)` shipped.
#[test]
fn release_3_0_with_eui_and_43_civs() {
    let game = GameFixture::new();
    let root = fixture("release-3.0");
    install(
        &game,
        &root,
        &configuration("Release-3.0", VOX_POPULI_WITH_EUI, FortyThreeCivs::Enabled),
    )
    .unwrap();

    assert_eq!(
        game.files(),
        sorted(vec![
            "DLC/UI_bc1/CityView/CityView.lua",
            "DLC/UI_bc1/EUI_0.Civ5Pkg",
            "DLC/UI_bc1/EUI_1.Civ5Pkg",
            "DLC/UI_bc1/EUI_2.Civ5Pkg",
            "DLC/VPUI/FrontEnd/FrontEnd.lua",
            "MODS/(1) Community Patch/(1) Community Patch (v 111).modinfo",
            "MODS/(1) Community Patch/Core Files/Core.sql",
            "MODS/(1) Community Patch/CvGameCore_Expansion2.dll",
            "MODS/(1) Community Patch/CvGameCore_Expansion2.dll.fingerprint",
            "MODS/(2) Vox Populi/(2) Vox Populi (v 16).modinfo",
            "MODS/(2) Vox Populi/Balance Changes/Balance.sql",
            "MODS/(3a) VP - EUI Compatibility Files/(3a) VP - EUI Compatibility Files (v 1).modinfo",
            "MODS/(3a) VP - EUI Compatibility Files/LUA/EUI_core_library.lua",
            "MODS/(3b) 43 Civs Community Patch/(3b) 43 Civs Community Patch (v 1).modinfo",
            "MODS/(3b) 43 Civs Community Patch/AdvancedSetup.lua",
            "MODS/(4a) Promotion Icons for VP/(4a) Promotion Icons for VP (v 4).modinfo",
            "MODS/(4a) Promotion Icons for VP/Icons.sql",
            "MODS/(4a) UI - Promotion Tree for VP/(4b) UI - Promotion Tree for VP (v 22).modinfo",
            "MODS/(4a) UI - Promotion Tree for VP/PromotionTree.lua",
            "Text/VPUI_tips_en_us.xml",
        ])
    );
    assert_eq!(
        game.read("MODS/(1) Community Patch/CvGameCore_Expansion2.dll"),
        "the 43-civ DLL Release-3.0 ships\n"
    );
}

/// 2.0 had no VPUI and no tips yet, and its installer installed without them; so does this one,
/// clearing out what a newer install left - VPUI, the tips, Squads.
#[test]
fn release_2_0_installs_without_vpui_and_clears_a_newer_installs() {
    let game = GameFixture::new();
    let root = game.work_dir().join("release-2.0");
    copy_tree(&fixture("release-3.0"), &root);
    fs::remove_dir_all(root.join("Vox Populi Installer Files/VPUI")).unwrap();
    fs::remove_dir_all(root.join("Vox Populi Installer Files/VPUI Text")).unwrap();
    game.plant("DLC/VPUI/VPUI_0.Civ5Pkg", "a newer VPUI");
    game.plant("Text/VPUI_tips_en_us.xml", "newer tips");
    game.plant(
        "MODS/(4a) Squads for VP/(4a) Squads for VP (v 1).modinfo",
        "squads",
    );

    let outcome = install(
        &game,
        &root,
        &configuration("Release-2.0", VOX_POPULI, FortyThreeCivs::Disabled),
    )
    .unwrap();

    let files = game.files();
    assert!(
        !files
            .iter()
            .any(|file| file.starts_with("DLC/") || file.starts_with("Text/")),
        "{files:#?}"
    );
    assert!(
        !files.iter().any(|file| file.contains("Squads")),
        "{files:#?}"
    );
    assert!(outcome.removed.contains(&ClaimedFolder::Vpui));
    assert!(outcome.removed.contains(&ClaimedFolder::SquadsForVoxPopuli));
    assert!(outcome.deployed_files.is_empty());
}

// --- Back to a current Version ---------------------------------------------------------------

/// Every folder an old install leaves behind - under any of the names the official installers
/// used - is removed by a current one, as upstream's own installer does. A mod that is not
/// upstream's stays.
#[test]
fn a_current_version_removes_what_an_old_install_left() {
    let game = GameFixture::new();
    let left_behind = [
        "MODS/(2) Community Balance Overhaul/x.modinfo",
        "MODS/(3) CSD for CBP/x.modinfo",
        "MODS/(4) Civ IV Diplomatic Features/x.modinfo",
        "MODS/(4b) UI - Promotion Tree for VP/x.modinfo",
        "MODS/(5) More Luxuries/x.modinfo",
        "MODS/(6a) Vox Populi - Compatibility Files (EUI)/x.modinfo",
        "MODS/(6b) Community Balance Overhaul - Compatibility Files (No-EUI)/x.modinfo",
        "MODS/(6c) 43 Civs CP/x.modinfo",
        "MODS/(7a) Promotion Icons for VP/x.modinfo",
    ];
    for file in left_behind {
        game.plant(file, "from an old install");
    }
    game.plant("MODS/(8) Someone Else's Mod/mod.modinfo", "not upstream's");

    let outcome = install(
        &game,
        &miniature_repo(),
        &configuration("Release-5.4.8", VOX_POPULI, FortyThreeCivs::Disabled),
    )
    .unwrap();

    let files = game.files();
    for file in left_behind {
        assert!(!files.contains(&file.to_owned()), "{file} survived");
    }
    assert!(files.contains(&"MODS/(8) Someone Else's Mod/mod.modinfo".to_owned()));
    for claimed in [
        ClaimedFolder::CityStateDiplomacy,
        ClaimedFolder::CivIvDiplomaticFeatures,
        ClaimedFolder::MoreLuxuries,
        ClaimedFolder::NoEuiCompatibilityFiles,
        ClaimedFolder::PromotionIcons,
        ClaimedFolder::PromotionTree,
        ClaimedFolder::FortyThreeCivsCommunityPatch,
        ClaimedFolder::EuiCompatibilityFiles,
    ] {
        assert!(outcome.removed.contains(&claimed), "{claimed:?}");
    }
    // `(2)` under its old name went too, and under its own it is fresh.
    assert!(files.contains(&"MODS/(2) Vox Populi/(2) Vox Populi.modinfo".to_owned()));
}
