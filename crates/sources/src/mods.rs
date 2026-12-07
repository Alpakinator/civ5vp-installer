//! The mods of the catalogue (ADR-0028), downloaded from where their authors keep them and
//! unpacked in the App Data Store.
//!
//! An author keeps a mod in a Dropbox folder, and Dropbox hands a folder over as a zip made
//! on the way out: the mod's files, or the one archive the author put in the folder - a .7z
//! for the big ones - with the mod in it. Either way what comes out is a folder with one
//! `.modinfo`, and that folder is what this hands back. Whether it is the mod the catalogue
//! names is the Core's to say; here it is only made sure that nothing is written outside the
//! folder it is unpacked into, and that it stops when told to.

use std::fs;
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};

use civ5vp_core::{BoundaryError, CatalogueMod, FetchedMod, ProgressReporter, Stage};

use crate::zip;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
const RESPONSE_TIMEOUT: Duration = Duration::from_secs(60);
/// A mod with its art is a hundred megabytes and more; a slow line is given the time.
const BODY_TIMEOUT: Duration = Duration::from_secs(3600);
/// How often a download says how far it is.
const SAID_EVERY: Duration = Duration::from_secs(1);
/// More than any mod is: a link that comes to hold something else is stopped here.
const LARGEST_DOWNLOAD: u64 = 2 * 1024 * 1024 * 1024;
const LARGEST_UNPACKED: u64 = 4 * 1024 * 1024 * 1024;
const MOST_FILES: usize = 100_000;
/// More than any repository's list of tags is.
const LARGEST_TAG_LIST: u64 = 8 * 1024 * 1024;

/// Where the catalogue's mods are downloaded to and unpacked: a folder a mod, emptied at
/// each download.
pub struct ModsCache {
    root: PathBuf,
}

/// What stopped a download, before it is said to the player.
#[derive(Debug)]
enum Stopped {
    Cancelled,
    /// The download itself: the network, or what was sent.
    Download(String),
    /// What was downloaded is not something this unpacks into a mod.
    NotAMod(String),
    /// The disk.
    Disk(String),
}

impl ModsCache {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    /// What marks the version of `listed` its author has now, asked without downloading it:
    /// `None` where the place it is kept gives nothing that can be relied on, or cannot be
    /// reached.
    pub(crate) fn mark(&self, listed: &CatalogueMod) -> Option<String> {
        settle(listed.download.trim()).ok()?.mark
    }

    /// The newest version of `listed`, downloaded and unpacked: the folder holding its
    /// `.modinfo`, and what marked that version where it was downloaded from.
    pub(crate) fn fetch(
        &self,
        listed: &CatalogueMod,
        progress: &ProgressReporter,
    ) -> Result<FetchedMod, BoundaryError> {
        self.fetch_from(listed, progress).map_err(|stopped| {
            let name = &listed.name;
            match stopped {
                Stopped::Cancelled => BoundaryError::new(
                    "The download was cancelled. The MODS folder is unchanged.",
                    format!("mods: {} cancelled by the player", listed.key),
                ),
                Stopped::Download(detail) => BoundaryError::new(
                    format!(
                        "Could not download {name}. Nothing was changed. Check the internet \
                         connection and try again."
                    ),
                    format!("mods: {} from {}: {detail}", listed.key, listed.download),
                ),
                Stopped::NotAMod(detail) => BoundaryError::new(
                    format!(
                        "The download for {name} is not a mod the installer can unpack. Nothing \
                         was changed. Its author may have moved it."
                    ),
                    format!("mods: {} from {}: {detail}", listed.key, listed.download),
                ),
                Stopped::Disk(detail) => BoundaryError::new(
                    format!(
                        "{name} was downloaded but could not be unpacked. Nothing was changed. \
                         Check there is free disk space, then try again."
                    ),
                    format!("mods: {}: {detail}", listed.key),
                ),
            }
        })
    }

    fn fetch_from(
        &self,
        listed: &CatalogueMod,
        progress: &ProgressReporter,
    ) -> Result<FetchedMod, Stopped> {
        // The mark first, the files after: an author who puts out a version between the two
        // leaves a mark that is older than the files, and the next look says "update" once
        // too often - never once too seldom.
        let Settled { url, mark } = settle(listed.download.trim())?;
        let url = url.as_str();
        let folder = self.root.join(safe_name(&listed.key));
        let disk = |action: &str, path: &Path, error: io::Error| {
            Stopped::Disk(format!("{action} {}: {error}", path.display()))
        };
        match fs::remove_dir_all(&folder) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                return Err(disk("empty", &folder, error));
            }
            _ => {}
        }
        fs::create_dir_all(&folder).map_err(|error| disk("create", &folder, error))?;

        let downloaded = folder.join("download");
        download(url, &downloaded, &listed.name, progress)?;
        progress.report(Stage::Fetch, format!("Unpacking {}.", listed.name));
        let mut unpacked = folder.join("unpacked");
        unpack(&downloaded, &unpacked, progress)?;
        let _ = fs::remove_file(&downloaded);
        // The folder may hold one archive and nothing else: the mod is in that.
        if let Some(inner) = only_archive_in(&unpacked) {
            let within = folder.join("unpacked-inner");
            unpack(&inner, &within, progress)?;
            let _ = fs::remove_dir_all(&unpacked);
            unpacked = within;
        }
        Ok(FetchedMod {
            root: mod_root(&unpacked)?,
            mark,
        })
    }
}

/// Where a mod is downloaded from, settled, and what marks the version there.
struct Settled {
    url: String,
    mark: Option<String>,
}

fn agent() -> ureq::Agent {
    ureq::Agent::new_with_config(
        ureq::Agent::config_builder()
            .timeout_connect(Some(CONNECT_TIMEOUT))
            .timeout_recv_response(Some(RESPONSE_TIMEOUT))
            .timeout_recv_body(Some(BODY_TIMEOUT))
            .build(),
    )
}

/// The headers of `url`, asked for without its body: where the redirects ended, and the
/// `ETag` there.
fn headers_of(url: &str) -> Result<(String, Option<String>), String> {
    use ureq::ResponseExt as _;
    let response = agent()
        .head(url)
        .header("User-Agent", "civ5vp-installer")
        .call()
        .map_err(|error| error.to_string())?;
    let etag = response
        .headers()
        .get("etag")
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    Ok((response.get_uri().to_string(), etag))
}

/// `https://github.com/<owner>/<repository>` and nothing after it: a mod kept as a
/// repository, not one file of one.
fn github_repository(url: &str) -> Option<&str> {
    let repository = url.trim_end_matches('/');
    let repository = repository.strip_suffix(".git").unwrap_or(repository);
    let path = repository.strip_prefix("https://github.com/")?;
    let mut parts = path.split('/');
    let whole = parts.next().is_some_and(|owner| !owner.is_empty())
        && parts.next().is_some_and(|name| !name.is_empty())
        && parts.next().is_none();
    (whole && !path.contains(['?', '#'])).then_some(repository)
}

/// The tag of a repository's latest release, read off where `releases/latest` led: GitHub
/// sends that to `releases/tag/<tag>`, and to the list of releases when there is none.
fn release_tag(led_to: &str) -> Option<&str> {
    let (_, tag) = led_to.split_once("/releases/tag/")?;
    let tag = tag.split(['?', '#']).next().unwrap_or(tag);
    (!tag.is_empty()).then_some(tag)
}

/// The tags of a repository, as git itself lists them: asked of the repository over the
/// protocol a `git clone` speaks, which no limit of GitHub's API counts.
fn tags_of(repository: &str) -> Result<Vec<String>, String> {
    let mut response = agent()
        .get(&format!("{repository}.git/info/refs?service=git-upload-pack"))
        .header("User-Agent", "git/2.0 (civ5vp-installer)")
        .call()
        .map_err(|error| error.to_string())?;
    let mut listed = Vec::new();
    response
        .body_mut()
        .as_reader()
        .take(LARGEST_TAG_LIST)
        .read_to_end(&mut listed)
        .map_err(|error| error.to_string())?;
    Ok(tags_in(&listed))
}

/// The tag names in git's list of a repository's refs: `<commit> refs/tags/<name>` a line,
/// and `<name>^{}` again for a tag that is an object of its own, which is the same tag.
fn tags_in(listed: &[u8]) -> Vec<String> {
    let mut tags: Vec<String> = String::from_utf8_lossy(listed)
        .lines()
        .filter_map(|line| line.split_once(" refs/tags/"))
        .map(|(_, name)| name.split('\0').next().unwrap_or(name).trim())
        .map(|name| name.strip_suffix("^{}").unwrap_or(name).to_owned())
        .filter(|name| !name.is_empty())
        .collect();
    tags.sort();
    tags.dedup();
    tags
}

/// A tag's name as a version: the numbers it begins with, after whatever letters stand before
/// them - `v1.10.2`, `Release-5.5`, `17` - and what follows them. `None` for a name with no
/// number in it, which says nothing of which came later.
fn version_of(tag: &str) -> Option<(Vec<u64>, &str)> {
    let from = tag.find(|c: char| c.is_ascii_digit())?;
    let rest = &tag[from..];
    let end = rest
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(rest.len());
    let numbers: Vec<u64> = rest[..end]
        .split('.')
        .filter_map(|number| number.parse().ok())
        .collect();
    (!numbers.is_empty()).then_some((numbers, &rest[end..]))
}

/// The newest of `tags`: the highest version in a name, number by number. Of two with the
/// same numbers the one with nothing after them is the newer - `2.0` comes after `2.0-beta`.
/// Tags without a number are not versions and are passed over.
fn newest_tag(tags: &[String]) -> Option<&str> {
    tags.iter()
        .filter_map(|tag| Some((version_of(tag)?, tag.as_str())))
        .max_by(|((numbers, after), _), ((other_numbers, other_after), _)| {
            numbers
                .cmp(other_numbers)
                .then_with(|| other_after.is_empty().cmp(&after.is_empty()).reverse())
                .then_with(|| after.cmp(other_after))
        })
        .map(|(_, tag)| tag)
}

/// A tag's name as it stands in an address.
fn in_an_address(tag: &str) -> String {
    tag.replace('%', "%25")
        .replace('#', "%23")
        .replace('?', "%3F")
        .replace(' ', "%20")
}

/// The address `listed` is downloaded from now, and the mark of what is there.
///
/// A GitHub repository (owner, 2026-12-01), in this order and no other: its latest release,
/// as GitHub names it, when it has released anything; else its newest tag, by the version in
/// the tags' names, when it has tagged anything; and only a repository that has done neither
/// is taken at the head of its default branch. Each is the repository as it was there. What
/// cannot be found out - the tags not listed - stops the download: the head is never taken
/// in place of an answer. A Dropbox link is made a download. Anything else is taken as it is.
///
/// The mark is the `ETag` the place gives with the file, beside where the redirects ended:
/// GitHub's changes when the files do, and with a release's tag. A place that gives none -
/// Dropbox - has no mark, and nothing is made up for it: the length of a zip stays the same
/// when one number in a file changes.
fn settle(listed: &str) -> Result<Settled, Stopped> {
    let mut url = as_download(listed);
    if let Some(repository) = github_repository(listed) {
        let (led_to, _) = headers_of(&format!("{repository}/releases/latest"))
            .map_err(|detail| Stopped::Download(format!("{repository}/releases/latest: {detail}")))?;
        url = match release_tag(&led_to) {
            Some(tag) => format!("{repository}/archive/refs/tags/{tag}.zip"),
            None => {
                let tags = tags_of(repository)
                    .map_err(|detail| Stopped::Download(format!("{repository}: its tags: {detail}")))?;
                match newest_tag(&tags) {
                    Some(tag) => {
                        format!("{repository}/archive/refs/tags/{}.zip", in_an_address(tag))
                    }
                    None => format!("{repository}/archive/HEAD.zip"),
                }
            }
        };
    }
    // Loopback is the tests' own server; anything else is HTTPS or nothing.
    if !(url.starts_with("https://") || url.starts_with("http://127.0.0.1:")) {
        return Err(Stopped::Download("not an HTTPS address".to_owned()));
    }
    let mark = headers_of(&url)
        .ok()
        .and_then(|(led_to, etag)| Some(format!("{led_to} {}", etag?)));
    Ok(Settled { url, mark })
}

/// A Dropbox link as it is copied from the browser shows a page (`dl=0`); the same link
/// with `dl=1` is the download. Any other address is taken as it is.
fn as_download(url: &str) -> String {
    let dropbox = url.starts_with("https://www.dropbox.com/") || url.starts_with("https://dropbox.com/");
    if !dropbox || url.contains("dl=1") {
        return url.to_owned();
    }
    if url.contains("dl=0") {
        url.replace("dl=0", "dl=1")
    } else if url.contains('?') {
        format!("{url}&dl=1")
    } else {
        format!("{url}?dl=1")
    }
}

/// A file or folder name made of `key`'s letters, digits, `-` and `_` only.
fn safe_name(key: &str) -> String {
    let name: String = key
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || character == '-' || character == '_' {
                character
            } else {
                '_'
            }
        })
        .collect();
    if name.is_empty() { "mod".to_owned() } else { name }
}

fn megabytes(bytes: u64) -> String {
    format!("{} MB", bytes / (1024 * 1024))
}

fn download(
    url: &str,
    path: &Path,
    name: &str,
    progress: &ProgressReporter,
) -> Result<(), Stopped> {
    progress.report(Stage::Fetch, format!("Downloading {name}."));
    let mut response = agent()
        .get(url)
        .header("User-Agent", "civ5vp-installer")
        .call()
        .map_err(|error| Stopped::Download(error.to_string()))?;
    let stated: Option<u64> = response
        .headers()
        .get("content-length")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse().ok());
    if stated.is_some_and(|stated| stated > LARGEST_DOWNLOAD) {
        return Err(Stopped::Download(format!("{stated:?} bytes is no mod")));
    }
    let mut body = response.body_mut().as_reader();
    let mut file = fs::File::create(path)
        .map_err(|error| Stopped::Disk(format!("create {}: {error}", path.display())))?;
    let started = Instant::now();
    let mut said = Instant::now();
    let mut received = 0_u64;
    let mut buffer = vec![0_u8; 128 * 1024];
    loop {
        if progress.is_cancelled() {
            return Err(Stopped::Cancelled);
        }
        let read = match body.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => {
                return Err(Stopped::Download(format!("after {received} bytes: {error}")));
            }
        };
        received += read as u64;
        if received > LARGEST_DOWNLOAD {
            return Err(Stopped::Download(format!("more than {LARGEST_DOWNLOAD} bytes")));
        }
        file.write_all(&buffer[..read])
            .map_err(|error| Stopped::Disk(format!("write {}: {error}", path.display())))?;
        if said.elapsed() >= SAID_EVERY {
            said = Instant::now();
            progress.report(
                Stage::Fetch,
                match stated {
                    Some(stated) => format!(
                        "Downloading {name} - {} of {}.",
                        megabytes(received),
                        megabytes(stated)
                    ),
                    None => format!("Downloading {name} - {} so far.", megabytes(received)),
                },
            );
        }
    }
    if stated.is_some_and(|stated| stated != received) {
        return Err(Stopped::Download(format!(
            "{received} bytes arrived of {stated:?}"
        )));
    }
    file.sync_all()
        .map_err(|error| Stopped::Disk(format!("flush {}: {error}", path.display())))?;
    progress.report(
        Stage::Fetch,
        format!(
            "Downloaded {name} ({} in {} s).",
            megabytes(received),
            started.elapsed().as_secs()
        ),
    );
    Ok(())
}

/// Which archive a file is, by how it begins.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Zip,
    SevenZ,
}

fn kind_of(path: &Path) -> Option<Kind> {
    let mut start = [0_u8; 6];
    fs::File::open(path).ok()?.read_exact(&mut start).ok()?;
    if start.starts_with(b"PK\x03\x04") || start.starts_with(b"PK\x05\x06") {
        Some(Kind::Zip)
    } else if start == [b'7', b'z', 0xBC, 0xAF, 0x27, 0x1C] {
        Some(Kind::SevenZ)
    } else {
        None
    }
}

/// The one file in `folder`, when it is an archive and there is nothing else there.
fn only_archive_in(folder: &Path) -> Option<PathBuf> {
    let mut entries = fs::read_dir(folder).ok()?.flatten();
    let only = entries.next()?;
    if entries.next().is_some() || !only.file_type().ok()?.is_file() {
        return None;
    }
    kind_of(&only.path()).map(|_| only.path())
}

/// Where a member called `name` goes under `root`: nowhere outside it. `None` for a name
/// that is nothing - the folder itself, as Dropbox lists it.
fn place_in(root: &Path, name: &str) -> Result<Option<PathBuf>, Stopped> {
    let mut place = root.to_path_buf();
    let mut parts = 0;
    for part in name.split(['/', '\\']) {
        if part.is_empty() || part == "." {
            continue;
        }
        // A name with a way out in it - up a folder, a drive, a root - is no mod's file.
        let plain = matches!(
            Path::new(part).components().collect::<Vec<_>>().as_slice(),
            [Component::Normal(_)]
        );
        if !plain || part == ".." || part.contains(':') {
            return Err(Stopped::NotAMod(format!(
                "a file named {name:?} would be written outside the mod's folder"
            )));
        }
        place.push(part);
        parts += 1;
    }
    Ok((parts > 0).then_some(place))
}

/// What has been written so far, held against what a mod can be.
#[derive(Default)]
struct Written {
    files: usize,
    bytes: u64,
}

impl Written {
    fn another(&mut self, bytes: u64) -> Result<(), Stopped> {
        self.files += 1;
        self.bytes = self.bytes.saturating_add(bytes);
        if self.files > MOST_FILES || self.bytes > LARGEST_UNPACKED {
            return Err(Stopped::NotAMod(format!(
                "{} files and {} bytes unpacked so far: no mod is that large",
                self.files, self.bytes
            )));
        }
        Ok(())
    }
}

/// The names in a .zip or .7z the player was given, `/`-separated, read without unpacking it:
/// a modpack recipe is told from anything else at once, not after hundreds of megabytes of a
/// built modpack were unpacked to find out (owner, 2026-12-07).
pub fn archive_names(archive: &Path) -> Result<Vec<String>, String> {
    match kind_of(archive) {
        Some(Kind::Zip) => {
            let mut file = fs::File::open(archive)
                .map_err(|error| format!("open {}: {error}", archive.display()))?;
            Ok(zip::members(&mut file)?
                .into_iter()
                .map(|member| member.name)
                .collect())
        }
        Some(Kind::SevenZ) => {
            let reader =
                sevenz_rust2::ArchiveReader::open(archive, sevenz_rust2::Password::empty())
                    .map_err(|error| format!("the .7z: {error}"))?;
            Ok(reader
                .archive()
                .files
                .iter()
                .map(|entry| entry.name().replace('\\', "/"))
                .collect())
        }
        None => Err("This is not a .zip or .7z file.".to_owned()),
    }
}

/// A .zip or .7z the player was given - a modpack recipe (ADR-0038) - unpacked into `to`,
/// which must not exist yet, with a mod download's guards: no name outside `to`, no more than
/// mods hold. What it is is told by how it begins, not by its name.
pub fn unpack_archive(archive: &Path, to: &Path) -> Result<(), String> {
    if to.exists() {
        return Err(format!("{} is there already", to.display()));
    }
    if kind_of(archive).is_none() {
        return Err("This is not a .zip or .7z file.".to_owned());
    }
    unpack(archive, to, &ProgressReporter::silent()).map_err(|stopped| match stopped {
        Stopped::Cancelled => "Stopped.".to_owned(),
        Stopped::Download(why) | Stopped::NotAMod(why) | Stopped::Disk(why) => why,
    })
}

fn unpack(archive: &Path, to: &Path, progress: &ProgressReporter) -> Result<(), Stopped> {
    let disk = |action: &str, path: &Path, error: io::Error| {
        Stopped::Disk(format!("{action} {}: {error}", path.display()))
    };
    fs::create_dir_all(to).map_err(|error| disk("create", to, error))?;
    let folder_for = |place: &Path| -> Result<(), Stopped> {
        match place.parent() {
            Some(parent) => {
                fs::create_dir_all(parent).map_err(|error| disk("create", parent, error))
            }
            None => Ok(()),
        }
    };
    let mut written = Written::default();
    match kind_of(archive) {
        Some(Kind::Zip) => {
            let mut file =
                fs::File::open(archive).map_err(|error| disk("open", archive, error))?;
            let members = zip::members(&mut file).map_err(Stopped::NotAMod)?;
            for member in &members {
                if progress.is_cancelled() {
                    return Err(Stopped::Cancelled);
                }
                let Some(place) = place_in(to, &member.name)? else {
                    continue;
                };
                if member.is_directory() {
                    fs::create_dir_all(&place).map_err(|error| disk("create", &place, error))?;
                    continue;
                }
                written.another(member.size)?;
                folder_for(&place)?;
                zip::write_member(&mut file, member, &place).map_err(Stopped::NotAMod)?;
            }
            Ok(())
        }
        Some(Kind::SevenZ) => {
            let mut reader =
                sevenz_rust2::ArchiveReader::open(archive, sevenz_rust2::Password::empty())
                    .map_err(|error| Stopped::NotAMod(format!("the .7z: {error}")))?;
            // The closure cannot hand back a reason of this module's, so it is kept here.
            let mut stopped: Option<Stopped> = None;
            let result = reader.for_each_entries(|entry, data| {
                let step = (|| -> Result<(), Stopped> {
                    if progress.is_cancelled() {
                        return Err(Stopped::Cancelled);
                    }
                    let Some(place) = place_in(to, entry.name())? else {
                        return Ok(());
                    };
                    if entry.is_directory() {
                        return fs::create_dir_all(&place)
                            .map_err(|error| disk("create", &place, error));
                    }
                    written.another(entry.size())?;
                    folder_for(&place)?;
                    let mut out = fs::File::create(&place)
                        .map_err(|error| disk("create", &place, error))?;
                    io::copy(data, &mut out)
                        .map(|_| ())
                        .map_err(|error| Stopped::NotAMod(format!("{}: {error}", entry.name())))
                })();
                match step {
                    Ok(()) => Ok(true),
                    Err(why) => {
                        stopped = Some(why);
                        Err(sevenz_rust2::Error::from(io::Error::other("stopped")))
                    }
                }
            });
            match (stopped, result) {
                (Some(why), _) => Err(why),
                (None, Err(error)) => Err(Stopped::NotAMod(format!("the .7z: {error}"))),
                (None, Ok(())) => Ok(()),
            }
        }
        None => Err(Stopped::NotAMod(
            "neither a zip nor a .7z: a page asking to sign in, perhaps".to_owned(),
        )),
    }
}

/// The folder under `unpacked` that holds the mod: the one with a `.modinfo` nearest the top.
/// Two mods side by side are not one mod.
fn mod_root(unpacked: &Path) -> Result<PathBuf, Stopped> {
    let mut level = vec![unpacked.to_path_buf()];
    while !level.is_empty() {
        let mut holding = Vec::new();
        let mut below = Vec::new();
        for folder in &level {
            let Ok(entries) = fs::read_dir(folder) else {
                continue;
            };
            let mut has_modinfo = false;
            for entry in entries.flatten() {
                let path = entry.path();
                match entry.file_type() {
                    Ok(kind) if kind.is_dir() => below.push(path),
                    Ok(kind) if kind.is_file() => {
                        has_modinfo |= path
                            .extension()
                            .and_then(|extension| extension.to_str())
                            .is_some_and(|extension| extension.eq_ignore_ascii_case("modinfo"));
                    }
                    _ => {}
                }
            }
            if has_modinfo {
                holding.push(folder.clone());
            }
        }
        match holding.len() {
            0 => level = below,
            1 => return Ok(holding.remove(0)),
            several => {
                return Err(Stopped::NotAMod(format!(
                    "{several} mods side by side, where one was expected"
                )));
            }
        }
    }
    Err(Stopped::NotAMod("no .modinfo in it".to_owned()))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;

    use super::*;
    use crate::zip::tests::zip_of;

    /// An HTTP server on localhost answering every request with `body` under an `ETag`, and
    /// a request for the headers alone with those: the download is made for real and the fast
    /// suite stays offline. Its address.
    fn serve_once(body: Vec<u8>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/mod?dl=1", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut request = String::new();
                reader.read_line(&mut request).unwrap();
                let mut line = String::new();
                while reader.read_line(&mut line).unwrap() > 2 {
                    line.clear();
                }
                let mut stream = stream;
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nETag: \"of-{0}-bytes\"\r\nContent-Length: {0}\r\n\
                     Connection: close\r\n\r\n",
                    body.len()
                );
                if !request.starts_with("HEAD") {
                    let _ = stream.write_all(&body);
                }
            }
        });
        address
    }

    fn listed(download: String) -> CatalogueMod {
        CatalogueMod {
            key: "a-mod".to_owned(),
            name: "A Mod".to_owned(),
            by: "Someone".to_owned(),
            id: "aaaaaaaa-0000-0000-0000-000000000001".to_owned(),
            download,
            tags: Vec::new(),
            keywords: Vec::new(),
        }
    }

    fn fetched(body: Vec<u8>) -> (tempfile::TempDir, Result<PathBuf, BoundaryError>) {
        let root = tempfile::tempdir().unwrap();
        let result = ModsCache::new(root.path().to_path_buf())
            .fetch(&listed(serve_once(body)), &ProgressReporter::silent())
            .map(|fetched| fetched.root);
        (root, result)
    }

    /// The mark is what the place says of the file, asked without the file and given again
    /// with a download, the same both times.
    #[test]
    fn the_mark_is_the_same_asked_for_alone_and_with_a_download() {
        let root = tempfile::tempdir().unwrap();
        let cache = ModsCache::new(root.path().to_path_buf());
        let listed = listed(serve_once(zip_of(&[("A Mod.modinfo", b"<Mod/>")], false)));
        let asked = cache.mark(&listed).unwrap();
        assert!(asked.ends_with("-bytes\""), "{asked}");
        let fetched = cache.fetch(&listed, &ProgressReporter::silent()).unwrap();
        assert_eq!(fetched.mark.as_deref(), Some(asked.as_str()));
    }

    #[test]
    fn a_repository_is_told_from_a_file_of_one_and_a_release_from_none() {
        assert_eq!(
            github_repository("https://github.com/someone/A-Mod/"),
            Some("https://github.com/someone/A-Mod")
        );
        assert_eq!(
            github_repository("https://github.com/someone/A-Mod.git"),
            Some("https://github.com/someone/A-Mod")
        );
        for other in [
            "https://github.com/someone",
            "https://github.com/someone/A-Mod/archive/refs/heads/main.zip",
            "https://github.com/someone/A-Mod/releases/latest/download/A-Mod.zip",
            "https://example.invalid/someone/A-Mod",
        ] {
            assert_eq!(github_repository(other), None, "{other}");
        }
        assert_eq!(
            release_tag("https://github.com/someone/A-Mod/releases/tag/v1.2"),
            Some("v1.2")
        );
        // Where GitHub sends `releases/latest` of a repository that has released nothing.
        assert_eq!(release_tag("https://github.com/someone/A-Mod/releases"), None);
    }

    /// Against GitHub itself, with requests for headers and one list of tags, and no
    /// download: a repository with releases is taken at its latest; its tags are listed as
    /// git lists them; one with neither is taken at its head.
    ///
    /// ```bash
    /// cargo test -p civ5vp-sources --lib github_itself -- --ignored --nocapture
    /// ```
    #[test]
    #[ignore = "asks GitHub: a few headers and a list of tags"]
    fn github_itself_says_which_version_of_a_repository_is_taken() {
        let released = settle("https://github.com/VoxPopuliTeam/Vox-Populi").unwrap();
        println!("{} marked {:?}", released.url, released.mark);
        assert!(released.url.contains("/archive/refs/tags/Release-"), "{}", released.url);
        assert!(released.mark.is_some());

        let tags = tags_of("https://github.com/VoxPopuliTeam/Vox-Populi").unwrap();
        println!("{} tags, the newest by its name {:?}", tags.len(), newest_tag(&tags));
        assert!(tags.len() > 50);
        assert!(newest_tag(&tags).is_some());

        let neither = settle("https://github.com/azum4roll/Misc-Tweaks-for-VP").unwrap();
        println!("{} marked {:?}", neither.url, neither.mark);
        assert!(neither.url.ends_with("/archive/HEAD.zip"), "{}", neither.url);
        assert!(neither.mark.is_some());
    }

    /// The tags as git lists them, and the newest of them by the version in its name.
    #[test]
    fn the_newest_tag_is_the_highest_version_in_a_name() {
        let listed = b"001e# service=git-upload-pack\n0000\
            0155aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa HEAD\0multi_ack side-band-64k agent=git/github\n\
            003faaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa refs/heads/main\n\
            003dbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb refs/tags/v1.9\n\
            003ecccccccccccccccccccccccccccccccccccccccc refs/tags/v1.10\n\
            0041dddddddddddddddddddddddddddddddddddddddd refs/tags/v1.10^{}\n\
            0043eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee refs/tags/v1.11-beta\n\
            0042ffffffffffffffffffffffffffffffffffffffff refs/tags/before-rework\n0000";
        let tags = tags_in(listed);
        assert_eq!(tags, ["before-rework", "v1.10", "v1.11-beta", "v1.9"]);
        assert_eq!(newest_tag(&tags), Some("v1.11-beta"));

        let newest = |names: &[&str]| -> Option<String> {
            let tags: Vec<String> = names.iter().map(|name| (*name).to_owned()).collect();
            newest_tag(&tags).map(str::to_owned)
        };
        assert_eq!(newest(&["v1.9", "v1.10", "v1.2.30"]).as_deref(), Some("v1.10"));
        assert_eq!(newest(&["2.0-beta", "2.0", "2.0-rc1"]).as_deref(), Some("2.0"));
        assert_eq!(newest(&["Release-5.5", "Release-5.4.8"]).as_deref(), Some("Release-5.5"));
        assert_eq!(newest(&["17", "v 16", "3"]).as_deref(), Some("17"));
        // No number, no version: nothing says which came later.
        assert_eq!(newest(&["stable", "before-rework"]), None);
        assert_eq!(in_an_address("v1 #2"), "v1%20%232");
    }

    /// A folder as Dropbox zips it: the mod's files at the top, under an entry for the
    /// folder itself called `/`.
    #[test]
    fn a_zipped_folder_of_a_mods_files_is_the_mod() {
        let (_root, result) = fetched(zip_of(
            &[
                ("/", b""),
                ("A Mod.modinfo", b"<Mod id=\"x\" version=\"3\"/>"),
                ("SQL/", b""),
                ("SQL/Data.sql", b"UPDATE Units SET Cost = 1;"),
            ],
            true,
        ));
        let folder = result.unwrap();
        assert!(folder.join("A Mod.modinfo").is_file());
        assert_eq!(
            fs::read_to_string(folder.join("SQL/Data.sql")).unwrap(),
            "UPDATE Units SET Cost = 1;"
        );
    }

    /// The mod a folder down, and beside nothing: its folder is handed back, not the zip's top.
    #[test]
    fn a_mod_in_a_folder_of_the_archive_is_found() {
        let (_root, result) = fetched(zip_of(
            &[("A Mod (v 3)/A Mod.modinfo", b"<Mod/>"), ("A Mod (v 3)/Lua/a.lua", b"--")],
            false,
        ));
        let folder = result.unwrap();
        assert_eq!(folder.file_name().unwrap(), "A Mod (v 3)");
        assert!(folder.join("Lua/a.lua").is_file());
    }

    /// The folder holds one archive and nothing else, as an author keeps a big mod: the mod is
    /// what is in that.
    #[test]
    fn an_archive_alone_in_the_folder_is_unpacked_too() {
        let inner = zip_of(&[("A Mod/A Mod.modinfo", b"<Mod/>")], true);
        let (_root, result) = fetched(zip_of(&[("/", b""), ("A Mod (v3).zip", &inner)], false));
        assert!(result.unwrap().join("A Mod.modinfo").is_file());
    }

    #[test]
    fn a_file_that_would_land_outside_the_folder_stops_the_unpacking() {
        for name in ["../../evil.dll", "ok/../../evil.dll", "C:/Windows/evil.dll"] {
            let (root, result) =
                fetched(zip_of(&[("A Mod.modinfo", b"<Mod/>"), (name, b"x")], false));
            let error = result.unwrap_err();
            assert!(error.message().contains("not a mod"), "{name}: {}", error.message());
            assert!(error.detail().contains("outside"), "{name}: {}", error.detail());
            assert!(!root.path().join("evil.dll").exists());
            assert!(!root.path().parent().unwrap().join("evil.dll").exists());
        }
    }

    #[test]
    fn a_page_where_the_archive_should_be_and_two_mods_at_once_are_refused() {
        let (_root, result) = fetched(b"<html>Sign in to continue</html>".to_vec());
        assert!(result.unwrap_err().detail().contains("neither a zip nor a .7z"));

        let (_root, result) = fetched(zip_of(
            &[("One/One.modinfo", b"<Mod/>"), ("Two/Two.modinfo", b"<Mod/>")],
            false,
        ));
        assert!(result.unwrap_err().detail().contains("side by side"));

        let (_root, result) = fetched(zip_of(&[("readme.txt", b"no mod here")], false));
        assert!(result.unwrap_err().detail().contains("no .modinfo"));
    }

    #[test]
    fn a_dropbox_link_copied_from_the_browser_is_made_a_download() {
        assert_eq!(
            as_download("https://www.dropbox.com/scl/fo/abc/def?rlkey=x&dl=0"),
            "https://www.dropbox.com/scl/fo/abc/def?rlkey=x&dl=1"
        );
        assert_eq!(
            as_download("https://www.dropbox.com/scl/fo/abc/def?rlkey=x"),
            "https://www.dropbox.com/scl/fo/abc/def?rlkey=x&dl=1"
        );
        let elsewhere = "https://example.invalid/a-mod.zip?dl=0";
        assert_eq!(as_download(elsewhere), elsewhere);
    }

    #[test]
    fn a_download_from_anything_but_https_is_not_made() {
        let root = tempfile::tempdir().unwrap();
        let error = ModsCache::new(root.path().to_path_buf())
            .fetch(
                &listed("http://example.invalid/mod.zip".to_owned()),
                &ProgressReporter::silent(),
            )
            .unwrap_err();
        assert!(error.detail().contains("not an HTTPS address"), "{}", error.detail());
    }
}
