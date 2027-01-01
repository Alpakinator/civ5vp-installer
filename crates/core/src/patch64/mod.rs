//! The Vox Populi 64-bit patch ("VP64"): an add-on to a Vox Populi Release that runs the game
//! DLL in a separate 64-bit program, so the game's 32-bit address space no longer holds the
//! DLL's game state (ADR-0022).
//!
//! The patch is not built here. Each of its releases on GitHub holds two **Patch Packs**, one
//! for the 22-civ DLL and one for the 43-civ one: the files that go into the folder of Vox
//! Populi's DLL, `(1) Community Patch`, beside it. A release describes itself in
//! `vp64-package.json` ([`Patch64Package`], ADR-0050) and has a zip per pack; the ones before
//! that are Inno Setup installers holding both. The source provider downloads and unpacks one
//! ([`Patch64Payload`]); the Core puts the pack whose accepted DLLs name the DLL it is
//! installing into `(1)` ([`layer`]) and turns the patch's switch on in the game's `config.ini`
//! and the patch's own `VP64Options.ini` ([`switch`]).
//!
//! What the patch's own installer does that this one does not need to: back the replaced DLL
//! up and write an install record. `(1)` is a Claimed Folder, replaced whole by every Sync, so
//! the Deployment itself is the record, and Vox Populi's DLL is kept beside the patch's
//! proxy under the name the proxy looks for, `CvGameCore_Expansion2_x86.dll`.

pub(crate) mod built;
pub(crate) mod checks;
pub(crate) mod file_changes;
pub(crate) mod install;
pub(crate) mod layer;
pub(crate) mod offer;
pub(crate) mod options;
pub(crate) mod package;
pub(crate) mod presets;
pub(crate) mod switch;
pub(crate) mod terrain;

pub use install::Patch64Status;
pub use offer::{Patch64Lookup, Patch64Offer};
pub use options::{Patch64OptionSection, Patch64OptionState};
pub use package::{
    Patch64DllBuild, Patch64FileChange, Patch64FileRoot, Patch64Package, Patch64PackageZip,
};
pub use presets::{Patch64Preset, Patch64PresetValue};
pub use switch::Patch64SwitchKeys;
pub use terrain::Patch64GraphicsCaps;

use std::path::PathBuf;
use std::sync::Arc;

/// Where the patch's releases are published: its own repository beside Vox Populi's. One name,
/// so the day it moves is one edit.
pub const PATCH64_REPOSITORY: &str = "VoxPopuliTeam/VP64";

/// The page a player is sent to for the patch's releases.
pub const PATCH64_RELEASES_PAGE: &str = "https://github.com/VoxPopuliTeam/VP64/releases";

/// Where a player reports a problem with the patch: its own project's tracker, where its
/// players report today, not Vox Populi's - the patch is not part of Vox Populi.
pub const PATCH64_ISSUES_PAGE: &str = "https://github.com/VoxPopuliTeam/VP64/issues";

/// The name of Vox Populi's own DLL once the patch's proxy has taken its place: the name the
/// proxy's `vpproxy.ini` (`fallback_dll=`) gives it, and the off switch runs.
pub const KEPT_DLL_FILE_NAME: &str = "CvGameCore_Expansion2_x86.dll";

/// The proxy's own settings file, beside it: `mode=on` or `mode=off`, the patch's off switch.
pub const PROXY_INI_FILE_NAME: &str = "vpproxy.ini";

/// The patch's options file, in the Documents Folder beside `config.ini`.
pub const OPTIONS_FILE_NAME: &str = "VP64Options.ini";

/// One installer of the patch, as a GitHub release lists it. A release can carry several: one
/// per Vox Populi version it is made for (`VP64-Patch-0.1b5-for-VP5.5.exe` and
/// `VP64-Patch-0.1b5-std-only-for-VP5.4.8.exe` are both in release `VP64-0.1b5`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Patch64Release {
    /// The patch's own version, from the installer's name: `0.1b5h2`.
    pub label: String,
    /// The GitHub release's tag: `0.1b5h2`, `VP64-0.1b5`. The source the release was built
    /// from is read at this tag (the EXE builds it knows).
    pub tag: String,
    /// The Vox Populi Release it is made for, as its tag: `Release-5.5`.
    pub vp_release: String,
    /// Whether it carries the 43-civ pack. `std-only` installers do not.
    pub forty_three_civs: bool,
    /// The installer's file name on the release.
    pub asset_name: String,
    /// Where it downloads from.
    pub asset_url: String,
    /// Its size in bytes, as GitHub states it.
    pub size: u64,
    /// Its SHA-256 in lowercase hex, from the release's `SHA256SUMS.txt` or GitHub's own
    /// digest. `None` when the release names none; the download is then checked only by the
    /// installer's own hashes of every file inside it.
    pub sha256: Option<String>,
    /// When it was published, as GitHub writes it (`2026-11-29T06:35:59Z`). Sorts as text.
    pub published: String,
    /// GitHub's pre-release flag.
    pub prerelease: bool,
    /// The optimisation profile its DLL was compiled with, where the release publishes it
    /// (from 0.1b5h2 on): a DLL compiled here uses it too (ADR-0023). Boxed: few releases
    /// have one, and a release is passed about by value.
    pub profile: Option<Box<Patch64Profile>>,
    /// What the release says about itself in `vp64-package.json`, where it has one: it then
    /// installs from its zips, and its options are known before anything is downloaded.
    /// `None`: it installs from its installer. Shared, as a release is passed about by value.
    pub package: Option<Arc<Patch64Package>>,
    /// Its `vp64-package.json` is in a format newer than this installer reads: it cannot be
    /// installed from here until this installer is updated.
    pub needs_newer_launcher: bool,
}

impl Patch64Release {
    /// Whether its options may be changed while the game runs with `in_game` in it: only where it
    /// takes them there, and is the one in the game (ADR-0048). One label can be made for several
    /// Vox Populi versions, each with options of its own.
    pub fn takes_options_in_the_running_game(&self, in_game: Option<&Self>) -> bool {
        self.package
            .as_ref()
            .is_some_and(|package| package.options_live)
            && in_game.is_some_and(|in_game| {
                in_game.label == self.label && in_game.vp_release == self.vp_release
            })
    }
}

/// Two labels of the patch by the numbers in them, each run of digits as a number and the text
/// between as text: `0.1b10` after `0.1b9`, and a hotfix (`0.1b7h1`) after what it fixes.
fn label_order(a: &str, b: &str) -> std::cmp::Ordering {
    #[derive(PartialEq, Eq, PartialOrd, Ord)]
    enum Part {
        Number(u64),
        Text(String),
    }
    fn parts(label: &str) -> Vec<Part> {
        let mut parts = Vec::new();
        let mut chars = label.chars().peekable();
        while let Some(&first) = chars.peek() {
            let digit = first.is_ascii_digit();
            let mut run = String::new();
            while let Some(&c) = chars.peek() {
                if c.is_ascii_digit() != digit {
                    break;
                }
                run.push(c);
                chars.next();
            }
            parts.push(match run.parse() {
                Ok(number) if digit => Part::Number(number),
                _ => Part::Text(run.to_ascii_lowercase()),
            });
        }
        parts
    }
    parts(a).cmp(&parts(b))
}

/// A release's optimisation profile (`vp64-<commit>.profdata`): what the patch's training games
/// ran most, which its compiler - LLVM 19.1.7, and only that one in full - optimises the DLL by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Patch64Profile {
    /// The file's name on the release; the commit in it is the source it was trained on.
    pub asset_name: String,
    /// Where it downloads from.
    pub asset_url: String,
    /// Its size in bytes, as GitHub states it.
    pub size: u64,
    /// Its SHA-256 in lowercase hex, from the release's `SHA256SUMS.txt` or GitHub's own digest.
    /// A profile no checksum vouches for is not used.
    pub sha256: Option<String>,
}

impl Patch64Profile {
    /// The source commit the profile was trained on, as far as its name gives it: `8459e414d`.
    pub fn commit(&self) -> Option<&str> {
        let commit = self
            .asset_name
            .strip_prefix("vp64-")?
            .strip_suffix(".profdata")?;
        (commit.len() >= 7 && commit.chars().all(|c| c.is_ascii_hexdigit())).then_some(commit)
    }

    /// Whether it is the profile of the DLL built from `fork_commit`, with a checksum to
    /// download it by: a profile trained on another source fits that much worse, and one
    /// nothing vouches for is not read by a compiler.
    pub fn is_for(&self, fork_commit: &str) -> bool {
        self.sha256.is_some()
            && self.commit().is_some_and(|commit| {
                fork_commit
                    .to_ascii_lowercase()
                    .starts_with(&commit.to_ascii_lowercase())
            })
    }
}

/// Every installer of the patch there is, newest first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Patch64Catalog {
    releases: Vec<Patch64Release>,
}

impl Patch64Catalog {
    /// A catalog of `releases`, put newest first by publication.
    pub fn new(mut releases: Vec<Patch64Release>) -> Self {
        releases.sort_by(|a, b| {
            b.published
                .cmp(&a.published)
                .then_with(|| b.label.cmp(&a.label))
        });
        Self { releases }
    }

    /// Every installer, newest first.
    pub fn releases(&self) -> &[Patch64Release] {
        &self.releases
    }

    /// The installers made for Vox Populi `vp_release` (a `Release-*` tag), newest first.
    pub fn for_vp_release(&self, vp_release: &str) -> Vec<&Patch64Release> {
        self.releases
            .iter()
            .filter(|release| release.vp_release == vp_release)
            .collect()
    }

    /// The newest installer for `vp_release` that carries the pack `forty_three_civs` needs. One
    /// this installer is too old to read is passed over while there is one it can: the patch a
    /// player has then stays, and [`Self::needing_a_newer_launcher`] says there is more.
    pub fn newest_for(&self, vp_release: &str, forty_three_civs: bool) -> Option<&Patch64Release> {
        let fitting = || {
            self.releases
                .iter()
                .filter(|release| release.vp_release == vp_release)
                .filter(|release| release.forty_three_civs || !forty_three_civs)
        };
        fitting()
            .find(|release| !release.needs_newer_launcher)
            .or_else(|| fitting().next())
    }

    /// The newest release for `vp_release` when it is one this installer is too old to read.
    pub fn needing_a_newer_launcher(&self, vp_release: &str) -> Option<&Patch64Release> {
        self.releases
            .iter()
            .find(|release| release.vp_release == vp_release)
            .filter(|release| release.needs_newer_launcher)
    }

    /// Whether the patch `label` came after the patch `than`: by publication where the catalog
    /// lists both - whatever Vox Populi each is made for - and by the numbers in their labels
    /// otherwise (`0.1b8` after `0.1b7h1`, after `0.1b7`). A player with 0.1b8, made for Vox
    /// Populi 5.5.1, on a page set to 5.5 was offered 0.1b7h1 - the newest for 5.5 - as an
    /// update (a player's report, 2026-12-11).
    pub fn is_newer(&self, label: &str, than: &str) -> bool {
        let published = |label: &str| {
            self.releases
                .iter()
                .find(|release| release.label == label)
                .map(|release| release.published.as_str())
        };
        match (published(label), published(than)) {
            (Some(a), Some(b)) if a != b => a > b,
            _ => label_order(label, than) == std::cmp::Ordering::Greater,
        }
    }

    /// The installer named `label` for `vp_release`.
    pub fn find(&self, vp_release: &str, label: &str) -> Option<&Patch64Release> {
        self.for_vp_release(vp_release)
            .into_iter()
            .find(|release| release.label == label)
    }

    /// The Vox Populi Releases some installer is made for, newest patch first, each once.
    pub fn vp_releases(&self) -> Vec<String> {
        let mut seen: Vec<String> = Vec::new();
        for release in &self.releases {
            if !seen.contains(&release.vp_release) {
                seen.push(release.vp_release.clone());
            }
        }
        seen
    }
}

/// One downloaded and unpacked installer of the patch: what [`crate::SourceProvider::
/// materialize_patch64`] hands back. Everything in it was read from the installer itself - its
/// files, its own SHA-256 list of them, and the option tree its options page shows - so no list
/// of the patch's is kept in this installer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Patch64Payload {
    pub release: Patch64Release,
    /// The packs the installer holds: the standard one, and the 43-civ one unless the
    /// installer is `std-only`.
    pub packs: Vec<Patch64Pack>,
    /// The patch's options, grouped by `VP64Options.ini` section in the order its options page
    /// shows them. Empty when they could not be read from the installer; the patch then runs
    /// on its defaults and the release's option set, and the page cannot show them.
    pub options: Vec<Patch64OptionGroup>,
    /// The game EXE builds this release of the patch knows, read from its source at the
    /// release's tag. Empty when that could not be read: the build is then not checked.
    pub exe_builds: Vec<KnownExeBuild>,
    /// The oldest Microsoft Visual C++ 2015-2022 x64 runtime the patch's 64-bit files run on,
    /// as the installer states it (`14.43.34808`). Windows only; Proton brings its own.
    pub runtime_minimum: Option<String>,
    /// The folder with the changed files of Vox Populi ([`Patch64FileChange::from`]), for a
    /// release with a [`Patch64Package`].
    pub changes_root: Option<PathBuf>,
}

/// One pack: the files that go into the folder of Vox Populi's DLL, exactly as they lie under
/// `root` - the proxy as `CvGameCore_Expansion2.dll`, `vp64helper.exe`, `vpproxy.ini`, the
/// compositor, the notices and the `VP64\` folder with the 64-bit server and DLL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Patch64Pack {
    /// The 43-civ pack, or the standard one.
    pub forty_three_civs: bool,
    pub root: PathBuf,
    /// The SHA-256 (lowercase hex) of every Vox Populi DLL this pack is made for: its
    /// manifest's `x86_dlls`. The proxy falls back to the 32-bit game when the DLL beside it is
    /// none of them, so the Core installs the pack only over one of these.
    pub accepted_dlls: Vec<String>,
    /// Every file of the pack, relative to `root` with forward slashes, and its SHA-256 as the
    /// installer lists it. The Core checks each before anything is placed.
    pub files: Vec<(String, String)>,
    /// The release's option set (`VP64\release-options.txt`): the values this release writes
    /// into `VP64Options.ini` for every key the player has not set.
    pub release_options: Vec<OptionSetting>,
    /// The commit of the patch's fork its x64 DLL was built from: the manifest's
    /// `built.fork_commit`. `None` when the manifest does not say, and then the DLL cannot be
    /// compiled here (ADR-0023).
    pub fork_commit: Option<String>,
    /// The commit of the patch's own repository - the folder `64bit/`, with the build tools -
    /// that the release was built with: the manifest's `built.tools_commit`. That repository is
    /// not public; the patch exports the folder into its fork under the tag
    /// `export/x64-<the commit's first seven digits>`, and there the tools are read. `None`
    /// when the manifest does not say, and then they are read at the release's tag.
    pub tools_commit: Option<String>,
}

/// One `Section`, `Key` and whole-number value of `VP64Options.ini`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OptionSetting {
    pub section: String,
    pub key: String,
    pub value: i32,
}

/// A game EXE build the patch knows, by the DirectX 11 EXE's PE header: both fields must
/// match.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownExeBuild {
    /// Steam's build number: `26577625`.
    pub steam_build: String,
    pub time_date_stamp: u32,
    pub size_of_image: u32,
    /// Whether the patch runs on it. A known build that is not ready yet is named, and the
    /// patch switches itself off on it at the game's start.
    pub ready: bool,
}

/// One section of `VP64Options.ini`, as the patch's options page groups it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Patch64OptionGroup {
    pub section: String,
    pub options: Vec<Patch64Option>,
}

/// One option of the patch, as its options page shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Patch64Option {
    pub section: String,
    pub key: String,
    /// Short title (1 to 45 characters, the patch's own wording).
    pub title: String,
    /// The option's help, verbatim as the patch writes it into its default options file.
    pub help: String,
    /// The value the patch takes when the file does not set one.
    pub default: i32,
    /// The value an install of this release writes into the file when the file does not set
    /// one: the release's option set, which turns on what its developers ship switched on.
    /// `None` for an option the set leaves at its default.
    pub installs_as: Option<i32>,
    pub min: i32,
    pub max: i32,
    /// The number its page begins with when the player picks a range of values; `None` for the
    /// range's lowest.
    pub offer: Option<i32>,
    pub kind: Patch64OptionKind,
    /// How far it is indented under its section: 1 at the top, 2 under the option it needs.
    pub depth: u8,
    /// The key of the option this one needs on (`ServerUnits` needs `ServerRenderer`): greyed
    /// while that one is off.
    pub needs: Option<String>,
    /// Owned by the patch's switch, not by the player (`ServerRenderer`): shown, not changed.
    pub locked: bool,
    /// One of the patch's main switches, each turning on a group of its options: shown on the
    /// first screen.
    pub main_switch: bool,
}

/// How an option is set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Patch64OptionKind {
    /// 0 or 1: a checkbox.
    Switch,
    /// One of several values: each choice names a value, or a range typed as a number.
    Choice(Vec<Patch64ValueChoice>),
    /// A text, on or off: ticked writes `on_text` in double quotes, unticked an empty text.
    Text { on_text: String },
}

/// One choice of a [`Patch64OptionKind::Choice`]: a single value when `low == high`, else a
/// range of whole numbers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Patch64ValueChoice {
    pub low: i32,
    pub high: i32,
    /// The patch's words for it: `-1 = automatic (default)`.
    pub caption: String,
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn a_running_game_takes_the_options_of_the_release_in_it_that_says_so() {
        let release = |label: &str, vp_release: &str, options_live: Option<bool>| Patch64Release {
            label: label.to_owned(),
            tag: label.to_owned(),
            vp_release: vp_release.to_owned(),
            forty_three_civs: false,
            asset_name: String::new(),
            asset_url: String::new(),
            size: 0,
            sha256: None,
            published: String::new(),
            prerelease: false,
            profile: None,
            package: options_live.map(|options_live| {
                Arc::new(Patch64Package {
                    options_live,
                    ..Patch64Package::default()
                })
            }),
            needs_newer_launcher: false,
        };
        let live = release("2", "Release-2.0", Some(true));
        assert!(live.takes_options_in_the_running_game(Some(&live)));
        for in_game in [
            None,
            Some(&release("1", "Release-2.0", Some(true))),
            Some(&release("2", "Release-1.0", Some(true))),
        ] {
            assert!(!live.takes_options_in_the_running_game(in_game), "{in_game:?}");
        }
        for says in [None, Some(false)] {
            let other = release("2", "Release-2.0", says);
            assert!(!other.takes_options_in_the_running_game(Some(&other)), "{says:?}");
        }
    }
}
