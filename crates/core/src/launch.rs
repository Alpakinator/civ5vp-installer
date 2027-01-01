//! Launch: start the game with the player's Launch Picks ticked in its Mods menu (ticket 25).
//!
//! The game keeps the ticks of its Mods menu in one place, `Mods.Enabled` in
//! `cache/Civ5ModsDatabase.db`, and every cleared cache loses them. The installer keeps the
//! picks itself and writes them into that database just before it starts the game, so the
//! player opens Mods and presses Next. The installer's own mods - Vox Populi's folders - are
//! not picks: whatever of them is installed is ticked. A Modpack needs no Mods menu, and a
//! Launch with one installed ticks nothing: it unticks only what the pack holds, which ticked
//! as well loads twice. Every other tick is the player's, made in the game for a mod outside
//! the pack, and stays as the game has it.
//!
//! The rules are the Mods menu's own: a mod is ticked with everything in its
//! `<Dependencies>`, unticked with everything that depends on it, and two mods where either
//! names the other under `<Blocks>`, in the version it has, are never ticked together.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::boundaries::{
    BoundaryError, ModRegistration, ModTick, ModpackAssembler, ModsUnticked,
    RegisteredEntryPoint, RegisteredFile, RegisteredRelationship, TicksWritten,
};
use crate::claimed::{ClaimedFolder, GameFolders};
use crate::modinfo;

/// The game's mods database, inside its `cache` folder.
pub const MODS_DATABASE_FILE_NAME: &str = "Civ5ModsDatabase.db";

/// One mod in the MODS folder, as the Launch list shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchMod {
    /// Lowercase, as the Launch Picks hold it.
    pub id: String,
    pub version: u32,
    /// What the Mods menu calls it.
    pub name: String,
    /// Where it is, relative to the MODS folder, with `/`.
    pub folder: String,
    /// What its `.modinfo` says of it for a player.
    pub details: ModDetails,
    /// How many of its parts are on, and how many it has (ADR-0029): the database files its
    /// `.modinfo` has the game run. `None` for a mod with fewer than two.
    pub parts: Option<(usize, usize)>,
    /// Other places in the MODS folder, as `folder` gives this one, holding a mod of the same ID
    /// and version with another `.modinfo` - other files, then. The list shows this one alone, as
    /// it shows one mod per ID, and the game cannot tell the two apart either: its mods database
    /// keys every row of a mod by the two.
    pub same_id_elsewhere: Vec<String>,
    /// Its `.modinfo`.
    modinfo: PathBuf,
    /// What it cannot run without, as ID and name.
    needs: Vec<(String, String)>,
    /// What it cannot run beside, as ID and the versions of it that are meant.
    blocks: Vec<(String, modinfo::VersionRange)>,
}

impl LaunchMod {
    /// The mod's folder: where its `.modinfo` is.
    pub fn root(&self) -> &Path {
        self.modinfo.parent().unwrap_or(Path::new(""))
    }

    /// What to say under the mod when another folder holds a different mod by its ID and
    /// version: a player who downloaded two builds of one mod - Even More Resources and its
    /// build for Unique City States, both version 15 (2026-12-09) - has one of them used without
    /// knowing which.
    pub fn same_id_note(&self) -> Option<String> {
        let (last, others) = self.same_id_elsewhere.split_last()?;
        let elsewhere = if others.is_empty() {
            format!("\"{last}\" has")
        } else {
            let quoted: Vec<String> = others.iter().map(|folder| format!("\"{folder}\"")).collect();
            format!("{} and \"{last}\" have", quoted.join(", "))
        };
        Some(format!(
            "{elsewhere} this mod's ID and version {} too, with other files. The game knows a \
             mod by these alone and cannot tell them apart, and this list and a modpack use \
             \"{}\". Remove the one you do not want from the MODS folder.",
            self.version, self.folder
        ))
    }
}

/// What a mod's `.modinfo` says of it for a player: what the game's Mods menu shows beside a
/// mod. Empty where the mod does not say.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModDetails {
    /// Its one line.
    pub teaser: String,
    /// Its description, with the game's text markup as the mod wrote it: `[NEWLINE]`,
    /// `[COLOR_GREEN]`...`[ENDCOLOR]`, `[ICON_...]`.
    pub description: String,
    pub authors: String,
    pub special_thanks: String,
    /// Whether a saved game made with it needs it from then on.
    pub affects_saved_games: Option<bool>,
    pub supports_multiplayer: Option<bool>,
    /// The mods it cannot run without, by the names it gives them.
    pub needs: Vec<String>,
    /// The mods it is made to work with, but runs without.
    pub works_with: Vec<String>,
    /// The mods it cannot run beside.
    pub blocks: Vec<String>,
}

/// The mods a Launch can tick, read from the MODS folder and the deployed Modpack.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LaunchList {
    /// Sorted by name, as the Mods menu sorts them.
    mods: Vec<LaunchMod>,
    /// The IDs the deployed Modpack has baked in.
    baked: BTreeSet<String>,
    /// The installer's own mods the chosen install brings, whether they are in the MODS folder
    /// yet or not. See [`Self::expect_from`].
    coming: BTreeSet<String>,
    /// The `.modinfo` files in the MODS folder that are no mod, each as "path: why", sorted.
    skipped: Vec<String>,
}

/// Whether `id` is one of the installer's own mods - a Claimed Folder's.
fn is_managed(id: &str) -> bool {
    ClaimedFolder::ALL
        .iter()
        .any(|claimed| claimed.mod_id() == Some(id))
}

/// What a Launch ticks for a set of picks.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LaunchTicks {
    /// Sorted.
    pub ticks: Vec<ModTick>,
    /// Picks left unticked, each as "Name: why", for the log and the player.
    pub dropped: Vec<String>,
}

/// What a Launch's write did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LaunchOutcome {
    pub ticks: LaunchTicks,
    pub written: TicksWritten,
    /// With a Modpack deployed, the mods the Mods menu had ticked that the write unticked, by
    /// ID, sorted: the pack holds them. Empty without a Modpack, where the write unticks every
    /// mod it does not tick.
    pub unticked: Vec<String>,
}

impl LaunchList {
    /// Read the MODS folder and the deployed Modpack. Cheap enough to run on a timer: one
    /// `.modinfo` per mod.
    pub fn of(folders: &GameFolders) -> Self {
        let baked: BTreeSet<String> =
            read_mods(&ClaimedFolder::Modpack.path_in(folders).join("Mods"))
                .0
                .into_iter()
                .map(|found| found.id)
                .collect();
        let (mut mods, mut skipped) = read_mods(&folders.mods);
        skipped.sort();
        mods.sort_by(|a, b| {
            a.name
                .to_lowercase()
                .cmp(&b.name.to_lowercase())
                .then_with(|| a.folder.cmp(&b.folder))
        });
        Self {
            mods,
            baked,
            coming: BTreeSet::new(),
            skipped,
        }
    }

    /// Count the installer's own mods that an install of `configuration` brings as there. Before
    /// the first install Vox Populi is not in the MODS folder, and no mod that needs it could be
    /// ticked: a player had to install, tick and install again (found 2026-12-31).
    pub fn expect_from(&mut self, configuration: &crate::InstallConfiguration) {
        self.coming = crate::modpack::managed_mod_ids(configuration).into_iter().collect();
    }

    /// The `.modinfo` files in the MODS folder the list leaves out, as the game does, each as
    /// "path in MODS: why" - for the log, where a player whose mod is not listed finds why
    /// (owner, 2026-12-09).
    pub fn skipped(&self) -> &[String] {
        &self.skipped
    }

    /// Every mod in the MODS folder, sorted by name.
    pub fn mods(&self) -> &[LaunchMod] {
        &self.mods
    }

    /// The player's own mods: every mod but the installer's. What the page lists to tick.
    pub fn own_mods(&self) -> impl Iterator<Item = &LaunchMod> {
        self.mods.iter().filter(|listed| !is_managed(&listed.id))
    }

    /// The top-level MODS folder `id` is in, as a Modpack bakes it in.
    pub fn top_folder(&self, id: &str) -> Option<&str> {
        let listed = self.find(id)?;
        listed.folder.split('/').next()
    }

    /// The player's other mods in `id`'s top-level MODS folder. A Modpack bakes a folder
    /// whole, so these go into a pack with `id` or `id` stays out of it.
    pub fn folder_mates(&self, id: &str) -> Vec<&LaunchMod> {
        let Some(top) = self.top_folder(id) else {
            return Vec::new();
        };
        self.own_mods()
            .filter(|listed| listed.id != id && listed.folder.split('/').next() == Some(top))
            .collect()
    }

    /// The picks as a Launch sees them: the player's, and every installed mod of the
    /// installer's own, which are always ticked.
    fn with_managed(&self, picks: &[String]) -> Vec<String> {
        let mut all: BTreeSet<String> = picks.iter().cloned().collect();
        all.extend(
            self.mods
                .iter()
                .filter(|listed| is_managed(&listed.id))
                .map(|listed| listed.id.clone()),
        );
        all.into_iter().collect()
    }

    /// Whether a Modpack is deployed - it loads without the Mods menu.
    pub fn modpack_deployed(&self) -> bool {
        !self.baked.is_empty()
    }

    /// Whether the deployed Modpack has `id` baked in.
    pub(crate) fn is_baked(&self, id: &str) -> bool {
        self.baked.contains(id)
    }

    /// The player's own mods the deployed Modpack holds, by ID, sorted: every mod baked into it
    /// but the installer's.
    pub(crate) fn own_mods_in_the_modpack(&self) -> Vec<String> {
        self.baked
            .iter()
            .filter(|id| !is_managed(id))
            .cloned()
            .collect()
    }

    /// What the deployed Modpack holds, by ID, sorted: what a Launch beside it unticks in the
    /// Mods menu, since ticked as well it loads twice. Empty without a Modpack.
    ///
    /// The mods baked into it, and the mods the installer deploys itself whether it has them or
    /// not: beside a pack they are what a Modpack Deployment left of an earlier Mods Deployment,
    /// and the pack is how those mods reach the game, or, with Own Mods Only, how they do not.
    /// Nothing else: a mod outside the pack that needs one of these is the player's tick, and
    /// what the game does with it is what it does without the launcher.
    pub fn held_by_the_modpack(&self) -> Vec<String> {
        if !self.modpack_deployed() {
            return Vec::new();
        }
        let held: BTreeSet<&str> = self
            .baked
            .iter()
            .map(String::as_str)
            .chain(ClaimedFolder::ALL.iter().filter_map(|claimed| claimed.mod_id()))
            .collect();
        held.into_iter().map(str::to_owned).collect()
    }

    /// Of `game`, the IDs the Mods menu has ticked, the ones a Launch leaves ticked
    /// beside the deployed Modpack, sorted: every one it does not hold
    /// ([`Self::held_by_the_modpack`]), which loads when the game is started through 'Mods' -
    /// as without the launcher, where the game keeps a tick until the player takes it off.
    /// Empty without a Modpack.
    pub fn ticked_outside_the_modpack(&self, game: &[String]) -> Vec<String> {
        let held = self.held_by_the_modpack();
        if held.is_empty() {
            return Vec::new();
        }
        let mut kept: Vec<String> = game
            .iter()
            .filter(|id| !held.contains(id))
            .cloned()
            .collect();
        kept.sort();
        kept.dedup();
        kept
    }

    fn find(&self, id: &str) -> Option<&LaunchMod> {
        self.mods.iter().find(|listed| listed.id == id)
    }

    /// `id` and everything it needs that the list holds, transitively, by ID.
    pub fn needs_of(&self, id: &str) -> Vec<String> {
        let mut found: Vec<String> = Vec::new();
        let mut queue = vec![id.to_owned()];
        while let Some(next) = queue.pop() {
            if found.contains(&next) {
                continue;
            }
            if let Some(listed) = self.find(&next) {
                queue.extend(listed.needs.iter().map(|(need, _)| need.clone()));
            }
            found.push(next);
        }
        found
    }

    /// `id` and everything it needs, transitively: the mods ticking it ticks. `Err` names a
    /// need the list does not hold and the chosen install does not bring.
    fn with_needs(&self, id: &str) -> Result<Vec<&LaunchMod>, String> {
        let mut found: Vec<&LaunchMod> = Vec::new();
        let mut queue = vec![id.to_owned()];
        while let Some(next) = queue.pop() {
            if found.iter().any(|listed| listed.id == next) {
                continue;
            }
            let Some(listed) = self.find(&next) else {
                if self.coming.contains(&next) {
                    continue;
                }
                return Err(next);
            };
            queue.extend(listed.needs.iter().map(|(need, _)| need.clone()));
            found.push(listed);
        }
        Ok(found)
    }

    /// Why `id` cannot be ticked beside `picks`, as a clause for after its name; `None` when
    /// it can, or already is.
    pub fn why_not(&self, picks: &[String], id: &str) -> Option<String> {
        if picks.iter().any(|pick| pick == id) {
            return None;
        }
        let wanted = match self.with_needs(id) {
            Ok(wanted) => wanted,
            Err(missing) => return Some(self.missing_need(id, &missing)),
        };
        let picks = self.with_managed(picks);
        let ticked: Vec<&LaunchMod> = picks.iter().filter_map(|pick| self.find(pick)).collect();
        for new in &wanted {
            for old in &ticked {
                if clash(new, old) {
                    return Some(if new.id == id && is_managed(&old.id) {
                        format!("it cannot run beside {}", old.name)
                    } else if new.id == id {
                        format!("it cannot run beside {}, which is ticked", old.name)
                    } else {
                        format!("it needs {}, which cannot run beside {}", new.name, old.name)
                    });
                }
            }
        }
        None
    }

    fn missing_need(&self, id: &str, missing: &str) -> String {
        let title = self
            .mods
            .iter()
            .flat_map(|listed| &listed.needs)
            .find(|(need, _)| need == missing)
            .map_or_else(|| missing.to_owned(), |(_, title)| title.clone());
        if self.baked.contains(missing) {
            format!(
                "it needs {title}, which only the modpack holds: add {} to the modpack instead",
                self.find(id).map_or("it", |listed| listed.name.as_str())
            )
        } else {
            format!("it needs {title}, which is not in the MODS folder")
        }
    }

    /// The picks with `id` ticked, and everything it needs. Unchanged when
    /// [`Self::why_not`] has a reason.
    pub fn tick(&self, picks: &[String], id: &str) -> Vec<String> {
        if self.why_not(picks, id).is_some() {
            return picks.to_vec();
        }
        let mut ticked: BTreeSet<String> = picks.iter().cloned().collect();
        if let Ok(wanted) = self.with_needs(id) {
            // The installer's own mods are not picks: they are ticked while installed.
            ticked.extend(
                wanted
                    .into_iter()
                    .filter(|listed| !is_managed(&listed.id))
                    .map(|listed| listed.id.clone()),
            );
        }
        ticked.into_iter().collect()
    }

    /// `picks` with what the player changed in the game's own Mods menu since the installer
    /// last wrote its ticks (`written`, the player's mods it ticked then), so the two agree both
    /// ways. Only the player's own mods: the installer's are ticked whatever the menu says.
    ///
    /// The game never ticks a mod by itself, so a mod ticked there that was not written ticked
    /// is the player's and joins the picks. An untick may be the game's own doing - a cleared
    /// cache starts a database with nothing ticked, and the game unticks every mod it scans
    /// again - so one is taken only where `may_untick` vouches for it: the same database the
    /// installer wrote, the mod's files unchanged since. Without a record of a write, only
    /// ticks are taken.
    pub fn with_game_changes(
        &self,
        picks: &[String],
        written: Option<&[String]>,
        game: &[String],
        may_untick: &dyn Fn(&LaunchMod) -> bool,
    ) -> Vec<String> {
        let mut result: BTreeSet<String> = picks.iter().cloned().collect();
        let ticked_in_game: BTreeSet<&str> = game.iter().map(String::as_str).collect();
        let was_written = |id: &str| match written {
            Some(written) => written.iter().any(|w| w == id),
            None => picks.iter().any(|p| p == id),
        };
        for listed in self.own_mods() {
            let now = ticked_in_game.contains(listed.id.as_str());
            if now && !was_written(&listed.id) {
                result.insert(listed.id.clone());
            }
            if !now && written.is_some() && was_written(&listed.id) && may_untick(listed) {
                result.remove(&listed.id);
            }
        }
        result.into_iter().collect()
    }

    /// The picks with `id` ticked, and what it needs that the list has, whatever the Mods
    /// menu's rules say: for a Modpack, whose own rules decide what goes in.
    pub fn tick_regardless(&self, picks: &[String], id: &str) -> Vec<String> {
        let mut ticked: BTreeSet<String> = picks.iter().cloned().collect();
        let mut queue = vec![id.to_owned()];
        while let Some(next) = queue.pop() {
            let Some(listed) = self.find(&next) else {
                continue;
            };
            if is_managed(&listed.id) || !ticked.insert(listed.id.clone()) && next != id {
                continue;
            }
            queue.extend(listed.needs.iter().map(|(need, _)| need.clone()));
        }
        ticked.into_iter().collect()
    }

    /// The picks with `id` unticked, and every ticked mod that needs it, transitively.
    pub fn untick(&self, picks: &[String], id: &str) -> Vec<String> {
        let mut gone = vec![id.to_owned()];
        let mut kept: Vec<String> = picks.iter().filter(|pick| *pick != id).cloned().collect();
        while let Some(next) = gone.pop() {
            let (dropped, rest): (Vec<String>, Vec<String>) = kept.into_iter().partition(|pick| {
                self.find(pick)
                    .is_some_and(|listed| listed.needs.iter().any(|(need, _)| *need == next))
            });
            kept = rest;
            gone.extend(dropped);
        }
        kept
    }

    /// What a Launch ticks: every pick the list holds whose needs are ticked too and that
    /// clashes with no earlier one. Picks can go stale between runs - a mod removed, or
    /// replaced by a version that needs something new - so they are checked again here.
    pub fn ticks(&self, picks: &[String]) -> LaunchTicks {
        if self.modpack_deployed() {
            // The pack loads its mods by itself, so none is ticked in the Mods menu; the write
            // unticks there only what the pack holds (`untick_what_the_pack_holds`).
            return LaunchTicks::default();
        }
        let picks = self.with_managed(picks);
        let picked: BTreeSet<&str> = picks.iter().map(String::as_str).collect();
        let mut kept: Vec<&LaunchMod> = Vec::new();
        let mut dropped = Vec::new();
        for listed in self
            .mods
            .iter()
            .filter(|listed| picked.contains(listed.id.as_str()))
        {
            if let Some(old) = kept.iter().find(|old| clash(listed, old)) {
                dropped.push(format!("{}: cannot run beside {}", listed.name, old.name));
            } else {
                kept.push(listed);
            }
        }
        // A mod whose need went is dropped, and that can take another's need with it.
        loop {
            let ids: BTreeSet<&str> = kept.iter().map(|listed| listed.id.as_str()).collect();
            let Some(at) = kept.iter().position(|listed| {
                listed
                    .needs
                    .iter()
                    .any(|(need, _)| !ids.contains(need.as_str()))
            }) else {
                break;
            };
            let listed = kept.remove(at);
            let (_, title) = listed
                .needs
                .iter()
                .find(|(need, _)| !ids.contains(need.as_str()))
                .cloned()
                .unwrap_or_default();
            dropped.push(format!(
                "{}: needs {title}, which is not ticked",
                listed.name
            ));
        }
        let mut ticks: Vec<ModTick> = kept
            .iter()
            .map(|listed| ModTick {
                id: listed.id.clone(),
                version: listed.version,
            })
            .collect();
        ticks.sort();
        LaunchTicks { ticks, dropped }
    }
}

/// The IDs of every mod under `folder`.
pub(crate) fn mod_ids_under(folder: &Path) -> Vec<String> {
    read_mods(folder).0.into_iter().map(|listed| listed.id).collect()
}

/// Whether either names the other under `<Blocks>`, in the version the other has.
fn clash(a: &LaunchMod, b: &LaunchMod) -> bool {
    let names = |one: &LaunchMod, other: &LaunchMod| {
        one.blocks
            .iter()
            .any(|(id, versions)| *id == other.id && versions.holds(Some(other.version)))
    };
    names(a, b) || names(b, a)
}

/// Every mod under `folder`, at any depth, as the game finds them: each `.modinfo` is one.
/// Where one ID is there in several versions, the newest, which is the one the Mods menu
/// ticks. Unreadable and malformed modinfos are skipped: the game skips them too. They come
/// second, each as "path: why", the path under `folder`.
///
/// Links are followed, as the game follows them - on Windows a junction, under Proton a
/// symlink: a mod kept as a link is listed, or every Play would untick it for not being seen.
/// Each real folder is read once, so a link back up the tree ends there.
fn read_mods(folder: &Path) -> (Vec<LaunchMod>, Vec<String>) {
    let mut found: Vec<LaunchMod> = Vec::new();
    let mut skipped: Vec<String> = Vec::new();
    // Each folder to read, with where it really is. A folder's kind comes with its listing,
    // and its real place follows from its parent's: only a link is asked about by itself. The
    // page reads this tree every few seconds, and a MODS folder holds thousands of files - a
    // question each, as it once was, is what made the page stutter on Windows (2026-12-01).
    let mut stack = vec![(folder.to_path_buf(), std::fs::canonicalize(folder).ok())];
    let mut read: BTreeSet<PathBuf> = BTreeSet::new();
    while let Some((dir, real)) = stack.pop() {
        if let Some(real) = &real
            && !read.insert(real.clone())
        {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut listed: Vec<(PathBuf, std::fs::FileType)> = entries
            .flatten()
            .filter_map(|entry| Some((entry.path(), entry.file_type().ok()?)))
            .collect();
        listed.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        for (path, kind) in listed {
            let (is_dir, real_child) = if kind.is_symlink() {
                // Followed: what it leads to, and where that is.
                let Ok(leads_to) = std::fs::metadata(&path) else {
                    continue;
                };
                let is_dir = leads_to.is_dir();
                (
                    is_dir,
                    is_dir.then(|| std::fs::canonicalize(&path).ok()).flatten(),
                )
            } else {
                let real_child = match (&real, path.file_name()) {
                    (Some(real), Some(name)) if kind.is_dir() => Some(real.join(name)),
                    _ => None,
                };
                (kind.is_dir(), real_child)
            };
            if is_dir {
                stack.push((path, real_child));
                continue;
            }
            let is_modinfo = path
                .extension()
                .and_then(|extension| extension.to_str())
                .is_some_and(|extension| extension.eq_ignore_ascii_case("modinfo"));
            if !is_modinfo {
                continue;
            }
            let listed = match read_mod(folder, &path) {
                Ok(listed) => listed,
                Err(why) => {
                    let shown = path.strip_prefix(folder).unwrap_or(&path);
                    let shown: Vec<String> = shown
                        .components()
                        .map(|part| part.as_os_str().to_string_lossy().into_owned())
                        .collect();
                    skipped.push(format!("{}: {why}", shown.join("/")));
                    continue;
                }
            };
            match found.iter_mut().find(|known| known.id == listed.id) {
                Some(known) if known.version < listed.version => *known = listed,
                Some(known)
                    if known.version == listed.version
                        && std::fs::read(&known.modinfo).ok()
                            != std::fs::read(&listed.modinfo).ok() =>
                {
                    known.same_id_elsewhere.push(listed.folder);
                }
                Some(_) => {}
                None => found.push(listed),
            }
        }
    }
    (found, skipped)
}

/// The mod `path` describes, or why it describes none.
fn read_mod(folder: &Path, path: &Path) -> Result<LaunchMod, &'static str> {
    let bytes = std::fs::read(path).map_err(|_| "it cannot be read")?;
    let text = String::from_utf8_lossy(&bytes);
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let id = modinfo::mod_id(text)
        .map(|id| id.trim().to_ascii_lowercase())
        .filter(|id| !id.is_empty())
        .ok_or("it gives no mod ID (<Mod id=\"...\">)")?;
    let version = modinfo::mod_version(text).ok_or("it gives no version (<Mod version=\"...\">)")?;
    let relative = path
        .parent()
        .and_then(|parent| parent.strip_prefix(folder).ok())
        .map(|relative| {
            relative
                .components()
                .map(|part| part.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/")
        })
        .unwrap_or_default();
    let name = modinfo::mod_name(text).unwrap_or_else(|| relative.clone());
    let named = |list: Vec<modinfo::NamedMod>| {
        list.into_iter()
            .map(|named| (named.id, named.title))
            .collect::<Vec<_>>()
    };
    let property = |name: &str| modinfo::property(text, name).unwrap_or_default();
    let flag = |name: &str| match property(name).as_str() {
        "1" => Some(true),
        "0" => Some(false),
        _ => None,
    };
    let titles = |list: Vec<modinfo::NamedMod>| {
        list.into_iter()
            .map(|named| named.title.trim().to_owned())
            .collect::<Vec<_>>()
    };
    let details = ModDetails {
        teaser: property("Teaser"),
        description: property("Description"),
        authors: property("Authors"),
        special_thanks: property("SpecialThanks"),
        affects_saved_games: flag("AffectsSavedGames"),
        supports_multiplayer: flag("SupportsMultiplayer"),
        needs: titles(modinfo::dependencies(text)),
        works_with: titles(modinfo::references(text)),
        blocks: titles(modinfo::blocks(text)),
    };
    Ok(LaunchMod {
        id,
        version,
        name,
        folder: relative,
        details,
        parts: path.parent().and_then(crate::parts::counts),
        same_id_elsewhere: Vec::new(),
        modinfo: path.to_path_buf(),
        needs: named(modinfo::dependencies(text)),
        blocks: modinfo::blocks(text)
            .into_iter()
            .map(|blocked| (blocked.id, blocked.versions))
            .collect(),
    })
}

/// The game's mods database for `folders`, when they say where the `cache` folder is.
pub(crate) fn mods_database(folders: &GameFolders) -> Option<PathBuf> {
    folders
        .cache()
        .map(|cache| cache.join(MODS_DATABASE_FILE_NAME))
}

/// Where the installer notes its last write of the ticks, in its work directory.
const WRITTEN_RECORD: &str = "ticks-written.txt";

/// A file's time in nanoseconds since 1970, as the record keeps it.
fn nanos(time: std::io::Result<std::time::SystemTime>) -> Option<u128> {
    time.ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .map(|since| since.as_nanos())
}

/// Note a write: when, into which database - the file, by when it was made, so a database
/// the game started afresh is told from it - and which of the player's mods it ticked. A
/// failure costs only the next read's certainty, so it is not an error.
pub(crate) fn record_written(work_dir: &Path, folders: &GameFolders, ticks: &[ModTick]) {
    let Some(database) = mods_database(folders) else {
        return;
    };
    let metadata = std::fs::metadata(&database);
    let at = nanos(metadata.as_ref().map_or_else(
        |_| Ok(std::time::SystemTime::now()),
        |metadata| metadata.modified(),
    ));
    let born = metadata.ok().and_then(|metadata| nanos(metadata.created()));
    let mut text = String::new();
    if let Some(at) = at {
        text.push_str(&format!("written = {at}\n"));
    }
    if let Some(born) = born {
        text.push_str(&format!("database-born = {born}\n"));
    }
    // The installer's own mods under another key: they are no pick, but a database where they
    // and every pick are unticked together is one the game started over (`started_over`).
    for tick in ticks {
        let key = if is_managed(&tick.id) {
            "ticked-managed"
        } else {
            "ticked"
        };
        text.push_str(&format!("{key} = {}\n", tick.id));
    }
    let _ = std::fs::create_dir_all(work_dir);
    let _ = std::fs::write(work_dir.join(WRITTEN_RECORD), text);
}

/// The last write, as [`record_written`] noted it.
struct Written {
    at: Option<u128>,
    born: Option<u128>,
    ticked: Vec<String>,
    /// The installer's own mods the write ticked; none in a record of an older build.
    managed: Vec<String>,
}

impl Written {
    /// Whether the game holds nothing of what the write ticked: not one pick, and not one of
    /// the installer's own mods, which a player unticking their mods in the Mods menu leaves
    /// ticked. That is a database the game started over - a cleared cache, or one it took for
    /// stale and scanned again - whatever the file's times say: Windows gives a file made
    /// within seconds of one deleted under the same name the old one's creation time, and the
    /// game may empty a database without replacing the file. Only where the write ticked one of
    /// the installer's own mods, so that a player's only mod unticked is still theirs.
    fn started_over(&self, game: &[String]) -> bool {
        !self.managed.is_empty()
            && !self
                .managed
                .iter()
                .chain(&self.ticked)
                .any(|id| game.contains(id))
    }
}

fn read_written(work_dir: &Path) -> Option<Written> {
    let text = std::fs::read_to_string(work_dir.join(WRITTEN_RECORD)).ok()?;
    let value = |key: &str| {
        text.lines()
            .find_map(|line| line.strip_prefix(key)?.strip_prefix(" = "))
            .and_then(|value| value.trim().parse().ok())
    };
    let ids = |key: &str| -> Vec<String> {
        text.lines()
            .filter_map(|line| line.strip_prefix(key))
            .map(|id| id.trim().to_owned())
            .collect()
    };
    Some(Written {
        at: value("written"),
        born: value("database-born"),
        ticked: ids("ticked = "),
        managed: ids("ticked-managed = "),
    })
}

/// The picks with the player's changes in the game's Mods menu taken in
/// ([`LaunchList::with_game_changes`]), or `None` when there is nothing to take: no database,
/// a Modpack deployed, or no change.
///
/// With a Modpack the picks are what the pack holds, and a mod ticked in the Mods menu beside
/// it is one the player loads outside it, through 'Mods': taken in, it would go into the next
/// pack unasked. It is not lost either: a Launch leaves it ticked, and records that it ticked
/// nothing, so should the Mods menu become what is played without the cache cleared - the pack
/// taken out by hand - it is the player's tick there, and joins the picks.
pub(crate) fn picks_from_the_game(
    folders: &GameFolders,
    list: &LaunchList,
    picks: &[String],
    work_dir: &Path,
    assembler: &dyn ModpackAssembler,
) -> Option<Vec<String>> {
    if list.modpack_deployed() {
        return None;
    }
    let database = mods_database(folders)?;
    let game = game_ticks(folders, assembler)?;
    let written = read_written(work_dir);
    // The same database file as the write's, or a new one the game started afresh - told by
    // the file, and again by what is in it.
    let born_now = std::fs::metadata(&database)
        .ok()
        .and_then(|metadata| nanos(metadata.created()));
    let same_database = matches!(
        (&written, born_now),
        (Some(Written { born: Some(then), .. }), Some(now)) if *then == now
    ) && !written
        .as_ref()
        .is_some_and(|written| written.started_over(&game));
    let at = written.as_ref().and_then(|written| written.at);
    let may_untick = |listed: &LaunchMod| {
        let changed = nanos(std::fs::metadata(&listed.modinfo).and_then(|m| m.modified()));
        same_database && matches!((changed, at), (Some(changed), Some(at)) if changed <= at)
    };
    let adopted = list.with_game_changes(
        picks,
        written.as_ref().map(|written| written.ticked.as_slice()),
        &game,
        &may_untick,
    );
    let before: BTreeSet<&String> = picks.iter().collect();
    let after: BTreeSet<&String> = adopted.iter().collect();
    (before != after).then_some(adopted)
}

/// The IDs the game's mods database has ticked now, sorted; `None` when there is no database
/// or it cannot be read.
pub(crate) fn game_ticks(
    folders: &GameFolders,
    assembler: &dyn ModpackAssembler,
) -> Option<Vec<String>> {
    let database = mods_database(folders)?;
    let ticks = assembler.read_mod_ticks(&database).ok()??;
    let mut ids: Vec<String> = ticks.into_iter().map(|tick| tick.id).collect();
    ids.sort_unstable();
    ids.dedup();
    Some(ids)
}

/// Write what a Launch ticks for `picks` into the game's mods database.
pub(crate) fn write_ticks(
    folders: &GameFolders,
    list: &LaunchList,
    picks: &[String],
    assembler: &dyn ModpackAssembler,
) -> Result<LaunchOutcome, BoundaryError> {
    let Some(database) = mods_database(folders) else {
        return Err(BoundaryError::new(
            "The MODS and Text folders are not in the same Civilization 5 folder, so the \
             installer cannot tell where the game keeps its mod ticks.",
            format!(
                "launch: no cache folder for MODS {} and Text {}",
                folders.mods.display(),
                folders.text.display()
            ),
        ));
    };
    if list.modpack_deployed() {
        return untick_what_the_pack_holds(folders, list, &database, assembler);
    }
    let ticks = list.ticks(picks);
    let mods_root = crate::detect::as_the_game_spells(&folders.mods).ok_or_else(|| {
        BoundaryError::new(
            "The installer cannot tell how the game names the MODS folder, so it cannot tick \
             mods. Tick them in the Mods menu instead.",
            format!("launch: no game spelling for {}", folders.mods.display()),
        )
    })?;
    let mut registrations = Vec::new();
    for tick in &ticks.ticks {
        let Some(listed) = list.find(&tick.id) else {
            continue;
        };
        registrations.push(registration(listed, &mods_root).ok_or_else(|| {
            BoundaryError::new(
                format!(
                    "Could not read the .modinfo of {}, so it cannot be ticked. Tick it in the \
                     Mods menu instead.",
                    listed.name
                ),
                format!("launch: unreadable {}", listed.modinfo.display()),
            )
        })?);
    }
    let written = assembler.write_mod_ticks(&database, &registrations)?;
    Ok(LaunchOutcome {
        ticks,
        written,
        unticked: Vec::new(),
    })
}

/// The mods ticked in the Mods menu beside the Modpack in the game, by ID, sorted
/// ([`LaunchList::ticked_outside_the_modpack`]); empty without one, or without a mods
/// database. Read before a Deployment clears the cache, which takes them with it.
pub(crate) fn ticked_beside(
    folders: &GameFolders,
    assembler: &dyn ModpackAssembler,
) -> Vec<String> {
    let list = LaunchList::of(folders);
    if !list.modpack_deployed() {
        return Vec::new();
    }
    list.ticked_outside_the_modpack(&game_ticks(folders, assembler).unwrap_or_default())
}

/// After a Modpack Deployment, which cleared the cache: tick again in the Mods menu the mods of
/// `beside` ([`ticked_beside`], read before it) that the new pack does not hold, so that a mod
/// the player keeps there beside the pack survives every update and rebuild of it. The new
/// database is made as a Launch without a Modpack makes one, each mod written whole as the game
/// writes it when it scans. The names of the ones ticked, by the list, or with the failure.
pub(crate) fn tick_again_beside(
    folders: &GameFolders,
    beside: &[String],
    assembler: &dyn ModpackAssembler,
) -> Result<Vec<String>, (Vec<String>, BoundaryError)> {
    let list = LaunchList::of(folders);
    let again = list.ticked_outside_the_modpack(beside);
    let listed: Vec<&LaunchMod> = list
        .mods
        .iter()
        .filter(|listed| again.contains(&listed.id))
        .collect();
    let names: Vec<String> = listed.iter().map(|listed| listed.name.clone()).collect();
    if listed.is_empty() {
        return Ok(names);
    }
    let failed = |error: BoundaryError| (names.clone(), error);
    let database = mods_database(folders).ok_or_else(|| {
        failed(BoundaryError::new(
            "The installer cannot tell where the game keeps its mod ticks.",
            "launch: no cache folder to tick the mods beside the modpack in again",
        ))
    })?;
    let mods_root = crate::detect::as_the_game_spells(&folders.mods).ok_or_else(|| {
        failed(BoundaryError::new(
            "The installer cannot tell how the game names the MODS folder.",
            format!("launch: no game spelling for {}", folders.mods.display()),
        ))
    })?;
    // A `.modinfo` that cannot be read now is not ticked, nor named as ticked.
    let (registrations, ticked): (Vec<ModRegistration>, Vec<String>) = listed
        .iter()
        .filter_map(|listed| Some((registration(listed, &mods_root)?, listed.name.clone())))
        .unzip();
    assembler
        .write_mod_ticks(&database, &registrations)
        .map_err(failed)?;
    Ok(ticked)
}

/// A Launch with a Modpack deployed: nothing ticked, and in the Mods menu only what the pack
/// holds unticked ([`LaunchList::held_by_the_modpack`]). Every other tick stays as the game has
/// it - not written whole either, where the game would scan the mod again: what the game does
/// to it then, it would do without the launcher too.
///
/// What to untick comes from the list alone, and the database is opened once, to be written,
/// as through the Mods menu: a game that crashed while writing it leaves a journal that only a
/// connection able to write rolls back, and a read-only read first failed on it and kept the
/// game from starting (review, 2026-12-21, with a journal left by a killed writer).
///
/// The ticks left are put in folder order, as the ticks of a Launch without a Modpack are. The
/// game's own scan writes the rows in that order, and a cleared cache - every Deployment clears
/// it - gives that order again; a row leaves it when the game scans a mod added or changed
/// since the cache was made, and appends it, so that it loads after mods listed after it -
/// which is when the game scanned it, and nothing the player chose.
fn untick_what_the_pack_holds(
    folders: &GameFolders,
    list: &LaunchList,
    database: &Path,
    assembler: &dyn ModpackAssembler,
) -> Result<LaunchOutcome, BoundaryError> {
    let held = list.held_by_the_modpack();
    // Every listed mod the pack does not hold: the untick orders those of them still ticked.
    // Without the game's spelling of the MODS folder no registration can be made, and the rows
    // keep the order they have: the unticks are what matters.
    let kept: Vec<ModRegistration> = crate::detect::as_the_game_spells(&folders.mods)
        .map(|mods_root| {
            list.mods
                .iter()
                .filter(|listed| !held.contains(&listed.id))
                .filter_map(|listed| registration(listed, &mods_root))
                .collect()
        })
        .unwrap_or_default();
    let ModsUnticked { unticked, ticked } = assembler.untick_mods(database, &held, &kept)?;
    Ok(LaunchOutcome {
        ticks: LaunchTicks::default(),
        written: TicksWritten {
            ticked,
            registered: Vec::new(),
        },
        unticked,
    })
}

/// `path` as Wine shows it to a Windows program: the part inside a prefix's `drive_c` under
/// `C:\`, `\`-separated, its case kept. `None` outside any `drive_c`.
pub(crate) fn wine_spelling(path: &Path) -> Option<String> {
    let parts: Vec<String> = path
        .components()
        .map(|part| part.as_os_str().to_str().map(str::to_owned))
        .collect::<Option<_>>()?;
    let drive = parts.iter().rposition(|part| part == "drive_c")?;
    Some(format!("C:\\{}", parts[drive + 1..].join("\\")))
}

/// A file's last-write time as Windows - and Wine - report it: 100-nanosecond ticks since 1601.
fn filetime(path: &Path) -> Option<u64> {
    const SINCE_1601: u64 = 116_444_736_000_000_000;
    let modified = std::fs::metadata(path).ok()?.modified().ok()?;
    let since_1970 = modified.duration_since(std::time::UNIX_EPOCH).ok()?;
    let ticks = since_1970.as_secs() * 10_000_000 + u64::from(since_1970.subsec_nanos()) / 100;
    Some(ticks + SINCE_1601)
}

/// What the game's scan writes for `listed`, read from its `.modinfo` (ticket 19).
fn registration(listed: &LaunchMod, mods_root: &str) -> Option<ModRegistration> {
    use crate::xml_scan;
    let bytes = std::fs::read(&listed.modinfo).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let masked = xml_scan::mask_comments(text);
    let xml = masked.as_str();
    let root = xml_scan::first(xml, 0..xml.len(), "Mod")?;
    let id = modinfo::unescape_xml(xml_scan::raw_attribute(xml, &root, "id")?);
    let version = modinfo::version_number(xml_scan::raw_attribute(xml, &root, "version")?);
    let inner = root.inner.clone();
    let value = |element: &xml_scan::Element| modinfo::unescape_xml(xml_scan::text(xml, element));
    let attribute = |element: &xml_scan::Element, name: &str| {
        xml_scan::raw_attribute(xml, element, name).map(modinfo::unescape_xml)
    };

    let properties = xml_scan::first(xml, inner.clone(), "Properties")
        .map(|properties| {
            xml_scan::children(xml, properties.inner.clone())
                .into_iter()
                .map(|(name, element)| (name, value(&element)))
                .collect()
        })
        .unwrap_or_default();

    let mut files: Vec<RegisteredFile> = xml_scan::first(xml, inner.clone(), "Files")
        .map(|files| {
            xml_scan::elements(xml, files.inner.clone(), "File")
                .iter()
                .map(|file| RegisteredFile {
                    path: value(file),
                    md5: attribute(file, "md5"),
                    import: attribute(file, "import")
                        .and_then(|import| import.trim().parse().ok())
                        .unwrap_or(0),
                })
                .collect()
        })
        .unwrap_or_default();
    let modinfo_name = listed.modinfo.file_name()?.to_str()?.to_owned();
    files.push(RegisteredFile {
        path: modinfo_name.clone(),
        md5: None,
        import: 0,
    });

    let actions = xml_scan::first(xml, inner.clone(), "Actions")
        .map(|actions| {
            xml_scan::children(xml, actions.inner.clone())
                .into_iter()
                .flat_map(|(location, element)| {
                    xml_scan::children(xml, element.inner.clone())
                        .into_iter()
                        .map(move |(action, element)| (location.clone(), action, element))
                })
                .map(|(location, action, element)| (location, action, value(&element)))
                .collect()
        })
        .unwrap_or_default();

    let entry_points = xml_scan::first(xml, inner.clone(), "EntryPoints")
        .map(|entry_points| {
            xml_scan::elements(xml, entry_points.inner.clone(), "EntryPoint")
                .iter()
                .map(|entry_point| RegisteredEntryPoint {
                    name: modinfo::unescape_xml(xml_scan::child_text(xml, entry_point, "Name")),
                    description: modinfo::unescape_xml(xml_scan::child_text(
                        xml,
                        entry_point,
                        "Description",
                    )),
                    kind: attribute(entry_point, "type").unwrap_or_default(),
                    file: attribute(entry_point, "file"),
                })
                .collect()
        })
        .unwrap_or_default();

    let mut relationships = Vec::new();
    let mut dlc_relationships = Vec::new();
    let mut game_versions = Vec::new();
    for (section, kind) in [("Dependencies", 2), ("References", 1), ("Blocks", -1)] {
        for listing in xml_scan::elements(xml, inner.clone(), section) {
            for (name, element) in xml_scan::children(xml, listing.inner.clone()) {
                let related = |id: Option<String>| RegisteredRelationship {
                    kind,
                    id: id.unwrap_or_default(),
                    min_version: attribute(&element, "minversion"),
                    max_version: attribute(&element, "maxversion"),
                    title: attribute(&element, "title"),
                };
                match name.as_str() {
                    "Mod" => relationships.push(related(attribute(&element, "id"))),
                    "Dlc" => dlc_relationships.push(related(attribute(&element, "id"))),
                    "Game" => game_versions.push((
                        kind,
                        attribute(&element, "minversion").unwrap_or_default(),
                        attribute(&element, "maxversion").unwrap_or_default(),
                    )),
                    _ => {}
                }
            }
        }
    }

    Some(ModRegistration {
        id,
        version,
        mods_root: mods_root.trim_end_matches('\\').to_owned(),
        folder: listed.folder.replace('/', "\\"),
        modinfo: modinfo_name,
        modinfo_time: filetime(&listed.modinfo)?,
        properties,
        files,
        actions,
        entry_points,
        relationships,
        dlc_relationships,
        game_versions,
    })
}

/// The registrations a Launch would write for every mod in the list, ticked or not - for
/// holding the reading of `.modinfo`s against a database the game built.
pub fn registrations_for_every_mod(
    folders: &GameFolders,
    list: &LaunchList,
) -> Vec<ModRegistration> {
    let Some(mods_root) = crate::detect::as_the_game_spells(&folders.mods) else {
        return Vec::new();
    };
    list.mods
        .iter()
        .filter_map(|listed| registration(listed, &mods_root))
        .collect()
}
