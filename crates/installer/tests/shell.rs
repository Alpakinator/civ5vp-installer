//! How the shell is seen and driven.
//!
//! Two things are checked here, and they are the two halves of "the UI works":
//!
//! * behaviour - the AccessKit tree is queried by label and clicked, exactly as a screen
//!   reader would, and the install that follows is asserted on disk;
//! * looks - every screen is rendered to a committed PNG baseline, so a later change to the
//!   theme shows up as a visual diff rather than as nothing at all.
//!
//! Everything is read back out of the accessibility tree. The shell exposes no accessor for
//! its own state, so what these tests assert on is what a user can actually see.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use civ5vp_core::{AppDataStore, LuaJitEngine, SearchLocations};
use civ5vp_installer::{InstallerApp, Screen, placeholder};
use egui_kittest::kittest::Queryable as _;
use egui_kittest::{Harness, SnapshotResults};

/// The size the baselines are rendered at - the window's design minimum.
const WINDOW: [f32; 2] = [900.0, 990.0];

/// The option that builds a Modpack: the same mods, started without the Mods menu.
const MODPACK: &str = "As a modpack";

/// The same miniature Community-Patch-DLL layout the Core-seam tests use. Shared rather
/// than duplicated so there is one answer to "what does a repository look like".
fn miniature_repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures/miniature-repo")
}

fn harness_over(app: InstallerApp) -> Harness<'static, InstallerApp> {
    let mut harness = Harness::builder()
        .with_size(egui::Vec2::from(WINDOW))
        .build_ui_state(|ui, app: &mut InstallerApp| app.show(ui), app);
    // Most of what these tests drive - the folders, the Version, the options, Uninstall - is
    // under More options, folded until a player unfolds it. Unfolded here the way they do.
    harness.step();
    // A text cursor that blinks is in a picture or not by how long the test took to get there
    // (49 pixels of mods_to_download_searched, now and then): steady, it always is.
    harness
        .ctx
        .all_styles_mut(|style| style.visuals.text_cursor.blink = false);
    // As a screen reader opens it: with a notice on the page, or the mods to download above,
    // the fold can lie below the window, where a pointer click lands on nothing.
    harness.get_by_label("More options").click_accesskit();
    // Its body glides open (motion.rs): let it, so what is in it can be clicked.
    settle(&mut harness);
    harness
}

/// Step until what a click set gliding has come to rest: [`civ5vp_installer::motion::GLIDE`]
/// and the hold after it, at the harness's frame rate, with room to spare.
fn settle(harness: &mut Harness<'_, InstallerApp>) {
    for _ in 0..40 {
        harness.step();
    }
}

/// A Steam library holding a real-shaped Civilization V install and its Proton prefix, plus an
/// App Data Store, all in a temporary directory.
///
/// The layout has to be the real one, marker for marker, because the shell now asks the Core
/// whether it is real before it will install anything.
struct TempGame {
    temp: tempfile::TempDir,
}

impl TempGame {
    fn new() -> Self {
        let fixture = Self {
            temp: tempfile::tempdir().unwrap(),
        };

        let game = fixture.game_folder();
        fs::create_dir_all(game.join("Assets/DLC/Expansion2")).unwrap();
        fs::write(game.join("CivilizationV.exe"), "not really an executable").unwrap();
        fs::write(
            game.join("CivilizationV_DX11.exe"),
            "not really an executable",
        )
        .unwrap();

        let documents = fixture.documents_folder();
        for folder in ["MODS", "Text", "ModUserData"] {
            fs::create_dir_all(documents.join(folder)).unwrap();
        }
        fs::write(documents.join("UserSettings.ini"), "[Game]\n").unwrap();

        fixture
    }

    fn library(&self) -> PathBuf {
        self.temp.path().join("Steam")
    }

    fn game_folder(&self) -> PathBuf {
        self.library()
            .join("steamapps/common/Sid Meier's Civilization V")
    }

    fn documents_folder(&self) -> PathBuf {
        self.library().join(
            "steamapps/compatdata/8930/pfx/drive_c/users/steamuser/Documents/My Games/\
             Sid Meier's Civilization 5",
        )
    }

    fn mods_folder(&self) -> PathBuf {
        self.documents_folder().join("MODS")
    }

    fn store(&self) -> AppDataStore {
        AppDataStore::at(self.temp.path().join("app-data"))
    }

    fn core(&self) -> Arc<civ5vp_core::Core> {
        Arc::new(placeholder::core(self.temp.path().join("app-data")))
    }

    /// Where detection is allowed to look: this fixture and nothing else, so no test ever
    /// consults the Steam install of whoever is running it.
    fn locations(&self) -> SearchLocations {
        SearchLocations {
            steam_roots: vec![self.library()],
            documents_roots: Vec::new(),
        }
    }

    /// A launch that can find nothing at all.
    fn nowhere(&self) -> SearchLocations {
        SearchLocations::default()
    }

    /// The app as a player who has read the first-run notice and agreed to the build tools
    /// finds it: what nearly every test is about.
    fn launch(&self, locations: &SearchLocations) -> InstallerApp {
        self.first_launch(locations).with_notices_settled()
    }

    /// The app as it starts on what is in the App Data Store, the notice unread on a new one.
    fn first_launch(&self, locations: &SearchLocations) -> InstallerApp {
        InstallerApp::launch(self.core(), self.store(), locations)
    }

    fn temp_path(&self) -> &Path {
        self.temp.path()
    }
}

/// Step the UI until `text` shows up somewhere in the accessibility tree.
///
/// The install runs on a worker thread, so this is a wait, not a single frame. The budget
/// is generous because CI runners are slow and heavily shared; on timeout the panic says
/// what *was* on screen, so a remote failure is diagnosable from its log alone.
#[track_caller]
fn wait_for_label(harness: &mut Harness<'_, InstallerApp>, text: &str) {
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while std::time::Instant::now() < deadline {
        harness.step();
        if harness.query_all_by_label_contains(text).next().is_some() {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!(
        "the shell never showed {text:?}; visible: {:?}",
        visible_labels(harness)
    );
}

/// As [`wait_for_label`], for a label that is exactly `text`: "Play", not "Play what is
/// installed".
fn wait_for_exact_label(harness: &mut Harness<'_, InstallerApp>, text: &str) {
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while std::time::Instant::now() < deadline {
        harness.step();
        if harness.query_all_by_label(text).next().is_some() {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!(
        "the shell never showed exactly {text:?}; visible: {:?}",
        visible_labels(harness)
    );
}

/// Every label currently in the accessibility tree - the timeout panics print this, so a
/// flaky CI failure carries its own screenshot-in-words.
fn visible_labels(harness: &mut Harness<'_, InstallerApp>) -> Vec<String> {
    use egui_kittest::kittest::NodeT as _;
    harness
        .query_all_by_label_contains("")
        .filter_map(|node| node.accesskit_node().label())
        .collect()
}

/// Step until the install has finished, however it ended.
///
/// Waiting for a progress line is not the same thing, and the difference is a real race: the
/// Core reports each Claimed Folder as it lands, so a line naming one arrives while the folders
/// after it - and the Claimed Files after those - are still being written. Anything asserting
/// on disk has to wait for the end, not for a landmark on the way.
///
/// The page reads "Installing…" while one runs and not afterwards, so its going is the finished
/// signal - once it has been seen: a click is not processed until the next frame.
#[track_caller]
fn wait_for_the_install_to_finish(harness: &mut Harness<'_, InstallerApp>) {
    let started = std::time::Instant::now();
    let deadline = started + Duration::from_secs(60);
    let mut seen = false;
    while std::time::Instant::now() < deadline {
        harness.step();
        let running = harness.query_all_by_label("Installing…").next().is_some();
        seen |= running;
        if !running && (seen || started.elapsed() > Duration::from_secs(3)) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!(
        "the install never finished; visible: {:?}",
        visible_labels(harness)
    );
}

/// Press Install: the developers' "Install from the checkout" when the checkout is the source,
/// otherwise the page's one button, whatever it reads - Install, Update, Apply changes, Rebuild.
/// Unfold the Details under the bar: the run's steps are folded until asked for.
fn open_the_details(harness: &mut Harness<'_, InstallerApp>) {
    // Laid out unseen on its first frame, as everything placed on a centre line is.
    harness.step();
    harness.step();
    harness.get_by_label("Details").click_accesskit();
    harness.step();
    harness.step();
}

fn click_install(harness: &mut Harness<'_, InstallerApp>) {
    use egui_kittest::kittest::NodeT as _;
    if harness
        .query_by_label("Install from the checkout")
        .is_some()
    {
        harness
            .get_by_label("Install from the checkout")
            .click_accesskit();
        return;
    }
    let label = visible_labels(harness)
        .into_iter()
        .find(|label| {
            [
                "Install ",
                "Update to ",
                "Apply changes",
                "Build the modpack",
                "Rebuild the modpack",
            ]
            .iter()
            .any(|start| label.starts_with(start))
                && label != "Install again"
        })
        .unwrap_or_else(|| panic!("no Install button; visible: {:?}", visible_labels(harness)));
    let _ = harness.get_by_label(&label).accesskit_node();
    harness.get_by_label(&label).click_accesskit();
}

/// What a text field currently holds, read out of the accessibility tree the way a screen
/// reader would - the shell exposes no accessor of its own.
#[track_caller]
fn field_value(harness: &mut Harness<'_, InstallerApp>, label: &str) -> String {
    harness.get_by_label(label).value().unwrap_or_default()
}

/// What the "What to install" list is called to a screen reader. The panel's heading is a
/// label of its own, so the list has a name of its own.
/// The editions of Vox Populi, as a screen reader names their cards: the whole of what each
/// installs.
const FLAVORS: [&str; 4] = [
    "Community Patch + Vox Populi + Enhanced User Interface",
    "Community Patch + Vox Populi",
    "Community Patch only",
    "Neither - only other mods, as a modpack",
];

#[track_caller]
fn pick_flavor(harness: &mut Harness<'_, InstallerApp>, label: &str) {
    // Picked as a screen reader picks it: an opened section below may have scrolled the card's
    // top under the header, where a pointer click lands on nothing.
    harness.get_by_label(label).click_accesskit();
    harness.step();
    harness.step();
}

/// The edition whose card is chosen, as a screen reader reads a group of radio buttons.
fn chosen_flavor(harness: &mut Harness<'_, InstallerApp>) -> String {
    use egui_kittest::kittest::NodeT as _;
    FLAVORS
        .into_iter()
        .find(|label| {
            harness.get_by_label(label).accesskit_node().toggled()
                == Some(egui::accesskit::Toggled::True)
        })
        .unwrap_or_default()
        .to_owned()
}

/// Whether a radio button or checkbox is on, read the way a screen reader reads it.
#[track_caller]
/// Click the first of the widgets labelled `label`: a switch of the 64-bit patch is both in the
/// row under the choice and in the full list.
fn click_first(harness: &mut Harness<'_, InstallerApp>, label: &str) {
    harness
        .query_all_by_label(label)
        .next()
        .unwrap_or_else(|| panic!("no {label:?}"))
        .click_accesskit();
}

/// Whether every widget labelled `label` is ticked - and they all agree.
fn ticked_everywhere(harness: &mut Harness<'_, InstallerApp>, label: &str) -> bool {
    use egui_kittest::kittest::NodeT as _;
    let states: Vec<bool> = harness
        .query_all_by_label(label)
        .map(|node| node.accesskit_node().toggled() == Some(egui::accesskit::Toggled::True))
        .collect();
    assert!(!states.is_empty(), "no {label:?}");
    assert!(states.iter().all(|state| *state == states[0]), "{label:?} disagrees: {states:?}");
    states[0]
}

fn is_ticked(harness: &mut Harness<'_, InstallerApp>, label: &str) -> bool {
    use egui_kittest::kittest::NodeT as _;
    harness.get_by_label(label).accesskit_node().toggled() == Some(egui::accesskit::Toggled::True)
}

#[track_caller]
/// Switch the Installation Source to Dev mode and name the checkout - the picker's radio
/// must be clicked first, because the folder field only exists in Dev mode.
fn enter_dev_mode(harness: &mut Harness<'_, InstallerApp>, checkout: &str) {
    if harness
        .query_by_label("Install from a Vox Populi checkout on this computer")
        .is_none()
    {
        harness.get_by_label("For mod developers").click_accesskit();
        harness.step();
        harness.step();
    }
    harness
        .get_by_label("Install from a Vox Populi checkout on this computer")
        .click_accesskit();
    harness.step();
    set_text(harness, "Vox Populi repository folder", checkout);
}

fn set_text(harness: &mut Harness<'_, InstallerApp>, label: &str, value: &str) {
    let field = harness.get_by_label(label);
    field.focus();
    field.type_text(value);
    harness.step();
}

/// The folders are found, and the player never has to know where they are.
#[test]
fn a_launch_pre_fills_the_folders_it_detects() {
    let game = TempGame::new();
    let mut harness = harness_over(game.launch(&game.locations()));
    harness.step();

    // The two folders the player would otherwise have had to find…
    assert_eq!(
        field_value(&mut harness, "Civilization V game folder"),
        game.game_folder().display().to_string(),
    );
    assert_eq!(
        field_value(&mut harness, "Civilization 5 Documents folder"),
        game.documents_folder().display().to_string(),
    );
    // …and the three the Core derives from them. Read out of the accessibility tree rather
    // than matched against the drawn text: the three derived lines are *shown* with their
    // middles taken out, because a Proton path is nine levels deep and wraps otherwise, and
    // it is the whole path that a screen reader is given.
    let announced = visible_labels(&mut harness);
    for expected in [
        format!("MODS folder: {}", game.mods_folder().display()),
        format!(
            "DLC folder: {}",
            game.game_folder().join("Assets/DLC").display()
        ),
        format!(
            "Text folder: {}",
            game.documents_folder().join("Text").display()
        ),
    ] {
        assert!(
            announced.contains(&expected),
            "expected the shell to announce {expected:?}; it announced {announced:?}",
        );
    }
}

/// A button lights up under the pointer and otherwise stays exactly as it was: the same size,
/// in the same place, with its label where it was.
#[test]
fn hovering_a_button_does_not_move_or_resize_it() {
    let game = TempGame::new();
    let mut harness = harness_over(game.launch(&game.locations()));
    harness.run();

    for label in [
        "Install Vox Populi",
        "Uninstall",
        "Choose the Civilization V game folder",
        "Open the Civilization 5 Documents folder",
    ] {
        let at_rest = harness.get_by_label(label).rect();
        harness.hover_at(at_rest.center());
        harness.run();
        assert_eq!(
            harness.get_by_label(label).rect(),
            at_rest,
            "{label} changed shape under the pointer",
        );
    }
}

/// An install driven the way a user drives it, into the folders detection found, with the
/// smallest Flavor picked explicitly.
///
/// The Flavor is chosen rather than left at its default on purpose: the default is Vox Populi
/// with EUI, so a test that did not click would be asserting about a much larger install than
/// its name suggests.
#[test]
fn clicking_install_deploys_the_community_patch() {
    let game = TempGame::new();
    let mut harness = harness_over(game.launch(&game.locations()));

    harness.step();
    assert!(
        harness.query_by_label("Installing…").is_none(),
        "the shell should start out idle",
    );

    enter_dev_mode(&mut harness, &miniature_repo().display().to_string());
    pick_flavor(&mut harness, "Community Patch only");
    click_install(&mut harness);
    wait_for_the_install_to_finish(&mut harness);
    assert!(
        harness
            .query_all_by_label("Done: the Community Patch is installed.")
            .next()
            .is_some(),
        "the shell should report what it installed",
    );

    assert!(
        !game.mods_folder().join("(2) Vox Populi").exists(),
        "Community Patch only should not have deployed Vox Populi",
    );

    // The run's steps are part of the card, under what it came to, and folded until asked
    // for (owner, 2026-12-01): no section of their own at the foot of the page.
    assert!(harness.query_by_label("Activity").is_none());
    assert!(
        harness
            .query_all_by_label_contains("Installing into the game:")
            .next()
            .is_none(),
        "the steps should be folded away until Details is clicked",
    );
    open_the_details(&mut harness);

    // Progress from the Core reached the shell, including the last line of Sync - the one
    // that arrives in the same breath as the result.
    assert!(
        harness
            .query_all_by_label_contains("Installing into the game: Installed the DLL.")
            .next()
            .is_some(),
        "the shell should have shown the Core's progress, down to the last event",
    );

    let deployed = game.mods_folder().join("(1) Community Patch");
    assert!(deployed.join("(1) Community Patch.modinfo").is_file());
    assert_eq!(
        fs::read_to_string(deployed.join("CvGameCore_Expansion2.dll")).unwrap(),
        placeholder::PLACEHOLDER_DLL_CONTENTS,
    );
}

/// Check reads the checkout and says what is wrong in the window (ticket 24), and puts
/// nothing into the game: the miniature `(1)` modinfo lists files its `.civ5proj` does not.
#[test]
fn checking_the_checkout_reports_and_installs_nothing() {
    let game = TempGame::new();
    let mut harness = harness_over(game.launch(&game.locations()));

    enter_dev_mode(&mut harness, &miniature_repo().display().to_string());
    harness
        .get_by_label("Check this checkout")
        .click_accesskit();
    wait_for_label(&mut harness, "Checked. Here is what to fix:");

    assert!(
        harness
            .query_all_by_label_contains("a ModBuddy rebuild deletes")
            .next()
            .is_some(),
        "{:?}",
        visible_labels(&mut harness)
    );
    assert!(!game.mods_folder().join("(1) Community Patch").exists());
    // And Install is live again.
    assert!(
        harness
            .query_by_label("Install from the checkout")
            .is_some()
    );
}

/// Picking a Flavor in the UI reaches the Core and changes what lands on disk.
///
/// The matrix is the Core's, and `matrix.rs` asserts it exhaustively. What this proves is the
/// wiring: that the three radio buttons are the three legal Flavors and that choosing one is
/// what the install then does - including the EUI Lua strip, which is the change a player is
/// most likely to notice if it silently did not happen.
#[test]
fn picking_vox_populi_with_eui_installs_the_whole_thing() {
    let game = TempGame::new();
    let mut harness = harness_over(game.launch(&game.locations()));
    harness.step();
    enter_dev_mode(&mut harness, &miniature_repo().display().to_string());

    pick_flavor(&mut harness, "Community Patch + Vox Populi + Enhanced User Interface");
    click_install(&mut harness);
    wait_for_the_install_to_finish(&mut harness);

    let mods = game.mods_folder();
    let dlc = game.game_folder().join("Assets/DLC");
    for expected in [
        mods.join("(1) Community Patch/(1) Community Patch.modinfo"),
        mods.join("(2) Vox Populi/(2) Vox Populi.modinfo"),
        mods.join("(3a) VP - EUI Compatibility Files/LUA/EUI_core_library.lua"),
        mods.join("(4a) Squads for VP/UI/Squads.lua"),
        dlc.join("VPUI/VPUI_0.Civ5Pkg"),
        dlc.join("UI_bc1/EUI_0.Civ5Pkg"),
        game.documents_folder().join("Text/VPUI_tips_en_us.xml"),
    ] {
        assert!(
            expected.is_file(),
            "expected {} to be installed",
            expected.display()
        );
    }
    assert!(
        !mods.join("(1) Community Patch/LUA").exists(),
        "EUI replaces the Lua in (1), so the original must not be there",
    );
}

/// A mod the Modpack cannot carry whole is listed, but greyed out after the ones it can,
/// with the reason under it - and cannot be ticked.
#[test]
fn a_mod_the_modpack_cannot_carry_is_shown_greyed_out_with_the_reason() {
    use egui_kittest::kittest::NodeT as _;
    let game = TempGame::new();
    fs::create_dir_all(game.mods_folder().join("My Modmod")).unwrap();
    fs::write(
        game.mods_folder().join("My Modmod/My Modmod.modinfo"),
        "<Mod id=\"aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee\" version=\"1\"/>",
    )
    .unwrap();
    // Sorts before "My Modmod", so only grouping puts it after.
    fs::create_dir_all(game.mods_folder().join("Giant Earth/GameSetup")).unwrap();
    fs::write(
        game.mods_folder().join("Giant Earth/Giant Earth.modinfo"),
        "<Mod id=\"giant-earth\" version=\"1\"><EntryPoints>\
         <EntryPoint type=\"Custom\" file=\"GameSetup/Setup.xml\"/></EntryPoints></Mod>",
    )
    .unwrap();
    fs::write(
        game.mods_folder().join("Giant Earth/GameSetup/Setup.xml"),
        "<Context/>",
    )
    .unwrap();

    let mut harness = harness_over(game.launch(&game.locations()));
    harness.step();
    harness.get_by_label(MODPACK).click_accesskit();
    harness.run();

    let refused = harness.get_by_label("Giant Earth");
    assert!(
        refused.accesskit_node().is_disabled(),
        "it cannot be ticked"
    );
    harness.get_by_label(
        "Part of it (GameSetup/Setup.xml) only runs when the mod is activated in the Mods menu",
    );

    harness.get_by_label("Giant Earth").click();
    harness.run();
    assert!(!is_ticked(&mut harness, "Giant Earth"));
}

/// Whether a mod can be baked in depends on the rest of the selection, and the list follows
/// it as it changes: a minimap overlay is refused while nothing ticked brings the panel it
/// hooks into, becomes tickable the frame a mod that brings one is ticked, and is unticked
/// and refused again the frame that mod is unticked - never left ticked with nowhere to go.
#[test]
fn a_mod_is_offered_while_the_selection_brings_what_it_plugs_into() {
    use egui_kittest::kittest::NodeT as _;
    let game = TempGame::new();
    let mods = game.mods_folder();
    fs::create_dir_all(mods.join("Overlay")).unwrap();
    fs::write(
        mods.join("Overlay/Overlay.modinfo"),
        "<Mod id=\"overlay\" version=\"1\"><EntryPoints>\
         <EntryPoint type=\"MiniMapOverlayAddin\" file=\"Overlay.lua\"/></EntryPoints></Mod>",
    )
    .unwrap();
    fs::write(mods.join("Overlay/Overlay.lua"), "-- overlay").unwrap();
    fs::create_dir_all(mods.join("Panel Provider/UI")).unwrap();
    fs::write(
        mods.join("Panel Provider/Panel Provider.modinfo"),
        "<Mod id=\"panel-provider\" version=\"1\"/>",
    )
    .unwrap();
    fs::write(
        mods.join("Panel Provider/UI/MiniMapPanel.lua"),
        "local g_uiAddins = {};\nsetmetatable(g_uiAddins, { __newindex = LoadIt });\n",
    )
    .unwrap();
    let reason = "Part of it (Overlay.lua) needs a MiniMapPanel.lua that takes hooks, \
                  and no ticked mod has one";

    let mut harness = harness_over(game.launch(&game.locations()));
    harness.step();
    harness.get_by_label(MODPACK).click_accesskit();
    harness.step();
    // With the Community Patch in the pack, its own MiniMapPanel.lua is there to hook into.
    assert!(
        !harness
            .get_by_label("Overlay")
            .accesskit_node()
            .is_disabled()
    );

    pick_flavor(&mut harness, "Neither - only other mods, as a modpack");
    harness.step();
    assert!(
        harness
            .get_by_label("Overlay")
            .accesskit_node()
            .is_disabled()
    );
    harness.get_by_label(reason);

    harness.get_by_label("Panel Provider").click_accesskit();
    harness.step();
    assert!(
        !harness
            .get_by_label("Overlay")
            .accesskit_node()
            .is_disabled()
    );
    assert!(harness.query_by_label(reason).is_none());
    harness.get_by_label("Overlay").click_accesskit();
    harness.step();
    harness.step();
    assert!(is_ticked(&mut harness, "Overlay"));

    harness.get_by_label("Panel Provider").click_accesskit();
    harness.step();
    assert!(
        harness
            .get_by_label("Overlay")
            .accesskit_node()
            .is_disabled()
    );
    assert!(!is_ticked(&mut harness, "Overlay"));
    harness.get_by_label(reason);
}

/// A mod made for Vox Populi follows the Flavor: tickable with it, unticked and refused the
/// frame it is dropped, with the reason naming what is missing.
#[test]
fn a_mod_is_offered_while_the_selection_holds_what_it_depends_on() {
    use egui_kittest::kittest::NodeT as _;
    let game = TempGame::new();
    let mods = game.mods_folder();
    fs::create_dir_all(mods.join("For VP")).unwrap();
    fs::write(
        mods.join("For VP/For VP.modinfo"),
        "<Mod id=\"for-vp\" version=\"1\"><Dependencies>\
         <Mod id=\"8411a7a8-dad3-4622-a18e-fcc18324c799\" title=\"(2) Vox Populi\" />\
         </Dependencies></Mod>",
    )
    .unwrap();
    let reason = "It needs Vox Populi";

    let mut harness = harness_over(game.launch(&game.locations()));
    harness.step();
    harness.get_by_label(MODPACK).click_accesskit();
    // The mod list glides to its new rows: let it, before a row is clicked.
    settle(&mut harness);
    assert!(
        !harness
            .get_by_label("For VP")
            .accesskit_node()
            .is_disabled()
    );
    harness.get_by_label("For VP").click_accesskit();
    harness.step();
    harness.step();
    assert!(is_ticked(&mut harness, "For VP"));

    pick_flavor(&mut harness, "Community Patch only");
    harness.step();
    assert!(
        harness
            .get_by_label("For VP")
            .accesskit_node()
            .is_disabled()
    );
    assert!(!is_ticked(&mut harness, "For VP"));
    harness.get_by_label(reason);

    pick_flavor(&mut harness, "Community Patch + Vox Populi");
    harness.step();
    assert!(
        !harness
            .get_by_label("For VP")
            .accesskit_node()
            .is_disabled()
    );
    assert!(harness.query_by_label(reason).is_none());
}

/// Two mods that block each other: ticking one greys the other out with the reason, and
/// unticking it brings the other back.
#[test]
fn a_mod_blocked_by_a_ticked_mod_comes_back_when_that_is_unticked() {
    use egui_kittest::kittest::NodeT as _;
    let game = TempGame::new();
    let mods = game.mods_folder();
    fs::create_dir_all(mods.join("Alpha")).unwrap();
    fs::write(
        mods.join("Alpha/Alpha.modinfo"),
        "<Mod id=\"alpha\" version=\"1\"><Blocks>\
         <Mod id=\"beta\" title=\"Beta\" /></Blocks></Mod>",
    )
    .unwrap();
    fs::create_dir_all(mods.join("Beta")).unwrap();
    fs::write(
        mods.join("Beta/Beta.modinfo"),
        "<Mod id=\"beta\" version=\"1\"/>",
    )
    .unwrap();
    let reason = "It can't run alongside Alpha";

    let mut harness = harness_over(game.launch(&game.locations()));
    harness.step();
    harness.get_by_label(MODPACK).click_accesskit();
    // The mod list glides to its new rows: let it, before a row is clicked.
    settle(&mut harness);
    assert!(!harness.get_by_label("Beta").accesskit_node().is_disabled());

    harness.get_by_label("Alpha").click_accesskit();
    harness.step();
    harness.step();
    assert!(is_ticked(&mut harness, "Alpha"));
    assert!(harness.get_by_label("Beta").accesskit_node().is_disabled());
    harness.get_by_label(reason);

    harness.get_by_label("Alpha").click_accesskit();
    harness.step();
    harness.step();
    assert!(!harness.get_by_label("Beta").accesskit_node().is_disabled());
    assert!(harness.query_by_label(reason).is_none());
}

/// With Neither selected, one ticked mod's game DLL greys out the next by name, and unticking
/// it brings that one back.
#[test]
fn a_second_game_dll_comes_back_when_the_first_is_unticked() {
    use egui_kittest::kittest::NodeT as _;
    let game = TempGame::new();
    let mods = game.mods_folder();
    for name in ["Alpha", "Beta"] {
        fs::create_dir_all(mods.join(name)).unwrap();
        fs::write(
            mods.join(name).join(format!("{name}.modinfo")),
            format!("<Mod id=\"{name}\" version=\"1\"/>"),
        )
        .unwrap();
        fs::write(mods.join(name).join("CvGameCore_Expansion2.dll"), "MZ").unwrap();
    }
    let reason = "It brings a game core DLL, and so does Alpha: only one can load";

    let mut harness = harness_over(game.launch(&game.locations()));
    harness.step();
    harness.get_by_label(MODPACK).click_accesskit();
    harness.step();
    pick_flavor(&mut harness, "Neither - only other mods, as a modpack");
    harness.step();
    harness.step();
    assert!(!harness.get_by_label("Beta").accesskit_node().is_disabled());

    harness.get_by_label("Alpha").click_accesskit();
    harness.step();
    harness.step();
    assert!(is_ticked(&mut harness, "Alpha"));
    assert!(harness.get_by_label("Beta").accesskit_node().is_disabled());
    harness.get_by_label(reason);

    harness.get_by_label("Alpha").click_accesskit();
    harness.step();
    harness.step();
    assert!(!harness.get_by_label("Beta").accesskit_node().is_disabled());
    assert!(harness.query_by_label(reason).is_none());
}

/// Neither takes nothing from the Installation Source, so its rows are greyed out where they
/// stand, and as the player left them when a Flavor with the Community Patch comes back.
#[test]
fn neither_greys_out_the_source_and_keeps_it() {
    use egui_kittest::kittest::NodeT as _;
    let game = TempGame::new();
    let source_rows = ["Compile the DLL myself"];
    let mut harness = harness_over(game.launch(&game.locations()));
    harness.step();
    harness.get_by_label(MODPACK).click_accesskit();
    harness.step();
    for row in source_rows {
        assert!(!harness.get_by_label(row).accesskit_node().is_disabled());
    }

    pick_flavor(&mut harness, "Neither - only other mods, as a modpack");
    harness.step();
    harness.step();
    for row in source_rows {
        assert!(
            harness.get_by_label(row).accesskit_node().is_disabled(),
            "{row}"
        );
    }

    pick_flavor(&mut harness, "Community Patch + Vox Populi");
    harness.step();
    harness.step();
    for row in source_rows {
        assert!(!harness.get_by_label(row).accesskit_node().is_disabled());
    }
}

/// Two ticked mods with a file of the same name: a note under each, and neither is disabled.
#[test]
fn a_note_appears_under_ticked_mods_that_share_a_file() {
    use egui_kittest::kittest::NodeT as _;
    let game = TempGame::new();
    let mods = game.mods_folder();
    for name in ["Alpha", "Beta"] {
        fs::create_dir_all(mods.join(name)).unwrap();
        fs::write(
            mods.join(name).join(format!("{name}.modinfo")),
            format!("<Mod id=\"{name}\" version=\"1\"/>"),
        )
        .unwrap();
        fs::write(mods.join(name).join("Shared.lua"), "-- fixture").unwrap();
    }
    let note = "It shares Shared.lua with Beta: the copy from Beta wins";

    let mut harness = harness_over(game.launch(&game.locations()));
    harness.step();
    harness.get_by_label(MODPACK).click_accesskit();
    // The mod list glides to its new rows: let it, before a row is clicked.
    settle(&mut harness);
    harness.get_by_label("Alpha").click_accesskit();
    harness.step();
    harness.step();
    assert!(harness.query_by_label(note).is_none());

    harness.get_by_label("Beta").click_accesskit();
    harness.step();
    harness.step();
    harness.get_by_label(note);
    assert!(!harness.get_by_label("Beta").accesskit_node().is_disabled());

    harness.get_by_label("Beta").click_accesskit();
    harness.step();
    harness.step();
    assert!(harness.query_by_label(note).is_none());
}

/// Through the Mods menu too, two ticked mods with a UI file of the same name get a note: the
/// game uses the later folder's copy, as Launch writes their rows in folder order. A database
/// update of the same name is no clash at all: each mod's runs.
#[test]
fn through_the_mods_menu_a_shared_file_gets_a_note_too() {
    let game = TempGame::new();
    let mods = game.mods_folder();
    for name in ["Alpha", "Beta"] {
        fs::create_dir_all(mods.join(name)).unwrap();
        fs::write(
            mods.join(name).join(format!("{name}.modinfo")),
            format!("<Mod id=\"{name}\" version=\"1\"/>"),
        )
        .unwrap();
        fs::write(mods.join(name).join("Shared.lua"), "-- fixture").unwrap();
        fs::write(mods.join(name).join("Changes.sql"), "UPDATE Units SET Cost = 1;").unwrap();
        fs::write(mods.join(name).join("Units.xml"), "<GameData><Units/></GameData>").unwrap();
    }
    let note = "It shares Shared.lua with Beta: the copy from Beta wins";

    let mut harness = harness_over(game.launch(&game.locations()));
    harness.step();
    assert!(!is_ticked(&mut harness, MODPACK));
    harness.get_by_label("Alpha").click_accesskit();
    harness.step();
    harness.get_by_label("Beta").click_accesskit();
    harness.step();
    harness.step();
    harness.get_by_label(note);
    assert!(harness.query_by_label_contains("Changes.sql").is_none());
    assert!(harness.query_by_label_contains("Units.xml").is_none());

    harness.get_by_label("Beta").click_accesskit();
    harness.step();
    harness.step();
    assert!(harness.query_by_label(note).is_none());
}

/// What a Modpack build needs of the game: the base UI entry files and a pristine cache
/// (the placeholder assembler reads the marker, exactly like the Core-seam fixture).
fn plant_what_a_modpack_build_needs(game: &TempGame) {
    let expansion_ui = game.game_folder().join("Assets/DLC/Expansion2/UI/InGame");
    fs::create_dir_all(expansion_ui.join("CityView")).unwrap();
    fs::create_dir_all(expansion_ui.join("LeaderHead")).unwrap();
    fs::write(expansion_ui.join("InGame.lua"), "-- base InGame\n").unwrap();
    fs::write(
        expansion_ui.join("CityView/CityView.lua"),
        "-- base CityView\n",
    )
    .unwrap();
    fs::write(
        expansion_ui.join("LeaderHead/LeaderHeadRoot.lua"),
        "-- base LeaderHeadRoot\n",
    )
    .unwrap();
    let cache = game.documents_folder().join("cache");
    fs::create_dir_all(&cache).unwrap();
    fs::write(cache.join("Civ5DebugDatabase.db"), "pristine base").unwrap();
    fs::write(cache.join("Localization-Merged.db"), "pristine text").unwrap();
}

/// The header's hex tile names what is being installed, and follows the choice the moment
/// it is made - one frame, not "after the mouse next moves".
#[test]
fn the_emblem_names_what_the_selection_installs() {
    let game = TempGame::new();
    let mut harness = harness_over(game.launch(&game.locations()));
    harness.step();
    // A first launch suggests Vox Populi.
    harness.get_by_label("Civilization 5 VP Launcher");

    pick_flavor(&mut harness, "Community Patch only");
    harness.step();
    harness.get_by_label("Civilization 5 CP Launcher");

    harness.get_by_label(MODPACK).click_accesskit();
    harness.step();
    pick_flavor(&mut harness, "Neither - only other mods, as a modpack");
    harness.step();
    harness.get_by_label("Civilization 5 MOD Launcher");

    pick_flavor(&mut harness, "Community Patch + Vox Populi");
    harness.step();
    harness.get_by_label("Civilization 5 VP Launcher");
}

/// "Neither" exists only as a modpack, and the screen never lets the two disagree: picking
/// it while installing as mods moves the Install Mode to a modpack, and installing as mods
/// cannot be picked while it is chosen. 43 Civs has nothing to apply to without the Community
/// Patch.
#[test]
fn neither_and_installing_as_mods_cannot_be_picked_together() {
    use egui_kittest::kittest::NodeT as _;
    let game = TempGame::new();
    let mut harness = harness_over(game.launch(&game.locations()));
    harness.step();
    let neither = "Neither - only other mods, as a modpack";
    let forty_three = "43 Civs - room for 43 civilizations on a map";

    assert!(!is_ticked(&mut harness, MODPACK));
    assert!(!harness.get_by_label(neither).accesskit_node().is_disabled());
    assert!(
        !harness
            .get_by_label(forty_three)
            .accesskit_node()
            .is_disabled()
    );

    harness.get_by_label(neither).click_accesskit();
    harness.step();
    harness.step();

    assert_eq!(chosen_flavor(&mut harness), neither);
    assert!(is_ticked(&mut harness, MODPACK));
    assert_eq!(
        remembered_configuration(&game).install_mode,
        civ5vp_core::InstallMode::Modpack,
    );
    // Only a modpack can hold only your own mods: the option is ticked and stays so.
    assert!(harness.get_by_label(MODPACK).accesskit_node().is_disabled());
    assert!(
        harness
            .get_by_label(forty_three)
            .accesskit_node()
            .is_disabled()
    );
}

/// A Modpack of only the player's own mods, from the screen: no checkout named, no Version
/// fetched, no DLL - the pack holds the pick and nothing else.
#[test]
fn a_modpack_of_only_your_own_mods_is_built_from_the_screen() {
    let game = TempGame::new();
    plant_what_a_modpack_build_needs(&game);
    fs::create_dir_all(game.mods_folder().join("My Modmod")).unwrap();
    fs::write(
        game.mods_folder().join("My Modmod/My Modmod.modinfo"),
        "<Mod id=\"aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee\" version=\"1\"/>",
    )
    .unwrap();
    fs::write(game.mods_folder().join("My Modmod/tweak.lua"), "-- mine").unwrap();

    let mut harness = harness_over(game.launch(&game.locations()));
    harness.step();
    harness.get_by_label(MODPACK).click_accesskit();
    harness.step();
    pick_flavor(&mut harness, "Neither - only other mods, as a modpack");
    harness.step();
    // Below the fold at the design-minimum size, like Install: pressed the way a screen
    // reader presses it.
    harness.get_by_label("My Modmod").click_accesskit();
    harness.step();
    click_install(&mut harness);
    wait_for_label(&mut harness, "Done: the modpack is built.");

    let pack = game.game_folder().join("Assets/DLC/VP_MODPACK");
    assert_eq!(
        fs::read_to_string(pack.join("Mods/My Modmod/tweak.lua")).unwrap(),
        "-- mine",
    );
    let packed: Vec<_> = fs::read_dir(pack.join("Mods")).unwrap().collect();
    assert_eq!(packed.len(), 1, "the pick and nothing else");
    // The pack maker's next step, a click from the card: its folder.
    harness.step();
    harness.get_by_label("Open the modpack folder");
}

/// The moment a build finishes, the button says Play - not, for a moment, what it said before
/// the build, from a state asked while the game had no pack (owner, 2026-12-01).
#[test]
fn the_button_says_play_the_moment_the_build_finishes() {
    let game = TempGame::new();
    plant_what_a_modpack_build_needs(&game);
    fs::create_dir_all(game.mods_folder().join("My Modmod")).unwrap();
    fs::write(
        game.mods_folder().join("My Modmod/My Modmod.modinfo"),
        "<Mod id=\"aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee\" version=\"1\"/>",
    )
    .unwrap();

    let mut harness = harness_over(game.launch(&game.locations()));
    harness.step();
    harness.get_by_label(MODPACK).click_accesskit();
    harness.step();
    pick_flavor(&mut harness, "Neither - only other mods, as a modpack");
    harness.step();
    harness.get_by_label("My Modmod").click_accesskit();
    harness.step();
    harness.get_by_label("Build the modpack");
    click_install(&mut harness);
    wait_for_label(&mut harness, "Done: the modpack is built.");

    harness.step();
    assert!(
        harness.query_by_label("Build the modpack").is_none(),
        "the state from before the build is not shown"
    );
    harness.get_by_label("Play");
}

/// The community's places are a click from the page: beside the mod list, the mods made for
/// Vox Populi while the Community Patch is in what is chosen, and the game's mods at large
/// with only the player's own; in the top bar, the two repositories and the Discord. A click
/// asks the desktop to open the link.
#[test]
fn the_links_follow_what_is_chosen_and_open_their_place() {
    use civ5vp_installer::links;
    let game = TempGame::new();
    let mut harness = harness_over(game.launch(&game.locations()));
    wait_for_label(&mut harness, links::VOX_POPULI_MODS_LABEL);
    assert!(harness.query_by_label(links::CIV5_MODS_LABEL).is_none());
    for label in [
        links::VOX_POPULI_FORUM_LABEL,
        links::VOX_POPULI_GITHUB_LABEL,
        links::PATCH64_GITHUB_LABEL,
        links::DISCORD_LABEL,
    ] {
        harness.get_by_label(label);
    }

    harness
        .get_by_label(links::PATCH64_GITHUB_LABEL)
        .click_accesskit();
    harness.step();
    let opened: Vec<String> = harness
        .output()
        .platform_output
        .commands
        .iter()
        .filter_map(|command| match command {
            egui::OutputCommand::OpenUrl(open) => Some(open.url.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(opened, ["https://github.com/VoxPopuliTeam/VP64"]);

    harness.get_by_label(MODPACK).click_accesskit();
    harness.step();
    pick_flavor(&mut harness, "Neither - only other mods, as a modpack");
    wait_for_label(&mut harness, links::CIV5_MODS_LABEL);
    assert!(
        harness
            .query_by_label(links::VOX_POPULI_MODS_LABEL)
            .is_none()
    );
}

/// The folder the mod list is read from opens from beside the list's heading, with More
/// options still folded: a player adds, removes and updates mods there.
#[test]
fn the_mods_folder_opens_from_beside_the_mod_list() {
    let game = TempGame::new();
    fs::create_dir_all(game.mods_folder()).unwrap();
    let mut harness = Harness::builder()
        .with_size(egui::Vec2::from(WINDOW))
        .build_ui_state(
            |ui, app: &mut InstallerApp| app.show(ui),
            game.launch(&game.locations()),
        );
    wait_for_label(&mut harness, civ5vp_installer::app::OTHER_MODS_HEADING);
    let button = harness.get_by_label(civ5vp_installer::OPEN_THE_MODS_FOLDER);
    let heading = harness.get_by_label(civ5vp_installer::app::OTHER_MODS_HEADING);
    assert!(
        (button.rect().center().y - heading.rect().center().y).abs() < 12.0,
        "the button sits on the heading's line"
    );
}

/// The Modpack mode radio drives a Modpack Deployment - the pack lands in the
/// game's DLC, MODS is left alone, and the choice survives a relaunch.
#[test]
fn picking_the_modpack_mode_builds_a_modpack_and_is_remembered() {
    let game = TempGame::new();
    plant_what_a_modpack_build_needs(&game);
    // A mod install from an earlier day, which the Modpack Deployment must leave alone.
    fs::create_dir_all(game.mods_folder().join("(2) Vox Populi")).unwrap();
    fs::write(
        game.mods_folder().join("(2) Vox Populi/existing.txt"),
        "left alone",
    )
    .unwrap();
    // The player's own mod, offered as an extra pick.
    fs::create_dir_all(game.mods_folder().join("My Modmod")).unwrap();
    fs::write(
        game.mods_folder().join("My Modmod/My Modmod.modinfo"),
        "<Mod id=\"aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee\" version=\"1\"/>",
    )
    .unwrap();
    fs::write(game.mods_folder().join("My Modmod/tweak.lua"), "-- mine").unwrap();

    let mut harness = harness_over(game.launch(&game.locations()));
    harness.step();
    enter_dev_mode(&mut harness, &miniature_repo().display().to_string());
    pick_flavor(&mut harness, "Community Patch + Vox Populi");
    harness.get_by_label(MODPACK).click_accesskit();
    // The mod list glides to its new rows: let it, before a row is clicked.
    settle(&mut harness);
    harness.get_by_label("My Modmod").click_accesskit();
    // Modpack mode draws the longest page there is - its explanation, plus a row for every
    // mod the player could bake in - so at the design-minimum window size Install sits below
    // the fold. The page scrolls by design, so this presses the button the way a screen
    // reader does, through the accessibility tree, rather than by aiming at a pixel.
    click_install(&mut harness);
    wait_for_the_install_to_finish(&mut harness);

    let pack = game.game_folder().join("Assets/DLC/VP_MODPACK");
    assert!(
        pack.join("MPModsPack.Civ5Pkg").is_file(),
        "the modpack should be deployed into the game's DLC"
    );
    assert_eq!(
        fs::read_to_string(pack.join("Mods/(1) Community Patch/CvGameCore_Expansion2.dll"))
            .unwrap(),
        placeholder::PLACEHOLDER_DLL_CONTENTS,
    );
    assert_eq!(
        fs::read_to_string(pack.join("Override/CIV5Units.xml")).unwrap(),
        placeholder::PLACEHOLDER_DUMP_CONTENTS,
    );
    assert_eq!(
        fs::read_to_string(game.mods_folder().join("(2) Vox Populi/existing.txt")).unwrap(),
        "left alone",
        "a Modpack Deployment leaves MODS untouched"
    );
    assert!(
        !game.mods_folder().join("(1) Community Patch").exists(),
        "the mods go inside the pack, not into MODS"
    );

    // The player's pick was baked in beside the managed set, and the original only read.
    assert_eq!(
        fs::read_to_string(pack.join("Mods/My Modmod/tweak.lua")).unwrap(),
        "-- mine",
    );
    assert!(game.mods_folder().join("My Modmod/tweak.lua").is_file());

    // The mode and the pick are remembered like every other part of the configuration -
    // but the pick needs the mod to still be there, so this relaunch
    // detects the same folders.
    let mut next = harness_over(game.launch(&game.locations()));
    next.step();
    assert!(is_ticked(&mut next, MODPACK));
    assert!(is_ticked(&mut next, "My Modmod"));

    // Back to the Mods menu: the button would take the pack out, and says so before the click.
    let removes = "This takes the modpack out of the game. Zip it first if you want to keep it.";
    assert!(next.query_by_label(removes).is_none());
    next.get_by_label("Through the Mods menu").click_accesskit();
    next.step();
    next.step();
    next.get_by_label(removes);
}

/// The other half of the wiring: turning a toggle off again takes its folder away.
#[test]
fn switching_the_flavor_down_removes_what_no_longer_belongs() {
    let game = TempGame::new();
    let mut harness = harness_over(game.launch(&game.locations()));
    harness.step();
    enter_dev_mode(&mut harness, &miniature_repo().display().to_string());

    pick_flavor(&mut harness, "Community Patch + Vox Populi + Enhanced User Interface");
    click_install(&mut harness);
    wait_for_the_install_to_finish(&mut harness);
    assert!(game.mods_folder().join("(2) Vox Populi").exists());

    pick_flavor(&mut harness, "Community Patch only");
    click_install(&mut harness);
    wait_for_the_install_to_finish(&mut harness);

    for gone in [
        game.mods_folder().join("(2) Vox Populi"),
        game.mods_folder().join("(3a) VP - EUI Compatibility Files"),
        game.game_folder().join("Assets/DLC/UI_bc1"),
        game.documents_folder().join("Text/VPUI_tips_en_us.xml"),
    ] {
        assert!(
            !gone.exists(),
            "{} should have been removed",
            gone.display()
        );
    }
    assert!(
        game.mods_folder()
            .join("(1) Community Patch/LUA/CityView.lua")
            .is_file(),
        "and the Lua EUI had replaced should be back",
    );
}

/// What the last run used pre-fills the next one, with nothing to detect.
#[test]
fn what_one_launch_settles_the_next_launch_starts_from() {
    let game = TempGame::new();
    let mut harness = harness_over(game.launch(&game.locations()));
    harness.step();
    enter_dev_mode(&mut harness, &miniature_repo().display().to_string());
    click_install(&mut harness);
    wait_for_the_install_to_finish(&mut harness);

    // A second launch of the same installer, with nowhere to search: everything it shows can
    // only have come out of the App Data Store.
    let mut next = harness_over(game.launch(&game.nowhere()));
    next.step();

    // Read out of the accessibility tree: the derived lines are drawn with their middles
    // taken out, and the whole path is what is announced.
    let expected = format!("MODS folder: {}", game.mods_folder().display());
    let announced = visible_labels(&mut next);
    assert!(
        announced.contains(&expected),
        "the remembered folders should have pre-filled the next launch; it announced          {announced:?}",
    );
    assert_eq!(
        field_value(&mut next, "Vox Populi repository folder"),
        miniature_repo().display().to_string(),
        "the remembered Install Configuration should have pre-filled the next launch",
    );
}

/// A Flavor picked before anything has been installed is still there next launch.
///
/// This is the shell half of the same rule the Core tests cover: on a first run nobody has
/// pointed the installer at any sources yet, and the Flavor they did choose has to survive
/// that. It used to be dropped - the configuration was remembered whole or not at all, and an
/// unnamed Installation Source made the whole of it unreadable.
#[test]
fn a_flavor_chosen_before_anything_else_is_remembered() {
    let game = TempGame::new();
    let mut harness = harness_over(game.launch(&game.locations()));
    harness.step();

    // No source folder typed - only the Flavor and the toggle are touched.
    pick_flavor(&mut harness, "Community Patch only");
    // Pressed through accessibility: on Linux the Proton fold above it can put it below the
    // window's edge, where a pointer click lands on nothing.
    harness
        .get_by_label("43 Civs - room for 43 civilizations on a map")
        .click_accesskit();
    harness.step();

    let mut next = harness_over(game.launch(&game.nowhere()));
    next.step();
    assert!(
        chosen_flavor(&mut next) == "Community Patch only",
        "the Flavor should have been remembered",
    );
    assert!(
        is_ticked(&mut next, "43 Civs - room for 43 civilizations on a map"),
        "and so should the toggle",
    );
}

/// The engine choice reaches the Core: ticked on a first run (owner, 2026-12-11), unticked by
/// the player, and remembered either way.
///
/// The configuration is read back out of the App Data Store rather than out of the app,
/// because that is the same `InstallConfiguration` the shell hands to a Deployment - the
/// remembered copy is built by the very call an Install makes.
#[test]
fn the_luajit_checkbox_reaches_the_configuration() {
    let game = TempGame::new();
    let mut harness = harness_over(game.launch(&game.locations()));
    harness.step();
    let original = civ5vp_installer::app::ORIGINAL_LUA;

    assert_eq!(
        remembered_configuration(&game).luajit,
        LuaJitEngine::LuaJit,
        "a first run asks for LuaJIT",
    );
    assert!(!is_ticked(&mut harness, original));

    harness.get_by_label(original).click_accesskit();
    harness.step();
    assert_eq!(
        remembered_configuration(&game).luajit,
        LuaJitEngine::Stock,
        "the original engine, ticked, leaves the engine of the game alone",
    );

    // And like every other part of the configuration, the choice survives the session.
    let mut next = harness_over(game.launch(&game.nowhere()));
    next.step();
    assert!(is_ticked(&mut next, original));
}

/// LuaJIT is the default and the original engine a choice for troubleshooting (owner,
/// 2026-12-13), and the page says what that choice costs in multiplayer in visible text, not
/// only on hover.
#[test]
fn the_original_engine_is_offered_for_troubleshooting_with_its_multiplayer_cost_in_sight() {
    let game = TempGame::new();
    let mut harness = harness_over(game.launch(&game.locations()));
    harness.step();
    assert!(!is_ticked(&mut harness, civ5vp_installer::app::ORIGINAL_LUA));
    let words = civ5vp_installer::app::ORIGINAL_LUA_FOR_TROUBLESHOOTING;
    assert!(words.contains("troubleshooting") && words.contains("desyncs"));
    assert!(
        harness.query_by_label(words).is_some(),
        "the troubleshooting line is in sight; visible: {:?}",
        visible_labels(&mut harness),
    );
}

/// Nobody who installed before is opted into overwriting a file the game owns by an update of
/// the launcher: LuaJIT is the default on a first run (owner, 2026-12-11), and a player whose
/// settings say the original engine - as every settings file from before did by default -
/// keeps it, with the original engine ticked (ADR-0006's third Replaced-File rule).
#[test]
fn the_game_engine_is_left_alone_unless_a_player_asks_for_it() {
    let game = TempGame::new();
    let mut harness = harness_over(game.launch(&game.locations()));
    harness.step();
    let original = civ5vp_installer::app::ORIGINAL_LUA;
    assert!(!is_ticked(&mut harness, original), "a first run");

    // The settings a launcher before 2.0.1 wrote: LuaJIT off, which was its default.
    let mut settings = game.store().load().unwrap();
    if let Some(configuration) = settings.configuration.as_mut() {
        configuration.luajit = LuaJitEngine::Stock;
    }
    game.store().save(&settings).unwrap();
    let mut next = harness_over(game.launch(&game.locations()));
    next.step();
    assert!(
        is_ticked(&mut next, original),
        "a player who has run the launcher before keeps the engine of the game",
    );
    assert_eq!(remembered_configuration(&game).luajit, LuaJitEngine::Stock);
}

/// A player who updates the launcher gets the LuaJIT it brings (owner, 2026-12-11): an older
/// launcher's LuaJIT in the game is said, and the smaller button under Play puts this one's
/// in, after which Play is all there is.
#[test]
fn a_luajit_an_older_launcher_put_in_is_updated_from_the_smaller_button() {
    let game = TempGame::new();
    let mut harness = harness_over(game.launch(&game.locations()));
    harness.step();
    enter_dev_mode(&mut harness, &miniature_repo().display().to_string());
    pick_flavor(&mut harness, "Community Patch only");
    assert!(!is_ticked(&mut harness, civ5vp_installer::app::ORIGINAL_LUA));
    click_install(&mut harness);
    wait_for_the_install_to_finish(&mut harness);
    let engine = game.game_folder().join("lua51_Win32.dll");
    assert_eq!(fs::read_to_string(&engine).unwrap(), placeholder::PLACEHOLDER_LUAJIT);
    assert!(harness.query_by_label(civ5vp_installer::app::UPDATE_LUAJIT).is_none());

    // The engine 2.1.1 put in: a LuaJIT, and not this launcher's.
    fs::write(&engine, "MZ luaJIT_version, an older launcher's engine").unwrap();
    let mut next = harness_over(game.launch(&game.locations()));
    next.step();
    wait_for_label(&mut next, civ5vp_installer::app::UPDATE_LUAJIT);
    assert!(
        next.query_all_by_label_contains(civ5vp_installer::app::NEWER_LUAJIT)
            .next()
            .is_some(),
        "the line over the button says why: {:?}",
        visible_labels(&mut next)
    );
    assert!(next.query_by_label("Play").is_some(), "the big button still plays");

    next.get_by_label(civ5vp_installer::app::UPDATE_LUAJIT).click_accesskit();
    wait_for_the_install_to_finish(&mut next);
    assert_eq!(fs::read_to_string(&engine).unwrap(), placeholder::PLACEHOLDER_LUAJIT);
    settle(&mut next);
    assert!(next.query_by_label(civ5vp_installer::app::UPDATE_LUAJIT).is_none());
}

/// A modpack an older launcher built is rebuilt from the smaller button under Play (owner,
/// 2026-12-21): the line over it says why, the big button still plays what is installed, and
/// after the rebuild Play is all there is.
#[test]
fn a_modpack_an_older_launcher_built_is_rebuilt_from_the_smaller_button() {
    let game = TempGame::new();
    plant_what_a_modpack_build_needs(&game);
    fs::create_dir_all(game.mods_folder().join("My Modmod")).unwrap();
    fs::write(
        game.mods_folder().join("My Modmod/My Modmod.modinfo"),
        "<Mod id=\"aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee\" version=\"1\"/>",
    )
    .unwrap();
    let mut harness = harness_over(game.launch(&game.locations()));
    harness.step();
    harness.get_by_label(MODPACK).click_accesskit();
    harness.step();
    pick_flavor(&mut harness, "Neither - only other mods, as a modpack");
    harness.step();
    harness.get_by_label("My Modmod").click_accesskit();
    harness.step();
    click_install(&mut harness);
    wait_for_label(&mut harness, "Done: the modpack is built.");
    harness.step();
    let rebuild = civ5vp_installer::app::REBUILD_THE_MODPACK;
    assert!(harness.query_by_label(rebuild).is_none(), "built by this launcher");

    // The record an older launcher left: no numbered rules.
    let record = game.temp_path().join("app-data/deployed.txt");
    let older: String = fs::read_to_string(&record)
        .unwrap()
        .lines()
        .filter(|line| !line.starts_with("pack-rules = "))
        .map(|line| format!("{line}\n"))
        .collect();
    fs::write(&record, older).unwrap();
    let mut next = harness_over(game.launch(&game.locations()));
    next.step();
    wait_for_label(&mut next, rebuild);
    assert!(
        next.query_all_by_label_contains(civ5vp_installer::app::OLDER_MODPACK)
            .next()
            .is_some(),
        "the line says why: {:?}",
        visible_labels(&mut next)
    );
    assert!(next.query_by_label("Play").is_some(), "the big button still plays");

    next.get_by_label(rebuild).click_accesskit();
    wait_for_label(&mut next, "Done: the modpack is built.");
    settle(&mut next);
    assert!(next.query_by_label(rebuild).is_none());
    assert!(fs::read_to_string(&record).unwrap().contains("pack-rules = "));
}

/// The Install Configuration a launch left in the App Data Store.
fn remembered_configuration(game: &TempGame) -> civ5vp_core::InstallConfiguration {
    let Ok(settings) = game.store().load() else {
        unreachable!("a launch over resolved folders remembers them")
    };
    let Some(configuration) = settings.configuration else {
        unreachable!("and what it remembers includes the Install Configuration")
    };
    configuration
}

/// The native Aspyr port is refused, in words, and nothing can be installed
/// into it.
#[test]
fn the_native_linux_port_is_refused_with_an_explanation() {
    let game = TempGame::new();
    // Turn the fixture into the native port: the Aspyr binaries, and none of the Windows ones.
    let root = game.game_folder();
    fs::remove_file(root.join("CivilizationV.exe")).unwrap();
    fs::remove_file(root.join("CivilizationV_DX11.exe")).unwrap();
    fs::write(root.join("Civ5XP"), "the Aspyr port's binary").unwrap();

    let mut harness = harness_over(game.launch(&game.locations()));
    harness.step();

    assert!(
        harness
            .query_all_by_label_contains("native Linux version of Civilization V from Aspyr")
            .next()
            .is_some(),
        "the shell should explain why this game cannot be used",
    );

    click_install(&mut harness);
    harness.step();
    assert!(
        !game.mods_folder().join("(1) Community Patch").exists(),
        "nothing should have been written into a refused game",
    );
}

/// A wrong folder is caught before anything is written, and the player is told
/// which marker was missing.
#[test]
fn a_wrong_folder_is_rejected_naming_the_marker_that_is_missing() {
    let game = TempGame::new();
    let mut harness = harness_over(game.launch(&game.nowhere()));
    harness.step();

    // The Documents folder, typed into the game folder field - the mix-up the two similar
    // names invite.
    set_text(
        &mut harness,
        "Civilization V game folder",
        &game.documents_folder().display().to_string(),
    );
    set_text(
        &mut harness,
        "Civilization 5 Documents folder",
        &game.documents_folder().display().to_string(),
    );

    assert!(
        harness
            .query_all_by_label_contains("it has no CivilizationV.exe in it")
            .next()
            .is_some(),
        "the shell should name the marker that was missing",
    );

    click_install(&mut harness);
    harness.step();
    assert!(
        !game.mods_folder().join("(1) Community Patch").exists(),
        "nothing should have been written",
    );
}

/// A folder that is not a real absolute location is refused, so Sync
/// never aims its deletes at whatever the working directory happens to be.
#[test]
fn a_relative_folder_is_refused_before_anything_is_written() {
    let game = TempGame::new();
    let mut harness = harness_over(game.launch(&game.nowhere()));
    harness.step();

    set_text(
        &mut harness,
        "Civilization V game folder",
        "Sid Meier's Civilization V",
    );

    assert!(
        harness
            .query_all_by_label_contains("needs a full path")
            .next()
            .is_some(),
        "a relative folder should be refused in words",
    );

    click_install(&mut harness);
    harness.step();
    assert!(
        !Path::new("Sid Meier's Civilization V").exists(),
        "a relative game folder must never be created next to the process",
    );
}

/// A failure the user can act on, not a stack trace: the source folder does not exist.
#[test]
fn a_bad_source_folder_is_explained_and_nothing_is_installed() {
    let game = TempGame::new();
    let mut harness = harness_over(game.launch(&game.locations()));
    harness.step();
    enter_dev_mode(&mut harness, "/no/such/checkout");

    click_install(&mut harness);
    wait_for_label(&mut harness, "There is no folder at");

    assert!(
        !game.mods_folder().join("(1) Community Patch").exists(),
        "nothing should have been written to the game",
    );
}

/// A run that failed must not sign off with the word players read as success.
///
/// This is the bug behind a real report: a download died part-way, the Activity panel's last
/// line still read "Finished in 4 min 50 s", and the player believed the mod was installed.
#[test]
fn a_failed_run_says_it_stopped_rather_than_that_it_finished() {
    let game = TempGame::new();
    let mut harness = harness_over(game.launch(&game.locations()));
    harness.step();
    enter_dev_mode(&mut harness, "/no/such/checkout");

    click_install(&mut harness);
    wait_for_the_install_to_finish(&mut harness);
    open_the_details(&mut harness);
    wait_for_label(&mut harness, "Stopped after");

    assert!(
        harness
            .query_all_by_label_contains("Finished in")
            .next()
            .is_none(),
        "a failed run must not claim to have finished; visible: {:?}",
        visible_labels(&mut harness)
    );
}

/// The Debug choice belongs to Dev mode. Naming a Local Repo is what makes the
/// checkbox exist; without one it is not drawn at all.
#[test]
fn the_debug_choice_appears_only_in_dev_mode() {
    let game = TempGame::new();
    let mut harness = harness_over(game.launch(&game.locations()));
    harness.step();

    assert!(
        harness
            .query_all_by_label_contains("Debug build")
            .next()
            .is_none(),
        "no Local Repo named yet, so no Debug choice"
    );

    enter_dev_mode(&mut harness, &miniature_repo().display().to_string());
    harness.step();

    assert!(
        harness
            .query_all_by_label_contains("Debug build")
            .next()
            .is_some(),
        "a named checkout is Dev mode, and Dev mode has the Debug choice"
    );
}

/// A new player lands on the GitHub path with the newest Release pre-picked, and
/// the Version they choose instead survives a relaunch.
#[test]
fn the_version_picker_defaults_to_the_newest_release_and_the_pick_is_remembered() {
    let game = TempGame::new();
    let mut harness = harness_over(game.launch(&game.locations()));
    // The list arrives from a lookup thread - a fixture catalog here, never a socket. The
    // combo exposes its selection as its accessibility *value*, the way a screen reader
    // reads a closed dropdown.
    wait_for_combo_value(&mut harness, "Latest Release-5.2");

    // Pick an older Release through the combo, as a player would.
    harness.get_by_label("Version").click();
    harness.step();
    // The open list names the newest release once - inside "Latest Release-…" - and
    // never again as a bare entry; older releases keep their own rows.
    assert_eq!(
        harness.query_all_by_label_contains("Release-5.2").count(),
        1,
        "the newest release must not be listed twice"
    );
    harness.get_by_label("Release-5.1").click_accesskit();
    harness.step();
    harness.step();

    // A second launch with nowhere to detect: the pick can only have been remembered.
    let mut next = harness_over(game.launch(&game.nowhere()));
    wait_for_combo_value(&mut next, "Release-5.1");
}

/// A settings file naming the Latest Development Version opens on the newest Release.
///
/// That version is not a row this picker draws, so restoring it as the selection left the
/// combo reading "Latest development version" with nothing in the list to change it back to -
/// and installing `master` under a name that says nothing about which commit that is. The
/// newest Unofficial Build is the same commit, named for where it sits.
#[test]
fn a_remembered_development_version_opens_on_the_newest_release() {
    let game = TempGame::new();
    // Written by hand, because no build still produces it - which is the point: the file on
    // an upgrading player's disk was written by one that did.
    let store = game.store();
    let mut settings = store.load().unwrap();
    settings.game_installation = Some(game.game_folder());
    settings.documents_folder = Some(game.documents_folder());
    settings.configuration = Some(civ5vp_core::InstallConfiguration {
        source: civ5vp_core::InstallationSource::UpstreamCache {
            version: civ5vp_core::Version::LatestDevelopmentVersion,
        },
        flavor: civ5vp_core::Flavor::CommunityPatch,
        forty_three_civs: civ5vp_core::FortyThreeCivs::Disabled,
        build_configuration: civ5vp_core::BuildConfiguration::Release,
        install_mode: civ5vp_core::InstallMode::Mods,
        extra_mods: Vec::new(),
        luajit: LuaJitEngine::Stock,
        menu_theme: civ5vp_core::MenuTheme::Stock,
        dll_source: civ5vp_core::DllSource::ShippedWhenCurrent,
        patch64: civ5vp_core::Patch64Choice::ThirtyTwoBit,
    });
    store.save(&settings).unwrap();

    let mut harness = harness_over(game.launch(&game.locations()));
    wait_for_combo_value(&mut harness, "Latest Release-5.2");
    assert!(
        harness
            .query_all_by_label_contains("development")
            .next()
            .is_none(),
        "no screen of this installer says \"development version\" any more"
    );
}

/// A remembered pick that names the newest Release reads as "Latest …", not as a bare tag.
///
/// The settings file records the tag "latest release" resolved to, which is the honest thing
/// to write down - but restoring it as a bare pick put one install on screen under two names:
/// `Release-5.2` in the closed combo, `Latest Release-5.2` in the list underneath it.
#[test]
fn the_newest_release_is_always_shown_as_the_latest_one() {
    let game = TempGame::new();
    let store = game.store();
    let mut settings = store.load().unwrap();
    settings.game_installation = Some(game.game_folder());
    settings.documents_folder = Some(game.documents_folder());
    settings.configuration = Some(civ5vp_core::InstallConfiguration {
        // The tag a previous run wrote down after picking "latest release".
        source: civ5vp_core::InstallationSource::UpstreamCache {
            version: civ5vp_core::Version::Release("Release-5.2".to_owned()),
        },
        flavor: civ5vp_core::Flavor::CommunityPatch,
        forty_three_civs: civ5vp_core::FortyThreeCivs::Disabled,
        build_configuration: civ5vp_core::BuildConfiguration::Release,
        install_mode: civ5vp_core::InstallMode::Mods,
        extra_mods: Vec::new(),
        luajit: LuaJitEngine::Stock,
        menu_theme: civ5vp_core::MenuTheme::Stock,
        dll_source: civ5vp_core::DllSource::ShippedWhenCurrent,
        patch64: civ5vp_core::Patch64Choice::ThirtyTwoBit,
    });
    store.save(&settings).unwrap();

    let mut harness = harness_over(game.launch(&game.locations()));
    wait_for_combo_value(&mut harness, "Latest Release-5.2");

    // And still exactly one row for it, which is the one the combo is naming.
    harness.get_by_label("Version").click();
    harness.step();
    assert_eq!(
        harness.query_all_by_label_contains("Release-5.2").count(),
        1,
        "the newest release must appear under one name only"
    );
    harness.step();
}

/// The picker offers official Releases only, until the unofficial toggle brings in the
/// changes around the two newest ones - truncated to fit, newest first - and a picked build
/// is remembered like any other Version.
#[test]
fn the_unofficial_toggle_lists_the_changes_since_the_newest_release() {
    use egui_kittest::kittest::NodeT as _;
    let game = TempGame::new();
    let mut harness = harness_over(game.launch(&game.locations()));
    wait_for_combo_value(&mut harness, "Latest Release-5.2");

    // Off by default - and "latest development version" is no longer an offer either.
    harness.get_by_label("Version").click_accesskit();
    harness.step();
    assert!(
        harness
            .query_all_by_label("Latest development version")
            .next()
            .is_none(),
        "development is not offered by default"
    );
    assert!(
        harness
            .query_all_by_label_contains("5.2.01")
            .next()
            .is_none(),
        "unofficial versions are not offered by default"
    );
    harness.get_by_label("Version").click_accesskit();
    harness.step();

    harness
        .get_by_label("Unofficial versions - every change since the release before last")
        .click_accesskit();
    harness.step();
    harness.get_by_label("Version").click_accesskit();
    for _ in 0..100 {
        harness.step();
        if harness
            .query_all_by_label_contains("5.2.01")
            .next()
            .is_some()
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }

    // The long commit message is truncated in the row, with an ellipsis.
    let row_label = harness
        .query_all_by_label_contains("5.2.02")
        .next()
        .expect("the second unofficial build is listed")
        .accesskit_node()
        .label()
        .unwrap_or_default();
    assert!(row_label.contains('…'), "got: {row_label}");
    assert!(
        row_label.chars().count() < 60,
        "the row must be truncated, got {} chars",
        row_label.chars().count()
    );

    // The list reaches back past the newest Release, not only forward from it: the changes
    // that *became* Release-5.2 are here too, under Release-5.1's numbers. Right after a
    // release the forward half is empty, and those are exactly the changes someone opening
    // this toggle is looking for.
    for label in ["5.1.01", "5.1.02"] {
        assert!(
            harness.query_all_by_label_contains(label).next().is_some(),
            "{label} - the changes between Release-5.1 and Release-5.2 - should be listed"
        );
    }
    // And Release-5.2 itself is not among them under a second name.
    assert!(
        harness
            .query_all_by_label_contains("5.1.03")
            .next()
            .is_none(),
        "the Release commit that ended that range is offered as a Release, not as a build"
    );

    harness.get_by_label_contains("5.2.01").click_accesskit();
    harness.step();
    harness.step();
    wait_for_combo_value(&mut harness, "5.2.01");

    // Remembered across a relaunch - and the toggle comes back on with it.
    let mut next = harness_over(game.launch(&game.nowhere()));
    wait_for_combo_value(&mut next, "5.2.01");
    assert!(is_ticked(
        &mut next,
        "Unofficial versions - every change since the release before last"
    ));
}

/// Step until the Version combo's selection reads `text`.
#[track_caller]
fn wait_for_combo_value(harness: &mut Harness<'_, InstallerApp>, text: &str) {
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while std::time::Instant::now() < deadline {
        harness.step();
        if harness
            .query_all_by_label("Version")
            .any(|node| node.value().unwrap_or_default().contains(text))
        {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!(
        "the Version combo never read {text:?}; visible: {:?}",
        visible_labels(harness)
    );
}

/// The storage panel's clear button empties the App Data Store -
/// and only the store; the game folders are not part of it.
#[test]
fn clear_stored_data_empties_the_app_data_store() {
    let game = TempGame::new();
    // The Storage panel sits at the very bottom; a player scrolls to it, but a test can
    // only click what is on screen - so this harness is simply tall enough.
    let mut harness = Harness::builder()
        .with_size(egui::Vec2::new(WINDOW[0], 1200.0))
        .build_ui_state(
            |ui, app: &mut InstallerApp| app.show(ui),
            game.launch(&game.locations()),
        );
    harness.step();
    let store_root = game.temp_path().join("app-data");
    assert!(
        std::fs::read_dir(&store_root).unwrap().count() > 0,
        "the launch remembered settings, so the store is not empty"
    );

    harness.get_by_label("More options").click_accesskit();
    harness.step();
    harness.step();
    harness.get_by_label("Storage").click_accesskit();
    harness.step();
    harness.get_by_label("Clear stored data").click_accesskit();
    harness.step();

    // Emptied of everything but the settings, which are not what the button clears: written
    // back at once, the player's Mod Groups with them (2026-12-11).
    let left: Vec<String> = std::fs::read_dir(&store_root)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(left, ["settings.txt"], "the store is emptied");
    assert!(
        game.game_folder().join("CivilizationV.exe").exists(),
        "the game is untouched"
    );
}

/// The Uninstall button returns an unmodded game - Claimed Folders gone,
/// everything else (the game itself, ModUserData) untouched.
#[test]
fn clicking_uninstall_restores_an_unmodded_game() {
    let game = TempGame::new();
    let mut harness = harness_over(game.launch(&game.locations()));
    harness.step();
    enter_dev_mode(&mut harness, &miniature_repo().display().to_string());
    click_install(&mut harness);
    wait_for_the_install_to_finish(&mut harness);
    assert!(game.mods_folder().join("(1) Community Patch").is_dir());

    harness.get_by_label("Uninstall").click_accesskit();
    wait_for_label(&mut harness, "back to how it was");

    assert!(
        !game.mods_folder().join("(1) Community Patch").exists(),
        "the Claimed Folders are removed"
    );
    assert!(
        game.game_folder().join("CivilizationV.exe").exists(),
        "the game itself is untouched"
    );
    assert!(
        game.documents_folder().join("ModUserData").exists(),
        "ModUserData survives an Uninstall"
    );
}

/// Every folder row offers `Open` beside `Browse`, and each one says which folder it is for.
///
/// The click cannot be asserted from here - it hands the folder to the machine's own file
/// manager and hears nothing back - so what this pins down is the offer: three rows, three
/// buttons, told apart by their accessible names. On screen all three read `Open`, which is
/// why the name is what a screen reader and this test both go by.
///
/// That a folder which is not there is never opened is covered where the decision is made,
/// in `reveal`'s own tests.
/// Both choices that overwrite a file the game owns are offered, and named so a player can
/// tell what each one touches. They sit together because they carry the same promise: your
/// original is saved and put back when the box is cleared.
#[test]
fn the_two_game_file_choices_are_both_offered() {
    let game = TempGame::new();
    let mut harness = harness_over(game.launch(&game.locations()));
    harness.step();

    for label in [civ5vp_installer::app::ORIGINAL_LUA, "Silence the main menu music"] {
        assert!(
            harness.query_by_label(label).is_some(),
            "{label} should be on the page; visible: {:?}",
            visible_labels(&mut harness),
        );
    }
}

/// Play goes through Steam unless the player unticks "Start the game through Steam" under More
/// options, and the choice is remembered (owner, 2026-12-09: the direct start loses Steam's
/// overlay, which multiplayer invites need).
#[test]
fn starting_through_steam_is_ticked_until_the_player_unticks_it() {
    let game = TempGame::new();
    let mut harness = harness_over(game.launch(&game.locations()));
    harness.step();
    let label = civ5vp_installer::app::START_THROUGH_STEAM;
    assert!(is_ticked(&mut harness, label), "ticked from the start");
    let remembered = || {
        fs::read_to_string(game.store().settings_file())
            .unwrap_or_default()
            .contains("start-directly = on")
    };

    harness.get_by_label(label).click_accesskit();
    settle(&mut harness);
    assert!(!is_ticked(&mut harness, label));
    assert!(remembered(), "the direct start is remembered");

    harness.get_by_label(label).click_accesskit();
    settle(&mut harness);
    assert!(is_ticked(&mut harness, label));
    assert!(!remembered());
}

#[test]
fn every_folder_row_offers_open_beside_browse() {
    let game = TempGame::new();
    let mut harness = harness_over(game.launch(&game.locations()));
    harness.step();

    for caption in [
        "Civilization V game folder",
        "Civilization 5 Documents folder",
    ] {
        for verb in ["Choose the", "Open the"] {
            let label = format!("{verb} {caption}");
            assert!(
                harness.query_by_label(&label).is_some(),
                "{label} should be on the page; visible: {:?}",
                visible_labels(&mut harness),
            );
        }
    }
}

/// The `Browse` button beside the game folder puts a file browser on screen.
///
/// Found by its accessible name, not by the `Browse` on its face: three rows carry the same
/// short label, and the name is what tells them apart for a screen reader too. What is
/// asserted afterwards is the browser's own furniture - the crate draws a `🗀 Home` shortcut
/// and a `Cancel` button, neither of which the installer's page has anywhere.
#[test]
fn browsing_for_the_game_folder_opens_a_file_browser() {
    let game = TempGame::new();
    let mut harness = harness_over(game.launch(&game.locations()));
    harness.step();

    assert!(
        harness.query_by_label_contains("Cancel").is_none(),
        "nothing should have been browsing before the click",
    );

    // Below the fold since the card grew its pyramid: pressed as a screen reader presses it.
    harness
        .get_by_label("Choose the Civilization V game folder")
        .click_accesskit();
    harness.step();
    harness.step();

    // Substrings, never exact labels: the browser's rows and shortcuts carry icon prefixes
    // and are truncated to their column.
    wait_for_label(&mut harness, "Cancel");
    assert!(
        harness.query_by_label_contains("Home").is_some(),
        "the browser should offer its Home shortcut; visible: {:?}",
        visible_labels(&mut harness),
    );
}

/// The browser opens where the Core's ladder says, and cancelling it leaves the box alone.
///
/// The detected game folder is already in the box, so this is the ladder's first rung: the
/// path that is there wins, and nothing is written back.
#[test]
fn cancelling_the_browser_leaves_the_folder_as_it_was() {
    let game = TempGame::new();
    let mut harness = harness_over(game.launch(&game.locations()));
    harness.step();

    // Pressed as a screen reader presses it: with More options open, the Documents row sits
    // below the fold of the design-minimum window.
    harness
        .get_by_label("Choose the Civilization 5 Documents folder")
        .click_accesskit();
    harness.step();
    harness.step();
    wait_for_label(&mut harness, "Cancel");

    // The button reads "🚫 Cancel" - icon prefixes are why nothing here matches exactly.
    harness.get_by_label_contains("Cancel").click();
    harness.step();
    harness.step();

    assert_eq!(
        field_value(&mut harness, "Civilization 5 Documents folder"),
        game.documents_folder().display().to_string(),
    );
    assert!(
        harness.query_by_label_contains("Cancel").is_none(),
        "the browser should have closed",
    );
}

/// A box holding a path that is not there - a folder moved since last launch, say - is
/// corrected the moment the browser opens, so a player who then cancels still comes away with
/// the folder detection found for them.
#[test]
fn browsing_from_a_path_that_is_gone_fills_in_what_detection_found() {
    let game = TempGame::new();
    let mut harness = harness_over(game.launch(&game.locations()));
    harness.step();

    let stale = game
        .temp_path()
        .join("moved away/Sid Meier's Civilization 5");
    set_text(
        &mut harness,
        "Civilization 5 Documents folder",
        &stale.display().to_string(),
    );
    harness.step();

    // Pressed as a screen reader presses it: with More options open, the Documents row sits
    // below the fold of the design-minimum window.
    harness
        .get_by_label("Choose the Civilization 5 Documents folder")
        .click_accesskit();
    harness.step();
    harness.step();

    assert_eq!(
        field_value(&mut harness, "Civilization 5 Documents folder"),
        game.documents_folder().display().to_string(),
    );
}

/// How many pixels may differ before a screen counts as changed.
///
/// Not a fudge factor - a measured gap. The baselines are rendered on whatever GPU the
/// machine has; CI renders on Mesa's software Vulkan. The two rasterise glyph edges slightly
/// differently: mostly by a step or two of colour, which the colour threshold in kittest.toml
/// absorbs, and now and then by an edge pixel landing on the other side of a stroke, which
/// differs by a lot rather than a little.
///
/// The sizes measured on this project:
///
///     renderer disagreement      1-2 px      GPU here against CI's lavapipe (2026-08-25;
///                                            2026-12-07: nothing over 8/255 in colour
///                                            beyond the digit below, in six pictures)
///     one digit changed          ~34 px      "Mods to download 8" to "9" (2026-12-07)
///     a one-word label change    266 px      `Browse` to `Choose`
///     a layout change         21,000+ px     one checkbox added to a panel
///
/// It was 32, and a mod added to the list changed a count in six pictures by a digit: under
/// 32 here, over it on CI - the release stopped on a difference no one had seen. Now the
/// colour threshold in kittest.toml (6) is above the renderers' noise, which then counts no
/// pixel at all, and 8 is a sixth of the 48 pixels one changed digit counts: a changed
/// number or word fails here as it does there.
const SNAPSHOT_PIXEL_SLACK: usize = 8;

/// Every screen has a baseline. Reviewed before committing - an updated baseline nobody
/// looked at proves nothing.
#[test]
fn every_screen_matches_its_baseline() {
    let options = egui_kittest::SnapshotOptions::new().max_failed_pixels(SNAPSHOT_PIXEL_SLACK);
    let mut results = SnapshotResults::new();
    for screen in Screen::ALL {
        // As a player first sees it: nothing unfolded but what the preview unfolds itself.
        let mut harness = Harness::builder()
            .with_size(egui::Vec2::from(WINDOW))
            .build_ui_state(
                |ui, app: &mut InstallerApp| app.show(ui),
                InstallerApp::preview(screen),
            );
        // The own-mods modpack's point is the mod list, which sits below the fold at the
        // design-minimum size: rendered tall enough to hold it.
        if screen == Screen::OwnModsModpack {
            harness.set_size(egui::vec2(WINDOW[0], 1540.0));
        }
        // So is "Report a bug", under the card and the mods.
        if matches!(screen, Screen::BugReportMade | Screen::BugReportTooLarge) {
            harness.set_size(egui::vec2(WINDOW[0], 1300.0));
        }
        harness.run();
        results.add(harness.try_snapshot_options(screen.file_stem(), &options));
    }
    results.unwrap();
}

/// The Details, unfolded under the bar: the run's steps on a plate of the card, with nothing
/// between them and the row that opens them (owner, 2026-12-01).
#[test]
fn the_details_open_under_the_bar() {
    let options = egui_kittest::SnapshotOptions::new().max_failed_pixels(SNAPSHOT_PIXEL_SLACK);
    let mut harness = Harness::builder()
        .with_size(egui::Vec2::from(WINDOW))
        .build_ui_state(
            |ui, app: &mut InstallerApp| app.show(ui),
            InstallerApp::preview(Screen::Installing),
        );
    harness.run();
    assert!(harness.query_by_label("Activity").is_none());
    harness.get_by_label("Details").click_accesskit();
    harness.run();
    harness.snapshot_options("installing-details", &options);
}

/// A checkout named once is pre-filled forever - even after the player switches back to the
/// GitHub source and relaunches, Dev mode opens with the remembered path in the field.
#[test]
fn the_dev_checkout_survives_a_switch_back_to_github_and_a_relaunch() {
    let game = TempGame::new();
    let mut harness = harness_over(game.launch(&game.locations()));
    harness.step();
    enter_dev_mode(&mut harness, &miniature_repo().display().to_string());

    // Back to GitHub - the configuration now stores the GitHub source, not the checkout.
    harness
        .get_by_label("Install from a Vox Populi checkout on this computer")
        .click_accesskit();
    harness.step();
    harness.step();

    // A fresh launch: Dev mode must open with the path still there.
    let mut next = harness_over(game.launch(&game.nowhere()));
    next.step();
    next.get_by_label("For mod developers").click_accesskit();
    next.step();
    next.step();
    next.get_by_label("Install from a Vox Populi checkout on this computer")
        .click_accesskit();
    next.step();
    assert_eq!(
        field_value(&mut next, "Vox Populi repository folder"),
        miniature_repo().display().to_string(),
    );
}

/// The first-run cost is on screen before the click, while the toolchain
/// would still have to be downloaded, and the sentence disappears the moment an install
/// has made it untrue.
///
/// It is not announced on the default screen, and that is the other half of the same
/// promise: the newest Release ships its own DLL, so nothing is compiled and nothing is
/// downloaded. Warning about 2.4 GB there would send a player away from the one path that
/// never costs it.
#[test]
fn the_first_run_cost_is_announced_until_the_toolchain_exists() {
    let game = TempGame::new();
    let mut harness = harness_over(game.launch(&game.locations()));
    harness.step();
    harness.step();
    assert!(
        harness
            .query_all_by_label_contains("The first install downloads about")
            .next()
            .is_none(),
        "a release install compiles nothing, so it must not announce a build-tools download"
    );

    enter_dev_mode(&mut harness, &miniature_repo().display().to_string());
    harness.step();
    assert!(
        harness
            .query_all_by_label_contains("The first install downloads about")
            .next()
            .is_some(),
        "building from a checkout needs the toolchain, so the cost must be announced"
    );

    pick_flavor(&mut harness, "Community Patch only");
    click_install(&mut harness);
    wait_for_the_install_to_finish(&mut harness);
    assert!(
        harness
            .query_all_by_label_contains("The first install downloads about")
            .next()
            .is_none(),
        "once the toolchain exists the warning must stop"
    );

    // And it stays gone on the next launch.
    let mut next = harness_over(game.launch(&game.nowhere()));
    next.step();
    assert!(
        next.query_all_by_label_contains("The first install downloads about")
            .next()
            .is_none()
    );
}

/// Ticking "Compile the DLL myself" on a Release brings the first-run cost back.
///
/// The box is the escape hatch from the Shipped DLL, and taking it means the Toolchain
/// Bootstrap is back in the price - so the sentence that warns about it has to return with
/// it, before the click rather than after.
#[test]
fn choosing_to_compile_a_release_announces_the_first_run_cost_again() {
    let game = TempGame::new();
    let mut harness = harness_over(game.launch(&game.locations()));
    harness.step();
    harness.step();

    harness
        .get_by_label("Compile the DLL myself")
        .click_accesskit();
    harness.step();

    assert!(
        harness
            .query_all_by_label_contains("The first install downloads about")
            .next()
            .is_some(),
        "compiling a release by choice still costs the build tools"
    );
}

// ── Play (ticket 25) ─────────────────────────────────────────────────────────────────────────

/// A launcher that records the start rather than making it, and says the game runs when told.
fn recording_launcher() -> (
    civ5vp_installer::app::GameLauncher,
    Arc<std::sync::atomic::AtomicUsize>,
    Arc<std::sync::atomic::AtomicBool>,
) {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    let starts = Arc::new(AtomicUsize::new(0));
    let running = Arc::new(AtomicBool::new(false));
    let launcher = civ5vp_installer::app::GameLauncher {
        is_running: {
            let running = Arc::clone(&running);
            Arc::new(move |_| running.load(Ordering::SeqCst))
        },
        start: {
            let starts = Arc::clone(&starts);
            Arc::new(move |_| {
                starts.fetch_add(1, Ordering::SeqCst);
                true
            })
        },
        watch_steam: Arc::new(|| Arc::new(|| None)),
        steam_running: Arc::new(|| false),
        close_steam: Arc::new(|| false),
        read_process: Arc::new(|_| None),
        force_close: Arc::new(|_, _| 0),
    };
    (launcher, starts, running)
}

fn plant_mod(game: &TempGame, folder: &str, id: &str, needs: Option<&str>) {
    let dependencies = needs.map_or_else(String::new, |need| {
        format!("<Dependencies><Mod id=\"{need}\" title=\"{need}\"/></Dependencies>")
    });
    fs::create_dir_all(game.mods_folder().join(folder)).unwrap();
    fs::write(
        game.mods_folder()
            .join(folder)
            .join(format!("{folder}.modinfo")),
        format!(
            "<Mod id=\"{id}\" version=\"3\"><Properties><Name>{folder}</Name>\
             <Teaser>What {folder} is for</Teaser>\
             <Description>It does [COLOR_GREEN]things[ENDCOLOR].[NEWLINE]Truly.</Description>\
             <Authors>Someone</Authors></Properties>{dependencies}</Mod>"
        ),
    )
    .unwrap();
}

/// The fake mods database's rows, as the placeholder writes them: `<id> <version> <enabled>`.
fn mods_database(game: &TempGame) -> String {
    fs::read_to_string(game.documents_folder().join("cache/Civ5ModsDatabase.db"))
        .unwrap_or_default()
}

const BASE: &str = "aaaaaaaa-0000-0000-0000-000000000001";
const ADDON: &str = "aaaaaaaa-0000-0000-0000-000000000002";

/// With the mods installed the button reads Play. Ticking a mod ticks what it needs; Play
/// writes the ticks and Vox Populi's into the game's mods database and asks for the game; the
/// picks are there at the next start.
#[test]
fn play_ticks_the_picked_mods_and_starts_the_game() {
    let game = TempGame::new();
    plant_mod(&game, "Base Mod", BASE, None);
    plant_mod(&game, "Addon Mod", ADDON, Some(BASE));
    let (launcher, starts, _) = recording_launcher();
    let mut harness = harness_over(game.launch(&game.locations()).with_game_launcher(launcher));
    enter_dev_mode(&mut harness, &miniature_repo().display().to_string());
    pick_flavor(&mut harness, "Community Patch only");
    click_install(&mut harness);
    wait_for_the_install_to_finish(&mut harness);
    wait_for_label(&mut harness, "Play");

    harness.get_by_label("Addon Mod").click_accesskit();
    harness.step();
    assert!(
        is_ticked(&mut harness, "Base Mod"),
        "a tick brings what it needs"
    );
    wait_for_exact_label(&mut harness, "Play");
    harness.get_by_label("Play").click_accesskit();
    harness.step();

    assert_eq!(starts.load(std::sync::atomic::Ordering::SeqCst), 1);
    let database = mods_database(&game);
    for id in [BASE, ADDON, "d1b6328c-ff44-4b0d-aad7-c657f83610cd"] {
        assert!(database.contains(&format!("{id} ")), "{database}");
    }
    wait_for_label(
        &mut harness,
        "Starting the game: 3 mods are ticked in the Mods menu.",
    );

    // Unticking what the other needs unticks both; the next start remembers.
    harness.get_by_label("Base Mod").click_accesskit();
    harness.step();
    let mut next = harness_over(game.launch(&game.locations()));
    next.step();
    assert!(!is_ticked(&mut next, "Base Mod"));
    assert!(!is_ticked(&mut next, "Addon Mod"));
}

/// With a copy of the game open, Steam refuses the start in a window of its own: Play comes
/// back and the page says why, rather than "Starting" for a game that never comes.
#[test]
fn play_comes_back_and_says_why_when_steam_refuses_the_start() {
    let game = TempGame::new();
    let (mut launcher, starts, _) = recording_launcher();
    launcher.watch_steam =
        Arc::new(|| Arc::new(|| Some(civ5vp_installer::steam_log::Refusal::AlreadyRunning)));
    let mut harness = harness_over(game.launch(&game.locations()).with_game_launcher(launcher));
    enter_dev_mode(&mut harness, &miniature_repo().display().to_string());
    pick_flavor(&mut harness, "Community Patch only");
    click_install(&mut harness);
    wait_for_the_install_to_finish(&mut harness);
    wait_for_exact_label(&mut harness, "Play");
    harness.get_by_label("Play").click_accesskit();
    harness.step();
    assert_eq!(starts.load(std::sync::atomic::Ordering::SeqCst), 1);

    wait_for_label(&mut harness, "Steam says Civilization V is already running");
    wait_for_exact_label(&mut harness, "Play");
    harness.get_by_label("Play").click_accesskit();
    harness.step();
    assert_eq!(starts.load(std::sync::atomic::Ordering::SeqCst), 2, "Play works again");
}

/// The Install button waits for the newest release to be looked up, and the lookup is the
/// page's, not the Version picker's: the picker is inside More options, which a player need
/// never open. Kept folded, the button still comes on.
#[test]
fn install_comes_on_without_more_options_ever_opened() {
    use egui_kittest::kittest::NodeT as _;
    let game = TempGame::new();
    // Not `harness_over`, which unfolds More options as most tests need it.
    let mut harness = Harness::builder()
        .with_size(egui::Vec2::from(WINDOW))
        .build_ui_state(
            |ui, app: &mut InstallerApp| app.show(ui),
            game.launch(&game.locations()),
        );
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        harness.step();
        let on = harness
            .query_by_label("Install Vox Populi")
            .is_some_and(|button| !button.accesskit_node().is_disabled());
        if on {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "Install never came on; visible: {:?}",
            visible_labels(&mut harness)
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Nothing is installed or taken out under a running game: it holds the files an install
/// replaces (on Windows a loaded DLL cannot be removed, and the install stops halfway), and
/// the databases the install clears. A developer's own checkout is the exception the spec
/// keeps (story 32): redeploying Lua and SQL into a running game is what it is for - through
/// the Mods menu, not as a modpack.
#[test]
fn a_running_game_holds_install_and_uninstall_back_except_from_a_checkout() {
    use egui_kittest::kittest::NodeT as _;
    let game = TempGame::new();
    let (launcher, _, running) = recording_launcher();
    running.store(true, std::sync::atomic::Ordering::SeqCst);
    let mut harness = harness_over(game.launch(&game.locations()).with_game_launcher(launcher));
    wait_for_label(&mut harness, "The game is running.");
    for label in ["Install Vox Populi", "Install again", "Uninstall"] {
        assert!(
            harness.get_by_label(label).accesskit_node().is_disabled(),
            "{label} waits for the game to close"
        );
    }
    harness.get_by_label("Install Vox Populi").click_accesskit();
    harness.step();
    harness.step();
    assert!(
        !game.mods_folder().join("(1) Community Patch").exists(),
        "nothing was installed under the running game"
    );

    enter_dev_mode(&mut harness, &miniature_repo().display().to_string());
    harness.step();
    assert!(
        !harness
            .get_by_label("Install from the checkout")
            .accesskit_node()
            .is_disabled(),
        "a checkout may be redeployed into a running game"
    );

    // But not as a modpack (owner, 2026-12-06): the running game holds the pack's DLL.
    harness.get_by_label(MODPACK).click_accesskit();
    harness.step();
    harness.step();
    assert!(
        harness
            .get_by_label("Build the modpack")
            .accesskit_node()
            .is_disabled(),
        "a modpack waits for the game to close, from a checkout too"
    );
    wait_for_label(
        &mut harness,
        "Close the game first: it is using the files this changes.",
    );
}

/// A pack takes a MODS folder whole. A folder holding two of the player's mods goes in only
/// with both ticked: ticking one alone says so under it, and does not bake the other in
/// behind the player's back.
#[test]
fn a_pack_does_not_take_a_folder_mate_the_player_left_out() {
    let game = TempGame::new();
    for (name, id) in [("First Mod", BASE), ("Second Mod", ADDON)] {
        let folder = game.mods_folder().join("Collection").join(name);
        fs::create_dir_all(&folder).unwrap();
        fs::write(
            folder.join(format!("{name}.modinfo")),
            format!(
                "<Mod id=\"{id}\" version=\"1\"><Properties><Name>{name}</Name></Properties>\
                 <Actions><OnModActivated><UpdateDatabase>Data.sql</UpdateDatabase>\
                 </OnModActivated></Actions></Mod>"
            ),
        )
        .unwrap();
        fs::write(folder.join("Data.sql"), "-- fixture").unwrap();
    }
    let mut harness = harness_over(game.launch(&game.locations()));
    harness.get_by_label(MODPACK).click_accesskit();
    harness.step();
    wait_for_label(&mut harness, "First Mod");

    harness.get_by_label("First Mod").click_accesskit();
    harness.step();
    wait_for_label(&mut harness, "also holds Second Mod");
    assert!(
        !is_ticked(&mut harness, "First Mod"),
        "shown as what it is for this pack: not in it"
    );

    harness.get_by_label("Second Mod").click_accesskit();
    harness.step();
    harness.step();
    assert!(
        harness.query_by_label_contains("also holds").is_none(),
        "with both ticked the folder goes in whole: {:?}",
        visible_labels(&mut harness)
    );
    assert!(is_ticked(&mut harness, "First Mod"));
    assert!(is_ticked(&mut harness, "Second Mod"));
}

/// A modpack in the game's DLC folder that the installer did not build loads under whatever
/// is installed: the card says it is there, by name. It is not the installer's to remove.
#[test]
fn another_modpack_in_the_dlc_folder_is_said_on_the_card() {
    let game = TempGame::new();
    let pack = game.game_folder().join("Assets/DLC/Vox Velox");
    fs::create_dir_all(&pack).unwrap();
    fs::write(pack.join("CvGameCore_Expansion2.dll"), "another project's").unwrap();
    let mut harness = harness_over(game.launch(&game.locations()));
    wait_for_label(
        &mut harness,
        "Another modpack is in the DLC folder: \"Vox Velox\".",
    );
    assert!(harness.query_by_label("Show the DLC folder").is_some());
    assert!(pack.join("CvGameCore_Expansion2.dll").exists());
    harness.run();
    let options = egui_kittest::SnapshotOptions::new().max_failed_pixels(SNAPSHOT_PIXEL_SLACK);
    harness.snapshot_options("other_pack", &options);
}

/// A ticked mod whose copy of a Vox Populi file breaks new games is said under the main button
/// before the player plays (a player's report, 2026-12-25: maps with nobody on them), and
/// unticked from there. Read against what is in MODS when nothing is downloaded.
#[test]
fn a_mod_that_breaks_vox_populi_is_said_and_unticked_from_the_notice() {
    let game = TempGame::new();
    let community_patch = game.mods_folder().join("(1) Community Patch");
    fs::create_dir_all(&community_patch).unwrap();
    for (file, lua) in [
        ("MapGenerator.lua", "include('MapmakerUtilities')"),
        (
            "MapmakerUtilities.lua",
            "function Shuffle(t) return t end\n\
             function GetShuffledCopyOfTable(t) return Shuffle(t) end",
        ),
    ] {
        fs::write(community_patch.join(file), lua).unwrap();
    }
    plant_mod(&game, "Old Maps", BASE, None);
    fs::write(
        game.mods_folder().join("Old Maps/MapGenerator.lua"),
        "include('MapmakerUtilities')\nfunction Shuffle(t) t[1] = t[2] end",
    )
    .unwrap();

    const WARNING: &str = "\"Old Maps\" breaks Vox Populi: it replaces Vox Populi's MapGenerator.lua";
    let mut harness = harness_over(game.launch(&game.locations()));
    wait_for_label(&mut harness, "Old Maps");
    assert!(
        harness.query_all_by_label_contains(WARNING).next().is_none(),
        "not ticked, it breaks nothing"
    );

    harness.get_by_label("Old Maps").click_accesskit();
    wait_for_label(&mut harness, WARNING);
    assert!(is_ticked(&mut harness, "Old Maps"));
    harness.run();
    let options = egui_kittest::SnapshotOptions::new().max_failed_pixels(SNAPSHOT_PIXEL_SLACK);
    harness.snapshot_options("mod_that_breaks_vox_populi", &options);

    harness.get_by_label("Untick Old Maps").click_accesskit();
    harness.step();
    harness.run();
    assert!(!is_ticked(&mut harness, "Old Maps"));
    assert!(harness.query_all_by_label_contains(WARNING).next().is_none());
}

/// A new player reads once what the installer is and what it changes: the notice heads the
/// page until its OK, takes nothing else off the page, and is not shown again.
#[test]
fn the_first_run_notice_is_read_once() {
    let game = TempGame::new();
    let mut harness = harness_over(game.first_launch(&game.locations()));
    assert!(harness.query_by_label("Before you start").is_some());
    assert!(
        harness
            .query_by_label_contains("not made or endorsed by Firaxis Games or 2K")
            .is_some()
    );
    assert!(harness.query_by_label_contains("without warranty").is_some());
    // The page is all there under it.
    assert!(harness.query_by_label(FLAVORS[0]).is_some());
    assert!(harness.query_by_label("About and licences").is_some());

    harness.get_by_label("OK, now go away").click_accesskit();
    harness.step();
    harness.step();
    assert!(harness.query_by_label("Before you start").is_none());
    assert!(game.store().load().is_ok_and(|settings| settings.notice_read));

    let mut again = harness_over(game.first_launch(&game.locations()));
    again.step();
    assert!(again.query_by_label("Before you start").is_none());
}

/// An install that compiles downloads build tools, Microsoft's among them under Microsoft's
/// terms: it is asked about once, before anything is fetched. No leaves everything as it
/// was; yes is remembered and starts the install.
#[test]
fn build_tools_are_asked_about_before_their_first_download() {
    let game = TempGame::new();
    // The notice read, the tools never agreed to.
    game.store()
        .save(&civ5vp_core::Settings {
            notice_read: true,
            ..Default::default()
        })
        .expect("the store takes settings");
    let mut harness = harness_over(game.first_launch(&game.locations()));
    enter_dev_mode(&mut harness, &miniature_repo().display().to_string());
    pick_flavor(&mut harness, "Community Patch only");

    click_install(&mut harness);
    harness.step();
    harness.step();
    assert!(
        harness
            .query_by_label_contains("the licence terms of Microsoft")
            .is_some()
    );
    assert!(!game.mods_folder().join("(1) Community Patch").exists());

    harness.get_by_label("Not now").click_accesskit();
    harness.step();
    harness.step();
    assert!(harness.query_by_label("Not now").is_none());
    assert!(!game.mods_folder().join("(1) Community Patch").exists());
    assert!(game.store().load().is_ok_and(|settings| !settings.build_tools_agreed));

    click_install(&mut harness);
    harness.step();
    harness.step();
    harness
        .get_by_label("Download the tools and install")
        .click_accesskit();
    harness.step();
    wait_for_the_install_to_finish(&mut harness);
    assert!(game.mods_folder().join("(1) Community Patch").exists());
    assert!(game.store().load().is_ok_and(|settings| settings.build_tools_agreed));
    assert!(harness.query_by_label("Not now").is_none());
}

/// An install that compiles nothing asks nothing: a player taking the release as it comes
/// never meets the question.
#[test]
fn an_install_that_downloads_no_build_tools_asks_nothing() {
    let game = TempGame::new();
    game.store()
        .save(&civ5vp_core::Settings {
            notice_read: true,
            ..Default::default()
        })
        .expect("the store takes settings");
    let mut harness = harness_over(game.first_launch(&game.locations()));
    pick_flavor(&mut harness, "Neither - only other mods, as a modpack");
    harness.step();
    assert!(
        harness
            .query_by_label_contains("the licence terms of Microsoft")
            .is_none()
    );
}

/// "About and licences" at the foot of the page: the version, the installer's licence, what
/// it installs and under what, and the licences of the libraries it is built from.
#[test]
fn about_says_the_licences() {
    let game = TempGame::new();
    let mut harness = harness_over(game.launch(&game.locations()));
    harness.get_by_label("About and licences").click_accesskit();
    settle(&mut harness);
    assert!(
        harness
            .query_by_label_contains(concat!("Vox Populi Launcher v", env!("CARGO_PKG_VERSION")))
            .is_some()
    );
    assert!(harness.query_by_label_contains("under the Apache-2.0 licence").is_some());
    assert!(harness.query_by_label_contains("GPL-3.0-or-later").is_some());
    assert!(harness.query_by_label_contains("SIL Open Font License").is_some());
    assert!(harness.query_by_label_contains("LuaJIT is MIT, by Mike Pall").is_some());
    assert!(harness.query_by_label_contains("maths functions from musl").is_some());
    // A launcher built by the release carries the LuaJIT engine, and shows its licence whole,
    // and musl's, whose maths functions are in it.
    if civ5vp_toolchain::luajit::released::available() {
        harness.get_by_label("Licences of LuaJIT and musl").click_accesskit();
        settle(&mut harness);
        assert!(harness.query_by_label_contains("Permission is hereby granted").is_some());
        assert!(harness.query_by_label_contains("Rich Felker").is_some());
    } else {
        assert!(harness.query_by_label("Licences of LuaJIT and musl").is_none());
    }

    harness
        .get_by_label("Library licences")
        .click_accesskit();
    settle(&mut harness);
    assert!(
        harness
            .query_by_label_contains("THE LIBRARIES THE INSTALLER IS BUILT FROM")
            .is_some()
    );
}

/// The libraries' licences stand as tall as the window lets them: a taller window shows more
/// of their lines at once, and gives their scroll bar more length to move through them.
#[test]
fn the_libraries_licences_are_as_tall_as_the_window() {
    // Lines of the libraries' list, "name version - licence": its first lines are all such.
    // "About and licences" has a few lines with a dash of their own, the same few at any size.
    fn lines_shown(height: f32) -> usize {
        let game = TempGame::new();
        let mut harness = Harness::builder()
            .with_size(egui::vec2(WINDOW[0], height))
            .build_ui_state(
                |ui, app: &mut InstallerApp| app.show(ui),
                game.launch(&game.locations()),
            );
        settle(&mut harness);
        harness.get_by_label("About and licences").click_accesskit();
        settle(&mut harness);
        harness
            .get_by_label("Library licences")
            .click_accesskit();
        settle(&mut harness);
        harness.query_all_by_label_contains(" - ").count()
    }
    let short = lines_shown(700.0);
    let tall = lines_shown(1400.0);
    assert!(short >= 10, "{short} lines in a 700-point window");
    // 700 points more window is 29 lines more of this type.
    assert!(tall >= short + 25, "{tall} lines in a 1400-point window, {short} in a 700-point one");
}

/// The installer puts itself in the player's app menu when asked, from a copy it keeps, and
/// takes itself out again. The button says, on hover, that the downloaded file can go - once
/// the new entry has been seen to work.
#[test]
fn the_installer_adds_itself_to_the_menu_and_takes_itself_out() {
    let game = TempGame::new();
    let downloaded = game.temp_path().join("Downloads/civ5vp-installer");
    fs::create_dir_all(downloaded.parent().unwrap()).unwrap();
    fs::write(&downloaded, "the installer").unwrap();
    let places = civ5vp_core::MenuPlaces::desktop(
        game.store().root().join("app"),
        &game.temp_path().join("share/applications"),
    );
    let mut harness = harness_over(
        game.launch(&game.locations())
            .with_menu_entry(places.clone(), downloaded.clone()),
    );
    assert_eq!(places.state(), civ5vp_core::MenuEntryState::Absent);

    harness.get_by_label("Add to the app menu").scroll_to_me();
    harness.run();
    harness.get_by_label("Add to the app menu").hover();
    harness.run();
    assert!(
        harness
            .query_by_label_contains("Open it from there once to check that it works; then you can delete the file you downloaded.")
            .is_some()
    );

    harness.get_by_label("Add to the app menu").click_accesskit();
    harness.step();
    harness.step();
    assert_eq!(places.state(), civ5vp_core::MenuEntryState::Present);
    assert_eq!(fs::read_to_string(places.kept_copy()).unwrap(), "the installer");
    // Under the button, and in the activity list.
    assert!(
        harness
            .query_all_by_label_contains("The installer is in the app menu now. Open it from there once")
            .next()
            .is_some()
    );
    assert!(harness.query_by_label("Add to the app menu").is_none());

    harness
        .get_by_label("Remove from the app menu")
        .click_accesskit();
    harness.step();
    harness.step();
    assert_eq!(places.state(), civ5vp_core::MenuEntryState::Absent);
    assert!(!places.kept_folder.exists());
    assert!(downloaded.is_file());
    assert!(harness.query_by_label("Add to the app menu").is_some());
}

/// A new player is offered the menu entry under the first-run notice, and a page that has
/// no menu to add to offers nothing.
#[test]
fn the_first_run_notice_offers_the_menu_entry() {
    let game = TempGame::new();
    let places = civ5vp_core::MenuPlaces::desktop(
        game.store().root().join("app"),
        &game.temp_path().join("share/applications"),
    );
    let harness = harness_over(
        game.first_launch(&game.locations())
            .with_menu_entry(places, game.temp_path().join("civ5vp-installer")),
    );
    assert!(harness.query_by_label_contains("To find the installer again later").is_some());
    // In the notice and under More options.
    assert_eq!(harness.query_all_by_label("Add to the app menu").count(), 2);

    let mut without = harness_over(game.first_launch(&game.locations()));
    without.step();
    assert!(without.query_by_label("Add to the app menu").is_none());
    assert!(without.query_by_label_contains("To find the installer again later").is_none());
}

/// "Nah" beside the notice's offer puts the offer away - not the notice - and adds nothing;
/// it is remembered, and the button under More options stays for a change of mind.
#[test]
fn nah_puts_the_menu_offer_away_and_adds_nothing() {
    let game = TempGame::new();
    let places = || {
        civ5vp_core::MenuPlaces::desktop(
            game.store().root().join("app"),
            &game.temp_path().join("share/applications"),
        )
    };
    let running = game.temp_path().join("civ5vp-installer");
    let mut harness = harness_over(
        game.first_launch(&game.locations())
            .with_menu_entry(places(), running.clone()),
    );
    // The one that adds it is the default, so it stands left of the no.
    let add = harness
        .query_all_by_label("Add to the app menu")
        .map(|node| node.rect())
        .min_by(|a, b| a.top().total_cmp(&b.top()))
        .unwrap();
    let nah = harness.get_by_label("Nah").rect();
    assert!(add.right() <= nah.left(), "{add:?} {nah:?}");
    assert!((add.center().y - nah.center().y).abs() < 1.0);

    harness.get_by_label("Nah").click_accesskit();
    harness.step();
    harness.step();
    assert!(harness.query_by_label("Nah").is_none());
    assert!(harness.query_by_label_contains("To find the installer again later").is_none());
    assert!(harness.query_by_label("Before you start").is_some(), "the notice stays");
    assert_eq!(harness.query_all_by_label("Add to the app menu").count(), 1, "More options'");
    assert_eq!(places().state(), civ5vp_core::MenuEntryState::Absent);
    assert!(!game.store().root().join("app").exists());
    assert!(
        game.store()
            .load()
            .is_ok_and(|settings| settings.menu_offer_declined && !settings.notice_read)
    );

    let mut again = harness_over(
        game.first_launch(&game.locations())
            .with_menu_entry(places(), running),
    );
    again.step();
    assert!(again.query_by_label("Before you start").is_some());
    assert!(again.query_by_label("Nah").is_none());
    assert!(again.query_by_label_contains("To find the installer again later").is_none());
}

/// The main button is round, and round to the pointer: a click in a corner of the square it
/// stands in is not a click on it, and one on its face is.
#[test]
fn the_round_button_is_round_to_the_pointer() {
    let game = TempGame::new();
    let (launcher, starts, _) = recording_launcher();
    let mut harness = harness_over(game.launch(&game.locations()).with_game_launcher(launcher));
    enter_dev_mode(&mut harness, &miniature_repo().display().to_string());
    pick_flavor(&mut harness, "Community Patch only");
    click_install(&mut harness);
    wait_for_the_install_to_finish(&mut harness);
    wait_for_exact_label(&mut harness, "Play");
    harness.get_by_label("Play").scroll_to_me();
    harness.run();

    let square = harness.get_by_label("Play").rect();
    let click_at = |harness: &mut Harness<'_, InstallerApp>, at: egui::Pos2| {
        harness.event(egui::Event::PointerMoved(at));
        harness.step();
        for pressed in [true, false] {
            harness.event(egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
            harness.step();
        }
        harness.step();
    };
    click_at(&mut harness, square.left_top() + egui::vec2(8.0, 8.0));
    assert_eq!(
        starts.load(std::sync::atomic::Ordering::SeqCst),
        0,
        "a corner of its square is not the button"
    );
    click_at(&mut harness, square.center());
    assert_eq!(starts.load(std::sync::atomic::Ordering::SeqCst), 1);
}

/// Play starts the game once. From the click the button is off, though the game takes its
/// seconds to show as running: Steam takes a second start in that time as a second copy and
/// says the game is already running. It comes back when the game has run and closed.
#[test]
fn play_is_off_from_the_click_until_the_game_has_closed() {
    use egui_kittest::kittest::NodeT as _;
    use std::sync::atomic::Ordering;
    let game = TempGame::new();
    let (launcher, starts, running) = recording_launcher();
    let mut harness = harness_over(game.launch(&game.locations()).with_game_launcher(launcher));
    enter_dev_mode(&mut harness, &miniature_repo().display().to_string());
    pick_flavor(&mut harness, "Community Patch only");
    click_install(&mut harness);
    wait_for_the_install_to_finish(&mut harness);
    wait_for_exact_label(&mut harness, "Play");

    harness.get_by_label("Play").click_accesskit();
    harness.step();
    harness.step();
    assert_eq!(starts.load(Ordering::SeqCst), 1);
    // Not seen running yet, and already off, saying so on the button (owner, 2026-12-05).
    assert!(
        harness.get_by_label("Starting…").accesskit_node().is_disabled(),
        "Play is off while the game starts"
    );
    harness.get_by_label("Starting…").click_accesskit();
    harness.step();
    harness.step();
    assert_eq!(starts.load(Ordering::SeqCst), 1, "a second click starts nothing");

    running.store(true, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(2100));
    wait_for_label(&mut harness, "The game is running.");
    assert!(harness.get_by_label("Playing").accesskit_node().is_disabled());

    running.store(false, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(2100));
    harness.step();
    harness.step();
    assert!(
        !harness.get_by_label("Play").accesskit_node().is_disabled(),
        "Play is back once the game has closed"
    );
    harness.get_by_label("Play").click_accesskit();
    harness.step();
    harness.step();
    assert_eq!(starts.load(Ordering::SeqCst), 2);
}

/// The pointer over one of the player's mods says what its `.modinfo` says of it, as the game's
/// Mods menu does beside its list: its line, its description with the game's markup laid out,
/// who made it, and the mods it names.
#[test]
fn hovering_a_mod_shows_what_its_modinfo_says() {
    let game = TempGame::new();
    plant_mod(&game, "Base Mod", BASE, None);
    plant_mod(&game, "Addon Mod", ADDON, Some(BASE));
    let mut harness = harness_over(game.launch(&game.locations()));
    wait_for_label(&mut harness, "Addon Mod");

    let addon = harness.get_by_label("Addon Mod").rect();
    harness.hover_at(addon.center());
    harness.step();
    for said in [
        "What Addon Mod is for",
        "It does things.",
        "By: Someone",
        "Needs: aaaaaaaa-0000-0000-0000-000000000001",
    ] {
        assert!(
            harness.query_by_label_contains(said).is_some(),
            "the tooltip says {said:?}; visible: {:?}",
            visible_labels(&mut harness)
        );
    }
    harness.run();
    let options = egui_kittest::SnapshotOptions::new().max_failed_pixels(SNAPSHOT_PIXEL_SLACK);
    harness.snapshot_options("mod_tooltip", &options);
}

const SOLO: &str = "aaaaaaaa-0000-0000-0000-000000000009";

/// Both ways: what the player ticks and unticks in the game's own Mods menu is ticked and
/// unticked here once the game closes. A cleared cache, which leaves the game nothing ticked,
/// unticks nothing here.
#[test]
fn the_games_mods_menu_changes_come_back_when_it_closes() {
    let game = TempGame::new();
    plant_mod(&game, "Base Mod", BASE, None);
    plant_mod(&game, "Solo Mod", SOLO, None);
    let (launcher, _, running) = recording_launcher();
    let mut harness = harness_over(game.launch(&game.locations()).with_game_launcher(launcher));
    enter_dev_mode(&mut harness, &miniature_repo().display().to_string());
    pick_flavor(&mut harness, "Community Patch only");
    click_install(&mut harness);
    wait_for_the_install_to_finish(&mut harness);
    wait_for_label(&mut harness, "Play");
    harness.get_by_label("Base Mod").click_accesskit();
    harness.step();
    wait_for_exact_label(&mut harness, "Play");
    harness.get_by_label("Play").click_accesskit();
    harness.step();
    running.store(true, std::sync::atomic::Ordering::SeqCst);
    // The launcher is looked at every two seconds.
    std::thread::sleep(Duration::from_millis(2100));
    wait_for_label(&mut harness, "The game is running.");

    // In the game: Base Mod unticked, Solo Mod ticked, saved in place.
    let database = game.documents_folder().join("cache/Civ5ModsDatabase.db");
    let text = fs::read_to_string(&database).unwrap();
    let unticked: String = text
        .lines()
        .map(|line| {
            let mut fields: Vec<&str> = line.split(' ').collect();
            if fields.first() == Some(&BASE) {
                fields[2] = "0";
            }
            format!("{}\n", fields.join(" "))
        })
        .collect();
    fs::write(&database, format!("{unticked}{SOLO} 3 1\n")).unwrap();
    running.store(false, std::sync::atomic::Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(2100));
    wait_for_label(
        &mut harness,
        "The same mods are now ticked under 'Other mods' and in the Mods menu.",
    );
    assert!(!is_ticked(&mut harness, "Base Mod"));
    assert!(is_ticked(&mut harness, "Solo Mod"));

    // A cleared cache, and the game's fresh database with nothing ticked: the picks stand.
    fs::remove_file(&database).unwrap();
    fs::write(&database, format!("{BASE} 3 0\n{SOLO} 3 0\n")).unwrap();
    let mut next = harness_over(game.launch(&game.locations()));
    next.step();
    next.step();
    assert!(is_ticked(&mut next, "Solo Mod"));
    assert!(!is_ticked(&mut next, "Base Mod"));
}

/// The installer need not be open to follow the game: a mod unticked in the game's Mods menu
/// while the installer was closed - the game started from Steam - is unticked here at the next
/// start, and one ticked there is ticked here.
#[test]
fn what_changed_in_the_game_while_the_installer_was_closed_is_taken_at_the_next_start() {
    let game = TempGame::new();
    plant_mod(&game, "Base Mod", BASE, None);
    plant_mod(&game, "Solo Mod", SOLO, None);
    {
        let (launcher, _, _) = recording_launcher();
        let mut harness =
            harness_over(game.launch(&game.locations()).with_game_launcher(launcher));
        enter_dev_mode(&mut harness, &miniature_repo().display().to_string());
        pick_flavor(&mut harness, "Community Patch only");
        click_install(&mut harness);
        wait_for_the_install_to_finish(&mut harness);
        wait_for_label(&mut harness, "Play");
        harness.get_by_label("Base Mod").click_accesskit();
        harness.step();
        wait_for_exact_label(&mut harness, "Play");
        harness.get_by_label("Play").click_accesskit();
        harness.step();
        // The installer is closed here, the game still to be played.
    }

    // In the game: Base Mod unticked, Solo Mod ticked, saved in place. The Community Patch
    // stays ticked, as a player leaves it.
    let database = game.documents_folder().join("cache/Civ5ModsDatabase.db");
    let text = fs::read_to_string(&database).unwrap();
    assert!(text.lines().any(|line| line.starts_with(BASE) && line.ends_with(" 1")), "{text}");
    let unticked: String = text
        .lines()
        .map(|line| {
            let mut fields: Vec<&str> = line.split(' ').collect();
            if fields.first() == Some(&BASE) {
                fields[2] = "0";
            }
            format!("{}\n", fields.join(" "))
        })
        .collect();
    fs::write(&database, format!("{unticked}{SOLO} 3 1\n")).unwrap();

    let (launcher, _, _) = recording_launcher();
    let mut next = harness_over(game.launch(&game.locations()).with_game_launcher(launcher));
    wait_for_label(
        &mut next,
        "The same mods are now ticked under 'Other mods' and in the Mods menu.",
    );
    assert!(!is_ticked(&mut next, "Base Mod"));
    assert!(is_ticked(&mut next, "Solo Mod"));
}

/// The fake mods database, with its time of writing.
fn database_and_time(database: &Path) -> (String, std::time::SystemTime) {
    (
        fs::read_to_string(database).unwrap(),
        fs::metadata(database).unwrap().modified().unwrap(),
    )
}

/// Outside Play the ticked mods are put in the order the game loads them, so that a game
/// started from Steam loads them so too (ADR-0019): never while the game runs - it holds the
/// database and writes it back - and once as it closes; a database already in that order is
/// not written. The placeholder orders the fake rows by mod ID. A failure is said under Play,
/// in red, with what to do: the ticks taken in at the same close do not write over it.
#[test]
fn the_ticked_mods_are_put_in_order_when_the_game_closes() {
    use std::sync::atomic::Ordering;
    let game = TempGame::new();
    plant_mod(&game, "Base Mod", BASE, None);
    plant_mod(&game, "Solo Mod", SOLO, None);
    let (launcher, _, running) = recording_launcher();
    let mut harness = harness_over(game.launch(&game.locations()).with_game_launcher(launcher));
    enter_dev_mode(&mut harness, &miniature_repo().display().to_string());
    pick_flavor(&mut harness, "Community Patch only");
    click_install(&mut harness);
    wait_for_the_install_to_finish(&mut harness);
    wait_for_exact_label(&mut harness, "Play");
    let database = game.documents_folder().join("cache/Civ5ModsDatabase.db");
    // The Community Patch, ticked by the install.
    let community_patch = mods_database(&game);
    assert!(community_patch.starts_with("d1b6328c-"), "{community_patch}");

    // In the game: Solo Mod ticked after it, out of the order of their IDs.
    running.store(true, Ordering::SeqCst);
    // The launcher is looked at every two seconds.
    std::thread::sleep(Duration::from_millis(2100));
    wait_for_label(&mut harness, "The game is running.");
    fs::write(&database, format!("{community_patch}{SOLO} 3 1\n")).unwrap();
    let written = database_and_time(&database);
    std::thread::sleep(Duration::from_millis(2100));
    settle(&mut harness);
    assert_eq!(database_and_time(&database), written, "not while the game runs");

    running.store(false, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(2100));
    wait_for_exact_label(&mut harness, "Play");
    assert_eq!(mods_database(&game), format!("{SOLO} 3 1\n{community_patch}"));

    // Already in order: not written at the next close.
    fs::File::options()
        .write(true)
        .open(&database)
        .unwrap()
        .set_modified(std::time::SystemTime::now() - Duration::from_secs(3600))
        .unwrap();
    let in_order = database_and_time(&database);
    running.store(true, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(2100));
    wait_for_label(&mut harness, "The game is running.");
    running.store(false, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(2100));
    wait_for_exact_label(&mut harness, "Play");
    settle(&mut harness);
    assert_eq!(database_and_time(&database), in_order);

    // Base Mod ticked in the game too, and the rows out of order in a file that cannot be
    // written: the ticks are taken in, and the failure to order them stays said under Play.
    running.store(true, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(2100));
    wait_for_label(&mut harness, "The game is running.");
    fs::write(&database, format!("{community_patch}{SOLO} 3 1\n{BASE} 3 1\n")).unwrap();
    let mut permissions = fs::metadata(&database).unwrap().permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&database, permissions.clone()).unwrap();
    running.store(false, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(2100));
    let said = "Could not put the mods ticked in the Mods menu in the order the game loads them. \
                Press Play to start the game: Play puts them in that order first.";
    wait_for_label(&mut harness, said);
    assert!(is_ticked(&mut harness, "Base Mod"));
    assert!(is_ticked(&mut harness, "Solo Mod"));

    // Writable again: the next close puts them in order, and the failure is no longer said.
    #[expect(
        clippy::permissions_set_readonly_false,
        reason = "a test file in a temporary folder, made read-only above"
    )]
    permissions.set_readonly(false);
    fs::set_permissions(&database, permissions).unwrap();
    running.store(true, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(2100));
    wait_for_label(&mut harness, "The game is running.");
    running.store(false, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(2100));
    wait_for_exact_label(&mut harness, "Play");
    settle(&mut harness);
    assert_eq!(mods_database(&game), format!("{BASE} 3 1\n{SOLO} 3 1\n{community_patch}"));
    assert!(harness.query_all_by_label_contains(said).next().is_none());
}

/// A game started with what is installed, from the quieter button, is the main button's too
/// while it is on: the main button reads Starting…, off, in place of what it offered, and offers
/// that again once the game has closed.
#[test]
fn a_game_started_with_what_is_installed_is_the_main_buttons_too() {
    use egui_kittest::kittest::NodeT as _;
    use std::sync::atomic::Ordering;
    let game = TempGame::new();
    let (launcher, starts, running) = recording_launcher();
    let mut harness = harness_over(game.launch(&game.locations()).with_game_launcher(launcher));
    enter_dev_mode(&mut harness, &miniature_repo().display().to_string());
    pick_flavor(&mut harness, "Community Patch only");
    click_install(&mut harness);
    wait_for_the_install_to_finish(&mut harness);
    wait_for_exact_label(&mut harness, "Play");
    // A player's choice again, not the checkout that was installed: the main button offers
    // that, the quieter one the game as it is. (From a checkout a running game holds nothing
    // back, so the main button would keep its offer.)
    harness
        .get_by_label("Install from a Vox Populi checkout on this computer")
        .click_accesskit();
    harness.step();
    wait_for_label(&mut harness, "Play what is installed");
    assert!(harness.query_by_label("Play").is_none());

    harness
        .get_by_label("Play what is installed")
        .click_accesskit();
    harness.step();
    harness.step();
    assert_eq!(starts.load(Ordering::SeqCst), 1);
    wait_for_exact_label(&mut harness, "Starting…");
    assert!(harness.get_by_label("Starting…").accesskit_node().is_disabled());
    assert!(
        harness.query_by_label("Play what is installed").is_none(),
        "one Play at a time"
    );

    running.store(true, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(2100));
    wait_for_label(&mut harness, "The game is running.");
    // What is installed is still listed while it runs, and what an install would change once
    // it is closed (owner, 2026-12-07).
    wait_for_label(
        &mut harness,
        "Your other mods (the ticked ones below) are switched on when you press Play.",
    );
    wait_for_label(
        &mut harness,
        "When the game is closed, 'Update to Release-5.2' would change: the version",
    );
    running.store(false, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(2100));
    wait_for_label(&mut harness, "Play what is installed");
    assert!(harness.query_by_label("Play").is_none());
}

/// Under "Play what is installed", what that plays and what the choices above would change
/// (owner, 2026-12-06: to decide whether to build the modpack again).
#[test]
fn what_is_installed_is_listed_under_play_what_is_installed() {
    let game = TempGame::new();
    let (launcher, _, _) = recording_launcher();
    let mut harness = harness_over(game.launch(&game.locations()).with_game_launcher(launcher));
    enter_dev_mode(&mut harness, &miniature_repo().display().to_string());
    pick_flavor(&mut harness, "Community Patch only");
    click_install(&mut harness);
    wait_for_the_install_to_finish(&mut harness);
    wait_for_exact_label(&mut harness, "Play");
    harness
        .get_by_label("Install from a Vox Populi checkout on this computer")
        .click_accesskit();
    harness.step();
    wait_for_label(&mut harness, "Play what is installed");
    wait_for_label(
        &mut harness,
        "Your other mods (the ticked ones below) are switched on when you press Play.",
    );
    wait_for_label(&mut harness, "THE COMMUNITY PATCH FROM YOUR CHECKOUT, 32-BIT");
    wait_for_label(
        &mut harness,
        "'Update to Release-5.2' would change: the version, from your checkout to Release-5.2.",
    );
    harness.get_by_label("Play what is installed").scroll_to_me();
    harness.run();
    let options = egui_kittest::SnapshotOptions::new().max_failed_pixels(SNAPSHOT_PIXEL_SLACK);
    harness.snapshot_options("what_is_installed_listed", &options);
}

/// A pack of many mods is listed in a few rows, not a row a mod (owner, 2026-12-07: thirteen
/// mods made the list as tall as the window): Vox Populi on a line of its own, the mods in one
/// paragraph after it.
#[test]
fn a_pack_of_many_mods_is_listed_in_a_few_rows() {
    let game = TempGame::new();
    plant_what_a_modpack_build_needs(&game);
    let names = [
        "Alliance Watch (v 13)",
        "Counterfactualizer_v6.0",
        "Export Civilopedia (v 1)",
        "Golden Age Value Estimator (v 4)",
        "InGame Editor+ (v 48)",
        "Nuclear Gandhi icons (v 1)",
        "Quest Log (v 2.9)",
        "Religious Pressure Tooltip (v 1)",
        "Trade_Scanner_v25",
        "UI - Small Resource Icons (v 4)",
    ];
    for (index, name) in names.iter().enumerate() {
        let folder = game.mods_folder().join(name);
        fs::create_dir_all(&folder).unwrap();
        fs::write(
            folder.join("mod.modinfo"),
            format!("<Mod id=\"aaaaaaaa-bbbb-cccc-dddd-{index:012}\" version=\"1\"/>"),
        )
        .unwrap();
        fs::write(folder.join("mod.lua"), "-- mine").unwrap();
    }
    let mut harness = harness_over(game.launch(&game.locations()));
    harness.step();
    enter_dev_mode(&mut harness, &miniature_repo().display().to_string());
    pick_flavor(&mut harness, "Community Patch + Vox Populi");
    harness.get_by_label(MODPACK).click_accesskit();
    settle(&mut harness);
    for name in names {
        harness.get_by_label(name).click_accesskit();
        harness.step();
    }
    click_install(&mut harness);
    wait_for_the_install_to_finish(&mut harness);
    wait_for_exact_label(&mut harness, "Installed now, as a modpack:");
    wait_for_label(&mut harness, "Alliance\u{a0}Watch\u{a0}(v\u{a0}13) · Counterfactualizer_v6.0 · ");
    // One left out: what the big button would change comes under the list.
    harness.get_by_label("Quest Log (v 2.9)").click_accesskit();
    settle(&mut harness);
    wait_for_label(
        &mut harness,
        "'Rebuild the modpack' would change: leaves out Quest Log (v 2.9).",
    );
    harness.get_by_label("Installed now, as a modpack:").scroll_to_me();
    // Settled as the other pictures are: a strict `run` timed out under a loaded machine.
    settle(&mut harness);
    let options = egui_kittest::SnapshotOptions::new().max_failed_pixels(SNAPSHOT_PIXEL_SLACK);
    harness.snapshot_options("a_pack_of_many_mods_listed", &options);
}

/// While the game runs, Play is greyed out and nothing is written: the running game holds
/// the database and writes it back.
#[test]
fn play_waits_for_the_game_to_close() {
    let game = TempGame::new();
    plant_mod(&game, "Base Mod", BASE, None);
    let (launcher, starts, running) = recording_launcher();
    let mut harness = harness_over(game.launch(&game.locations()).with_game_launcher(launcher));
    enter_dev_mode(&mut harness, &miniature_repo().display().to_string());
    pick_flavor(&mut harness, "Community Patch only");
    click_install(&mut harness);
    wait_for_the_install_to_finish(&mut harness);
    let written = mods_database(&game);
    running.store(true, std::sync::atomic::Ordering::SeqCst);
    // The launcher is looked at every two seconds.
    std::thread::sleep(Duration::from_millis(2100));
    wait_for_label(&mut harness, "The game is running.");

    harness.get_by_label("Playing").click_accesskit();
    harness.step();
    assert_eq!(starts.load(std::sync::atomic::Ordering::SeqCst), 0);
    assert_eq!(mods_database(&game), written);
}

/// A player who never launched from here starts from what the game has ticked.
#[test]
fn the_first_picks_are_the_games_own_ticks() {
    let game = TempGame::new();
    plant_mod(&game, "Base Mod", BASE, None);
    plant_mod(&game, "Addon Mod", ADDON, Some(BASE));
    fs::create_dir_all(game.documents_folder().join("cache")).unwrap();
    fs::write(
        game.documents_folder().join("cache/Civ5ModsDatabase.db"),
        format!("{BASE} 3 1\n{ADDON} 3 0\n"),
    )
    .unwrap();

    let mut harness = harness_over(game.launch(&game.locations()));
    harness.step();

    assert!(is_ticked(&mut harness, "Base Mod"));
    assert!(!is_ticked(&mut harness, "Addon Mod"));
}

/// A Mods Deployment ticks what it installed and writes the ticks at once, so the game shows
/// them ticked even when started from Steam.
#[test]
fn an_install_ticks_what_it_installed() {
    let game = TempGame::new();
    let (launcher, _, _) = recording_launcher();
    let mut harness = harness_over(game.launch(&game.locations()).with_game_launcher(launcher));
    harness.step();
    enter_dev_mode(&mut harness, &miniature_repo().display().to_string());
    pick_flavor(&mut harness, "Community Patch only");
    click_install(&mut harness);
    wait_for_the_install_to_finish(&mut harness);
    harness.step();

    assert!(
        mods_database(&game).contains("d1b6328c-ff44-4b0d-aad7-c657f83610cd"),
        "{}",
        mods_database(&game)
    );
}

/// 32-bit is what a new player starts on - the patch is a beta of its own project, never put
/// in unasked - 64-bit is one click, and the choice is remembered (ADR-0022).
#[test]
fn thirty_two_bit_is_pre_selected_and_the_64_bit_patch_is_one_click() {
    let game = TempGame::new();
    let mut harness = harness_over(game.launch(&game.locations()));
    wait_for_label(&mut harness, civ5vp_installer::SIXTY_FOUR_BIT_CHOICE);
    assert!(is_ticked(
        &mut harness,
        civ5vp_installer::THIRTY_TWO_BIT_CHOICE
    ));

    choose_64_bit(&mut harness);
    assert_eq!(
        remembered_configuration(&game).patch64,
        civ5vp_core::Patch64Choice::newest()
    );

    let mut next = harness_over(game.launch(&game.nowhere()));
    wait_for_label(&mut next, civ5vp_installer::SIXTY_FOUR_BIT_CHOICE);
    assert!(is_ticked(&mut next, civ5vp_installer::SIXTY_FOUR_BIT_CHOICE));
}

/// One click on the card's 64-bit choice, as a player who wants the patch makes it.
#[track_caller]
fn choose_64_bit(harness: &mut Harness<'_, InstallerApp>) {
    harness
        .get_by_label(civ5vp_installer::SIXTY_FOUR_BIT_CHOICE)
        .click_accesskit();
    harness.step();
    assert!(is_ticked(harness, civ5vp_installer::SIXTY_FOUR_BIT_CHOICE));
}

/// A mod that changes the game's DLL is built into it by the install, in either way to play, so
/// the list judges it through the Mods menu too: refused with 32-bit, and with 64-bit tickable,
/// with what ticking it means under it and the build tools said beside the button (ADR-0048).
#[test]
fn a_dll_mod_needs_64_bit_and_says_what_installing_it_means() {
    use egui_kittest::kittest::NodeT as _;
    let game = TempGame::new();
    let source = game.mods_folder().join("Forts/DllSource");
    fs::create_dir_all(source.join("CvGameCoreDLL_Expansion2")).unwrap();
    fs::write(
        source.join("../Forts.modinfo"),
        "<Mod id=\"forts\" version=\"1\"><Properties><Name>Forts</Name></Properties></Mod>",
    )
    .unwrap();
    fs::write(
        source.join("dll-mod.txt"),
        "format = 1\nmade-for = 0.1b5h2\ncommit = 27ff3693a29a572ec31d1f96c1fa042b9eacd459\n\
         needs-64-bit = yes\n",
    )
    .unwrap();
    fs::write(source.join("CvGameCoreDLL_Expansion2/CvForts.cpp"), "").unwrap();
    let needs = "It changes the game's DLL, which works only with the 64-bit patch: choose 64-bit";

    let mut harness = harness_over(game.launch(&game.locations()));
    wait_for_label(&mut harness, civ5vp_installer::SIXTY_FOUR_BIT_CHOICE);
    wait_for_label(&mut harness, needs);
    assert!(harness.get_by_label("Forts").accesskit_node().is_disabled());

    choose_64_bit(&mut harness);
    harness.step();
    assert!(harness.query_by_label(needs).is_none());
    assert!(harness.query_by_label(civ5vp_installer::DLL_MOD_NOTE).is_none());
    harness.get_by_label("Forts").click_accesskit();
    harness.step();
    harness.step();
    assert!(is_ticked(&mut harness, "Forts"));
    harness.get_by_label(civ5vp_installer::DLL_MOD_NOTE);
    harness.get_by_label_contains("The first 64-bit build downloads");
    harness.set_size(egui::vec2(WINDOW[0], 1540.0));
    harness.run_steps(4);
    let options = egui_kittest::SnapshotOptions::new().max_failed_pixels(SNAPSHOT_PIXEL_SLACK);
    harness.snapshot_options("dll-mod-ticked", &options);
}

/// A mod that brings its DLL ready-made has nothing built: said under it, and the build tools
/// are not asked for.
#[test]
fn a_mod_with_a_ready_made_dll_needs_no_build_tools() {
    let game = TempGame::new();
    let source = game.mods_folder().join("Forts/DllSource");
    fs::create_dir_all(source.join("CvGameCoreDLL_Expansion2")).unwrap();
    fs::create_dir_all(source.join("ready")).unwrap();
    fs::write(
        source.join("../Forts.modinfo"),
        "<Mod id=\"forts\" version=\"1\"><Properties><Name>Forts</Name></Properties></Mod>",
    )
    .unwrap();
    let hash = "0".repeat(64);
    fs::write(
        source.join("dll-mod.txt"),
        format!(
            "format = 1\nmade-for = 0.1b5h2\n\
             commit = 27ff3693a29a572ec31d1f96c1fa042b9eacd459\nneeds-64-bit = yes\n\
             dll = 22 00000000 {hash} {hash}\n"
        ),
    )
    .unwrap();
    fs::write(source.join("ready/CvGameCore_Expansion2_x64.dll"), "d").unwrap();
    fs::write(source.join("CvGameCoreDLL_Expansion2/CvForts.cpp"), "").unwrap();

    let mut harness = harness_over(game.launch(&game.locations()));
    wait_for_label(&mut harness, civ5vp_installer::SIXTY_FOUR_BIT_CHOICE);
    choose_64_bit(&mut harness);
    harness.run_steps(4);
    harness.get_by_label("Forts").click_accesskit();
    harness.run_steps(4);
    assert!(is_ticked(&mut harness, "Forts"));
    harness.get_by_label(civ5vp_installer::READY_DLL_MOD_NOTE);
    assert!(harness.query_by_label(civ5vp_installer::DLL_MOD_NOTE).is_none());
    assert!(harness.query_by_label_contains("The first 64-bit build downloads").is_none());
    harness.set_size(egui::vec2(WINDOW[0], 1540.0));
    harness.run_steps(4);
    let options = egui_kittest::SnapshotOptions::new().max_failed_pixels(SNAPSHOT_PIXEL_SLACK);
    harness.snapshot_options("dll-mod-ready-made", &options);
}

/// A mod that brings programs for an older release of the 64-bit patch can be ticked, and that
/// release is then the one installed: said under the mod, under the 64-bit choice, and in the
/// release picker. Unticked, it is the latest again.
#[test]
fn a_mod_made_for_an_older_patch_takes_that_one_and_the_page_says_so() {
    let game = TempGame::new();
    let source = game.mods_folder().join("Forts/DllSource");
    fs::create_dir_all(source.join("CvGameCoreDLL_Expansion2")).unwrap();
    fs::create_dir_all(source.join("parts")).unwrap();
    fs::write(
        source.join("../Forts.modinfo"),
        "<Mod id=\"forts\" version=\"1\"><Properties><Name>Forts</Name></Properties></Mod>",
    )
    .unwrap();
    let older = "0.1b5h1";
    fs::write(
        source.join("dll-mod.txt"),
        format!(
            "format = 1\nmade-for = {older}\n\
             commit = 27ff3693a29a572ec31d1f96c1fa042b9eacd459\nneeds-64-bit = yes\n\
             part = VP64Server.exe {}\n",
            "0".repeat(64)
        ),
    )
    .unwrap();
    fs::write(source.join("parts/VP64Server.exe"), "s").unwrap();
    fs::write(source.join("CvGameCoreDLL_Expansion2/CvForts.cpp"), "").unwrap();
    let under_the_mod = format!("It is made for the 64-bit patch {older}, so that one is");
    let on_the_card = format!("This installs the 64-bit patch {older}, not the latest");

    let mut harness = harness_over(game.launch(&game.locations()));
    wait_for_label(&mut harness, civ5vp_installer::SIXTY_FOUR_BIT_CHOICE);
    choose_64_bit(&mut harness);
    harness.run_steps(4);
    assert!(harness.query_by_label_contains(&on_the_card).is_none());
    harness.get_by_label("Forts").click_accesskit();
    harness.run_steps(4);
    assert!(is_ticked(&mut harness, "Forts"));
    harness.get_by_label_contains(&under_the_mod);
    harness.get_by_label_contains(&on_the_card);
    assert_eq!(
        remembered_configuration(&game).patch64,
        civ5vp_core::Patch64Choice::newest(),
        "the player's own choice stays the latest"
    );
    harness.set_size(egui::vec2(WINDOW[0], 1540.0));
    harness.run_steps(4);
    let options = egui_kittest::SnapshotOptions::new().max_failed_pixels(SNAPSHOT_PIXEL_SLACK);
    harness.snapshot_options("dll-mod-for-an-older-patch", &options);

    harness.get_by_label("Forts").click_accesskit();
    harness.run_steps(30);
    assert!(harness.query_by_label_contains(&on_the_card).is_none());
}

/// A checkout's DLL is compiled here, and the patch runs only a release's own: the page says
/// so, installs 32-bit, and keeps the 64-bit preference for when a release is picked again.
#[test]
fn a_checkout_installs_32_bit_and_the_page_says_why() {
    use egui_kittest::kittest::NodeT as _;
    let game = TempGame::new();
    let mut harness = harness_over(game.launch(&game.locations()));
    wait_for_label(&mut harness, civ5vp_installer::SIXTY_FOUR_BIT_CHOICE);
    choose_64_bit(&mut harness);
    enter_dev_mode(&mut harness, &miniature_repo().display().to_string());
    wait_for_label(
        &mut harness,
        "32-bit: The 64-bit patch works only with the DLL of a Vox Populi release",
    );
    assert!(is_ticked(
        &mut harness,
        civ5vp_installer::THIRTY_TWO_BIT_CHOICE
    ));
    assert!(
        harness
            .get_by_label(civ5vp_installer::SIXTY_FOUR_BIT_CHOICE)
            .accesskit_node()
            .is_disabled()
    );
    assert!(
        remembered_configuration(&game).patch64.is_sixty_four_bit(),
        "the preference stays for a release"
    );
}

/// The 64-bit patch's options can be set before it is installed: the fold is there whenever
/// 64-bit is chosen, says the patch is not in yet, and a click writes VP64Options.ini, which an
/// install keeps (ADR-0022).
#[test]
fn the_patch_options_can_be_set_before_the_patch_is_installed() {
    let game = TempGame::new();
    let mut harness = harness_over(game.launch(&game.locations()));
    wait_for_label(&mut harness, civ5vp_installer::SIXTY_FOUR_BIT_CHOICE);
    choose_64_bit(&mut harness);
    // All of its options, from beside its main switches under the choice.
    wait_for_label(&mut harness, civ5vp_installer::ALL_PATCH64_OPTIONS);
    harness
        .get_by_label(civ5vp_installer::ALL_PATCH64_OPTIONS)
        .click_accesskit();
    wait_for_label(&mut harness, "The patch is not installed yet");
    // The switch's own option is the patch's, and the install turns it on: it shows on, and
    // what needs it can be set already.
    {
        use egui_kittest::kittest::NodeT as _;
        assert!(is_ticked(&mut harness, "Server draws the map's terrain"));
        assert!(
            !harness
                .get_by_label("Server draws the units")
                .accesskit_node()
                .is_disabled(),
            "an option under the switch's is open before the install"
        );
        // Off by the patch's bare default, on in the release's option set: shown as the
        // install will set it, though no file sets it yet.
        assert!(is_ticked(&mut harness, "Server draws the units"));
        assert!(!game.documents_folder().join("VP64Options.ini").exists());
    }
    click_first(&mut harness, "Visual additions");
    harness.step();
    let file = game.documents_folder().join("VP64Options.ini");
    let written = fs::read_to_string(&file).unwrap_or_default();
    assert!(
        written.contains("EnableVisualAdditions = 1")
            || written.contains("EnableVisualAdditions=1"),
        "the click is in the patch's options file: {written}"
    );
}

/// What a frame reads from the disk, for a tracing shim to count: an installed game, every
/// section unfolded, then 200 frames between two marks.
#[test]
#[ignore = "a measurement: run under a file-access tracer"]
fn what_a_frame_reads_from_the_disk() {
    let game = TempGame::new();
    let mut harness = harness_over(game.launch(&game.locations()));
    harness.step();
    enter_dev_mode(&mut harness, &miniature_repo().display().to_string());
    click_install(&mut harness);
    wait_for_the_install_to_finish(&mut harness);
    harness.get_by_label("More options").click_accesskit();
    harness.run();
    let _ = fs::metadata("/civ5vp-frames-begin");
    let started = std::time::Instant::now();
    for _ in 0..200 {
        harness.step();
    }
    let took = started.elapsed();
    let _ = fs::metadata("/civ5vp-frames-end");
    println!("200 frames in {took:?}");
}

/// In the developers' section: the game's cache, its last start against the start before
/// (a request from the thread, 2026-12-01). Off until the game has started twice with this
/// install, and it names the database that came out differently.
#[test]
fn the_games_cache_is_compared_with_the_start_before() {
    use egui_kittest::kittest::NodeT as _;
    let game = TempGame::new();
    let cache = game.documents_folder().join("cache");
    fs::create_dir_all(&cache).unwrap();
    // A start of the game: both databases written afresh, `second`s after a fixed day.
    let start = |second: u64, debug: &str| {
        for (name, contents) in [
            ("Civ5CoreDatabase.db", "core"),
            ("Civ5DebugDatabase.db", debug),
        ] {
            let path = cache.join(name);
            fs::write(&path, contents).unwrap();
            fs::File::options()
                .write(true)
                .open(&path)
                .unwrap()
                .set_modified(
                    std::time::UNIX_EPOCH + Duration::from_secs(1_700_000_000 + second),
                )
                .unwrap();
        }
    };
    let button = civ5vp_installer::COMPARE_GAME_CACHE;
    let off = |harness: &mut Harness<'_, InstallerApp>| {
        harness.get_by_label(button).accesskit_node().is_disabled()
    };

    start(10, "debug");
    let mut harness = harness_over(game.launch(&game.locations()));
    harness.step();
    harness.get_by_label("For mod developers").click_accesskit();
    wait_for_label(&mut harness, button);
    assert!(off(&mut harness), "one start is nothing to compare");

    // The game started again: seen within a few seconds, with the section on screen.
    start(20, "debug");
    let deadline = std::time::Instant::now() + Duration::from_secs(15);
    while off(&mut harness) {
        assert!(std::time::Instant::now() < deadline, "the second start was never seen");
        std::thread::sleep(Duration::from_millis(50));
        harness.step();
    }
    harness.get_by_label(button).click_accesskit();
    wait_for_label(
        &mut harness,
        "Civ5DebugDatabase.db is the same as at the start before",
    );
    wait_for_label(&mut harness, "Civ5CoreDatabase.db is the same as at the start before");
    assert!(harness.query_all_by_label_contains("A difference is expected").next().is_none());

    // And once more, one of the two built differently.
    start(30, "debug, with something else in it");
    harness.get_by_label(button).click_accesskit();
    wait_for_label(
        &mut harness,
        "Civ5DebugDatabase.db is not the same as at the start before",
    );
    wait_for_label(&mut harness, "Civ5CoreDatabase.db is the same as at the start before");
    wait_for_label(&mut harness, "A difference is expected");
}

/// Reset to defaults, under the patch's options: every option back to what the release ships it
/// with - its option set, not the patch's bare defaults - and nothing to do while they all are.
#[test]
fn the_patch_options_are_reset_to_what_the_release_ships() {
    use egui_kittest::kittest::NodeT as _;
    let game = TempGame::new();
    let mut harness = harness_over(game.launch(&game.locations()));
    wait_for_label(&mut harness, civ5vp_installer::SIXTY_FOUR_BIT_CHOICE);
    choose_64_bit(&mut harness);
    // All of its options, from beside its main switches under the choice.
    wait_for_label(&mut harness, civ5vp_installer::ALL_PATCH64_OPTIONS);
    harness
        .get_by_label(civ5vp_installer::ALL_PATCH64_OPTIONS)
        .click_accesskit();
    wait_for_label(&mut harness, "The patch is not installed yet");
    let reset = civ5vp_installer::PATCH64_RESET_OPTIONS;
    assert!(harness.get_by_label(reset).accesskit_node().is_disabled());

    // Two changes: one option on that ships off, one off that the release's set ships on.
    click_first(&mut harness, "Visual additions");
    harness.step();
    harness.get_by_label("Server draws the units").click_accesskit();
    harness.step();
    harness.step();
    assert!(ticked_everywhere(&mut harness, "Visual additions"));
    assert!(!is_ticked(&mut harness, "Server draws the units"));
    assert!(!harness.get_by_label(reset).accesskit_node().is_disabled());

    harness.get_by_label(reset).click_accesskit();
    harness.step();
    harness.step();

    assert!(!ticked_everywhere(&mut harness, "Visual additions"));
    assert!(is_ticked(&mut harness, "Server draws the units"));
    assert!(is_ticked(&mut harness, "Server draws the map's terrain"));
    assert!(harness.get_by_label(reset).accesskit_node().is_disabled());
    let written = fs::read_to_string(game.documents_folder().join("VP64Options.ini")).unwrap();
    assert!(written.contains("EnableVisualAdditions = 0"), "{written}");
    assert!(written.contains("ServerUnits = 1"), "{written}");
}

/// When the game is closed, the Play animation is played in reverse: the tracery runs back
/// from where all of it stood - not from however long the game was on - at the speed it was
/// drawn, down to nothing. `CIV5VP_TRACERY_FRAMES=<folder>` writes a picture every quarter
/// second of it.
#[test]
fn the_play_animation_runs_back_when_the_game_closes() {
    use civ5vp_installer::deco::tracery_stands;
    use std::sync::atomic::Ordering;
    let game = TempGame::new();
    let (launcher, _, running) = recording_launcher();
    let mut harness = Harness::builder()
        .with_size(egui::Vec2::from(WINDOW))
        .with_step_dt(1.0 / 60.0)
        .build_ui_state(
            |ui, app: &mut InstallerApp| app.show(ui),
            game.launch(&game.locations()).with_game_launcher(launcher),
        );
    // With nothing installed the button offers an install, and a running game draws nothing
    // on the card.
    running.store(true, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(2100));
    for _ in 0..120 {
        harness.step();
    }
    assert!(tracery_stands(&harness.ctx).is_none(), "no rays over an Install button");
    running.store(false, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(2100));
    harness.step();

    enter_dev_mode(&mut harness, &miniature_repo().display().to_string());
    pick_flavor(&mut harness, "Community Patch only");
    click_install(&mut harness);
    wait_for_the_install_to_finish(&mut harness);
    wait_for_exact_label(&mut harness, "Play");
    assert!(tracery_stands(&harness.ctx).is_none(), "nor after an install");
    // The game on: the rays and their tracery are drawn.
    running.store(true, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(2100));
    // Twenty seconds of it on: drawn whole long before.
    for _ in 0..1200 {
        harness.step();
    }
    let on_for = tracery_stands(&harness.ctx).expect("the tracery is on with the game");
    assert!(on_for > 15.0, "{on_for}");

    running.store(false, Ordering::SeqCst);
    // The launcher is looked at every two seconds.
    std::thread::sleep(Duration::from_millis(2100));
    let frames = std::env::var_os("CIV5VP_TRACERY_FRAMES").map(PathBuf::from);
    if let Some(folder) = &frames {
        fs::create_dir_all(folder).unwrap();
    }
    let mut stood: Vec<f32> = Vec::new();
    for frame in 0..1200 {
        harness.step();
        let Some(stands) = tracery_stands(&harness.ctx) else {
            if stood.is_empty() {
                continue;
            }
            break;
        };
        if stands >= on_for {
            // Not yet seen closed.
            continue;
        }
        if let Some(folder) = &frames
            && stood.len().is_multiple_of(15)
        {
            let picture = harness.render().unwrap();
            picture
                .save(folder.join(format!("back-{frame:04}-{stands:.2}s.png")))
                .unwrap();
        }
        stood.push(stands);
    }
    let first = *stood.first().expect("the tracery runs back once the game is closed");
    assert!(
        first < 10.0,
        "it runs back from where all of it stood, not from {on_for} s: {first}"
    );
    assert!(first > 1.5, "all of it was drawn: {first}");
    assert!(
        stood.windows(2).all(|pair| pair[1] < pair[0]),
        "back, frame by frame: {stood:?}"
    );
    // At the speed it was drawn: a sixtieth of a second a frame.
    let frames_taken = stood.len() as f32;
    assert!(
        (frames_taken / 60.0 - first).abs() < 0.2,
        "{frames_taken} frames for {first} s"
    );
    assert!(tracery_stands(&harness.ctx).is_none(), "and then it is gone");
}

/// A click's control stays on its pixel while what the click changed glides into place above it
/// (motion.rs). Ticking "Compile the DLL myself" brings back the first-run cost line in the card,
/// above the box: the page scrolls by just as much, every frame, and the box never moves.
#[test]
fn the_clicked_control_stays_on_its_pixel_while_the_page_changes_around_it() {
    let game = TempGame::new();
    let mut harness = Harness::builder()
        .with_size(egui::Vec2::from(WINDOW))
        .with_step_dt(1.0 / 60.0)
        .build_ui_state(
            |ui, app: &mut InstallerApp| app.show(ui),
            game.launch(&game.locations()),
        );
    for _ in 0..10 {
        harness.step();
    }
    harness.get_by_label("More options").click();
    for _ in 0..40 {
        harness.step();
    }
    let box_label = "Compile the DLL myself";
    // In view, wherever the page above leaves it.
    harness.get_by_label(box_label).scroll_to_me();
    for _ in 0..40 {
        harness.step();
    }
    let before = harness.get_by_label(box_label).rect();
    let button_before = harness.get_by_label("Install Vox Populi").rect();
    assert!(
        harness
            .query_all_by_label_contains("The first install downloads about")
            .next()
            .is_none()
    );

    harness.get_by_label(box_label).click();
    for frame in 0..40 {
        harness.step();
        let now = harness.get_by_label(box_label).rect();
        assert!(
            (now.top() - before.top()).abs() < 0.5,
            "frame {frame}: the box moved from {} to {}",
            before.top(),
            now.top()
        );
    }
    let button_after = harness.get_by_label("Install Vox Populi").rect();
    assert!(
        button_after.top() < button_before.top() - 5.0,
        "the page scrolled to hold the box: the card's button went up from {} to {}",
        button_before.top(),
        button_after.top()
    );
    // What changed may now be above the window: back up to the card, it is there.
    harness.get_by_label("Install Vox Populi").scroll_to_me();
    for _ in 0..40 {
        harness.step();
    }
    assert!(
        harness
            .query_all_by_label_contains("The first install downloads about")
            .next()
            .is_some(),
        "the click changed the card above the box"
    );
}

/// Steam's per-account settings beside the fixture's library, as a Linux player's Steam has
/// them: the account that last signed in, and the game's launch options.
fn plant_steam_account(game: &TempGame, launch_options: &str) -> PathBuf {
    let steam = game.library();
    fs::create_dir_all(steam.join("config")).unwrap();
    fs::write(
        steam.join("config/loginusers.vdf"),
        "\"users\"\n{\n\t\"76561198099230165\"\n\t{\n\t\t\"MostRecent\"\t\t\"1\"\n\t}\n}\n",
    )
    .unwrap();
    let config = steam.join("userdata/138964437/config/localconfig.vdf");
    fs::create_dir_all(config.parent().unwrap()).unwrap();
    fs::write(
        &config,
        format!(
            "\"UserLocalConfigStore\"\n{{\n\t\"Software\"\n\t{{\n\t\t\"Valve\"\n\t\t{{\n\t\t\t\"Steam\"\n\t\t\t{{\n\
             \t\t\t\t\"apps\"\n\t\t\t\t{{\n\t\t\t\t\t\"8930\"\n\t\t\t\t\t{{\n\
             \t\t\t\t\t\t\"LaunchOptions\"\t\t\"{launch_options}\"\n\t\t\t\t\t}}\n\t\t\t\t}}\n\t\t\t}}\n\t\t}}\n\t}}\n}}\n"
        ),
    )
    .unwrap();
    config
}

/// On Linux the Proton fold stays on the page when the setup cannot be made, folded, and
/// says why (a player's report from CachyOS, 2026-12-02: it was hidden, and the player looked
/// for it in vain).
#[cfg(unix)]
#[test]
fn proton_setup_that_cannot_be_made_says_why() {
    let game = TempGame::new();
    // No Steam account in the fixture: Steam's settings for it are not there.
    let mut harness = Harness::builder()
        .with_size(egui::vec2(WINDOW[0], 1500.0))
        .build_ui_state(
            |ui, app: &mut InstallerApp| app.show(ui),
            game.launch(&game.locations()),
        );
    settle(&mut harness);
    wait_for_label(&mut harness, "Linux: set up Proton");
    assert!(harness.query_by_label_contains("could not find the Steam settings").is_none());
    harness
        .get_by_label("Linux: set up Proton")
        .click_accesskit();
    wait_for_label(&mut harness, "could not find the Steam settings for this account");
}

/// On Linux the page offers Proton Setup open while it is missing, says what it changes, and
/// its button writes the launch options and the shim; Undo takes them out again.
#[test]
fn proton_setup_writes_the_launch_options_and_the_shim_and_undo_takes_them_out() {
    let game = TempGame::new();
    let config = plant_steam_account(&game, "gamemoderun %command%");
    let before = fs::read_to_string(&config).unwrap();
    let mut harness = Harness::builder()
        .with_size(egui::vec2(WINDOW[0], 1500.0))
        .build_ui_state(
            |ui, app: &mut InstallerApp| app.show(ui),
            game.launch(&game.locations()),
        );
    settle(&mut harness);
    wait_for_label(&mut harness, "Linux: set up Proton");
    wait_for_label(&mut harness, "Proton is not set up");
    wait_for_label(
        &mut harness,
        "PROTON_USE_WOW64=1 WINEDLLOVERRIDES=\"msimg32=n,b\" gamemoderun %command%",
    );
    harness.run();
    let options = egui_kittest::SnapshotOptions::new().max_failed_pixels(SNAPSHOT_PIXEL_SLACK);
    harness.snapshot_options("proton_setup", &options);

    harness.get_by_label("Set up Proton").click_accesskit();
    settle(&mut harness);
    let shim = game.game_folder().join("msimg32.dll");
    assert!(fs::read(&shim).unwrap().starts_with(b"MZ"));
    assert!(
        fs::read_to_string(&config).unwrap().contains(
            "\"PROTON_USE_WOW64=1 WINEDLLOVERRIDES=\\\"msimg32=n,b\\\" gamemoderun %command%\""
        )
    );
    wait_for_label(&mut harness, "Proton is set up.");

    harness.get_by_label("Undo").click_accesskit();
    settle(&mut harness);
    assert_eq!(fs::read_to_string(&config).unwrap(), before);
    assert!(!shim.exists());
    wait_for_label(&mut harness, "Proton is back as it was.");
}

/// Cancel, under the bar, stops an install that is still preparing: the game is as it was, the
/// page says so and offers the install again - which then runs through.
#[test]
fn cancel_stops_an_install_and_leaves_the_game_as_it_was() {
    use egui_kittest::kittest::NodeT as _;
    use std::sync::atomic::{AtomicBool, Ordering};
    let game = TempGame::new();
    let held = Arc::new(AtomicBool::new(true));
    let core = Arc::new(placeholder::core_holding_the_build(
        game.temp_path().join("app-data"),
        Arc::clone(&held),
    ));
    let app =
        InstallerApp::launch(core, game.store(), &game.locations()).with_notices_settled();
    let mut harness = harness_over(app);
    enter_dev_mode(&mut harness, &miniature_repo().display().to_string());
    pick_flavor(&mut harness, "Community Patch only");
    let before = files_under(&game.mods_folder());

    click_install(&mut harness);
    // The run's steps are a click away while it runs, at the end of the row under the bar.
    open_the_details(&mut harness);
    // The build is waiting, as a compile does for minutes.
    wait_for_label(&mut harness, "Writing a placeholder DLL");
    // The button is measured unseen on its first frame, then drawn on the bar's middle.
    harness.step();
    harness.step();
    assert!(!harness.get_by_label("Cancel").accesskit_node().is_disabled());
    harness.get_by_label("Cancel").click_accesskit();
    wait_for_label(&mut harness, "Cancelled. The game is unchanged.");

    assert_eq!(files_under(&game.mods_folder()), before, "nothing reached the game");
    assert!(harness.query_by_label("Cancel").is_none());
    assert!(harness.query_by_label("Installing…").is_none());
    wait_for_label(&mut harness, "Cancelled after");

    // The same install again, not cancelled, is whole.
    held.store(false, Ordering::SeqCst);
    click_install(&mut harness);
    wait_for_the_install_to_finish(&mut harness);
    wait_for_exact_label(&mut harness, "Play");
    assert!(harness.query_all_by_label_contains("Cancelled.").next().is_none());
    assert!(
        files_under(&game.mods_folder())
            .iter()
            .any(|file| file.contains("(1) Community Patch")),
    );
}

/// Every file under `root`, relative to it.
fn files_under(root: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut queue = vec![root.to_path_buf()];
    while let Some(folder) = queue.pop() {
        for entry in fs::read_dir(&folder).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                queue.push(path);
            } else if let Ok(relative) = path.strip_prefix(root) {
                found.push(relative.display().to_string());
            }
        }
    }
    found.sort();
    found
}

/// A game last run under a Proton from before the launch option existed is told so, with what
/// to choose in Steam; under a Proton that reads it, nothing is said.
#[test]
fn a_proton_too_old_for_the_setup_is_said_on_its_card() {
    let game = TempGame::new();
    plant_steam_account(&game, "%command%");
    let version = game.library().join("steamapps/compatdata/8930/version");
    fs::write(&version, "9.0-203\n").unwrap();
    let mut harness = Harness::builder()
        .with_size(egui::vec2(WINDOW[0], 1500.0))
        .build_ui_state(
            |ui, app: &mut InstallerApp| app.show(ui),
            game.launch(&game.locations()),
        );
    settle(&mut harness);
    wait_for_label(&mut harness, "Linux: set up Proton");
    wait_for_label(&mut harness, "The game last ran under Proton 9.0-203");
    wait_for_label(&mut harness, "it needs Proton 10 or newer");

    harness.get_by_label("Set up Proton").click_accesskit();
    settle(&mut harness);
    wait_for_label(&mut harness, "Proton is set up, but the version the game uses is too old for it.");
    wait_for_label(&mut harness, "They work once the game runs under a newer Proton.");

    // The player picks a newer Proton and runs the game: the card is read again.
    fs::write(&version, "11.0-100\n").unwrap();
    std::thread::sleep(Duration::from_millis(2100));
    wait_for_label(&mut harness, "Proton is set up, but not checked yet");
    assert!(
        harness
            .query_all_by_label_contains("The game last ran under Proton")
            .next()
            .is_none()
    );
}

/// The Proton picked for the game in Steam is read, and the card recommends Proton 11 or
/// Experimental where it is older, with where to pick one in Steam as its Properties window
/// says it (owner, 2026-12-09); under 11 it says nothing of it, and with no Proton at all it
/// says the game's Linux version cannot run Vox Populi.
#[test]
fn the_card_recommends_proton_11_or_experimental() {
    let game = TempGame::new();
    plant_steam_account(&game, "%command%");
    let config = game.library().join("config/config.vdf");
    let picked = |name: &str| {
        format!(
            "\"InstallConfigStore\"\n{{\n\t\"Software\"\n\t{{\n\t\t\"Valve\"\n\t\t{{\n\
             \t\t\t\"Steam\"\n\t\t\t{{\n\t\t\t\t\"CompatToolMapping\"\n\t\t\t\t{{\n\
             \t\t\t\t\t\"8930\"\n\t\t\t\t\t{{\n\t\t\t\t\t\t\"name\"\t\t\"{name}\"\n\
             \t\t\t\t\t}}\n\t\t\t\t}}\n\t\t\t}}\n\t\t}}\n\t}}\n}}\n"
        )
    };
    fs::write(&config, picked("proton_10")).unwrap();
    let mut harness = Harness::builder()
        .with_size(egui::vec2(WINDOW[0], 1500.0))
        .build_ui_state(
            |ui, app: &mut InstallerApp| app.show(ui),
            game.launch(&game.locations()),
        );
    settle(&mut harness);
    // Open by itself: Proton is not set up yet.
    wait_for_label(
        &mut harness,
        "Steam runs the game under Proton 10. Proton 11 or Proton Experimental is recommended",
    );
    wait_for_label(&mut harness, "under 'Select compatibility tool'");
    wait_for_label(&mut harness, "switch on 'Show all compatibility tools'");

    // The player picks Proton 11: the card is read again, and says nothing of it.
    fs::write(&config, picked("proton_11")).unwrap();
    std::thread::sleep(Duration::from_millis(2100));
    for _ in 0..30 {
        harness.step();
    }
    let gone = |harness: &Harness<'_, InstallerApp>| {
        harness
            .query_all_by_label_contains("is recommended")
            .next()
            .is_none()
    };
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while !gone(&harness) && std::time::Instant::now() < deadline {
        harness.step();
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(gone(&harness), "the note stays under Proton 11");

    // No Proton picked: Steam runs the game's own Linux version.
    fs::write(&config, picked("")).unwrap();
    std::thread::sleep(Duration::from_millis(2100));
    wait_for_label(&mut harness, "Steam runs the game's version for Linux, which cannot run Vox Populi");
}

/// The card says whether the setup took effect, from the running game, not only that it is in
/// place: unseen until the game runs, then working, or not and why (the owner, 2026-12-03: no
/// false sense of security).
#[cfg(unix)]
#[test]
fn the_proton_card_says_whether_the_setup_took_effect_on_the_games_run() {
    use std::sync::atomic::Ordering;
    use std::sync::Mutex;
    let game = TempGame::new();
    plant_steam_account(&game, "%command%");
    fs::write(game.library().join("steamapps/compatdata/8930/version"), "11.0-100\n").unwrap();
    let (mut launcher, _, running) = recording_launcher();
    let process = Arc::new(Mutex::new(None::<civ5vp_core::GameProcess>));
    launcher.read_process = {
        let process = Arc::clone(&process);
        Arc::new(move |_| process.lock().unwrap().clone())
    };
    // What the game's process showed on the owner's machine, cut down (2026-12-03).
    let seen = |wow64: bool, shim: bool, variables: &str| {
        let mut maps = String::from("fff00000-ffff0000 ---p 00000000 00:00 0 \n");
        if shim {
            maps.push_str(
                "10000000-10001000 r--p 00000000 00:2a 4418 /lib/steamapps/common/\
                 Sid Meier's Civilization V/msimg32.dll\n\
                 ffff0000-100000000 ---p 00000000 00:00 0 \n",
            );
        }
        let mut environment = Vec::new();
        for variable in variables.split(' ') {
            environment.extend_from_slice(variable.as_bytes());
            environment.push(0);
        }
        civ5vp_core::GameProcess {
            program_header: vec![0x7f, b'E', b'L', b'F', if wow64 { 2 } else { 1 }],
            maps,
            environment,
            closed_after: None,
        }
    };
    let mut harness = Harness::builder()
        .with_size(egui::vec2(WINDOW[0], 1500.0))
        .build_ui_state(
            |ui, app: &mut InstallerApp| app.show(ui),
            game.launch(&game.locations()).with_game_launcher(launcher),
        );
    settle(&mut harness);
    harness.get_by_label("Set up Proton").click_accesskit();
    settle(&mut harness);
    wait_for_label(&mut harness, "Proton is set up, but not checked yet");
    wait_for_label(&mut harness, "and it will check that the setup works");

    // The game runs, with both halves in effect.
    let both = "PROTON_USE_WOW64=1 WINEDLLOVERRIDES=msimg32=n,b";
    *process.lock().unwrap() = Some(seen(true, true, both));
    running.store(true, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(2100));
    wait_for_label(&mut harness, "Proton is set up, and it worked");
    running.store(false, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(2100));
    settle(&mut harness);

    // The next run: the variable reached the game, and its Proton ignored it.
    *process.lock().unwrap() = Some(seen(false, false, both));
    running.store(true, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(2100));
    wait_for_label(&mut harness, "Proton is set up, but it did not work the last time the game ran.");
    wait_for_label(&mut harness, "PROTON_USE_WOW64=1 reached the game, but that Proton version ignored it");
    wait_for_label(&mut harness, "It ran under Proton 11.0-100.");
    running.store(false, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(2100));
    settle(&mut harness);

    // WoW64 without the shim, and the game gone half a second in: the crash, said as seen.
    *process.lock().unwrap() = Some(civ5vp_core::GameProcess {
        closed_after: Some(0),
        ..seen(true, false, "PROTON_USE_WOW64=1")
    });
    running.store(true, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(2100));
    wait_for_label(&mut harness, "WINEDLLOVERRIDES=\"msimg32=n,b\" did not reach the game");
    wait_for_label(&mut harness, "crashed at startup, less than a second in.");
    running.store(false, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(2100));
    settle(&mut harness);

    // And one started without Steam's launch options.
    *process.lock().unwrap() = Some(seen(false, false, "HOME=/home/someone"));
    running.store(true, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(2100));
    wait_for_label(&mut harness, "PROTON_USE_WOW64=1 did not reach the game.");
    running.store(false, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(2100));
    settle(&mut harness);

    // Kept: the installer opened again says the same, without the game running.
    let mut harness = Harness::builder()
        .with_size(egui::vec2(WINDOW[0], 1500.0))
        .build_ui_state(|ui, app: &mut InstallerApp| app.show(ui), game.launch(&game.locations()));
    settle(&mut harness);
    wait_for_label(&mut harness, "PROTON_USE_WOW64=1 did not reach the game.");
}

/// The letters on the header's tile and on the rings of the choice of what to install say what
/// they stand for under the pointer (the owner, 2026-12-03).
#[test]
fn the_emblem_letters_say_what_they_stand_for() {
    let game = TempGame::new();
    let mut harness = harness_over(game.launch(&game.locations()));
    harness.step();
    pick_flavor(&mut harness, "Community Patch only");
    harness.step();
    let bar = harness.get_by_label("Civilization 5 CP Launcher").rect();
    harness.hover_at(bar.center());
    harness.step();
    assert!(harness.query_by_label_contains("CP: Community Patch").is_some());

    pick_flavor(&mut harness, "Community Patch + Vox Populi + Enhanced User Interface");
    harness.step();
    let choice = harness.get_by_label(FLAVORS[0]).rect();
    harness.hover_at(egui::pos2(choice.left() + choice.height() / 2.0, choice.center().y));
    harness.step();
    assert!(harness.query_by_label_contains("VP: Vox Populi").is_some());
    assert!(harness.query_by_label_contains("EUI: Enhanced User Interface").is_some());
    // Over its words, the card says what the choice is instead.
    harness.hover_at(egui::pos2(choice.right() - 20.0, choice.center().y));
    harness.step();
    assert!(harness.query_by_label_contains("EUI: Enhanced User Interface.").is_some());
    assert!(harness.query_by_label_contains("Vox Populi: ").is_some());
    assert!(harness.query_by_label_contains("VP: Vox Populi").is_none());

    // Each edition's card says what it is, as Vox Populi's own README says it.
    let only = harness.get_by_label("Community Patch only").rect();
    harness.hover_at(only.center());
    // The popup's tip shows on the frame after the hover.
    harness.step();
    harness.step();
    assert!(harness.query_by_label_contains("but minimal gameplay changes").is_some());
    let vox = harness.get_by_label("Community Patch + Vox Populi").rect();
    harness.hover_at(vox.center());
    harness.step();
    harness.step();
    assert!(harness.query_by_label_contains("an entirely new Civilization V experience").is_some());
    assert!(harness.query_by_label_contains("but minimal gameplay changes").is_none());
    let options = egui_kittest::SnapshotOptions::new().max_failed_pixels(SNAPSHOT_PIXEL_SLACK);
    harness.snapshot_options("flavor_tooltip", &options);
}

/// A tooltip shows on the next frame the pointer is over its control - with no rest, as the
/// Civilopedia's do - over a greyed-out button as over one that works, and goes when the
/// pointer leaves.
#[test]
fn a_tooltip_shows_at_once_on_hover_enabled_or_not() {
    let game = TempGame::new();
    plant_steam_account(&game, "%command%");
    let mut harness = Harness::builder()
        .with_size(egui::vec2(WINDOW[0], 1500.0))
        .build_ui_state(
            |ui, app: &mut InstallerApp| app.show(ui),
            game.launch(&game.locations()),
        );
    settle(&mut harness);
    wait_for_label(&mut harness, "Linux: set up Proton");

    let sixty_four = harness.get_by_label("64-bit").rect();
    harness.hover_at(sixty_four.center());
    harness.step();
    assert!(
        harness
            .query_by_label_contains("The patch runs the game logic and draws the map")
            .is_some(),
        "the tooltip shows on the first frame of the hover"
    );
    assert!(
        harness
            .query_by_label_contains("It is a beta from separate developers")
            .is_some(),
        "and says what a player choosing the patch must know"
    );
    harness.run();
    let options = egui_kittest::SnapshotOptions::new().max_failed_pixels(SNAPSHOT_PIXEL_SLACK);
    harness.snapshot_options("tooltip", &options);

    // Undo cannot be used before anything is set up; it still says what it does.
    let undo = harness.get_by_label("Undo").rect();
    harness.hover_at(undo.center());
    harness.step();
    assert!(
        harness
            .query_by_label_contains("Puts the launch options back")
            .is_some(),
        "a greyed-out button's tooltip shows too"
    );
    assert!(
        harness
            .query_by_label_contains("The patch runs the game logic and draws the map")
            .is_none(),
        "the one before goes once the pointer leaves"
    );
}

/// A mod of the catalogue (ADR-0028): downloaded from the fold under the card into the MODS
/// folder, where it is listed with the player's mods. "Update" stands beside it only once its
/// author has another version - asked without a download - and then says what the update
/// means for saved games; the version before is taken back the same way. The download is the
/// placeholder's stand-in mod - the real ones have their own test in the sources crate.
#[test]
fn a_mod_of_the_catalogue_is_downloaded_updated_and_taken_back() {
    use std::sync::atomic::Ordering;
    let version = &placeholder::STAND_IN_MOD_VERSION;
    version.store(1, Ordering::SeqCst);
    // Whichever mod the catalogue lists first: the list changes, and this must not with it.
    let listed = civ5vp_core::catalogue().remove(0);
    let game = TempGame::new();
    fs::create_dir_all(game.mods_folder()).unwrap();
    let folder = |version: u32| game.mods_folder().join(format!("{} (v {version})", listed.name));
    // The authors asked several times a second, where a player's installer asks every half hour.
    let mut harness = harness_over(
        game.launch(&game.locations())
            .with_mod_updates_every(Duration::from_millis(150)),
    );
    harness.step();
    let offers_no_update = |harness: &mut Harness<'_, InstallerApp>| {
        harness.query_by_label(civ5vp_installer::UPDATE_MOD).is_none()
            && harness.query_by_label(civ5vp_installer::CHECK_MOD).is_none()
            && harness.query_by_label(civ5vp_installer::MOD_CHANGES).is_none()
    };
    assert!(offers_no_update(&mut harness));

    harness.get_by_label(civ5vp_installer::MODS_TO_DOWNLOAD).click_accesskit();
    let download = format!("{} {}", civ5vp_installer::DOWNLOAD_MOD, listed.name);
    wait_for_exact_label(&mut harness, &download);
    harness.get_by_label(&download).click_accesskit();
    wait_for_label(&mut harness, "is now in the MODS folder. Tick it to play with it.");
    assert_eq!(fs::read_to_string(folder(1).join("version.txt")).unwrap(), "1");
    // Listed with the player's mods now, no longer offered below - and with no "Update":
    // it is the newest there is (the owner took the button for news of a newer one,
    // 2026-12-01).
    assert!(harness.query_by_label(&download).is_none());
    for _ in 0..40 {
        std::thread::sleep(Duration::from_millis(25));
        harness.step();
        assert!(offers_no_update(&mut harness), "nothing newer, nothing offered");
    }

    // Its author brings out version 2, of a mod that affects saved games: seen without a
    // download, and only then is there an "Update".
    version.store(2, Ordering::SeqCst);
    wait_for_exact_label(&mut harness, civ5vp_installer::UPDATE_MOD);
    assert!(folder(1).is_dir(), "seen, not downloaded");
    // Beside it, what the new version changes: where its authors say it (owner, 2026-12-07).
    assert!(
        harness.query_by_label(civ5vp_installer::MOD_CHANGES).is_some(),
        "\"What is new\" beside the update"
    );
    harness.get_by_label(civ5vp_installer::UPDATE_MOD).click_accesskit();
    wait_for_label(&mut harness, "will not load with it");
    assert!(folder(2).is_dir());
    assert!(!folder(1).exists(), "never both in MODS: the game would list two");

    let revert = format!("{} 1", civ5vp_installer::REVERT_MOD);
    wait_for_exact_label(&mut harness, &revert);
    harness.get_by_label(&revert).click_accesskit();
    wait_for_label(&mut harness, "is back at version 1.");
    assert_eq!(fs::read_to_string(folder(1).join("version.txt")).unwrap(), "1");
    assert!(!folder(2).exists());
    // The version put back is not the newest, and the newest is the one kept beside it:
    // "Update" puts it back, the one button for it - no "Revert to version 2" beside it, which
    // did the same (owner, 2026-12-11).
    wait_for_exact_label(&mut harness, civ5vp_installer::UPDATE_MOD);
    let forward = format!("{} 2", civ5vp_installer::REVERT_MOD);
    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(25));
        harness.step();
        assert!(harness.query_by_label(&forward).is_none(), "one button, not two");
    }
    harness.get_by_label(civ5vp_installer::UPDATE_MOD).click_accesskit();
    wait_for_label(&mut harness, "is updated from version 1 to 2");
    assert_eq!(fs::read_to_string(folder(2).join("version.txt")).unwrap(), "2");
    assert!(!folder(1).exists());
    wait_for_exact_label(&mut harness, &revert);
    version.store(1, Ordering::SeqCst);
}

/// Step until `ready` holds, the reveal of a fold given time to finish; panic after 10 s.
fn wait_until(
    harness: &mut Harness<'_, InstallerApp>,
    what: &str,
    ready: impl Fn(&mut Harness<'_, InstallerApp>) -> bool,
) {
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while std::time::Instant::now() < deadline {
        harness.step();
        if ready(harness) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("never {what}; visible: {:?}", visible_labels(harness));
}

/// The mods to download, searched and folded: a search finds a mod by a plural, by what it is
/// about, with a typo; each kind folds away, and stays folded at the next start.
#[test]
fn the_mods_to_download_are_searched_and_their_kinds_folded() {
    let game = TempGame::new();
    fs::create_dir_all(game.mods_folder()).unwrap();
    let download = |name: &str| format!("{} {name}", civ5vp_installer::DOWNLOAD_MOD);
    let tree = download("UI - Promotion Tree for VP");
    let gandhi = download("Nuclear Gandhi icons");
    let tweaks = download("Misc Tweaks for VP");
    let shows = |harness: &mut Harness<'_, InstallerApp>, label: &str| {
        harness.query_by_label(label).is_some()
    };

    let mut harness = harness_over(game.launch(&game.locations()));
    harness.get_by_label(civ5vp_installer::MODS_TO_DOWNLOAD).click_accesskit();
    wait_for_exact_label(&mut harness, &tweaks);

    for (typed, found) in [("promotions", &tree), ("India", &gandhi), ("promtion", &tree)] {
        let field = harness.get_by_label(civ5vp_installer::SEARCH_MODS);
        field.focus();
        field.type_text(typed);
        wait_until(&mut harness, &format!("found by {typed:?}"), |harness| {
            shows(harness, found) && !shows(harness, &tweaks)
        });
        harness.get_by_label(civ5vp_installer::CLEAR_SEARCH).click_accesskit();
        wait_until(&mut harness, "every mod back", |harness| {
            shows(harness, &tweaks) && shows(harness, &tree)
        });
    }
    let field = harness.get_by_label(civ5vp_installer::SEARCH_MODS);
    field.focus();
    field.type_text("zulu");
    wait_for_label(&mut harness, "No mod to download matches \"zulu\".");
    harness.get_by_label(civ5vp_installer::CLEAR_SEARCH).click_accesskit();

    // Fun folded away: its mods go, the others stay.
    wait_for_exact_label(&mut harness, "Fun");
    harness.get_by_label("Fun").click_accesskit();
    wait_until(&mut harness, "Fun folded", |harness| {
        !shows(harness, &gandhi) && shows(harness, &tweaks)
    });
    drop(harness);

    // Still folded at the next start; and the search still finds what is folded.
    let mut harness = harness_over(game.launch(&game.locations()));
    harness.get_by_label(civ5vp_installer::MODS_TO_DOWNLOAD).click_accesskit();
    wait_for_exact_label(&mut harness, &tweaks);
    assert!(!shows(&mut harness, &gandhi), "remembered folded");
    harness.run();
    let options = egui_kittest::SnapshotOptions::new().max_failed_pixels(SNAPSHOT_PIXEL_SLACK);
    harness.snapshot_options("mods_to_download_folded", &options);
    let field = harness.get_by_label(civ5vp_installer::SEARCH_MODS);
    field.focus();
    field.type_text("gandhi");
    wait_for_exact_label(&mut harness, &gandhi);
    harness.run();
    harness.snapshot_options("mods_to_download_searched", &options);
}

/// The parts of a mod (ADR-0029): a mod of several database files has "Parts" beside its
/// name, and under it a tick for each. Unticking one takes its line out of the `.modinfo`,
/// and with it the parts that use what it adds; ticking everything again leaves the mod byte
/// for byte what it was. A made-up mod - the rule is the same for every mod.
#[test]
fn the_parts_of_a_mod_are_left_out_and_put_back() {
    let game = TempGame::new();
    let root = game.mods_folder().join("A Mod (v 3)");
    fs::create_dir_all(&root).unwrap();
    for (file, sql) in [
        ("Units.sql", "INSERT INTO Units (Type, Class) VALUES ('UNIT_NEW', 'UNITCLASS_WARRIOR');"),
        ("Promotions.sql", "INSERT INTO Unit_FreePromotions (UnitType, PromotionType) VALUES ('UNIT_NEW', 'PROMOTION_SHOCK_1');"),
        ("Costs.sql", "UPDATE Units SET Cost = 40 WHERE Type = 'UNIT_WARRIOR';"),
    ] {
        fs::write(root.join(file), sql).unwrap();
    }
    let modinfo = root.join("A Mod.modinfo");
    let came = "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
        <Mod id=\"aaaaaaaa-0000-0000-0000-0000000000a1\" version=\"3\">\n\
        \t<Properties>\n\t\t<Name>A Mod</Name>\n\t</Properties>\n\
        \t<Actions>\n\t\t<OnModActivated>\n\
        \t\t\t<UpdateDatabase>Units.sql</UpdateDatabase>\n\
        \t\t\t<UpdateDatabase>Promotions.sql</UpdateDatabase>\n\
        \t\t\t<UpdateDatabase>Costs.sql</UpdateDatabase>\n\
        \t\t</OnModActivated>\n\t</Actions>\n</Mod>\n";
    fs::write(&modinfo, came).unwrap();
    let runs = |file: &str| fs::read_to_string(&modinfo).unwrap().contains(file);
    let toggle = |parts: &str| format!("{}: {parts}, A Mod", civ5vp_installer::MOD_PARTS);

    let mut harness = harness_over(game.launch(&game.locations()));
    // Read off the thread that draws: there a moment after the list is.
    wait_for_exact_label(&mut harness, &toggle("3"));
    assert!(harness.query_by_label("Costs").is_none(), "folded until asked for");
    harness.get_by_label(&toggle("3")).click_accesskit();
    wait_for_exact_label(&mut harness, "Costs");

    // One nothing else uses goes out alone.
    harness.get_by_label("Costs").click_accesskit();
    wait_for_exact_label(&mut harness, &toggle("2 of 3"));
    assert!(!runs("Costs.sql") && runs("Units.sql") && runs("Promotions.sql"));
    assert!(root.join("Costs.sql").is_file(), "the file itself stays");
    assert!(!is_ticked(&mut harness, "Costs"));

    // One that another uses takes it along, and says so.
    harness.get_by_label("Units").click_accesskit();
    wait_for_exact_label(&mut harness, &toggle("0 of 3"));
    wait_for_label(&mut harness, "These were unticked too, because they use it: Promotions.");
    assert!(!runs("Units.sql") && !runs("Promotions.sql"));

    // And comes back with what it uses.
    harness.get_by_label("Promotions").click_accesskit();
    wait_for_exact_label(&mut harness, &toggle("2 of 3"));
    wait_for_label(&mut harness, "These were ticked too, because it uses them: Units.");
    harness.get_by_label("Costs").click_accesskit();
    wait_for_exact_label(&mut harness, &toggle("3"));
    assert_eq!(fs::read_to_string(&modinfo).unwrap(), came, "byte for byte what it was");
    assert_eq!(fs::read_dir(&root).unwrap().count(), 4, "and nothing left beside it");
}

/// The installer's releases as a test has them: what asking finds, set by the test, and what
/// was asked of them.
struct ReleasesOfATest {
    latest: std::sync::Mutex<civ5vp_installer::update::Latest>,
    updated_to: std::sync::Mutex<Vec<String>>,
    restarted: std::sync::atomic::AtomicBool,
}

impl civ5vp_installer::update::SelfUpdate for ReleasesOfATest {
    fn look(&self) -> civ5vp_installer::update::Latest {
        self.latest.lock().unwrap().clone()
    }

    fn can_update(&self) -> bool {
        true
    }

    fn update(
        &self,
        tag: &str,
        progress: &civ5vp_core::ProgressReporter,
    ) -> Result<(), civ5vp_installer::update::UpdateError> {
        progress.report(civ5vp_core::Stage::Fetch, "Downloading the new installer (1.0 MB).");
        self.updated_to.lock().unwrap().push(tag.to_owned());
        Ok(())
    }

    fn restart(&self) -> Result<(), String> {
        self.restarted.store(true, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    }

    fn page_of(&self, tag: &str) -> String {
        format!("https://example.invalid/releases/tag/{tag}")
    }
}

/// The installer's own new version (ADR-0030): what is said is what was found - "could not
/// ask" is never "the newest" - and nothing is downloaded or started without a click.
#[test]
fn the_installer_updates_itself_only_at_a_click_and_says_what_it_found() {
    use civ5vp_installer::update::Latest;
    use std::sync::atomic::Ordering;
    let game = TempGame::new();
    let releases = Arc::new(ReleasesOfATest {
        latest: std::sync::Mutex::new(Latest::Unknown {
            why: "offline".to_owned(),
        }),
        updated_to: std::sync::Mutex::new(Vec::new()),
        restarted: std::sync::atomic::AtomicBool::new(false),
    });
    let mut harness = harness_over(
        game.launch(&game.locations())
            .with_self_update(releases.clone())
            // Asked several times a second, where a player's installer asks every half hour.
            .with_installer_asked_every(Duration::from_millis(150)),
    );
    let news = "A newer installer (v9.9.9) is available.";

    // It could not be asked: said in About as that, with a way to ask again - and no news.
    harness.get_by_label("About and licences").click_accesskit();
    wait_for_label(&mut harness, "Could not check for a newer version");
    assert!(harness.query_by_label(civ5vp_installer::ASK_AGAIN).is_some());
    assert!(harness.query_by_label("This is the newest version.").is_none());
    assert!(harness.query_by_label(news).is_none());

    // Asked and answered: the newest.
    *releases.latest.lock().unwrap() = Latest::Newest;
    wait_for_exact_label(&mut harness, "This is the newest version.");
    assert!(harness.query_by_label(news).is_none());

    // Being published, its file not there yet: not offered.
    *releases.latest.lock().unwrap() = Latest::NotReady {
        tag: "v9.9.9".to_owned(),
    };
    wait_for_label(&mut harness, "v9.9.9 is on its way");
    assert!(harness.query_by_label(news).is_none());

    // There: said, with the button - and nothing done until it is pressed.
    *releases.latest.lock().unwrap() = Latest::Newer {
        tag: "v9.9.9".to_owned(),
    };
    wait_for_exact_label(&mut harness, news);
    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(25));
        harness.step();
    }
    assert!(releases.updated_to.lock().unwrap().is_empty(), "never by itself");

    harness
        .get_by_label(civ5vp_installer::UPDATE_INSTALLER)
        .click_accesskit();
    wait_for_label(&mut harness, "Updated to v9.9.9.");
    assert_eq!(*releases.updated_to.lock().unwrap(), ["v9.9.9"]);
    assert!(harness.query_by_label(news).is_none());
    assert!(!releases.restarted.load(Ordering::SeqCst), "nor started by itself");

    harness
        .get_by_label(civ5vp_installer::RESTART_INSTALLER)
        .click_accesskit();
    harness.step();
    assert!(releases.restarted.load(Ordering::SeqCst));
}

/// The links are in the top bar, right of the wordmark. A window too narrow for all four
/// shows the first, and the rest come in when the knob on the bar's lower rule is dragged.
#[test]
fn the_bars_links_scroll_by_the_knob_on_its_lower_rule() {
    use civ5vp_installer::links;
    let game = TempGame::new();
    let mut harness = harness_over(game.launch(&game.locations()));
    let rect_of = |harness: &Harness<'_, InstallerApp>, label: &str| harness.get_by_label(label).rect();
    let first = rect_of(&harness, links::VOX_POPULI_FORUM_LABEL);
    let last = rect_of(&harness, links::PATCH64_GITHUB_LABEL);
    assert!(first.right() < WINDOW[0], "the first link shows: {first:?}");
    assert!(last.left() > WINDOW[0], "the last is out of the window: {last:?}");
    assert!(first.top() < 80.0, "in the top bar: {first:?}");

    // The rule is two points under the cards; the knob begins where the first card does.
    let knob = egui::pos2(first.left() + 10.0, first.bottom() + 3.0);
    harness.event(egui::Event::PointerMoved(knob));
    harness.step();
    harness.event(egui::Event::PointerButton {
        pos: knob,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    harness.step();
    for step in 1..=10 {
        harness.event(egui::Event::PointerMoved(knob + egui::vec2(30.0 * step as f32, 0.0)));
        harness.step();
    }
    harness.event(egui::Event::PointerButton {
        pos: knob + egui::vec2(300.0, 0.0),
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    harness.step();
    harness.step();
    let last = rect_of(&harness, links::PATCH64_GITHUB_LABEL);
    assert!(last.right() <= WINDOW[0] + 1.0, "the last link is in the window: {last:?}");
}

/// A mod of the player's is removed from its row (ADR-0031): Remove asks first, Keep it
/// changes nothing, and Move to the trash hands its folder to the trash - here one of the
/// test's own, never the player's - and the list follows. Not on Windows, where Remove shows
/// the folder in Explorer instead.
#[cfg(not(windows))]
#[test]
fn a_mod_is_removed_to_the_trash_after_a_question() {
    let game = TempGame::new();
    let root = game.mods_folder().join("Quest Log (v 2.9)");
    fs::create_dir_all(&root).unwrap();
    fs::write(
        root.join("Quest Log.modinfo"),
        "<Mod id=\"aaaaaaaa-0000-0000-0000-0000000000b2\" version=\"2\">\
         <Properties><Name>Quest Log</Name></Properties></Mod>",
    )
    .unwrap();
    let trash = game.mods_folder().parent().unwrap().join("the-tests-trash");
    let into = trash.clone();
    let mut harness = harness_over(game.launch(&game.locations()).with_trash(Arc::new(
        move |path: &Path| {
            fs::create_dir_all(&into).unwrap();
            fs::rename(path, into.join(path.file_name().unwrap())).map_err(|error| error.to_string())
        },
    )));
    let remove = format!("{} Quest Log", civ5vp_installer::REMOVE_MOD);
    wait_for_exact_label(&mut harness, &remove);
    let question = "Move its folder, \"Quest Log (v 2.9)\", to the trash?";

    harness.get_by_label(&remove).click_accesskit();
    wait_for_label(&mut harness, question);
    harness.get_by_label(civ5vp_installer::KEEP_MOD).click_accesskit();
    harness.step();
    harness.step();
    assert!(harness.query_by_label_contains(question).is_none());
    assert!(root.join("Quest Log.modinfo").is_file(), "kept");

    harness.get_by_label(&remove).click_accesskit();
    wait_for_label(&mut harness, question);
    harness
        .get_by_label(civ5vp_installer::MOVE_MOD_TO_TRASH)
        .click_accesskit();
    wait_for_label(&mut harness, "is in the trash");
    assert!(!root.exists(), "out of MODS");
    assert!(trash.join("Quest Log (v 2.9)/Quest Log.modinfo").is_file(), "in the trash, whole");
    assert!(harness.query_by_label("Quest Log").is_none(), "gone from the list");
}

/// About opens with the installer's own repository, a card as the community's places are.
#[test]
fn about_opens_with_the_installers_repository() {
    let game = TempGame::new();
    let mut harness = harness_over(game.launch(&game.locations()));
    harness.get_by_label("About and licences").click_accesskit();
    settle(&mut harness);
    harness
        .get_by_label(civ5vp_installer::app::INSTALLER_GITHUB_LABEL)
        .click_accesskit();
    harness.step();
    let opened: Vec<String> = harness
        .output()
        .platform_output
        .commands
        .iter()
        .filter_map(|command| match command {
            egui::OutputCommand::OpenUrl(open) => Some(open.url.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(opened, [civ5vp_installer::update::REPOSITORY_URL]);
}

/// A Modpack in the game and no copy of the data of the game saved before it went in (the
/// installer's folder was cleared): the notice says to uninstall, and Uninstall is right
/// there in it, not under More options - and it uninstalls.
#[test]
fn a_modpack_in_the_way_is_uninstalled_from_the_notice() {
    let game = TempGame::new();
    plant_what_a_modpack_build_needs(&game);
    let pack = game.game_folder().join("Assets/DLC/VP_MODPACK");
    fs::create_dir_all(pack.join("Mods")).unwrap();
    fs::write(pack.join("Mods/left.lua"), "-- from before").unwrap();
    fs::create_dir_all(game.mods_folder().join("My Modmod")).unwrap();
    fs::write(
        game.mods_folder().join("My Modmod/My Modmod.modinfo"),
        "<Mod id=\"aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee\" version=\"1\"/>",
    )
    .unwrap();

    let mut harness = harness_over(game.launch(&game.locations()));
    harness.step();
    harness.get_by_label(MODPACK).click_accesskit();
    harness.step();
    pick_flavor(&mut harness, "Neither - only other mods, as a modpack");
    harness.step();
    harness.get_by_label("My Modmod").click_accesskit();
    harness.step();
    click_install(&mut harness);
    wait_for_label(&mut harness, "the game cannot make one while a modpack is installed");

    // The notice's, above the one under More options.
    harness
        .get_all_by_label("Uninstall")
        .next()
        .unwrap()
        .click_accesskit();
    for _ in 0..600 {
        harness.step();
        if !pack.exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(!pack.exists(), "the Modpack is uninstalled");
}

/// The mods catalogue fetched from the repository (ADR-0036): a mod added there is offered
/// at once, with no new installer - and a list that cannot be fetched leaves the one there is.
#[test]
fn a_mod_added_to_the_fetched_catalogue_is_offered() {
    let built_in = include_str!("../../../assets/mods-catalogue.txt");
    let at = built_in.find("revision = ").unwrap();
    let end = at + built_in[at..].find('\n').unwrap();
    let fetched = format!(
        "{}revision = 999{}\n[added-later]\nname = Added Later\nby = Someone\n\
         id = 11111111-2222-3333-4444-555555555555\ndownload = https://example.invalid/added.zip\n",
        &built_in[..at],
        &built_in[end..],
    );
    let game = TempGame::new();
    let mut harness = harness_over(
        game.launch(&game.locations())
            .with_catalogue_feed(std::sync::Arc::new(move || Ok(fetched.clone()))),
    );
    harness.step();
    harness.get_by_label(civ5vp_installer::MODS_TO_DOWNLOAD).click_accesskit();
    let added = format!("{} Added Later", civ5vp_installer::DOWNLOAD_MOD);
    wait_for_exact_label(&mut harness, &added);
    let first = civ5vp_core::catalogue().remove(0);
    harness.get_by_label(&format!("{} {}", civ5vp_installer::DOWNLOAD_MOD, first.name));

    // Unreachable: the built-in list, nothing lost.
    let game = TempGame::new();
    let mut harness = harness_over(
        game.launch(&game.locations())
            .with_catalogue_feed(std::sync::Arc::new(|| Err("no network".to_owned()))),
    );
    harness.step();
    harness.get_by_label(civ5vp_installer::MODS_TO_DOWNLOAD).click_accesskit();
    wait_for_exact_label(
        &mut harness,
        &format!("{} {}", civ5vp_installer::DOWNLOAD_MOD, first.name),
    );
    assert!(harness.query_by_label(&added).is_none());
}

/// A new release out while an older one is installed: the big button still reads Play and
/// starts what is installed - players press it to play, and an update can keep a game in
/// progress from loading - and the update is the smaller button under it (owner, 2026-12-02).
#[test]
fn a_new_release_does_not_take_the_play_button() {
    let mut harness = Harness::builder()
        .with_size(egui::Vec2::from(WINDOW))
        .build_ui_state(
            |ui, app: &mut InstallerApp| app.show(ui),
            InstallerApp::preview(Screen::NewRelease),
        );
    harness.run();
    let labels = visible_labels(&mut harness);
    assert!(labels.iter().any(|label| label == "Play"), "{labels:?}");
    let update = labels
        .iter()
        .find(|label| label.starts_with("Update to "))
        .unwrap_or_else(|| panic!("no update offered: {labels:?}"));
    assert_eq!(update, "Update to Release-5.2");
    assert!(
        !labels.iter().any(|label| label == "Play what is installed"),
        "one Play"
    );
}

/// A crash of the game, recent and not yet mentioned, is said under the card; "Make a bug
/// report" packs one zip into the installer's data folder, and the crash is not said again
/// (ADR-0037). The logging switch writes the game's settings.
#[test]
fn a_crash_is_said_and_a_bug_report_made() {
    let game = TempGame::new();
    let documents = game.documents_folder();
    fs::create_dir_all(documents.join("Logs")).unwrap();
    fs::write(documents.join("Logs/Lua.log"), "lua").unwrap();
    fs::write(documents.join("config.ini"), "LoggingEnabled = 0\n").unwrap();
    fs::create_dir_all(game.game_folder().join("crashlogs")).unwrap();
    fs::write(game.game_folder().join("crashlogs/CvMiniDump_1.dmp"), "dump").unwrap();

    let mut harness = harness_over(game.launch(&game.locations()));
    wait_for_label(&mut harness, "The game crashed");
    harness
        .get_by_label(civ5vp_installer::MAKE_BUG_REPORT)
        .click_accesskit();
    wait_for_label(&mut harness, "The report is in");
    let reports: Vec<_> = fs::read_dir(game.temp_path().join("app-data/bug-reports"))
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(reports.len(), 1, "{reports:?}");
    assert!(reports[0].starts_with("VP bug report ") && reports[0].ends_with(".zip"));
    assert!(harness.query_by_label_contains("The game crashed").is_none());
    // Its size beside it, and both places a report goes, in words and as links.
    let said = harness
        .get_by_label_contains("The report is in")
        .value()
        .unwrap_or_default();
    assert!(said.contains(".zip (") && said.contains(" MB). Attach it to a new issue"), "{said}");
    assert!(
        said.contains(&format!(
            "in '{}' for a problem with the launcher, in '{}' for a bug in Vox Populi",
            civ5vp_installer::LAUNCHER_ISSUES,
            civ5vp_installer::VOX_POPULI_ISSUES
        )),
        "{said}"
    );
    harness.get_by_label(civ5vp_installer::LAUNCHER_ISSUES);
    harness.get_by_label(civ5vp_installer::VOX_POPULI_ISSUES);

    harness.get_by_label(civ5vp_installer::BUG_LOGGING).click_accesskit();
    harness.step();
    let config = fs::read_to_string(documents.join("config.ini")).unwrap();
    assert!(config.contains("LoggingEnabled = 1") && config.contains("AILog = 1"), "{config}");

    // Told once: the next start says nothing of it.
    let mut again = harness_over(game.launch(&game.locations()));
    for _ in 0..10 {
        again.step();
    }
    assert!(again.query_by_label_contains("The game crashed").is_none());
}

/// What a report needs larger than GitHub takes by itself - two saves of a long game that do
/// not deflate, 25 MB - makes a report for a file host: the page says, in the colour of a
/// warning, that it is over the limit, its size above the limit as both are shown, and how to
/// send it instead (ADR-0037).
#[test]
fn a_bug_report_too_large_for_github_says_how_to_send_it() {
    let game = TempGame::new();
    let documents = game.documents_folder();
    let saves = documents.join("ModdedSaves/single/auto");
    fs::create_dir_all(&saves).unwrap();
    let mut seed = 0x2545_F491_4F6C_DD1D_u64;
    for save in ["before", "last"] {
        let noise: Vec<u8> = (0..12_500_000)
            .map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                (seed >> 24) as u8
            })
            .collect();
        fs::write(saves.join(format!("{save}.Civ5Save")), noise).unwrap();
    }
    fs::create_dir_all(game.game_folder().join("crashlogs")).unwrap();
    fs::write(game.game_folder().join("crashlogs/CvMiniDump_1.dmp"), "dump").unwrap();

    let mut harness = harness_over(game.launch(&game.locations()));
    wait_for_label(&mut harness, "The game crashed");
    harness
        .get_by_label(civ5vp_installer::MAKE_BUG_REPORT)
        .click_accesskit();
    // Packed twice - at its smallest, then for a file host - 25 MB that does not deflate takes
    // a debug build far longer than a label does: over 30 s with the other tests running.
    let deadline = std::time::Instant::now() + Duration::from_secs(300);
    while harness.query_all_by_label_contains("The report is in").next().is_none() {
        assert!(std::time::Instant::now() < deadline, "{:?}", visible_labels(&mut harness));
        harness.step();
        std::thread::sleep(Duration::from_millis(50));
    }
    let said = harness
        .get_by_label_contains("The report is in")
        .value()
        .unwrap_or_default();
    let limit = civ5vp_core::megabytes(civ5vp_core::BUG_REPORT_LIMIT);
    let over = format!(
        " MB): over the {limit} a report can have to be attached on GitHub, though it holds \
         only what a bug report needs."
    );
    assert!(said.contains(&over), "{said}");
    let size: f64 = said
        .split(".zip (")
        .nth(1)
        .and_then(|after| after.split(" MB)").next())
        .and_then(|size| size.parse().ok())
        .unwrap_or_else(|| panic!("no size: {said}"));
    let limit: f64 = limit.trim_end_matches(" MB").parse().unwrap();
    assert!(size > limit, "{size} MB is said over {limit} MB: {said}");
    for step in [
        "Make a new issue without it",
        "upload the zip to a file host",
        "send its link in a private message on the CivFanatics forums",
    ] {
        assert!(said.contains(step), "{step}: {said}");
    }
}

/// A file dropped on the window, as the desktop hands one over.
#[derive(Debug)]
struct Dropped(PathBuf);

impl egui::DroppedFile for Dropped {
    fn path(&self) -> &Path {
        &self.0
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        fs::read(&self.0).map_err(|error| error.to_string())
    }
}

/// A modpack shared for multiplayer (ADR-0038): built on one machine, shared as one file, the
/// file dropped on a friend's window - the friend's MODS folder gets the mod, the page the
/// choices, and the pack built from them has the same code.
#[test]
fn a_shared_modpack_is_built_the_same_on_a_friends_machine() {
    let plant_mod = |game: &TempGame| {
        fs::create_dir_all(game.mods_folder().join("My Modmod")).unwrap();
        fs::write(
            game.mods_folder().join("My Modmod/My Modmod.modinfo"),
            "<Mod id=\"aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee\" version=\"1\"/>",
        )
        .unwrap();
        fs::write(game.mods_folder().join("My Modmod/tweak.lua"), "-- mine").unwrap();
    };
    let sharer = TempGame::new();
    plant_what_a_modpack_build_needs(&sharer);
    plant_mod(&sharer);
    let mut harness = harness_over(sharer.launch(&sharer.locations()));
    harness.step();
    harness.get_by_label(MODPACK).click_accesskit();
    harness.step();
    pick_flavor(&mut harness, "Neither - only other mods, as a modpack");
    harness.step();
    harness.get_by_label("My Modmod").click_accesskit();
    harness.step();
    click_install(&mut harness);
    wait_for_label(&mut harness, "Done: the modpack is built.");
    harness
        .get_by_label(civ5vp_installer::MULTIPLAYER)
        .click_accesskit();
    wait_for_label(&mut harness, "Modpack code: ");
    let folders = civ5vp_core::GameFolders {
        mods: sharer.mods_folder(),
        dlc: sharer.game_folder().join("Assets/DLC"),
        text: sharer.documents_folder().join("Text"),
        game_root: sharer.game_folder(),
    };
    let code = civ5vp_core::modpack_code(&folders).unwrap().code;
    wait_for_label(&mut harness, &format!("Modpack code: {code}"));
    harness
        .get_by_label(civ5vp_installer::SHARE_MODPACK)
        .click_accesskit();
    wait_for_label(&mut harness, "The recipe is saved as ");
    let shared = sharer
        .temp_path()
        .join(format!("app-data/shared-modpacks/Vox Populi modpack recipe {code}.zip"));
    assert!(shared.is_file(), "{}", shared.display());

    let friend = TempGame::new();
    plant_what_a_modpack_build_needs(&friend);
    let mut harness = harness_over(friend.launch(&friend.locations()));
    harness.step();
    harness
        .input_mut()
        .dropped_files
        .push(std::sync::Arc::new(Dropped(shared)));
    wait_for_label(&mut harness, "Opened: the recipe's settings are now selected");
    assert_eq!(
        fs::read_to_string(friend.mods_folder().join("My Modmod/tweak.lua")).unwrap(),
        "-- mine"
    );
    // The mod listed, ticked, before the build: the list is read again off the drawing thread.
    wait_for_exact_label(&mut harness, "My Modmod");
    for _ in 0..20 {
        harness.step();
        std::thread::sleep(Duration::from_millis(10));
    }
    click_install(&mut harness);
    wait_for_label(&mut harness, "Done: the modpack is built.");
    wait_for_label(&mut harness, "It matches the recipe's code.");
    wait_for_label(&mut harness, &format!("Modpack code: {code}"));
    // Its "Press Build the modpack" note is done with once the codes match (seen in the
    // Windows VM, 2026-12-03: it stayed under "It matches the recipe's code.").
    assert!(
        harness.query_by_label_contains("Opened. Its settings").is_none(),
        "the note about opening stays after the codes match"
    );
}

/// A shared modpack opened by a friend with an older release installed (a player's report,
/// 2026-12-02): the big button reads "Build the modpack", as the note under Multiplayer says.
/// It read "Update to Release-5.2" over "Play what is installed", and nothing on the page said
/// that either one built the shared pack.
#[test]
fn a_shared_modpack_opened_over_an_older_release_is_built_from_the_big_button() {
    let configuration_text = |game: &TempGame, version: &str, mode| {
        let store = game.store();
        let mut settings = store.load().unwrap();
        settings.configuration = Some(civ5vp_core::InstallConfiguration {
            source: civ5vp_core::InstallationSource::UpstreamCache {
                version: civ5vp_core::Version::Release(version.to_owned()),
            },
            flavor: civ5vp_core::Flavor::CommunityPatch,
            forty_three_civs: civ5vp_core::FortyThreeCivs::Disabled,
            build_configuration: civ5vp_core::BuildConfiguration::Release,
            install_mode: mode,
            extra_mods: Vec::new(),
            luajit: LuaJitEngine::Stock,
            menu_theme: civ5vp_core::MenuTheme::Stock,
            dll_source: civ5vp_core::DllSource::ShippedWhenCurrent,
            patch64: civ5vp_core::Patch64Choice::ThirtyTwoBit,
        });
        store.save(&settings).unwrap();
        fs::read_to_string(store.settings_file()).unwrap()
    };
    let friend = TempGame::new();
    plant_what_a_modpack_build_needs(&friend);
    // A Community Patch modpack shared from the newest release, Release-5.2.
    let recipe = format!(
        "format = 1\ncode = ABCD-1234\n{}",
        configuration_text(&friend, "Release-5.2", civ5vp_core::InstallMode::Modpack)
    );
    let shared = friend.temp_path().join("Vox Populi modpack ABCD-1234.zip");
    civ5vp_installer::report_zip::write(
        &[civ5vp_core::ReportPart::Text {
            name: "modpack.txt".to_owned(),
            text: recipe,
        }],
        &shared,
    )
    .unwrap();
    // The friend has Release-5.1 in the game through the Mods menu, from when it was the
    // newest, and the page opens on the newest.
    let folders = civ5vp_core::GameFolders {
        mods: friend.mods_folder(),
        dlc: friend.game_folder().join("Assets/DLC"),
        text: friend.documents_folder().join("Text"),
        game_root: friend.game_folder(),
    };
    fs::create_dir_all(civ5vp_core::ClaimedFolder::CommunityPatch.path_in(&folders)).unwrap();
    let installed = configuration_text(&friend, "Release-5.1", civ5vp_core::InstallMode::Mods);
    fs::write(
        friend.temp_path().join("app-data/deployed.txt"),
        format!("{installed}mods-folder = {}\n", friend.mods_folder().display()),
    )
    .unwrap();
    configuration_text(&friend, "Release-5.2", civ5vp_core::InstallMode::Mods);
    let mut harness = harness_over(friend.launch(&friend.locations()));
    wait_for_label(&mut harness, "Update to Release-5.2");

    harness
        .input_mut()
        .dropped_files
        .push(std::sync::Arc::new(Dropped(shared)));
    wait_for_label(&mut harness, "Opened: the recipe's settings are now selected");
    wait_for_exact_label(&mut harness, "Build the modpack");
    let labels = visible_labels(&mut harness);
    assert!(
        !labels.iter().any(|label| label == "Play"),
        "the big button still plays the old install: {labels:?}"
    );
}

/// A shared modpack opened by a friend who has built a modpack of their own (a player's report,
/// 2026-12-02): the big button builds the shared one. It read Play over "Open the modpack", as
/// if the friend's pack were the shared one.
#[test]
fn a_shared_modpack_opened_over_a_friends_own_modpack_is_built_from_the_big_button() {
    let plant = |game: &TempGame, name: &str, id: &str| {
        fs::create_dir_all(game.mods_folder().join(name)).unwrap();
        fs::write(
            game.mods_folder().join(format!("{name}/{name}.modinfo")),
            format!("<Mod id=\"{id}\" version=\"1\"/>"),
        )
        .unwrap();
        fs::write(game.mods_folder().join(format!("{name}/tweak.lua")), name).unwrap();
    };
    let build_with = |game: &TempGame, name: &str| {
        let mut harness = harness_over(game.launch(&game.locations()));
        harness.step();
        harness.get_by_label(MODPACK).click_accesskit();
        harness.step();
        pick_flavor(&mut harness, "Neither - only other mods, as a modpack");
        harness.step();
        harness.get_by_label(name).click_accesskit();
        harness.step();
        click_install(&mut harness);
        wait_for_label(&mut harness, "Done: the modpack is built.");
        harness
    };
    let sharer = TempGame::new();
    plant_what_a_modpack_build_needs(&sharer);
    plant(&sharer, "Common Mod", "11111111-2222-3333-4444-555555555555");
    plant(&sharer, "Shared Mod", "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee");
    let mut harness = harness_over(sharer.launch(&sharer.locations()));
    harness.step();
    harness.get_by_label(MODPACK).click_accesskit();
    harness.step();
    pick_flavor(&mut harness, "Neither - only other mods, as a modpack");
    harness.step();
    harness.get_by_label("Common Mod").click_accesskit();
    harness.step();
    harness.get_by_label("Shared Mod").click_accesskit();
    harness.step();
    click_install(&mut harness);
    wait_for_label(&mut harness, "Done: the modpack is built.");
    harness
        .get_by_label(civ5vp_installer::MULTIPLAYER)
        .click_accesskit();
    wait_for_label(&mut harness, "Modpack code: ");
    harness
        .get_by_label(civ5vp_installer::SHARE_MODPACK)
        .click_accesskit();
    wait_for_label(&mut harness, "The recipe is saved as ");
    let shared = fs::read_dir(sharer.temp_path().join("app-data/shared-modpacks"))
        .unwrap()
        .flatten()
        .map(|entry| entry.path())
        .next()
        .unwrap();

    // The friend has the one mod they have in common, and a pack built with it.
    let friend = TempGame::new();
    plant_what_a_modpack_build_needs(&friend);
    plant(&friend, "Common Mod", "11111111-2222-3333-4444-555555555555");
    drop(build_with(&friend, "Common Mod"));
    let mut harness = harness_over(friend.launch(&friend.locations()));
    wait_for_exact_label(&mut harness, "Play");
    harness
        .input_mut()
        .dropped_files
        .push(std::sync::Arc::new(Dropped(shared)));
    wait_for_label(&mut harness, "Opened: the recipe's settings are now selected");
    for _ in 0..20 {
        harness.step();
        std::thread::sleep(Duration::from_millis(10));
    }
    let labels = visible_labels(&mut harness);
    assert!(
        !labels.iter().any(|label| label == "Play"),
        "the friend's own pack taken for the shared one: {labels:?}"
    );
    click_install(&mut harness);
    wait_for_label(&mut harness, "Done: the modpack is built.");
    wait_for_label(&mut harness, "It matches the recipe's code.");
}

/// A shared modpack opened over a pack of the same choices but other contents (a player's
/// report, 2026-12-02): the code says it, not the choices - the big button builds the shared
/// pack. It read Play: the launcher took the recipe for the pack already in the game, though
/// the two codes differed.
#[test]
fn a_shared_modpack_opened_over_the_same_choices_with_other_contents_is_built() {
    let plant = |game: &TempGame| {
        fs::create_dir_all(game.mods_folder().join("Common Mod")).unwrap();
        fs::write(
            game.mods_folder().join("Common Mod/Common Mod.modinfo"),
            "<Mod id=\"11111111-2222-3333-4444-555555555555\" version=\"1\"/>",
        )
        .unwrap();
        fs::write(game.mods_folder().join("Common Mod/tweak.lua"), "-- common").unwrap();
    };
    let build = |game: &TempGame| {
        let mut harness = harness_over(game.launch(&game.locations()));
        harness.step();
        harness.get_by_label(MODPACK).click_accesskit();
        harness.step();
        pick_flavor(&mut harness, "Neither - only other mods, as a modpack");
        harness.step();
        harness.get_by_label("Common Mod").click_accesskit();
        harness.step();
        click_install(&mut harness);
        wait_for_label(&mut harness, "Done: the modpack is built.");
        harness
    };
    let sharer = TempGame::new();
    plant_what_a_modpack_build_needs(&sharer);
    plant(&sharer);
    let mut harness = build(&sharer);
    harness
        .get_by_label(civ5vp_installer::MULTIPLAYER)
        .click_accesskit();
    wait_for_label(&mut harness, "Modpack code: ");
    harness
        .get_by_label(civ5vp_installer::SHARE_MODPACK)
        .click_accesskit();
    wait_for_label(&mut harness, "The recipe is saved as ");
    let shared = fs::read_dir(sharer.temp_path().join("app-data/shared-modpacks"))
        .unwrap()
        .flatten()
        .map(|entry| entry.path())
        .next()
        .unwrap();

    // The friend built the same choices, and their pack came out otherwise.
    let friend = TempGame::new();
    plant_what_a_modpack_build_needs(&friend);
    plant(&friend);
    drop(build(&friend));
    let folders = civ5vp_core::GameFolders {
        mods: friend.mods_folder(),
        dlc: friend.game_folder().join("Assets/DLC"),
        text: friend.documents_folder().join("Text"),
        game_root: friend.game_folder(),
    };
    let pack = civ5vp_core::ClaimedFolder::Modpack.path_in(&folders);
    fs::write(pack.join("otherwise.txt"), "built otherwise").unwrap();
    let mut harness = harness_over(friend.launch(&friend.locations()));
    wait_for_exact_label(&mut harness, "Play");
    harness
        .input_mut()
        .dropped_files
        .push(std::sync::Arc::new(Dropped(shared)));
    wait_for_label(&mut harness, "Opened: the recipe's settings are now selected");
    wait_for_exact_label(&mut harness, "Build the modpack");
    assert!(
        !visible_labels(&mut harness).iter().any(|label| label == "Play"),
        "the recipe taken for the pack in the game"
    );
    // A build that stops before it writes the game is not the shared pack built: the button
    // still builds it, where it went back to Play over the pack that is not the shared one
    // (found 2026-12-05). A mod file it cannot read stops it while the pack is put together.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let unreadable = friend.mods_folder().join("Common Mod/tweak.lua");
        fs::set_permissions(&unreadable, fs::Permissions::from_mode(0o000)).unwrap();
        click_install(&mut harness);
        wait_for_label(&mut harness, "Copy details");
        assert!(harness.query_by_label_contains("Done: the modpack is built.").is_none());
        fs::set_permissions(&unreadable, fs::Permissions::from_mode(0o644)).unwrap();
        wait_for_exact_label(&mut harness, "Build the modpack");
        assert!(
            !visible_labels(&mut harness).iter().any(|label| label == "Play"),
            "a failed build is not the shared pack built"
        );
    }
    click_install(&mut harness);
    wait_for_label(&mut harness, "Done: the modpack is built.");
    wait_for_label(&mut harness, "It matches the recipe's code.");
    wait_for_exact_label(&mut harness, "Play");
}

/// A shared modpack from a game with other DLC (two players' packs, 2026-12-02: the same
/// recipe, and three map packs in one game only): the pack carries the game's database, so
/// the codes cannot match - the page says which DLC differ and offers no build that cannot help.
#[test]
fn a_shared_modpack_from_a_game_with_other_dlc_says_so_and_keeps_play() {
    let plant = |game: &TempGame| {
        fs::create_dir_all(game.mods_folder().join("Common Mod")).unwrap();
        fs::write(
            game.mods_folder().join("Common Mod/Common Mod.modinfo"),
            "<Mod id=\"11111111-2222-3333-4444-555555555555\" version=\"1\"/>",
        )
        .unwrap();
        fs::write(game.mods_folder().join("Common Mod/tweak.lua"), "-- common").unwrap();
    };
    let build = |game: &TempGame| {
        let mut harness = harness_over(game.launch(&game.locations()));
        harness.step();
        harness.get_by_label(MODPACK).click_accesskit();
        harness.step();
        pick_flavor(&mut harness, "Neither - only other mods, as a modpack");
        harness.step();
        harness.get_by_label("Common Mod").click_accesskit();
        harness.step();
        click_install(&mut harness);
        wait_for_label(&mut harness, "Done: the modpack is built.");
        harness
    };
    let sharer = TempGame::new();
    plant_what_a_modpack_build_needs(&sharer);
    plant(&sharer);
    let mut harness = build(&sharer);
    harness
        .get_by_label(civ5vp_installer::MULTIPLAYER)
        .click_accesskit();
    wait_for_label(&mut harness, "Modpack code: ");
    harness
        .get_by_label(civ5vp_installer::SHARE_MODPACK)
        .click_accesskit();
    wait_for_label(&mut harness, "The recipe is saved as ");
    let shared = fs::read_dir(sharer.temp_path().join("app-data/shared-modpacks"))
        .unwrap()
        .flatten()
        .map(|entry| entry.path())
        .next()
        .unwrap();

    // The friend built the same choices, and their pack came out otherwise.
    let friend = TempGame::new();
    plant_what_a_modpack_build_needs(&friend);
    plant(&friend);
    drop(build(&friend));
    let folders = civ5vp_core::GameFolders {
        mods: friend.mods_folder(),
        dlc: friend.game_folder().join("Assets/DLC"),
        text: friend.documents_folder().join("Text"),
        game_root: friend.game_folder(),
    };
    let pack = civ5vp_core::ClaimedFolder::Modpack.path_in(&folders);
    // What a civilization DLC does to the friend's pack: its rows in the database dump.
    fs::write(pack.join("otherwise.txt"), "built otherwise").unwrap();
    fs::create_dir_all(friend.game_folder().join("Assets/DLC/DLC_05")).unwrap();
    let mut harness = harness_over(friend.launch(&friend.locations()));
    wait_for_exact_label(&mut harness, "Play");
    harness
        .input_mut()
        .dropped_files
        .push(std::sync::Arc::new(Dropped(shared)));
    wait_for_label(&mut harness, "Opened: the recipe's settings are now selected");
    wait_for_label(&mut harness, "It was built with other DLC.");
    wait_for_label(&mut harness, "Yours also has Korea.");
    wait_for_label(&mut harness, "the DLC differ");
    // No build can make the codes match: the big button stays Play.
    wait_for_exact_label(&mut harness, "Play");
    assert!(
        harness.query_by_label("Build the modpack").is_none(),
        "a build offered that cannot help"
    );
}

/// A shared modpack from a game with other map packs (a group's packs, 2026-12-13: one player
/// had bought the DLC bit by bit and lacked two map packs): the pack is the same with them or
/// without (ADR-0045), so the codes match, and the page says only to pick a map all have.
#[test]
fn a_shared_modpack_from_a_game_with_other_map_packs_matches_and_says_which_maps() {
    let plant = |game: &TempGame| {
        fs::create_dir_all(game.mods_folder().join("Common Mod")).unwrap();
        fs::write(
            game.mods_folder().join("Common Mod/Common Mod.modinfo"),
            "<Mod id=\"11111111-2222-3333-4444-555555555555\" version=\"1\"/>",
        )
        .unwrap();
        fs::write(game.mods_folder().join("Common Mod/tweak.lua"), "-- common").unwrap();
    };
    let build = |game: &TempGame| {
        let mut harness = harness_over(game.launch(&game.locations()));
        harness.step();
        harness.get_by_label(MODPACK).click_accesskit();
        harness.step();
        pick_flavor(&mut harness, "Neither - only other mods, as a modpack");
        harness.step();
        harness.get_by_label("Common Mod").click_accesskit();
        harness.step();
        click_install(&mut harness);
        wait_for_label(&mut harness, "Done: the modpack is built.");
        harness
    };
    let sharer = TempGame::new();
    plant_what_a_modpack_build_needs(&sharer);
    plant(&sharer);
    let mut harness = build(&sharer);
    harness
        .get_by_label(civ5vp_installer::MULTIPLAYER)
        .click_accesskit();
    wait_for_label(&mut harness, "Modpack code: ");
    harness
        .get_by_label(civ5vp_installer::SHARE_MODPACK)
        .click_accesskit();
    wait_for_label(&mut harness, "The recipe is saved as ");
    let shared = fs::read_dir(sharer.temp_path().join("app-data/shared-modpacks"))
        .unwrap()
        .flatten()
        .map(|entry| entry.path())
        .next()
        .unwrap();

    let friend = TempGame::new();
    plant_what_a_modpack_build_needs(&friend);
    plant(&friend);
    fs::create_dir_all(friend.game_folder().join("Assets/DLC/DLC_SP_Maps_2")).unwrap();
    drop(build(&friend));
    let mut harness = harness_over(friend.launch(&friend.locations()));
    wait_for_exact_label(&mut harness, "Play");
    harness
        .input_mut()
        .dropped_files
        .push(std::sync::Arc::new(Dropped(shared)));
    wait_for_label(
        &mut harness,
        "The map packs differ: Yours also has a map pack (DLC_SP_Maps_2). The code does not \
         depend on them, but pick a map all of you have.",
    );
    wait_for_label(&mut harness, "It matches the recipe's code.");
    assert!(harness.query_by_label_contains("the DLC differ").is_none());
}

/// A shared modpack from a game in another language (owner, 2026-12-08): the code leaves the
/// game's text out, so the two packs match, and the page says the two languages beside it.
#[test]
fn a_shared_modpack_from_a_game_in_another_language_matches_and_says_so() {
    let build = |game: &TempGame, language: &str| {
        fs::write(
            game.documents_folder().join("config.ini"),
            format!("[Game]\nLanguage = {language}\n"),
        )
        .unwrap();
        fs::create_dir_all(game.mods_folder().join("Common Mod")).unwrap();
        fs::write(
            game.mods_folder().join("Common Mod/Common Mod.modinfo"),
            "<Mod id=\"11111111-2222-3333-4444-555555555555\" version=\"1\"/>",
        )
        .unwrap();
        let mut harness = harness_over(game.launch(&game.locations()));
        harness.step();
        harness.get_by_label(MODPACK).click_accesskit();
        harness.step();
        pick_flavor(&mut harness, "Neither - only other mods, as a modpack");
        harness.step();
        harness.get_by_label("Common Mod").click_accesskit();
        harness.step();
        click_install(&mut harness);
        wait_for_label(&mut harness, "Done: the modpack is built.");
        harness
    };
    let sharer = TempGame::new();
    plant_what_a_modpack_build_needs(&sharer);
    let mut harness = build(&sharer, "en_US");
    harness
        .get_by_label(civ5vp_installer::MULTIPLAYER)
        .click_accesskit();
    wait_for_label(&mut harness, "· game in English");
    harness
        .get_by_label(civ5vp_installer::SHARE_MODPACK)
        .click_accesskit();
    wait_for_label(&mut harness, "The recipe is saved as ");
    let shared = fs::read_dir(sharer.temp_path().join("app-data/shared-modpacks"))
        .unwrap()
        .flatten()
        .map(|entry| entry.path())
        .next()
        .unwrap();

    let friend = TempGame::new();
    plant_what_a_modpack_build_needs(&friend);
    drop(build(&friend, "pl_PL"));
    let folders = civ5vp_core::GameFolders {
        mods: friend.mods_folder(),
        dlc: friend.game_folder().join("Assets/DLC"),
        text: friend.documents_folder().join("Text"),
        game_root: friend.game_folder(),
    };
    let pack = civ5vp_core::ClaimedFolder::Modpack.path_in(&folders);
    // What the language does to the friend's pack: its text, and its own text file stood in.
    fs::write(pack.join("Override/CIV5Units_Mongol.xml"), "<GameData>Miasto</GameData>").unwrap();
    fs::write(pack.join("Override/Polish.xml"), "").unwrap();
    let mut harness = harness_over(friend.launch(&friend.locations()));
    wait_for_exact_label(&mut harness, "Play");
    harness
        .input_mut()
        .dropped_files
        .push(std::sync::Arc::new(Dropped(shared)));
    // Matched at once: the friend built the same choices, so no note says to build.
    wait_for_label(&mut harness, "· game in Polish");
    wait_for_label(&mut harness, "It matches the recipe's code.");
    wait_for_label(&mut harness, "The recipe's game is in English, yours in Polish.");
    wait_for_exact_label(&mut harness, "Play");
}

/// A built modpack dropped where a recipe goes: called what it is, with what to ask for
/// instead, and refused before it is unpacked - a built pack is hundreds of megabytes (owner,
/// 2026-12-07). A zip with something else in it says a recipe has a modpack.txt.
#[test]
fn a_built_modpack_is_refused_as_one_before_it_is_unpacked() {
    let game = TempGame::new();
    let built = game.temp_path().join("VP modpack.zip");
    civ5vp_installer::report_zip::write(
        &[
            civ5vp_core::ReportPart::Text {
                name: "VP_MODPACK/MPModsPack.Civ5Pkg".to_owned(),
                text: "<Civ5Package/>".to_owned(),
            },
            civ5vp_core::ReportPart::Text {
                name: "VP_MODPACK/Mods/(1) Community Patch/CvGameCore_Expansion2.dll".to_owned(),
                text: "a DLL".to_owned(),
            },
        ],
        &built,
    )
    .unwrap();
    let mut harness = harness_over(game.launch(&game.locations()));
    harness.step();
    harness
        .input_mut()
        .dropped_files
        .push(std::sync::Arc::new(Dropped(built)));
    wait_for_label(&mut harness, "This is a built modpack, not a recipe.");
    assert!(
        !game.temp_path().join("app-data/shared-modpack-opened").exists(),
        "nothing was unpacked"
    );

    let other = game.temp_path().join("photos.zip");
    civ5vp_installer::report_zip::write(
        &[civ5vp_core::ReportPart::Text {
            name: "holiday.txt".to_owned(),
            text: "sun".to_owned(),
        }],
        &other,
    )
    .unwrap();
    harness
        .input_mut()
        .dropped_files
        .push(std::sync::Arc::new(Dropped(other)));
    wait_for_label(&mut harness, "This is not a modpack recipe from Vox Populi Launcher");
}

/// A file that is not a recipe, dropped on the window: refused, in words that say what to ask
/// for - not a silence (ADR-0038).
#[test]
fn a_file_that_is_not_a_shared_modpack_is_refused_with_what_to_do() {
    let game = TempGame::new();
    let picture = game.temp_path().join("picture.png");
    fs::write(&picture, "not an archive").unwrap();
    let mut harness = harness_over(game.launch(&game.locations()));
    harness.step();
    harness
        .input_mut()
        .dropped_files
        .push(std::sync::Arc::new(Dropped(picture)));
    wait_for_label(&mut harness, "This is not a .zip or .7z file.");
}

/// The patch's extras are not missed: choosing 64-bit puts its main switches right under the
/// choice, on the first screen - a fold at the foot of the page went unseen (owner,
/// 2026-12-10). A tick there is written into VP64Options.ini as the full list writes it, and
/// "All 64-bit options" opens that list. With 32-bit, none of it is there.
#[test]
fn choosing_64_bit_shows_the_patchs_main_switches_under_it() {
    let game = TempGame::new();
    let mut harness = harness_over(game.launch(&game.locations()));
    wait_for_label(&mut harness, civ5vp_installer::SIXTY_FOUR_BIT_CHOICE);
    assert!(harness.query_by_label("Visual additions").is_none(), "nothing until 64-bit");

    choose_64_bit(&mut harness);
    wait_for_exact_label(&mut harness, "Visual additions");
    harness.get_by_label("Bugfixes");
    assert!(
        harness.query_by_label("Quick combat animations").is_none(),
        "the full list stays folded until asked for"
    );

    harness.get_by_label("Visual additions").click_accesskit();
    for _ in 0..10 {
        harness.step();
    }
    let written = fs::read_to_string(game.documents_folder().join("VP64Options.ini")).unwrap();
    assert!(written.contains("EnableVisualAdditions = 1"), "{written}");
    assert!(is_ticked(&mut harness, "Visual additions"));

    harness
        .get_by_label(civ5vp_installer::ALL_PATCH64_OPTIONS)
        .click_accesskit();
    wait_for_exact_label(&mut harness, "Quick combat animations");

    harness
        .get_by_label(civ5vp_installer::THIRTY_TWO_BIT_CHOICE)
        .click_accesskit();
    for _ in 0..30 {
        harness.step();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(harness.query_by_label("Visual additions").is_none());
}

/// A main switch of the patch is a gate: only the parts under it that are ticked are used, and
/// the patch ships Visual additions' parts off - so a tick on the switch alone changed nothing,
/// with the parts a scroll away (owner, 2026-12-11). Ticked, its parts open right under the
/// row, said to be off while they are; each tick there is written as the full list writes it;
/// the toggle says how many are on and folds them; unticked, they go and keep their values.
#[test]
fn a_main_switch_of_the_patch_opens_its_parts_under_it() {
    let game = TempGame::new();
    let mut harness = harness_over(game.launch(&game.locations()));
    wait_for_label(&mut harness, civ5vp_installer::SIXTY_FOUR_BIT_CHOICE);
    choose_64_bit(&mut harness);
    wait_for_exact_label(&mut harness, "Visual additions");
    // Bugfixes ships on, its parts on: said, and folded.
    wait_for_exact_label(&mut harness, "Bugfixes: 1 of 1 on");
    assert!(harness.query_by_label("Aircraft shown at their base after a move").is_none());
    assert!(harness.query_by_label("Quick combat animations").is_none());

    harness.get_by_label("Visual additions").click_accesskit();
    wait_for_exact_label(&mut harness, "Quick combat animations");
    wait_for_exact_label(&mut harness, "Visual additions: 0 of 1 on");
    assert!(
        harness
            .query_all_by_label_contains("so Visual additions changes nothing")
            .next()
            .is_some(),
        "a switch with every part off says so: {:?}",
        visible_labels(&mut harness)
    );

    harness.get_by_label("Quick combat animations").click_accesskit();
    wait_for_exact_label(&mut harness, "Visual additions: 1 of 1 on");
    let options = game.documents_folder().join("VP64Options.ini");
    let written = fs::read_to_string(&options).unwrap();
    assert!(written.contains("QuickCombatAnimations = 1"), "{written}");
    assert!(written.contains("EnableVisualAdditions = 1"), "{written}");
    assert!(
        harness
            .query_all_by_label_contains("so Visual additions changes nothing")
            .next()
            .is_none()
    );

    // The toggle folds them, and opens them again.
    harness.get_by_label("Visual additions: 1 of 1 on").click_accesskit();
    for _ in 0..30 {
        harness.step();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(harness.query_by_label("Quick combat animations").is_none());
    harness.get_by_label("Visual additions: 1 of 1 on").click_accesskit();
    wait_for_exact_label(&mut harness, "Quick combat animations");

    // Unticked: the parts go, and keep what they were set to.
    harness.get_by_label("Visual additions").click_accesskit();
    for _ in 0..30 {
        harness.step();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(harness.query_by_label("Quick combat animations").is_none());
    assert!(harness.query_by_label("Visual additions: 1 of 1 on").is_none());
    let written = fs::read_to_string(&options).unwrap();
    assert!(written.contains("EnableVisualAdditions = 0"), "{written}");
    assert!(written.contains("QuickCombatAnimations = 1"), "{written}");
}

/// A modpack build stopped by a copy of the game data that holds part of the Community Patch
/// says the step to take, and hovering the message shows every step that takes a new copy
/// (owner, 2026-12-02; ADR-0046).
#[test]
fn hovering_a_failure_shows_what_can_fix_it() {
    let mut harness = Harness::builder()
        .with_size(egui::Vec2::from(WINDOW))
        .build_ui_state(
            |ui, app: &mut InstallerApp| app.show(ui),
            InstallerApp::preview(Screen::BaseHoldsTheCommunityPatch),
        );
    harness.run();
    assert!(harness
        .query_by_label_contains("Start Civilization V once without mods")
        .is_none());
    harness
        .get_by_label_contains("Press 'Clear stored data'")
        .hover();
    for _ in 0..30 {
        harness.step();
        std::thread::sleep(Duration::from_millis(20));
    }
    harness.get_by_label_contains("Start Civilization V once without mods");
}

/// The main button's frames turn into line as an install runs, by the share of last time's
/// length gone, and stay in line once it finishes (owner, 2026-12-02). The length is
/// remembered for the next install of the same.
#[test]
fn an_install_turns_the_frames_into_line_and_leaves_them_there() {
    use civ5vp_installer::deco::frames_in_line;
    let game = TempGame::new();
    let mut harness = harness_over(game.launch(&game.locations()));
    harness.step();
    assert!(frames_in_line(&harness.ctx) < 0.01, "at rest before anything is installed");

    enter_dev_mode(&mut harness, &miniature_repo().display().to_string());
    pick_flavor(&mut harness, "Community Patch only");
    click_install(&mut harness);
    wait_for_the_install_to_finish(&mut harness);
    for _ in 0..60 {
        harness.step();
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        frames_in_line(&harness.ctx) > 0.99,
        "in line after the install, not {}",
        frames_in_line(&harness.ctx)
    );
    let times = fs::read_to_string(game.temp_path().join("app-data/install-times.txt")).unwrap();
    assert_eq!(times.lines().count(), 1, "{times}");
}

/// A player who installed "Latest release" is offered the next one when it comes out. The
/// settings remembered the tag "Latest release" named, and the page reopened on that tag as
/// a Release picked by name: installed and picked agreed, the button read Play, and no newer
/// Release was ever offered (found 2026-12-05). A Release picked by name stays where it is.
#[test]
fn a_newer_release_is_offered_to_a_player_who_followed_the_newest() {
    for follows in [true, false] {
        let game = TempGame::new();
        let store = game.store();
        let mut settings = store.load().unwrap();
        settings.game_installation = Some(game.game_folder());
        settings.documents_folder = Some(game.documents_folder());
        settings.follows_newest_release = follows;
        settings.configuration = Some(civ5vp_core::InstallConfiguration {
            source: civ5vp_core::InstallationSource::UpstreamCache {
                version: civ5vp_core::Version::Release("Release-5.1".to_owned()),
            },
            flavor: civ5vp_core::Flavor::CommunityPatch,
            forty_three_civs: civ5vp_core::FortyThreeCivs::Disabled,
            build_configuration: civ5vp_core::BuildConfiguration::Release,
            install_mode: civ5vp_core::InstallMode::Mods,
            extra_mods: Vec::new(),
            luajit: LuaJitEngine::Stock,
            menu_theme: civ5vp_core::MenuTheme::Stock,
            dll_source: civ5vp_core::DllSource::ShippedWhenCurrent,
            patch64: civ5vp_core::Patch64Choice::ThirtyTwoBit,
        });
        store.save(&settings).unwrap();
        // Release-5.1 is what is in the game.
        let folders = civ5vp_core::GameFolders {
            mods: game.mods_folder(),
            dlc: game.game_folder().join("Assets/DLC"),
            text: game.documents_folder().join("Text"),
            game_root: game.game_folder(),
        };
        fs::create_dir_all(civ5vp_core::ClaimedFolder::CommunityPatch.path_in(&folders)).unwrap();
        let installed = fs::read_to_string(store.settings_file()).unwrap();
        fs::write(
            game.temp_path().join("app-data/deployed.txt"),
            format!("{installed}mods-folder = {}\n", game.mods_folder().display()),
        )
        .unwrap();

        let mut harness = harness_over(game.launch(&game.locations()));
        if follows {
            wait_for_label(&mut harness, "Update to Release-5.2");
            wait_for_combo_value(&mut harness, "Latest Release-5.2");
            assert!(visible_labels(&mut harness).iter().any(|label| label == "Play"));
        } else {
            wait_for_combo_value(&mut harness, "Release-5.1");
            wait_for_exact_label(&mut harness, "Play");
            assert!(
                harness.query_all_by_label_contains("Update to").next().is_none(),
                "a Release picked by name is not moved"
            );
        }
    }
}

/// The bug-logging switch waits for the game to close in Dev mode too: Dev mode lets an install
/// redeploy into a running game, but the game writes config.ini back when it closes, and the
/// switch wrote it under the running game - the developer then had no logs (found 2026-12-05).
#[test]
fn bug_logging_waits_for_the_game_in_dev_mode_too() {
    use std::sync::atomic::Ordering;
    let game = TempGame::new();
    let documents = game.documents_folder();
    fs::write(documents.join("config.ini"), "LoggingEnabled = 0\n").unwrap();
    let (launcher, _, running) = recording_launcher();
    let mut harness = Harness::builder()
        .with_size(egui::vec2(WINDOW[0], 1500.0))
        .build_ui_state(
            |ui, app: &mut InstallerApp| app.show(ui),
            game.launch(&game.locations()).with_game_launcher(launcher),
        );
    settle(&mut harness);
    enter_dev_mode(&mut harness, &game.temp_path().join("checkout").display().to_string());
    running.store(true, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(2100));
    settle(&mut harness);
    harness.get_by_label("Report a bug").click_accesskit();
    settle(&mut harness);
    harness.get_by_label(civ5vp_installer::BUG_LOGGING).click_accesskit();
    settle(&mut harness);
    assert_eq!(
        fs::read_to_string(documents.join("config.ini")).unwrap(),
        "LoggingEnabled = 0\n"
    );
}

/// The window's close waits for what is writing: an install still preparing is cancelled, and
/// the window closes once it has stopped. The window's X ended the program, its worker with it,
/// whatever it was writing (found 2026-12-05).
#[test]
fn closing_the_window_mid_install_cancels_it_then_closes() {
    use std::sync::atomic::AtomicBool;
    let game = TempGame::new();
    let held = Arc::new(AtomicBool::new(true));
    let core = Arc::new(placeholder::core_holding_the_build(
        game.temp_path().join("app-data"),
        Arc::clone(&held),
    ));
    let app =
        InstallerApp::launch(core, game.store(), &game.locations()).with_notices_settled();
    let mut harness = harness_over(app);
    enter_dev_mode(&mut harness, &miniature_repo().display().to_string());
    pick_flavor(&mut harness, "Community Patch only");
    let before = files_under(&game.mods_folder());
    click_install(&mut harness);
    open_the_details(&mut harness);
    wait_for_label(&mut harness, "Writing a placeholder DLL");

    let commands = |harness: &Harness<'_, InstallerApp>| {
        harness
            .output()
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .map(|output| output.commands.clone())
            .unwrap_or_default()
    };
    harness
        .input_mut()
        .viewports
        .entry(egui::ViewportId::ROOT)
        .or_default()
        .events
        .push(egui::ViewportEvent::Close);
    harness.step();
    assert!(commands(&harness).contains(&egui::ViewportCommand::CancelClose));
    wait_for_label(&mut harness, "Cancelled. The game is unchanged.");
    assert_eq!(files_under(&game.mods_folder()), before, "nothing reached the game");
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while !commands(&harness).contains(&egui::ViewportCommand::Close) {
        assert!(std::time::Instant::now() < deadline, "the window closes once it stopped");
        harness.step();
    }
}

/// Nothing installs while a shared modpack is being opened: its mods are going into MODS, and
/// a build then read them half copied (found 2026-12-05). The pack is a pipe here, so the
/// opening waits until the test lets it go.
#[test]
#[cfg(unix)]
#[allow(clippy::disallowed_methods, reason = "mkfifo makes the pipe that holds the opening")]
fn nothing_installs_while_a_shared_modpack_is_opened() {
    use egui_kittest::kittest::NodeT as _;
    let game = TempGame::new();
    let mut harness = harness_over(game.launch(&game.locations()).with_notices_settled());
    enter_dev_mode(&mut harness, &miniature_repo().display().to_string());
    pick_flavor(&mut harness, "Community Patch only");
    settle(&mut harness);
    let install = "Install from the checkout";
    assert!(!harness.get_by_label(install).accesskit_node().is_disabled());

    let pipe = game.temp_path().join("held.zip");
    assert!(std::process::Command::new("mkfifo").arg(&pipe).status().unwrap().success());
    harness
        .input_mut()
        .dropped_files
        .push(std::sync::Arc::new(Dropped(pipe.clone())));
    settle(&mut harness);
    assert!(harness.get_by_label(install).accesskit_node().is_disabled());

    // Let it go: an empty pipe is no zip, and the opening ends.
    drop(fs::OpenOptions::new().write(true).open(&pipe).unwrap());
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while harness.get_by_label(install).accesskit_node().is_disabled() {
        assert!(std::time::Instant::now() < deadline, "Install comes back once it is done");
        harness.step();
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Launch options asking for WoW64 without the shim are said to crash the game at startup,
/// before it is started: a player had `PROTON_USE_WOW64=1` alone, and the card said only "Not
/// set up" (found 2026-12-05). Set up Proton mends it.
#[test]
fn wow64_alone_is_said_to_crash_the_game_before_it_runs() {
    let game = TempGame::new();
    plant_steam_account(&game, "PROTON_USE_WOW64=1 %command%");
    let mut harness = Harness::builder()
        .with_size(egui::vec2(WINDOW[0], 1500.0))
        .build_ui_state(
            |ui, app: &mut InstallerApp| app.show(ui),
            game.launch(&game.locations()),
        );
    settle(&mut harness);
    wait_for_label(&mut harness, "Linux: set up Proton");
    wait_for_label(&mut harness, "The game will crash at startup");
    wait_for_label(&mut harness, "but not WINEDLLOVERRIDES");

    harness.get_by_label("Set up Proton").click_accesskit();
    settle(&mut harness);
    wait_for_label(&mut harness, "Proton is set up, but not checked yet");
    assert!(harness.query_all_by_label_contains("The game will crash at startup").next().is_none());

    // The DLL gone again - a game folder reinstalled, say: said again.
    fs::remove_file(game.game_folder().join("msimg32.dll")).unwrap();
    std::thread::sleep(Duration::from_millis(2100));
    wait_for_label(&mut harness, "but msimg32.dll is missing from the game folder");
}

/// The list of the player's own mods says where they come from and what a tick does, in either
/// mode: players asked whether a modpack takes their MODS folder at all, and whether it takes
/// all of it (2026-12-05).
#[test]
fn the_own_mods_list_says_a_tick_puts_a_mod_in_the_modpack() {
    let game = TempGame::new();
    plant_mod(&game, "Quest Log", "aaaaaaaa-0000-0000-0000-00000000000a", None);
    let mut harness = harness_over(game.launch(&game.locations()).with_notices_settled());
    settle(&mut harness);
    wait_for_label(&mut harness, civ5vp_installer::app::OTHER_MODS_HEADING);
    wait_for_label(&mut harness, civ5vp_installer::app::OWN_MODS_IN_THE_MODS_MENU);
    harness.get_by_label(civ5vp_installer::app::MODPACK_CHOICE).click_accesskit();
    settle(&mut harness);
    wait_for_label(&mut harness, civ5vp_installer::app::OWN_MODS_IN_A_MODPACK);
    assert!(harness.query_by_label("In the modpack").is_none());
}

/// What to do in the game is said under the two modes without a hover (owner, 2026-12-05: a
/// player with a modpack missed Vox Populi in the Mods menu, ticked it there too, and every new
/// game ended on its first turn).
#[test]
fn either_mode_says_what_to_do_in_the_game() {
    use civ5vp_installer::app::{IN_THE_GAME_MODPACK, IN_THE_GAME_MODS, MODPACK_CHOICE};
    let game = TempGame::new();
    let mut harness = harness_over(game.launch(&game.locations()).with_notices_settled());
    settle(&mut harness);
    wait_for_label(&mut harness, IN_THE_GAME_MODS);
    // The game hides its own Multiplayer button in the Mods menu: said where the choice is.
    wait_for_label(&mut harness, "single player only; multiplayer needs a modpack");
    assert!(harness.query_all_by_label_contains(IN_THE_GAME_MODPACK).next().is_none());
    harness.get_by_label(MODPACK_CHOICE).click_accesskit();
    settle(&mut harness);
    wait_for_label(&mut harness, IN_THE_GAME_MODPACK);
    assert!(harness.query_all_by_label_contains(IN_THE_GAME_MODS).next().is_none());
}

/// The running game can be force-closed from the card, never by one click (owner,
/// 2026-12-05): the small button opens a warning that progress is lost, "Keep playing" closes
/// the warning, and only its "Force-close" ends the game - the player's own game, found by the
/// folders the page knows.
#[test]
fn force_closing_the_game_asks_first() {
    use civ5vp_installer::app::{FORCE_CLOSE, FORCE_CLOSE_CONFIRM, FORCE_CLOSE_WARNING};
    use std::sync::atomic::{AtomicUsize, Ordering};
    let game = TempGame::new();
    let (mut launcher, _, running) = recording_launcher();
    let closes = Arc::new(AtomicUsize::new(0));
    let mods_seen = Arc::new(std::sync::Mutex::new(None));
    launcher.force_close = {
        let (closes, mods_seen) = (Arc::clone(&closes), Arc::clone(&mods_seen));
        Arc::new(move |folders: &civ5vp_core::GameFolders, servers: &[PathBuf]| {
            assert!(servers.is_empty(), "no 64-bit patch in the game");
            closes.fetch_add(1, Ordering::SeqCst);
            *mods_seen.lock().unwrap() = Some(folders.mods.clone());
            2
        })
    };
    let mut harness = harness_over(game.launch(&game.locations()).with_game_launcher(launcher));
    harness.step();
    assert!(harness.query_by_label(FORCE_CLOSE).is_none(), "nothing to close");

    running.store(true, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(2100));
    wait_for_label(&mut harness, "The game is running.");
    harness.get_by_label(FORCE_CLOSE).click_accesskit();
    harness.step();
    harness.step();
    assert_eq!(closes.load(Ordering::SeqCst), 0, "the first click only asks");
    assert!(harness.query_by_label(FORCE_CLOSE_WARNING).is_some());
    harness.get_by_label("Keep playing").click_accesskit();
    harness.step();
    harness.step();
    assert_eq!(closes.load(Ordering::SeqCst), 0);
    assert!(harness.query_by_label(FORCE_CLOSE_WARNING).is_none(), "the warning is closed");

    harness.get_by_label(FORCE_CLOSE).click_accesskit();
    harness.step();
    harness.step();
    harness.get_by_label(FORCE_CLOSE_CONFIRM).click_accesskit();
    harness.step();
    harness.step();
    assert_eq!(closes.load(Ordering::SeqCst), 1);
    assert_eq!(
        mods_seen.lock().unwrap().as_ref(),
        Some(&game.documents_folder().join("MODS")),
        "the player's own game"
    );
    wait_for_label(&mut harness, "Closing the game…");

    running.store(false, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(2100));
    wait_for_label(&mut harness, "The game was force-closed.");
    assert!(harness.query_by_label(FORCE_CLOSE).is_none());
}

/// More options can empty the game's cache folder, and not while the game runs: the running
/// game holds the databases in it.
#[test]
fn the_games_cache_can_be_cleared_by_hand_with_the_game_closed() {
    use civ5vp_installer::app::CLEAR_CACHE;
    use egui_kittest::kittest::NodeT as _;
    use std::sync::atomic::Ordering;
    let game = TempGame::new();
    let cache = game.documents_folder().join("cache");
    fs::create_dir_all(cache.join("images")).unwrap();
    fs::write(cache.join("Civ5CoreDatabase.db"), "core").unwrap();
    fs::write(cache.join("images").join("a.dds"), "image").unwrap();
    let saves = game.documents_folder().join("Saves");
    fs::create_dir_all(&saves).unwrap();
    fs::write(saves.join("AutoSave.Civ5Save"), "save").unwrap();
    let (launcher, _, running) = recording_launcher();
    let mut harness = harness_over(game.launch(&game.locations()).with_game_launcher(launcher));
    harness.step();
    // More options stands open on a first start.
    wait_for_label(&mut harness, CLEAR_CACHE);

    running.store(true, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(2100));
    wait_for_label(&mut harness, "The game is running.");
    assert!(harness.get_by_label(CLEAR_CACHE).accesskit_node().is_disabled());

    running.store(false, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(2100));
    for _ in 0..5 {
        harness.step();
    }
    harness.get_by_label(CLEAR_CACHE).click_accesskit();
    harness.step();
    harness.step();
    assert!(cache.is_dir(), "the folder stays, empty");
    assert_eq!(fs::read_dir(&cache).unwrap().count(), 0);
    assert!(saves.join("AutoSave.Civ5Save").exists(), "saves are not the cache");
    wait_for_label(&mut harness, "The game cache is cleared.");
}


/// A click that brings a button above the clicked card does not shake the page: the card stays
/// on its pixel from the click's own frame on (owner, 2026-12-06: picking another edition
/// brought "Play what is installed" in above, or took it away, and the page jumped by its
/// height and back for a moment). The button comes in the click's second layout pass, after
/// the pass that held the card: the page is laid out once more before the frame is shown.
#[test]
fn a_button_coming_above_the_clicked_card_does_not_shake_the_page() {
    let game = TempGame::new();
    let mut harness = Harness::builder()
        .with_size(egui::Vec2::from(WINDOW))
        .with_step_dt(1.0 / 60.0)
        .build_ui_state(
            |ui, app: &mut InstallerApp| app.show(ui),
            game.launch(&game.locations()),
        );
    harness.step();
    harness.get_by_label("More options").click_accesskit();
    settle(&mut harness);
    enter_dev_mode(&mut harness, &miniature_repo().display().to_string());
    pick_flavor(&mut harness, "Community Patch only");
    click_install(&mut harness);
    wait_for_the_install_to_finish(&mut harness);
    wait_for_exact_label(&mut harness, "Play");
    harness.get_by_label("More options").click_accesskit();
    harness.get_by_label("Play").scroll_to_me();
    for _ in 0..60 {
        harness.step();
    }
    for (label, coming) in [
        ("Community Patch + Vox Populi", true),
        ("Community Patch only", false),
    ] {
        let start = harness.get_by_label(label).rect().top();
        harness.get_by_label(label).click();
        for frame in 0..30 {
            harness.step();
            let top = harness.get_by_label(label).rect().top();
            assert!(
                (top - start).abs() < 0.5,
                "{label}, frame {frame}: the card moved from {start} to {top}"
            );
        }
        assert_eq!(
            harness.query_by_label("Play what is installed").is_some(),
            coming,
            "{label}: the quieter Play came or went"
        );
    }
}

/// Vox Populi ticked in the Mods menu beside a modpack that has it is said, with what to do
/// (a player's report, 2026-12-05: every new game ended in defeat at once) - and only beside
/// a pack: through the Mods menu alone it is how Vox Populi is played. A mod of the player's
/// baked into the pack and ticked there too is named with it: through 'Mods' it loads twice
/// as well.
#[test]
fn vox_populi_ticked_beside_the_modpack_is_said() {
    use civ5vp_installer::app::ticked_beside_pack_says;
    const VOX_POPULI: &str = "8411a7a8-dad3-4622-a18e-fcc18324c799";
    let warning = ticked_beside_pack_says(&["Vox Populi".to_owned()]).unwrap();
    assert_eq!(
        warning,
        "Vox Populi is ticked in the Mods menu, and the modpack has it already. Through 'Mods', \
         it loads twice and new games break. Press 'Play' here to start the game, which unticks \
         it, then press 'Single Player' in the game."
    );
    let game = TempGame::new();
    plant_mod(&game, "Base Mod", BASE, None);
    let database = game.documents_folder().join("cache/Civ5ModsDatabase.db");
    fs::create_dir_all(database.parent().unwrap()).unwrap();
    fs::write(&database, format!("{VOX_POPULI} 1 1\n{BASE} 3 1\n")).unwrap();

    let mut alone = harness_over(game.launch(&game.locations()));
    alone.step();
    assert!(
        alone.query_all_by_label_contains(&warning).next().is_none(),
        "without a pack, nothing is loaded twice"
    );

    fs::create_dir_all(game.game_folder().join("Assets/DLC/VP_MODPACK")).unwrap();
    let mut beside = harness_over(game.launch(&game.locations()));
    wait_for_label(&mut beside, &warning);

    let baked = game.game_folder().join("Assets/DLC/VP_MODPACK/Mods/Base Mod");
    fs::create_dir_all(&baked).unwrap();
    fs::copy(
        game.mods_folder().join("Base Mod/Base Mod.modinfo"),
        baked.join("Base Mod.modinfo"),
    )
    .unwrap();
    let both = ticked_beside_pack_says(&["Vox Populi".to_owned(), "Base Mod".to_owned()]).unwrap();
    assert!(both.starts_with("Vox Populi and Base Mod are ticked in the Mods menu"), "{both}");
    let mut with_baked = harness_over(game.launch(&game.locations()));
    wait_for_label(&mut with_baked, &both);
}

/// A mod outside the modpack, ticked in the Mods menu beside it, is named under what to do in
/// the game: Play leaves it ticked, and it loads only through 'Mods', which that line otherwise
/// tells the player to pass by (a player's report: the launcher "keeps overwriting" a mod he
/// kept ticked there beside the pack). Through the Mods menu nothing of it is said: there the
/// Mods menu is what is played.
#[test]
fn a_mod_ticked_beside_the_modpack_is_named_under_what_to_do_in_the_game() {
    use civ5vp_installer::app::{
        IN_THE_GAME_MODPACK, IN_THE_GAME_MODS, MODPACK_CHOICE, MODS_MENU_CHOICE,
        ticked_outside_pack_says,
    };
    const VOX_POPULI: &str = "8411a7a8-dad3-4622-a18e-fcc18324c799";
    let game = TempGame::new();
    plant_mod(&game, "Base Mod", BASE, None);
    let pack = game.game_folder().join("Assets/DLC/VP_MODPACK/Mods/(2) Vox Populi");
    fs::create_dir_all(&pack).unwrap();
    fs::write(
        pack.join("(2) Vox Populi.modinfo"),
        format!(
            "<Mod id=\"{VOX_POPULI}\" version=\"17\"><Properties><Name>(2) Vox Populi</Name>\
             </Properties></Mod>"
        ),
    )
    .unwrap();
    let database = game.documents_folder().join("cache/Civ5ModsDatabase.db");
    fs::create_dir_all(database.parent().unwrap()).unwrap();
    fs::write(&database, format!("{VOX_POPULI} 17 0\n{BASE} 3 1\n")).unwrap();
    let says = ticked_outside_pack_says(&["Base Mod".to_owned()]).unwrap();
    assert_eq!(
        says,
        "Base Mod is ticked in the Mods menu, outside the modpack: it loads only if you press \
         'Mods', then 'Next', instead. 'Play' here unticks there what the modpack holds, so \
         nothing loads twice."
    );

    let mut harness = harness_over(game.launch(&game.locations()).with_notices_settled());
    settle(&mut harness);
    harness.get_by_label(MODPACK_CHOICE).click_accesskit();
    settle(&mut harness);
    wait_for_label(&mut harness, IN_THE_GAME_MODPACK);
    wait_for_label(&mut harness, &says);

    harness.get_by_label_contains(&says).scroll_to_me();
    harness.run();
    let options = egui_kittest::SnapshotOptions::new().max_failed_pixels(SNAPSHOT_PIXEL_SLACK);
    harness.snapshot_options("ticked_outside_the_modpack", &options);

    harness.get_by_label(MODS_MENU_CHOICE).click_accesskit();
    settle(&mut harness);
    wait_for_label(&mut harness, IN_THE_GAME_MODS);
    assert!(harness.query_all_by_label_contains(&says).next().is_none());
}

/// With a modpack built, Play says on the main button what to press in the game: 'Mods', then
/// 'Next', while a mod outside the pack is ticked in the Mods menu - Play leaves it there, and
/// only 'Mods' loads it - and 'Single Player' while none is. What is ticked there is read
/// again after Play, when the game closes, and after the cache is cleared by hand, which
/// takes the ticks beside the pack with it: the note under the mode choice goes, and the note
/// of the cleared cache names the mod, to tick it again.
#[test]
fn play_beside_a_modpack_says_what_to_press_in_the_game() {
    use civ5vp_installer::app::{tick_again_beside_pack_says, ticked_outside_pack_says};
    use std::sync::atomic::Ordering;
    const MY_MODMOD: &str = "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee";
    let game = TempGame::new();
    plant_what_a_modpack_build_needs(&game);
    plant_mod(&game, "Base Mod", BASE, None);
    fs::create_dir_all(game.mods_folder().join("My Modmod")).unwrap();
    fs::write(
        game.mods_folder().join("My Modmod/My Modmod.modinfo"),
        format!("<Mod id=\"{MY_MODMOD}\" version=\"1\"/>"),
    )
    .unwrap();
    let (launcher, starts, running) = recording_launcher();
    let mut harness = harness_over(game.launch(&game.locations()).with_game_launcher(launcher));
    harness.get_by_label(MODPACK).click_accesskit();
    harness.step();
    pick_flavor(&mut harness, "Neither - only other mods, as a modpack");
    harness.step();
    harness.get_by_label("My Modmod").click_accesskit();
    harness.step();
    click_install(&mut harness);
    wait_for_label(&mut harness, "Done: the modpack is built.");
    wait_for_exact_label(&mut harness, "Play");
    let database = game.documents_folder().join("cache/Civ5ModsDatabase.db");
    let outside = ticked_outside_pack_says(&["Base Mod".to_owned()]).unwrap();
    // As a start through 'Mods' from Steam leaves it: the baked mod ticked as well.
    fs::write(&database, format!("{MY_MODMOD} 1 1\n{BASE} 3 1\n")).unwrap();

    harness.get_by_label("Play").click_accesskit();
    harness.step();
    assert_eq!(starts.load(Ordering::SeqCst), 1);
    assert_eq!(mods_database(&game), format!("{MY_MODMOD} 1 0\n{BASE} 3 1\n"));
    // The rules either side of the button read "Starting with the modpack" and "In the game:
    // press 'Mods', then 'Next'"; this is what they say whole.
    wait_for_label(
        &mut harness,
        "Starting the game with the modpack. In the game, press 'Mods', then 'Next', for the \
         mods ticked there as well, or 'Single Player' for the modpack alone.",
    );
    wait_for_label(&mut harness, &outside);
    running.store(true, Ordering::SeqCst);
    // The launcher is looked at every two seconds.
    std::thread::sleep(Duration::from_millis(2100));
    wait_for_label(&mut harness, "The game is running.");
    // In the game, Base Mod unticked; the game closes.
    fs::write(&database, format!("{MY_MODMOD} 1 0\n{BASE} 3 0\n")).unwrap();
    running.store(false, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(2100));
    wait_for_exact_label(&mut harness, "Play");
    assert!(harness.query_all_by_label_contains(&outside).next().is_none());

    harness.get_by_label("Play").click_accesskit();
    harness.step();
    wait_for_label(
        &mut harness,
        "Starting the game with the modpack. In the game, press 'Single Player', not 'Mods'.",
    );
    running.store(true, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(2100));
    wait_for_label(&mut harness, "The game is running.");
    // In the game, Base Mod ticked again; the game closes, and the page names it.
    fs::write(&database, format!("{MY_MODMOD} 1 0\n{BASE} 3 1\n")).unwrap();
    running.store(false, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(2100));
    wait_for_label(&mut harness, &outside);

    harness.get_by_label("Clear the game cache").click_accesskit();
    harness.step();
    assert!(!database.exists());
    wait_for_label(
        &mut harness,
        &tick_again_beside_pack_says(&["Base Mod".to_owned()]).unwrap(),
    );
    assert!(harness.query_all_by_label_contains(&outside).next().is_none());
}

/// Why the main button is off, and what to do, is in sight, not only under the pointer
/// (owner, 2026-12-05: "if the player reads, they will never make a mistake"): an install
/// offered while the game runs says to close the game, under the button.
#[test]
fn why_the_main_button_is_off_is_said_under_it() {
    use std::sync::atomic::Ordering;
    let game = TempGame::new();
    let (launcher, _, running) = recording_launcher();
    let mut harness = harness_over(game.launch(&game.locations()).with_game_launcher(launcher));
    wait_for_label(&mut harness, "Install Vox Populi");
    running.store(true, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(2100));
    wait_for_label(
        &mut harness,
        "Close the game first: it is using the files this changes.",
    );
}

/// What a choice changes on the page glides one way, in whole pixels, everything below it
/// moving together (owner, 2026-12-06: "a cascade of tiny little movements" - a box's edge
/// jumped by the gap above a block that came or went at the end of its glide, against it, and
/// glides moved by fractions of a pixel, which words, put on whole pixels, and boxes, which are
/// not, took at different frames).
#[test]
fn a_choice_moves_the_page_one_way_in_whole_pixels() {
    let game = TempGame::new();
    plant_mod(&game, "Base Mod", BASE, None);
    let mut harness = Harness::builder()
        .with_size(egui::Vec2::from(WINDOW))
        .with_step_dt(1.0 / 60.0)
        .build_ui_state(
            |ui, app: &mut InstallerApp| app.show(ui),
            game.launch(&game.locations()),
        );
    for _ in 0..60 {
        harness.step();
    }
    let below = "Mods to download";
    for click in [
        "Community Patch only",
        "Community Patch + Vox Populi + Enhanced User Interface",
        "Neither - only other mods, as a modpack",
        "Community Patch + Vox Populi + Enhanced User Interface",
        "64-bit",
        "32-bit",
    ] {
        let top = |harness: &Harness<'_, InstallerApp>| harness.get_by_label(below).rect().top();
        let mut before = top(&harness);
        harness.get_by_label(click).click();
        let mut way = 0.0_f32;
        for frame in 0..30 {
            harness.step();
            let now = top(&harness);
            let step = now - before;
            assert!(
                (step - step.round()).abs() < 0.01,
                "{click}, frame {frame}: moved by {step}, not whole pixels"
            );
            if step.abs() > 0.01 {
                assert!(
                    way == 0.0 || way == step.signum(),
                    "{click}, frame {frame}: turned back by {step}"
                );
                way = step.signum();
            }
            before = now;
        }
    }
}

const QUESTS: &str = "aaaaaaaa-0000-0000-0000-000000000003";

/// Mod Groups (owner, 2026-12-11, asked for by a player): the ticked mods saved under a name
/// become a tick above the list that ticks them all at once, and unticks them; the groups are
/// there at the next start; one is replaced by the mods ticked now, or deleted after a question
/// with its mods left as they are.
#[test]
fn ticked_mods_saved_as_a_group_are_ticked_at_once() {
    use egui_kittest::kittest::NodeT as _;
    use civ5vp_installer::{DELETE_MOD_GROUP, DELETE_MOD_GROUP_YES, MOD_GROUP_NAME, REPLACE_MOD_GROUP, SAVE_MOD_GROUP};
    let game = TempGame::new();
    plant_mod(&game, "Base Mod", BASE, None);
    plant_mod(&game, "Addon Mod", ADDON, Some(BASE));
    plant_mod(&game, "Quests", QUESTS, None);
    let mut harness = harness_over(game.launch(&game.locations()));
    wait_for_exact_label(&mut harness, "Addon Mod");
    let disabled = |harness: &mut Harness<'_, InstallerApp>, label: &str| {
        harness.get_by_label(label).accesskit_node().is_disabled()
    };
    assert!(disabled(&mut harness, SAVE_MOD_GROUP), "nothing ticked, nothing to save");

    harness.get_by_label("Addon Mod").click_accesskit();
    harness.step();
    assert!(disabled(&mut harness, SAVE_MOD_GROUP), "no name yet");
    set_text(&mut harness, MOD_GROUP_NAME, "Big games");
    assert!(!disabled(&mut harness, SAVE_MOD_GROUP));
    harness.get_by_label(SAVE_MOD_GROUP).click_accesskit();
    wait_for_exact_label(&mut harness, "Big games");
    assert!(is_ticked(&mut harness, "Big games"), "its mods are ticked");

    // Unticked, its mods go; ticked, they come back - and a mod outside it is left alone.
    harness.get_by_label("Quests").click_accesskit();
    harness.step();
    harness.get_by_label("Big games").click_accesskit();
    harness.step();
    harness.step();
    assert!(!is_ticked(&mut harness, "Base Mod"));
    assert!(!is_ticked(&mut harness, "Addon Mod"));
    assert!(is_ticked(&mut harness, "Quests"));
    assert!(!is_ticked(&mut harness, "Big games"));
    harness.get_by_label("Big games").click_accesskit();
    harness.step();
    harness.step();
    assert!(is_ticked(&mut harness, "Base Mod"));
    assert!(is_ticked(&mut harness, "Addon Mod"));

    // Replaced by what is ticked now: Quests joins it.
    harness
        .get_by_label(&format!("{REPLACE_MOD_GROUP}: Big games"))
        .click_accesskit();
    harness.step();
    harness.get_by_label("Big games").click_accesskit();
    harness.step();
    harness.step();
    assert!(!is_ticked(&mut harness, "Quests"), "it is in the group now");

    // Remembered: the next start has it.
    let mut next = harness_over(game.launch(&game.locations()));
    wait_for_exact_label(&mut next, "Big games");
    next.get_by_label("Big games").click_accesskit();
    next.step();
    next.step();
    for name in ["Base Mod", "Addon Mod", "Quests"] {
        assert!(is_ticked(&mut next, name), "{name}");
    }

    // Deleted after a question; the mods stay ticked.
    next.get_by_label(&format!("{DELETE_MOD_GROUP} Big games")).click_accesskit();
    wait_for_label(&mut next, "Its mods stay ticked or unticked as they are.");
    if let Some(shot) = std::env::var_os("CIV5VP_GROUPS_SHOT") {
        next.get_by_label(MOD_GROUP_NAME).scroll_to_me();
        settle(&mut next);
        next.render().unwrap().save(shot).unwrap();
    }
    next.get_by_label(DELETE_MOD_GROUP_YES).click_accesskit();
    next.step();
    next.step();
    assert!(next.query_by_label("Big games").is_none());
    assert!(is_ticked(&mut next, "Quests"));
}
