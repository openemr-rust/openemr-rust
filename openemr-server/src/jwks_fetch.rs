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
    tokio::time::timeout(TIMEOUT, get(uri, addresses))
        .await
        .map_err(|_| "timed out".to_owned())?
}

async fn get(uri: &str, addresses: &[IpAddr]) -> Result<Vec<u8>, String> {
    let target = target(uri).ok_or("not an https URL")?;
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    #[allow(
        deprecated,
        reason = "ring is the provider the tree already uses (sqlx, lettre); a key set is public"
    )]
    let provider = rustls::crypto::ring::default_provider();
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
    use super::*;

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
