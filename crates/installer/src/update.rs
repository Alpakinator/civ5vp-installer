//! The installer's own new versions (ADR-0030): whether there is one, said truthfully, and
//! the button that brings it.
//!
//! **Nothing here happens by itself** (owner, 2026-12-01). The installer asks whether there
//! is a newer version - at the start and now and then - and says what it found. Only a click
//! on Update downloads anything, and only a click on Restart starts it.
//!
//! **What is said is what is so.** Three answers, never two: there is a newer version *and
//! its file for this system can be downloaded*; this is the newest; or it could not be asked.
//! The third is not shown as the second. The question goes to the address of GitHub's own
//! release pages, not to its API, whose hourly limit the installer needs for other lists and
//! which, used up, would make "could not ask" out of "there is one".
//!
//! **What is downloaded is what was published.** The file comes from the release's own
//! address over HTTPS, and its length and SHA-256 must be the ones GitHub recorded for that
//! file when it was uploaded; it must be a program of this system's kind. That is the trust a
//! player gives today when they follow the link and run what they downloaded, with a check
//! of the bytes on top - no more, and no less.
//!
//! **One program file, before and after.** The new file is written beside the running one
//! and takes its name; the old one is gone. Where a running program cannot be removed -
//! Windows - it is set aside under another name and removed at the next start. No version
//! is ever kept beside another.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use civ5vp_core::{ProgressReporter, Stage};

/// The repository the installer's releases are published in.
const REPOSITORY: &str = "Alpakinator/civ5vp-installer";

/// The installer's repository: its code, its issues, its releases.
pub const REPOSITORY_URL: &str = "https://github.com/Alpakinator/civ5vp-installer";

/// This build's own version.
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
const RESPONSE_TIMEOUT: Duration = Duration::from_secs(60);
const BODY_TIMEOUT: Duration = Duration::from_secs(1800);
/// More than the installer is, many times over: a file that is not it is stopped here.
const LARGEST_INSTALLER: u64 = 512 * 1024 * 1024;

/// The files of a release that hold the installer for the system this one was built for, as
/// the release workflow names them, in the order they are taken: the first a release has.
/// Empty on a system no file is published for: there the page says there is a newer
/// version, and where to get its source.
///
/// On Linux the `.tar.gz` first, the bare file after it. The bare file is published only so
/// that 1.0 and 1.1, which know no other, can update; once releases stop carrying it, every
/// version from this one on still finds the archive (owner, 2026-12-05).
pub const fn files_for_this_system() -> &'static [&'static str] {
    if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        &["civ5vp-installer-linux-x86_64.tar.gz", "civ5vp-installer-linux-x86_64"]
    } else if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
        &["civ5vp-installer-windows-x86_64.exe"]
    } else {
        &[]
    }
}

/// The ending of a file that holds the program in a tar archive, gzipped. Inside, the program
/// is the one file named as the archive is without this ending.
const ARCHIVE: &str = ".tar.gz";

/// What asking for a newer version found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Latest {
    /// The latest release is this version, or an older one.
    Newest,
    /// A later release, with its file for this system there to download - or, on a system
    /// no file is published for, simply a later release.
    Newer { tag: String },
    /// A later release whose file for this system is not there yet: it is being published.
    NotReady { tag: String },
    /// It could not be asked: offline, or GitHub not answering. Why, for the log.
    Unknown { why: String },
}

/// Where releases are asked for and downloaded from.
#[derive(Debug, Clone)]
pub struct Releases {
    /// The repository's pages: `https://github.com/<owner>/<repository>`.
    web: String,
    /// The repository in the API: `https://api.github.com/repos/<owner>/<repository>`.
    api: String,
}

impl Releases {
    /// The installer's own, on GitHub.
    pub fn published() -> Self {
        Self {
            web: format!("https://github.com/{REPOSITORY}"),
            api: format!("https://api.github.com/repos/{REPOSITORY}"),
        }
    }

    /// Releases served somewhere else: a test's own server.
    pub fn at(web: impl Into<String>, api: impl Into<String>) -> Self {
        Self {
            web: web.into(),
            api: api.into(),
        }
    }

    /// The page of release `tag`, for a player to read.
    pub fn page_of(&self, tag: &str) -> String {
        format!("{}/releases/tag/{tag}", self.web)
    }

    fn asset_url(&self, tag: &str, asset: &str) -> String {
        format!("{}/releases/download/{tag}/{asset}", self.web)
    }

    /// Ask whether there is a later release than `current`, and - with `files` those for this
    /// system - whether one of them is there to download. A request for headers, and one for
    /// each file until one is there.
    pub fn look(&self, current: &str, files: &[&str]) -> Latest {
        use ureq::ResponseExt as _;
        // GitHub sends `releases/latest` to `releases/tag/<tag>`, and to the list of
        // releases when nothing has been released.
        let led_to = match head(&format!("{}/releases/latest", self.web)) {
            Ok(response) => response.get_uri().to_string(),
            Err(why) => return Latest::Unknown { why },
        };
        let Some(tag) = led_to
            .split_once("/releases/tag/")
            .map(|(_, tag)| tag.split(['?', '#']).next().unwrap_or(tag).to_owned())
            .filter(|tag| !tag.is_empty() && !numbers(tag).is_empty())
        else {
            return Latest::Newest;
        };
        if numbers(&tag) <= numbers(current) {
            return Latest::Newest;
        }
        if files.is_empty() {
            return Latest::Newer { tag };
        }
        for file in files {
            match head_status(&self.asset_url(&tag, file)) {
                Ok(true) => return Latest::Newer { tag },
                Ok(false) => {}
                Err(why) => return Latest::Unknown { why },
            }
        }
        Latest::NotReady { tag }
    }

    /// Download the first of `files` that release `tag` has, hold it against what GitHub
    /// recorded of it - its length and its SHA-256 - and put the program it is, or holds, at
    /// `to`. Anything else is removed and refused.
    pub fn download(
        &self,
        tag: &str,
        files: &[&str],
        to: &Path,
        progress: &ProgressReporter,
    ) -> Result<(), UpdateError> {
        progress.report(Stage::Fetch, format!("Checking the files of {tag}."));
        let listed = get_text(&format!("{}/releases/tags/{tag}", self.api))
            .map_err(|why| UpdateError::not_now(format!("the release's list of files: {why}")))?;
        let Some((asset, length, sha256)) = files
            .iter()
            .find_map(|file| recorded(&listed, file).map(|(length, sha)| (*file, length, sha)))
        else {
            return Err(UpdateError::refused(format!(
                "GitHub does not say what {} of {tag} should be",
                files.join(" or ")
            )));
        };
        // An archive is downloaded beside `to`, and only the program is taken out of it.
        let inside = asset.strip_suffix(ARCHIVE);
        let fetched = match inside {
            Some(_) => beside(to, ARCHIVE),
            None => to.to_path_buf(),
        };
        let url = self.asset_url(tag, asset);
        // Loopback is the tests' own server; anything else is HTTPS or nothing.
        if !(url.starts_with("https://") || url.starts_with("http://127.0.0.1:")) {
            return Err(UpdateError::refused(format!("{url} is not an HTTPS address")));
        }
        let result = fetch(&url, &fetched, length, progress).and_then(|()| {
            let found = civ5vp_core::sha256_hex_of_file(&fetched).map_err(|error| {
                UpdateError::disk(format!("read {}: {error}", fetched.display()))
            })?;
            if !found.eq_ignore_ascii_case(&sha256) {
                return Err(UpdateError::refused(format!(
                    "{url}: SHA-256 {found}, the release records {sha256}"
                )));
            }
            if let Some(program) = inside {
                take_out(&fetched, program, to)
                    .map_err(|why| UpdateError::refused(format!("{url}: {why}")))?;
            }
            if !is_a_program_of_this_system(to) {
                return Err(UpdateError::refused(format!(
                    "{url} is not a program for this system"
                )));
            }
            Ok(())
        });
        if inside.is_some() {
            let _ = std::fs::remove_file(&fetched);
        }
        if result.is_err() {
            let _ = std::fs::remove_file(to);
        }
        result?;
        progress.report(
            Stage::Fetch,
            format!("Downloaded {asset} of {tag}, and it matches the release."),
        );
        Ok(())
    }
}

/// Why an update did not happen, already in the player's words, with the detail for the log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateError {
    message: String,
    detail: String,
    /// The player stopped it.
    pub cancelled: bool,
}

impl UpdateError {
    fn not_now(detail: String) -> Self {
        Self {
            message: "Could not download the new version. Check your internet connection and \
                      try again later, or download it from GitHub. The installer is unchanged."
                .to_owned(),
            detail,
            cancelled: false,
        }
    }

    fn refused(detail: String) -> Self {
        Self {
            message: "The download is not the file the release published, so it was not \
                      used. The installer is unchanged. Try again, or download it from GitHub."
                .to_owned(),
            detail,
            cancelled: false,
        }
    }

    fn disk(detail: String) -> Self {
        Self {
            message: "Could not replace this installer with the new version: you may not \
                      have permission to write to its folder. The installer is unchanged. \
                      Download the new version from GitHub."
                .to_owned(),
            detail,
            cancelled: false,
        }
    }

    fn cancelled() -> Self {
        Self {
            message: "The update was cancelled. The installer is unchanged.".to_owned(),
            detail: "update cancelled by the player".to_owned(),
            cancelled: true,
        }
    }

    pub fn user_message(&self) -> &str {
        &self.message
    }

    pub fn log_detail(&self) -> String {
        format!("update: {}", self.detail)
    }
}

/// The mods catalogue as it is now (ADR-0036): in a repository of its own, so a mod added
/// there reaches every installer without a release, and those who keep the list need no access
/// to the installer's code (owner, 2026-12-07). Launchers before 1.2 read the installer
/// repository's `catalogue` branch, which copies it.
pub const CATALOGUE_URL: &str =
    "https://raw.githubusercontent.com/Alpakinator/civ5vp-mods-catalogue/main/mods-catalogue.txt";

/// What the repository's catalogue says now, as text - the Core reads and checks it.
pub fn fetch_catalogue() -> Result<String, String> {
    get_text(CATALOGUE_URL).map_err(|error| format!("{CATALOGUE_URL}: {error}"))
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

fn user_agent() -> String {
    format!("civ5vp-installer/{CURRENT_VERSION}")
}

fn head(url: &str) -> Result<ureq::http::Response<ureq::Body>, String> {
    agent()
        .head(url)
        .header("user-agent", &user_agent())
        .call()
        .map_err(|error| format!("{url}: {error}"))
}

/// Whether `url` is there: `false` for "not found", an error for anything that is no answer.
fn head_status(url: &str) -> Result<bool, String> {
    match agent().head(url).header("user-agent", &user_agent()).call() {
        Ok(_) => Ok(true),
        Err(ureq::Error::StatusCode(404)) => Ok(false),
        Err(error) => Err(format!("{url}: {error}")),
    }
}

fn get_text(url: &str) -> Result<String, String> {
    agent()
        .get(url)
        .header("user-agent", &user_agent())
        .call()
        .map_err(|error| error.to_string())?
        .into_body()
        .read_to_string()
        .map_err(|error| error.to_string())
}

fn megabytes(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
}

/// `url` into `to`, which must come out `length` bytes long.
fn fetch(url: &str, to: &Path, length: u64, progress: &ProgressReporter) -> Result<(), UpdateError> {
    if length == 0 || length > LARGEST_INSTALLER {
        return Err(UpdateError::refused(format!("{url}: {length} bytes is no installer")));
    }
    progress.report(
        Stage::Fetch,
        format!("Downloading the new installer ({}).", megabytes(length)),
    );
    let mut response = agent()
        .get(url)
        .header("user-agent", &user_agent())
        .call()
        .map_err(|error| UpdateError::not_now(format!("{url}: {error}")))?;
    let mut body = response.body_mut().as_reader();
    let mut file = std::fs::File::create(to)
        .map_err(|error| UpdateError::disk(format!("create {}: {error}", to.display())))?;
    let mut received = 0_u64;
    let mut said = std::time::Instant::now();
    let mut buffer = vec![0_u8; 128 * 1024];
    loop {
        if progress.is_cancelled() {
            return Err(UpdateError::cancelled());
        }
        let read = match body.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => {
                return Err(UpdateError::not_now(format!(
                    "{url}: after {received} bytes: {error}"
                )));
            }
        };
        received += read as u64;
        if received > length {
            return Err(UpdateError::refused(format!(
                "{url}: longer than the {length} bytes the release records"
            )));
        }
        file.write_all(&buffer[..read])
            .map_err(|error| UpdateError::disk(format!("write {}: {error}", to.display())))?;
        if said.elapsed() >= Duration::from_secs(1) {
            said = std::time::Instant::now();
            progress.report(
                Stage::Fetch,
                format!(
                    "Downloading the new installer - {} of {}.",
                    megabytes(received),
                    megabytes(length)
                ),
            );
        }
    }
    if received != length {
        return Err(UpdateError::refused(format!(
            "{url}: {received} bytes, the release records {length}"
        )));
    }
    file.sync_all()
        .map_err(|error| UpdateError::disk(format!("flush {}: {error}", to.display())))
}

/// The length and SHA-256 GitHub recorded for the file `asset`, read out of a release's
/// description of itself.
///
/// A field scan rather than a JSON parser, as the rest of this installer reads GitHub: the
/// values wanted are a number and a string of hex in a document GitHub writes. Each file of
/// a release is described from its `name` to its `browser_download_url`, the last thing said
/// of it, and what stands between the two is that file's. A document this does not fit
/// yields `None`, and `None` is a refusal.
fn recorded(release: &str, asset: &str) -> Option<(u64, String)> {
    let named = [format!("\"name\":\"{asset}\""), format!("\"name\": \"{asset}\"")];
    let from = named.iter().find_map(|name| release.find(name.as_str()))?;
    let rest = &release[from..];
    let its = &rest[..rest.find("\"browser_download_url\"")?];
    let after = |key: &str| -> Option<&str> {
        let value = &its[its.find(key)? + key.len()..];
        Some(value.trim_start().strip_prefix(':')?.trim_start())
    };
    let length: u64 = after("\"size\"")?
        .split(|c: char| !c.is_ascii_digit())
        .next()?
        .parse()
        .ok()?;
    let digest = after("\"digest\"")?.strip_prefix("\"sha256:")?;
    let sha256 = &digest[..digest.find('"')?];
    (sha256.len() == 64 && sha256.chars().all(|c| c.is_ascii_hexdigit()))
        .then(|| (length, sha256.to_ascii_lowercase()))
}

/// The file named `program` in the gzipped tar archive at `archive`, written to `to`. Nothing
/// else in it is written anywhere, whatever its name or kind: only a plain file of exactly
/// that name, no larger than [`LARGEST_INSTALLER`], is taken.
fn take_out(archive: &Path, program: &str, to: &Path) -> Result<(), String> {
    let file = std::fs::File::open(archive).map_err(|error| format!("open: {error}"))?;
    let mut entries = tar::Archive::new(flate2::read::GzDecoder::new(file));
    for entry in entries.entries().map_err(|error| format!("not a tar.gz: {error}"))? {
        let entry = entry.map_err(|error| format!("not a tar.gz: {error}"))?;
        let named = entry.path().is_ok_and(|path| path.as_os_str() == program);
        if !named || entry.header().entry_type() != tar::EntryType::Regular {
            continue;
        }
        if entry.size() > LARGEST_INSTALLER {
            return Err(format!("{program} inside is {} bytes, no installer", entry.size()));
        }
        let mut out = std::fs::File::create(to)
            .map_err(|error| format!("create {}: {error}", to.display()))?;
        let copied = std::io::copy(&mut entry.take(LARGEST_INSTALLER), &mut out)
            .map_err(|error| format!("take out {program}: {error}"))?;
        out.sync_all().map_err(|error| format!("flush {}: {error}", to.display()))?;
        return (copied > 0).then_some(()).ok_or_else(|| format!("{program} inside is empty"));
    }
    Err(format!("it does not hold {program}"))
}

/// Whether the file at `path` begins as a program of the system this installer was built
/// for does: an ELF file on Linux, a Windows executable on Windows.
fn is_a_program_of_this_system(path: &Path) -> bool {
    let mut start = [0_u8; 4];
    let read = std::fs::File::open(path).and_then(|mut file| file.read_exact(&mut start));
    read.is_ok()
        && if cfg!(windows) {
            start.starts_with(b"MZ")
        } else {
            start == *b"\x7fELF"
        }
}

/// The dotted numbers in a version or tag, `v` prefix and pre-release tails ignored.
fn numbers(version: &str) -> Vec<u64> {
    version
        .trim_start_matches(['v', 'V'])
        .split(['.', '-'])
        .map_while(|part| part.parse::<u64>().ok())
        .collect()
}

fn beside(exe: &Path, suffix: &str) -> PathBuf {
    let mut name = exe.file_name().unwrap_or_default().to_os_string();
    name.push(suffix);
    exe.with_file_name(name)
}

/// Where the new version is downloaded to: beside the program, so that taking its place is a
/// rename and never a copy across disks.
pub fn download_place(exe: &Path) -> PathBuf {
    beside(exe, ".update")
}

/// Where a running program that cannot be removed is set aside until the next start.
fn set_aside_place(exe: &Path) -> PathBuf {
    beside(exe, ".old")
}

/// Put the checked file `new` in the place of the program `exe`, which may be running. `exe`
/// is then the new version, and the old one is gone - or, where a running program cannot be
/// removed, set aside for [`remove_leftovers`]. Whatever fails, `exe` is still a program:
/// the old one, back under its name.
pub fn put_in_place(new: &Path, exe: &Path) -> Result<(), UpdateError> {
    let failed = |action: &str, error: &std::io::Error| {
        UpdateError::disk(format!("{action} {}: {error}", exe.display()))
    };
    // As the old one could be run, so can the new.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(exe).map_or(0o755, |metadata| metadata.permissions().mode());
        std::fs::set_permissions(new, std::fs::Permissions::from_mode(mode | 0o700))
            .map_err(|error| failed("make runnable the new", &error))?;
    }
    if cfg!(windows) {
        // A running program can be renamed, and not written over or removed.
        let aside = set_aside_place(exe);
        let _ = std::fs::remove_file(&aside);
        std::fs::rename(exe, &aside).map_err(|error| failed("set aside", &error))?;
        if let Err(error) = std::fs::rename(new, exe) {
            let _ = std::fs::rename(&aside, exe);
            return Err(failed("put the new version at", &error));
        }
        // Gone at once where the system lets it; at the next start where it does not.
        let _ = std::fs::remove_file(&aside);
        Ok(())
    } else {
        // The name goes to the new file; the running program keeps the old one open until
        // it ends, and with it the old file ends.
        std::fs::rename(new, exe).map_err(|error| failed("put the new version at", &error))
    }
}

/// Remove what an update left beside the program `exe`: the version it replaced, where that
/// could not be removed while it ran, and a download that was cut short. Called at every
/// start, so that no version is ever kept beside another.
pub fn remove_leftovers(exe: &Path) {
    let remove = |leftover: &Path| match std::fs::remove_file(leftover) {
        Ok(()) => {
            crate::log_detail(&format!("update: removed {}", leftover.display()));
            true
        }
        Err(error) => error.kind() == std::io::ErrorKind::NotFound,
    };
    remove(&download_place(exe));
    remove(&beside(&download_place(exe), ARCHIVE));
    let aside = set_aside_place(exe);
    if !remove(&aside) {
        // Restart starts the new version while the one before is still closing, and until
        // it has closed its file cannot be removed: tried again for a while.
        std::thread::spawn(move || {
            for _ in 0..40 {
                std::thread::sleep(Duration::from_millis(500));
                if remove(&aside) {
                    return;
                }
            }
            crate::log_detail(&format!("update: could not remove {}", aside.display()));
        });
    }
}

/// What the page asks of the installer's own releases. The real one is [`Published`];
/// previews and tests have their own, and nothing but the real binary reaches the network.
pub trait SelfUpdate: Send + Sync {
    /// Whether there is a later version, asked now.
    fn look(&self) -> Latest;
    /// Whether this installer can take a later version's place by itself: there is a file
    /// for this system, and this program knows which file it is.
    fn can_update(&self) -> bool;
    /// Download release `tag`, check it, and put it in this program's place.
    fn update(&self, tag: &str, progress: &ProgressReporter) -> Result<(), UpdateError>;
    /// Start the program that is in place now.
    fn restart(&self) -> Result<(), String>;
    /// The page of release `tag`.
    fn page_of(&self, tag: &str) -> String;
}

/// The installer's own releases on GitHub, and this very program file.
pub struct Published {
    releases: Releases,
    /// The program that is running, when the system says which file it is.
    exe: Option<PathBuf>,
}

impl Published {
    pub fn for_this_run() -> Self {
        Self {
            releases: Releases::published(),
            exe: std::env::current_exe().ok(),
        }
    }
}

impl SelfUpdate for Published {
    fn look(&self) -> Latest {
        let latest = self.releases.look(CURRENT_VERSION, files_for_this_system());
        if let Latest::Unknown { why } = &latest {
            // The page says it could not ask; the log says why.
            crate::log_detail(&format!("update: could not ask for a newer version: {why}"));
        }
        latest
    }

    fn can_update(&self) -> bool {
        !files_for_this_system().is_empty() && self.exe.is_some()
    }

    fn update(&self, tag: &str, progress: &ProgressReporter) -> Result<(), UpdateError> {
        let (files, Some(exe)) = (files_for_this_system(), &self.exe) else {
            return Err(UpdateError::disk("no program path".to_owned()));
        };
        let new = download_place(exe);
        self.releases.download(tag, files, &new, progress)?;
        // From here the program file is changed, which is one rename: a cancel that came
        // before stops it, one that comes after is too late.
        if progress.is_cancelled() {
            let _ = std::fs::remove_file(&new);
            return Err(UpdateError::cancelled());
        }
        progress.report(Stage::Sync, format!("Replacing this installer with {tag}."));

        put_in_place(&new, exe).inspect_err(|_| {
            let _ = std::fs::remove_file(&new);
        })
    }

    #[allow(
        clippy::disallowed_methods,
        reason = "rule 5 is about tools the player's machine may not have; this starts the \
                  installer itself, the file just put in place, and nothing else"
    )]
    fn restart(&self) -> Result<(), String> {
        let exe = self.exe.as_ref().ok_or("the program's own path is not known")?;
        std::process::Command::new(exe)
            .spawn()
            .map(|_| ())
            .map_err(|error| format!("start {}: {error}", exe.display()))
    }

    fn page_of(&self, tag: &str) -> String {
        self.releases.page_of(tag)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    use super::*;

    /// What a test's GitHub answers, by the path asked for: a redirect, a body, or nothing.
    #[derive(Clone)]
    enum Answer {
        RedirectTo(String),
        Body(Vec<u8>),
    }

    type Answers = Arc<Mutex<Vec<(String, Answer)>>>;

    /// A stand-in for GitHub on localhost: its address, and the answers a test may change
    /// while it runs.
    fn github(answers: Vec<(&str, Answer)>) -> (String, Answers) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let answers: Answers = Arc::new(Mutex::new(
            answers.into_iter().map(|(path, answer)| (path.to_owned(), answer)).collect(),
        ));
        let served = Arc::clone(&answers);
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut request = String::new();
                reader.read_line(&mut request).unwrap();
                let mut line = String::new();
                while reader.read_line(&mut line).unwrap() > 2 {
                    line.clear();
                }
                let mut parts = request.split_whitespace();
                let (method, path) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
                let answer = served
                    .lock()
                    .unwrap()
                    .iter()
                    .find(|(served, _)| served == path)
                    .map(|(_, answer)| answer.clone());
                let mut stream = stream;
                let _ = match answer {
                    Some(Answer::RedirectTo(to)) => write!(
                        stream,
                        "HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\n\
                         Connection: close\r\n\r\n"
                    ),
                    Some(Answer::Body(body)) => write!(
                        stream,
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    )
                    .and_then(|()| {
                        if method == "HEAD" { Ok(()) } else { stream.write_all(&body) }
                    }),
                    None => write!(
                        stream,
                        "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    ),
                };
            }
        });
        (base, answers)
    }

    const ASSET: &str = "civ5vp-installer-test";

    /// A program of this system, as far as its first bytes say, and then `rest`.
    fn program(rest: &str) -> Vec<u8> {
        let mut bytes = if cfg!(windows) { b"MZ\x90\x00".to_vec() } else { b"\x7fELF".to_vec() };
        bytes.extend(rest.as_bytes());
        bytes
    }

    fn sha256_of(bytes: &[u8]) -> String {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bytes");
        std::fs::write(&path, bytes).unwrap();
        civ5vp_core::sha256_hex_of_file(&path).unwrap()
    }

    /// A release's description of itself as GitHub writes it, for one file. Listed before
    /// it, a file whose name begins with its name, as the Linux `.tar.gz` does: what is
    /// downloaded and checked is the file of the exact name.
    fn release_json(tag: &str, length: usize, sha256: &str) -> Vec<u8> {
        format!(
            r#"{{"tag_name":"{tag}","assets":[{{"url":"x","id":1,"name":"{ASSET}.tar.gz","size":7,"digest":"sha256:{other}","browser_download_url":"x"}},{{"url":"y","id":2,"name":"{ASSET}","label":"","uploader":{{"login":"someone"}},"size":{length},"digest":"sha256:{sha256}","download_count":3,"browser_download_url":"y"}}]}}"#,
            other = "0".repeat(64)
        )
        .into_bytes()
    }

    #[test]
    fn a_later_release_is_said_only_once_its_file_is_there() {
        let (base, answers) = github(vec![(
            "/releases/latest",
            Answer::RedirectTo("/releases/tag/v1.1.0".to_owned()),
        ),
        ("/releases/tag/v1.1.0", Answer::Body(Vec::new()))]);
        let releases = Releases::at(base.clone(), base.clone());
        // Published, its file for this system still being uploaded: not offered yet.
        assert_eq!(
            releases.look("1.0.0", &[ASSET]),
            Latest::NotReady { tag: "v1.1.0".to_owned() }
        );
        answers.lock().unwrap().push((
            format!("/releases/download/v1.1.0/{ASSET}"),
            Answer::Body(program("new")),
        ));
        assert_eq!(
            releases.look("1.0.0", &[ASSET]),
            Latest::Newer { tag: "v1.1.0".to_owned() }
        );
        // 1.10 is later than 1.9 as numbers; the same and the older are the newest.
        assert_eq!(releases.look("1.1.0", &[ASSET]), Latest::Newest);
        assert_eq!(releases.look("1.10.0", &[ASSET]), Latest::Newest);
        assert_eq!(
            releases.look("1.0.9", &[]),
            Latest::Newer { tag: "v1.1.0".to_owned() },
            "a system without a file is still told"
        );
    }

    /// Nothing released at all is "the newest"; no answer at all is "could not ask", and is
    /// never taken for the first.
    #[test]
    fn not_being_able_to_ask_is_not_being_the_newest() {
        let (base, _) = github(vec![
            ("/releases/latest", Answer::RedirectTo("/releases".to_owned())),
            ("/releases", Answer::Body(Vec::new())),
        ]);
        assert_eq!(Releases::at(base.clone(), base).look("1.0.0", &[ASSET]), Latest::Newest);

        // A port nothing listens on.
        let closed = {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            format!("http://{}", listener.local_addr().unwrap())
        };
        assert!(matches!(
            Releases::at(closed.clone(), closed).look("1.0.0", &[ASSET]),
            Latest::Unknown { .. }
        ));
    }

    #[test]
    fn a_download_is_held_against_what_the_release_records() {
        let dir = tempfile::tempdir().unwrap();
        let to = dir.path().join("installer.update");
        let new = program(" the new version");
        let serve = |length: usize, sha256: &str, body: Vec<u8>| {
            let (base, _) = github(vec![
                (
                    "/releases/tags/v1.1.0",
                    Answer::Body(release_json("v1.1.0", length, sha256)),
                ),
                (
                    &format!("/releases/download/v1.1.0/{ASSET}"),
                    Answer::Body(body),
                ),
            ]);
            Releases::at(base.clone(), base)
        };
        let progress = ProgressReporter::silent();

        serve(new.len(), &sha256_of(&new), new.clone())
            .download("v1.1.0", &[ASSET], &to, &progress)
            .unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), new);
        std::fs::remove_file(&to).unwrap();

        // Other bytes of the same length; a longer file; one that is no program; a release
        // that does not say what the file should be: each refused, and nothing left behind.
        let mut other = new.clone();
        *other.last_mut().unwrap() ^= 1;
        let no_program = b"<html>not a program</html>".to_vec();
        for (releases, what) in [
            (serve(new.len(), &sha256_of(&new), other), "other bytes"),
            (serve(new.len() - 1, &sha256_of(&new), new.clone()), "longer than recorded"),
            (
                serve(no_program.len(), &sha256_of(&no_program), no_program.clone()),
                "not a program",
            ),
            (serve(new.len(), "not-a-checksum", new.clone()), "no checksum recorded"),
        ] {
            let error = releases.download("v1.1.0", &[ASSET], &to, &progress).unwrap_err();
            assert!(error.user_message().contains("is not the file"), "{what}: {error:?}");
            assert!(!to.exists(), "{what}: the refused download is removed");
        }
    }

    /// `{ASSET}.tar.gz`: a tar archive, gzipped, of `members` - names and contents.
    fn archive_of(members: &[(&str, &[u8])]) -> Vec<u8> {
        let gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        let mut tar = tar::Builder::new(gz);
        for (name, bytes) in members {
            let mut header = tar::Header::new_gnu();
            // Written into the header by hand: the crate refuses to write a name with `..`,
            // and a forged archive is what the tests need to show such a name is never taken.
            header.as_gnu_mut().unwrap().name[..name.len()].copy_from_slice(name.as_bytes());
            header.set_size(bytes.len() as u64);
            header.set_mode(0o755);
            header.set_entry_type(tar::EntryType::Regular);
            header.set_cksum();
            tar.append(&header, *bytes).unwrap();
        }
        tar.into_inner().unwrap().finish().unwrap()
    }

    /// A release's description of itself listing `files`: names, lengths and SHA-256s.
    fn release_of(files: &[(&str, usize, String)]) -> Vec<u8> {
        let assets: Vec<String> = files
            .iter()
            .enumerate()
            .map(|(id, (name, length, sha256))| {
                format!(
                    r#"{{"url":"x","id":{id},"name":"{name}","size":{length},"digest":"sha256:{sha256}","browser_download_url":"x"}}"#
                )
            })
            .collect();
        format!(r#"{{"tag_name":"v1.1.0","assets":[{}]}}"#, assets.join(",")).into_bytes()
    }

    /// The release's `.tar.gz` is looked for and taken first, and only the program inside it is
    /// taken out: what else the archive holds is written nowhere. The bare file is the
    /// fallback, for releases without the archive (owner, 2026-12-05: drop the bare file once
    /// no one needs it).
    #[test]
    fn the_archive_is_taken_first_and_only_the_program_comes_out_of_it() {
        let archived = format!("{ASSET}{ARCHIVE}");
        let files = [archived.as_str(), ASSET];
        let new = program(" the new version, archived");
        let archive = archive_of(&[
            ("README", b"read me".as_slice()),
            (ASSET, new.as_slice()),
            ("../escaped", b"never written".as_slice()),
        ]);
        let (base, answers) = github(vec![
            ("/releases/latest", Answer::RedirectTo("/releases/tag/v1.1.0".to_owned())),
            ("/releases/tag/v1.1.0", Answer::Body(Vec::new())),
        ]);
        let releases = Releases::at(base.clone(), base);
        assert_eq!(releases.look("1.0.0", &files), Latest::NotReady { tag: "v1.1.0".to_owned() });
        answers.lock().unwrap().extend([
            (
                "/releases/tags/v1.1.0".to_owned(),
                Answer::Body(release_of(&[(&archived, archive.len(), sha256_of(&archive))])),
            ),
            (format!("/releases/download/v1.1.0/{archived}"), Answer::Body(archive)),
        ]);
        assert_eq!(releases.look("1.0.0", &files), Latest::Newer { tag: "v1.1.0".to_owned() });

        let dir = tempfile::tempdir().unwrap();
        let place = dir.path().join("place");
        std::fs::create_dir(&place).unwrap();
        let to = place.join("installer.update");
        let progress = ProgressReporter::silent();
        releases.download("v1.1.0", &files, &to, &progress).unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), new);
        let left: Vec<_> =
            std::fs::read_dir(&place).unwrap().flatten().map(|entry| entry.file_name()).collect();
        assert_eq!(left, [to.file_name().unwrap()], "the archive is gone, nothing else came out");
        assert!(!dir.path().join("escaped").exists());
        std::fs::remove_file(&to).unwrap();

        // An archive without the program, or with it empty, is refused, and nothing is left.
        for (members, what) in [
            (vec![("README", b"read me".as_slice())], "no program inside"),
            (vec![(ASSET, b"".as_slice())], "an empty program"),
        ] {
            let archive = archive_of(&members);
            let mut served = answers.lock().unwrap();
            served.retain(|(path, _)| !path.starts_with("/releases/tags/v1.1.0"));
            served.retain(|(path, _)| !path.ends_with(&archived));
            served.push((
                "/releases/tags/v1.1.0".to_owned(),
                Answer::Body(release_of(&[(&archived, archive.len(), sha256_of(&archive))])),
            ));
            served.push((format!("/releases/download/v1.1.0/{archived}"), Answer::Body(archive)));
            drop(served);
            let error = releases.download("v1.1.0", &files, &to, &progress).unwrap_err();
            assert!(error.user_message().contains("is not the file"), "{what}: {error:?}");
            assert_eq!(std::fs::read_dir(&place).unwrap().count(), 0, "{what}: nothing left");
        }

        // A release without the archive: the bare file, as 1.0 and 1.1 take it.
        let bare = program(" the new version, bare");
        let mut served = answers.lock().unwrap();
        served.retain(|(path, _)| !path.starts_with("/releases/tags/v1.1.0"));
        served.retain(|(path, _)| !path.ends_with(&archived));
        served.push((
            "/releases/tags/v1.1.0".to_owned(),
            Answer::Body(release_of(&[(ASSET, bare.len(), sha256_of(&bare))])),
        ));
        served.push((format!("/releases/download/v1.1.0/{ASSET}"), Answer::Body(bare.clone())));
        drop(served);
        assert_eq!(releases.look("1.0.0", &files), Latest::Newer { tag: "v1.1.0".to_owned() });
        releases.download("v1.1.0", &files, &to, &progress).unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), bare);
    }

    #[test]
    fn what_github_recorded_of_a_file_is_read_from_its_own_part() {
        let json = String::from_utf8(release_json("v1.1.0", 4096, &"ab".repeat(32))).unwrap();
        assert_eq!(recorded(&json, ASSET), Some((4096, "ab".repeat(32))));
        assert_eq!(recorded(&json, &format!("{ASSET}.tar.gz")), Some((7, "0".repeat(64))));
        assert_eq!(recorded(&json, "no-such-file"), None);
        assert_eq!(recorded("{\"message\":\"rate limit exceeded\"}", ASSET), None);
    }

    /// Against GitHub itself: the installer's own releases are asked as the page asks them,
    /// and the latest release's file for this system is downloaded - about 30 MB, into a
    /// folder of the test's - and held against what GitHub recorded of it. Nothing is put in
    /// any program's place.
    ///
    /// ```bash
    /// cargo test -p civ5vp-installer --lib the_published_releases -- --ignored --nocapture
    /// ```
    #[test]
    #[ignore = "asks GitHub and downloads the latest release of the installer"]
    fn the_published_releases_are_asked_and_downloaded_for_real() {
        let releases = Releases::published();
        let files = files_for_this_system();
        assert!(!files.is_empty(), "a file is published for this system");
        let Latest::Newer { tag } = releases.look("0.0.1", files) else {
            panic!("0.0.1 is older than anything published");
        };
        println!("the latest release is {tag}");
        assert_eq!(
            releases.look(tag.trim_start_matches('v'), files),
            Latest::Newest,
            "the latest release is not newer than itself"
        );
        assert_eq!(releases.look("999.0.0", files), Latest::Newest);

        let dir = tempfile::tempdir().unwrap();
        let to = dir.path().join("installer.update");
        releases
            .download(&tag, files, &to, &ProgressReporter::silent())
            .unwrap_or_else(|error| panic!("{} ({})", error.user_message(), error.log_detail()));
        println!(
            "the program of {tag}: {} bytes, held against the release",
            std::fs::metadata(&to).unwrap().len()
        );
    }

    /// The new file takes the program's name and nothing of an update is left beside it.
    #[test]
    fn the_new_version_takes_the_programs_place_and_leaves_nothing_beside_it() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join(if cfg!(windows) { "installer.exe" } else { "installer" });
        std::fs::write(&exe, program(" the old version")).unwrap();
        let new = download_place(&exe);
        std::fs::write(&new, program(" the new version")).unwrap();

        put_in_place(&new, &exe).unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), program(" the new version"));
        remove_leftovers(&exe);
        let left: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name())
            .collect();
        assert_eq!(left, [exe.file_name().unwrap()], "one program file, before and after");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            assert_ne!(std::fs::metadata(&exe).unwrap().permissions().mode() & 0o100, 0);
        }

        // What an update cut short left - a download, an archive, a version set aside - goes
        // at a start.
        std::fs::write(download_place(&exe), b"half").unwrap();
        std::fs::write(beside(&download_place(&exe), ARCHIVE), b"half").unwrap();
        std::fs::write(set_aside_place(&exe), b"old").unwrap();
        remove_leftovers(&exe);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
