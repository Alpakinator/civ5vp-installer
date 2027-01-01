//! The Vox Populi 64-bit patch's releases: listed from GitHub, and one of them downloaded,
//! checked and unpacked into the App Data Store when a Deployment takes it (ADR-0022).
//!
//! A release that has a `vp64-package.json` says there what it is made of, and installs from the
//! zip it names for the wanted pack ([`crate::patch64_package`], ADR-0050).
//!
//! Each release before that is an Inno Setup installer. Everything the Core needs is read out
//! of that installer itself, so no list of the patch's is kept here: its two packs (the files
//! of `tmp\payload\std` and `tmp\payload\m43`), its own SHA-256 list of every one of them, and
//! the data of its options page - the three live as string literals in the setup's compiled
//! Pascal code. Only the EXE builds the release knows are read elsewhere: from the patch's
//! source at the release's tag, the one list the patch itself keeps of them.
//!
//! ```text
//! <App Data Store>/patch64-cache/<label>-<Vox Populi version>/
//!     VP64-Patch-0.1b5h2-for-VP5.5.exe    the installer, kept while it verifies
//!     vp_exe_build.h                       the EXE builds the release knows
//!     packs/std/ packs/m43/                the packs, exactly as they go beside VP's DLL
//!     packs/unpacked.txt                   the installer's SHA-256 the packs came from
//!     package-std/ package-m43/            a zip's files, and the zip's SHA-256 beside them
//! <App Data Store>/patch64-cache/source/<fork commit>/   its DLL source (`patch64_source.rs`)
//! ```

use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use civ5vp_core::{
    BoundaryError, KnownExeBuild, OptionSetting, PATCH64_REPOSITORY, Patch64Catalog, Patch64Option,
    Patch64OptionGroup, Patch64OptionKind, Patch64Pack, Patch64Package, Patch64PackageZip,
    Patch64Payload, Patch64Profile, Patch64Release, Patch64ValueChoice, ProgressReporter, Stage,
};
use sha2::{Digest, Sha256};

use crate::disk::{could_not_save, patiently, remove_folder};
use crate::patch64_package;

pub(crate) const API_BASE: &str = "https://api.github.com";
const RAW_BASE: &str = "https://raw.githubusercontent.com";

const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
const RESPONSE_TIMEOUT: Duration = Duration::from_secs(60);
/// 20 MB in fifteen minutes is 22 KB/s, slower than any connection that could have
/// downloaded the rest of an install.
const BODY_TIMEOUT: Duration = Duration::from_secs(900);

/// The marker a finished unpack leaves, naming the installer it came from.
const UNPACKED_MARKER: &str = "unpacked.txt";
/// The two packs, by the folder the installer extracts each to.
const PACKS: [(&str, bool); 2] = [("std", false), ("m43", true)];

/// The patch's cache folder in the App Data Store.
pub struct Patch64Cache {
    root: PathBuf,
    api_base: String,
    raw_base: String,
    /// The git repository the patch's DLL source is fetched from - the fork's, on GitHub.
    fork_url: String,
}

impl Patch64Cache {
    pub fn new(root: PathBuf) -> Self {
        Self::with_url_bases(root, API_BASE, RAW_BASE)
    }

    /// The same, asking other servers: for tests.
    pub fn with_url_bases(root: PathBuf, api_base: &str, raw_base: &str) -> Self {
        Self {
            root,
            api_base: api_base.trim_end_matches('/').to_owned(),
            raw_base: raw_base.trim_end_matches('/').to_owned(),
            fork_url: format!("https://github.com/{PATCH64_REPOSITORY}.git"),
        }
    }

    /// The same, fetching the patch's DLL source from another repository: for tests.
    pub fn with_fork_url(mut self, url: impl Into<String>) -> Self {
        self.fork_url = url.into();
        self
    }

    /// Where the patch's DLL source is written, one folder per fork commit.
    pub(crate) fn source_root(&self) -> PathBuf {
        self.root.join("source")
    }

    pub(crate) fn fork_url(&self) -> &str {
        &self.fork_url
    }

    /// Every installer of the patch, newest first.
    ///
    /// GitHub's answers are kept, and read again when GitHub cannot be reached: offline, the
    /// releases last seen - so the patch downloaded already installs without it (owner,
    /// 2026-12-07: offline, not even a mod could be added to a pack).
    pub fn releases(&self, progress: &ProgressReporter) -> Result<Patch64Catalog, BoundaryError> {
        let kept = self.root.join(LOOKUPS_FOLDER);
        let online = |url: &str| {
            let text = get_text(url)?;
            let _ = fs::create_dir_all(&kept);
            let _ = fs::write(kept.join(lookup_file_name(url)), &text);
            Ok(text)
        };
        // A release's own description does not change: it is asked for once.
        let kept_package = |url: &str| fs::read_to_string(kept.join(lookup_file_name(url))).ok();
        let error = match list_releases_with(&self.api_base, progress, &online, &kept_package) {
            Ok(catalog) => return Ok(catalog),
            Err(error) => error,
        };
        let remembered = |url: &str| {
            fs::read_to_string(kept.join(lookup_file_name(url)))
                .map_err(|_| "not looked up before".to_owned())
        };
        match list_releases_with(
            &self.api_base,
            &ProgressReporter::silent(),
            &remembered,
            &|_| None,
        ) {
            Ok(catalog) if !catalog.releases().is_empty() => {
                progress.report(
                    Stage::Fetch,
                    "GitHub cannot be reached: the 64-bit patch's releases are the ones seen \
                     last time.",
                );
                Ok(catalog)
            }
            _ => Err(error),
        }
    }

    /// `release`'s optimisation profile for the source at `fork_commit`, downloaded (once) and
    /// checked against the release's checksum; `None` where the release has none for it.
    pub fn profile(
        &self,
        release: &Patch64Release,
        fork_commit: &str,
        progress: &ProgressReporter,
    ) -> Result<Option<PathBuf>, BoundaryError> {
        let Some(profile) = &release.profile else {
            return Ok(None);
        };
        let Some(expected) = profile.sha256.as_deref().filter(|_| profile.is_for(fork_commit))
        else {
            progress.report(
                Stage::Fetch,
                format!(
                    "The optimisation profile of the 64-bit patch {} ({}) is for other source \
                     code, or has no checksum. The DLL is compiled without it.",
                    release.label, profile.asset_name
                ),
            );
            return Ok(None);
        };
        let folder = self.root.join(cache_folder_name(release));
        patiently(|| fs::create_dir_all(&folder))
            .map_err(|error| cache_unwritable(&folder, "create", &folder, &error))?;
        let path = folder.join(safe_file_name(&profile.asset_name));
        let kept = sha256_of_file(&path)
            .is_ok_and(|sha| sha.eq_ignore_ascii_case(expected));
        if kept {
            return Ok(Some(path));
        }
        progress.report(
            Stage::Fetch,
            format!(
                "Downloading the optimisation profile of the 64-bit patch {} ({} MB).",
                release.label,
                profile.size.div_ceil(1_000_000)
            ),
        );
        let partial = path.with_extension("download");
        let sha = download(&profile.asset_url, &partial, profile.size, progress).map_err(|detail| {
            let _ = fs::remove_file(&partial);
            BoundaryError::new(
                "Could not download the optimisation profile of the 64-bit patch. Check the \
                 internet connection and try again.",
                format!("download {}: {detail}", profile.asset_url),
            )
        })?;
        if !sha.eq_ignore_ascii_case(expected) {
            let _ = fs::remove_file(&partial);
            return Err(BoundaryError::new(
                "The downloaded optimisation profile is damaged or not the right file, so it \
                 was not used. Try again.",
                format!(
                    "{}: SHA-256 {sha}, the release names {expected}",
                    profile.asset_url
                ),
            ));
        }
        patiently(|| fs::rename(&partial, &path))
            .map_err(|error| cache_unwritable(&folder, "rename into place", &path, &error))?;
        Ok(Some(path))
    }

    /// `release` downloaded (once), checked and unpacked. One with a `vp64-package.json` has a
    /// zip per pack, and only the one `forty_three_civs` asks for is downloaded.
    pub fn materialize(
        &self,
        release: &Patch64Release,
        forty_three_civs: bool,
        progress: &ProgressReporter,
    ) -> Result<Patch64Payload, BoundaryError> {
        // One at a time: the options page reads the patch while an install may be fetching
        // it too, and the two wrote the same `.download` and unpacked into the same staging
        // folder - one truncated the other's file, then kept writing into the installer the
        // first had renamed into place (found 2026-12-05). The second waits, then finds it all
        // here; a cancel still stops it while it waits.
        let _one_at_a_time = loop {
            match MATERIALIZING.try_lock() {
                Ok(guard) => break guard,
                Err(std::sync::TryLockError::Poisoned(poisoned)) => break poisoned.into_inner(),
                Err(std::sync::TryLockError::WouldBlock) => {
                    if progress.is_cancelled() {
                        return Err(BoundaryError::new(
                            "Cancelled.",
                            "cancelled while another download of the 64-bit patch ran",
                        ));
                    }
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
            }
        };
        let folder = self.root.join(cache_folder_name(release));
        patiently(|| fs::create_dir_all(&folder))
            .map_err(|error| cache_unwritable(&folder, "create", &folder, &error))?;
        if let Some(package) = &release.package {
            return self.materialize_package(release, package, forty_three_civs, &folder, progress);
        }

        let installer = folder.join(safe_file_name(&release.asset_name));
        let installer_sha = self.settle_installer(release, &installer, progress)?;

        let code = compiled_code(&installer)?;
        let literals = string_literals(&code);
        let file_lists = payload_file_lists(&literals);
        if file_lists.is_empty() {
            return Err(BoundaryError::new(
                format!(
                    "The installer cannot read the 64-bit patch {}. Pick another release, or \
                     32-bit.",
                    release.label
                ),
                format!(
                    "{}: no payload file list among {} literals of its compiled code",
                    installer.display(),
                    literals.len()
                ),
            ));
        }

        let packs_dir = folder.join("packs");
        if !unpacked_from(&packs_dir, &installer_sha)
            || verify_packs(&packs_dir, &file_lists).is_err()
        {
            progress.report(
                Stage::Fetch,
                format!("Unpacking the 64-bit patch {}.", release.label),
            );
            unpack(&installer, &folder, &packs_dir, &file_lists, &installer_sha)?;
        }

        let mut packs = Vec::new();
        for (name, forty_three_civs) in PACKS {
            let Some(files) = file_lists.iter().find(|(pack, _)| pack == name) else {
                continue;
            };
            packs.push(read_pack(
                &packs_dir.join(name),
                forty_three_civs,
                files.1.clone(),
            )?);
        }

        let options = match option_groups(&literals) {
            Ok(options) => options,
            Err(why) => {
                progress.report(
                    Stage::Fetch,
                    format!(
                        "Could not read the options of the 64-bit patch ({why}), so it uses its \
                         defaults."
                    ),
                );
                Vec::new()
            }
        };
        let exe_builds = self.exe_builds(release, &folder, progress);
        Ok(Patch64Payload {
            release: release.clone(),
            packs,
            options,
            exe_builds,
            runtime_minimum: runtime_minimum(&literals),
            changes_root: None,
        })
    }

    /// The pack of a release that has a `vp64-package.json`, from its zip.
    fn materialize_package(
        &self,
        release: &Patch64Release,
        package: &Patch64Package,
        forty_three_civs: bool,
        folder: &Path,
        progress: &ProgressReporter,
    ) -> Result<Patch64Payload, BoundaryError> {
        let Some(zip) = package.zip(forty_three_civs) else {
            return Err(BoundaryError::new(
                format!(
                    "The 64-bit patch {} has no {} version. Pick 32-bit to install without it.",
                    release.label,
                    if forty_three_civs { "43-civ" } else { "standard" }
                ),
                "vp64-package.json: no package of the variant",
            ));
        };
        let unpacked = folder.join(if forty_three_civs {
            "package-m43"
        } else {
            "package-std"
        });
        if unpacked_from(&unpacked, &zip.sha256)
            && patch64_package::verify(&unpacked, package, zip).is_ok()
        {
            progress.report(
                Stage::Fetch,
                format!("The 64-bit patch {} is already here.", release.label),
            );
        } else {
            let archive = folder.join(format!("{}.download", safe_file_name(&zip.asset_name)));
            let result = fetch_package(release, package, zip, &archive, &unpacked, progress);
            // Unpacked, the zip has no further use; not unpacked, it is not one to keep.
            let _ = fs::remove_file(&archive);
            result?;
        }
        let pack = read_pack(
            &unpacked.join(patch64_package::PAYLOAD_FOLDER),
            forty_three_civs,
            zip.files.clone(),
        )?;
        // The proxy goes by its manifest, this installer by the package file.
        if pack
            .accepted_dlls
            .iter()
            .any(|dll| !zip.accepted_dlls.contains(dll))
            || pack.accepted_dlls.len() != zip.accepted_dlls.len()
        {
            return Err(BoundaryError::new(
                "The 64-bit patch does not agree with itself about the Vox Populi it is for, so \
                 it was not used. Pick another release, or 32-bit.",
                format!(
                    "manifest.json names the DLLs {:?}, vp64-package.json {:?}",
                    pack.accepted_dlls, zip.accepted_dlls
                ),
            ));
        }
        Ok(Patch64Payload {
            release: release.clone(),
            packs: vec![pack],
            options: package.options.clone(),
            exe_builds: package.exe_builds.clone(),
            runtime_minimum: package.runtime_minimum.clone(),
            changes_root: Some(unpacked.join(patch64_package::CHANGES_FOLDER)),
        })
    }

    /// The installer at `path`, downloaded when there is no copy that verifies. Returns its
    /// SHA-256.
    fn settle_installer(
        &self,
        release: &Patch64Release,
        path: &Path,
        progress: &ProgressReporter,
    ) -> Result<String, BoundaryError> {
        if let Some(sha) = verified_copy(path, release) {
            progress.report(
                Stage::Fetch,
                format!("The 64-bit patch {} is already here.", release.label),
            );
            return Ok(sha);
        }
        progress.report(
            Stage::Fetch,
            format!(
                "Downloading the 64-bit patch {} ({} MB).",
                release.label,
                release.size.div_ceil(1_000_000)
            ),
        );
        let partial = path.with_extension("download");
        let result = download(&release.asset_url, &partial, release.size, progress);
        let sha = match result {
            Ok(sha) => sha,
            Err(detail) => {
                let _ = fs::remove_file(&partial);
                return Err(BoundaryError::new(
                    "Could not download the 64-bit patch. Check the internet connection and \
                     try again, or install 32-bit.",
                    format!("download {}: {detail}", release.asset_url),
                ));
            }
        };
        if let Some(expected) = &release.sha256
            && !sha.eq_ignore_ascii_case(expected)
        {
            let _ = fs::remove_file(&partial);
            return Err(BoundaryError::new(
                "The downloaded 64-bit patch is damaged or not the right file, so it was not \
                 used. Try again.",
                format!(
                    "{}: SHA-256 {sha}, the release names {expected}",
                    release.asset_url
                ),
            ));
        }
        patiently(|| fs::rename(&partial, path)).map_err(|error| {
            let folder = path.parent().unwrap_or(path);
            cache_unwritable(folder, "rename into place", path, &error)
        })?;
        Ok(sha)
    }

    /// The EXE builds `release` knows, from its source at its tag; kept beside the installer.
    fn exe_builds(
        &self,
        release: &Patch64Release,
        folder: &Path,
        progress: &ProgressReporter,
    ) -> Vec<KnownExeBuild> {
        let cached = folder.join("vp_exe_build.h");
        if let Ok(text) = fs::read_to_string(&cached) {
            let builds = parse_exe_builds(&text);
            if !builds.is_empty() {
                return builds;
            }
        }
        let url = format!(
            "{}/{PATCH64_REPOSITORY}/{}/64bit/exebuild/include/vp_exe_build.h",
            self.raw_base, release.tag
        );
        let builds = match get_text(&url) {
            Ok(text) => {
                let builds = parse_exe_builds(&text);
                if !builds.is_empty() {
                    let _ = fs::write(&cached, text);
                }
                builds
            }
            Err(_) => Vec::new(),
        };
        if builds.is_empty() {
            progress.report(
                Stage::Fetch,
                "Could not read which game builds the 64-bit patch supports, so the game is not \
                 checked here. The patch checks it when the game starts.",
            );
        }
        builds
    }
}

// ---- the release list ----------------------------------------------------------------------

/// Every installer of the patch on its releases page, newest first.
pub(crate) fn list_releases(
    api_base: &str,
    progress: &ProgressReporter,
) -> Result<Patch64Catalog, BoundaryError> {
    list_releases_with(api_base, progress, &get_text, &|_| None)
}

/// Where GitHub's answers about the patch's releases are kept, in the cache.
const LOOKUPS_FOLDER: &str = "lookups";

/// The file an answer from `url` is kept in: the address's own letters, and a hash for the rest.
fn lookup_file_name(url: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in url.bytes() {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}.txt")
}

/// The releases, each GitHub answer got through `get`: the network, or what was kept of it.
/// `kept_package` is a `vp64-package.json` kept from an earlier lookup, used where it still is
/// the one GitHub names.
fn list_releases_with(
    api_base: &str,
    progress: &ProgressReporter,
    get: &(dyn Fn(&str) -> Result<String, String> + Sync),
    kept_package: &(dyn Fn(&str) -> Option<String> + Sync),
) -> Result<Patch64Catalog, BoundaryError> {
    let url = format!("{api_base}/repos/{PATCH64_REPOSITORY}/releases?per_page=100");
    let body = get(&url).map_err(|detail| {
        BoundaryError::new(
            "Could not look up the releases of the 64-bit patch. Check the internet connection.",
            format!("{url}: {detail}"),
        )
    })?;
    let mut releases = parse_releases(&body).map_err(|detail| {
        BoundaryError::new(
            "GitHub sent something other than the list of 64-bit patch releases.",
            format!("{url}: {detail}"),
        )
    })?;
    // What a release with a `vp64-package.json` installs from is named there, with its
    // checksums. Its installer is the way in again where that file cannot be used, so the
    // checksums file is passed over only where GitHub's own digests already say what it would.
    let packages = parse_packages(&body);
    for listed in &mut releases {
        let Patch64Release { sha256, profile, .. } = &listed.release;
        let known = sha256.is_some()
            && profile.as_ref().is_none_or(|profile| profile.sha256.is_some());
        if known && packages.iter().any(|package| package.tag == listed.release.tag) {
            listed.sums_url = None;
        }
    }
    // The checksums file of a release, read once per release that has one - all of them at
    // once: one after the other, the round trips took seconds.
    let mut wanted: Vec<&String> = Vec::new();
    for sums_url in releases.iter().filter_map(|release| release.sums_url.as_ref()) {
        if !wanted.contains(&sums_url) {
            wanted.push(sums_url);
        }
    }
    type Answers = Vec<Result<String, String>>;
    let (fetched, described): (Answers, Answers) = std::thread::scope(|scope| {
        let sums: Vec<_> = wanted
            .iter()
            .map(|sums_url| scope.spawn(move || get(sums_url)))
            .collect();
        let descriptions: Vec<_> = packages
            .iter()
            .map(|package| scope.spawn(move || package.text(get, kept_package)))
            .collect();
        let answers = |lookups: Vec<std::thread::ScopedJoinHandle<'_, _>>| {
            lookups
                .into_iter()
                .map(|lookup| {
                    lookup
                        .join()
                        .unwrap_or_else(|_| Err("the lookup stopped".to_owned()))
                })
                .collect()
        };
        (answers(sums), answers(descriptions))
    });
    let mut fetched: Vec<(String, Result<String, String>)> = wanted
        .into_iter()
        .cloned()
        .zip(fetched)
        .collect();
    let mut sums: Vec<(String, Vec<(String, String)>)> = Vec::new();
    for release in &mut releases {
        let Some(sums_url) = &release.sums_url else {
            continue;
        };
        if !sums.iter().any(|(url, _)| url == sums_url) {
            let text = fetched
                .iter_mut()
                .find(|(url, _)| url == sums_url)
                .map_or_else(|| Err(String::new()), |(_, text)| std::mem::replace(text, Ok(String::new())));
            let parsed = text
                .map(|text| parse_sha256_sums(&text))
                .unwrap_or_else(|error| {
                    progress.report(
                        Stage::Fetch,
                        format!("Could not read the checksums of the 64-bit patch ({error})."),
                    );
                    Vec::new()
                });
            sums.push((sums_url.clone(), parsed));
        }
        let Some((_, list)) = sums.iter().find(|(url, _)| url == sums_url) else {
            continue;
        };
        let named = |file: &str| {
            list.iter()
                .find(|(_, name)| name == file)
                .map(|(sha, _)| sha.clone())
        };
        if let Some(sha) = named(&release.release.asset_name) {
            release.release.sha256 = Some(sha);
        }
        if let Some(profile) = &mut release.release.profile
            && let Some(sha) = named(&profile.asset_name)
        {
            profile.sha256 = Some(sha);
        }
    }
    let read: Vec<_> = packages
        .iter()
        .zip(described)
        .map(|(package, text)| {
            let read = text
                .map_err(patch64_package::Unread::Unusable)
                .and_then(|text| {
                    patch64_package::read(
                        &text,
                        Some(&|name| Some(package.asset(name)?.url.clone())),
                    )
                });
            (package, read)
        })
        .collect();
    // Two files of one release about the same Vox Populi contradict each other: neither is used.
    let about: Vec<_> = read
        .iter()
        .map(|(package, read)| {
            let name = match read {
                Ok(described) => Some(&described.name),
                Err(patch64_package::Unread::NeedsNewerLauncher { name, .. }) => name.as_ref(),
                Err(patch64_package::Unread::Unusable(_)) => None,
            };
            name.map(|name| (package.tag.clone(), name.vp_release.clone()))
        })
        .collect();
    for (at, (package, read)) in read.into_iter().enumerate() {
        let twin = about.iter().zip(&packages).enumerate().find(|(other, (name, _))| {
            *other != at && name.is_some() && Some(*name) == about.get(at)
        });
        let read = match twin {
            Some((_, (_, other))) => Err(patch64_package::Unread::Unusable(format!(
                "{} and {} are about the same Vox Populi",
                package.file.name, other.file.name
            ))),
            None => read,
        };
        package.describe(&mut releases, read, progress);
    }
    Ok(Patch64Catalog::new(
        releases.into_iter().map(|listed| listed.release).collect(),
    ))
}

/// One installer as the API lists it, and where its release's checksums file is.
#[derive(Debug)]
struct Listed {
    release: Patch64Release,
    sums_url: Option<String>,
}

/// A release with a `vp64-package.json`, as the API lists it.
#[derive(Debug)]
struct ListedPackage {
    tag: String,
    published: String,
    prerelease: bool,
    /// The file's own entry.
    file: Asset,
    assets: Vec<Asset>,
}

/// One file of a release.
#[derive(Debug, Clone)]
struct Asset {
    name: String,
    url: String,
    size: u64,
    /// GitHub's own digest, lowercase hex.
    sha256: Option<String>,
}

impl ListedPackage {
    fn asset(&self, name: &str) -> Option<&Asset> {
        self.assets.iter().find(|asset| asset.name == name)
    }

    /// The file's text: the kept one where it is the one GitHub names, else a new copy.
    fn text(
        &self,
        get: &dyn Fn(&str) -> Result<String, String>,
        kept: &dyn Fn(&str) -> Option<String>,
    ) -> Result<String, String> {
        let is_it = |text: &str| {
            self.file
                .sha256
                .as_ref()
                .map(|sha| *sha == hex(&Sha256::digest(text.as_bytes())))
        };
        if let Some(text) = kept(&self.file.url).filter(|text| is_it(text) == Some(true)) {
            return Ok(text);
        }
        // Without it the release goes in from its installer, without its fixes to Vox Populi:
        // one lost connection is not enough for that.
        let fetch = || {
            let text = get(&self.file.url)?;
            if is_it(&text) == Some(false) {
                return Err("its SHA-256 is not the one GitHub names".to_owned());
            }
            Ok(text)
        };
        fetch().or_else(|_| fetch()).or_else(|_| fetch())
    }

    /// Put what the file says on this release's entries in `releases`: the one with the same
    /// name, or a new one where the release has no installer of that name. A file that cannot be
    /// read leaves the installers as they are listed.
    fn describe(
        &self,
        releases: &mut Vec<Listed>,
        read: Result<patch64_package::Described, patch64_package::Unread>,
        progress: &ProgressReporter,
    ) {
        use patch64_package::Unread;
        let is_of = |listed: &Listed, name: &patch64_package::ReleaseName| {
            listed.release.tag == self.tag
                && listed.release.label == name.label
                && listed.release.vp_release == name.vp_release
        };
        let described = match read {
            Ok(described) => described,
            Err(Unread::Unusable(why)) => {
                progress.report(
                    Stage::Fetch,
                    format!(
                        "Could not read what the 64-bit patch {} says about itself ({why}).",
                        self.tag
                    ),
                );
                return;
            }
            Err(Unread::NeedsNewerLauncher {
                name,
                installer_serves,
            }) => {
                let is_it = |listed: &Listed| match &name {
                    Some(name) => is_of(listed, name),
                    None => listed.release.tag == self.tag,
                };
                if installer_serves && releases.iter().any(is_it) {
                    progress.report(
                        Stage::Fetch,
                        format!(
                            "The 64-bit patch {} has a description for a newer launcher and says \
                             its installer serves this one, so that is what is read.",
                            self.tag
                        ),
                    );
                    return;
                }
                let mut found = false;
                for listed in releases.iter_mut().filter(|listed| is_it(listed)) {
                    listed.release.needs_newer_launcher = true;
                    found = true;
                }
                if let (false, Some(name)) = (found, name) {
                    let mut release = self.entry(name);
                    release.needs_newer_launcher = true;
                    releases.push(Listed {
                        release,
                        sums_url: None,
                    });
                }
                return;
            }
        };
        if let Some(why) = &described.options_problem {
            progress.report(
                Stage::Fetch,
                format!(
                    "Could not read the options of the 64-bit patch {} ({why}), so it uses its \
                     defaults.",
                    self.tag
                ),
            );
        }
        for why in &described.left_out {
            progress.report(
                Stage::Fetch,
                format!("Left out of the 64-bit patch {}: {why}.", self.tag),
            );
        }
        let at = releases
            .iter()
            .position(|listed| is_of(listed, &described.name))
            .unwrap_or_else(|| {
                releases.push(Listed {
                    release: self.entry(described.name.clone()),
                    sums_url: None,
                });
                releases.len() - 1
            });
        let Some(Listed { release, .. }) = releases.get_mut(at) else {
            return;
        };
        release.forty_three_civs = described.package.zip(true).is_some();
        if let Some((name, sha256)) = described.profile
            && let Some(asset) = self.asset(&name)
        {
            release.profile = Some(Box::new(Patch64Profile {
                asset_name: name,
                asset_url: asset.url.clone(),
                size: asset.size,
                sha256: Some(sha256),
            }));
        }
        release.package = Some(described.package);
    }

    /// An entry for a release that has no installer.
    fn entry(&self, name: patch64_package::ReleaseName) -> Patch64Release {
        Patch64Release {
            label: name.label,
            tag: self.tag.clone(),
            vp_release: name.vp_release,
            forty_three_civs: true,
            asset_name: self.file.name.clone(),
            asset_url: self.file.url.clone(),
            size: self.file.size,
            sha256: self.file.sha256.clone(),
            published: self.published.clone(),
            prerelease: self.prerelease,
            profile: None,
            package: None,
            needs_newer_launcher: false,
        }
    }
}

/// The releases of a GitHub `releases` answer that describe themselves; drafts are skipped.
fn parse_packages(body: &str) -> Vec<ListedPackage> {
    let parsed: serde_json::Value = serde_json::from_str(body).unwrap_or_default();
    let mut found = Vec::new();
    for release in parsed.as_array().into_iter().flatten() {
        if release["draft"].as_bool().unwrap_or(false) {
            continue;
        }
        let assets: Vec<Asset> = release["assets"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|asset| {
                Some(Asset {
                    name: asset["name"].as_str()?.to_owned(),
                    url: asset["browser_download_url"].as_str()?.to_owned(),
                    size: asset["size"].as_u64().unwrap_or(0),
                    sha256: digest_of(asset),
                })
            })
            .collect();
        let said = |key: &str| release[key].as_str().unwrap_or_default().to_owned();
        for file in assets
            .iter()
            .filter(|asset| patch64_package::is_package_file(&asset.name))
        {
            found.push(ListedPackage {
                tag: said("tag_name"),
                published: said("published_at"),
                prerelease: release["prerelease"].as_bool().unwrap_or(false),
                file: file.clone(),
                assets: assets.clone(),
            });
        }
    }
    found
}

/// GitHub's own digest of a release's file.
fn digest_of(asset: &serde_json::Value) -> Option<String> {
    asset["digest"]
        .as_str()
        .and_then(|digest| digest.strip_prefix("sha256:"))
        .filter(|hex| is_sha256(hex))
        .map(str::to_ascii_lowercase)
}

/// The installers in a GitHub `releases` answer. A release's `SHA256SUMS.txt` is noted for
/// reading; the asset's own `digest` stands in meanwhile.
fn parse_releases(body: &str) -> Result<Vec<Listed>, String> {
    let parsed: serde_json::Value =
        serde_json::from_str(body).map_err(|error| format!("not JSON: {error}"))?;
    let list = parsed
        .as_array()
        .ok_or_else(|| "not a list of releases".to_owned())?;
    let mut found = Vec::new();
    for release in list {
        if release["draft"].as_bool().unwrap_or(false) {
            continue;
        }
        let tag = release["tag_name"].as_str().unwrap_or_default().to_owned();
        let published = release["published_at"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let prerelease = release["prerelease"].as_bool().unwrap_or(false);
        let assets = release["assets"].as_array().cloned().unwrap_or_default();
        let sums_url = assets.iter().find_map(|asset| {
            (asset["name"].as_str()? == "SHA256SUMS.txt")
                .then(|| asset["browser_download_url"].as_str().map(str::to_owned))?
        });
        // The release's optimisation profile, `vp64-<commit>.profdata`: one for all its
        // installers.
        let profile = assets.iter().find_map(|asset| {
            let profile = Patch64Profile {
                asset_name: asset["name"].as_str()?.to_owned(),
                asset_url: asset["browser_download_url"].as_str()?.to_owned(),
                size: asset["size"].as_u64().unwrap_or(0),
                sha256: digest_of(asset),
            };
            profile.commit().is_some().then(|| Box::new(profile))
        });
        for asset in &assets {
            let Some(name) = asset["name"].as_str() else {
                continue;
            };
            let Some((label, vp_version, std_only)) = parse_asset_name(name) else {
                continue;
            };
            let Some(url) = asset["browser_download_url"].as_str() else {
                continue;
            };
            let digest = digest_of(asset);
            found.push(Listed {
                release: Patch64Release {
                    label,
                    tag: tag.clone(),
                    vp_release: format!("Release-{vp_version}"),
                    forty_three_civs: !std_only,
                    asset_name: name.to_owned(),
                    asset_url: url.to_owned(),
                    size: asset["size"].as_u64().unwrap_or(0),
                    sha256: digest,
                    published: published.clone(),
                    prerelease,
                    profile: profile.clone(),
                    package: None,
                    needs_newer_launcher: false,
                },
                sums_url: sums_url.clone(),
            });
        }
    }
    Ok(found)
}

/// `VP64-Patch-<label>[-std-only]-for-VP<x.y.z>.exe` → the label, the Vox Populi version and
/// whether it is `std-only`.
fn parse_asset_name(name: &str) -> Option<(String, String, bool)> {
    let rest = name.strip_prefix("VP64-Patch-")?.strip_suffix(".exe")?;
    let (head, vp_version) = rest.rsplit_once("-for-VP")?;
    let (label, std_only) = match head.strip_suffix("-std-only") {
        Some(label) => (label, true),
        None => (head, false),
    };
    let plain = |text: &str| {
        !text.is_empty()
            && text
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_')
    };
    (plain(label) && plain(vp_version) && vp_version.starts_with(|c: char| c.is_ascii_digit()))
        .then(|| (label.to_owned(), vp_version.to_owned(), std_only))
}

/// `<sha256>  <file name>` lines (sha256sum's format; a `*` before the name is binary mode).
fn parse_sha256_sums(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|line| {
            let (sha, name) = line.trim().split_once(char::is_whitespace)?;
            let name = name.trim_start().trim_start_matches('*');
            is_sha256(sha).then(|| (sha.to_ascii_lowercase(), name.to_owned()))
        })
        .collect()
}

pub(crate) fn is_sha256(text: &str) -> bool {
    text.len() == 64 && text.chars().all(|c| c.is_ascii_hexdigit())
}

// ---- the installer's compiled code ---------------------------------------------------------

/// The setup's compiled Pascal code, as the bytes it holds.
///
/// The `inno` crate decodes it as Windows-1252, which maps each of the 256 bytes to one
/// character, so the bytes come back by the reverse of that map.
fn compiled_code(installer: &Path) -> Result<Vec<u8>, BoundaryError> {
    let unreadable = |detail: String| {
        BoundaryError::new(
            "The downloaded 64-bit patch could not be read. Try again, or install 32-bit.",
            detail,
        )
    };
    let inno = inno::Inno::open(installer)
        .map_err(|error| unreadable(format!("open {}: {error}", installer.display())))?;
    let text = inno
        .header()
        .compiled_code_text()
        .ok_or_else(|| unreadable(format!("{}: no compiled code", installer.display())))?;
    Ok(text.chars().map(windows_1252_byte).collect())
}

/// The byte Windows-1252 (as the WHATWG maps it, every byte to one character) decodes to `c`.
fn windows_1252_byte(c: char) -> u8 {
    const HIGH: [(char, u8); 27] = [
        ('\u{20AC}', 0x80),
        ('\u{201A}', 0x82),
        ('\u{0192}', 0x83),
        ('\u{201E}', 0x84),
        ('\u{2026}', 0x85),
        ('\u{2020}', 0x86),
        ('\u{2021}', 0x87),
        ('\u{02C6}', 0x88),
        ('\u{2030}', 0x89),
        ('\u{0160}', 0x8A),
        ('\u{2039}', 0x8B),
        ('\u{0152}', 0x8C),
        ('\u{017D}', 0x8E),
        ('\u{2018}', 0x91),
        ('\u{2019}', 0x92),
        ('\u{201C}', 0x93),
        ('\u{201D}', 0x94),
        ('\u{2022}', 0x95),
        ('\u{2013}', 0x96),
        ('\u{2014}', 0x97),
        ('\u{02DC}', 0x98),
        ('\u{2122}', 0x99),
        ('\u{0161}', 0x9A),
        ('\u{203A}', 0x9B),
        ('\u{0153}', 0x9C),
        ('\u{017E}', 0x9E),
        ('\u{0178}', 0x9F),
    ];
    match u8::try_from(u32::from(c)) {
        Ok(byte) => byte,
        Err(_) => HIGH
            .iter()
            .find(|(high, _)| *high == c)
            .map_or(b'?', |(_, byte)| *byte),
    }
}

/// The text literals of PascalScript bytecode, in the order they appear.
///
/// A unicode string constant is its type's number (four bytes), its length in characters (four
/// bytes) and that many UTF-16LE characters. The type's number is the same for every one in a
/// script but differs between scripts, so it is found first: the number most often in front
/// of a long literal-looking run. Then the bytes are walked once, taking each literal whole, so
/// no false match starts inside a real one.
fn string_literals(code: &[u8]) -> Vec<String> {
    let mut tags: Vec<(u32, usize)> = Vec::new();
    let mut at = 0;
    while at + 8 <= code.len() {
        if let Some((text, end)) = literal_at(code, at + 4)
            && text.chars().count() >= 8
        {
            let tag = read_u32(code, at);
            match tags.iter_mut().find(|(seen, _)| *seen == tag) {
                Some((_, count)) => *count += 1,
                None => tags.push((tag, 1)),
            }
            at = end;
            continue;
        }
        at += 1;
    }
    let Some(&(tag, _)) = tags.iter().max_by_key(|(_, count)| *count) else {
        return Vec::new();
    };
    let mut literals = Vec::new();
    let mut at = 0;
    while at + 8 <= code.len() {
        if read_u32(code, at) == tag
            && let Some((text, end)) = literal_at(code, at + 4)
        {
            literals.push(text);
            at = end;
            continue;
        }
        at += 1;
    }
    literals
}

/// A length-prefixed UTF-16LE text at `at`, and where it ends: printable characters, tabs and
/// line ends only.
fn literal_at(code: &[u8], at: usize) -> Option<(String, usize)> {
    let length = usize::try_from(read_u32(code, at)).ok()?;
    if length == 0 || length > 100_000 {
        return None;
    }
    let start = at + 4;
    let end = start.checked_add(length * 2)?;
    let bytes = code.get(start..end)?;
    // Decoded a character at a time and given up at the first that is no text: this is
    // asked at every byte of the code, nearly all of which begin nothing, and decoding the
    // whole run each time before looking at it took most of a second (2026-12-01).
    let units = bytes
        .chunks_exact(2)
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]));
    let mut text = String::new();
    for decoded in char::decode_utf16(units) {
        let c = decoded.ok()?;
        if !(matches!(c, '\t' | '\r' | '\n') || (!c.is_control() && c != '\u{FEFF}')) {
            return None;
        }
        text.push(c);
    }
    Some((text, end))
}

fn read_u32(code: &[u8], at: usize) -> u32 {
    code.get(at..at + 4)
        .map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// The installer's own SHA-256 list of each pack's files: `std|VP64\server.exe|<sha256>`.
/// Paths come back with forward slashes.
fn payload_file_lists(literals: &[String]) -> Vec<(String, Vec<(String, String)>)> {
    let mut lists: Vec<(String, Vec<(String, String)>)> = Vec::new();
    for literal in literals {
        let mut parts = literal.split('|');
        let (Some(pack), Some(path), Some(sha), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        if !PACKS.iter().any(|(name, _)| *name == pack) || !is_sha256(sha) || path.is_empty() {
            continue;
        }
        let path = path.replace('\\', "/");
        if path.split('/').any(leaves_the_folder) {
            continue;
        }
        let entry = (path, sha.to_ascii_lowercase());
        match lists.iter_mut().find(|(name, _)| name == pack) {
            Some((_, files)) => {
                if !files.contains(&entry) {
                    files.push(entry);
                }
            }
            None => lists.push((pack.to_owned(), vec![entry])),
        }
    }
    lists
}

/// The oldest Visual C++ runtime the patch names: `..., version 14.43.34808 or later`.
fn runtime_minimum(literals: &[String]) -> Option<String> {
    literals.iter().find_map(|literal| {
        let before = literal.find(" or later")?;
        let version = literal[..before].rsplit(' ').next()?;
        let numbers: Vec<&str> = version.split('.').collect();
        (literal.contains("Visual C++")
            && numbers.len() >= 2
            && numbers
                .iter()
                .all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit())))
        .then(|| version.to_owned())
    })
}

// ---- the options page's data ---------------------------------------------------------------

/// One option row of the options page's data: `section|key|default|min|max|kind|start|locked|
/// parent|title[|text]`, and the help literal that follows it.
#[derive(Debug, Clone)]
struct OptionRow {
    section: String,
    key: String,
    default: i32,
    min: i32,
    max: i32,
    kind: char,
    locked: bool,
    parent: Option<usize>,
    title: String,
    text: Option<String>,
    help: String,
}

fn parse_option_row(literal: &str) -> Option<OptionRow> {
    let parts: Vec<&str> = literal.splitn(11, '|').collect();
    if parts.len() < 10 {
        return None;
    }
    let word = |text: &str| !text.is_empty() && text.chars().all(|c| c.is_ascii_alphanumeric());
    if !word(parts[0]) || !word(parts[1]) {
        return None;
    }
    let number = |text: &str| text.parse::<i32>().ok();
    let kind = match parts[5] {
        "B" => 'B',
        "R" => 'R',
        "T" => 'T',
        _ => return None,
    };
    let locked = match parts[7] {
        "0" => false,
        "1" => true,
        _ => return None,
    };
    let parent = number(parts[8])?;
    // The starting value (parts[6]) is the page's, overlaid with the player's file; the Core
    // reads the player's file itself.
    number(parts[6])?;
    Some(OptionRow {
        section: parts[0].to_owned(),
        key: parts[1].to_owned(),
        default: number(parts[2])?,
        min: number(parts[3])?,
        max: number(parts[4])?,
        kind,
        locked,
        parent: usize::try_from(parent).ok(),
        title: parts[9].to_owned(),
        text: parts.get(10).map(|text| (*text).to_owned()),
        help: String::new(),
    })
}

/// The options page's tree, from its data rows: the options with their help, the value lines
/// of every option with more than two values, and the page's order (`S|section`,
/// `O|depth|option`). Any inconsistency refuses the whole tree with the reason: a page shown
/// wrong is worse than none.
fn option_groups(literals: &[String]) -> Result<Vec<Patch64OptionGroup>, String> {
    let mut rows: Vec<OptionRow> = Vec::new();
    let mut last_row_literal = None;
    for (at, literal) in literals.iter().enumerate() {
        if let Some(row) = parse_option_row(literal) {
            let help = literals
                .get(at + 1)
                .filter(|next| parse_option_row(next).is_none())
                .ok_or_else(|| format!("option {} has no help", row.key))?;
            rows.push(OptionRow {
                help: help.replace("\r\n", "\n"),
                ..row
            });
            last_row_literal = Some(at + 1);
        }
    }
    let Some(data_start) = last_row_literal else {
        return Err("no option rows".to_owned());
    };
    let count = rows.len();

    // Value lines and the page's order come after the last option and its help.
    let mut choices: Vec<(usize, Patch64ValueChoice)> = Vec::new();
    let mut order: Vec<(String, Vec<(u8, usize)>)> = Vec::new();
    for literal in &literals[data_start + 1..] {
        if let Some(section) = literal.strip_prefix("S|") {
            if section.is_empty() || !section.chars().all(|c| c.is_ascii_alphanumeric()) {
                break;
            }
            order.push((section.to_owned(), Vec::new()));
            continue;
        }
        if let Some(item) = literal.strip_prefix("O|") {
            let (depth, option) = item
                .split_once('|')
                .ok_or_else(|| format!("item {literal:?}"))?;
            let depth: u8 = depth.parse().map_err(|_| format!("item {literal:?}"))?;
            let option: usize = option.parse().map_err(|_| format!("item {literal:?}"))?;
            let (_, items) = order
                .last_mut()
                .ok_or_else(|| format!("item {literal:?} before any section"))?;
            items.push((depth, option));
            continue;
        }
        if !order.is_empty() {
            // The page's order is the end of its data.
            break;
        }
        let mut parts = literal.splitn(4, '|');
        let (Some(option), Some(low), Some(high), Some(caption)) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let (Ok(option), Ok(low), Ok(high)) = (
            option.parse::<usize>(),
            low.parse::<i32>(),
            high.parse::<i32>(),
        ) else {
            continue;
        };
        choices.push((
            option,
            Patch64ValueChoice {
                low,
                high,
                caption: caption.to_owned(),
            },
        ));
    }
    if order.is_empty() {
        return Err("no page order".to_owned());
    }

    let mut placed = vec![false; count];
    let mut groups = Vec::new();
    for (section, items) in order {
        let mut options = Vec::new();
        for (depth, index) in items {
            let row = rows
                .get(index)
                .ok_or_else(|| format!("item names option {index} of {count}"))?;
            if row.section != section {
                return Err(format!("{} listed under [{section}]", row.key));
            }
            if placed[index] {
                return Err(format!("{} listed twice", row.key));
            }
            placed[index] = true;
            if row.min > row.max || row.default < row.min || row.default > row.max {
                return Err(format!(
                    "{} has default {} outside its range",
                    row.key, row.default
                ));
            }
            let needs = match row.parent {
                Some(parent) => Some(
                    rows.get(parent)
                        .ok_or_else(|| format!("{} needs option {parent} of {count}", row.key))?
                        .key
                        .clone(),
                ),
                None => None,
            };
            let kind = match row.kind {
                'B' if row.min == 0 && row.max == 1 => Patch64OptionKind::Switch,
                'T' if row.min == 0 && row.max == 1 => Patch64OptionKind::Text {
                    on_text: row.text.clone().unwrap_or_default(),
                },
                'R' => {
                    let mine: Vec<Patch64ValueChoice> = choices
                        .iter()
                        .filter(|(option, _)| *option == index)
                        .map(|(_, choice)| choice.clone())
                        .collect();
                    if mine.is_empty() {
                        return Err(format!("{} has no value lines", row.key));
                    }
                    if mine.iter().any(|choice| {
                        choice.low > choice.high || choice.low < row.min || choice.high > row.max
                    }) {
                        return Err(format!("{} has a value line outside its range", row.key));
                    }
                    Patch64OptionKind::Choice(mine)
                }
                other => {
                    return Err(format!(
                        "{} has kind {other} with range {}..{}",
                        row.key, row.min, row.max
                    ));
                }
            };
            options.push(Patch64Option {
                section: row.section.clone(),
                key: row.key.clone(),
                title: row.title.clone(),
                help: row.help.clone(),
                default: row.default,
                installs_as: None,
                min: row.min,
                max: row.max,
                offer: None,
                kind,
                depth,
                needs,
                locked: row.locked,
                // The page's data does not say which these are: they are the switches at the
                // top of this section.
                main_switch: row.section == "Extras" && depth <= 1 && row.kind == 'B' && !row.locked,
            });
        }
        groups.push(Patch64OptionGroup { section, options });
    }
    if let Some(missing) = placed.iter().position(|placed| !placed) {
        return Err(format!(
            "{} is on no section of the page",
            rows[missing].key
        ));
    }
    Ok(groups)
}

// ---- the EXE builds ------------------------------------------------------------------------

/// The builds of `vp_exe_build.h`: `B(0, "4390913", 0x546CD0A8u, 0x06519000u, "...")`, each
/// ready when `VpExeBuildProductReady` names it.
fn parse_exe_builds(header: &str) -> Vec<KnownExeBuild> {
    let ready_body = header
        .find("VpExeBuildProductReady")
        .and_then(|at| {
            let rest = &header[at..];
            let open = rest.find('{')?;
            let close = rest[open..].find('}')?;
            Some(&rest[open..open + close])
        })
        .unwrap_or("");
    let mut builds = Vec::new();
    for line in header.lines() {
        let line = line.trim().trim_end_matches('\\').trim();
        let Some(inside) = line
            .strip_prefix("B(")
            .and_then(|rest| rest.rsplit_once(')'))
            .map(|(inside, _)| inside)
        else {
            continue;
        };
        let fields: Vec<&str> = inside.splitn(5, ',').map(str::trim).collect();
        let [_, build, stamp, size, _] = fields.as_slice() else {
            continue;
        };
        let steam_build = build.trim_matches('"');
        let (Some(stamp), Some(size)) = (hex_u32(stamp), hex_u32(size)) else {
            continue;
        };
        if steam_build.is_empty() || !steam_build.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        builds.push(KnownExeBuild {
            steam_build: steam_build.to_owned(),
            time_date_stamp: stamp,
            size_of_image: size,
            ready: ready_body.contains(&format!("kVpExeBuild{steam_build}")),
        });
    }
    builds
}

/// `0x546CD0A8u` → its value.
fn hex_u32(text: &str) -> Option<u32> {
    let digits = text
        .strip_prefix("0x")
        .or_else(|| text.strip_prefix("0X"))?
        .trim_end_matches(['u', 'U']);
    u32::from_str_radix(digits, 16).ok()
}

// ---- unpacking and the packs ---------------------------------------------------------------

/// Whether `packs` came whole from the installer hashing to `sha`.
fn unpacked_from(packs: &Path, sha: &str) -> bool {
    fs::read_to_string(packs.join(UNPACKED_MARKER)).is_ok_and(|text| text.trim() == sha)
}

/// Every listed file of every pack is there and hashes to what the installer lists.
fn verify_packs(packs: &Path, lists: &[(String, Vec<(String, String)>)]) -> Result<(), String> {
    for (pack, files) in lists {
        for (path, sha) in files {
            let full = packs.join(pack).join(path);
            let actual =
                sha256_of_file(&full).map_err(|error| format!("{}: {error}", full.display()))?;
            if actual != *sha {
                return Err(format!(
                    "{}: SHA-256 {actual}, listed {sha}",
                    full.display()
                ));
            }
        }
    }
    Ok(())
}

/// Held by [`Patch64Cache::materialize`] while it fetches and unpacks.
static MATERIALIZING: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Download `zip` to `archive` and unpack it into a fresh folder beside `unpacked`, then put
/// that in its place: a half unpack is never used.
fn fetch_package(
    release: &Patch64Release,
    package: &Patch64Package,
    zip: &Patch64PackageZip,
    archive: &Path,
    unpacked: &Path,
    progress: &ProgressReporter,
) -> Result<(), BoundaryError> {
    progress.report(
        Stage::Fetch,
        format!(
            "Downloading the 64-bit patch {} ({} MB).",
            release.label,
            zip.size.div_ceil(1_000_000)
        ),
    );
    let sha = download(&zip.asset_url, archive, zip.size, progress).map_err(|detail| {
        BoundaryError::new(
            "Could not download the 64-bit patch. Check the internet connection and try again, \
             or install 32-bit.",
            format!("download {}: {detail}", zip.asset_url),
        )
    })?;
    if sha != zip.sha256 {
        return Err(BoundaryError::new(
            "The downloaded 64-bit patch is damaged or not the right file, so it was not used. \
             Try again.",
            format!(
                "{}: SHA-256 {sha}, the release names {}",
                zip.asset_url, zip.sha256
            ),
        ));
    }
    progress.report(
        Stage::Fetch,
        format!("Unpacking the 64-bit patch {}.", release.label),
    );
    let staging = unpacked.with_extension("unpacking");
    let folder = unpacked.parent().unwrap_or(unpacked);
    let clear = |old: &Path| {
        remove_folder(old).map_err(|error| cache_unwritable(folder, "remove", old, &error))
    };
    clear(&staging)?;
    patch64_package::unpack(archive, &staging, package, zip).map_err(|detail| {
        let _ = fs::remove_dir_all(&staging);
        BoundaryError::new(
            "The files of the 64-bit patch do not match what the release lists, so it was not \
             used. Try again, or pick another release.",
            format!("{}: {detail}", zip.asset_name),
        )
    })?;
    let marker = staging.join(UNPACKED_MARKER);
    patiently(|| fs::write(&marker, format!("{}\n", zip.sha256)))
        .map_err(|error| cache_unwritable(folder, "write", &marker, &error))?;
    clear(unpacked)?;
    patiently(|| fs::rename(&staging, unpacked))
        .map_err(|error| cache_unwritable(folder, "rename into place", unpacked, &error))
}

/// Extract both packs into a fresh folder beside `packs`, check every file against the
/// installer's list, then put the folder in `packs`' place: a half unpack is never used.
fn unpack(
    installer: &Path,
    folder: &Path,
    packs: &Path,
    lists: &[(String, Vec<(String, String)>)],
    installer_sha: &str,
) -> Result<(), BoundaryError> {
    let failed = |detail: String| {
        BoundaryError::new(
            "The 64-bit patch could not be unpacked. Try again, or install 32-bit.",
            detail,
        )
    };
    let staging = folder.join("packs.unpacking");
    remove_folder(&staging)
        .map_err(|error| cache_unwritable(folder, "remove", &staging, &error))?;
    let mut inno = inno::Inno::open(installer)
        .map_err(|error| failed(format!("open {}: {error}", installer.display())))?;
    let mut files = inno.streaming_files(|entry| {
        entry
            .file()
            .normalized_destination()
            .is_some_and(|destination| pack_path(&destination).is_some())
    });
    while let Some(next) = files.next() {
        let (entry, mut reader) =
            next.map_err(|error| failed(format!("read {}: {error}", installer.display())))?;
        let Some((pack, path)) = entry
            .file()
            .normalized_destination()
            .as_deref()
            .and_then(pack_path)
        else {
            continue;
        };
        let target = staging.join(&pack).join(&path);
        if let Some(parent) = target.parent() {
            patiently(|| fs::create_dir_all(parent))
                .map_err(|error| cache_unwritable(folder, "create", parent, &error))?;
        }
        let mut out = patiently(|| fs::File::create(&target))
            .map_err(|error| cache_unwritable(folder, "create", &target, &error))?;
        io::copy(&mut reader, &mut out)
            .map_err(|error| failed(format!("extract {pack}/{path}: {error}")))?;
        out.sync_all()
            .map_err(|error| cache_unwritable(folder, "flush", &target, &error))?;
    }
    drop(files);
    verify_packs(&staging, lists).map_err(|detail| {
        let _ = fs::remove_dir_all(&staging);
        BoundaryError::new(
            "The files of the 64-bit patch do not match its installer, so it was not used. Try \
             again, or pick another release.",
            detail,
        )
    })?;
    let marker = staging.join(UNPACKED_MARKER);
    fs::write(&marker, format!("{installer_sha}\n"))
        .map_err(|error| cache_unwritable(folder, "write", &marker, &error))?;
    remove_folder(packs).map_err(|error| cache_unwritable(folder, "remove", packs, &error))?;
    patiently(|| fs::rename(&staging, packs))
        .map_err(|error| cache_unwritable(folder, "rename into place", packs, &error))
}

/// `payload/std/VP64/server.exe` (the installer's `{tmp}\payload\std\VP64\server.exe`) → the
/// pack and the path inside it. Anything else, or a path that climbs, is no pack's.
fn pack_path(destination: &str) -> Option<(String, String)> {
    let rest = destination
        .strip_prefix("tmp/")
        .unwrap_or(destination)
        .strip_prefix("payload/")?;
    let (pack, path) = rest.split_once('/')?;
    if !PACKS.iter().any(|(name, _)| *name == pack) || path.split('/').any(leaves_the_folder) {
        return None;
    }
    Some((pack.to_owned(), path.to_owned()))
}

/// Whether a part of a path inside the installer could take the path out of the folder it is
/// unpacked into: empty (a leading `/`), `.` and `..`, and anything with a `:` - on Windows
/// `C:` or `C:name` joined to a folder replaces it.
fn leaves_the_folder(part: &str) -> bool {
    part.is_empty() || part == "." || part == ".." || part.contains(':')
}

/// One unpacked pack, with what its manifest and option set say.
fn read_pack(
    root: &Path,
    forty_three_civs: bool,
    files: Vec<(String, String)>,
) -> Result<Patch64Pack, BoundaryError> {
    let manifest_path = root.join("VP64").join("manifest.json");
    let unusable = |detail: String| {
        BoundaryError::new(
            "A pack of the 64-bit patch has no usable manifest, so it was not used. Pick another \
             release, or 32-bit.",
            detail,
        )
    };
    let manifest = fs::read_to_string(&manifest_path)
        .map_err(|error| unusable(format!("read {}: {error}", manifest_path.display())))?;
    let accepted_dlls = accepted_dlls(&manifest)
        .map_err(|detail| unusable(format!("{}: {detail}", manifest_path.display())))?;
    let release_options = fs::read_to_string(root.join("VP64").join("release-options.txt"))
        .map(|text| parse_release_options(&text))
        .unwrap_or_default();
    Ok(Patch64Pack {
        forty_three_civs,
        root: root.to_path_buf(),
        accepted_dlls,
        files,
        release_options,
        fork_commit: built_commit(&manifest, "fork_commit"),
        tools_commit: built_commit(&manifest, "tools_commit"),
    })
}

/// The manifest's `built.<key>` - `fork_commit`, `tools_commit` - when it is a full commit id.
fn built_commit(manifest: &str, key: &str) -> Option<String> {
    let parsed: serde_json::Value = serde_json::from_str(manifest).ok()?;
    let commit = parsed["built"][key]
        .as_str()?
        .to_ascii_lowercase();
    (commit.len() == 40 && commit.bytes().all(|byte| byte.is_ascii_hexdigit())).then_some(commit)
}

/// The manifest's `x86_dlls[].sha256`, lowercase.
fn accepted_dlls(manifest: &str) -> Result<Vec<String>, String> {
    let parsed: serde_json::Value =
        serde_json::from_str(manifest).map_err(|error| format!("not JSON: {error}"))?;
    if parsed["format"].as_u64() != Some(1) {
        return Err(format!("manifest format {}", parsed["format"]));
    }
    let dlls: Vec<String> = parsed["x86_dlls"]
        .as_array()
        .ok_or_else(|| "no x86_dlls".to_owned())?
        .iter()
        .filter_map(|dll| dll["sha256"].as_str())
        .filter(|sha| is_sha256(sha))
        .map(str::to_ascii_lowercase)
        .collect();
    if dlls.is_empty() {
        return Err("x86_dlls names no DLL".to_owned());
    }
    Ok(dlls)
}

/// `Section<TAB>Key<TAB>Value` lines; `#` starts a comment line.
fn parse_release_options(text: &str) -> Vec<OptionSetting> {
    text.lines()
        .filter_map(|line| {
            let line = line.trim_end_matches('\r');
            if line.trim_start().starts_with('#') {
                return None;
            }
            let mut parts = line.split('\t');
            let (Some(section), Some(key), Some(value), None) =
                (parts.next(), parts.next(), parts.next(), parts.next())
            else {
                return None;
            };
            Some(OptionSetting {
                section: section.trim().to_owned(),
                key: key.trim().to_owned(),
                value: value.trim().parse().ok()?,
            })
        })
        .collect()
}

// ---- the network and the cache ---------------------------------------------------------------

fn agent() -> ureq::Agent {
    ureq::Agent::new_with_config(
        ureq::Agent::config_builder()
            .timeout_connect(Some(CONNECT_TIMEOUT))
            .timeout_recv_response(Some(RESPONSE_TIMEOUT))
            .timeout_recv_body(Some(BODY_TIMEOUT))
            .build(),
    )
}

/// A small text over HTTPS.
fn get_text(url: &str) -> Result<String, String> {
    let mut response = agent()
        .get(url)
        // GitHub's API refuses requests without a User-Agent.
        .header("User-Agent", "civ5vp-installer")
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|error| error.to_string())?;
    response
        .body_mut()
        .read_to_string()
        .map_err(|error| error.to_string())
}

/// Download `url` into `path`, hashing as it arrives; `length` is what GitHub states, 0 when
/// it stated none. Returns the SHA-256, hex.
fn download(
    url: &str,
    path: &Path,
    length: u64,
    progress: &ProgressReporter,
) -> Result<String, String> {
    let mut response = agent()
        .get(url)
        .header("User-Agent", "civ5vp-installer")
        .call()
        .map_err(|error| error.to_string())?;
    let mut body = response.body_mut().as_reader();
    let mut file =
        fs::File::create(path).map_err(|error| format!("create {}: {error}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut received = 0_u64;
    let mut buffer = vec![0_u8; 64 * 1024];
    loop {
        if progress.is_cancelled() {
            return Err(format!("cancelled by the player after {received} bytes"));
        }
        let read = match body.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(format!("after {received} bytes: {error}")),
        };
        received += read as u64;
        if length > 0 && received > length {
            return Err(format!("more than the stated {length} bytes"));
        }
        hasher.update(&buffer[..read]);
        file.write_all(&buffer[..read])
            .map_err(|error| format!("write {}: {error}", path.display()))?;
    }
    if length > 0 && received != length {
        return Err(format!("{received} bytes, expected {length}"));
    }
    file.sync_all()
        .map_err(|error| format!("flush {}: {error}", path.display()))?;
    Ok(hex(&hasher.finalize()))
}

/// The SHA-256 of a kept installer that is still the release's file; `None` means download.
fn verified_copy(path: &Path, release: &Patch64Release) -> Option<String> {
    let length = fs::metadata(path).ok()?.len();
    if release.size > 0 && length != release.size {
        return None;
    }
    let sha = sha256_of_file(path).ok()?;
    match &release.sha256 {
        Some(expected) if !sha.eq_ignore_ascii_case(expected) => None,
        _ => Some(sha),
    }
}

pub(crate) fn sha256_of_file(path: &Path) -> io::Result<String> {
    let mut file = fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; 256 * 1024];
    loop {
        match file.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => hasher.update(&buffer[..read]),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(hex(&hasher.finalize()))
}

fn hex(digest: &[u8]) -> String {
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// `0.1b5h2-5.5`: the folder of one installer in the cache.
fn cache_folder_name(release: &Patch64Release) -> String {
    let vp = release
        .vp_release
        .strip_prefix("Release-")
        .unwrap_or(&release.vp_release);
    let std_only = if release.forty_three_civs {
        ""
    } else {
        "-std-only"
    };
    safe_file_name(&format!("{}{std_only}-{vp}", release.label))
}

/// A file name made only of characters every file system takes.
fn safe_file_name(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// `action` on `path` failed in `folder`, the release's folder in the cache.
fn cache_unwritable(folder: &Path, action: &str, path: &Path, error: &io::Error) -> BoundaryError {
    BoundaryError::new(
        could_not_save(folder, error),
        format!("{action} {}: {error}", path.display()),
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    /// One fetch of the patch at a time: a second waits for the first, and a cancel stops it
    /// while it waits, before it has written anything. Two at once - the options page and an
    /// install - wrote the same `.download` (found 2026-12-05).
    #[test]
    fn a_second_fetch_waits_for_the_first_and_can_be_cancelled_meanwhile() {
        let root = tempfile::tempdir().unwrap();
        let cache = Patch64Cache::with_url_bases(
            root.path().to_path_buf(),
            "http://127.0.0.1:9",
            "http://127.0.0.1:9",
        );
        let release = Patch64Release {
            label: "0.1b6".to_owned(),
            tag: "0.1b6".to_owned(),
            vp_release: "Release-5.5".to_owned(),
            forty_three_civs: true,
            asset_name: "VP64.exe".to_owned(),
            asset_url: "http://127.0.0.1:9/VP64.exe".to_owned(),
            size: 10,
            sha256: None,
            published: String::new(),
            prerelease: false,
            profile: None,
            package: None,
            needs_newer_launcher: false,
        };
        let token = civ5vp_core::CancelToken::new();
        let progress = ProgressReporter::silent().cancellable(token.clone());
        let held = MATERIALIZING.lock().unwrap();
        let waiting = std::thread::spawn(move || cache.materialize(&release, false, &progress));
        std::thread::sleep(Duration::from_millis(300));
        assert!(!waiting.is_finished(), "it waits for the first");
        token.cancel();
        let stopped = waiting.join().unwrap();
        drop(held);
        assert!(stopped.is_err());
        assert!(fs::read_dir(root.path()).unwrap().next().is_none(), "nothing written");
    }

    /// A GitHub on localhost with one release: the answers by path, and how often each was
    /// asked for.
    struct FixtureGitHub {
        base: String,
        asked: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    }

    impl FixtureGitHub {
        fn with(files: impl FnOnce(&str) -> Vec<(String, Vec<u8>)>) -> Self {
            use std::io::{BufRead, BufReader};
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let base = format!("http://{}", listener.local_addr().unwrap());
            let files = files(&base);
            let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
            let log = std::sync::Arc::clone(&asked);
            std::thread::spawn(move || {
                for mut stream in listener.incoming().flatten() {
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let mut request = String::new();
                    reader.read_line(&mut request).unwrap();
                    let mut line = String::new();
                    while reader.read_line(&mut line).unwrap() > 2 {
                        line.clear();
                    }
                    let path = request.split(' ').nth(1).unwrap_or_default().to_owned();
                    log.lock().unwrap().push(path.clone());
                    let found = files.iter().find(|(name, _)| *name == path);
                    let (status, body) = match found {
                        Some((_, body)) => ("200 OK", body.as_slice()),
                        None => ("404 Not Found", &b""[..]),
                    };
                    let _ = write!(
                        stream,
                        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = stream.write_all(body);
                }
            });
            Self { base, asked }
        }

        /// One release holding `package` as its `vp64-package.json`, `zip`, and an installer
        /// where `installer` says so.
        fn of_a_release(package: &serde_json::Value, zip: Vec<u8>, installer: bool) -> Self {
            Self::of_packages(&[("vp64-package.json", package)], zip, installer)
        }

        /// The same with several descriptions, by their names.
        fn of_packages(
            packages: &[(&str, &serde_json::Value)],
            zip: Vec<u8>,
            installer: bool,
        ) -> Self {
            let texts: Vec<(String, String)> = packages
                .iter()
                .map(|(name, package)| ((*name).to_owned(), package.to_string()))
                .collect();
            Self::with(|base| {
                let asset = |name: &str, size: usize, digest: Option<&str>| {
                    serde_json::json!({"name": name, "size": size, "digest": digest,
                        "browser_download_url": format!("{base}/files/{name}")})
                };
                let named = format!("sha256:{}", "a".repeat(64));
                let mut assets = vec![
                    asset("SHA256SUMS.txt", 1, None),
                    asset("VP64-Package-std.zip", zip.len(), None),
                    asset("vp64-cd49e5a20.profdata", 9, Some(&named)),
                ];
                for (name, text) in &texts {
                    let digest = format!("sha256:{}", hex(&Sha256::digest(text.as_bytes())));
                    assets.push(asset(name, text.len(), Some(&digest)));
                }
                if installer {
                    for name in [
                        "VP64-Patch-0.1b10-for-VP5.5.1.exe",
                        "VP64-Patch-0.1b10-std-only-for-VP5.4.8.exe",
                    ] {
                        assets.push(asset(name, 5, Some(&named)));
                    }
                }
                let answer = serde_json::json!([{"tag_name": "0.1b10", "draft": false,
                    "prerelease": false, "published_at": "2026-12-22T00:00:00Z",
                    "assets": assets}]);
                let mut files = vec![
                    (
                        format!("/repos/{PATCH64_REPOSITORY}/releases?per_page=100"),
                        answer.to_string().into_bytes(),
                    ),
                    ("/files/VP64-Package-std.zip".to_owned(), zip),
                ];
                files.extend(
                    texts
                        .iter()
                        .map(|(name, text)| (format!("/files/{name}"), text.clone().into_bytes())),
                );
                files
            })
        }

        fn asked_for(&self, name: &str) -> usize {
            let asked = self.asked.lock().unwrap();
            asked.iter().filter(|path| path.ends_with(name)).count()
        }

        fn cache(&self, root: &Path) -> Patch64Cache {
            Patch64Cache::with_url_bases(root.to_path_buf(), &self.base, &self.base)
        }
    }

    /// A release with a `vp64-package.json` is listed with what the file says, and the zip is
    /// downloaded at the install, once.
    #[test]
    fn a_release_that_describes_itself_installs_from_its_zip() {
        use patch64_package::tests::{DLL, sample, sample_zip};
        for installer in [true, false] {
            let github = FixtureGitHub::of_a_release(&sample(), sample_zip(), installer);
            let root = tempfile::tempdir().unwrap();
            let cache = github.cache(root.path());
            let silent = ProgressReporter::silent();
            let catalog = cache.releases(&silent).unwrap();
            assert_eq!(catalog.releases().len(), if installer { 2 } else { 1 });
            let release = catalog.find("Release-5.5.1", "0.1b10").unwrap();
            let package = release.package.as_ref().unwrap();
            assert!(!release.forty_three_civs, "it has the standard zip only");
            assert_eq!(
                release.profile.as_ref().unwrap().sha256.as_deref(),
                Some(DLL),
                "the profile's checksum is the file's"
            );
            if installer {
                let other = catalog.find("Release-5.4.8", "0.1b10").unwrap();
                assert!(other.package.is_none(), "the file is not about this one");
            }
            // GitHub names the checksums of the installers here, so the release's file is not asked.
            assert_eq!(github.asked_for("SHA256SUMS.txt"), 0);
            assert_eq!(github.asked_for(".zip"), 0, "looking downloads nothing more");

            let payload = cache.materialize(release, false, &silent).unwrap();
            assert_eq!(payload.packs.len(), 1);
            let pack = &payload.packs[0];
            assert_eq!(pack.accepted_dlls, [DLL]);
            assert_eq!(fs::read(pack.root.join("vp64helper.exe")).unwrap(), b"helper");
            assert_eq!(payload.options, package.options);
            assert_eq!(payload.exe_builds, package.exe_builds);
            let changes = payload.changes_root.as_ref().unwrap();
            assert!(changes.join(&package.file_changes[0].from).is_file());
            assert!(cache.materialize(release, true, &silent).is_err());

            // Again, from what is here; and a damaged file is fetched anew.
            assert_eq!(cache.materialize(release, false, &silent).unwrap(), payload);
            assert_eq!(cache.releases(&silent).unwrap(), catalog);
            assert_eq!(github.asked_for(".zip"), 1);
            assert_eq!(github.asked_for("vp64-package.json"), 1);
            fs::write(pack.root.join("vp64helper.exe"), "damaged").unwrap();
            assert_eq!(cache.materialize(release, false, &silent).unwrap(), payload);
            assert_eq!(fs::read(pack.root.join("vp64helper.exe")).unwrap(), b"helper");
        }
    }

    #[test]
    fn a_zip_with_another_checksum_is_not_used() {
        use patch64_package::tests::{sample, sample_zip};
        let mut zip = sample_zip();
        let last = zip.len() - 1;
        zip[last] ^= 1;
        let github = FixtureGitHub::of_a_release(&sample(), zip, false);
        let root = tempfile::tempdir().unwrap();
        let cache = github.cache(root.path());
        let catalog = cache.releases(&ProgressReporter::silent()).unwrap();
        let release = &catalog.releases()[0];
        let refused = cache
            .materialize(release, false, &ProgressReporter::silent())
            .unwrap_err();
        assert!(refused.message().contains("damaged"), "{}", refused.message());
        let folder = root.path().join(cache_folder_name(release));
        assert!(fs::read_dir(folder).unwrap().next().is_none(), "nothing is kept");
    }

    /// A file that cannot be read leaves the release's installer as it was listed before there
    /// was such a file; one for a newer launcher does not.
    #[test]
    fn an_unreadable_package_file_leaves_the_installer() {
        use patch64_package::tests::sample;
        let mut broken = sample();
        broken["packages"] = serde_json::json!([]);
        let mut newer = sample();
        newer["needs_reader"] = serde_json::json!(2);
        // Another shape altogether, but one that says its installer serves an older launcher.
        let mut served = serde_json::json!({"format": 9, "older_readers": "installer"});
        served["release"] = newer["release"].clone();
        let mut otherwise = newer.clone();
        otherwise["older_readers"] = serde_json::json!("ask");
        let cases = [(broken, false), (newer, true), (served, false), (otherwise, true)];
        for (json, needs_newer) in cases {
            let github = FixtureGitHub::of_a_release(&json, Vec::new(), true);
            let root = tempfile::tempdir().unwrap();
            let catalog = github
                .cache(root.path())
                .releases(&ProgressReporter::silent())
                .unwrap();
            let release = catalog.find("Release-5.5.1", "0.1b10").unwrap();
            assert!(release.package.is_none());
            assert_eq!(release.needs_newer_launcher, needs_newer);
            assert_eq!(release.asset_name, "VP64-Patch-0.1b10-for-VP5.5.1.exe");
            let other = catalog.find("Release-5.4.8", "0.1b10").unwrap();
            assert!(!other.needs_newer_launcher);
        }
    }

    /// The installer that is left is checked as it was before there was such a file: where GitHub
    /// gives no digest of it or of the profile, by the release's checksums file.
    #[test]
    fn an_installer_left_by_an_unreadable_package_file_keeps_its_checksum() {
        const INSTALLER: &str = "VP64-Patch-0.1b10-for-VP5.5.1.exe";
        const PROFILE: &str = "vp64-cd49e5a20.profdata";
        let (installer, profile) = ("b".repeat(64), "c".repeat(64));
        let digest = Some(format!("sha256:{installer}"));
        for installers_digest in [None, digest] {
            let github = FixtureGitHub::with(|base| {
                let asset = |name: &str, digest: Option<&String>| {
                    serde_json::json!({"name": name, "size": 5, "digest": digest,
                        "browser_download_url": format!("{base}/files/{name}")})
                };
                let answer = serde_json::json!([{"tag_name": "0.1b10", "draft": false,
                    "prerelease": false, "published_at": "2026-12-22T00:00:00Z",
                    "assets": [asset("SHA256SUMS.txt", None), asset("vp64-package.json", None),
                        asset(PROFILE, None), asset(INSTALLER, installers_digest.as_ref())]}]);
                let sums = format!("{installer}  {INSTALLER}\n{profile}  {PROFILE}\n");
                vec![
                    (
                        format!("/repos/{PATCH64_REPOSITORY}/releases?per_page=100"),
                        answer.to_string().into_bytes(),
                    ),
                    ("/files/SHA256SUMS.txt".to_owned(), sums.into_bytes()),
                    ("/files/vp64-package.json".to_owned(), b"not JSON".to_vec()),
                ]
            });
            let root = tempfile::tempdir().unwrap();
            let catalog = github
                .cache(root.path())
                .releases(&ProgressReporter::silent())
                .unwrap();
            let release = catalog.find("Release-5.5.1", "0.1b10").unwrap();
            assert!(release.package.is_none());
            assert_eq!(release.sha256.as_ref(), Some(&installer));
            assert_eq!(release.profile.as_ref().unwrap().sha256.as_ref(), Some(&profile));
            assert_eq!(github.asked_for("SHA256SUMS.txt"), 1);
        }
    }

    /// A release for two Vox Populi versions has a file for each; two about the same one are both
    /// left alone, and the installers stay as they are listed.
    #[test]
    fn a_release_for_two_versions_has_a_file_for_each() {
        use patch64_package::tests::sample;
        let newest = sample();
        let mut older = sample();
        older["release"]["vp_release"] = serde_json::json!("Release-5.4.8");
        older["presets"] = serde_json::json!([]);
        for (second, described) in [(&older, true), (&newest, false)] {
            let packages = [
                ("vp64-package.json", &newest),
                ("vp64-package-second.json", second),
            ];
            let github = FixtureGitHub::of_packages(&packages, Vec::new(), true);
            let root = tempfile::tempdir().unwrap();
            let catalog = github
                .cache(root.path())
                .releases(&ProgressReporter::silent())
                .unwrap();
            assert_eq!(catalog.releases().len(), 2);
            for (vp, presets) in [("Release-5.5.1", 2), ("Release-5.4.8", 0)] {
                let release = catalog.find(vp, "0.1b10").unwrap();
                assert!(!release.needs_newer_launcher);
                assert_eq!(
                    release.package.as_ref().map(|package| package.presets.len()),
                    described.then_some(presets),
                    "{vp}"
                );
            }
        }
    }

    /// "Take my installer" said by a release that has none is no way in: it asks for the update.
    #[test]
    fn a_newer_release_without_an_installer_asks_for_the_update_whatever_it_says() {
        use patch64_package::tests::sample;
        let mut json = sample();
        json["needs_reader"] = serde_json::json!(2);
        json["older_readers"] = serde_json::json!("installer");
        let github = FixtureGitHub::of_a_release(&json, Vec::new(), false);
        let root = tempfile::tempdir().unwrap();
        let catalog = github
            .cache(root.path())
            .releases(&ProgressReporter::silent())
            .unwrap();
        assert!(catalog.find("Release-5.5.1", "0.1b10").unwrap().needs_newer_launcher);
    }

    /// PascalScript bytes holding `texts` as unicode constants of type `tag`, with noise
    /// between them as compiled code has.
    fn bytecode(tag: u32, texts: &[&str]) -> Vec<u8> {
        let mut code = b"IFPS\x17\x00\x00\x00".to_vec();
        for (at, text) in texts.iter().enumerate() {
            code.extend_from_slice(&[0x60, 0x01, at as u8, 0x00]);
            code.extend_from_slice(&tag.to_le_bytes());
            let units: Vec<u16> = text.encode_utf16().collect();
            code.extend_from_slice(&(units.len() as u32).to_le_bytes());
            for unit in units {
                code.extend_from_slice(&unit.to_le_bytes());
            }
        }
        code
    }

    #[test]
    fn the_literal_scanner_finds_short_and_long_texts_in_order() {
        let texts = [
            "std|VP64\\server.exe|3f53537cc636829591a8ffe16c87e7f7c2f75c0ba7e25d3bab515e5eb94943a2",
            "O|1|0",
            "S|Renderer",
            "a help text\r\nwith two lines, and ünïcode",
            "x",
        ];
        assert_eq!(string_literals(&bytecode(0x14, &texts)), texts);
        assert_eq!(string_literals(&bytecode(0x2b, &texts)), texts);
    }

    #[test]
    fn windows_1252_gives_every_byte_back() {
        let bytes: Vec<u8> = (0..=255).collect();
        let (decoded, _, _) = encoding_rs::WINDOWS_1252.decode(&bytes);
        let back: Vec<u8> = decoded.chars().map(windows_1252_byte).collect();
        assert_eq!(back, bytes);
    }

    #[test]
    fn asset_names_give_the_label_the_vox_populi_version_and_the_packs() {
        assert_eq!(
            parse_asset_name("VP64-Patch-0.1b5h2-for-VP5.5.exe"),
            Some(("0.1b5h2".to_owned(), "5.5".to_owned(), false))
        );
        assert_eq!(
            parse_asset_name("VP64-Patch-0.1b5-std-only-for-VP5.4.8.exe"),
            Some(("0.1b5".to_owned(), "5.4.8".to_owned(), true))
        );
        assert_eq!(parse_asset_name("SHA256SUMS.txt"), None);
        assert_eq!(parse_asset_name("VP64-Patch-0.1-for-VP.exe"), None);
    }

    /// Offline, the releases are GitHub's answers seen last time, the checksums too - so the
    /// patch downloaded already installs without GitHub (owner, 2026-12-07). Never looked up:
    /// the failure, as before.
    #[test]
    fn offline_the_releases_are_the_ones_seen_last_time() {
        let root = tempfile::tempdir().unwrap();
        let offline = Patch64Cache::with_url_bases(
            root.path().to_path_buf(),
            "http://127.0.0.1:9",
            "http://127.0.0.1:9",
        );
        assert!(offline.releases(&ProgressReporter::silent()).is_err());

        // As an earlier lookup left them.
        let kept = root.path().join(LOOKUPS_FOLDER);
        fs::create_dir_all(&kept).unwrap();
        let url = format!("http://127.0.0.1:9/repos/{PATCH64_REPOSITORY}/releases?per_page=100");
        let body = r#"[{"tag_name":"0.1b7","draft":false,"prerelease":false,
            "published_at":"2026-12-01T00:00:00Z","assets":[
             {"name":"SHA256SUMS.txt","browser_download_url":"https://x/sums","size":99},
             {"name":"VP64-Patch-0.1b7-for-VP5.5.exe","browser_download_url":"https://x/a.exe",
              "size":5}]}]"#;
        fs::write(kept.join(lookup_file_name(&url)), body).unwrap();
        let sha = "a".repeat(64);
        fs::write(
            kept.join(lookup_file_name("https://x/sums")),
            format!("{sha}  VP64-Patch-0.1b7-for-VP5.5.exe\n"),
        )
        .unwrap();

        let catalog = offline.releases(&ProgressReporter::silent()).unwrap();
        let releases = catalog.releases();
        assert_eq!(releases.len(), 1);
        assert_eq!(releases[0].label, "0.1b7");
        assert_eq!(releases[0].sha256.as_deref(), Some(sha.as_str()));
    }

    #[test]
    fn a_releases_answer_lists_every_installer_skipping_drafts() {
        let body = r#"[
          {"tag_name":"0.1b5h2","draft":false,"prerelease":false,"published_at":"2026-11-29T06:35:59Z",
           "assets":[
             {"name":"SHA256SUMS.txt","browser_download_url":"https://x/sums","size":99},
             {"name":"VP64-Patch-0.1b5h2-for-VP5.5.exe","browser_download_url":"https://x/a.exe","size":19624629,
              "digest":"sha256:366EDEC2818B2B21E60232F9F13415C7A90641415356E3255491EE20073A1AEE"}]},
          {"tag_name":"VP64-0.1b5","draft":false,"prerelease":true,"published_at":"2026-11-28T01:54:37Z",
           "assets":[
             {"name":"VP64-Patch-0.1b5-for-VP5.5.exe","browser_download_url":"https://x/b.exe","size":5},
             {"name":"VP64-Patch-0.1b5-std-only-for-VP5.4.8.exe","browser_download_url":"https://x/c.exe","size":6}]},
          {"tag_name":"draft","draft":true,"published_at":"2026-11-30T00:00:00Z",
           "assets":[{"name":"VP64-Patch-9-for-VP9.exe","browser_download_url":"https://x/d.exe","size":1}]}
        ]"#;
        let listed = parse_releases(body).unwrap();
        assert_eq!(listed.len(), 3);
        let newest = &listed[0];
        assert_eq!(newest.release.label, "0.1b5h2");
        assert_eq!(newest.release.vp_release, "Release-5.5");
        assert!(newest.release.forty_three_civs);
        assert_eq!(
            newest.release.sha256.as_deref(),
            Some("366edec2818b2b21e60232f9f13415c7a90641415356e3255491ee20073a1aee")
        );
        assert_eq!(newest.sums_url.as_deref(), Some("https://x/sums"));
        assert_eq!(listed[2].release.vp_release, "Release-5.4.8");
        assert!(!listed[2].release.forty_three_civs);
        assert!(listed[2].release.prerelease);
        assert_eq!(listed[2].sums_url, None);
    }

    /// A release's `vp64-<commit>.profdata` is every one of its installers' profile; a release
    /// without one has none.
    #[test]
    fn a_releases_profile_is_listed_with_its_installers() {
        let body = r#"[
          {"tag_name":"0.1b5h3","draft":false,"prerelease":false,"published_at":"2026-11-30T03:33:58Z",
           "assets":[
             {"name":"SHA256SUMS.txt","browser_download_url":"https://x/sums","size":189},
             {"name":"vp64-79e4e8100.profdata","browser_download_url":"https://x/p","size":11242832},
             {"name":"VP64-Patch-0.1b5h3-for-VP5.5.exe","browser_download_url":"https://x/a.exe","size":7}]},
          {"tag_name":"0.1b5h1","draft":false,"prerelease":false,"published_at":"2026-11-28T19:47:02Z",
           "assets":[
             {"name":"notes.profdata","browser_download_url":"https://x/n","size":1},
             {"name":"VP64-Patch-0.1b5h1-for-VP5.5.exe","browser_download_url":"https://x/b.exe","size":5}]}
        ]"#;
        let listed = parse_releases(body).unwrap();
        let profile = listed[0].release.profile.as_ref().unwrap();
        assert_eq!(profile.asset_name, "vp64-79e4e8100.profdata");
        assert_eq!(profile.asset_url, "https://x/p");
        assert_eq!(profile.size, 11_242_832);
        assert_eq!(profile.commit(), Some("79e4e8100"));
        // No checksum yet - the release's SHA256SUMS.txt brings it - so not yet one to use.
        assert!(!profile.is_for("79e4e810066d7a0c12007f0427eb7b93e28e54f0"));
        let mut vouched = profile.clone();
        vouched.sha256 =
            Some("8fe13cfb6407a12f9c4bf51be79cc39965e76cb8d75435b87cd8d5918d86d0ca".to_owned());
        assert!(vouched.is_for("79e4e810066d7a0c12007f0427eb7b93e28e54f0"));
        assert!(
            !vouched.is_for("8459e414dd4d3c166ec89d16a27f299a910958c0"),
            "another source's profile"
        );
        assert_eq!(listed[1].release.profile, None);
    }

    #[test]
    fn sha256_sums_lines_are_read() {
        let sums = parse_sha256_sums(
            "366edec2818b2b21e60232f9f13415c7a90641415356e3255491ee20073a1aee  VP64-Patch-0.1b5h2-for-VP5.5.exe\n\
             not a line\n",
        );
        assert_eq!(
            sums,
            [(
                "366edec2818b2b21e60232f9f13415c7a90641415356e3255491ee20073a1aee".to_owned(),
                "VP64-Patch-0.1b5h2-for-VP5.5.exe".to_owned()
            )]
        );
    }

    #[test]
    fn the_payload_lists_take_only_the_two_packs_lines() {
        let sha = "f80d7590729a2248f461b9c0aee3dbbc42019cd04cdda8ccc280ea67d63b411e";
        let literals: Vec<String> = [
            format!("std|vpproxy.ini|{sha}"),
            format!("m43|VP64\\server.exe|{sha}"),
            format!("{sha}|Release-5.5|22|https://example"),
            format!("std|..\\evil|{sha}"),
            format!("other|x|{sha}"),
        ]
        .into();
        let lists = payload_file_lists(&literals);
        assert_eq!(
            lists,
            [
                (
                    "std".to_owned(),
                    vec![("vpproxy.ini".to_owned(), sha.to_owned())]
                ),
                (
                    "m43".to_owned(),
                    vec![("VP64/server.exe".to_owned(), sha.to_owned())]
                ),
            ]
        );
    }

    #[test]
    fn the_runtime_minimum_is_the_version_the_refusal_names() {
        let literals = [
            "14.43.34808 (test mode)".to_owned(),
            "The patch needs the Microsoft Visual C++ 2015-2022 x64 runtime, version 14.43.34808 or later".to_owned(),
        ];
        assert_eq!(runtime_minimum(&literals).as_deref(), Some("14.43.34808"));
        assert_eq!(runtime_minimum(&literals[..1]), None);
    }

    fn options_literals() -> Vec<String> {
        [
            "Renderer|BakedTileCameraRadius|-1|-1|128|R|-1|0|-1|How much of the map's terrain stays baked",
            "How much is baked.\r\n  -1 = all (default).",
            "Renderer|ServerRenderer|0|0|1|B|1|1|-1|Server draws the map's terrain",
            "Whether the server draws.",
            "Renderer|ServerUnits|0|0|1|B|1|0|1|Server draws the units",
            "Whether the server draws units.",
            "Shell|WindowTitlePrefix|1|0|1|T|1|0|-1|Show [VP64] in the window title|[VP64] ",
            "Text put in front of the title.",
            "0|-1|-1|-1 = all (default)",
            "0|0|128|0 to 128 = rings",
            "S|Renderer",
            "O|1|0",
            "O|1|1",
            "O|2|2",
            "S|Shell",
            "O|1|3",
            "P64: ",
        ]
        .iter()
        .map(|text| (*text).to_owned())
        .collect()
    }

    #[test]
    fn the_options_tree_is_read_from_the_page_data() {
        let groups = option_groups(&options_literals()).unwrap();
        assert_eq!(groups.len(), 2);
        let renderer = &groups[0];
        assert_eq!(renderer.section, "Renderer");
        let keys: Vec<&str> = renderer.options.iter().map(|o| o.key.as_str()).collect();
        assert_eq!(
            keys,
            ["BakedTileCameraRadius", "ServerRenderer", "ServerUnits"]
        );
        let baked = &renderer.options[0];
        assert_eq!(baked.default, -1);
        assert_eq!(baked.help, "How much is baked.\n  -1 = all (default).");
        let Patch64OptionKind::Choice(choices) = &baked.kind else {
            panic!("{:?}", baked.kind)
        };
        assert_eq!(choices.len(), 2);
        assert_eq!((choices[1].low, choices[1].high), (0, 128));
        assert!(renderer.options[1].locked);
        assert_eq!(renderer.options[2].needs.as_deref(), Some("ServerRenderer"));
        assert_eq!(renderer.options[2].depth, 2);
        assert_eq!(
            groups[1].options[0].kind,
            Patch64OptionKind::Text {
                on_text: "[VP64] ".to_owned()
            }
        );
    }

    #[test]
    fn an_inconsistent_page_gives_no_tree() {
        let mut literals = options_literals();
        literals.retain(|text| text != "O|1|3");
        assert!(option_groups(&literals).is_err(), "an option on no section");
        let mut literals = options_literals();
        literals.retain(|text| !text.starts_with("0|"));
        assert!(option_groups(&literals).is_err(), "a choice without values");
    }

    #[test]
    fn the_exe_builds_and_which_are_ready_are_read_from_the_header() {
        let header = r#"
#define VPEXE_KNOWN_BUILDS(B) \
	B(0, "4390913",  0x546CD0A8u, 0x06519000u, "Steam build 4390913 (2014-11-19 EXE, with CEG)") \
	B(1, "26577625", 0x6AF3837Du, 0x063A2000u, "Steam build 26577625 (Firaxis' 2026-11-19 update, no CEG)")
inline bool VpExeBuildProductReady(int id)
{
	return id == kVpExeBuild26577625;
}
"#;
        let builds = parse_exe_builds(header);
        assert_eq!(builds.len(), 2);
        assert_eq!(builds[1].steam_build, "26577625");
        assert_eq!(builds[1].time_date_stamp, 0x6AF3_837D);
        assert_eq!(builds[1].size_of_image, 0x063A_2000);
        assert!(builds[1].ready);
        assert!(!builds[0].ready);
    }

    #[test]
    fn a_manifest_names_the_dlls_its_pack_is_for() {
        let manifest = r#"{"format":1,"x86_dlls":[{"sha256":"FD2FC01F337DF5F0F3B0AD839E6CF270D229CB1A3062A7BD22370216052715E7","origin":"x"}]}"#;
        assert_eq!(
            accepted_dlls(manifest).unwrap(),
            ["fd2fc01f337df5f0f3b0ad839e6cf270d229cb1a3062a7bd22370216052715e7"]
        );
        assert!(accepted_dlls(r#"{"format":2,"x86_dlls":[]}"#).is_err());
    }

    #[test]
    fn the_release_option_set_is_read() {
        let set = parse_release_options(
            "# The option set of this release\nPerformance\tAiDrainUnordered\t1\r\nRenderer\tServerArc\t0\n",
        );
        assert_eq!(set.len(), 2);
        assert_eq!(set[0].key, "AiDrainUnordered");
        assert_eq!(set[1].value, 0);
    }

    #[test]
    fn only_paths_inside_a_pack_are_extracted() {
        assert_eq!(
            pack_path("tmp/payload/std/VP64/server.exe"),
            Some(("std".to_owned(), "VP64/server.exe".to_owned()))
        );
        assert_eq!(
            pack_path("payload/m43/vpproxy.ini").map(|p| p.0),
            Some("m43".to_owned())
        );
        assert_eq!(pack_path("payload/std/../x"), None);
        assert_eq!(pack_path("payload/std/C:/Users/x/a.exe"), None);
        assert_eq!(pack_path("payload/std/VP64/C:a.exe"), None);
        assert_eq!(pack_path("app/readme.txt"), None);
    }
}
