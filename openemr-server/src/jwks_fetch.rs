//! Fetching a client's `jwks_uri` (`AC4.117`): over HTTPS only, to the
//! addresses its check resolved (so a second lookup cannot send it
//! elsewhere), redirects not followed, at most 262,144 bytes, within ten
//! seconds.

use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use http_body_util::{BodyExt as _, Empty, Limited};
use hyper::body::Bytes;
use hyper_util::rt::TokioIo;
use rustls::pki_types::ServerName;

/// The largest key set read (`JsonWebKeySet::MAX_JWKS_BYTES`).
pub const MAX_JWKS_BYTES: usize = 262_144;

const TIMEOUT: Duration = Duration::from_secs(10);

/// Where an `https` URL points.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    /// The host, without brackets.
    pub host: String,
    /// The port, 443 unless given.
    pub port: u16,
    /// The path and query, `/` when empty.
    pub path: String,
}

/// The target of `uri`, an `https` URL without userinfo.
#[must_use]
pub fn target(uri: &str) -> Option<Target> {
    let uri = uri.trim();
    let rest = uri
        .get(..8)
        .filter(|s| s.eq_ignore_ascii_case("https://"))
        .map(|_| &uri[8..])?;
    let rest = rest.split('#').next().unwrap_or_default();
    let end = rest.find(['/', '?']).unwrap_or(rest.len());
    let (authority, path) = rest.split_at(end);
    if authority.contains('@') {
        return None;
    }
    let (host, port) = if let Some(bracketed) = authority.strip_prefix('[') {
        let (host, after) = bracketed.split_once(']')?;
        let port = match after.strip_prefix(':') {
            Some(port) => port.parse().ok()?,
            None if after.is_empty() => 443,
            None => return None,
        };
        (host.to_owned(), port)
    } else {
        match authority.split_once(':') {
            Some((host, port)) => (host.to_owned(), port.parse().ok()?),
            None => (authority.to_owned(), 443),
        }
    };
    if host.is_empty() {
        return None;
    }
    let path = if path.starts_with('/') {
        path.to_owned()
    } else {
        format!("/{path}")
    };
    Some(Target { host, port, path })
}

/// The body of `uri`, fetched from one of `addresses`.
///
/// # Errors
///
/// Why it could not be had; never the body.
pub async fn fetch(uri: &str, addresses: &[IpAddr]) -> Result<Vec<u8>, String> {
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    within(TIMEOUT, uri, addresses, roots).await
}

/// `get`, given up after `limit`.
async fn within(
    limit: Duration,
    uri: &str,
    addresses: &[IpAddr],
    roots: rustls::RootCertStore,
) -> Result<Vec<u8>, String> {
    tokio::time::timeout(limit, get(uri, addresses, roots))
        .await
        .map_err(|_| "timed out".to_owned())?
}

/// The body of `uri`, from a server whose certificate one of `roots` signed.
async fn get(
    uri: &str,
    addresses: &[IpAddr],
    roots: rustls::RootCertStore,
) -> Result<Vec<u8>, String> {
    let target = target(uri).ok_or("not an https URL")?;
    let provider = rustls::crypto::aws_lc_rs::default_provider();
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(provider))
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .with_root_certificates(roots)
        .with_no_client_auth();
    let connector = tokio_rustls::TlsConnector::from(Arc::new(config));
    let name = ServerName::try_from(target.host.clone()).map_err(|e| e.to_string())?;
    let mut tcp = None;
    let mut last = "no address to connect to".to_owned();
    for ip in addresses {
        match tokio::net::TcpStream::connect(SocketAddr::new(*ip, target.port)).await {
            Ok(stream) => {
                tcp = Some(stream);
                break;
            }
            Err(error) => last = error.to_string(),
        }
    }
    let tcp = tcp.ok_or(last)?;
    let tls = connector
        .connect(name, tcp)
        .await
        .map_err(|e| e.to_string())?;
    let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(tls))
        .await
        .map_err(|e| e.to_string())?;
    tokio::spawn(async move {
        let _ = connection.await;
    });
    let host = if target.host.contains(':') {
        format!("[{}]", target.host)
    } else {
        target.host.clone()
    };
    let host = if target.port == 443 {
        host
    } else {
        format!("{host}:{}", target.port)
    };
    let request = hyper::Request::get(target.path.as_str())
        .header(hyper::header::HOST, host)
        .header(hyper::header::USER_AGENT, "OpenEMR")
        .header(hyper::header::ACCEPT, "application/json")
        .body(Empty::<Bytes>::new())
        .map_err(|e| e.to_string())?;
    let response = sender
        .send_request(request)
        .await
        .map_err(|e| e.to_string())?;
    if !response.status().is_success() {
        return Err(format!("status {}", response.status()));
    }
    let body = Limited::new(response.into_body(), MAX_JWKS_BYTES)
        .collect()
        .await
        .map_err(|_| "the key set could not be read within the size limit".to_owned())?;
    Ok(body.to_bytes().to_vec())
}

#[cfg(test)]
mod tests {
    use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

    use super::*;

    const HERE: IpAddr = IpAddr::V4(std::net::Ipv4Addr::LOCALHOST);

    /// One DER value: its tag, its length, and its parts.
    fn der(tag: u8, parts: &[&[u8]]) -> Vec<u8> {
        let body = parts.concat();
        let length = match u8::try_from(body.len()) {
            Ok(short @ 0..=127) => vec![short],
            Ok(long) => vec![0x81, long],
            Err(_) => [
                vec![0x82],
                u16::try_from(body.len())
                    .expect("short")
                    .to_be_bytes()
                    .to_vec(),
            ]
            .concat(),
        };
        [vec![tag], length, body].concat()
    }

    /// A certificate for `name` that signs itself, with its key (PKCS#8).
    fn certificate(name: &str) -> (CertificateDer<'static>, PrivatePkcs8KeyDer<'static>) {
        use p256::ecdsa::signature::Signer as _;
        use p256::ecdsa::{Signature, SigningKey};

        const SECRET: [u8; 32] = [0x17; 32];
        let key = SigningKey::from_slice(&SECRET).expect("key");
        let point = key.verifying_key().to_sec1_point(false);
        let point = der(0x03, &[&[0], point.as_bytes()]);
        // id-ecPublicKey on prime256v1; ecdsa-with-SHA256; commonName; subjectAltName.
        let curve = der(
            0x30,
            &[
                &der(0x06, &[&[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01]]),
                &der(0x06, &[&[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07]]),
            ],
        );
        let signed_with = der(
            0x30,
            &[&der(
                0x06,
                &[&[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x02]],
            )],
        );
        let common_name = [der(0x06, &[&[0x55, 0x04, 0x03]]), der(0x0c, &[b"test"])].concat();
        let who = der(0x30, &[&der(0x31, &[&der(0x30, &[&common_name])])]);
        let valid = der(
            0x30,
            &[
                &der(0x17, &[b"260101000000Z"]),
                &der(0x18, &[b"21000101000000Z"]),
            ],
        );
        let names = der(0x04, &[&der(0x30, &[&der(0x82, &[name.as_bytes()])])]);
        let names = der(0x30, &[&der(0x06, &[&[0x55, 0x1d, 0x11]]), &names]);
        let certified = der(
            0x30,
            &[
                &der(0xa0, &[&der(0x02, &[&[2]])]),
                &der(0x02, &[&[1]]),
                &signed_with,
                &who,
                &valid,
                &who,
                &der(0x30, &[&curve, &point]),
                &der(0xa3, &[&der(0x30, &[&names])]),
            ],
        );
        let signature: Signature = key.sign(&certified);
        let signature = der(0x03, &[&[0], signature.to_der().as_bytes()]);
        let secret = der(
            0x30,
            &[
                &der(0x02, &[&[1]]),
                &der(0x04, &[&SECRET]),
                &der(0xa1, &[&point]),
            ],
        );
        (
            der(0x30, &[&certified, &signed_with, &signature]).into(),
            der(0x30, &[&der(0x02, &[&[0]]), &curve, &der(0x04, &[&secret])]).into(),
        )
    }

    /// A server of one request, certified for `keys.example` and answering
    /// `answer`; what it was asked, and the roots that trust it.
    async fn server(
        answer: Vec<u8>,
    ) -> (
        u16,
        tokio::task::JoinHandle<Option<String>>,
        rustls::RootCertStore,
    ) {
        let (certificate, key) = certificate("keys.example");
        let mut roots = rustls::RootCertStore::empty();
        roots.add(certificate.clone()).expect("a root");
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let config = rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .expect("versions")
            .with_no_client_auth()
            .with_single_cert(vec![certificate], key.into())
            .expect("a certificate");
        let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
        let listener = tokio::net::TcpListener::bind((HERE, 0))
            .await
            .expect("listen");
        let port = listener.local_addr().expect("address").port();
        let asked = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.expect("accept");
            let mut stream = acceptor.accept(stream).await.ok()?;
            let mut asked = Vec::new();
            while !asked.ends_with(b"\r\n\r\n") {
                asked.push(stream.read_u8().await.ok()?);
            }
            // The client may hang up before a body that is too long ends.
            let _ = stream.write_all(&answer).await;
            let _ = stream.shutdown().await;
            Some(String::from_utf8(asked).expect("text"))
        });
        (port, asked, roots)
    }

    fn answer(head: &str, body: &[u8]) -> Vec<u8> {
        let head = format!("HTTP/1.1 {head}\r\ncontent-length: {}\r\n\r\n", body.len());
        [head.as_bytes(), body].concat()
    }

    /// `AC4.117`: over HTTPS, to the addresses given, as the URL says.
    #[tokio::test]
    async fn a_key_set_is_fetched() {
        let (port, asked, roots) = server(answer("200 OK", b"{\"keys\":[]}")).await;
        let uri = format!("https://keys.example:{port}/a/jwks.json?x=1#part");
        // An address where nothing answers is passed over.
        let addresses = [IpAddr::V6(std::net::Ipv6Addr::LOCALHOST), HERE];
        let got = within(TIMEOUT, &uri, &addresses, roots).await;
        assert_eq!(got, Ok(b"{\"keys\":[]}".to_vec()));
        let asked = asked.await.expect("asked").expect("a request");
        assert!(
            asked.starts_with("GET /a/jwks.json?x=1 HTTP/1.1\r\n"),
            "{asked}"
        );
        assert!(
            asked.contains(&format!("host: keys.example:{port}\r\n")),
            "{asked}"
        );
    }

    /// `AC4.117`: a redirect is not followed, nor any other answer believed.
    #[tokio::test]
    async fn only_a_success_is_a_key_set() {
        for (head, reason) in [
            (
                "302 Found\r\nlocation: https://127.0.0.1/",
                "status 302 Found",
            ),
            ("404 Not Found", "status 404 Not Found"),
            (
                "500 Internal Server Error",
                "status 500 Internal Server Error",
            ),
        ] {
            let (port, _, roots) = server(answer(head, b"{\"keys\":[]}")).await;
            let uri = format!("https://keys.example:{port}/");
            assert_eq!(
                within(TIMEOUT, &uri, &[HERE], roots).await,
                Err(reason.to_owned())
            );
        }
    }

    /// `AC4.117`: at most 262,144 bytes, whether the length is told or not.
    #[tokio::test]
    async fn a_key_set_has_a_most_size() {
        let most = vec![b' '; MAX_JWKS_BYTES];
        let over = vec![b' '; MAX_JWKS_BYTES + 1];
        let untold = [b"HTTP/1.1 200 OK\r\n\r\n".as_slice(), &over].concat();
        let refused = Err("the key set could not be read within the size limit".to_owned());
        for (sent, expected) in [
            (answer("200 OK", &most), Ok(most.len())),
            (answer("200 OK", &over), refused.clone()),
            (untold, refused),
        ] {
            let (port, _, roots) = server(sent).await;
            let uri = format!("https://keys.example:{port}/");
            let got = within(TIMEOUT, &uri, &[HERE], roots).await;
            assert_eq!(got.map(|body| body.len()), expected);
        }
    }

    /// `AC4.117`: a server is believed only with a certificate for the
    /// host's name, signed by a trusted root, and is asked nothing before.
    #[tokio::test]
    async fn a_server_shows_who_it_is() {
        let (port, asked, roots) = server(answer("200 OK", b"{}")).await;
        let other = format!("https://other.example:{port}/");
        let error = within(TIMEOUT, &other, &[HERE], roots)
            .await
            .expect_err("the name");
        assert!(error.contains("not valid for name"), "{error}");
        assert_eq!(asked.await.expect("ended"), None);
        // The public roots, which production trusts, did not sign it.
        let (port, asked, _) = server(answer("200 OK", b"{}")).await;
        let uri = format!("https://keys.example:{port}/");
        let error = fetch(&uri, &[HERE]).await.expect_err("the root");
        assert!(error.contains("UnknownIssuer"), "{error}");
        assert_eq!(asked.await.expect("ended"), None);
    }

    /// `AC4.117`: a server that never answers is given up.
    #[tokio::test]
    async fn a_fetch_ends() {
        let silent = tokio::net::TcpListener::bind((HERE, 0))
            .await
            .expect("listen");
        let port = silent.local_addr().expect("address").port();
        let uri = format!("https://keys.example:{port}/");
        let roots = rustls::RootCertStore::empty();
        let limit = Duration::from_millis(50);
        let got = within(limit, &uri, &[HERE], roots).await;
        assert_eq!(got, Err("timed out".to_owned()));
        assert_eq!(TIMEOUT, Duration::from_secs(10));
    }

    #[tokio::test]
    async fn a_key_set_that_cannot_be_had_says_why() {
        let here = IpAddr::from([127, 0, 0, 1]);
        assert_eq!(
            fetch("http://keys.example/", &[here]).await,
            Err("not an https URL".to_owned())
        );
        assert_eq!(
            fetch("https://keys.example/", &[]).await,
            Err("no address to connect to".to_owned())
        );
        // A server that does not speak TLS is given nothing and not believed.
        let server = tokio::net::TcpListener::bind((here, 0))
            .await
            .expect("listen");
        let port = server.local_addr().expect("address").port();
        let answer = tokio::spawn(async move {
            use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
            let (mut stream, _) = server.accept().await.expect("accept");
            let mut hello = [0; 512];
            let read = stream.read(&mut hello).await.expect("read");
            let _ = stream
                .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\n{}")
                .await;
            hello[..read].to_vec()
        });
        let uri = format!("https://keys.example:{port}/secret-path");
        assert!(fetch(&uri, &[here]).await.is_err());
        let sent = answer.await.expect("answered");
        assert_eq!(sent.first(), Some(&22), "a TLS handshake");
        assert!(!sent.windows(11).any(|w| w == b"secret-path"));
        // Nothing listens there now: the reason is the last address's.
        assert!(fetch(&uri, &[here]).await.is_err());
    }

    #[test]
    fn targets_are_read_from_https_urls() {
        assert_eq!(
            target("https://keys.example/a/jwks.json?x=1#f"),
            Some(Target {
                host: "keys.example".into(),
                port: 443,
                path: "/a/jwks.json?x=1".into()
            })
        );
        assert_eq!(
            target("HTTPS://[2001:db8::1]:8443"),
            Some(Target {
                host: "2001:db8::1".into(),
                port: 8443,
                path: "/".into()
            })
        );
        assert_eq!(
            target("https://keys.example?q").map(|t| t.path),
            Some("/?q".into())
        );
        assert_eq!(target("http://keys.example/"), None);
        assert_eq!(target("https://u@keys.example/"), None);
        assert_eq!(target("https://keys.example:x/"), None);
    }
}
