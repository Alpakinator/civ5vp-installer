//! Git over HTTPS on `ureq`, the HTTP client every other download in the installer uses.
//!
//! gix brings HTTPS through either curl (a C library, a runtime dependency) or reqwest, which
//! carries hyper, h2 and a tokio runtime - a second HTTP stack beside `ureq` in a binary that
//! has to download from the network anyway. gix-transport takes any client through its
//! [`Http`] trait, so this is that trait on `ureq`.
//!
//! The shape follows gix's own reqwest backend: one worker thread per connection owns the
//! agent and talks to gix through pipes. gix writes a POST body only after `post` has
//! returned, so the request has to be in flight on another thread while gix fills it.
//!
//! Redirects follow gix's rule: the first request of a connection may be redirected, and the
//! rest of the conversation goes to wherever it landed.

use std::io::{self, Read};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::thread::JoinHandle;
use std::time::Duration;

use gix::features::io::pipe;
use gix::remote::Direction;
use gix::remote::connect::Error as ConnectError;
use gix_transport::client::Transport;
use gix_transport::client::http::options::FollowRedirects;
use gix_transport::client::http::{self, Http, PostBodyDataKind};
use ureq::ResponseExt;

/// How long a TCP and TLS handshake may take - gix's own backends use the same.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
/// From the request sent to the answer's head. GitHub counts the objects of a fetch before it
/// answers: seconds for this repository.
const RESPONSE_TIMEOUT: Duration = Duration::from_secs(120);
/// How long the server may send nothing, at any point of an answer: a socket that stalls in
/// the middle of a pack fails then rather than holding the fetch for ever, and a slow pack
/// that keeps coming is never cut off, however long it takes.
const STALL_TIMEOUT: Duration = Duration::from_secs(120);

/// The same cap as curl's default, which gix's backends mirror.
const MAX_REDIRECTS: u32 = 50;

/// A connection to `remote` for fetching: over `ureq` for `http(s)://`, and through gix's own
/// transports for everything else - in practice the `file://` fixtures of the test suite.
///
/// The error is gix's own, unchanged, so the callers handle it as they handled `connect`'s;
/// gix allows its size for the same reason.
#[allow(clippy::result_large_err)]
pub(crate) fn connect<'a, 'repo>(
    remote: &'a gix::Remote<'repo>,
) -> Result<gix::remote::Connection<'a, 'repo, Box<dyn Transport + Send>>, ConnectError> {
    let (url, version) = remote.sanitized_url_and_version(Direction::Fetch)?;
    match url.scheme {
        gix::url::Scheme::Https | gix::url::Scheme::Http => {
            let transport = http::connect_http(Ureq::default(), url, version, false);
            Ok(remote.to_connection_with_transport(Box::new(transport)))
        }
        _ => remote.connect(Direction::Fetch),
    }
}

/// [`Http`] on `ureq`: a handle to the worker thread that makes the requests.
struct Ureq {
    worker: Option<JoinHandle<()>>,
    requests: SyncSender<Request>,
    responses: Receiver<Response>,
    follow_redirects: FollowRedirects,
}

struct Request {
    url: String,
    base_url: String,
    headers: Vec<(String, String)>,
    upload: Option<PostBodyDataKind>,
    follow_redirects: FollowRedirects,
}

struct Response {
    headers: pipe::Reader,
    body: pipe::Reader,
    upload_body: pipe::Writer,
}

impl Default for Ureq {
    fn default() -> Self {
        let (requests, received) = sync_channel(0);
        let (answer, responses) = sync_channel(0);
        let worker = std::thread::spawn(move || serve(&received, &answer));
        Ureq {
            worker: Some(worker),
            requests,
            responses,
            follow_redirects: http::Options::default().follow_redirects,
        }
    }
}

impl Ureq {
    fn request(
        &mut self,
        url: &str,
        base_url: &str,
        headers: impl IntoIterator<Item = impl AsRef<str>>,
        upload: Option<PostBodyDataKind>,
    ) -> Result<http::PostResponse<pipe::Reader, pipe::Reader, pipe::Writer>, http::Error> {
        let headers = headers
            .into_iter()
            .filter_map(|line| {
                let (name, value) = line.as_ref().split_once(':')?;
                Some((name.trim().to_owned(), value.trim().to_owned()))
            })
            .collect();
        let request = Request {
            url: url.to_owned(),
            base_url: base_url.to_owned(),
            headers,
            upload,
            follow_redirects: self.follow_redirects,
        };
        let Ok(()) = self.requests.send(request) else {
            return Err(self.worker_gone());
        };
        let Ok(response) = self.responses.recv() else {
            return Err(self.worker_gone());
        };
        Ok(http::PostResponse {
            post_body: response.upload_body,
            headers: response.headers,
            body: response.body,
        })
    }

    /// The worker only stops by panicking, as every failure of a request travels down that
    /// request's pipes. A fresh worker lets the next request try again.
    fn worker_gone(&mut self) -> http::Error {
        let panicked = self.worker.take().map(JoinHandle::join);
        *self = Ureq::default();
        http::Error::Detail {
            description: match panicked {
                Some(Err(_)) => "the HTTPS worker thread panicked".to_owned(),
                _ => "the HTTPS worker thread stopped".to_owned(),
            },
        }
    }
}

impl Http for Ureq {
    type Headers = pipe::Reader;
    type ResponseBody = pipe::Reader;
    type PostBody = pipe::Writer;

    fn get(
        &mut self,
        url: &str,
        base_url: &str,
        headers: impl IntoIterator<Item = impl AsRef<str>>,
    ) -> Result<http::GetResponse<Self::Headers, Self::ResponseBody>, http::Error> {
        self.request(url, base_url, headers, None).map(Into::into)
    }

    fn post(
        &mut self,
        url: &str,
        base_url: &str,
        headers: impl IntoIterator<Item = impl AsRef<str>>,
        body: PostBodyDataKind,
    ) -> Result<http::PostResponse<Self::Headers, Self::ResponseBody, Self::PostBody>, http::Error>
    {
        self.request(url, base_url, headers, Some(body))
    }

    fn configure(
        &mut self,
        config: &dyn std::any::Any,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync + 'static>> {
        if let Some(options) = config.downcast_ref::<http::Options>() {
            self.follow_redirects = options.follow_redirects;
        }
        Ok(())
    }
}

/// The agent of a connection. The answer's head is bounded: a server that took the request
/// and then said nothing held the clone for ever (found 2026-12-05). The body is not, as a
/// whole - a pack is minutes on a slow line - only each wait for its next bytes (`stall`).
///
/// ureq before 3.5 kept the head's bound running through the body: once two minutes from the
/// request had passed, each wait for more of the body was cut to one second, and the first
/// pause of over a second ended the fetch with "timeout: receive response". A Vox Populi
/// release, a pack of hundreds of megabytes, failed that way every time on a slower line
/// while its entries streamed in (a player on Windows 10, 2026-12-13). From 3.5 each bound
/// covers its own phase.
fn agent(response: Duration, stall: Duration) -> ureq::Agent {
    ureq::Agent::new_with_config(
        ureq::Agent::config_builder()
            .timeout_connect(Some(CONNECT_TIMEOUT))
            .timeout_recv_response(Some(response))
            .timeout_per_read(Some(stall))
            .build(),
    )
}

/// The worker: one agent, so the requests of a connection share its kept-alive socket.
fn serve(requests: &Receiver<Request>, responses: &SyncSender<Response>) {
    let agent = agent(RESPONSE_TIMEOUT, STALL_TIMEOUT);
    // Decided by the first request and kept for the connection, as gix's backends do.
    let mut follow = None;
    // Where the first request was redirected to, once it was.
    let mut redirected_base: Option<String> = None;

    for request in requests {
        let url = match &redirected_base {
            Some(base) => swap_base(base, &request.base_url, &request.url),
            None => request.url.clone(),
        };
        let (upload_body, mut upload_reader) = pipe::unidirectional(0);
        let (mut body_writer, body) = pipe::unidirectional(0);
        let (mut headers_writer, headers) = pipe::unidirectional(0);
        let handed_over = responses.send(Response {
            headers,
            body,
            upload_body,
        });
        if handed_over.is_err() {
            break;
        }

        let follow = follow.get_or_insert(request.follow_redirects);
        let redirects = match follow {
            FollowRedirects::Initial | FollowRedirects::All => MAX_REDIRECTS,
            FollowRedirects::None => 0,
        };
        if *follow == FollowRedirects::Initial {
            *follow = FollowRedirects::None;
        }

        let response = send(&agent, &request, &url, redirects, &mut upload_reader);
        let mut response = match response {
            Ok(response) => response,
            Err(error) => {
                headers_writer.channel.send(Err(error)).ok();
                continue;
            }
        };

        let landed = response.get_uri().to_string();
        if landed != url {
            match redirected_base_of(&landed, &request.base_url, &request.url) {
                Some(base) => redirected_base = Some(base),
                None => {
                    let error = io::Error::other(format!(
                        "the redirect to {landed} does not keep the path of {}",
                        request.url
                    ));
                    headers_writer.channel.send(Err(error)).ok();
                    continue;
                }
            }
        }

        for (name, value) in response.headers() {
            let line = [name.as_str().as_bytes(), b":", value.as_bytes(), b"\n"].concat();
            if io::Write::write_all(&mut headers_writer, &line).is_err() {
                break;
            }
        }
        drop(headers_writer);

        let mut reader = response.body_mut().as_reader();
        if let Err(error) = io::copy(&mut reader, &mut body_writer) {
            body_writer.channel.send(Err(error)).ok();
        }
    }
}

fn send(
    agent: &ureq::Agent,
    request: &Request,
    url: &str,
    redirects: u32,
    upload: &mut pipe::Reader,
) -> io::Result<ureq::http::Response<ureq::Body>> {
    let sent = match request.upload {
        None => {
            let mut builder = agent.get(url);
            for (name, value) in &request.headers {
                builder = builder.header(name, value);
            }
            builder.config().max_redirects(redirects).build().call()
        }
        Some(kind) => {
            let mut builder = agent.post(url);
            for (name, value) in &request.headers {
                builder = builder.header(name, value);
            }
            let builder = builder.config().max_redirects(redirects).build();
            match kind {
                // Small negotiation requests go out in one piece, with a Content-Length.
                PostBodyDataKind::BoundedAndFitsIntoMemory => {
                    let mut buffered = Vec::with_capacity(512);
                    upload.read_to_end(&mut buffered)?;
                    builder.send(&buffered[..])
                }
                PostBodyDataKind::Unbounded => builder.send(ureq::SendBody::from_reader(upload)),
            }
        }
    };
    sent.map_err(|error| match error {
        ureq::Error::StatusCode(status) => {
            let kind = match status {
                401 => io::ErrorKind::PermissionDenied,
                500..=599 => io::ErrorKind::ConnectionAborted,
                _ => io::ErrorKind::Other,
            };
            io::Error::new(kind, format!("Received HTTP status {status}"))
        }
        ureq::Error::Io(error) => error,
        other => io::Error::other(other.to_string()),
    })
}

/// The base URL a redirect landed on: `landed` with the path below `base_url` cut off.
/// `None` when the redirect changed that path, which leaves no base to send the rest to.
fn redirected_base_of(landed: &str, base_url: &str, url: &str) -> Option<String> {
    let below_base = url.strip_prefix(base_url)?;
    landed.strip_suffix(below_base).map(str::to_owned)
}

/// `url`, sent to `redirected_base` instead of `base_url`.
fn swap_base(redirected_base: &str, base_url: &str, url: &str) -> String {
    match url.strip_prefix(base_url) {
        Some(below_base) => format!("{redirected_base}{below_base}"),
        None => url.to_owned(),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn a_redirect_keeps_the_path_below_the_base() {
        assert_eq!(
            redirected_base_of(
                "https://redirected.org/b/info/refs?service=git-upload-pack",
                "https://original/a",
                "https://original/a/info/refs?service=git-upload-pack",
            )
            .as_deref(),
            Some("https://redirected.org/b"),
        );
    }

    #[test]
    fn a_redirect_that_changes_the_path_has_no_base() {
        assert_eq!(
            redirected_base_of(
                "https://redirected.org/login",
                "https://original/a",
                "https://original/a/info/refs?service=git-upload-pack",
            ),
            None,
        );
    }

    #[test]
    fn later_requests_go_where_the_first_one_landed() {
        assert_eq!(
            swap_base(
                "https://redirected.org/b",
                "https://original/a",
                "https://original/a/git-upload-pack",
            ),
            "https://redirected.org/b/git-upload-pack",
        );
    }

    /// A server on this machine that answers one request at once with a head, then sends
    /// `body` in pieces, `pause` apart. Returns its address.
    fn trickling_server(pieces: usize, pause: Duration, stall_after: Option<usize>) -> String {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/pack", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut request = [0u8; 1024];
            let _ = socket.read(&mut request);
            let length = pieces * 4;
            write!(socket, "HTTP/1.1 200 OK\r\nContent-Length: {length}\r\n\r\n").unwrap();
            for piece in 0..pieces {
                if stall_after == Some(piece) {
                    std::thread::sleep(Duration::from_secs(5));
                    return;
                }
                std::thread::sleep(pause);
                if socket.write_all(b"pack").is_err() {
                    return;
                }
            }
        });
        address
    }

    /// A pack that takes far longer than the head's bound, with pauses of over a second, but
    /// never stops coming, arrives whole: with ureq 3.3 the first pause after the head's bound
    /// ended it with "timeout: receive response" (checked against 3.3.0, 2026-12-13).
    #[test]
    fn a_slow_answer_that_keeps_coming_is_never_cut_off() {
        use std::io::Read;
        let url = trickling_server(3, Duration::from_millis(1500), None);
        let agent = agent(Duration::from_millis(500), Duration::from_secs(3));
        let mut body = String::new();
        agent
            .get(&url)
            .call()
            .unwrap()
            .into_body()
            .into_reader()
            .read_to_string(&mut body)
            .expect("4.5 s of body in pauses of 1.5 s, past a head bound of half a second");
        assert_eq!(body, "pack".repeat(3));
    }

    /// An answer that stops in the middle fails once nothing came for the stall bound, rather
    /// than holding the fetch for ever.
    #[test]
    fn an_answer_that_stops_fails_rather_than_waiting_for_ever() {
        use std::io::Read;
        let url = trickling_server(8, Duration::from_millis(50), Some(3));
        let agent = agent(Duration::from_secs(5), Duration::from_millis(500));
        let started = std::time::Instant::now();
        let mut body = String::new();
        let read = agent
            .get(&url)
            .call()
            .unwrap()
            .into_body()
            .into_reader()
            .read_to_string(&mut body);
        assert!(read.is_err(), "a stalled body must fail, it read {body:?}");
        assert!(started.elapsed() < Duration::from_secs(4), "{:?}", started.elapsed());
    }
}
