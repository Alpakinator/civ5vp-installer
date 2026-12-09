//! The Upstream Cache: the installer-managed clone of `VoxPopuliTeam/Vox-Populi`.
//!
//! ## Why it is shallow rather than blobless
//!
//! The spec's preferred strategy was a blobless partial clone (`--filter=blob:none`). `gix`
//! cannot do one: it never sends a `filter` line, and it has no promisor support, so a
//! partial clone would leave a repository whose blobs can never be filled in. ADR-0004
//! records the measurements behind picking a **depth-1 shallow fetch per Version** instead,
//! which turns out to transfer *less* than a blobless clone would.
//!
//! ## Shape on disk
//!
//! ```text
//! <App Data Store>/upstream-cache/
//!     .git/                        the managed repository - objects for every Version ever fetched
//!     .git/civ5vp-materialized     the commit the tree beside it was written from
//!     (1) Community Patch/…        the working tree of the selected Version
//! ```
//!
//! Objects accumulate and are never pruned. That is the whole incrementality story: the local
//! refs under `refs/civ5vp/` are what the next fetch offers the server as "already have", so
//! content that is the same between two Versions is not sent twice.
//!
//! The 64-bit patch's fork shares this history, so its DLL source is fetched into the same
//! repository, under `refs/civ5vp/patch64/`, and written out of it to a folder of its own -
//! never into the working tree (`patch64_source.rs`).

use std::fs;
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use civ5vp_core::{MaterializedSource, ProgressReporter, Stage, Version};
use gix::remote::Direction;
use gix::remote::fetch::{Shallow, Tags};

use crate::error::{SourceError, chain};
use civ5vp_core::VersionCatalog;

use crate::version::{RefTarget, release_tag_name};

/// The one network source the installer has for mod files (`docs/pinned-artifacts.md` §6).
pub const UPSTREAM_URL: &str = "https://github.com/VoxPopuliTeam/Vox-Populi.git";

/// Written inside the cache's own `.git` when this code creates it, and checked before the
/// working tree is emptied. Its only job is to make "is this directory ours?" answerable.
/// It lives under `.git` because the working tree is what gets deployed, and `.git` is the
/// one thing `empty_working_tree` preserves.
const CACHE_MARKER: &str = ".git/civ5vp-upstream-cache";

const CACHE_MARKER_CONTENTS: &str = "The Civ 5 VP Installer keeps Vox Populi downloads here. \
     You can delete this folder while the installer is closed: it downloads what it needs \
     again.\n";

/// Records which commit the working tree beside it was written from. Kept inside `.git` so it
/// never shows up in the tree the Core walks.
const MATERIALIZED_MARKER: &str = "civ5vp-materialized";

/// After the commit in the marker: how its text files were written. A tree unpacked before
/// they were written with Windows line ends records the commit alone, so it is unpacked again.
const LINE_ENDS: &str = "windows-line-ends";

/// One commit per Version and nothing behind it - the whole point of the strategy.
const SHALLOW_DEPTH: NonZeroU32 = NonZeroU32::MIN;

/// Nothing cancels a fetch yet.
static NEVER_INTERRUPTED: AtomicBool = AtomicBool::new(false);

/// The installer-managed clone, checked out at one Version at a time.
pub struct UpstreamCache {
    root: PathBuf,
    url: String,
    /// Where the two API lookups go - the unofficial-versions compare and the DLL's last
    /// commit. The repository base, derived from `url` unless overridden.
    repository_api: Option<String>,
}

impl UpstreamCache {
    /// `root` is the cache directory inside the App Data Store, created on first use; `url`
    /// is the repository to fetch from, which is [`UPSTREAM_URL`] everywhere except in tests.
    /// The checkout, if one has been made - at whatever Version it was last left.
    pub fn on_disk(&self) -> Option<PathBuf> {
        self.root
            .join(CACHE_MARKER)
            .is_file()
            .then(|| self.root.clone())
    }

    pub fn new(root: impl Into<PathBuf>, url: impl Into<String>) -> Self {
        Self {
            root: root.into(),
            url: url.into(),
            repository_api: None,
        }
    }

    /// Point the two API lookups at a different repository endpoint - a mirror, or a test's
    /// fixture server. `endpoint` is the repository base, the part before `/compare` and
    /// `/commits`. The default is derived from the repository URL:
    /// `https://github.com/OWNER/REPO(.git)` → `https://api.github.com/repos/OWNER/REPO`.
    pub fn with_repository_api(mut self, endpoint: impl Into<String>) -> Self {
        self.repository_api = Some(endpoint.into());
        self
    }

    /// The GitHub API base for this repository: `…/repos/OWNER/REPO`, no trailing slash.
    ///
    /// `purpose` names what the caller wanted it for, so a non-GitHub upstream fails with a
    /// sentence about the thing that could not be done rather than about a URL.
    fn repository_api(&self, purpose: &str) -> Result<String, SourceError> {
        if let Some(endpoint) = &self.repository_api {
            return Ok(endpoint.trim_end_matches('/').to_owned());
        }
        let rest = self
            .url
            .strip_prefix("https://github.com/")
            .or_else(|| self.url.strip_prefix("http://github.com/"));
        match rest {
            Some(path) => {
                let path = path.trim_end_matches('/').trim_end_matches(".git");
                Ok(format!("https://api.github.com/repos/{path}"))
            }
            None => Err(SourceError::UpstreamUnreachable {
                url: self.url.clone(),
                detail: format!("{purpose} needs a GitHub upstream (no API endpoint)"),
            }),
        }
    }

    /// Is the DLL checked in at `dll_path` the one this Version was released with?
    ///
    /// "Released with" is one checkable fact, not a convention taken on trust: the commit
    /// being installed is the commit that last changed that file. Upstream refreshes both
    /// checked-in DLLs in the Release commit itself - `5.4.4 Release` touches
    /// `(1) Community Patch/CvGameCore_Expansion2.dll` and `(3b) …`'s copy and nothing since
    /// does - so this answers yes at a Release and no one commit later, whether the player
    /// picked the Release from the list or typed its tag as an Arbitrary Ref.
    ///
    /// Asked of the repository, because the Upstream Cache cannot answer it: it is a depth-1
    /// shallow clone (ADR-0004) holding exactly one commit, with no history to walk.
    ///
    /// If that lookup cannot be made at all, a weaker question stands in - see
    /// [`Self::is_a_release_commit`].
    pub fn shipped_dll_is_current(
        &self,
        version: &Version,
        dll_path: &str,
        progress: &ProgressReporter,
    ) -> Result<bool, SourceError> {
        let target = RefTarget::for_version(version);
        let commit = self.materialized_commit(&target)?;

        let last_touched = match self.last_commit_touching(&commit, dll_path) {
            Ok(Some(sha)) => sha,
            Ok(None) => {
                // No commit ever touched the path: the file is not in this Version's history
                // at all. Not an error - the caller's next move is to build, which is the
                // same move it makes for a stale one.
                progress.report(
                    Stage::Fetch,
                    format!("{dll_path} is not part of {}.", target.label),
                );
                return Ok(false);
            }
            Err(api_error) => {
                // The API is the better proof and it is unavailable - a dropped connection,
                // or GitHub's unauthenticated hourly limit reached from a shared address.
                // Falling straight through to "build it" would hand a player who picked a
                // Release the multi-gigabyte download this whole path exists to spare them,
                // so ask the weaker question instead: is this commit tagged as a Release?
                // If even that cannot be asked, the original failure is the honest one to
                // report.
                let released = match self.is_a_release_commit(&commit) {
                    Ok(released) => released,
                    // Offline: a Release's commit is a Release commit by its own tag.
                    Err(_) if matches!(version, Version::Release(_)) => true,
                    Err(_) => return Err(api_error),
                };
                progress.report(
                    Stage::Fetch,
                    if released {
                        format!(
                            "Could not check how new the DLL in {} is, but this commit is a \
                             Release, so the DLL that comes with it is used.",
                            target.label
                        )
                    } else {
                        format!("{} is not a Release commit.", target.label)
                    },
                );
                return Ok(released);
            }
        };

        if last_touched == commit {
            progress.report(
                Stage::Fetch,
                format!("{} comes with the DLL it was released with.", target.label),
            );
            return Ok(true);
        }
        Ok(self.unchanged_since_a_release(&target.label, &last_touched, &commit, progress))
    }

    /// Whether a DLL last refreshed at `last_touched`, an earlier commit, is still the one the
    /// code at `commit` builds: refreshed at a Release, and no DLL source changed since.
    ///
    /// Upstream sometimes releases without refreshing the DLL - `Release-1.3.1` and `1.3.2`
    /// changed only Lua and SQL after `1.3`, and carry 1.3's - and before 2.6 nothing can be
    /// compiled, so the narrower question alone would leave them uninstallable. Only a
    /// Release's DLL counts: one committed between Releases may have been built from changes
    /// never committed. Anything that cannot be settled - the API unreachable, a diff too long
    /// to see whole - answers no, and the DLL is compiled, as before (ADR-0001).
    fn unchanged_since_a_release(
        &self,
        label: &str,
        last_touched: &str,
        commit: &str,
        progress: &ProgressReporter,
    ) -> bool {
        let short = &last_touched[..last_touched.len().min(12)];
        let stale = |why: &str| {
            progress.report(
                Stage::Fetch,
                format!("The DLL in {label} was last changed in commit {short}{why}."),
            );
            false
        };
        match self.dll_sources_changed(last_touched, commit) {
            Ok(false) => {}
            Ok(true) => return stale(", and its source code has changed since"),
            Err(_) => return stale(", and what changed since could not be checked"),
        }
        let release = match self.release_at(last_touched) {
            Ok(Some(release)) => release,
            Ok(None) => return stale(", which is not a Release"),
            Err(_) => return stale(", and whether that is a Release could not be checked"),
        };
        progress.report(
            Stage::Fetch,
            format!(
                "{label} comes with the DLL of {release}, and its source code has not changed \
                 since, so that DLL is used."
            ),
        );
        true
    }

    /// Whether any DLL source differs between `base` and `head`, by GitHub's compare. One call;
    /// the Upstream Cache holds one commit and cannot diff two.
    fn dll_sources_changed(&self, base: &str, head: &str) -> Result<bool, SourceError> {
        let url = format!(
            "{}/compare/{base}...{head}?per_page=1",
            self.repository_api("checking whether the DLL is up to date")?
        );
        let unreachable = |detail: String| SourceError::UpstreamUnreachable {
            url: url.clone(),
            detail,
        };
        let mut response = api_agent()
            .get(&url)
            // GitHub's API refuses requests without a User-Agent.
            .header("User-Agent", "civ5vp-installer")
            .header("Accept", "application/vnd.github+json")
            .call()
            .map_err(|error| unreachable(error.to_string()))?;
        let body = response
            .body_mut()
            .read_to_string()
            .map_err(|error| unreachable(error.to_string()))?;
        compare_changes_dll_sources(&body).map_err(unreachable)
    }

    /// The Release tag on `commit`, if it carries one.
    fn release_at(&self, commit: &str) -> Result<Option<String>, SourceError> {
        Ok(self.advertised_refs()?.into_iter().find_map(|(name, id)| {
            let tag = name.strip_prefix("refs/tags/")?;
            (id == commit && tag.starts_with("Release-")).then(|| tag.to_owned())
        }))
    }

    /// The newest commit at or before `commit` that changed `dll_path`, if any.
    ///
    /// One small GitHub API call. It has to be one: the Upstream Cache is a depth-1 shallow
    /// clone (ADR-0004), so it holds exactly one commit and has no history to walk for the
    /// answer. `sha=<commit>` makes the question about the commit being installed rather than
    /// about wherever `master` has got to.
    fn last_commit_touching(
        &self,
        commit: &str,
        dll_path: &str,
    ) -> Result<Option<String>, SourceError> {
        let url = format!(
            "{}/commits?sha={commit}&path={}&per_page=1",
            self.repository_api("checking whether the DLL is up to date")?,
            percent_encode(dll_path),
        );
        let unreachable = |detail: String| SourceError::UpstreamUnreachable {
            url: url.clone(),
            detail,
        };
        let mut response = api_agent()
            .get(&url)
            // GitHub's API refuses requests without a User-Agent.
            .header("User-Agent", "civ5vp-installer")
            .header("Accept", "application/vnd.github+json")
            .call()
            .map_err(|error| unreachable(error.to_string()))?;
        let body = response
            .body_mut()
            .read_to_string()
            .map_err(|error| unreachable(error.to_string()))?;
        Ok(first_commit_sha(&body))
    }

    /// The commit id the local ref for `target` points at - the commit `materialize` just
    /// checked out. Full hex, which is what the API compares against.
    fn materialized_commit(&self, target: &RefTarget) -> Result<String, SourceError> {
        let repo = self.open_or_init()?;
        let id = repo
            .find_reference(target.local.as_str())
            .map_err(|err| SourceError::VersionNotFound {
                version: target.label.clone(),
                detail: chain(&err),
            })?
            .peel_to_id()
            .map_err(|err| SourceError::CheckoutFailed {
                version: target.label.clone(),
                detail: chain(&err),
            })?
            .detach();
        Ok(id.to_string())
    }

    /// Every commit between these Releases and after the newest of them, oldest first,
    /// labelled `X.Y.Z.NN` by which Release it follows.
    ///
    /// `releases` is Release tags newest first, as the catalog lists them. Each one's range
    /// ends where the next newer Release begins, and the newest one's ends at `master`, so
    /// two tags produce `5.4.3.01…5.4.3.12` (the changes that became `Release-5.4.4`) and
    /// then `5.4.4.01…` (the changes since it). A Release commit itself is never listed - it
    /// is an official Release, and the picker offers it under that name.
    ///
    /// One GitHub compare call per range - the Upstream Cache is a shallow clone with no
    /// history to walk locally. The endpoint reports at most 250 commits per page; if a range
    /// is longer than that, its newest are missing and the progress line says so.
    pub fn list_unofficial(
        &self,
        releases: &[String],
        progress: &ProgressReporter,
    ) -> Result<Vec<civ5vp_core::UnofficialVersion>, SourceError> {
        progress.report(
            Stage::Fetch,
            "Looking up the changes between recent releases and since the newest.",
        );
        let tags: Vec<String> = releases.iter().map(|name| release_tag_name(name)).collect();
        let mut versions = Vec::new();
        // Oldest range first, so the whole list comes back in one chronological order the
        // way a single range used to.
        for (index, tag) in tags.iter().enumerate().rev() {
            // Where this Release's changes stop: at the next newer Release, or - for the
            // newest one - at whatever upstream has done since.
            let head = match index.checked_sub(1) {
                Some(newer) => tags[newer].as_str(),
                None => "master",
            };
            let (mut range, whole) = self.compare(tag, head, progress)?;
            // `base...head` ends at `head` itself, which for a Release-to-Release range is
            // that Release's own commit. Listing it as an unofficial build would offer
            // `Release-5.4.4` a second time under the name `5.4.3.13`.
            //
            // Only when the page really reached the end of the range. Past 250 commits the
            // last entry is just the 250th change, and dropping it would lose a build the
            // player could otherwise install.
            if index > 0 && whole {
                range.pop();
            }
            versions.append(&mut range);
        }
        Ok(versions)
    }

    /// The commits in `base...head`, oldest first, labelled off `base`, and whether that is
    /// the whole range rather than the first page of a longer one.
    fn compare(
        &self,
        base: &str,
        head: &str,
        progress: &ProgressReporter,
    ) -> Result<(Vec<civ5vp_core::UnofficialVersion>, bool), SourceError> {
        let url = format!(
            "{}/compare/{base}...{head}?per_page=250",
            self.repository_api("listing unofficial versions")?
        );
        let unreachable = |detail: String| SourceError::UpstreamUnreachable {
            url: url.clone(),
            detail,
        };
        let mut response = api_agent()
            .get(&url)
            // GitHub's API refuses requests without a User-Agent.
            .header("User-Agent", "civ5vp-installer")
            .header("Accept", "application/vnd.github+json")
            .call()
            .map_err(|error| unreachable(error.to_string()))?;
        let body = response
            .body_mut()
            .read_to_string()
            .map_err(|error| unreachable(error.to_string()))?;
        let (versions, total) =
            parse_compare(&body, base.trim_start_matches("Release-")).map_err(unreachable)?;
        let whole = total <= versions.len() as u64;
        if whole {
            progress.report(
                Stage::Fetch,
                format!("Found {} changes after {base}.", versions.len()),
            );
        } else {
            progress.report(
                Stage::Fetch,
                format!(
                    "{head} is {total} changes ahead of {base}. Only the oldest {} are listed.",
                    versions.len()
                ),
            );
        }
        Ok((versions, whole))
    }

    /// What the Version picker lists: every Release upstream offers, and `master`'s HEAD.
    ///
    /// One `ls-refs` round trip. No objects are transferred, so this is safe to call while
    /// the user is still deciding.
    pub fn list_versions(
        &self,
        progress: &ProgressReporter,
    ) -> Result<VersionCatalog, SourceError> {
        progress.report(Stage::Fetch, "Looking up the available versions.");
        let catalog = match self.advertised_refs() {
            Ok(advertised) => VersionCatalog::from_remote_refs(
                advertised
                    .iter()
                    .map(|(name, id)| (name.as_str(), id.clone())),
            ),
            // Offline: the Releases downloaded before, which install without GitHub (owner,
            // 2026-12-07: offline, not even a mod could be added to a pack). None: the
            // failure, as before.
            Err(error) => {
                let downloaded = self.downloaded_releases();
                if downloaded.is_empty() {
                    return Err(error);
                }
                progress.report(
                    Stage::Fetch,
                    "GitHub cannot be reached: only the releases downloaded before are listed.",
                );
                VersionCatalog::downloaded(downloaded)
            }
        };
        progress.report(
            Stage::Fetch,
            match catalog.releases().len() {
                1 => "Found 1 release.".to_owned(),
                count => format!("Found {count} releases."),
            },
        );
        Ok(catalog)
    }

    /// Make `version` available on disk and return the resulting tree with its identity.
    ///
    /// Fetch, then check out. Both steps are safe to interrupt: a failed fetch leaves the
    /// objects it did get and no ref pointing at a half-written state, and a checkout is only
    /// recorded as done once every file is written.
    ///
    /// The `source_identity` is the checked-out commit's *tree* id: no file content is
    /// re-hashed, and two refs pointing at identical trees (an amend, a rebase) share an
    /// identity instead of forcing a needless rebuild.
    pub fn materialize(
        &self,
        version: &Version,
        progress: &ProgressReporter,
    ) -> Result<MaterializedSource, SourceError> {
        let target = RefTarget::for_version(version);
        let repo = self.open_or_init()?;

        // A Release's tag and an unofficial version's commit do not move: one downloaded before
        // is what GitHub would send again, and asking it cost the most of a second.
        let settled = matches!(
            version,
            Version::Release(_) | Version::UnofficialBuild { .. }
        ) && local_commit(&repo, &target).is_ok();
        if settled {
            progress.report(
                Stage::Fetch,
                format!("{} was downloaded before.", target.label),
            );
        } else {
            progress.report(
                Stage::Fetch,
                format!("Downloading what is new in {}.", target.label),
            );
            // Offline, a Release downloaded before was settled above and installs without
            // GitHub; anything else may have moved, and fails.
            self.fetch(&repo, &self.url, &target, progress.interrupt_flag())?;
        }
        if progress.is_cancelled() {
            return Err(SourceError::CheckoutFailed {
                version: target.label.clone(),
                detail: "cancelled by the player".to_owned(),
            });
        }
        let commit = local_commit(&repo, &target)?;

        let tree = (|| -> Result<String, String> {
            let object = repo.find_object(commit).map_err(|err| chain(&err))?;
            let found = object.peel_to_commit().map_err(|err| chain(&err))?;
            Ok(found.tree_id().map_err(|err| chain(&err))?.to_string())
        })()
        .map_err(|detail| SourceError::CheckoutFailed {
            version: target.label.clone(),
            detail,
        })?;

        self.checkout(&repo, commit, &target.label, progress)?;
        Ok(MaterializedSource {
            root: self.root.clone(),
            source_identity: format!("git-tree:{tree}"),
            // The Version already names this commit; see `InstallationSource::version_label`.
            git_description: None,
        })
    }

    /// Every ref the remote advertises, as `(full ref name, peeled object id)`.
    ///
    /// One `ls-refs` round trip and no objects at all, which is what makes it safe to call
    /// while the player is still deciding - and cheap enough to be the fallback proof when
    /// the GitHub API cannot be reached.
    fn advertised_refs(&self) -> Result<Vec<(String, String)>, SourceError> {
        let repo = self.open_or_init()?;
        let remote = repo
            .remote_at(self.url.as_str())
            .map_err(|err| self.unreachable(&err))?;
        let connection = crate::https::connect(&remote).map_err(|err| self.unreachable(&err))?;
        // Without this the remote is asked only for `refs/tags/`, because a remote with no
        // refspecs still carries the implicit "fetch all tags" one and its prefix is used to
        // filter the listing. The picker needs `master` as well.
        let options = gix::remote::ref_map::Options {
            prefix_from_spec_as_filter_on_remote: false,
            ..Default::default()
        };
        let (ref_map, _handshake) = connection
            .ref_map(gix::progress::Discard, options)
            .map_err(|err| self.unreachable(&err))?;

        Ok(ref_map
            .remote_refs
            .iter()
            .map(|remote_ref| {
                let (name, target, peeled) = remote_ref.unpack();
                let id = peeled
                    .or(target)
                    .map(|id| id.to_hex().to_string())
                    .unwrap_or_default();
                (name.to_string(), id)
            })
            .collect())
    }

    /// Does a `Release-*` tag point at `commit`?
    ///
    /// The weaker of the two proofs, and the fallback: it shows the commit is a Release
    /// rather than showing the DLL was refreshed there. Good enough when the stronger check
    /// cannot be made, because the two have never disagreed - upstream's Release commit is
    /// the commit that refreshes both DLLs - and because the alternative is telling a player
    /// who picked a Release that they now owe a gigabyte of build tools.
    /// The Releases downloaded before, by tag: what installs without GitHub.
    fn downloaded_releases(&self) -> Vec<String> {
        let Ok(repo) = self.open_or_init() else {
            return Vec::new();
        };
        let Ok(references) = repo.references() else {
            return Vec::new();
        };
        let Ok(all) = references.all() else {
            return Vec::new();
        };
        all.flatten()
            .filter_map(|reference| {
                let name = reference.name().as_bstr().to_string();
                name.strip_prefix("refs/civ5vp/tags/").map(str::to_owned)
            })
            .collect()
    }

    fn is_a_release_commit(&self, commit: &str) -> Result<bool, SourceError> {
        Ok(self.release_at(commit)?.is_some())
    }

    fn open_or_init(&self) -> Result<gix::Repository, SourceError> {
        fs::create_dir_all(&self.root).map_err(|err| SourceError::CacheUnusable {
            path: self.root.clone(),
            detail: err.to_string(),
        })?;
        let unusable = |err: &dyn std::error::Error| SourceError::CacheUnusable {
            path: self.root.clone(),
            detail: chain(err),
        };
        let repository = if self.root.join(".git").exists() {
            gix::open(&self.root).map_err(|err| unusable(&err))
        } else {
            gix::init(&self.root).map_err(|err| unusable(&err))
        }?;

        // Written as soon as the repository exists; `empty_working_tree` checks it before
        // deleting anything.
        let marker = self.root.join(CACHE_MARKER);
        if !marker.is_file() {
            fs::write(&marker, CACHE_MARKER_CONTENTS).map_err(|err| {
                SourceError::CacheUnusable {
                    path: self.root.clone(),
                    detail: err.to_string(),
                }
            })?;
        }
        Ok(repository)
    }

    /// Fetch exactly one commit for `target` from `url`, keeping every previously fetched
    /// Version.
    fn fetch(
        &self,
        repo: &gix::Repository,
        url: &str,
        target: &RefTarget,
        // Set when the player cancels the install: the fetch stops, and what arrived is kept.
        interrupt: &AtomicBool,
    ) -> Result<(), SourceError> {
        let unreachable = |err: &dyn std::error::Error| SourceError::UpstreamUnreachable {
            url: url.to_owned(),
            detail: chain(err),
        };
        let refspec = format!("+{}:{}", target.remote, target.local);
        let remote = repo
            .remote_at(url)
            .map_err(|err| unreachable(&err))?
            .with_refspecs([refspec.as_str()], Direction::Fetch)
            .map_err(|err| SourceError::VersionNotFound {
                version: target.label.clone(),
                detail: chain(&err),
            })?
            // Tags are asked for by name when a Release is wanted. Fetching all of them with
            // every Version would drag in a snapshot per tag.
            .with_fetch_tags(Tags::None);

        let connection = crate::https::connect(&remote).map_err(|err| unreachable(&err))?;
        let prepared = connection
            .prepare_fetch(
                gix::progress::Discard,
                gix::remote::ref_map::Options::default(),
            )
            .map_err(|err| unreachable(&err))?;

        // The remote answered but had nothing matching: a wrong Version, not a network problem.
        if prepared.ref_map().mappings.is_empty() {
            return Err(SourceError::VersionNotFound {
                version: target.label.clone(),
                detail: format!("{} matched no ref on {url}", target.remote),
            });
        }

        prepared
            .with_shallow(Shallow::DepthAtRemote(SHALLOW_DEPTH))
            .receive(gix::progress::Discard, interrupt)
            .map_err(|err| unreachable(&err))?;
        Ok(())
    }

    /// Write `commit`'s tree into the cache's working directory.
    ///
    /// Rewritten from scratch every time rather than updated in place: a directory that is
    /// emptied and refilled cannot keep a file from the Version before it.
    fn checkout(
        &self,
        repo: &gix::Repository,
        commit: gix::ObjectId,
        label: &str,
        progress: &ProgressReporter,
    ) -> Result<(), SourceError> {
        let marker = repo.git_dir().join(MATERIALIZED_MARKER);
        let unpacked = format!("{commit} {LINE_ENDS}");
        if fs::read_to_string(&marker).is_ok_and(|recorded| recorded.trim() == unpacked) {
            progress.report(Stage::Fetch, format!("{label} is already unpacked."));
            return Ok(());
        }

        let failed = |detail: String| SourceError::CheckoutFailed {
            version: label.to_owned(),
            detail,
        };

        // Dropped first, so an interrupted checkout can never look finished.
        if marker.exists() {
            fs::remove_file(&marker).map_err(|err| failed(err.to_string()))?;
        }
        self.empty_working_tree().map_err(failed)?;

        progress.report(Stage::Fetch, format!("Unpacking {label}."));
        let tree = repo
            .find_object(commit)
            .map_err(|err| failed(chain(&err)))?
            .peel_to_tree()
            .map_err(|err| failed(chain(&err)))?
            .id;
        let mut index = repo
            .index_from_tree(&tree)
            .map_err(|err| failed(chain(&err)))?;
        let objects = repo
            .objects
            .clone()
            .into_arc()
            .map_err(|err| failed(chain(&err)))?;

        let options = windows_checkout_options(&self.root).map_err(failed)?;
        gix::worktree::state::checkout(
            &mut index,
            &self.root,
            objects,
            &gix::progress::Discard,
            &gix::progress::Discard,
            progress.interrupt_flag(),
            options,
        )
        .map_err(|err| failed(chain(&err)))?;
        // A checkout the player cancelled may have stopped without an error: it gets no
        // marker, and the next run unpacks again.
        if progress.is_cancelled() {
            return Err(failed("cancelled by the player".to_owned()));
        }
        index
            .write(gix::index::write::Options::default())
            .map_err(|err| failed(chain(&err)))?;

        fs::write(&marker, unpacked).map_err(|err| failed(err.to_string()))?;
        progress.report(Stage::Fetch, format!("{label} is ready."));
        Ok(())
    }

    /// Fetch one commit of another repository - `remote` at `url`, a ref name or a commit id -
    /// into this cache's repository as `local`, and return the commit.
    ///
    /// For a repository that shares history with upstream: a fork. Its objects then land beside
    /// every Version's, and the cache's refs are offered as "already have", so only what the
    /// fork changed is sent. The working tree is not touched - it is the Version being
    /// installed - and neither is the index.
    pub(crate) fn fetch_foreign_commit(
        &self,
        url: &str,
        remote: &str,
        local: &str,
        label: &str,
    ) -> Result<gix::ObjectId, SourceError> {
        let repo = self.open_or_init()?;
        let target = RefTarget {
            remote: remote.to_owned(),
            local: local.to_owned(),
            label: label.to_owned(),
        };
        self.fetch(&repo, url, &target, &NEVER_INTERRUPTED)?;
        let id = local_commit(&repo, &target)?;
        let failed = |err: &dyn std::error::Error| SourceError::CheckoutFailed {
            version: label.to_owned(),
            detail: chain(err),
        };
        let object = repo.find_object(id).map_err(|err| failed(&err))?;
        Ok(object.peel_to_commit().map_err(|err| failed(&err))?.id)
    }

    /// Write the files of `commit` under `wanted` into `destination`, straight from the object
    /// database, as a Windows checkout holds them - [`windows_checkout_options`], the rule the
    /// cache's own working tree follows.
    ///
    /// An entry of `wanted` ending in `/` is a folder, anything else one file. The commit's
    /// `.gitattributes` on the way to them are read for their line-end rules and not left
    /// behind. Nothing in `destination` may already be at a path this writes; the cache's own
    /// working tree and index are not touched.
    pub(crate) fn write_files_of(
        &self,
        commit: gix::ObjectId,
        wanted: &[&str],
        destination: &std::path::Path,
    ) -> Result<(), String> {
        let repo = self.open_or_init().map_err(|err| err.log_detail())?;
        let tree = repo
            .find_object(commit)
            .map_err(|err| chain(&err))?
            .peel_to_tree()
            .map_err(|err| chain(&err))?
            .id;
        // In memory only: the cache's own `.git/index` describes its working tree.
        let mut index = repo.index_from_tree(&tree).map_err(|err| chain(&err))?;
        let is_wanted = |path: &str| {
            wanted.iter().any(|want| match want.strip_suffix('/') {
                Some(folder) => path
                    .strip_prefix(folder)
                    .is_some_and(|rest| rest.starts_with('/')),
                None => path == *want,
            })
        };
        // A `.gitattributes` whose folder is on the way to something wanted applies to it.
        let rules_for_wanted = |path: &str| {
            path.strip_suffix(".gitattributes").is_some_and(|folder| {
                folder.is_empty()
                    || (folder.ends_with('/') && wanted.iter().any(|want| want.starts_with(folder)))
            })
        };
        let mut rules_only = Vec::new();
        index.remove_entries(|_, path, _| {
            let path = path.to_string();
            if is_wanted(&path) {
                return false;
            }
            if rules_for_wanted(&path) {
                rules_only.push(path);
                return false;
            }
            true
        });

        let objects = repo.objects.clone().into_arc().map_err(|err| chain(&err))?;
        let options = windows_checkout_options(&self.root)?;
        fs::create_dir_all(destination)
            .map_err(|err| format!("create {}: {err}", destination.display()))?;
        gix::worktree::state::checkout(
            &mut index,
            destination,
            objects,
            &gix::progress::Discard,
            &gix::progress::Discard,
            &NEVER_INTERRUPTED,
            options,
        )
        .map_err(|err| chain(&err))?;
        for path in rules_only {
            let written = destination.join(&path);
            fs::remove_file(&written)
                .map_err(|err| format!("remove {}: {err}", written.display()))?;
        }
        Ok(())
    }

    /// Remove everything in the cache directory except the repository itself.
    ///
    /// This deletes a whole directory tree, so it first checks the directory is one this code
    /// made: `new` accepts any path, and a caller that passed a wrong one - the user's home
    /// directory, say - would otherwise have it emptied.
    fn empty_working_tree(&self) -> Result<(), String> {
        if !self.root.join(CACHE_MARKER).is_file() {
            return Err(format!(
                "{} is not an Upstream Cache this installer created ({CACHE_MARKER} is missing), \
                 so it will not be emptied",
                self.root.display()
            ));
        }
        let entries = match fs::read_dir(&self.root) {
            Ok(entries) => entries,
            Err(err) => return Err(err.to_string()),
        };
        for entry in entries {
            let entry = entry.map_err(|err| err.to_string())?;
            if entry.file_name() == ".git" {
                continue;
            }
            let path = entry.path();
            let removed = if path.is_dir() && !path.is_symlink() {
                fs::remove_dir_all(&path)
            } else {
                fs::remove_file(&path)
            };
            removed.map_err(|err| format!("could not remove {}: {err}", path.display()))?;
        }
        Ok(())
    }

    fn unreachable(&self, error: &dyn std::error::Error) -> SourceError {
        SourceError::UpstreamUnreachable {
            url: self.url.clone(),
            detail: chain(error),
        }
    }
}

/// The object the local ref for `target` points at, tags peeled - the commit a fetch just
/// wrote it for.
fn local_commit(repo: &gix::Repository, target: &RefTarget) -> Result<gix::ObjectId, SourceError> {
    Ok(repo
        .find_reference(target.local.as_str())
        .map_err(|err| SourceError::VersionNotFound {
            version: target.label.clone(),
            detail: chain(&err),
        })?
        .peel_to_id()
        .map_err(|err| SourceError::CheckoutFailed {
            version: target.label.clone(),
            detail: chain(&err),
        })?
        .detach())
}

/// The compare response, reduced to what the picker needs: the commits after the base tag
/// in chronological order, labelled `<base>.NN`, plus the total upstream reported (which
/// exceeds the listed count when upstream is further ahead than one page).
/// The `sha` of the first entry of a GitHub commit-list response - the newest commit at or
/// before the queried ref that touched the queried path.
///
/// `None` for an empty list, and for a body that is not the shape expected. Both mean the
/// same thing to the caller: nothing here shows the file is current.
fn first_commit_sha(body: &str) -> Option<String> {
    let parsed: serde_json::Value = serde_json::from_str(body).ok()?;
    let sha = parsed.as_array()?.first()?.get("sha")?.as_str()?;
    Some(sha.to_owned())
}

/// The most files GitHub's compare lists; a diff with this many may have more it leaves out.
const COMPARE_FILE_LIMIT: usize = 300;

/// The most commits GitHub's compare lists.
const COMPARE_COMMIT_LIMIT: u64 = 250;

/// Whether a GitHub compare response shows a change to any DLL source - a file under
/// [`civ5vp_core::DLL_SOURCE_INPUT_ROOTS`], before or after a rename.
///
/// Anything short of the whole diff, seen and clean, is a change: a head that is not simply
/// ahead of the base, a range longer than the response lists, a file list at its cap. The
/// cost of a wrong yes is a compile; of a wrong no, a DLL built from other code.
fn compare_changes_dll_sources(body: &str) -> Result<bool, String> {
    let parsed: serde_json::Value = serde_json::from_str(body)
        .map_err(|error| format!("compare response was not JSON: {error}"))?;
    let status = parsed.get("status").and_then(|status| status.as_str());
    let files = parsed
        .get("files")
        .and_then(|files| files.as_array())
        .ok_or_else(|| "compare response had no files list".to_owned())?;
    let commits = parsed
        .get("total_commits")
        .and_then(|total| total.as_u64())
        .ok_or_else(|| "compare response had no commit count".to_owned())?;
    if !matches!(status, Some("ahead" | "identical"))
        || commits > COMPARE_COMMIT_LIMIT
        || files.len() >= COMPARE_FILE_LIMIT
    {
        return Ok(true);
    }
    let is_dll_source = |path: &str| {
        civ5vp_core::DLL_SOURCE_INPUT_ROOTS.iter().any(|root| {
            path == *root
                || path
                    .strip_prefix(root)
                    .is_some_and(|rest| rest.starts_with('/'))
        })
    };
    Ok(files.iter().any(|file| {
        ["filename", "previous_filename"]
            .iter()
            .filter_map(|key| file.get(*key).and_then(|path| path.as_str()))
            .any(is_dll_source)
    }))
}

/// Percent-encode one query-string value.
///
/// Written out rather than pulled in: the paths that go through it are mod folder names, and
/// those carry spaces and parentheses - `(1) Community Patch/CvGameCore_Expansion2.dll` -
/// which a raw URL cannot hold. Everything outside the unreserved set of RFC 3986 is escaped,
/// which is more than strictly necessary and never wrong.
fn percent_encode(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' => {
                encoded.push(byte as char);
            }
            other => encoded.push_str(&format!("%{other:02X}")),
        }
    }
    encoded
}

fn parse_compare(
    body: &str,
    base: &str,
) -> Result<(Vec<civ5vp_core::UnofficialVersion>, u64), String> {
    let parsed: serde_json::Value = serde_json::from_str(body)
        .map_err(|error| format!("compare response was not JSON: {error}"))?;
    let commits = parsed
        .get("commits")
        .and_then(|commits| commits.as_array())
        .ok_or_else(|| "compare response had no commits list".to_owned())?;
    let mut versions = Vec::new();
    for (index, entry) in commits.iter().enumerate() {
        let Some(sha) = entry.get("sha").and_then(|sha| sha.as_str()) else {
            continue;
        };
        let message = entry
            .pointer("/commit/message")
            .and_then(|message| message.as_str())
            .unwrap_or("");
        versions.push(civ5vp_core::UnofficialVersion {
            label: format!("{base}.{:02}", index + 1),
            summary: message.lines().next().unwrap_or("").trim().to_owned(),
            commit: sha.to_owned(),
        });
    }
    let total = parsed
        .get("total_commits")
        .and_then(|total| total.as_u64())
        .unwrap_or(versions.len() as u64);
    Ok((versions, total))
}

/// Checkout options that write each file as `git` on Windows writes it, whatever this machine
/// is: the commit's own `.gitattributes` applied, and every other text file with `\r\n` line
/// ends, as `core.autocrlf = true` - the setting Git for Windows installs with - does.
/// Binary files are written as stored.
///
/// Those are the bytes upstream's Release is built from: ModBuddy and `generate_modinfo.py`
/// hash them into each `.modinfo`, and the official installer ships them. Written as stored,
/// about 1,700 of a Version's files would differ from the official installer's by their line
/// ends, which the game keeps in multi-line text values, and no md5 would match.
///
/// Read from the cache repository alone, never from this machine's own git configuration, and
/// with no filter drivers: nothing in the repository can make a program run.
fn windows_checkout_options(
    root: &std::path::Path,
) -> Result<gix::worktree::state::checkout::Options, String> {
    use gix::filter::plumbing::{eol, pipeline};
    let isolated =
        gix::open_opts(root, gix::open::Options::isolated()).map_err(|err| chain(&err))?;
    let mut options = isolated
        .checkout_options(gix::worktree::stack::state::attributes::Source::IdMapping)
        .map_err(|err| chain(&err))?;
    options.filters = gix::filter::plumbing::Pipeline::new(
        gix::command::Context::default(),
        pipeline::Options {
            drivers: Vec::new(),
            eol_config: eol::Configuration {
                auto_crlf: eol::AutoCrlf::Enabled,
                eol: None,
            },
            crlf_roundtrip_check: pipeline::CrlfRoundTripCheck::Skip,
            encodings_with_roundtrip_check: Vec::new(),
            object_hash: isolated.object_hash(),
        },
    );
    // True because `empty_working_tree` just made it so, and because the patch's source is
    // written into a folder of its own that nothing else writes to.
    options.destination_is_initially_empty = true;
    Ok(options)
}


/// The agent for GitHub's API: a few kilobytes each, so every wait is bounded. ureq's own
/// agent waits for ever, and a connection that went quiet held the version list, or an
/// install's "is the DLL up to date", with nothing to stop it but closing the program (found
/// 2026-12-05).
fn api_agent() -> ureq::Agent {
    ureq::Agent::new_with_config(
        ureq::Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(20)))
            .timeout_recv_response(Some(Duration::from_secs(30)))
            .timeout_recv_body(Some(Duration::from_secs(60)))
            .build(),
    )
}
#[cfg(test)]
// The crate-level deny is for code the UI can reach; tests may unwrap.
#[allow(clippy::unwrap_used)]
mod shipped_dll_tests {
    use super::{compare_changes_dll_sources, first_commit_sha, percent_encode};

    fn compare(status: &str, commits: u64, files: &[&str]) -> String {
        let files: Vec<String> = files
            .iter()
            .map(|file| format!(r#"{{"filename": "{file}", "status": "modified"}}"#))
            .collect();
        format!(
            r#"{{"status": "{status}", "total_commits": {commits}, "files": [{}]}}"#,
            files.join(",")
        )
    }

    /// 1.3 to 1.3.2, in short: Lua, SQL and text, no game code. The DLL 1.3 shipped is 1.3.2's.
    #[test]
    fn mod_files_alone_leave_the_dll_current() {
        let body = compare(
            "ahead",
            7,
            &[
                "(1) Community Patch/LUA/CityView.lua",
                "(2) Vox Populi/Balance Changes/Units.sql",
                "CvGameCoreDLL_Expansion2.txt",
                "README.md",
            ],
        );
        assert_eq!(compare_changes_dll_sources(&body), Ok(false));
    }

    #[test]
    fn any_change_under_a_dll_source_root_is_a_change() {
        for file in [
            "CvGameCoreDLL_Expansion2/CvUnit.cpp",
            "CvGameCoreDLLUtil/include/CustomModsGlobal.h",
            "FirePlace/lib/FireWorksWin32.obj",
            "clang.cpp",
        ] {
            let body = compare("ahead", 1, &["(2) Vox Populi/a.sql", file]);
            assert_eq!(compare_changes_dll_sources(&body), Ok(true), "{file}");
        }
    }

    /// A file moved out of the game code took something out of the build.
    #[test]
    fn a_file_renamed_out_of_the_dll_sources_is_a_change() {
        let body = r#"{"status": "ahead", "total_commits": 1, "files": [
            {"filename": "Attic/CvOld.cpp", "previous_filename": "CvGameCoreDLL_Expansion2/CvOld.cpp",
             "status": "renamed"}]}"#;
        assert_eq!(compare_changes_dll_sources(body), Ok(true));
    }

    /// What the response cannot show whole is not shown clean.
    #[test]
    fn a_diff_not_seen_whole_is_a_change() {
        let many: Vec<String> = (0..300)
            .map(|n| format!("(2) Vox Populi/{n}.sql"))
            .collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        assert_eq!(
            compare_changes_dll_sources(&compare("ahead", 9, &many)),
            Ok(true)
        );
        assert_eq!(
            compare_changes_dll_sources(&compare("ahead", 251, &[])),
            Ok(true)
        );
        assert_eq!(
            compare_changes_dll_sources(&compare("diverged", 1, &[])),
            Ok(true)
        );
        assert_eq!(
            compare_changes_dll_sources(&compare("behind", 1, &[])),
            Ok(true)
        );
    }

    /// A rate-limit refusal, an error page: no answer at all, not a clean one.
    #[test]
    fn a_body_that_is_no_compare_is_an_error() {
        assert!(compare_changes_dll_sources(r#"{"message": "API rate limit exceeded"}"#).is_err());
        assert!(compare_changes_dll_sources("<html>502</html>").is_err());
    }

    /// One entry, which is all `per_page=1` ever returns: the newest commit at or before the
    /// queried ref that touched the queried path.
    const COMMITS: &str = r#"[
        {"sha": "0ed63df7efc071d1ef54f85dfffe7ad865f3be58",
         "commit": {"message": "5.4.4 Release"}}
    ]"#;

    #[test]
    fn the_first_commits_sha_is_read_out() {
        assert_eq!(
            first_commit_sha(COMMITS).unwrap(),
            "0ed63df7efc071d1ef54f85dfffe7ad865f3be58"
        );
    }

    /// A path no commit ever held comes back as an empty list, and a body that is not a list
    /// at all is what a rate-limit refusal looks like. Neither shows a DLL is current.
    #[test]
    fn nothing_to_read_is_not_an_answer() {
        assert_eq!(first_commit_sha("[]"), None);
        assert_eq!(
            first_commit_sha(r#"{"message": "API rate limit exceeded"}"#),
            None
        );
        assert_eq!(first_commit_sha("<html>502</html>"), None);
    }

    /// The paths that go through this are mod folder names, and every one of them has a
    /// space and a pair of parentheses in it.
    #[test]
    fn a_mod_folder_name_survives_becoming_a_query_value() {
        assert_eq!(
            percent_encode("(1) Community Patch/CvGameCore_Expansion2.dll"),
            "%281%29%20Community%20Patch/CvGameCore_Expansion2.dll"
        );
    }
}

#[cfg(test)]
// The crate-level deny is for code the UI can reach; tests may unwrap.
#[allow(clippy::unwrap_used)]
mod unofficial_tests {
    use super::parse_compare;

    /// A trimmed-down GitHub compare response: two commits, the second with a multi-line
    /// message full of the escapes a hand parser would fumble.
    const COMPARE: &str = r#"{
        "total_commits": 5,
        "commits": [
            {"sha": "aaaa000000000000000000000000000000000000",
             "commit": {"message": "Fix a promotion"}},
            {"sha": "bbbb000000000000000000000000000000000000",
             "commit": {"message": "Say \"hello\" to <everyone>\n\nDetails follow."}}
        ]
    }"#;

    #[test]
    fn commits_become_numbered_versions_in_order() {
        let (versions, total) = parse_compare(COMPARE, "5.4.3").unwrap();
        assert_eq!(total, 5);
        assert_eq!(versions.len(), 2);
        assert_eq!(versions[0].label, "5.4.3.01");
        assert_eq!(versions[0].summary, "Fix a promotion");
        assert_eq!(
            versions[0].commit,
            "aaaa000000000000000000000000000000000000"
        );
        assert_eq!(versions[1].label, "5.4.3.02");
    }

    #[test]
    fn the_summary_is_the_first_line_with_escapes_resolved() {
        let (versions, _) = parse_compare(COMPARE, "5.4.3").unwrap();
        assert_eq!(versions[1].summary, "Say \"hello\" to <everyone>");
    }

    #[test]
    fn a_response_that_is_not_a_compare_is_an_error() {
        assert!(parse_compare("[]", "5.4.3").is_err());
        assert!(parse_compare("not json", "5.4.3").is_err());
    }
}
