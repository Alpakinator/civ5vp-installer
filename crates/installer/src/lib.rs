//! The Civ 5 VP Installer's egui shell.
//!
//! The whole of the installer's behaviour lives in `civ5vp-core`; this crate opens a window
//! and draws what the Core reports. It is a library as well as a binary so that the
//! `egui_kittest` harness can drive the real UI through its AccessKit tree.

// No panicking paths in code reachable from the UI. `main.rs` is a separate crate root and
// keeps the latitude startup wiring needs.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unreachable,
    clippy::unimplemented,
    reason = "rule 9: a panic leaves the player's game in an unknown state; return a typed error"
)]
#![deny(
    unsafe_code,
    clippy::undocumented_unsafe_blocks,
    reason = "rule 18: `unsafe` only in a platform adapter, under #[expect(unsafe_code)] and a // SAFETY: comment"
)]

pub mod app;
pub mod browse;
pub mod cli;
pub mod deco;
pub mod game_art;
pub mod game_process;
pub mod motion;
pub mod placeholder;
pub mod reveal;
pub mod report_zip;
pub mod screenshot;
pub mod startup_failure;
pub mod steam_log;
pub mod theme;
pub mod trash;
pub mod update;
pub mod window;
pub mod wiring;

pub use app::links;
pub use app::{
    ASK_AGAIN, CHECK_MOD, MOD_CHANGES, OFFLINE_VERSIONS, CLEAR_SEARCH, SEARCH_MODS, KEEP_MOD, MOVE_MOD_TO_TRASH, REMOVE_MOD, COMPARE_GAME_CACHE, DOWNLOAD_MOD, InstallerApp, MODS_TO_DOWNLOAD, REPORT_A_BUG, MAKE_BUG_REPORT, LAUNCHER_ISSUES, VOX_POPULI_ISSUES, BUG_LOGGING, MULTIPLAYER, SHARE_MODPACK, OPEN_SHARED_MODPACK, MOD_PARTS, OPEN_THE_MODS_FOLDER, PATCH64_OPTIONS_CAPTION, ALL_PATCH64_OPTIONS,
    PATCH64_REPORT_LINK, PATCH64_RESET_OPTIONS, RESTART_INSTALLER, REVERT_MOD, SIXTY_FOUR_BIT_CHOICE, DLL_MOD_NOTE, READY_DLL_MOD_NOTE, Screen,
    THIRTY_TWO_BIT_CHOICE, UPDATE_INSTALLER, UPDATE_MOD, SAVE_MOD_GROUP, MOD_GROUP_NAME, REPLACE_MOD_GROUP,
    DELETE_MOD_GROUP, DELETE_MOD_GROUP_YES,
};

/// Where the log file lives once [`init_log_file`] has run - inside the App Data Store.
static LOG_FILE: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

/// Point the log at its real file. Called once at startup with the App Data
/// Store resolved; until then - and always, additionally - detail goes to stderr.
pub fn init_log_file(path: std::path::PathBuf) {
    let _ = LOG_FILE.set(path);
}

/// The log file's path, for the "Open log" button and the failure panel.
pub fn log_file() -> Option<&'static std::path::Path> {
    LOG_FILE.get().map(std::path::PathBuf::as_path)
}

/// Show `path` to the user with the platform's opener - the "Open log" button.
///
/// This is rule 5's second permitted exception (see CODING_STANDARDS.md): a best-effort
/// convenience that invokes the desktop's own opener, never anything the user must install
/// for the installer to work. If it fails, the path is on screen to copy and the log has the
/// reason - no install is ever affected.
#[expect(
    clippy::disallowed_methods,
    reason = "rule 5's second exception: the desktop's own opener, off the install path"
)]
pub fn open_path(path: &std::path::Path) {
    #[cfg(target_os = "windows")]
    let opener = "explorer";
    #[cfg(target_os = "macos")]
    let opener = "open";
    #[cfg(all(unix, not(target_os = "macos")))]
    let opener = "xdg-open";
    if let Err(err) = std::process::Command::new(opener).arg(path).spawn() {
        log_detail(&format!(
            "could not open {} with {opener}: {err}",
            path.display()
        ));
    }
}

/// The window settings the installer and the `--screenshot` renderer share.
///
/// eframe asks wgpu for the high-performance GPU, which on a laptop with two is the discrete
/// one - not the one driving the screen, so every frame is copied across to be shown, and the
/// discrete GPU powers down whenever the window stops drawing. When it then fails to wake (an
/// RTX 3050 under NVIDIA's 610 driver was seen to, with Xid 119), the frame in flight never
/// finishes, the compositor never asks for another, and the window shows its last frame for
/// good while the install carries on unseen behind it. The installer draws flat shapes and
/// text; the GPU that is already awake is the right one. `WGPU_POWER_PREF=high` still
/// overrides this, as it does for any wgpu program.
///
/// On Windows it draws through Direct3D 12 only. wgpu tries Vulkan first, and a Vulkan driver
/// can crash the program before its window is up, where nothing of ours can catch it: Intel's
/// for Iris Xe, 30.0.101.1960 of 2022, did at every start on a player's Windows 11 laptop
/// (`igvk64.dll`, 0xC0000005), while the same launcher with `WGPU_BACKEND=dx12` ran (2026-12-03).
/// Every Windows 10 and 11 has Direct3D 12, with Microsoft's software renderer where no GPU
/// takes it. `WGPU_BACKEND` still overrides this.
pub fn native_options(viewport: egui::ViewportBuilder) -> eframe::NativeOptions {
    let mut options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    if let eframe::egui_wgpu::WgpuSetup::CreateNew(setup) = &mut options.wgpu_options.wgpu_setup {
        setup.power_preference = eframe::wgpu::PowerPreference::from_env()
            .unwrap_or(eframe::wgpu::PowerPreference::LowPower);
        if cfg!(windows) {
            setup.instance_descriptor.backends =
                eframe::wgpu::Backends::from_env().unwrap_or(eframe::wgpu::Backends::DX12);
        }
    }
    options
}

/// Where the detail behind a user-facing error goes: appended to the log file in the App
/// Data Store (and echoed to stderr), keeping it out of the UI. A log line that cannot be
/// written is not worth interrupting anything over - stderr still has it.
/// Each physical line carries the entry's UTC timestamp, with millisecond precision.
pub fn log_detail(detail: &str) {
    let timestamp = jiff::Timestamp::now();
    let mut entry = String::new();
    for line in detail.lines() {
        entry.push_str(&format!("[{timestamp:.3}] {line}\n"));
    }
    if let Some(path) = LOG_FILE.get() {
        // The App Data Store is made on the first write into it, and a start that fails
        // early writes nothing else: without this, the line saying why went nowhere, and the
        // player found no folder at all (a player's report from Windows 11, 2026-12-02).
        if let Some(folder) = path.parent() {
            let _ = std::fs::create_dir_all(folder);
        }
        let written = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .and_then(|mut file| std::io::Write::write_all(&mut file, entry.as_bytes()));
        if written.is_err() {
            eprintln!(
                "[{timestamp:.3}] [civ5vp-installer] could not write {}",
                path.display()
            );
        }
    }
    for line in entry.lines() {
        eprintln!("[civ5vp-installer] {line}");
    }
}
