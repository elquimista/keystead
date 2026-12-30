//! A small blocking client for the server's JSON API.

use std::collections::VecDeque;
use std::error::Error;
use std::fmt;
use std::io::{self, Read};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use anyhow::bail;
use keystead_core::api::{Challenge, ChallengeRequest, Session, SignInRequest, VERSION_HEADER};
use keystead_core::ids::DeviceId;
use keystead_core::keys::sign_in_message;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use url::{Host, Url};

use crate::{DeviceSigner, connect};

/// Whether what goes between this device and `server` is out of the network's reach:
/// over https://, or over http:// to this computer only (localhost, 127.0.0.1, ::1).
/// Over http:// to anywhere else, anyone on the way could read the session token and
/// stand in for the server.
pub fn private_connection(server: &str) -> bool {
    let Ok(url) = Url::parse(server.trim()) else {
        return false;
    };
    match url.scheme() {
        "https" => true,
        "http" => match url.host() {
            Some(Host::Domain(name)) => {
                let name = name.to_ascii_lowercase();
                name == "localhost" || name.ends_with(".localhost")
            }
            Some(Host::Ipv4(address)) => address.is_loopback(),
            Some(Host::Ipv6(address)) => address.is_loopback(),
            None => false,
        },
        _ => false,
    }
}

/// Refuses a server address for a new account or device (0.18.0 and later): anything but
/// https://, except http:// to this computer. Devices added before keep their address,
/// and say it isn't private (see [`private_connection`]).
pub fn check_server_address(server: &str) -> anyhow::Result<()> {
    let web = Url::parse(server.trim())
        .is_ok_and(|url| matches!(url.scheme(), "https" | "http") && url.host().is_some());
    if !web {
        bail!("a server address starts with https://, like https://keys.example.com");
    }
    if !private_connection(server) {
        bail!(
            "Keystead connects only to https:// addresses, so nobody on the network can read \
             or change what it sends; http:// works only for a server on this computer. Use \
             the server's https:// address"
        );
    }
    Ok(())
}

/// TLS settings that leave the server's certificate to the operating system, as a browser
/// does: certificates it trusts count, a company's own included, and revoked ones don't.
/// Made once. `None` if the system's verifier can't be set up; then ureq's bundled roots
/// are used, as before 0.18.0.
pub(crate) fn tls_config() -> Option<Arc<rustls::ClientConfig>> {
    static CONFIG: OnceLock<Option<Arc<rustls::ClientConfig>>> = OnceLock::new();
    CONFIG
        .get_or_init(|| {
            use rustls_platform_verifier::BuilderVerifierExt;
            let provider = Arc::new(rustls::crypto::ring::default_provider());
            let config = rustls::ClientConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .ok()?
                .with_platform_verifier()
                .ok()?
                .with_no_client_auth();
            Some(Arc::new(config))
        })
        .clone()
}

/// Why a request failed: the server refused it, or it never got an answer, with why in
/// plain words (see [`no_answer`]).
#[derive(Debug)]
pub enum Failure {
    Status { code: u16, body: Value },
    Transport(String),
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Status { code, body } => match body["error"].as_str() {
                Some(message) => write!(f, "server answered {code}: {message}"),
                None => write!(f, "server answered {code}"),
            },
            Self::Transport(why) => f.write_str(why),
        }
    }
}

impl Error for Failure {}

/// Whether `error` comes from a request that got no answer, whatever was said around it.
pub fn is_no_answer(error: &anyhow::Error) -> bool {
    matches!(error.downcast_ref(), Some(Failure::Transport(_)))
}

const OFFLINE: &str = "couldn't reach the server; you may be offline";
const REFUSED: &str = "couldn't reach the server; it may not be running";
const TOO_SLOW: &str = "the server didn't answer in time";
const CUT_OFF: &str = "lost the connection to the server";

/// Why a request got no answer, for people to read: no addresses, and none of the network
/// library's own words. A phrase, as other errors are, to stand alone or in a sentence.
fn no_answer(error: &ureq::Transport) -> String {
    let connecting = error.kind() == ureq::ErrorKind::ConnectionFailed;
    let mut source = error.source();
    while let Some(cause) = source {
        if let Some(error) = cause.downcast_ref::<io::Error>() {
            // What an io::Error holds isn't among its sources, only that thing's own are.
            let held = error.get_ref();
            if let Some(tls) = held.and_then(|held| held.downcast_ref::<rustls::Error>()) {
                return not_secure(tls);
            }
            if let Some(why) = cut_off(error, connecting) {
                return why.into();
            }
        }
        source = cause.source();
    }
    match error.kind() {
        ureq::ErrorKind::Dns => OFFLINE.into(),
        ureq::ErrorKind::Io => CUT_OFF.into(),
        ureq::ErrorKind::BadStatus | ureq::ErrorKind::BadHeader => {
            "the server's answer couldn't be read".into()
        }
        _ => "couldn't reach the server".into(),
    }
}

/// What the network said, if it's one of the usual ways to go without an answer.
/// `connecting`: before there was a connection to lose.
fn cut_off(error: &io::Error, connecting: bool) -> Option<&'static str> {
    use io::ErrorKind::*;
    match error.kind() {
        TimedOut | WouldBlock => Some(TOO_SLOW),
        ConnectionRefused => Some(REFUSED),
        NetworkUnreachable | HostUnreachable | NetworkDown | AddrNotAvailable => Some(OFFLINE),
        ConnectionReset | ConnectionAborted | BrokenPipe | UnexpectedEof | NotConnected
            if !connecting =>
        {
            Some(CUT_OFF)
        }
        _ => None,
    }
}

/// Why there's no private connection to the server: its certificate, mostly.
fn not_secure(error: &rustls::Error) -> String {
    use rustls::CertificateError::*;
    const NOT_YET: &str = "its certificate isn't valid yet; check this computer's date and time";
    let why = match error {
        rustls::Error::InvalidCertificate(certificate) => match certificate {
            Expired | ExpiredContext { .. } => "its certificate has expired",
            NotValidYet | NotValidYetContext { .. } => NOT_YET,
            Revoked => "its certificate has been revoked",
            NotValidForName | NotValidForNameContext { .. } => {
                "its certificate is for another address"
            }
            // macOS says these two in its own words, which end with its own number.
            Other(own) if own.to_string().ends_with(": -67818") => "its certificate has expired",
            Other(own) if own.to_string().ends_with(": -67819") => NOT_YET,
            _ => "this computer doesn't trust its certificate",
        },
        _ => return "couldn't connect to the server securely".into(),
    };
    format!("couldn't connect to the server securely: {why}")
}

/// What a GET that names what the client has brought: something new, with its tag, or
/// word that it's still the same (`Client::get_unless`).
pub enum Fresh<T> {
    Changed { value: T, tag: Option<String> },
    Same,
}

#[derive(Clone)]
pub struct Client {
    agent: ureq::Agent,
    base: String,
    token: Option<String>,
}

impl Client {
    pub fn new(server: &str) -> Self {
        Self::looking_up(server, connect::look_up)
    }

    /// A client that finds the server's addresses with `look_up`.
    fn looking_up(server: &str, look_up: connect::LookUp) -> Self {
        // A server that can't be reached says so in 10 seconds; one that answers gets 30
        // for each request, enough for a page of several MB on a slow line.
        let mut agent = ureq::AgentBuilder::new()
            .max_idle_connections_per_host(8)
            .timeout_connect(Duration::from_secs(10))
            .timeout(Duration::from_secs(30))
            .resolver(connect::answering_first(look_up))
            .middleware(timed);
        if let Some(tls) = tls_config() {
            agent = agent.tls_config(tls);
        }
        Self {
            agent: agent.build(),
            base: server.trim_end_matches('/').to_owned(),
            token: None,
        }
    }

    /// Clears the bearer token after signing out while keeping the underlying HTTP agent.
    pub fn clear_token(&mut self) {
        self.token = None;
    }

    /// Signs in by having the device key sign a fresh challenge.
    pub fn sign_in(
        &mut self,
        device_id: DeviceId,
        signer: &dyn DeviceSigner,
    ) -> anyhow::Result<Session> {
        let challenge: Challenge =
            self.post("/v1/sign-in/challenge", &ChallengeRequest { device_id })?;
        let signature = signer.sign(&sign_in_message(device_id, challenge.challenge.as_slice()))?;
        let session: Session = self.post(
            "/v1/sign-in",
            &SignInRequest {
                device_id,
                challenge: challenge.challenge,
                signature,
            },
        )?;
        self.token = Some(session.token.clone());
        Ok(session)
    }

    /// Swaps the session for a fresh one, without the device key. Servers from before
    /// renewing existed answer 404.
    pub fn renew(&mut self) -> Result<Session, Failure> {
        let session: Session = self.post_empty("/v1/sign-in/renew")?;
        self.token = Some(session.token.clone());
        Ok(session)
    }

    pub fn get<T: DeserializeOwned>(
        &self,
        path: &str,
        query: &[(&str, String)],
    ) -> Result<T, Failure> {
        let mut request = self.request("GET", path);
        for (name, value) in query {
            request = request.query(name, value);
        }
        read(request.call())
    }

    /// A GET with a header of its own, such as a check token, which never goes in the
    /// address.
    pub fn get_with_header<T: DeserializeOwned>(
        &self,
        path: &str,
        header: &str,
        value: &str,
    ) -> Result<T, Failure> {
        read(self.request("GET", path).set(header, value).call())
    }

    /// A GET the server may take up to `timeout` to answer, as waiting for changes does,
    /// instead of the 30 seconds other requests get.
    pub fn get_slowly<T: DeserializeOwned>(
        &self,
        path: &str,
        query: &[(&str, String)],
        timeout: Duration,
    ) -> Result<T, Failure> {
        let mut request = self.request("GET", path).timeout(timeout);
        for (name, value) in query {
            request = request.query(name, value);
        }
        read(request.call())
    }

    /// A GET that sends the tag of what the client has (`If-None-Match`), if it has one;
    /// a server on 0.19.0 or later answers 304 while it's still the same. Older servers
    /// answer in full, without a tag.
    pub fn get_unless<T: DeserializeOwned>(
        &self,
        path: &str,
        tag: Option<&str>,
    ) -> Result<Fresh<T>, Failure> {
        let mut request = self.request("GET", path);
        if let Some(tag) = tag {
            request = request.set("If-None-Match", tag);
        }
        match request.call() {
            Ok(response) if response.status() == 304 => Ok(Fresh::Same),
            result => {
                let tag = result
                    .as_ref()
                    .ok()
                    .and_then(|response| response.header("ETag"))
                    .map(str::to_owned);
                Ok(Fresh::Changed {
                    value: read(result)?,
                    tag,
                })
            }
        }
    }

    pub fn post<B: Serialize, T: DeserializeOwned>(
        &self,
        path: &str,
        body: &B,
    ) -> Result<T, Failure> {
        read(self.request("POST", path).send_json(body))
    }

    /// A POST with no body, for requests that only need the session.
    pub fn post_empty<T: DeserializeOwned>(&self, path: &str) -> Result<T, Failure> {
        read(self.request("POST", path).call())
    }

    pub fn delete<T: DeserializeOwned>(&self, path: &str) -> Result<T, Failure> {
        read(self.request("DELETE", path).call())
    }

    pub fn put<B: Serialize, T: DeserializeOwned>(
        &self,
        path: &str,
        body: &B,
    ) -> Result<T, Failure> {
        read(self.request("PUT", path).send_json(body))
    }

    fn request(&self, method: &str, path: &str) -> ureq::Request {
        // Which Keystead this is, which the server notes at sign-in (0.40.0 and later).
        let request = self
            .agent
            .request(method, &format!("{}{path}", self.base))
            .set(VERSION_HEADER, env!("CARGO_PKG_VERSION"));
        match &self.token {
            Some(token) => request.set("Authorization", &format!("Bearer {token}")),
            None => request,
        }
    }
}

/// How long a request took to be answered, for an app to say where a slow sync's time went:
/// its method, its path with ids left out, the answer's status (0 for none) and the
/// milliseconds until it came. Nothing of what was sent or answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RequestTime {
    pub method: String,
    pub path: String,
    pub status: u16,
    pub millis: u64,
}

/// The last requests' times, the newest last, at most `REQUEST_TIMES_KEPT`.
static REQUEST_TIMES: Mutex<VecDeque<RequestTime>> = Mutex::new(VecDeque::new());
const REQUEST_TIMES_KEPT: usize = 64;

/// The requests answered since the last call, oldest first (at most the last 64).
pub fn take_request_times() -> Vec<RequestTime> {
    REQUEST_TIMES
        .lock()
        .map(|mut times| times.drain(..).collect())
        .unwrap_or_default()
}

/// Times each request, from sending it until the answer's headers came. Its signature is
/// ureq's for a middleware, error and all.
#[allow(clippy::result_large_err)]
fn timed(
    request: ureq::Request,
    next: ureq::MiddlewareNext,
) -> Result<ureq::Response, ureq::Error> {
    let method = request.method().to_owned();
    let path = Url::parse(request.url())
        .map(|url| without_ids(url.path()))
        .unwrap_or_default();
    let started = Instant::now();
    let result = next.handle(request);
    let status = match &result {
        Ok(response) => response.status(),
        Err(ureq::Error::Status(code, _)) => *code,
        Err(_) => 0,
    };
    if let Ok(mut times) = REQUEST_TIMES.lock() {
        if times.len() == REQUEST_TIMES_KEPT {
            times.pop_front();
        }
        times.push_back(RequestTime {
            method,
            path,
            status,
            millis: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        });
    }
    result
}

/// A path with what names one login, folder or person left out, as `:id`: those with a digit
/// in them, as ids and numbers have and the API's own words don't.
fn without_ids(path: &str) -> String {
    path.split('/')
        .map(|part| {
            if part.bytes().any(|byte| byte.is_ascii_digit()) && part != "v1" {
                ":id"
            } else {
                part
            }
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// The most this reads of one answer. A server on 0.17.0 or later keeps a sync page to a
/// few megabytes; an older one sends a folder someone just joined in one piece, however
/// big, so this is far above any real one and only stops a server sending without end.
const MAX_RESPONSE: u64 = 256 * 1024 * 1024;
/// The most this reads of an error's answer: a conflict carries a login, up to 2 MB.
const MAX_ERROR_BODY: u64 = 4 * 1024 * 1024;

/// Decodes a response body. Empty bodies (201, 204) decode as `()`.
fn read<T: DeserializeOwned>(result: Result<ureq::Response, ureq::Error>) -> Result<T, Failure> {
    let unexpected = |error: serde_json::Error| {
        Failure::Transport(format!("the server's answer couldn't be read: {error}"))
    };
    match result {
        Ok(response) => {
            let capacity = response
                .header("Content-Length")
                .and_then(|value| value.parse::<usize>().ok())
                .map_or(0, |len| len.min(16 * 1024 * 1024));
            let mut body = Vec::with_capacity(capacity);
            response
                .into_reader()
                .take(MAX_RESPONSE + 1)
                .read_to_end(&mut body)
                .map_err(|error| {
                    Failure::Transport(cut_off(&error, false).unwrap_or(CUT_OFF).into())
                })?;
            if body.len() as u64 > MAX_RESPONSE {
                return Err(Failure::Transport(
                    "the server's answer is too big to read".into(),
                ));
            }
            if body.iter().all(u8::is_ascii_whitespace) {
                serde_json::from_value(Value::Null).map_err(unexpected)
            } else {
                serde_json::from_slice(&body).map_err(unexpected)
            }
        }
        Err(ureq::Error::Status(code, response)) => {
            // An error is a line or two, or for a conflict the login as the server has it,
            // under the 2 MB a request can be; more isn't read.
            let mut body = Vec::new();
            let read = response
                .into_reader()
                .take(MAX_ERROR_BODY + 1)
                .read_to_end(&mut body);
            let body = match read {
                Ok(_) if body.len() as u64 <= MAX_ERROR_BODY => {
                    serde_json::from_slice(&body).unwrap_or(Value::Null)
                }
                _ => Value::Null,
            };
            Err(Failure::Status { code, body })
        }
        Err(ureq::Error::Transport(error)) => Err(Failure::Transport(no_answer(&error))),
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::net::{SocketAddr, TcpListener, TcpStream};

    use super::*;

    #[test]
    fn an_address_that_never_answers_doesnt_hold_up_connecting() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for connection in listener.incoming() {
                let mut connection = connection.unwrap();
                if connection.read(&mut [0; 4096]).unwrap_or(0) > 0 {
                    let answer =
                        b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}";
                    connection.write_all(answer).unwrap();
                }
            }
        });
        // 192.0.2.0/24 is set aside for documentation, so nothing there answers.
        let client = Client::looking_up(&format!("http://keys.test:{port}"), |server| {
            let port = server.rsplit(':').next().unwrap().parse().unwrap();
            Ok(vec![
                SocketAddr::from(([192, 0, 2, 1], port)),
                SocketAddr::from(([192, 0, 2, 2], port)),
                SocketAddr::from(([127, 0, 0, 1], port)),
            ])
        });
        for _ in 0..2 {
            let started = Instant::now();
            client.get::<Value>("/v1/health", &[]).unwrap();
            let took = started.elapsed();
            println!("connected in {} ms", took.as_millis());
            assert!(took < Duration::from_secs(4), "took {took:?}");
        }
    }

    #[test]
    fn request_times_leave_ids_out() {
        assert_eq!(without_ids("/v1/sync"), "/v1/sync");
        assert_eq!(
            without_ids("/v1/items/5f0c9a1e-4b2d-4c8e-9f1a-2b3c4d5e6f70/history"),
            "/v1/items/:id/history"
        );
        assert_eq!(
            without_ids("/v1/users/42/recovery"),
            "/v1/users/:id/recovery"
        );
    }

    #[test]
    fn only_https_or_this_computer_is_private() {
        for server in [
            "https://keys.example.com",
            "https://192.168.1.10:8443/",
            "HTTPS://Keys.Example.com",
            "http://localhost:8080",
            "http://LOCALHOST",
            "http://keystead.localhost:8080",
            "http://127.0.0.1:8080",
            "http://127.1.2.3",
            "http://[::1]:8080",
            " http://127.0.0.1:8080/ ",
        ] {
            assert!(private_connection(server), "{server}");
            assert!(check_server_address(server).is_ok(), "{server}");
        }
        for server in [
            "http://keys.example.com",
            "http://192.168.1.10:8080",
            "http://10.0.0.2",
            "http://[fe80::1]:8080",
            "http://localhost.example.com",
            "http://127.0.0.1.example.com",
            "http://user@127.0.0.1.evil.example",
        ] {
            assert!(!private_connection(server), "{server}");
            let error = check_server_address(server).unwrap_err().to_string();
            assert!(error.contains("only to https://"), "{server}: {error}");
        }
        for server in ["keys.example.com", "ftp://keys.example.com", "https://", ""] {
            assert!(!private_connection(server), "{server}");
            let error = check_server_address(server).unwrap_err().to_string();
            assert!(error.contains("starts with https://"), "{server}: {error}");
        }
    }

    /// What asking a server on this computer that does `with` each connection says.
    fn asked(with: impl Fn(TcpStream) + Send + 'static, wait: Duration) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let server = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || listener.incoming().flatten().for_each(with));
        said(&server, wait)
    }

    fn said(server: &str, wait: Duration) -> String {
        Client::new(server)
            .get_slowly::<Value>("/v1/health", &[], wait)
            .unwrap_err()
            .to_string()
    }

    #[test]
    fn a_lost_connection_is_said_in_plain_words() {
        let long = Duration::from_secs(10);

        // Nothing listens there any more.
        let gone = TcpListener::bind("127.0.0.1:0").unwrap();
        let nobody = format!("http://{}", gone.local_addr().unwrap());
        drop(gone);
        assert_eq!(said(&nobody, long), REFUSED);

        // Hangs up without a word, once it has the request, and part way through an answer.
        assert_eq!(asked(drop, long), CUT_OFF);
        let heard = |stream: &mut TcpStream| {
            let _ = stream.read(&mut [0; 4096]);
        };
        assert_eq!(asked(move |mut stream| heard(&mut stream), long), CUT_OFF);
        let half = move |mut stream: TcpStream| {
            heard(&mut stream);
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\n{");
        };
        assert_eq!(asked(half, long), CUT_OFF);

        // Never answers.
        let silent = |stream| std::mem::forget::<TcpStream>(stream);
        assert_eq!(asked(silent, Duration::from_millis(200)), TOO_SLOW);

        // No such name: `.invalid` never has an address.
        let lost = Client::looking_up("https://keys.invalid", |_| {
            Err(io::Error::other("failed to lookup address information"))
        });
        let error = lost.get::<Value>("/v1/health", &[]).unwrap_err();
        assert_eq!(error.to_string(), OFFLINE);

        // An https:// address where something else answers.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let server = format!("https://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let _ = stream.write_all(b"HTTP/1.1 400 Bad Request\r\n\r\n");
                heard(&mut stream);
            }
        });
        assert_eq!(
            said(&server, long),
            "couldn't connect to the server securely"
        );
    }

    #[test]
    fn a_bad_certificate_is_said_in_plain_words() {
        use rustls::CertificateError;
        for (error, why) in [
            (CertificateError::Expired, "has expired"),
            (CertificateError::NotValidYet, "date and time"),
            (CertificateError::Revoked, "revoked"),
            (CertificateError::NotValidForName, "another address"),
            (CertificateError::UnknownIssuer, "doesn't trust"),
        ] {
            let said = not_secure(&rustls::Error::InvalidCertificate(error));
            assert!(said.contains(why), "{said}");
        }
    }

    #[test]
    fn no_answer_is_told_from_a_refusal() {
        let lost = anyhow::Error::from(Failure::Transport(CUT_OFF.into())).context("couldn't save");
        assert!(is_no_answer(&lost));
        let refused = Failure::Status {
            code: 503,
            body: Value::Null,
        };
        assert!(!is_no_answer(&refused.into()));
        assert!(!is_no_answer(&anyhow::anyhow!("something else")));
    }

    /// Reaches real servers: run with `cargo test -p keystead-client -- --ignored`.
    #[test]
    #[ignore = "needs the internet"]
    fn certificates_are_checked_by_the_operating_system() {
        // A certificate the system trusts: the server answers, whatever it says.
        let answer = Client::new("https://example.com").get::<Value>("/v1/health", &[]);
        if let Err(Failure::Transport(error)) = answer {
            panic!("example.com: {error}");
        }
        for (bad, reason) in [
            ("https://self-signed.badssl.com", "doesn't trust"),
            ("https://expired.badssl.com", "has expired"),
            ("https://wrong.host.badssl.com", "another address"),
        ] {
            let answer = Client::new(bad).get::<Value>("/", &[]);
            let Err(Failure::Transport(why)) = answer else {
                panic!("{bad} was accepted");
            };
            assert!(why.contains(reason), "{bad}: {why}");
        }
    }
}
