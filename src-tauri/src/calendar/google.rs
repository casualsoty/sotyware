//! Google's OAuth token endpoint and Calendar API v3 over HTTPS (ADR-064):
//! rustls on ring with the operating system's root certificates, as every
//! sotyware HTTPS client (`account::client::tls_config`). Redirects are
//! never followed, so a token is never sent anywhere but where it was
//! meant to go. Plain HTTP only to a loopback address (tests).

use std::time::Duration;

use serde_json::Value;
use zeroize::Zeroizing;

use super::model::{encode, form};

/// Where Google is and who sotyware is to it.
#[derive(Clone, Debug)]
pub struct GoogleConfig {
    /// The OAuth client of type "Desktop app" in the maintainer's Google
    /// Cloud project. Google treats a desktop client's secret as public
    /// (it ships in every copy); PKCE protects the sign-in.
    pub client_id: String,
    pub client_secret: String,
    pub auth_url: String,
    pub token_url: String,
    pub revoke_url: String,
    pub api_url: String,
}

const AUTH_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
const REVOKE_URL: &str = "https://oauth2.googleapis.com/revoke";
const API_URL: &str = "https://www.googleapis.com/calendar/v3";

/// The client compiled into this build (`SOTYWARE_GOOGLE_CLIENT_ID` and
/// `SOTYWARE_GOOGLE_CLIENT_SECRET` when it was built; the release workflow
/// sets them). Without them the calendar cannot be linked. Debug and
/// test-profile builds also take them, and Google's addresses, from the
/// environment when they start (tests, development).
pub fn configured() -> Option<GoogleConfig> {
    #[cfg(any(debug_assertions, feature = "test-profile"))]
    if let (Ok(id), Ok(secret)) = (
        std::env::var("SOTYWARE_GOOGLE_CLIENT_ID"),
        std::env::var("SOTYWARE_GOOGLE_CLIENT_SECRET"),
    ) && !id.is_empty()
    {
        let var = |name: &str, default: &str| {
            std::env::var(name)
                .ok()
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| default.to_owned())
        };
        return Some(GoogleConfig {
            client_id: id,
            client_secret: secret,
            auth_url: var("SOTYWARE_GOOGLE_AUTH_URL", AUTH_URL),
            token_url: var("SOTYWARE_GOOGLE_TOKEN_URL", TOKEN_URL),
            revoke_url: var("SOTYWARE_GOOGLE_REVOKE_URL", REVOKE_URL),
            api_url: var("SOTYWARE_GOOGLE_API_URL", API_URL),
        });
    }
    let id = option_env!("SOTYWARE_GOOGLE_CLIENT_ID").filter(|v| !v.is_empty())?;
    Some(GoogleConfig {
        client_id: id.to_owned(),
        client_secret: option_env!("SOTYWARE_GOOGLE_CLIENT_SECRET")
            .unwrap_or("")
            .to_owned(),
        auth_url: AUTH_URL.into(),
        token_url: TOKEN_URL.into(),
        revoke_url: REVOKE_URL.into(),
        api_url: API_URL.into(),
    })
}

/// A failed call: the HTTP status (0 when Google could not be reached, 1
/// when it did not answer in time) and Google's error code. Never a token
/// and never Google's own message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApiError {
    pub status: u16,
    pub code: String,
}

impl ApiError {
    fn transport(e: &reqwest::Error) -> Self {
        Self {
            status: if e.is_timeout() { 1 } else { 0 },
            code: if e.is_timeout() {
                "timeout".into()
            } else {
                "unreachable".into()
            },
        }
    }
}

/// What the token endpoint gives.
pub struct Tokens {
    pub access: Zeroizing<String>,
    pub expires_in: Duration,
    pub refresh: Option<Zeroizing<String>>,
}

pub struct Google {
    pub config: GoogleConfig,
    client: reqwest::Client,
}

fn loopback_http(url: &str) -> bool {
    url.strip_prefix("http://")
        .and_then(|rest| rest.split(['/', ':']).next())
        .is_some_and(|host| host == "127.0.0.1" || host == "localhost" || host == "[::1]")
}

impl Google {
    pub fn new(config: GoogleConfig) -> Result<Self, String> {
        for url in [
            &config.auth_url,
            &config.token_url,
            &config.revoke_url,
            &config.api_url,
        ] {
            if !url.starts_with("https://") && !loopback_http(url) {
                return Err(format!("Google's address {url} is not HTTPS"));
            }
        }
        let tls = crate::account::client::tls_config()?;
        let client = reqwest::Client::builder()
            .use_preconfigured_tls(tls)
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(30))
            .user_agent(concat!("sotyware/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Self { config, client })
    }

    async fn read(resp: reqwest::Response) -> Result<Option<Value>, ApiError> {
        let status = resp.status().as_u16();
        let text = resp.text().await.map_err(|e| ApiError::transport(&e))?;
        let body: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        if (200..300).contains(&status) {
            return Ok((!text.trim().is_empty()).then_some(body));
        }
        // OAuth errors (`{"error": "invalid_grant"}`) and API errors
        // (`{"error": {"status": "NOT_FOUND", "errors": [{"reason": …}]}}`).
        let code = body["error"]
            .as_str()
            .or(body["error"]["errors"][0]["reason"].as_str())
            .or(body["error"]["status"].as_str())
            .unwrap_or("")
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
            .take(64)
            .collect();
        Err(ApiError { status, code })
    }

    async fn token(&self, params: &[(&str, &str)]) -> Result<Tokens, ApiError> {
        let resp = self
            .client
            .post(&self.config.token_url)
            .header("content-type", "application/x-www-form-urlencoded")
            .body(form(params))
            .send()
            .await
            .map_err(|e| ApiError::transport(&e))?;
        let body = Self::read(resp).await?.unwrap_or(Value::Null);
        let access = body["access_token"].as_str().ok_or(ApiError {
            status: 200,
            code: "no_access_token".into(),
        })?;
        Ok(Tokens {
            access: Zeroizing::new(access.to_owned()),
            expires_in: Duration::from_secs(body["expires_in"].as_u64().unwrap_or(3_600)),
            refresh: body["refresh_token"]
                .as_str()
                .map(|r| Zeroizing::new(r.to_owned())),
        })
    }

    /// Exchanges the sign-in's code (with its PKCE verifier).
    pub async fn exchange(
        &self,
        code: &str,
        verifier: &str,
        redirect: &str,
    ) -> Result<Tokens, ApiError> {
        self.token(&[
            ("grant_type", "authorization_code"),
            ("code", code),
            ("code_verifier", verifier),
            ("redirect_uri", redirect),
            ("client_id", &self.config.client_id),
            ("client_secret", &self.config.client_secret),
        ])
        .await
    }

    /// A new access token for the link's refresh token.
    pub async fn refresh(&self, refresh: &str) -> Result<Tokens, ApiError> {
        self.token(&[
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh),
            ("client_id", &self.config.client_id),
            ("client_secret", &self.config.client_secret),
        ])
        .await
    }

    /// Asks Google to end the link (best effort: unlinking goes on here
    /// whatever it answers).
    pub async fn revoke(&self, token: &str) -> Result<(), ApiError> {
        let resp = self
            .client
            .post(&self.config.revoke_url)
            .header("content-type", "application/x-www-form-urlencoded")
            .body(form(&[("token", token)]))
            .send()
            .await
            .map_err(|e| ApiError::transport(&e))?;
        Self::read(resp).await.map(|_| ())
    }

    /// One Calendar API call. `path` is already encoded; `etag` goes in
    /// `If-Match`, so a change made meanwhile elsewhere fails with 412
    /// instead of being overwritten.
    pub async fn call(
        &self,
        access: &str,
        method: reqwest::Method,
        path: &str,
        etag: Option<&str>,
        body: Option<&Value>,
    ) -> Result<Option<Value>, ApiError> {
        let mut req = self
            .client
            .request(method, format!("{}{path}", self.config.api_url))
            .bearer_auth(access);
        if let Some(etag) = etag.filter(|e| !e.is_empty()) {
            req = req.header("if-match", etag);
        }
        if let Some(body) = body {
            req = req
                .header("content-type", "application/json")
                .body(body.to_string());
        }
        let resp = req.send().await.map_err(|e| ApiError::transport(&e))?;
        Self::read(resp).await
    }
}

/// `/calendars/{id}/events` and below, encoded.
pub fn events_path(calendar: &str, event: Option<&str>) -> String {
    match event {
        Some(e) => format!("/calendars/{}/events/{}", encode(calendar), encode(e)),
        None => format!("/calendars/{}/events", encode(calendar)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_cannot_leave_their_path_segment() {
        assert_eq!(
            events_path(
                "en.french#holiday@group.v.calendar.google.com",
                Some("a/../b?c")
            ),
            "/calendars/en.french%23holiday%40group.v.calendar.google.com/events/a%2F..%2Fb%3Fc"
        );
    }

    #[test]
    fn only_https_or_loopback_addresses_are_used() {
        let mut c = GoogleConfig {
            client_id: "id".into(),
            client_secret: String::new(),
            auth_url: AUTH_URL.into(),
            token_url: TOKEN_URL.into(),
            revoke_url: REVOKE_URL.into(),
            api_url: "http://127.0.0.1:9/calendar/v3".into(),
        };
        assert!(Google::new(c.clone()).is_ok());
        c.api_url = "http://example.com/calendar/v3".into();
        assert!(Google::new(c).is_err());
    }
}
