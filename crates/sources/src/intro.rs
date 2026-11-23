//! The Vox Populi intro, downloaded when a configuration plays it and kept for next time.
//!
//! The installer used to carry the intro inside the binary: 10.3 MB of the Windows exe and
//! 2.2 MB of the Linux one, for an option most players leave unticked. Now each build fetches
//! the one encoding its game can play (ADR-0009) from this project's own repository, pinned
//! to a commit and checked by SHA-256 like every other download (`docs/pinned-artifacts.md`),
//! into the App Data Store. A cached copy that still verifies is used without asking the
//! network again.
//!
//! ```text
//! <App Data Store>/intro-cache/
//!     Civ5XP2_Opening_Movie_en_US.wmv     the Windows build's (ASF: WMV2, WMA2)
//!     Civ5XP2_Opening_Movie_en_US.webm    the Linux build's (VP9, Opus)
//! ```

use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use civ5vp_core::{BoundaryError, ProgressReporter, Stage};
use sha2::{Digest, Sha256};

/// The commit of this project the intro is downloaded from: the one that added the WebM
/// beside the WMV (0.1.8). Both files are unchanged since.
pub const INTRO_COMMIT: &str = "f5b92a61e0a7ed2e3ee7a571b9c36ed8aa17b8a4";

/// Where the pinned files are served from, before the file name.
const INTRO_URL_BASE: &str = "https://raw.githubusercontent.com/Alpakinator/civ5vp-installer";

/// One encoding of the intro, as it sits at [`INTRO_COMMIT`] under `assets/intro/`.
pub struct IntroEncoding {
    pub file_name: &'static str,
    pub length: u64,
    pub sha256: &'static str,
}

/// The encoding this build's game can play (ADR-0009).
#[cfg(windows)]
pub const THIS_BUILDS_INTRO: IntroEncoding = IntroEncoding {
    file_name: "Civ5XP2_Opening_Movie_en_US.wmv",
    length: 10_260_377,
    sha256: "0b8dd45ea2812dd8a590fbb775005920074534905559cc8ff807beb320d8664e",
};
#[cfg(not(windows))]
pub const THIS_BUILDS_INTRO: IntroEncoding = IntroEncoding {
    file_name: "Civ5XP2_Opening_Movie_en_US.webm",
    length: 2_180_033,
    sha256: "78dc48f0b9258c1ce62a9823e8aaeaa46d3c70e254d4832456bb899b490ade16",
};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
const RESPONSE_TIMEOUT: Duration = Duration::from_secs(60);
/// The whole body: 10 MB in ten minutes is 17 KB/s, slower than any connection that could
/// have downloaded the rest of an install.
const BODY_TIMEOUT: Duration = Duration::from_secs(600);

/// The intro's cache folder in the App Data Store.
pub struct IntroCache {
    root: PathBuf,
    url_base: String,
}

impl IntroCache {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            url_base: INTRO_URL_BASE.to_owned(),
        }
    }

    /// The same cache, downloading from `url_base` instead of GitHub - for tests.
    pub fn with_url_base(root: PathBuf, url_base: &str) -> Self {
        Self {
            root,
            url_base: url_base.trim_end_matches('/').to_owned(),
        }
    }

    /// The intro on disk, downloaded first unless a copy that verifies is already cached.
    pub fn fetch(&self, progress: &ProgressReporter) -> Result<PathBuf, BoundaryError> {
        self.fetch_encoding(&THIS_BUILDS_INTRO, progress)
    }

    fn fetch_encoding(
        &self,
        intro: &IntroEncoding,
        progress: &ProgressReporter,
    ) -> Result<PathBuf, BoundaryError> {
        let cached = self.root.join(intro.file_name);
        if verifies(&cached, intro) {
            return Ok(cached);
        }

        let url = format!(
            "{}/{INTRO_COMMIT}/assets/intro/{}",
            self.url_base, intro.file_name
        );
        progress.report(
            Stage::Fetch,
            format!(
                "Downloading the Vox Populi intro ({:.1} MB).",
                intro.length as f64 / 1_000_000.0
            ),
        );
        let failed = |detail: String| {
            BoundaryError::new(
                "Could not download the Vox Populi intro. Check your internet connection and \
                 try again, or untick the intro swap.",
                format!("{url}: {detail}"),
            )
        };

        fs::create_dir_all(&self.root)
            .map_err(|error| failed(format!("create {}: {error}", self.root.display())))?;
        let partial = self.root.join(format!("{}.part", intro.file_name));
        let verified = download(&url, &partial, intro.length).and_then(|digest| {
            if digest == intro.sha256 {
                Ok(())
            } else {
                Err(format!(
                    "sha256 {digest}, expected {} - the download is not the pinned file",
                    intro.sha256
                ))
            }
        });
        if let Err(detail) = verified {
            let _ = fs::remove_file(&partial);
            return Err(failed(detail));
        }
        fs::rename(&partial, &cached).map_err(|error| {
            failed(format!(
                "move {} to {}: {error}",
                partial.display(),
                cached.display()
            ))
        })?;
        Ok(cached)
    }
}

/// Download `url` into `path`, hashing as it arrives. Returns the SHA-256, hex.
fn download(url: &str, path: &Path, length: u64) -> Result<String, String> {
    let agent = ureq::Agent::new_with_config(
        ureq::Agent::config_builder()
            .timeout_connect(Some(CONNECT_TIMEOUT))
            .timeout_recv_response(Some(RESPONSE_TIMEOUT))
            .timeout_recv_body(Some(BODY_TIMEOUT))
            .build(),
    );
    let mut response = agent.get(url).call().map_err(|error| error.to_string())?;
    let mut body = response.body_mut().as_reader();
    let mut file =
        fs::File::create(path).map_err(|error| format!("create {}: {error}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut received = 0_u64;
    let mut buffer = vec![0_u8; 64 * 1024];
    loop {
        let read = match body.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(format!("after {received} bytes: {error}")),
        };
        // A file longer than the pin is wrong whatever it holds; no need to keep reading it.
        received += read as u64;
        if received > length {
            return Err(format!("more than the pinned {length} bytes"));
        }
        hasher.update(&buffer[..read]);
        file.write_all(&buffer[..read])
            .map_err(|error| format!("write {}: {error}", path.display()))?;
    }
    if received != length {
        return Err(format!("{received} bytes, expected {length}"));
    }
    file.sync_all()
        .map_err(|error| format!("flush {}: {error}", path.display()))?;
    Ok(hex(&hasher.finalize()))
}

/// Whether `path` holds exactly `intro`. Missing or unreadable answers no, so it is fetched.
fn verifies(path: &Path, intro: &IntroEncoding) -> bool {
    if fs::metadata(path).map(|meta| meta.len()).ok() != Some(intro.length) {
        return false;
    }
    fs::read(path).is_ok_and(|bytes| hex(&Sha256::digest(&bytes)) == intro.sha256)
}

fn hex(digest: &[u8]) -> String {
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;

    use super::*;

    const FILE: &str = "intro.bin";
    const BYTES: &[u8] = b"not a movie, but pinned like one";

    fn pinned() -> IntroEncoding {
        IntroEncoding {
            file_name: FILE,
            length: BYTES.len() as u64,
            sha256: Box::leak(hex(&Sha256::digest(BYTES)).into_boxed_str()),
        }
    }

    /// A one-request HTTP server on localhost answering with `body`, so the download is
    /// exercised for real and the fast suite stays offline. Returns its URL base and the
    /// request line it received.
    fn serve_once(body: &'static [u8]) -> (String, std::thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut request_line = String::new();
            reader.read_line(&mut request_line).unwrap();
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
            stream.write_all(body).unwrap();
            request_line
        });
        (base, server)
    }

    #[test]
    fn the_intro_is_downloaded_from_the_pinned_commit_and_kept() {
        let root = tempfile::tempdir().unwrap();
        let (base, server) = serve_once(BYTES);
        let cache = IntroCache::with_url_base(root.path().to_path_buf(), &base);

        let path = cache
            .fetch_encoding(&pinned(), &ProgressReporter::silent())
            .unwrap();

        assert_eq!(fs::read(&path).unwrap(), BYTES);
        let request = server.join().unwrap();
        assert!(
            request.starts_with(&format!("GET /{INTRO_COMMIT}/assets/intro/{FILE} ")),
            "{request}"
        );
        assert!(!root.path().join(format!("{FILE}.part")).exists());
    }

    #[test]
    fn a_cached_intro_that_verifies_is_used_without_the_network() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join(FILE), BYTES).unwrap();
        // Port 9 (discard) on localhost: a download attempt would fail the test.
        let cache = IntroCache::with_url_base(root.path().to_path_buf(), "http://127.0.0.1:9");

        let path = cache
            .fetch_encoding(&pinned(), &ProgressReporter::silent())
            .unwrap();

        assert_eq!(path, root.path().join(FILE));
    }

    #[test]
    fn a_damaged_cached_intro_is_downloaded_again() {
        let root = tempfile::tempdir().unwrap();
        let mut damaged = BYTES.to_vec();
        damaged[0] ^= 0xff;
        fs::write(root.path().join(FILE), damaged).unwrap();
        let (base, server) = serve_once(BYTES);
        let cache = IntroCache::with_url_base(root.path().to_path_buf(), &base);

        let path = cache
            .fetch_encoding(&pinned(), &ProgressReporter::silent())
            .unwrap();

        assert_eq!(fs::read(path).unwrap(), BYTES);
        server.join().unwrap();
    }

    #[test]
    fn a_download_that_is_not_the_pinned_file_is_refused_and_not_kept() {
        let root = tempfile::tempdir().unwrap();
        let (base, server) = serve_once(b"not a movie, and not the pinned one");
        let cache = IntroCache::with_url_base(root.path().to_path_buf(), &base);

        let error = cache
            .fetch_encoding(&pinned(), &ProgressReporter::silent())
            .unwrap_err();

        server.join().unwrap();
        assert!(error.detail().contains("pinned"), "{}", error.detail());
        assert!(!root.path().join(FILE).exists());
        assert!(!root.path().join(format!("{FILE}.part")).exists());
    }

    /// The real thing: this build's intro from GitHub at the pinned commit, checked. Run with
    /// `cargo test -p civ5vp-sources --lib -- --ignored the_pinned_intro`.
    #[test]
    #[ignore = "downloads the intro from GitHub (2-10 MB)"]
    fn the_pinned_intro_downloads_from_github() {
        let root = tempfile::tempdir().unwrap();
        let path = IntroCache::new(root.path().to_path_buf())
            .fetch(&ProgressReporter::silent())
            .unwrap();
        assert!(verifies(&path, &THIS_BUILDS_INTRO));
    }

    #[test]
    fn this_builds_intro_is_the_one_in_the_repository() {
        let asset = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/intro")
            .join(THIS_BUILDS_INTRO.file_name);
        assert!(verifies(&asset, &THIS_BUILDS_INTRO), "{}", asset.display());

        // Windows gets the format the game's movie is in, an ASF container; the Proton build
        // a WebM, which Wine plays by its content (ADR-0009).
        let bytes = fs::read(&asset).unwrap();
        if cfg!(windows) {
            assert!(bytes.starts_with(&[0x30, 0x26, 0xb2, 0x75, 0x8e, 0x66, 0xcf, 0x11]));
        } else {
            assert!(bytes.starts_with(&[0x1a, 0x45, 0xdf, 0xa3]));
        }
    }
}
