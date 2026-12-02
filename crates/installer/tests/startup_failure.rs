//! A start that fails early still leaves its reason on disk (a player's report from Windows
//! 11, 2026-12-02: no window, no log, not even the launcher's folder).

/// The first line logged makes the App Data Store's folder: before anything else is written
/// there, the log is the only trace a failed start leaves.
#[test]
fn the_first_logged_line_makes_the_log_folder() {
    let home = tempfile::tempdir().unwrap();
    let log = home.path().join("Civ 5 VP Installer").join("installer.log");
    civ5vp_installer::init_log_file(log.clone());
    civ5vp_installer::startup_failure::say("could not open the installer window: no adapter");
    let text = std::fs::read_to_string(&log).unwrap();
    assert!(text.contains("could not open the installer window: no adapter"), "{text}");
}
