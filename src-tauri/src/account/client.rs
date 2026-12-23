//! HTTP access to the account service (ADR-032): JSON over HTTPS with
//! rustls on ring and the operating system's root certificates (the same
//! TLS stack as the storage client), or, for the user's own server, exactly
//! the one certificate whose fingerprint they entered (ADR-080). Plain HTTP
//! only to a loopback address
//! (a development or test server). Redirects are never followed, so a
//! bearer token is never sent anywhere but the configured service.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use serde_json::Value;
use sha2::{Digest, Sha256};

/// A failed call: the HTTP status (0 when the service could not be
/// reached) and the service's error code and message. Never carries a
/// token or a secret.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HttpError {
    pub status: u16,
    pub code: String,
    pub message: String,
}

impl std::fmt::Display for HttpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.status == 0 {
            write!(
                f,
                "the account service could not be reached: {}",
                self.message
            )
        } else {
            write!(f, "{} ({}, HTTP {})", self.message, self.code, self.status)
        }
    }
}

fn is_loopback(host: &str) -> bool {
    host == "localhost"
        || host
            .trim_start_matches('[')
            .trim_end_matches(']')
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

/// Checks a service URL: `https://host[:port]`, or `http://` to a loopback
/// address only. Returns it without a trailing slash.
pub fn check_url(url: &str) -> Result<String, String> {
    let url = url.trim().trim_end_matches('/');
    let (scheme, rest) = url
        .split_once("://")
        .ok_or_else(|| "the account service URL must start with https://".to_owned())?;
    let host = rest
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .rsplit_once(':')
        .map_or(rest.split('/').next().unwrap_or(""), |(h, port)| {
            if port.bytes().all(|b| b.is_ascii_digit()) {
                h
            } else {
                rest
            }
        });
    match scheme {
        "https" if !host.is_empty() => Ok(url.to_owned()),
        "http" if is_loopback(host) => Ok(url.to_owned()),
        "http" => Err("the account service must be reached over HTTPS".into()),
        _ => Err("the account service URL must start with https://".into()),
    }
}

/// The port of a server on a NAS (`server/nas/compose.yaml`).
pub const OWN_SERVER_PORT: u16 = 8788;

/// The address of the user's own server as they may type it (`nas.local`,
/// `192.168.1.20`, `https://nas.local:8788`), as a URL [`check_url`]
/// accepts. Without a port, [`OWN_SERVER_PORT`] when a fingerprint goes
/// with it, else HTTPS' own.
pub fn own_server_url(typed: &str, pinned: bool) -> Result<String, String> {
    let typed = typed.trim();
    let invalid = || "this is not a server address, such as 192.168.1.20 or nas.local".to_owned();
    let with_scheme = if typed.contains("://") {
        typed.to_owned()
    } else {
        format!("https://{typed}")
    };
    let mut url = reqwest::Url::parse(&with_scheme).map_err(|_| invalid())?;
    if url.host_str().is_none_or(str::is_empty)
        || !url.username().is_empty()
        || url.password().is_some()
        || url.path() != "/"
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(invalid());
    }
    if pinned && url.scheme() == "https" && url.port().is_none() {
        url.set_port(Some(OWN_SERVER_PORT))
            .map_err(|()| invalid())?;
    }
    check_url(url.as_str())
}

/// A certificate's SHA-256 as the server shows it, whatever separates the
/// digits.
pub fn parse_fingerprint(typed: &str) -> Result<[u8; 32], String> {
    let invalid = || {
        "the fingerprint is 64 characters (0 to 9, A to F), as the server shows it in its log"
            .to_owned()
    };
    let digits: Vec<u8> = typed
        .chars()
        .filter(|c| !c.is_whitespace() && !matches!(c, '-' | ':'))
        .map(|c| c.to_digit(16).and_then(|d| u8::try_from(d).ok()))
        .collect::<Option<_>>()
        .ok_or_else(invalid)?;
    let bytes: Vec<u8> = digits
        .chunks(2)
        .map(|c| c.iter().fold(0, |a, d| a << 4 | d))
        .collect();
    if digits.len() != 64 {
        return Err(invalid());
    }
    bytes.try_into().map_err(|_| invalid())
}

/// Accepts exactly one certificate, by its SHA-256, whatever name, date or
/// issuer it carries; the handshake still proves the server holds its key.
#[derive(Debug)]
struct Pinned {
    sha256: [u8; 32],
    provider: Arc<rustls::crypto::CryptoProvider>,
    /// Set when a server showed another certificate, for a clear message.
    refused: Arc<AtomicBool>,
}

impl ServerCertVerifier for Pinned {
    fn verify_server_cert(
        &self,
        cert: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        if Sha256::digest(cert)[..] == self.sha256 {
            return Ok(ServerCertVerified::assertion());
        }
        self.refused.store(true, Ordering::SeqCst);
        Err(rustls::CertificateError::ApplicationVerificationFailure.into())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        let algorithms = &self.provider.signature_verification_algorithms;
        rustls::crypto::verify_tls12_signature(message, cert, dss, algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        let algorithms = &self.provider.signature_verification_algorithms;
        rustls::crypto::verify_tls13_signature(message, cert, dss, algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

fn pinned_tls_config(
    sha256: [u8; 32],
    refused: Arc<AtomicBool>,
) -> Result<rustls::ClientConfig, String> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    Ok(
        rustls::ClientConfig::builder_with_provider(Arc::clone(&provider))
            .with_safe_default_protocol_versions()
            .map_err(|e| e.to_string())?
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(Pinned {
                sha256,
                provider,
                refused,
            }))
            .with_no_client_auth(),
    )
}

pub struct Http {
    base: String,
    client: reqwest::Client,
    refused: Arc<AtomicBool>,
}

/// The TLS configuration of sotyware's own HTTPS clients (the account
/// service, updates): rustls on ring with the operating system's root
/// certificates. Never aws-lc-rs, never a process-wide default provider.
pub fn tls_config() -> Result<rustls::ClientConfig, String> {
    let mut roots = rustls::RootCertStore::empty();
    for cert in rustls_native_certs::load_native_certs().certs {
        let _ = roots.add(cert);
    }
    Ok(rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .map_err(|e| e.to_string())?
    .with_root_certificates(roots)
    .with_no_client_auth())
}

impl Http {
    pub fn new(base: &str) -> Result<Self, String> {
        Self::with(base, None)
    }

    /// A client of the user's own server, recognised by its certificate's
    /// SHA-256 alone, or with none like any other by the system's roots.
    pub fn with(base: &str, pin: Option<[u8; 32]>) -> Result<Self, String> {
        let base = check_url(base)?;
        let refused = Arc::new(AtomicBool::new(false));
        let tls = match pin {
            Some(pin) => pinned_tls_config(pin, Arc::clone(&refused))?,
            None => tls_config()?,
        };
        let client = reqwest::Client::builder()
            .use_preconfigured_tls(tls)
            .redirect(reqwest::redirect::Policy::none())
            // On the local network a server answers at once or is out of
            // reach (the computer is somewhere else).
            .connect_timeout(Duration::from_secs(if pin.is_some() { 4 } else { 10 }))
            .timeout(Duration::from_secs(30))
            .https_only(base.starts_with("https://"))
            .user_agent(concat!("sotyware/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Self {
            base,
            client,
            refused,
        })
    }

    pub fn base(&self) -> &str {
        &self.base
    }

    /// One call: the JSON body of a 2xx or 409 answer (with its status), or
    /// the error.
    pub async fn call(
        &self,
        method: &str,
        path: &str,
        token: Option<&str>,
        body: Option<Value>,
    ) -> Result<(u16, Value), HttpError> {
        self.call_within(method, path, token, body, None).await
    }

    /// [`call`](Self::call) that may take `limit` instead of the client's
    /// 30 seconds.
    pub async fn call_within(
        &self,
        method: &str,
        path: &str,
        token: Option<&str>,
        body: Option<Value>,
        limit: Option<Duration>,
    ) -> Result<(u16, Value), HttpError> {
        let method = reqwest::Method::from_bytes(method.as_bytes()).map_err(|e| HttpError {
            status: 0,
            code: "client".into(),
            message: e.to_string(),
        })?;
        let mut req = self.client.request(method, format!("{}{path}", self.base));
        if let Some(t) = token {
            req = req.bearer_auth(t);
        }
        if let Some(b) = body {
            req = req.json(&b);
        }
        if let Some(limit) = limit {
            req = req.timeout(limit);
        }
        let res = req.send().await.map_err(|e| {
            let other = self.refused.swap(false, Ordering::SeqCst);
            HttpError {
                status: 0,
                code: match (other, e.is_timeout()) {
                    (true, _) => "fingerprint",
                    (_, true) => "timeout",
                    _ => "network",
                }
                .into(),
                message: if other {
                    "the server at this address has another fingerprint than the one entered; nothing was sent to it".into()
                } else {
                    // reqwest's Display shows the URL (no token) and the cause.
                    e.without_url().to_string()
                },
            }
        })?;
        let status = res.status().as_u16();
        let value: Value = res.json().await.unwrap_or(Value::Null);
        if (200..300).contains(&status) || status == 409 {
            return Ok((status, value));
        }
        Err(HttpError {
            status,
            code: value["error"].as_str().unwrap_or("error").to_owned(),
            message: value["message"]
                .as_str()
                .unwrap_or("the account service refused the request")
                .to_owned(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_https_or_loopback_http_is_accepted() {
        assert_eq!(
            check_url("https://accounts.example.org/").as_deref(),
            Ok("https://accounts.example.org")
        );
        assert!(check_url("https://accounts.example.org:8443").is_ok());
        assert!(check_url("http://127.0.0.1:8787").is_ok());
        assert!(check_url("http://localhost:8787").is_ok());
        assert!(check_url("http://[::1]:8787").is_ok());
        assert!(check_url("http://accounts.example.org").is_err());
        assert!(check_url("http://10.0.0.1:8787").is_err());
        assert!(check_url("ftp://x").is_err());
        assert!(check_url("accounts.example.org").is_err());
    }

    #[test]
    fn an_own_servers_address_may_be_typed_short() {
        let url = |t, pinned| own_server_url(t, pinned);
        for typed in ["nas.local", " https://nas.local/ ", "nas.local:8788"] {
            assert_eq!(url(typed, true).as_deref(), Ok("https://nas.local:8788"));
        }
        assert_eq!(
            url("192.168.1.20:9443", true).as_deref(),
            Ok("https://192.168.1.20:9443")
        );
        assert_eq!(
            url("[fd00::2]", true).as_deref(),
            Ok("https://[fd00::2]:8788")
        );
        // With a public certificate, HTTPS' own port.
        assert_eq!(
            url("accounts.example.org", false).as_deref(),
            Ok("https://accounts.example.org")
        );
        for typed in [
            "",
            "http://192.168.1.20",
            "nas.local/x",
            "a@nas.local",
            "ftp://nas",
        ] {
            assert!(url(typed, true).is_err(), "{typed}");
        }
    }

    #[test]
    fn a_fingerprint_is_64_hex_digits_however_they_are_grouped() {
        let plain = "0123456789abcdef".repeat(4);
        let grouped = ["0123-4567-89AB-CDEF"; 4].join("-");
        let want = parse_fingerprint(&plain).unwrap();
        assert_eq!(want[..3], [0x01, 0x23, 0x45]);
        assert_eq!(parse_fingerprint(&format!(" {grouped}\n")), Ok(want));
        for bad in [
            "",
            &plain[1..],
            &format!("{plain}0"),
            &plain.replace('a', "g"),
        ] {
            assert!(parse_fingerprint(bad).is_err(), "{bad}");
        }
    }
}
