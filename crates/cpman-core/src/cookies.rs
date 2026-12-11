//! A small cookie jar: enough of RFC 6265 to keep sessions across requests.
//!
//! The jar lives in `cookies.json` next to the workspace and is shared by the window, the CLI and
//! MCP, so a login made in the GUI is reused by an agent.

use serde::{Deserialize, Serialize};
use url::Url;

use crate::time::now_ms;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Cookie {
    pub name: String,
    pub value: String,
    /// Empty for host-only cookies, which are tracked by `host_only`.
    #[serde(default)]
    pub domain: String,
    #[serde(default = "default_path")]
    pub path: String,
    #[serde(default)]
    pub host_only: bool,
    #[serde(default)]
    pub secure: bool,
    #[serde(default)]
    pub http_only: bool,
    /// Unix milliseconds; `None` means a session cookie.
    #[serde(default)]
    pub expires_at_ms: Option<u64>,
}

fn default_path() -> String {
    "/".to_string()
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CookieJar {
    #[serde(default)]
    pub cookies: Vec<Cookie>,
}

impl CookieJar {
    pub fn is_empty(&self) -> bool {
        self.cookies.is_empty()
    }

    pub fn len(&self) -> usize {
        self.cookies.len()
    }

    pub fn clear(&mut self) {
        self.cookies.clear();
    }

    /// Removes matching cookies; with no domain, every cookie of that name goes.
    pub fn remove(&mut self, name: &str, domain: Option<&str>) -> usize {
        let before = self.cookies.len();
        self.cookies.retain(|cookie| {
            !(cookie.name == name
                && domain.is_none_or(|domain| cookie.effective_domain() == domain))
        });
        before - self.cookies.len()
    }

    /// The `Cookie` header value for a URL, or `None` when nothing matches.
    pub fn header_for(&self, url: &str) -> Option<String> {
        let parsed = Url::parse(url).ok()?;
        let host = parsed.host_str()?;
        let path = if parsed.path().is_empty() {
            "/"
        } else {
            parsed.path()
        };
        let secure = parsed.scheme() == "https";
        let now = now_ms();

        let mut matching: Vec<&Cookie> = self
            .cookies
            .iter()
            .filter(|cookie| cookie.matches(host, path, secure, now))
            .collect();
        if matching.is_empty() {
            return None;
        }
        // More specific paths first, as browsers do.
        matching.sort_by_key(|cookie| std::cmp::Reverse(cookie.path.len()));
        Some(
            matching
                .iter()
                .map(|cookie| format!("{}={}", cookie.name, cookie.value))
                .collect::<Vec<_>>()
                .join("; "),
        )
    }

    /// Stores the raw `Set-Cookie` values returned by a response.
    pub fn store_from_response(&mut self, url: &str, set_cookies: &[String]) {
        let Ok(parsed) = Url::parse(url) else {
            return;
        };
        let Some(host) = parsed.host_str().map(str::to_string) else {
            return;
        };
        let default_path = default_cookie_path(parsed.path());
        let secure_transport = parsed.scheme() == "https";
        for raw in set_cookies {
            if let Some(cookie) = parse_set_cookie(raw, &host, &default_path, secure_transport) {
                self.upsert(cookie);
            }
        }
    }

    fn upsert(&mut self, cookie: Cookie) {
        if let Some(existing) = self.cookies.iter_mut().find(|existing| {
            existing.name == cookie.name
                && existing.effective_domain() == cookie.effective_domain()
                && existing.path == cookie.path
        }) {
            *existing = cookie;
        } else {
            self.cookies.push(cookie);
        }
    }
}

impl Cookie {
    /// Host-only cookies are keyed by the exact host; domain cookies by their domain.
    pub fn effective_domain(&self) -> &str {
        if self.host_only {
            &self.domain
        } else {
            &self.domain
        }
    }

    fn expired(&self, now: u64) -> bool {
        self.expires_at_ms.is_some_and(|expires| expires <= now)
    }

    fn matches(&self, host: &str, request_path: &str, secure_transport: bool, now: u64) -> bool {
        if self.expired(now) {
            return false;
        }
        if self.secure && !secure_transport {
            return false;
        }
        let domain_ok = if self.host_only {
            host.eq_ignore_ascii_case(&self.domain)
        } else {
            host.eq_ignore_ascii_case(&self.domain)
                || host
                    .to_ascii_lowercase()
                    .ends_with(&format!(".{}", self.domain.to_ascii_lowercase()))
        };
        if !domain_ok {
            return false;
        }
        path_matches(request_path, &self.path)
    }
}

fn path_matches(request_path: &str, cookie_path: &str) -> bool {
    if request_path == cookie_path {
        return true;
    }
    if !request_path.starts_with(cookie_path) {
        return false;
    }
    cookie_path.ends_with('/') || request_path.as_bytes().get(cookie_path.len()) == Some(&b'/')
}

/// RFC 6265 default-path: everything up to, but not including, the last `/`.
fn default_cookie_path(path: &str) -> String {
    if !path.starts_with('/') {
        return "/".to_string();
    }
    match path.rfind('/') {
        Some(0) | None => "/".to_string(),
        Some(index) => path[..index].to_string(),
    }
}

fn parse_set_cookie(
    raw: &str,
    host: &str,
    default_path: &str,
    secure_transport: bool,
) -> Option<Cookie> {
    let mut parts = raw.split(';');
    let pair = parts.next()?.trim();
    let (name, value) = pair.split_once('=')?;
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    let mut cookie = Cookie {
        name: name.to_string(),
        value: value.trim().to_string(),
        domain: host.to_string(),
        path: default_path.to_string(),
        host_only: true,
        secure: false,
        http_only: false,
        expires_at_ms: None,
    };

    let mut max_age: Option<i64> = None;
    let mut expires: Option<u64> = None;
    for attribute in parts {
        let attribute = attribute.trim();
        let (key, value) = match attribute.split_once('=') {
            Some((key, value)) => (key.trim(), value.trim()),
            None => (attribute, ""),
        };
        match key.to_ascii_lowercase().as_str() {
            "domain" if !value.is_empty() => {
                let domain = value.trim_start_matches('.').to_ascii_lowercase();
                if domain.is_empty() || !host_matches_domain(host, &domain) {
                    return None;
                }
                cookie.domain = domain;
                cookie.host_only = false;
            }
            "path" if value.starts_with('/') => cookie.path = value.to_string(),
            "secure" => cookie.secure = true,
            "httponly" => cookie.http_only = true,
            "max-age" => max_age = value.parse::<i64>().ok(),
            "expires" => expires = parse_http_date(value),
            _ => {}
        }
    }

    // Secure cookies may only be set over TLS, and a cookie for an insecure transport cannot be
    // secure. Both rules are enforced by browsers; mirror them.
    if cookie.secure && !secure_transport {
        return None;
    }

    cookie.expires_at_ms = match max_age {
        Some(seconds) if seconds <= 0 => {
            // Expired immediately: deleting the cookie is the caller's job.
            return None;
        }
        Some(seconds) => Some(now_ms() + (seconds as u64) * 1000),
        None => expires,
    };
    Some(cookie)
}

fn host_matches_domain(host: &str, domain: &str) -> bool {
    let host = host.to_ascii_lowercase();
    let domain = domain.to_ascii_lowercase();
    host == domain || host.ends_with(&format!(".{domain}"))
}

/// Parses `Wed, 21 Oct 2015 07:28:00 GMT` (the only date format cookies use in practice).
fn parse_http_date(value: &str) -> Option<u64> {
    let value = value.trim();
    let comma = value.find(',')?;
    let rest = value[comma + 1..].trim();
    let mut parts = rest.split_whitespace();
    let day: u32 = parts.next()?.parse().ok()?;
    let month = match parts.next()? {
        "Jan" => 1,
        "Feb" => 2,
        "Mar" => 3,
        "Apr" => 4,
        "May" => 5,
        "Jun" => 6,
        "Jul" => 7,
        "Aug" => 8,
        "Sep" => 9,
        "Oct" => 10,
        "Nov" => 11,
        "Dec" => 12,
        _ => return None,
    };
    let year: i64 = parts.next()?.parse().ok()?;
    let time = parts.next()?;
    let mut clock = time.split(':');
    let hour: i64 = clock.next()?.parse().ok()?;
    let minute: i64 = clock.next()?.parse().ok()?;
    let second: i64 = clock.next()?.parse().ok()?;
    Some(crate::time::unix_ms_from_ymdhms(year, month, day, hour, minute, second))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stores_and_replays_a_session_cookie() {
        let mut jar = CookieJar::default();
        jar.store_from_response(
            "https://api.example.test/login",
            &["sid=abc123; Path=/; HttpOnly; Secure".to_string()],
        );
        assert_eq!(jar.header_for("https://api.example.test/users").as_deref(), Some("sid=abc123"));
        assert!(jar.header_for("http://api.example.test/users").is_none());
        assert!(jar.header_for("https://other.example.test/users").is_none());
    }

    #[test]
    fn applies_domain_and_path_rules() {
        let mut jar = CookieJar::default();
        jar.store_from_response(
            "https://api.example.test/login",
            &["token=xyz; Domain=example.test; Path=/api".to_string()],
        );
        assert_eq!(
            jar.header_for("https://api.example.test/api/items").as_deref(),
            Some("token=xyz")
        );
        assert!(jar.header_for("https://api.example.test/other").is_none());
        assert_eq!(
            jar.header_for("https://sub.example.test/api").as_deref(),
            Some("token=xyz")
        );
    }

    #[test]
    fn max_age_and_deletion() {
        let mut jar = CookieJar::default();
        jar.store_from_response(
            "http://example.test/",
            &["gone=1; Max-Age=3600; Path=/".to_string()],
        );
        assert_eq!(jar.len(), 1);
        assert!(jar.header_for("http://example.test/").is_some());
        jar.store_from_response(
            "http://example.test/",
            &["gone=; Max-Age=0; Path=/".to_string()],
        );
        assert_eq!(jar.len(), 1);
    }

    #[test]
    fn round_trips_json() {
        let mut jar = CookieJar::default();
        jar.store_from_response("http://example.test/", &["a=b; Path=/".to_string()]);
        let text = serde_json::to_string(&jar).unwrap();
        let back: CookieJar = serde_json::from_str(&text).unwrap();
        assert_eq!(back, jar);
    }
}
