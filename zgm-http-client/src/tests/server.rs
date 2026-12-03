//! A server of HTTPS on 127.0.0.1 that answers every request alike and keeps what it received,
//! with its test authority; and a listener that only counts connections.

use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rcgen::{
    BasicConstraints, CertificateParams, CertifiedIssuer, DnType, ExtendedKeyUsagePurpose, IsCa,
    KeyPair, KeyUsagePurpose, SanType, date_time_ymd,
};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;

/// A test authority, made anew for every test, and a certificate it signed for 127.0.0.1.
pub(super) struct Authority {
    certificate: CertificateDer<'static>,
    server_certificate: CertificateDer<'static>,
    server_key: PrivatePkcs8KeyDer<'static>,
}

impl Authority {
    pub(super) fn new() -> Self {
        // Valid from yesterday to tomorrow: the system of a Mac refuses a certificate of a
        // server that is valid for longer than 825 days.
        let now = date_time_ymd(1970, 1, 1) + SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        let day = Duration::from_secs(24 * 60 * 60);

        let mut authority = CertificateParams::default();
        authority
            .distinguished_name
            .push(DnType::CommonName, "zgm-http-client test authority");
        authority.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        authority.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
        authority.not_before = now - day;
        authority.not_after = now + day;
        let authority =
            CertifiedIssuer::self_signed(authority, KeyPair::generate().unwrap()).unwrap();

        let mut server = CertificateParams::default();
        server
            .distinguished_name
            .push(DnType::CommonName, "127.0.0.1");
        server.subject_alt_names = vec![SanType::IpAddress([127, 0, 0, 1].into())];
        server.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
        server.key_usages = vec![KeyUsagePurpose::DigitalSignature];
        server.not_before = now - day;
        server.not_after = now + day;
        let server_key = KeyPair::generate().unwrap();
        let server_certificate = server.signed_by(&server_key, &authority).unwrap();

        Self {
            certificate: authority.der().clone(),
            server_certificate: server_certificate.der().clone(),
            server_key: PrivatePkcs8KeyDer::from(server_key.serialize_der()),
        }
    }

    /// The certificate of the authority, for the client to trust.
    pub(super) fn certificate(&self) -> &[u8] {
        &self.certificate
    }
}

/// What a server does with every request it has read.
pub(super) enum Answer {
    /// Writes these bytes, a whole answer of HTTP/1.1, and closes the connection.
    With(String),
    /// Closes the connection without answering.
    Close,
    /// Never answers.
    Never,
    /// Writes these bytes, the beginning of an answer, and waits for the client to hang up.
    Begin(String),
    /// Closes the connection before the greeting of TLS, so the client cannot connect and
    /// sends nothing.
    HangUp,
}

impl Answer {
    /// An answer of HTTP/1.1 with a status line such as `200 OK`, more header lines and a body.
    pub(super) fn of(status: &str, headers: &[&str], body: &str) -> Self {
        let mut answer = format!(
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n",
            body.len()
        );
        for header in headers {
            answer.push_str(header);
            answer.push_str("\r\n");
        }
        answer.push_str("\r\n");
        answer.push_str(body);
        Self::With(answer)
    }

    /// An answer of HTTP/1.1 with a status line such as `200 OK` and a body sent in pieces,
    /// with no `Content-Length`: its length comes out only while reading.
    pub(super) fn in_pieces(status: &str, pieces: &[&str]) -> Self {
        let mut answer =
            format!("HTTP/1.1 {status}\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n");
        for piece in pieces {
            answer.push_str(&format!("{:x}\r\n{piece}\r\n", piece.len()));
        }
        answer.push_str("0\r\n\r\n");
        Self::With(answer)
    }
}

/// A server of HTTPS on 127.0.0.1 with a certificate of a test authority.
pub(super) struct Server {
    address: SocketAddr,
    requests: Arc<Mutex<Vec<String>>>,
    hung_up: Arc<AtomicUsize>,
    connections: Arc<AtomicUsize>,
}

impl Server {
    /// A server that answers every connection alike.
    pub(super) async fn start(authority: &Authority, answer: Answer) -> Self {
        Self::answering(authority, vec![answer]).await
    }

    /// A server that answers its first connection with the first answer, its second with the
    /// second, and so on, and every one after the last with the last.
    pub(super) async fn answering(authority: &Authority, answers: Vec<Answer>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let config = rustls::ServerConfig::builder()
            .with_no_client_auth()
            .with_single_cert(
                vec![authority.server_certificate.clone()],
                PrivateKeyDer::Pkcs8(authority.server_key.clone_key()),
            )
            .unwrap();
        let acceptor = TlsAcceptor::from(Arc::new(config));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let hung_up = Arc::new(AtomicUsize::new(0));
        let connections = Arc::new(AtomicUsize::new(0));
        let answers = Arc::new(answers);

        let (received, counted, accepted) = (
            Arc::clone(&requests),
            Arc::clone(&hung_up),
            Arc::clone(&connections),
        );
        tokio::spawn(async move {
            while let Ok((connection, _)) = listener.accept().await {
                let number = accepted.fetch_add(1, Ordering::SeqCst);
                let (acceptor, received, counted, answers) = (
                    acceptor.clone(),
                    Arc::clone(&received),
                    Arc::clone(&counted),
                    Arc::clone(&answers),
                );
                tokio::spawn(async move {
                    let answer = &answers[number.min(answers.len() - 1)];
                    if let Answer::HangUp = answer {
                        return;
                    }
                    // A client that refuses the certificate ends here, with nothing received.
                    let Ok(mut connection) = acceptor.accept(connection).await else {
                        return;
                    };
                    let Some(request) = read_request(&mut connection).await else {
                        return;
                    };
                    received.lock().unwrap().push(request);
                    match answer {
                        Answer::With(bytes) => {
                            let _ = connection.write_all(bytes.as_bytes()).await;
                            let _ = connection.shutdown().await;
                        }
                        Answer::Close => {
                            let _ = connection.shutdown().await;
                        }
                        Answer::Never => std::future::pending().await,
                        Answer::Begin(bytes) => {
                            let _ = connection.write_all(bytes.as_bytes()).await;
                            // The client sends nothing more: what ends this read is its
                            // hanging up.
                            let _ = connection.read(&mut [0; 1]).await;
                            counted.fetch_add(1, Ordering::SeqCst);
                        }
                        Answer::HangUp => unreachable!("handled before the greeting of TLS"),
                    }
                });
            }
        });

        Self {
            address,
            requests,
            hung_up,
            connections,
        }
    }

    /// The address of a path on this server, e.g. `https://127.0.0.1:50123/token`.
    pub(super) fn address(&self, path: &str) -> String {
        format!("https://{}{path}", self.address)
    }

    /// The requests received so far, each whole: its line, its headers and its body.
    pub(super) fn requests(&self) -> Vec<String> {
        self.requests.lock().unwrap().clone()
    }

    /// The connections accepted so far, also those hung up on before TLS.
    pub(super) fn connections(&self) -> usize {
        self.connections.load(Ordering::SeqCst)
    }

    /// Waits, for at most 5 seconds, until a client has hung up on an answer begun with
    /// [`Answer::Begin`]; whether one did.
    pub(super) async fn hung_up(&self) -> bool {
        for _ in 0..500 {
            if self.hung_up.load(Ordering::SeqCst) > 0 {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        false
    }
}

/// A listener on 127.0.0.1 that counts the connections it accepts, and does nothing with them.
pub(super) struct Listener {
    address: SocketAddr,
    connections: Arc<AtomicUsize>,
}

impl Listener {
    pub(super) async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let connections = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&connections);
        tokio::spawn(async move {
            let mut held = Vec::new();
            while let Ok((connection, _)) = listener.accept().await {
                counted.fetch_add(1, Ordering::SeqCst);
                held.push(connection);
            }
        });
        Self {
            address,
            connections,
        }
    }

    /// The address of a path on this listener, with the given scheme, e.g.
    /// `http://127.0.0.1:50123/token`.
    pub(super) fn address(&self, scheme: &str, path: &str) -> String {
        format!("{scheme}://{}{path}", self.address)
    }

    pub(super) fn connections(&self) -> usize {
        self.connections.load(Ordering::SeqCst)
    }
}

/// Reads one request of HTTP/1.1: its head and as much body as its `Content-Length` says.
async fn read_request(connection: &mut (impl AsyncRead + Unpin)) -> Option<String> {
    let mut bytes = Vec::new();
    let mut buffer = [0; 4096];
    loop {
        let read = connection.read(&mut buffer).await.ok()?;
        if read == 0 {
            return None;
        }
        bytes.extend_from_slice(&buffer[..read]);
        let text = String::from_utf8_lossy(&bytes);
        let Some(end_of_head) = text.find("\r\n\r\n") else {
            continue;
        };
        let length = text[..end_of_head]
            .lines()
            .filter_map(|line| line.split_once(':'))
            .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
            .and_then(|(_, value)| value.trim().parse::<usize>().ok())
            .unwrap_or(0);
        let whole = end_of_head + 4 + length;
        if bytes.len() >= whole {
            return Some(String::from_utf8_lossy(&bytes[..whole]).into_owned());
        }
    }
}
