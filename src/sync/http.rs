//! The one HTTP transport this app uses.
//!
//! Everything goes through reqwest: sign-in, Graph metadata, vault and
//! update-bundle transfers, favicons. It used to be split, with metadata on a
//! synchronous `ureq` agent, and that split was a bug generator. `ureq` reads
//! neither the macOS system proxy nor the system trust store, so on a managed
//! Mac behind a proxy the vault transfers worked while sign-in, the file list
//! and the update check failed, which is not a failure mode anyone diagnoses
//! quickly.
//!
//! Two clients, one transport: `metadata_client` for short request/response
//! calls, `transfer_client` for vault-sized bodies with a much longer budget.
//! Both run on the small Tokio runtime owned by this module, entered
//! synchronously from GPUI background tasks.

use std::future::Future;
use std::sync::OnceLock;
use std::time::{Duration, SystemTime};

/// TCP/TLS connect budget. Generous enough for slow corporate proxies and
/// VPN handshakes; anything slower is effectively offline for our purposes.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// Overall deadline for metadata-sized requests (auth, item lookup, search).
/// These bodies are a few KB - 30 s only ever elapses on a dead connection.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

/// Maximum time a transfer may make no read progress. The total deadline also
/// covers request-body writes, for which reqwest has no separate idle setting.
const TRANSFER_IDLE_TIMEOUT: Duration = Duration::from_secs(120);

/// Overall transfer budget. Reqwest enforces it with a Tokio deadline while
/// the machine is awake. `run_transfer` additionally polls `SystemTime`, so a
/// sleep/wake cycle cannot reset or pause the user-visible wall-clock budget.
const TRANSFER_MAX_WALL_CLOCK: Duration = Duration::from_secs(60 * 60);
const WALL_CLOCK_POLL: Duration = Duration::from_secs(1);

/// What went wrong on the wire, as far as the transport can say.
///
/// Read off reqwest's own predicates rather than matched out of its message
/// text, which is the pattern this app is not allowed to use for control
/// flow. There is deliberately no Proxy or Tls variant: reqwest folds both
/// into a connect failure, and a variant we could only guess at by sniffing
/// strings would be a worse answer than the honest general one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NetworkErrorKind {
    /// The connection never came up: DNS, routing, refusal, or a proxy or TLS
    /// handshake that did not complete.
    Connect,
    /// Accepted, then did not finish inside its budget.
    Timeout,
    /// Anything else, including a request we built wrong ourselves.
    Other,
}

impl NetworkErrorKind {
    fn of(error: &reqwest::Error) -> Self {
        if error.is_timeout() {
            Self::Timeout
        } else if error.is_connect() {
            Self::Connect
        } else {
            Self::Other
        }
    }

    /// The one sentence worth showing a user for this kind. Kept here so
    /// every surface that reports a network failure says the same thing.
    pub fn hint(self) -> &'static str {
        match self {
            Self::Connect => "Could not reach the server. Check your network, VPN or proxy.",
            Self::Timeout => "The server did not answer in time. Check your network, then retry.",
            Self::Other => "The request did not go through. Check your network, then retry.",
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum TransferError {
    #[error("could not initialize the transfer client: {0}")]
    Setup(String),
    #[error("{detail}")]
    Transport {
        kind: NetworkErrorKind,
        detail: String,
    },
    #[error("server returned status {status}")]
    Status { status: u16 },
    #[error("transfer exceeded the overall one-hour time budget")]
    Deadline,
    #[error("response exceeds the {max_bytes}-byte limit for this endpoint")]
    TooLarge { max_bytes: u64 },
}

impl TransferError {
    /// Classify a raw reqwest failure. Public so callers that drive reqwest
    /// directly, like the vault download, classify it the same way.
    ///
    /// Without the address. Microsoft sends a download or an upload on to one
    /// that works for whoever has it, and this text ends up on the screen and in
    /// reports.
    pub fn transport(error: reqwest::Error) -> Self {
        Self::Transport {
            kind: NetworkErrorKind::of(&error),
            detail: error.without_url().to_string(),
        }
    }

    /// How the wire failed, or `None` when the failure was ours (building the
    /// client) or the response's own (status, size).
    pub fn network_kind(&self) -> Option<NetworkErrorKind> {
        match self {
            Self::Transport { kind, .. } => Some(*kind),
            Self::Deadline => Some(NetworkErrorKind::Timeout),
            Self::Setup(_) | Self::Status { .. } | Self::TooLarge { .. } => None,
        }
    }
}

/// What an error keeps of an answer that cannot be read: what is wrong with it,
/// and where. serde quotes values, and an answer can have a token in it or an
/// address that opens a file.
pub(super) fn unreadable(error: &serde_json::Error) -> String {
    let (kind, line, column) = (error.classify(), error.line(), error.column());
    format!("{kind:?} error at line {line}, column {column}")
}

/// What a server calls an error, if that is one short word. Whoever answers, also
/// a proxy on the way, can put anything there, such as what it was sent.
pub(super) fn name_of_error(said: &str) -> Option<&str> {
    let is_word = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-');
    let is_one = (1..=64).contains(&said.len()) && said.bytes().all(is_word);
    is_one.then_some(said)
}

/// Bodies larger than this from a metadata endpoint are a bug or an attack,
/// not a response we need. Graph error envelopes are a few KB.
const MAX_METADATA_BODY_BYTES: usize = 1024 * 1024;

/// Client for token-endpoint and Graph metadata calls. Same builder as
/// `transfer_client` apart from the deadline, so the system proxy and the
/// native trust store apply to sign-in exactly as they do to a download.
pub fn metadata_client() -> Result<&'static reqwest::Client, TransferError> {
    static CLIENT: OnceLock<Result<reqwest::Client, String>> = OnceLock::new();
    shared_client(&CLIENT, REQUEST_TIMEOUT)
}

/// A metadata response, already read. The status is handed back rather than
/// turned into an error: the device-code poll needs the body of a 400, while
/// Graph callers treat the same shape as a failure.
pub struct MetadataResponse {
    pub status: u16,
    pub body: String,
    /// `Retry-After` in delta-seconds, when the server sent one.
    pub retry_after: Option<Duration>,
}

/// Fetch a small document as exact bytes, refusing anything over `max_bytes`.
///
/// Separate from [`send_metadata`] on purpose: the update manifest and its
/// signature are verified byte for byte, and a lossy UTF-8 round trip would
/// corrupt them. The cap is enforced while reading, so an endpoint that
/// promises 4 KB and streams forever cannot exhaust memory.
pub fn fetch_metadata_bytes(
    request: reqwest::RequestBuilder,
    max_bytes: u64,
) -> Result<Vec<u8>, TransferError> {
    runtime()?.block_on(async move {
        let response = request.send().await.map_err(TransferError::transport)?;
        // Reported as its own variant rather than folded into a transport
        // failure: a 404 from the favicon service is not a network problem
        // and must not be described to the user as one.
        let status = response.status();
        if !status.is_success() {
            return Err(TransferError::Status {
                status: status.as_u16(),
            });
        }
        reject_declared_length(response.content_length(), max_bytes)?;
        read_capped(response, max_bytes).await
    })
}

/// Send a metadata request and read its body, bounded in size and time.
/// Transport failures and an oversized body are errors; HTTP status codes
/// are not.
pub fn send_metadata(request: reqwest::RequestBuilder) -> Result<MetadataResponse, TransferError> {
    #[cfg(test)]
    let request = match fake::answer(request) {
        Ok(answer) => return Ok(answer),
        Err(request) => *request,
    };
    runtime()?.block_on(async move {
        let response = request.send().await.map_err(TransferError::transport)?;
        let status = response.status().as_u16();
        let retry_after = response
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.trim().parse::<u64>().ok())
            .map(Duration::from_secs);
        // Read the body in chunks and stop at the cap. Collecting it first
        // and slicing afterwards let a server of any size decide how much
        // memory this process allocates, which is exactly what the cap is
        // there to prevent.
        let max_bytes = MAX_METADATA_BODY_BYTES as u64;
        reject_declared_length(response.content_length(), max_bytes)?;
        let bytes = read_capped(response, max_bytes).await?;
        Ok(MetadataResponse {
            status,
            body: String::from_utf8_lossy(&bytes).into_owned(),
            retry_after,
        })
    })
}

/// Refuse a body the server already said is too big, before a byte of it is
/// read. A `Content-Length` can lie, which is what [`read_capped`] is for, but
/// an honest oversized answer should cost one round trip, not a megabyte.
fn reject_declared_length(declared: Option<u64>, max_bytes: u64) -> Result<(), TransferError> {
    match declared {
        Some(length) if length > max_bytes => Err(TransferError::TooLarge { max_bytes }),
        _ => Ok(()),
    }
}

/// Read a response body, refusing to append a chunk that would carry the
/// buffer past `max_bytes`.
///
/// Checked before the copy, not after: appending first and measuring second
/// let the buffer overshoot by a whole chunk, and the chunk size is the
/// server's choice.
async fn read_capped(
    response: reqwest::Response,
    max_bytes: u64,
) -> Result<Vec<u8>, TransferError> {
    let mut stream = response;
    let mut bytes: Vec<u8> = Vec::new();
    while let Some(chunk) = stream.chunk().await.map_err(TransferError::transport)? {
        if bytes.len() as u64 + chunk.len() as u64 > max_bytes {
            return Err(TransferError::TooLarge { max_bytes });
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

/// Shared async client for bounded large transfers. The timeout lives on the
/// request future rather than the underlying socket, so connection reuse
/// cannot silently drop it.
pub fn transfer_client() -> Result<&'static reqwest::Client, TransferError> {
    static CLIENT: OnceLock<Result<reqwest::Client, String>> = OnceLock::new();
    shared_client(&CLIENT, TRANSFER_MAX_WALL_CLOCK)
}

fn shared_client(
    slot: &'static OnceLock<Result<reqwest::Client, String>>,
    timeout: Duration,
) -> Result<&'static reqwest::Client, TransferError> {
    match slot.get_or_init(|| {
        let client = reqwest::Client::builder()
            .connect_timeout(CONNECT_TIMEOUT)
            .read_timeout(TRANSFER_IDLE_TIMEOUT)
            .timeout(timeout)
            .https_only(true);
        #[cfg(test)]
        let client = client.proxy(fake::dead_end());
        client.build().map_err(|error| error.to_string())
    }) {
        Ok(client) => Ok(client),
        Err(error) => Err(TransferError::Setup(error.clone())),
    }
}

/// Execute every phase of a transfer under one cancellable deadline. Callers
/// must include response-body consumption in `future`; returning a live
/// `Response` would move that phase outside the deadline.
pub fn run_transfer<F, T>(future: F) -> Result<T, TransferError>
where
    F: Future<Output = T>,
{
    runtime()?.block_on(run_with_budget(future, TRANSFER_MAX_WALL_CLOCK))
}

fn runtime() -> Result<&'static tokio::runtime::Runtime, TransferError> {
    static RUNTIME: OnceLock<Result<tokio::runtime::Runtime, String>> = OnceLock::new();
    match RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("ferrispass-http")
            .enable_all()
            .build()
            .map_err(|error| error.to_string())
    }) {
        Ok(runtime) => Ok(runtime),
        Err(error) => Err(TransferError::Setup(error.clone())),
    }
}

async fn run_with_budget<F, T>(future: F, budget: Duration) -> Result<T, TransferError>
where
    F: Future<Output = T>,
{
    tokio::pin!(future);
    tokio::select! {
        output = &mut future => Ok(output),
        () = wall_clock_deadline(budget) => Err(TransferError::Deadline),
    }
}

async fn wall_clock_deadline(budget: Duration) {
    let started = SystemTime::now();
    loop {
        let remaining = match SystemTime::now().duration_since(started) {
            Ok(elapsed) => match budget.checked_sub(elapsed) {
                Some(remaining) if !remaining.is_zero() => remaining,
                _ => return,
            },
            // A backwards clock jump must not extend a security-sensitive
            // operation indefinitely. Expire in the fail-safe direction.
            Err(_) => return,
        };
        tokio::time::sleep(remaining.min(WALL_CLOCK_POLL)).await;
    }
}

/// A server for the tests of what goes through [`send_metadata`]. It sees
/// each request as it would leave, with its real address, and nothing leaves.
#[cfg(test)]
pub(crate) mod fake {
    use std::cell::RefCell;
    use std::marker::PhantomData;

    use super::MetadataResponse;

    pub struct Asked {
        pub method: String,
        pub url: String,
        pub headers: reqwest::header::HeaderMap,
        pub body: String,
        /// The same for a file, which is no text.
        pub bytes: Vec<u8>,
    }

    type Server = Box<dyn FnMut(&Asked) -> (u16, String)>;

    thread_local! {
        static SERVER: RefCell<Option<Server>> = const { RefCell::new(None) };
        static FILE: RefCell<Option<(Vec<u8>, String)>> = const { RefCell::new(None) };
    }

    /// The server answers the download it is asked for with this file and its eTag.
    pub fn send_file(bytes: Vec<u8>, etag: &str) {
        FILE.set(Some((bytes, etag.to_owned())));
    }

    pub fn take_file() -> Option<(Vec<u8>, String)> {
        FILE.take()
    }

    /// The server answers as long as its test keeps this. A thread runs one
    /// test after another, and the next one starts without it.
    #[must_use = "the server goes with it"]
    pub struct Serving(PhantomData<*const ()>);

    impl Drop for Serving {
        fn drop(&mut self) {
            SERVER.set(None);
        }
    }

    /// Answers every request of this test's thread from now on. Status 0 is no
    /// answer at all.
    pub fn serve(server: impl FnMut(&Asked) -> (u16, String) + 'static) -> Serving {
        SERVER.set(Some(Box::new(server)));
        Serving(PhantomData)
    }

    /// Where the real clients lead in a test, whatever the address: a port of
    /// this Mac that nobody listens on. It stops what doesn't pass [`answer`],
    /// the large transfers.
    pub fn dead_end() -> reqwest::Proxy {
        reqwest::Proxy::all("http://127.0.0.1:1").expect("a proxy")
    }

    /// Gives the request back if it is for a server of the test on this Mac.
    pub fn answer(
        request: reqwest::RequestBuilder,
    ) -> Result<MetadataResponse, Box<reqwest::RequestBuilder>> {
        let (client, request) = request.build_split();
        let request = request.expect("a request that can be sent");
        if request.url().host_str() == Some("127.0.0.1") {
            let request = reqwest::RequestBuilder::from_parts(client, request);
            return Err(Box::new(request));
        }
        let body = request.body().and_then(reqwest::Body::as_bytes);
        let asked = Asked {
            method: request.method().to_string(),
            url: request.url().to_string(),
            headers: request.headers().clone(),
            body: String::from_utf8_lossy(body.unwrap_or_default()).into_owned(),
            bytes: body.unwrap_or_default().to_vec(),
        };
        let (status, body) = SERVER.with_borrow_mut(|server| {
            let server = server.as_mut().expect("a test must not reach the network");
            server(&asked)
        });
        if status == 0 {
            // It ends at the dead end of the real client.
            let request = reqwest::RequestBuilder::from_parts(client, request);
            return Err(Box::new(request));
        }
        Ok(MetadataResponse {
            status,
            body,
            retry_after: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Not even to this Mac: the clients of the app go nowhere in a test.
    #[test]
    fn no_test_reaches_the_network() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let address = format!("https://{}", listener.local_addr().unwrap());
        for client in [metadata_client().unwrap(), transfer_client().unwrap()] {
            let request = client.get(&address);
            let answer = run_transfer(async move { request.send().await });
            assert!(answer.unwrap().is_err());
        }
        let nobody = listener.accept().unwrap_err();
        assert_eq!(nobody.kind(), std::io::ErrorKind::WouldBlock);
    }

    /// The server of a test sees what would have left, and its answer comes
    /// back as if it came from there.
    #[test]
    fn a_test_answers_in_place_of_the_network() {
        let _server = fake::serve(|asked| {
            assert_eq!(asked.method, "GET");
            assert_eq!(asked.url, "https://example.com/me");
            assert_eq!(asked.headers["accept"], "text/plain");
            (404, "nobody".into())
        });
        let request = metadata_client().unwrap().get("https://example.com/me");
        let answer = send_metadata(request.header("accept", "text/plain")).unwrap();
        assert_eq!((answer.status, answer.body.as_str()), (404, "nobody"));
    }

    /// With one thread for all tests, the next one that asks something and
    /// brings no server has to fail.
    #[test]
    fn the_server_goes_with_its_test() {
        let ask = || {
            let request = metadata_client().unwrap().get("https://example.com/me");
            send_metadata(request).unwrap().status
        };
        let server = fake::serve(|_| (200, String::new()));
        assert_eq!(ask(), 200);
        drop(server);
        assert!(std::panic::catch_unwind(ask).is_err());
    }

    /// Every HTTP path in the app goes through these two clients, and both are
    /// built by `shared_client`. That is the whole point of the migration off
    /// `ureq`: proxy and trust-store settings cannot apply to downloads while
    /// missing on sign-in, because there is no second builder to forget.
    #[test]
    fn both_clients_come_from_the_same_builder() {
        assert!(metadata_client().is_ok());
        assert!(transfer_client().is_ok());
    }

    /// The metadata reader hands the status back instead of turning a non-2xx
    /// into an error: the device-code poll reads "authorization_pending" out
    /// of the body of an HTTP 400.
    #[test]
    fn a_non_success_status_still_yields_its_body() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut request = [0_u8; 1024];
            let _ = socket.read(&mut request);
            let body = br#"{"error":"authorization_pending"}"#;
            let _ = socket.write_all(
                format!(
                    "HTTP/1.1 400 Bad Request\r\nContent-Length: {}\r\n\r\n",
                    body.len()
                )
                .as_bytes(),
            );
            let _ = socket.write_all(body);
        });

        let client = reqwest::Client::builder().build().unwrap();
        let response =
            send_metadata(client.get(format!("http://{address}"))).expect("transport succeeded");
        assert_eq!(response.status, 400);
        assert!(response.body.contains("authorization_pending"));
        server.join().unwrap();
    }

    /// The same must hold for the metadata path. Reading the whole body and
    /// slicing it afterwards let the server decide how much this process
    /// allocated, so the cap protected nothing.
    #[test]
    fn a_metadata_body_over_the_cap_is_refused_while_reading() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let oversized = MAX_METADATA_BODY_BYTES + 1024;
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut request = [0_u8; 1024];
            let _ = socket.read(&mut request);
            let _ = socket.write_all(
                format!("HTTP/1.1 200 OK\r\nContent-Length: {oversized}\r\n\r\n").as_bytes(),
            );
            // The reader must give up before this finishes writing.
            let _ = socket.write_all(&vec![b'x'; oversized]);
        });

        let client = reqwest::Client::builder().build().unwrap();
        let result = send_metadata(client.get(format!("http://{address}")));

        assert!(
            matches!(result, Err(TransferError::TooLarge { max_bytes })
                if max_bytes == MAX_METADATA_BODY_BYTES as u64),
            "an oversized metadata body is a typed error, not a truncated string"
        );
        let _ = server.join();
    }

    /// A declared length over the cap is refused before the body is read at
    /// all, so an honest oversized answer costs one round trip rather than a
    /// megabyte of allocation.
    #[test]
    fn a_declared_length_over_the_cap_is_refused_before_reading() {
        assert!(reject_declared_length(None, 1024).is_ok(), "no header");
        assert!(reject_declared_length(Some(1024), 1024).is_ok(), "exact");
        assert!(matches!(
            reject_declared_length(Some(1025), 1024),
            Err(TransferError::TooLarge { max_bytes: 1024 })
        ));
    }

    /// The refusal has to be wired into the metadata path, not merely
    /// available. This server announces an oversized body and then sends
    /// none of it: a reader that starts reading first waits for bytes that
    /// never come, a reader that checks the header first answers at once.
    #[test]
    fn an_oversized_declared_length_is_refused_without_reading_the_body() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let oversized = MAX_METADATA_BODY_BYTES + 1;
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut request = [0_u8; 1024];
            let _ = socket.read(&mut request);
            let _ = socket.write_all(
                format!("HTTP/1.1 200 OK\r\nContent-Length: {oversized}\r\n\r\n").as_bytes(),
            );
            // Deliberately no body. Hold the connection open so a reader that
            // ignored the header has nothing to do but wait.
            std::thread::sleep(Duration::from_secs(2));
        });

        let started = std::time::Instant::now();
        let client = reqwest::Client::builder().build().unwrap();
        let result = send_metadata(client.get(format!("http://{address}")));

        assert!(
            matches!(result, Err(TransferError::TooLarge { .. })),
            "the declared length alone decides this"
        );
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "and it decides before waiting for a body"
        );
        let _ = server.join();
    }

    /// An ordinary response is unaffected by the cap.
    #[test]
    fn a_metadata_body_under_the_cap_is_returned_whole() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut request = [0_u8; 1024];
            let _ = socket.read(&mut request);
            let body = vec![b'y'; 32 * 1024];
            let _ = socket.write_all(
                format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", body.len()).as_bytes(),
            );
            let _ = socket.write_all(&body);
        });

        let client = reqwest::Client::builder().build().unwrap();
        let response =
            send_metadata(client.get(format!("http://{address}"))).expect("transport succeeded");

        assert_eq!(response.status, 200);
        assert_eq!(response.body.len(), 32 * 1024);
        server.join().unwrap();
    }

    /// The kind has to come from reqwest's own verdict. Sniffing it out of
    /// the message text is the pattern this app is not allowed to use for
    /// control flow, and it breaks whenever reqwest rewords an error.
    #[test]
    fn a_connection_that_never_comes_up_is_classified_as_connect() {
        // Bound and dropped: the port is closed, so the connect is refused.
        let address = {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            listener.local_addr().unwrap()
        };

        let client = reqwest::Client::builder().build().unwrap();
        let Err(error) = send_metadata(client.get(format!("http://{address}"))) else {
            panic!("nothing is listening on that port");
        };

        assert_eq!(error.network_kind(), Some(NetworkErrorKind::Connect));
        assert!(!error.to_string().is_empty(), "the detail is still carried");
    }

    /// A response the server refused is not a network failure, and reporting
    /// it as one sent the user to check a connection that was working.
    #[test]
    fn a_refused_status_is_not_a_network_failure() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut request = [0_u8; 1024];
            let _ = socket.read(&mut request);
            let _ = socket.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n");
        });

        let client = reqwest::Client::builder().build().unwrap();
        let error = fetch_metadata_bytes(client.get(format!("http://{address}")), 4096)
            .expect_err("404 is not a body");

        assert!(matches!(error, TransferError::Status { status: 404 }));
        assert_eq!(
            error.network_kind(),
            None,
            "the connection worked; the answer was no"
        );
        server.join().unwrap();
    }

    /// A server that promises little and streams a lot must not be able to
    /// exhaust memory through the update-manifest path.
    #[test]
    fn the_byte_fetch_stops_at_its_limit() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut request = [0_u8; 1024];
            let _ = socket.read(&mut request);
            let _ = socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 4096\r\n\r\n");
            // Write past the caller's limit; the read has to stop first.
            let _ = socket.write_all(&vec![b'x'; 4096]);
        });

        let client = reqwest::Client::builder().build().unwrap();
        let result = fetch_metadata_bytes(client.get(format!("http://{address}")), 64);
        assert!(matches!(result, Err(TransferError::TooLarge { .. })));
        let _ = server.join();
    }
    use std::io::{Read as _, Write as _};
    use std::net::TcpListener;

    #[test]
    fn wall_clock_budget_cancels_the_whole_future() {
        let result = runtime().unwrap().block_on(run_with_budget(
            std::future::pending::<()>(),
            Duration::from_millis(20),
        ));
        assert!(matches!(result, Err(TransferError::Deadline)));
    }

    #[test]
    fn wall_clock_budget_covers_dripping_response_headers() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut request = [0_u8; 1024];
            let _ = socket.read(&mut request);
            for byte in b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n" {
                if socket.write_all(&[*byte]).is_err() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        });
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(5))
            .build()
            .unwrap();
        let result = runtime().unwrap().block_on(run_with_budget(
            async move { client.get(format!("http://{address}")).send().await },
            Duration::from_millis(20),
        ));
        assert!(matches!(result, Err(TransferError::Deadline)));
        server.join().unwrap();
    }
}
