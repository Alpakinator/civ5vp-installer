//! Whether Civilization V is running, for Launch (ticket 25).
//!
//! The running game holds `Civ5ModsDatabase.db` and writes it back, so ticks written under it
//! are lost, and Steam would not start a second copy anyway. Found by process name: on Windows
//! the executable's, `CivilizationV.exe`, `CivilizationV_DX11.exe` or `CivilizationV_Tablet.exe`;
//! under Proton the kernel's 15-character name for the same executable, `CivilizationV_D`.
//! Never by command line alone: a shell whose command mentions the game's path would match.
//!
//! On Linux, Steam has the game running for longer than the game's own process lives: it
//! starts a `reaper SteamLaunch AppId=8930 -- ...` first, which brings up Proton and only then
//! the game (5 s later on the owner's machine, 2026-11-30), and which outlives the game until
//! Wine has shut down. A Play in between makes Steam say the game is already running, so that
//! process counts as the game too: found by its name, then told from other games' by its
//! arguments.
//!
//! Not the one before it: on every start Steam first runs the game's install scripts, in a
//! launcher of the same name and the same app, marked `Install=1` - the small Steam window -
//! which ends about three seconds later, before the game's own launcher begins. Counted as the
//! game, its end was the game closing, and the main button turned back and on again (owner,
//! 2026-12-01; Steam's `console_log.txt`).

use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

/// Whether a process of the player's game is running now: of the game in `folders`, as
/// [`force_close_game`] tells it, not a copy run from elsewhere - this machine runs test
/// copies beside the real one, and one counted as the player's kept the page on "Closing"
/// after a force-close had ended the player's game (owner, 2026-12-09). Without folders, any
/// copy.
pub fn game_is_running(folders: Option<&civ5vp_core::GameFolders>) -> bool {
    let mut system = System::new();
    system.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_exe(UpdateKind::Never),
    );
    let named: Vec<_> = system
        .processes()
        .iter()
        .filter(|(_, process)| is_the_game(&process.name().to_string_lossy()))
        .map(|(pid, _)| *pid)
        .collect();
    let Some(folders) = folders else {
        return !named.is_empty() || steam_has_the_game_up(&mut system, None);
    };
    // Only theirs: where every process runs from is not worth reading every two seconds.
    read_whose(&mut system, &named);
    named
        .iter()
        .filter_map(|pid| system.process(*pid))
        .any(|process| is_the_players(process, folders))
        || steam_has_the_game_up(&mut system, Some(folders))
}

/// Read of the processes `pids` what tells whose game they are: their program, arguments and
/// environment.
fn read_whose(system: &mut System, pids: &[sysinfo::Pid]) {
    if pids.is_empty() {
        return;
    }
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(pids),
        false,
        ProcessRefreshKind::nothing()
            .with_exe(UpdateKind::Always)
            .with_cmd(UpdateKind::Always)
            .with_environ(UpdateKind::Always),
    );
}

/// Whether Steam's launcher for the game - for the player's, given `folders` - is among the
/// processes `system` has read.
fn steam_has_the_game_up(system: &mut System, folders: Option<&civ5vp_core::GameFolders>) -> bool {
    let launchers: Vec<_> = system
        .processes()
        .iter()
        .filter(|(_, process)| process.name() == STEAMS_LAUNCHER)
        .map(|(pid, _)| *pid)
        .collect();
    read_whose(system, &launchers);
    launchers
        .iter()
        .filter_map(|pid| system.process(*pid))
        .filter(|process| launches_the_game(process.cmd()))
        .any(|process| folders.is_none_or(|folders| launches_the_players(process, folders)))
}

/// Whether Steam's launcher `process` runs the player's game: the game's EXE in `folders`
/// among its arguments, or its Proton prefix holding the player's MODS folder. One that says
/// neither counts, as before this was asked.
fn launches_the_players(process: &sysinfo::Process, folders: &civ5vp_core::GameFolders) -> bool {
    let prefix = process
        .environ()
        .iter()
        .filter_map(|variable| variable.to_str()?.strip_prefix("STEAM_COMPAT_DATA_PATH="))
        .map(std::path::PathBuf::from)
        .collect::<Vec<_>>();
    let programs: Vec<std::path::PathBuf> = process
        .cmd()
        .iter()
        .filter(|argument| runs_a_game_exe(argument))
        .map(std::path::PathBuf::from)
        .collect();
    if prefix.is_empty() && programs.is_empty() {
        return true;
    }
    prefix.iter().any(|prefix| within(&folders.mods, prefix))
        || programs.iter().any(|program| within(program, &folders.game_root))
}

/// How long the game runs before it is looked at for the Proton check: Wine has loaded the
/// EXE's DLLs, the shim among them, long before (ADR-0024).
const SETTLED_AFTER_SECONDS: u64 = 10;

/// How long a look waits for the game's EXE to come up: Steam's start and Proton's take well
/// under a minute on the owner's machine, and the look only begins once the game is running
/// (its Steam launcher up). Finding it means scanning the whole process table, so a look that
/// never finds it - a launch that failed before the EXE - must not scan on forever.
const LOOK_FOR: std::time::Duration = std::time::Duration::from_secs(90);

/// How often the process table is scanned for the game's EXE. The scan is the look's one costly
/// step, so it is kept to a few times a second - enough to catch a game that crashes at
/// startup, which lives a second or two (a player's Proton log and the owner's machine both,
/// 2026-12-05), not the tenth of a second a cheaper read would allow.
const FIND_EVERY: std::time::Duration = std::time::Duration::from_millis(250);

/// How often the found game's memory map is read, until it has settled or closed: one small
/// file, so often enough to see within a moment when a crashing game closes.
const READ_EVERY: std::time::Duration = std::time::Duration::from_millis(100);

/// What Linux shows of the game's process, for the Proton check (ADR-0024): read from when it
/// comes up until it has run [`SETTLED_AFTER_SECONDS`], or until it closes, whichever is first,
/// and the last reading kept - with how long the game had run when it closed before that.
/// Waits for the game up to [`LOOK_FOR`]; `None` when none came up or it could not be read.
/// Never on Windows, where there is no Proton.
pub fn read_game_process(
    folders: Option<&civ5vp_core::GameFolders>,
) -> Option<civ5vp_core::GameProcess> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let deadline = std::time::Instant::now() + LOOK_FOR;
    let mut system = System::new();
    let (pid, age) = loop {
        if std::time::Instant::now() >= deadline {
            return None;
        }
        if let Some(found) = find_the_game(&mut system, folders) {
            break found;
        }
        std::thread::sleep(FIND_EVERY);
    };
    let seen = std::time::Instant::now();
    let proc = std::path::Path::new("/proc").join(pid.to_string());
    let mut program_header = vec![0; 8];
    std::io::Read::read_exact(
        &mut std::fs::File::open(proc.join("exe")).ok()?,
        &mut program_header,
    )
    .ok()?;
    let environment = std::fs::read(proc.join("environ")).ok()?;
    let mut last_maps = None;
    loop {
        let ran = age + seen.elapsed().as_secs();
        // A process that has ended shows no maps (empty while it is a zombie, none after).
        let maps = std::fs::read_to_string(proc.join("maps"))
            .ok()
            .filter(|maps| !maps.is_empty());
        let Some(maps) = maps else {
            return last_maps.map(|maps| civ5vp_core::GameProcess {
                program_header,
                maps,
                environment,
                closed_after: Some(ran),
            });
        };
        if ran >= SETTLED_AFTER_SECONDS {
            return Some(civ5vp_core::GameProcess {
                program_header,
                maps,
                environment,
                closed_after: None,
            });
        }
        last_maps = Some(maps);
        std::thread::sleep(READ_EVERY);
    }
}

/// The game's process, if it runs, and how many seconds it has run - the player's, given
/// `folders`, not a test copy's. Its EXE, not the 64-bit patch's server beside it, which is
/// 64-bit whatever Proton does. The arguments are read afresh, and only of the processes named
/// like the game: Wine names the process and rewrites its arguments as it starts, and
/// arguments read a moment before would be kept for good.
fn find_the_game(
    system: &mut System,
    folders: Option<&civ5vp_core::GameFolders>,
) -> Option<(sysinfo::Pid, u64)> {
    system.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing(),
    );
    let named: Vec<_> = system
        .processes()
        .iter()
        .filter(|(_, process)| is_the_game(&process.name().to_string_lossy()))
        .map(|(pid, _)| *pid)
        .collect();
    if named.is_empty() {
        return None;
    }
    read_whose(system, &named);
    named.iter().find_map(|pid| {
        let process = system.process(*pid)?;
        (process
            .cmd()
            .first()
            .is_some_and(|program| runs_a_game_exe(program))
            && folders.is_none_or(|folders| is_the_players(process, folders)))
        .then(|| (*pid, process.run_time()))
    })
}

/// Whether a process's program, as Wine names it (`C:\...\CivilizationV_DX11.exe`), is one
/// of the game's EXEs.
fn runs_a_game_exe(program: &std::ffi::OsStr) -> bool {
    let program = program.to_string_lossy();
    let file = program.rsplit(['\\', '/']).next().unwrap_or_default();
    ["CivilizationV.exe", "CivilizationV_DX11.exe", "CivilizationV_Tablet.exe"]
        .iter()
        .any(|exe| file.eq_ignore_ascii_case(exe))
}

/// The process Steam on Linux wraps a game's whole run in.
const STEAMS_LAUNCHER: &str = "reaper";

/// Whether these are the arguments of Steam's launcher for Civilization V:
/// `reaper SteamLaunch AppId=8930 -- <the game's command>`, and not of its install scripts,
/// `reaper SteamLaunch AppId=8930 Install=1 -- ...`. Only what stands before the `--` is
/// Steam's; after it comes the command, whose words are anyone's.
fn launches_the_game(arguments: &[std::ffi::OsString]) -> bool {
    let game = format!("AppId={}", crate::reveal::CIVILIZATION_V_APP_ID);
    let steams: Vec<&std::ffi::OsString> = arguments
        .iter()
        .skip(1)
        .take_while(|argument| argument.as_os_str() != "--")
        .collect();
    steams
        .first()
        .is_some_and(|verb| verb.as_os_str() == "SteamLaunch")
        && steams.iter().any(|argument| argument.as_os_str() == game.as_str())
        && !steams
            .iter()
            .any(|argument| argument.to_string_lossy().starts_with("Install="))
}

/// Whether the Steam client is running (ADR-0024): it holds the game's launch options in
/// memory and writes them back when it closes, over anything written meanwhile. Its process is
/// `steam` on Linux and `steam.exe` on Windows; Proton's `steam.exe` inside the game's prefix
/// runs only beside the game, which Proton Setup waits for anyway.
pub fn steam_is_running() -> bool {
    let mut system = System::new();
    system.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_exe(UpdateKind::Never),
    );
    system
        .processes()
        .values()
        .any(|process| is_steam(&process.name().to_string_lossy()))
}

fn is_steam(name: &str) -> bool {
    name.eq_ignore_ascii_case("steam") || name.eq_ignore_ascii_case("steam.exe")
}

fn is_the_game(name: &str) -> bool {
    name.to_ascii_lowercase().starts_with("civilizationv")
}

/// Force-close the player's game, on the player's say-so twice over (owner, 2026-12-05): its
/// EXE first, then the 64-bit patch's server, one of the programs `servers`. Only processes of
/// the player's own game: under Proton, those whose Wine prefix holds the player's MODS folder;
/// on Windows, a game whose EXE is in the game's folder, and a server that is the very program
/// in the player's pack, which with an install as mods is in the Documents folder. Never a copy
/// of the game run from elsewhere - this machine runs test copies beside the real one - and never
/// Wine's server or Steam's processes: they end by themselves once the game has, and Wine's server
/// ended first leaves the game spinning on as a zombie. How many processes it ended.
pub fn force_close_game(
    folders: &civ5vp_core::GameFolders,
    servers: &[std::path::PathBuf],
) -> usize {
    let mut system = System::new();
    system.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_exe(UpdateKind::Never),
    );
    let candidates: Vec<_> = system
        .processes()
        .iter()
        .filter(|(_, process)| {
            let name = process.name().to_string_lossy();
            is_the_game(&name)
                || servers.iter().filter_map(|server| server.file_name()).any(|server| {
                    can_be_named(&server.to_string_lossy(), &name, !cfg!(windows))
                })
        })
        .map(|(pid, _)| *pid)
        .collect();
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&candidates),
        false,
        ProcessRefreshKind::nothing()
            .with_exe(UpdateKind::Always)
            .with_cmd(UpdateKind::Always)
            .with_environ(UpdateKind::Always),
    );
    let mut ended = 0;
    for servers_now in [false, true] {
        for pid in &candidates {
            let Some(process) = system.process(*pid) else {
                continue;
            };
            let name = process.name().to_string_lossy();
            let server = !is_the_game(&name);
            let theirs = if server {
                is_the_patch_server(process, servers, folders)
            } else {
                is_the_players(process, folders)
            };
            if server != servers_now || !theirs {
                continue;
            }
            let ended_it = process.kill();
            crate::log_detail(&format!(
                "force-close: {name} ({pid}) {}",
                if ended_it { "ended" } else { "could not be ended" }
            ));
            ended += usize::from(ended_it);
        }
    }
    ended
}

/// Whether the process called `name` can be the program `file`. Where names are `cut`, as the
/// kernel's are under Proton, its first 15 characters are all there is to go by.
fn can_be_named(file: &str, name: &str, cut: bool) -> bool {
    file.eq_ignore_ascii_case(name)
        || cut && file.get(..15).is_some_and(|start| start.eq_ignore_ascii_case(name))
}

/// Whether `process` is the player's patch's server. On Windows its program is one of `servers`.
/// Under Proton the program is Wine's, and the arguments name the server by a Windows path: that
/// has to end as one of `servers` does, in the player's own Wine prefix.
fn is_the_patch_server(
    process: &sysinfo::Process,
    servers: &[std::path::PathBuf],
    folders: &civ5vp_core::GameFolders,
) -> bool {
    if cfg!(windows) {
        process
            .exe()
            .is_some_and(|exe| servers.iter().any(|server| same_file(exe, server)))
    } else {
        names_a_server(process.cmd(), servers) && is_the_players(process, folders)
    }
}

/// Whether the first of `arguments`, a Windows path, is one of `servers` as far as its folder
/// `VP64` in the pack's: `...\<pack>\VP64\<name>`.
fn names_a_server(arguments: &[std::ffi::OsString], servers: &[std::path::PathBuf]) -> bool {
    let tail = |path: &str| -> Vec<String> {
        let mut parts: Vec<String> = path
            .to_ascii_lowercase()
            .replace('\\', "/")
            .rsplit('/')
            .take(3)
            .map(str::to_owned)
            .collect();
        parts.reverse();
        parts
    };
    arguments.first().is_some_and(|program| {
        let program = tail(&program.to_string_lossy());
        program.len() == 3
            && servers
                .iter()
                .any(|server| tail(&server.to_string_lossy()) == program)
    })
}

/// Whether `process` is of the player's own game, as [`force_close_game`] says.
fn is_the_players(process: &sysinfo::Process, folders: &civ5vp_core::GameFolders) -> bool {
    if cfg!(windows) {
        process.exe().is_some_and(|exe| within(exe, &folders.game_root))
    } else {
        process
            .environ()
            .iter()
            .filter_map(|variable| variable.to_str()?.strip_prefix("WINEPREFIX="))
            .any(|prefix| within(&folders.mods, std::path::Path::new(prefix)))
    }
}

/// Whether `path` is `root` or inside it, the two as the system resolves them where it can.
fn within(path: &std::path::Path, root: &std::path::Path) -> bool {
    resolved(path).starts_with(resolved(root))
}

/// Whether the two are one file, as the system resolves them where it can.
fn same_file(one: &std::path::Path, other: &std::path::Path) -> bool {
    resolved(one) == resolved(other)
}

fn resolved(path: &std::path::Path) -> std::path::PathBuf {
    let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    // Windows' names are the same in any case.
    if cfg!(windows) {
        std::path::PathBuf::from(path.to_string_lossy().to_lowercase())
    } else {
        path
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::{
        can_be_named, is_steam, is_the_game, launches_the_game, names_a_server, same_file, within,
    };

    fn arguments(line: &str) -> Vec<std::ffi::OsString> {
        line.split(' ').map(std::ffi::OsString::from).collect()
    }

    #[test]
    fn steams_launcher_for_the_game_is_told_from_another_games() {
        assert!(launches_the_game(&arguments(
            "/home/someone/.local/share/Steam/steamrt64/reaper SteamLaunch AppId=8930 -- \
             /lib/SteamLinuxRuntime_4/_v2-entry-point --verb=waitforexitandrun -- proton run"
        )));
        for other in [
            "/home/someone/.local/share/Steam/steamrt64/reaper SteamLaunch AppId=289070 -- proton",
            // Another game's command that happens to say it.
            "/steamrt64/reaper SteamLaunch AppId=4000 -- some-tool AppId=8930",
            // The game's install scripts, which Steam runs and ends before the game.
            "/home/someone/.local/share/Steam/steamrt64/reaper SteamLaunch AppId=8930 Install=1 \
             -- /lib/SteamLinuxRuntime_4/_v2-entry-point --verb=run -- proton run \
             iscriptevaluator.exe evaluatorscript_8930.vdf",
            "reaper",
            "reaper AppId=8930",
        ] {
            assert!(!launches_the_game(&arguments(other)), "{other}");
        }
    }

    /// The game running under Proton, as Steam or `~/VMs/proton-tests/run-civ5.sh` starts it:
    /// its process found and read. Prints what was seen.
    #[test]
    #[ignore = "needs Civilization V running under Proton"]
    fn the_running_game_is_read() {
        let process = super::read_game_process(None).expect("the game's process");
        let header = &process.program_header;
        println!("ELF class {:?}, closed after {:?} s", header.get(4), process.closed_after);
        for line in process.maps.lines().filter(|line| {
            line.to_ascii_lowercase().contains("msimg32") || line.starts_with("ffff0000")
        }) {
            println!("{line}");
        }
        for entry in process.environment.split(|byte| *byte == 0) {
            let entry = String::from_utf8_lossy(entry);
            if entry.starts_with("PROTON_USE_WOW64=") || entry.starts_with("WINEDLLOVERRIDES=") {
                println!("{}", entry.chars().take(80).collect::<String>());
            }
        }
        assert!(header.starts_with(b"\x7fELF"));
    }

    #[test]
    fn the_steam_client_is_recognised_and_its_helpers_are_not() {
        assert!(is_steam("steam"));
        for name in ["steamwebhelper", "steam-runtime-launch-client", "steam.sh", "steamerrorreporter"] {
            assert!(!is_steam(name), "{name}");
        }
    }

    #[test]
    fn the_games_executables_are_recognised_and_the_installer_is_not() {
        for name in [
            "CivilizationV.exe",
            "CivilizationV_DX11.exe",
            "CivilizationV_Tablet.exe",
            "CivilizationV_D",
        ] {
            assert!(is_the_game(name), "{name}");
        }
        for name in ["civ5vp-installer", "steam", "Civ5Launcher", "wineserver"] {
            assert!(!is_the_game(name), "{name}");
        }
    }

    /// Under Proton a server with a longer name than the kernel keeps is looked at too, by as much
    /// of it as there is.
    #[test]
    fn a_servers_name_is_known_by_its_first_15_characters_where_names_are_cut() {
        let file = "VoxPopuliServer.exe";
        assert!(can_be_named(file, "VoxPopuliServer", true));
        assert!(!can_be_named(file, "VoxPopuliServer", false));
        for cut in [true, false] {
            assert!(can_be_named(file, "voxpopuliserver.EXE", cut));
            assert!(can_be_named("server.exe", "Server.exe", cut));
            for other in ["VoxPopuliServe", "VoxPopuliServer.", "server.exe", ""] {
                assert!(!can_be_named(file, other, cut), "{other}");
            }
            assert!(!can_be_named("server.exe", "server", cut));
        }
    }

    /// The patch's server is the program in the player's own pack, as Windows' program path and
    /// Proton's command line say it; any other of that name is no one the force-close ends.
    #[test]
    fn the_patch_server_is_the_one_in_the_players_pack() {
        let home = std::path::Path::new("documents/MODS/(1) Community Patch");
        let servers = [home.join("VP64").join("PatchServer.exe")];
        assert!(same_file(&home.join("VP64/PatchServer.exe"), &servers[0]));
        for other in ["other/VP64/PatchServer.exe", "documents/MODS/VP64/PatchServer.exe"] {
            assert!(!same_file(std::path::Path::new(other), &servers[0]), "{other}");
        }
        let started = |program: &str| vec![program.into(), "--remote".into()];
        let proton = r"S:\users\MODS\(1) Community Patch\VP64\patchserver.EXE";
        assert!(names_a_server(&started(proton), &servers));
        for other in [
            r"S:\users\MODS\(1) Community Patch\VP64\server.exe",
            r"C:\Other\VP64\PatchServer.exe",
            r"C:\SQL\PatchServer.exe",
            "PatchServer.exe",
            "",
        ] {
            assert!(!names_a_server(&started(other), &servers), "{other}");
        }
        assert!(!names_a_server(&[], &servers));
    }

    /// On Windows a server that runs from an install as mods is ended, from the Documents folder,
    /// and one of the same name from another folder is not: two real processes.
    #[cfg(windows)]
    #[test]
    #[expect(
        clippy::disallowed_methods,
        reason = "stand-ins for the server's process, run and ended by the test itself"
    )]
    fn the_server_of_an_install_as_mods_is_ended_and_no_other() {
        let dir = tempfile::tempdir().unwrap();
        let documents = dir.path().join("documents");
        let folders = civ5vp_core::GameFolders {
            mods: documents.join("MODS"),
            text: documents.join("Text"),
            dlc: dir.path().join("game/Assets/DLC"),
            game_root: dir.path().join("game"),
        };
        let system = std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap());
        let start = |folder: &std::path::Path| {
            let program = folder.join("VP64").join("Civ5VpTestServer.exe");
            std::fs::create_dir_all(program.parent().unwrap()).unwrap();
            // A small program of Windows' own that waits until it is ended.
            std::fs::copy(system.join("System32/sort.exe"), &program).unwrap();
            let child = std::process::Command::new(&program)
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::null())
                .spawn()
                .unwrap();
            (program, child)
        };
        let (server, mut theirs) = start(&folders.mods.join("(1) Community Patch"));
        let (_, mut other) = start(&dir.path().join("another"));
        let ended = super::force_close_game(&folders, &[server]);
        let still = other.try_wait().unwrap().is_none();
        other.kill().unwrap();
        other.wait().unwrap();
        let _ = theirs.kill();
        theirs.wait().unwrap();
        assert_eq!(ended, 1);
        assert!(still, "the one that is not in the pack runs on");
    }

    /// Only the player's own game: a process inside the folder given, not one beside it whose
    /// name merely begins the same (`compatdata/8930-test` is not `compatdata/8930`).
    #[test]
    fn a_process_is_the_players_only_inside_their_folder() {
        let dir = tempfile::tempdir().unwrap();
        let prefix = dir.path().join("8930").join("pfx");
        let mods = prefix.join("drive_c").join("MODS");
        let copy = dir.path().join("8930-test").join("pfx");
        std::fs::create_dir_all(&mods).unwrap();
        std::fs::create_dir_all(&copy).unwrap();
        assert!(within(&mods, &prefix));
        assert!(!within(&mods, &copy));
        assert!(!within(&copy.join("drive_c"), &dir.path().join("8930")));
    }

    /// Force-closes a running test copy of the game, as the page's Force-close does the real
    /// one: `CIV5VP_FORCE_CLOSE_DOCS` its Documents folder, `CIV5VP_FORCE_CLOSE_GAME` its game
    /// folder, `CIV5VP_FORCE_CLOSE_SERVER` its patch's server. For the kill tests on the
    /// Community Patch project's test copies (2026-12-05):
    /// what a forced close leaves of the cache and the saves.
    ///
    /// ```bash
    /// CIV5VP_FORCE_CLOSE_DOCS=... CIV5VP_FORCE_CLOSE_GAME=... cargo test -p civ5vp-installer \
    ///     --lib force_close_a_test_copy -- --ignored --nocapture
    /// ```
    #[test]
    #[ignore = "ends a running game"]
    fn force_close_a_test_copy() {
        let folder = |name: &str| {
            std::path::PathBuf::from(std::env::var_os(name).unwrap_or_else(|| panic!("{name}")))
        };
        let documents = folder("CIV5VP_FORCE_CLOSE_DOCS");
        let game = folder("CIV5VP_FORCE_CLOSE_GAME");
        let folders = civ5vp_core::GameFolders {
            mods: documents.join("MODS"),
            text: documents.join("Text"),
            dlc: game.join("Assets").join("DLC"),
            game_root: game,
        };
        let servers = [folder("CIV5VP_FORCE_CLOSE_SERVER")];
        println!(
            "force-close ended {} processes",
            super::force_close_game(&folders, &servers)
        );
    }

    /// A copy of the game run from another Proton prefix - a test copy beside the real one - is
    /// not the player's game running, and a copy from the player's own prefix is (owner,
    /// 2026-12-09: a test copy kept the page on "Closing" after a force-close had ended the
    /// player's game). A real process named as the game's, with each prefix in turn.
    #[cfg(target_os = "linux")]
    #[test]
    #[expect(
        clippy::disallowed_methods,
        reason = "a stand-in for the game's process, run and ended by the test itself"
    )]
    fn a_copy_of_the_game_from_another_prefix_is_not_the_players() {
        let dir = tempfile::tempdir().unwrap();
        let prefix = dir.path().join("compatdata/8930/pfx");
        let documents = prefix.join("drive_c/users/steamuser/Documents/My Games/Sid Meier's Civilization 5");
        let other = dir.path().join("civ5-test/compatdata/8930/pfx");
        let game = dir.path().join("common/Sid Meier's Civilization V");
        for folder in [&documents.join("MODS"), &other, &game] {
            std::fs::create_dir_all(folder).unwrap();
        }
        let folders = civ5vp_core::GameFolders {
            mods: documents.join("MODS"),
            text: documents.join("Text"),
            dlc: game.join("Assets").join("DLC"),
            game_root: game.clone(),
        };
        // A program the kernel names as Proton's game: the first 15 characters of its file. The
        // shell, waiting on input that never comes: a `sleep` may be a multi-call program that
        // will not run under another name, as on GitHub's Ubuntu (2026-12-09).
        let exe = dir.path().join("CivilizationV_DX11.exe");
        std::fs::copy("/bin/sh", &exe).unwrap();
        let run_in = |prefix: &std::path::Path| {
            let mut child = std::process::Command::new(&exe)
                .args(["-c", "read line"])
                .stdin(std::process::Stdio::piped())
                .env("WINEPREFIX", prefix)
                .spawn()
                .unwrap();
            // Until the process table shows it under the game's name.
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while !super::game_is_running(None) && std::time::Instant::now() < deadline {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            let seen = super::game_is_running(Some(&folders));
            let read = super::find_the_game(&mut sysinfo::System::new(), Some(&folders)).is_some();
            child.kill().unwrap();
            child.wait().unwrap();
            (seen, read)
        };
        assert_eq!(run_in(&other), (false, false), "another prefix's copy");
        assert_eq!(run_in(&prefix), (true, true), "the player's");
    }
}

