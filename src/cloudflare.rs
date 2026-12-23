//! Optional Cloudflare `cf_clearance` cookie support and challenge detection.
//!
//! Some sources occasionally put up a Cloudflare challenge. When a user passes
//! the check in their own browser, they can store their `cf_clearance` cookie
//! (and the matching `User-Agent`) in `~/.config/ani-dl/cloudflare.json` so
//! `ani-dl` reuses that already-cleared session for the matching host.

use crate::settings;
use crate::store;
use anyhow::Result;
use reqwest::StatusCode;
use reqwest::blocking::{Client, RequestBuilder, Response};
use reqwest::header::{COOKIE, HeaderMap, HeaderValue, USER_AGENT};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(6);
const READ_TIMEOUT: Duration = Duration::from_secs(20);
const MAX_ATTEMPTS: usize = 3;
const BASE_BACKOFF: Duration = Duration::from_millis(400);
const MAX_JITTER_MS: u64 = 300;

const CHALLENGE_MARKERS: &[&str] = &[
    "cloudflare",
    "cf-ray",
    "cdn-cgi",
    "attention required",
    "just a moment",
    "checking your browser",
    "botblocker",
    "globus.studio",
];

const BOTBLOCKER_MARKERS: &[&str] = &["botblocker", "globus.studio"];

pub const CF_HELP: &str = "Cloudflare bloque cette source.\n  \
    Ouvre le site dans ton navigateur, passe la vérification, puis copie le cookie \
    « cf_clearance » et ton User-Agent dans ~/.config/ani-dl/cloudflare.json :\n  \
    {\"anime-sama.to\": {\"token\": \"VALEUR\", \"ua\": \"TON USER-AGENT\"}}";

/// User-supplied `cf_clearance` cookie and matching browser `User-Agent`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CfToken {
    pub token: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ua: Option<String>,
}

/// Per-host map of user-supplied `cf_clearance` entries (`cloudflare.json`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct CfStore(BTreeMap<String, CfToken>);

impl CfStore {
    /// Path to the Cloudflare cookie configuration file.
    pub fn path() -> PathBuf {
        settings::config_dir().join("cloudflare.json")
    }

    /// Load from disk, setting aside unreadable files with a warning.
    pub fn load(path: &Path) -> (Self, Option<String>) {
        store::load(path)
    }

    /// Read from disk without modifying or moving an unreadable file.
    pub fn read(path: &Path) -> Self {
        std::fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    /// Read from the default configuration path.
    pub fn read_default() -> Self {
        Self::read(&Self::path())
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        store::save(path, self)
    }

    /// Look up the entry for `url` (or bare host) by registrable host.
    pub fn get(&self, url: &str) -> Option<&CfToken> {
        let host = normalize_host(url);
        if host.is_empty() {
            return None;
        }
        self.0.get(&host)
    }

    /// Store or update the `cf_clearance` entry for `host_or_url`.
    pub fn set(&mut self, host_or_url: &str, token: impl Into<String>, ua: Option<String>) {
        let host = normalize_host(host_or_url);
        if host.is_empty() {
            return;
        }
        let token = clean_token(&token.into()).to_string();
        let ua = ua.map(|u| u.trim().to_string()).filter(|u| !u.is_empty());
        self.0.insert(host, CfToken { token, ua });
    }

    /// Whether a non-empty `cf_clearance` token is stored for `url`.
    pub fn has_token(&self, url: &str) -> bool {
        self.get(url)
            .is_some_and(|rec| !clean_token(&rec.token).is_empty())
    }

    /// Hosts currently configured with a non-empty token.
    pub fn hosts(&self) -> Vec<&str> {
        self.0
            .iter()
            .filter(|(_, rec)| !clean_token(&rec.token).is_empty())
            .map(|(host, _)| host.as_str())
            .collect()
    }

    /// Build `Cookie` / `User-Agent` headers for `url`, or an empty map.
    pub fn headers_for(&self, url: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        let Some(rec) = self.get(url) else {
            return headers;
        };
        let token = clean_token(&rec.token);
        if !token.is_empty()
            && let Ok(val) = HeaderValue::from_str(&format!("cf_clearance={token}"))
        {
            headers.insert(COOKIE, val);
        }
        if let Some(ua) = rec.ua.as_deref().map(str::trim).filter(|u| !u.is_empty())
            && let Ok(val) = HeaderValue::from_str(ua)
        {
            headers.insert(USER_AGENT, val);
        }
        headers
    }

    /// Attach stored `Cookie` / `User-Agent` headers to `req`, if present.
    pub fn apply(&self, url: &str, req: RequestBuilder) -> RequestBuilder {
        let headers = self.headers_for(url);
        if headers.is_empty() {
            req
        } else {
            req.headers(headers)
        }
    }
}

/// Registrable-ish host (last two labels): `coflix.cymru`, `anime-sama.to`.
/// IP literals and single-label hosts are returned as-is.
pub fn host_of(url: &str) -> String {
    let Ok(parsed) = reqwest::Url::parse(url) else {
        return String::new();
    };
    let Some(host) = parsed.host_str() else {
        return String::new();
    };
    let bare = host.trim_matches(['[', ']']);
    if bare.parse::<std::net::IpAddr>().is_ok() {
        bare.to_string()
    } else {
        registrable(host)
    }
}

fn normalize_host(host_or_url: &str) -> String {
    let trimmed = host_or_url.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let from_url = host_of(trimmed);
    if !from_url.is_empty() {
        return from_url;
    }
    host_of(&format!("https://{trimmed}"))
}

fn registrable(domain: &str) -> String {
    let domain = domain.trim_end_matches('.').to_ascii_lowercase();
    let parts: Vec<&str> = domain.split('.').filter(|p| !p.is_empty()).collect();
    if parts.len() >= 2 {
        parts[parts.len() - 2..].join(".")
    } else {
        domain
    }
}

/// Trim whitespace and keep only the cookie value if `"cf_clearance=..."` was pasted.
fn clean_token(raw: &str) -> &str {
    let trimmed = raw.trim();
    if trimmed.len() >= "cf_clearance=".len()
        && trimmed[.."cf_clearance=".len()].eq_ignore_ascii_case("cf_clearance=")
    {
        trimmed["cf_clearance=".len()..].trim()
    } else {
        trimmed
    }
}

/// Heuristic: does this HTTP response look like a Cloudflare/BotBlocker challenge?
pub fn is_blocked(status: StatusCode, headers: &HeaderMap, body: &str) -> bool {
    let code = status.as_u16();
    if code == 403
        && headers
            .get("server")
            .is_some_and(|s| s.as_bytes().eq_ignore_ascii_case(b"cloudflare"))
    {
        return true;
    }
    is_blocked_body(status, body)
}

/// Body-only variant for responses whose status/body have already been read.
pub fn is_blocked_body(status: StatusCode, body: &str) -> bool {
    let lower = body.to_ascii_lowercase();
    match status.as_u16() {
        403 | 429 | 503 => CHALLENGE_MARKERS.iter().any(|m| lower.contains(m)),
        // BotBlocker returns 200 with a challenge page.
        200 => BOTBLOCKER_MARKERS.iter().any(|m| lower.contains(m)),
        _ => false,
    }
}

/// Build a blocking HTTP client with fast-fail connect and read timeouts.
pub fn build_client() -> Result<Client> {
    Ok(Client::builder()
        .connect_timeout(CONNECT_TIMEOUT)
        .timeout(READ_TIMEOUT)
        .user_agent("ani-dl")
        .build()?)
}

/// Send a request, retrying transient transport failures with exponential
/// backoff and jitter. HTTP status responses (including 4xx/5xx) are returned
/// immediately without retrying.
pub fn send_with_retry(make_req: impl Fn() -> RequestBuilder) -> reqwest::Result<Response> {
    send_with_backoff(make_req, MAX_ATTEMPTS, BASE_BACKOFF, MAX_JITTER_MS)
}

fn send_with_backoff(
    make_req: impl Fn() -> RequestBuilder,
    attempts: usize,
    base: Duration,
    max_jitter_ms: u64,
) -> reqwest::Result<Response> {
    let attempts = attempts.max(1);
    let mut last_err = None;
    for attempt in 0..attempts {
        match make_req().send() {
            Ok(resp) => return Ok(resp),
            Err(err) => {
                let retryable = err.is_connect() || err.is_timeout() || err.is_request();
                last_err = Some(err);
                if !retryable || attempt + 1 >= attempts {
                    break;
                }
                let jitter = if max_jitter_ms > 0 {
                    let nanos = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .unwrap_or_default()
                        .subsec_nanos() as u64;
                    Duration::from_millis(nanos % max_jitter_ms)
                } else {
                    Duration::ZERO
                };
                let delay = base.saturating_mul(1u32 << attempt.min(5)) + jitter;
                thread::sleep(delay);
            }
        }
    }
    Err(last_err.expect("at least one attempt ran"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir::TestDir;
    use crate::test_server::{Response as TestResponse, serve};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn host_of_extracts_registrable_host_and_preserves_ips() {
        assert_eq!(host_of("https://anime-sama.to/catalogue/"), "anime-sama.to");
        assert_eq!(
            host_of("https://sub.coflix.cymru/films/123"),
            "coflix.cymru"
        );
        assert_eq!(host_of("https://ANIME-SAMA.XYZ./foo"), "anime-sama.xyz");
        assert_eq!(host_of("http://127.0.0.1:8080/test"), "127.0.0.1");
        assert_eq!(host_of("http://localhost:3000/"), "localhost");
        assert_eq!(host_of("not a url"), "");
    }

    #[test]
    fn headers_strip_cookie_prefix_and_include_user_agent() {
        let mut store = CfStore::default();
        store.set(
            "https://sub.anime-sama.to/page",
            "  cf_clearance=abc123  ",
            Some("  Mozilla/5.0 Test  ".into()),
        );
        assert!(store.has_token("https://anime-sama.to/catalogue/"));
        assert!(!store.has_token("https://other.example/"));
        assert_eq!(store.hosts(), ["anime-sama.to"]);

        let headers = store.headers_for("https://anime-sama.to/other");
        assert_eq!(headers.get(COOKIE).unwrap(), "cf_clearance=abc123");
        assert_eq!(headers.get(USER_AGENT).unwrap(), "Mozilla/5.0 Test");
    }

    #[test]
    fn store_round_trips_through_json() {
        let dir = TestDir::new();
        let path = dir.path().join("cloudflare.json");
        let mut store = CfStore::default();
        store.set("coflix.cymru", "tok_xyz", Some("UA/1.0".into()));
        store.save(&path).unwrap();

        let (loaded, warning) = CfStore::load(&path);
        assert_eq!(warning, None);
        assert_eq!(loaded, store);
    }

    #[test]
    fn detects_cloudflare_and_botblocker_challenges() {
        let mut cf_headers = HeaderMap::new();
        cf_headers.insert("server", HeaderValue::from_static("cloudflare"));

        assert!(is_blocked(StatusCode::FORBIDDEN, &cf_headers, "Forbidden"));
        assert!(is_blocked(
            StatusCode::FORBIDDEN,
            &HeaderMap::new(),
            "Attention Required! | Cloudflare"
        ));
        assert!(is_blocked(
            StatusCode::TOO_MANY_REQUESTS,
            &HeaderMap::new(),
            "Just a moment..."
        ));
        assert!(is_blocked(
            StatusCode::SERVICE_UNAVAILABLE,
            &HeaderMap::new(),
            "Checking your browser before accessing"
        ));
        assert!(is_blocked(
            StatusCode::OK,
            &HeaderMap::new(),
            "<script src='globus.studio/botblocker'></script>"
        ));
        assert!(!is_blocked(
            StatusCode::OK,
            &cf_headers,
            "<html>normal page</html>"
        ));
        assert!(!is_blocked(
            StatusCode::NOT_FOUND,
            &HeaderMap::new(),
            "Not Found"
        ));
    }

    #[test]
    fn apply_sends_cookie_and_user_agent_headers() {
        let base = serve(|req| {
            assert_eq!(req.header("cookie"), Some("cf_clearance=secret"));
            assert_eq!(req.header("user-agent"), Some("CustomBrowser/1.0"));
            TestResponse::new(200, "ok")
        });
        let mut store = CfStore::default();
        store.set(&base, "secret", Some("CustomBrowser/1.0".into()));
        let client = build_client().unwrap();
        let resp = send_with_backoff(
            || store.apply(&base, client.get(&base)),
            1,
            Duration::ZERO,
            0,
        )
        .unwrap();
        assert_eq!(resp.text().unwrap(), "ok");
    }

    #[test]
    fn retry_returns_http_errors_without_retrying() {
        let hits = Arc::new(AtomicUsize::new(0));
        let counter = hits.clone();
        let base = serve(move |_| {
            counter.fetch_add(1, Ordering::SeqCst);
            TestResponse::new(403, "blocked")
        });
        let client = build_client().unwrap();
        let resp = send_with_backoff(|| client.get(&base), 3, Duration::ZERO, 0).unwrap();
        assert_eq!(resp.status(), StatusCode::FORBIDDEN);
        assert_eq!(hits.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn retry_attempts_multiple_times_on_connection_failure() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        drop(listener);
        let url = format!("http://{addr}/");
        let client = Client::builder()
            .connect_timeout(Duration::from_millis(100))
            .timeout(Duration::from_millis(200))
            .build()
            .unwrap();
        let calls = AtomicUsize::new(0);
        let err = send_with_backoff(
            || {
                calls.fetch_add(1, Ordering::SeqCst);
                client.get(&url)
            },
            3,
            Duration::from_millis(1),
            0,
        )
        .unwrap_err();
        assert!(err.is_connect() || err.is_timeout() || err.is_request());
        assert_eq!(calls.load(Ordering::SeqCst), 3);
    }
}
