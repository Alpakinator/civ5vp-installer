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

use civ5vp_core::{BoundaryError, CatalogueMod, ProgressReporter, Stage};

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

/// Where the catalogue's mods are downloaded to and unpacked: a folder a mod, emptied at
/// each download.
pub struct ModsCache {
    root: PathBuf,
}

/// What stopped a download, before it is said to the player.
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

    /// The newest version of `listed`, downloaded and unpacked: the folder holding its
    /// `.modinfo`.
    pub(crate) fn fetch(
        &self,
        listed: &CatalogueMod,
        progress: &ProgressReporter,
    ) -> Result<PathBuf, BoundaryError> {
        self.fetch_from(listed, progress).map_err(|stopped| {
            let name = &listed.name;
            match stopped {
                Stopped::Cancelled => BoundaryError::new(
                    "Cancelled. Your MODS folder is unchanged.",
                    format!("mods: {} cancelled by the player", listed.key),
                ),
                Stopped::Download(detail) => BoundaryError::new(
                    format!(
                        "Could not download {name}. Check your internet connection and try \
                         again - nothing has been changed."
                    ),
                    format!("mods: {} from {}: {detail}", listed.key, listed.download),
                ),
                Stopped::NotAMod(detail) => BoundaryError::new(
                    format!(
                        "What was downloaded for {name} is not a mod the installer can unpack, \
                         so nothing was changed. Its author may have moved it."
                    ),
                    format!("mods: {} from {}: {detail}", listed.key, listed.download),
                ),
                Stopped::Disk(detail) => BoundaryError::new(
                    format!(
                        "{name} was downloaded but could not be unpacked. Check that you have \
                         free disk space and try again - nothing has been changed."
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
    ) -> Result<PathBuf, Stopped> {
        let url = as_download(listed.download.trim());
        let url = url.as_str();
        // Loopback is the tests' own server; anything else is HTTPS or nothing.
        if !(url.starts_with("https://") || url.starts_with("http://127.0.0.1:")) {
            return Err(Stopped::Download("not an HTTPS address".to_owned()));
        }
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
        mod_root(&unpacked)
    }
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
    let agent = ureq::Agent::new_with_config(
        ureq::Agent::config_builder()
            .timeout_connect(Some(CONNECT_TIMEOUT))
            .timeout_recv_response(Some(RESPONSE_TIMEOUT))
            .timeout_recv_body(Some(BODY_TIMEOUT))
            .build(),
    );
    let mut response = agent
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

    /// A one-request HTTP server on localhost answering with `body`: the download is made for
    /// real and the fast suite stays offline. Its address.
    fn serve_once(body: Vec<u8>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/mod?dl=1", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            while reader.read_line(&mut line).unwrap() > 2 {
                line.clear();
            }
            let mut stream = stream;
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            )
            .unwrap();
            let _ = stream.write_all(&body);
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
        }
    }

    fn fetched(body: Vec<u8>) -> (tempfile::TempDir, Result<PathBuf, BoundaryError>) {
        let root = tempfile::tempdir().unwrap();
        let result = ModsCache::new(root.path().to_path_buf())
            .fetch(&listed(serve_once(body)), &ProgressReporter::silent());
        (root, result)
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
