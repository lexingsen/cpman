//! Request signing and OAuth 2.0 token exchange.
//!
//! Everything here is deterministic and network-free except [`fetch_token`], which talks to the
//! token endpoint. `prepare` calls [`jwt_authorization`]; `http::send` calls
//! [`digest_authorization`] and [`aws_sigv4`]. The GUI and CLI call [`fetch_token`] from their
//! OAuth 2.0 editors.

use std::collections::HashMap;
use std::time::Duration;

use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine as _;
use hmac::{Hmac, Mac};
use md5::Md5;
use sha2::{Digest as _, Sha256, Sha384, Sha512, Sha512_256};
use url::Url;

use crate::model::{JwtAlgorithm, OAuth2ClientAuth, OAuth2Grant};

pub struct AwsCredentials<'a> {
    pub access_key: &'a str,
    pub secret_key: &'a str,
    pub session_token: &'a str,
    pub region: &'a str,
    pub service: &'a str,
}

// ---------------------------------------------------------------------------
// Small shared helpers
// ---------------------------------------------------------------------------

fn hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC accepts keys of any length");
    mac.update(data);
    mac.finalize().into_bytes().to_vec()
}

/// Collapses runs of whitespace in a header value and trims the ends.
fn normalize_header_value(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Replaces (case-insensitively) any existing header with `name`, then pushes the new one.
fn set_header(headers: &mut Vec<(String, String)>, name: &str, value: String) {
    headers.retain(|(existing, _)| !existing.eq_ignore_ascii_case(name));
    headers.push((name.to_string(), value));
}

// ---------------------------------------------------------------------------
// JWT (HS256 / HS384 / HS512)
// ---------------------------------------------------------------------------

/// An HS256/HS384/HS512 JWT built from a JSON claims object.
///
/// Returns the compact serialization (`header.payload.signature`). The caller prefixes it with
/// `Bearer` (or whatever the user configured) and puts it in `Authorization`.
pub fn jwt_authorization(
    algorithm: JwtAlgorithm,
    secret: &str,
    payload_json: &str,
) -> Result<String, String> {
    let mut payload: serde_json::Value = serde_json::from_str(payload_json)
        .map_err(|error| format!("JWT payload is not valid JSON: {error}"))?;

    {
        let object = payload
            .as_object_mut()
            .ok_or_else(|| "JWT payload must be a JSON object".to_string())?;
        if !object.contains_key("iat") {
            object.insert(
                "iat".to_string(),
                serde_json::Value::from(crate::time::now_ms() / 1000),
            );
        }
    }

    let header = serde_json::json!({
        "alg": algorithm.label(),
        "typ": "JWT",
    });

    let header_bytes = serde_json::to_vec(&header)
        .map_err(|error| format!("failed to serialize JWT header: {error}"))?;
    let payload_bytes = serde_json::to_vec(&payload)
        .map_err(|error| format!("failed to serialize JWT payload: {error}"))?;

    let header_part = URL_SAFE_NO_PAD.encode(header_bytes);
    let payload_part = URL_SAFE_NO_PAD.encode(payload_bytes);
    let signing_input = format!("{header_part}.{payload_part}");

    let signature = match algorithm {
        JwtAlgorithm::Hs256 => hmac_sha256(secret.as_bytes(), signing_input.as_bytes()),
        JwtAlgorithm::Hs384 => {
            let mut mac = Hmac::<Sha384>::new_from_slice(secret.as_bytes())
                .map_err(|error| error.to_string())?;
            mac.update(signing_input.as_bytes());
            mac.finalize().into_bytes().to_vec()
        }
        JwtAlgorithm::Hs512 => {
            let mut mac = Hmac::<Sha512>::new_from_slice(secret.as_bytes())
                .map_err(|error| error.to_string())?;
            mac.update(signing_input.as_bytes());
            mac.finalize().into_bytes().to_vec()
        }
    };

    Ok(format!(
        "{signing_input}.{}",
        URL_SAFE_NO_PAD.encode(signature)
    ))
}

// ---------------------------------------------------------------------------
// HTTP Digest
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DigestAlgorithm {
    Md5,
    Sha256,
    Sha512_256,
}

impl DigestAlgorithm {
    fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "md5" => Some(DigestAlgorithm::Md5),
            "sha-256" => Some(DigestAlgorithm::Sha256),
            "sha-512-256" => Some(DigestAlgorithm::Sha512_256),
            _ => None,
        }
    }

    fn label(self) -> &'static str {
        match self {
            DigestAlgorithm::Md5 => "MD5",
            DigestAlgorithm::Sha256 => "SHA-256",
            DigestAlgorithm::Sha512_256 => "SHA-512-256",
        }
    }

    fn hash_hex(self, data: &[u8]) -> String {
        match self {
            DigestAlgorithm::Md5 => hex_lower(Md5::digest(data).as_slice()),
            DigestAlgorithm::Sha256 => hex_lower(Sha256::digest(data).as_slice()),
            DigestAlgorithm::Sha512_256 => hex_lower(Sha512_256::digest(data).as_slice()),
        }
    }
}

/// Parses the `key=value` list of a `WWW-Authenticate` challenge.
///
/// Quoted values may contain commas, and `\"` / `\\` escapes are honoured.
fn parse_challenge_params(input: &str) -> Result<HashMap<String, String>, String> {
    let bytes = input.as_bytes();
    let mut params = HashMap::new();
    let mut index = 0usize;

    loop {
        while index < bytes.len() && (bytes[index] == b',' || bytes[index].is_ascii_whitespace()) {
            index += 1;
        }
        if index >= bytes.len() {
            break;
        }

        let name_start = index;
        while index < bytes.len()
            && bytes[index] != b'='
            && bytes[index] != b','
            && !bytes[index].is_ascii_whitespace()
        {
            index += 1;
        }
        if index >= bytes.len() || bytes[index] != b'=' {
            return Err(format!(
                "invalid Digest challenge parameter near `{}`",
                &input[name_start..]
            ));
        }
        let name = input[name_start..index].trim().to_ascii_lowercase();
        index += 1;

        while index < bytes.len() && bytes[index].is_ascii_whitespace() {
            index += 1;
        }

        let value = if index < bytes.len() && bytes[index] == b'"' {
            index += 1;
            let mut value = String::new();
            loop {
                if index >= bytes.len() {
                    return Err("unterminated quoted string in Digest challenge".to_string());
                }
                match bytes[index] {
                    b'\\' if index + 1 < bytes.len() => {
                        value.push(bytes[index + 1] as char);
                        index += 2;
                    }
                    b'"' => {
                        index += 1;
                        break;
                    }
                    byte => {
                        value.push(byte as char);
                        index += 1;
                    }
                }
            }
            value
        } else {
            let value_start = index;
            while index < bytes.len()
                && bytes[index] != b','
                && !bytes[index].is_ascii_whitespace()
            {
                index += 1;
            }
            input[value_start..index].to_string()
        };

        if !name.is_empty() {
            params.insert(name, value);
        }
    }

    Ok(params)
}

fn parse_digest_challenge(challenge: &str) -> Result<HashMap<String, String>, String> {
    let trimmed = challenge.trim();
    if !trimmed.to_ascii_lowercase().starts_with("digest") {
        return Err("WWW-Authenticate header is not a Digest challenge".to_string());
    }
    // The prefix is ASCII, so slicing at byte 6 is safe.
    parse_challenge_params(&trimmed[6..])
}

fn escape_quoted(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for character in value.chars() {
        match character {
            '\\' | '"' => {
                escaped.push('\\');
                escaped.push(character);
            }
            _ => escaped.push(character),
        }
    }
    escaped
}

/// Builds the `Authorization: Digest ...` value for a `WWW-Authenticate: Digest ...` challenge.
///
/// Must support `MD5`, `SHA-256` and `SHA-512-256` algorithms and `qop="auth"`. When the
/// challenge offers no qop, produce the RFC 2069 form.
pub fn digest_authorization(
    challenge: &str,
    method: &str,
    uri: &str,
    body: &[u8],
    username: &str,
    password: &str,
) -> Result<String, String> {
    let cnonce = uuid::Uuid::new_v4().simple().to_string();
    digest_authorization_with(
        challenge,
        method,
        uri,
        body,
        username,
        password,
        &cnonce,
        "00000001",
    )
}

#[allow(clippy::too_many_arguments)]
fn digest_authorization_with(
    challenge: &str,
    method: &str,
    uri: &str,
    _body: &[u8],
    username: &str,
    password: &str,
    cnonce: &str,
    nc: &str,
) -> Result<String, String> {
    let params = parse_digest_challenge(challenge)?;

    let realm = params
        .get("realm")
        .ok_or_else(|| "Digest challenge is missing `realm`".to_string())?;
    let nonce = params
        .get("nonce")
        .ok_or_else(|| "Digest challenge is missing `nonce`".to_string())?;

    let algorithm = match params.get("algorithm") {
        Some(value) => DigestAlgorithm::parse(value)
            .ok_or_else(|| format!("unsupported Digest algorithm: {value}"))?,
        None => DigestAlgorithm::Md5,
    };

    // `qop` is a comma separated list; we only implement `auth`.
    let qop = match params.get("qop") {
        Some(list) => {
            let selected = list
                .split(',')
                .map(str::trim)
                .find(|candidate| candidate.eq_ignore_ascii_case("auth"))
                .ok_or_else(|| {
                    format!("unsupported Digest qop `{list}` (only `auth` is supported)")
                })?;
            Some(selected.to_string())
        }
        None => None,
    };

    let ha1 = algorithm.hash_hex(format!("{username}:{realm}:{password}").as_bytes());
    let ha2 = algorithm.hash_hex(format!("{method}:{uri}").as_bytes());

    let response = match &qop {
        Some(qop) => algorithm.hash_hex(
            format!("{ha1}:{nonce}:{nc}:{cnonce}:{qop}:{ha2}").as_bytes(),
        ),
        None => algorithm.hash_hex(format!("{ha1}:{nonce}:{ha2}").as_bytes()),
    };

    let mut output = format!(
        "Digest username=\"{}\", realm=\"{}\", nonce=\"{}\", uri=\"{}\", response=\"{}\", algorithm={}",
        escape_quoted(username),
        escape_quoted(realm),
        escape_quoted(nonce),
        escape_quoted(uri),
        response,
        algorithm.label(),
    );

    if let Some(qop) = &qop {
        output.push_str(&format!(
            ", qop={qop}, nc={nc}, cnonce=\"{}\"",
            escape_quoted(cnonce)
        ));
    }

    if let Some(opaque) = params.get("opaque") {
        output.push_str(&format!(", opaque=\"{}\"", escape_quoted(opaque)));
    }

    Ok(output)
}

// ---------------------------------------------------------------------------
// AWS Signature Version 4
// ---------------------------------------------------------------------------

/// URI-encodes a string per AWS rules: unreserved characters `A-Z a-z 0-9 - _ . ~`
/// are left alone, everything else becomes `%XX` (uppercase hex).
fn aws_uri_encode(input: &str, keep_slash: bool) -> String {
    let mut output = String::with_capacity(input.len());
    for byte in input.bytes() {
        let unreserved = byte.is_ascii_alphanumeric()
            || matches!(byte, b'-' | b'_' | b'.' | b'~');
        if unreserved || (keep_slash && byte == b'/') {
            output.push(byte as char);
        } else {
            output.push_str(&format!("%{byte:02X}"));
        }
    }
    output
}

/// `2026-12-11T12:34:56.789Z` -> `20261211T123456Z`.
fn amz_date_from_ms(ms: u64) -> String {
    let iso = crate::time::iso8601(ms);
    format!(
        "{}{}{}T{}{}{}Z",
        &iso[0..4],
        &iso[5..7],
        &iso[8..10],
        &iso[11..13],
        &iso[14..16],
        &iso[17..19],
    )
}

/// Signs a request in place for AWS Signature Version 4 (S3, API Gateway, Lambda, etc.).
///
/// Adds `Authorization`, `X-Amz-Date`, `X-Amz-Content-Sha256` and, when present,
/// `X-Amz-Security-Token`.
pub fn aws_sigv4(
    headers: &mut Vec<(String, String)>,
    method: &str,
    url: &str,
    body: &[u8],
    credentials: AwsCredentials<'_>,
) -> Result<(), String> {
    let amz_date = amz_date_from_ms(crate::time::now_ms());
    aws_sigv4_at(headers, method, url, body, credentials, &amz_date)
}

fn aws_sigv4_at(
    headers: &mut Vec<(String, String)>,
    method: &str,
    url: &str,
    body: &[u8],
    credentials: AwsCredentials<'_>,
    amz_date: &str,
) -> Result<(), String> {
    let parsed = Url::parse(url).map_err(|error| format!("invalid AWS request URL: {error}"))?;

    let host_name = match parsed.host() {
        Some(url::Host::Ipv6(address)) => format!("[{address}]"),
        Some(url::Host::Ipv4(address)) => address.to_string(),
        Some(url::Host::Domain(domain)) => domain.to_string(),
        None => return Err("AWS request URL has no host".to_string()),
    };
    let host = match parsed.port() {
        Some(port) => format!("{host_name}:{port}"),
        None => host_name,
    };

    let region = credentials.region.trim();
    if region.is_empty() {
        return Err("AWS region is required".to_string());
    }

    let host_lower = parsed
        .host_str()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let service = match credentials.service.trim() {
        "" if host_lower.contains(".s3")
            || host_lower.starts_with("s3.")
            || host_lower.contains(".s3-")
            || host_lower.starts_with("s3-") =>
        {
            "s3"
        }
        "" => return Err("AWS service is required".to_string()),
        service => service,
    };

    let payload_hash = hex_lower(Sha256::digest(body).as_slice());
    let content_type = headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("content-type"))
        .map(|(_, value)| normalize_header_value(value));

    set_header(headers, "Host", host.clone());
    set_header(headers, "X-Amz-Date", amz_date.to_string());
    set_header(headers, "X-Amz-Content-Sha256", payload_hash.clone());
    if !credentials.session_token.is_empty() {
        set_header(
            headers,
            "X-Amz-Security-Token",
            credentials.session_token.to_string(),
        );
    }

    // Canonical URI and query string.
    let path = parsed.path();
    let canonical_uri = if path.is_empty() {
        "/".to_string()
    } else {
        aws_uri_encode(path, true)
    };

    let mut query_pairs: Vec<(String, String)> = parsed
        .query_pairs()
        .map(|(key, value)| {
            (
                aws_uri_encode(&key, false),
                aws_uri_encode(&value, false),
            )
        })
        .collect();
    query_pairs.sort_by(|left, right| left.0.cmp(&right.0).then(left.1.cmp(&right.1)));
    let canonical_query = query_pairs
        .iter()
        .map(|(key, value)| format!("{key}={value}"))
        .collect::<Vec<_>>()
        .join("&");

    // Canonical headers, sorted by lower-case name.
    let mut canonical_headers: Vec<(String, String)> = vec![
        ("host".to_string(), normalize_header_value(&host)),
        (
            "x-amz-content-sha256".to_string(),
            normalize_header_value(&payload_hash),
        ),
        (
            "x-amz-date".to_string(),
            normalize_header_value(amz_date),
        ),
    ];
    if !credentials.session_token.is_empty() {
        canonical_headers.push((
            "x-amz-security-token".to_string(),
            normalize_header_value(credentials.session_token),
        ));
    }
    if let Some(content_type) = &content_type {
        canonical_headers.push(("content-type".to_string(), content_type.clone()));
    }
    canonical_headers.sort_by(|left, right| left.0.cmp(&right.0));

    let canonical_headers_text = canonical_headers
        .iter()
        .map(|(name, value)| format!("{name}:{value}\n"))
        .collect::<String>();
    let signed_headers = canonical_headers
        .iter()
        .map(|(name, _)| name.as_str())
        .collect::<Vec<_>>()
        .join(";");

    let canonical_request = format!(
        "{method}\n{canonical_uri}\n{canonical_query}\n{canonical_headers_text}\n{signed_headers}\n{payload_hash}"
    );

    let date = &amz_date[..8];
    let scope = format!("{date}/{region}/{service}/aws4_request");
    let string_to_sign = format!(
        "AWS4-HMAC-SHA256\n{amz_date}\n{scope}\n{}",
        hex_lower(Sha256::digest(canonical_request.as_bytes()).as_slice())
    );

    let secret = credentials.secret_key.as_bytes();
    let mut signing_key = vec![b'A', b'W', b'S', b'4'];
    signing_key.extend_from_slice(secret);
    let signing_key = hmac_sha256(&signing_key, date.as_bytes());
    let signing_key = hmac_sha256(&signing_key, region.as_bytes());
    let signing_key = hmac_sha256(&signing_key, service.as_bytes());
    let signing_key = hmac_sha256(&signing_key, b"aws4_request");

    let signature = hex_lower(&hmac_sha256(&signing_key, string_to_sign.as_bytes()));

    let authorization = format!(
        "AWS4-HMAC-SHA256 Credential={}/{scope}, SignedHeaders={signed_headers}, Signature={signature}",
        credentials.access_key
    );
    set_header(headers, "Authorization", authorization);

    Ok(())
}

// ---------------------------------------------------------------------------
// OAuth 2.0
// ---------------------------------------------------------------------------

/// One exchange with an OAuth 2.0 token endpoint.
#[derive(Debug, Clone, Default)]
pub struct TokenRequest {
    pub token_url: String,
    pub grant: OAuth2Grant,
    pub client_id: String,
    pub client_secret: String,
    pub client_auth: OAuth2ClientAuth,
    pub scope: String,
    pub username: String,
    pub password: String,
    pub refresh_token: String,
    pub code: String,
    pub redirect_uri: String,
    pub code_verifier: String,
}

#[derive(Debug, Clone, Default)]
pub struct TokenResponse {
    pub access_token: String,
    pub token_type: String,
    pub refresh_token: Option<String>,
    pub expires_in: Option<u64>,
    pub scope: Option<String>,
    /// The endpoint's JSON body, for the interface to show details.
    pub raw: serde_json::Value,
}

impl TokenResponse {
    pub fn expires_at_ms(&self) -> u64 {
        match self.expires_in {
            Some(seconds) => crate::time::now_ms() + seconds.saturating_mul(1000),
            None => 0,
        }
    }
}

fn parse_expires_in(value: &serde_json::Value) -> Option<u64> {
    match value {
        serde_json::Value::Number(number) => number.as_u64(),
        serde_json::Value::String(text) => text.trim().parse().ok(),
        _ => None,
    }
}

/// Performs the grant against `token_url` and parses the token response.
pub fn fetch_token(request: &TokenRequest, timeout: Duration) -> Result<TokenResponse, String> {
    let client = reqwest::blocking::Client::builder()
        .timeout(timeout)
        .build()
        .map_err(|error| format!("failed to build HTTP client: {error}"))?;

    let mut form: Vec<(String, String)> = Vec::new();
    form.push((
        "grant_type".to_string(),
        request.grant.value().to_string(),
    ));

    if request.client_auth == OAuth2ClientAuth::Body {
        form.push(("client_id".to_string(), request.client_id.clone()));
        form.push((
            "client_secret".to_string(),
            request.client_secret.clone(),
        ));
    }

    if !request.scope.is_empty() {
        form.push(("scope".to_string(), request.scope.clone()));
    }

    match request.grant {
        OAuth2Grant::AuthorizationCode => {
            form.push(("code".to_string(), request.code.clone()));
            form.push((
                "redirect_uri".to_string(),
                request.redirect_uri.clone(),
            ));
            if !request.code_verifier.is_empty() {
                form.push((
                    "code_verifier".to_string(),
                    request.code_verifier.clone(),
                ));
            }
        }
        OAuth2Grant::Password => {
            form.push(("username".to_string(), request.username.clone()));
            form.push(("password".to_string(), request.password.clone()));
        }
        OAuth2Grant::RefreshToken => {
            form.push((
                "refresh_token".to_string(),
                request.refresh_token.clone(),
            ));
        }
        OAuth2Grant::ClientCredentials => {}
    }

    // `reqwest`'s `form` feature is not enabled in this workspace, so the body is
    // encoded with `url`'s form-urlencoded serializer instead.
    let mut encoded_form = url::form_urlencoded::Serializer::new(String::new());
    for (key, value) in &form {
        encoded_form.append_pair(key, value);
    }
    let encoded_form = encoded_form.finish();

    let mut builder = client
        .post(&request.token_url)
        .header(
            reqwest::header::CONTENT_TYPE,
            "application/x-www-form-urlencoded",
        )
        .body(encoded_form);

    if request.client_auth == OAuth2ClientAuth::Header {
        let credentials = format!("{}:{}", request.client_id, request.client_secret);
        let encoded = STANDARD.encode(credentials.as_bytes());
        builder = builder.header(
            reqwest::header::AUTHORIZATION,
            format!("Basic {encoded}"),
        );
    }

    let response = builder
        .send()
        .map_err(|error| format!("token request failed: {error}"))?;

    let status = response.status();
    let text = response
        .text()
        .map_err(|error| format!("failed to read token response: {error}"))?;

    if !status.is_success() {
        let truncated: String = text.chars().take(500).collect();
        return Err(format!(
            "token endpoint returned HTTP {status}: {truncated}"
        ));
    }

    let raw: serde_json::Value = serde_json::from_str(&text)
        .map_err(|error| format!("token response is not valid JSON: {error}"))?;

    let access_token = raw
        .get("access_token")
        .and_then(|value| value.as_str())
        .ok_or_else(|| "token response is missing `access_token`".to_string())?
        .to_string();

    let token_type = raw
        .get("token_type")
        .and_then(|value| value.as_str())
        .unwrap_or_default()
        .to_string();
    let refresh_token = raw
        .get("refresh_token")
        .and_then(|value| value.as_str())
        .map(str::to_string);
    let expires_in = raw.get("expires_in").and_then(parse_expires_in);
    let scope = raw
        .get("scope")
        .and_then(|value| value.as_str())
        .map(str::to_string);

    Ok(TokenResponse {
        access_token,
        token_type,
        refresh_token,
        expires_in,
        scope,
        raw,
    })
}

/// The authorization-code URL the user opens in a browser.
pub fn authorization_url(
    auth_url: &str,
    client_id: &str,
    redirect_uri: &str,
    scope: &str,
    state: &str,
    code_challenge: Option<&str>,
) -> Result<String, String> {
    let mut url = Url::parse(auth_url)
        .map_err(|error| format!("invalid authorization URL: {error}"))?;

    {
        let mut query = url.query_pairs_mut();
        query.append_pair("response_type", "code");
        query.append_pair("client_id", client_id);
        query.append_pair("redirect_uri", redirect_uri);
        if !scope.is_empty() {
            query.append_pair("scope", scope);
        }
        query.append_pair("state", state);
        if let Some(challenge) = code_challenge {
            query.append_pair("code_challenge", challenge);
            query.append_pair("code_challenge_method", "S256");
        }
    }

    Ok(url.to_string())
}

/// A random PKCE verifier (43–128 unreserved characters).
pub fn pkce_verifier() -> String {
    format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}

/// `BASE64URL(SHA256(verifier))`, the PKCE `code_challenge`.
pub fn pkce_challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()).as_slice())
}

/// Opens a URL in the user's browser. Best effort: failures are returned, not fatal.
pub fn open_browser(url: &str) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", url])
            .spawn()
            .map_err(|error| error.to_string())?;
        return Ok(());
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(url)
            .spawn()
            .map_err(|error| error.to_string())?;
        return Ok(());
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open")
            .arg(url)
            .spawn()
            .map_err(|error| error.to_string())?;
        return Ok(());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    fn decode_part(part: &str) -> serde_json::Value {
        let bytes = URL_SAFE_NO_PAD.decode(part).expect("valid base64url");
        serde_json::from_slice(&bytes).expect("valid JSON")
    }

    #[test]
    fn jwt_hs256_is_self_consistent_and_has_iat() {
        let token = jwt_authorization(
            JwtAlgorithm::Hs256,
            "secret",
            r#"{"sub":"1234567890","name":"John Doe"}"#,
        )
        .expect("jwt");

        let parts: Vec<&str> = token.split('.').collect();
        assert_eq!(parts.len(), 3);

        let header = decode_part(parts[0]);
        assert_eq!(header["alg"], "HS256");
        assert_eq!(header["typ"], "JWT");

        let payload = decode_part(parts[1]);
        assert_eq!(payload["sub"], "1234567890");
        assert!(payload["iat"].is_u64(), "iat should be a Unix timestamp");

        let mut mac = Hmac::<Sha256>::new_from_slice(b"secret").expect("hmac");
        mac.update(format!("{}.{}", parts[0], parts[1]).as_bytes());
        let expected = URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes());
        assert_eq!(parts[2], expected);
    }

    #[test]
    fn jwt_rejects_non_object_payload() {
        assert!(jwt_authorization(JwtAlgorithm::Hs256, "secret", "[]").is_err());
        assert!(jwt_authorization(JwtAlgorithm::Hs256, "secret", "not json").is_err());
    }

    #[test]
    fn digest_matches_rfc2617_vector() {
        let challenge = concat!(
            r#"Digest realm="testrealm@host.com", "#,
            r#"qop="auth,auth-int", "#,
            r#"nonce="dcd98b7102dd2f0e8b11d0f600bfb0c093", "#,
            r#"opaque="5ccc069c403ebaf9f0171e9517f40e41", "#,
            "algorithm=MD5",
        );

        let authorization = digest_authorization_with(
            challenge,
            "GET",
            "/dir/index.html",
            b"",
            "Mufasa",
            "Circle Of Life",
            "0a4f113b",
            "00000001",
        )
        .expect("digest");

        assert!(
            authorization.contains(r#"response="6629fae49393a05397450978507c4ef1""#),
            "unexpected response: {authorization}"
        );
        assert!(authorization.contains("algorithm=MD5"));
        assert!(authorization.contains("qop=auth"));
        assert!(authorization.contains("nc=00000001"));
        assert!(authorization.contains(r#"cnonce="0a4f113b""#));
        assert!(authorization.contains(r#"opaque="5ccc069c403ebaf9f0171e9517f40e41""#));
    }

    #[test]
    fn digest_handles_quoted_commas_and_escapes() {
        let challenge = r#"Digest realm="a,b\"c", nonce="n", qop="auth""#;
        let authorization =
            digest_authorization_with(challenge, "GET", "/", b"", "u", "p", "cn", "00000001")
                .expect("digest");
        assert!(authorization.contains(r#"realm="a,b\"c""#));
    }

    #[test]
    fn digest_rfc2069_without_qop() {
        let challenge = r#"Digest realm="r", nonce="n", algorithm=MD5"#;
        let authorization =
            digest_authorization_with(challenge, "GET", "/", b"", "u", "p", "ignored", "ignored")
                .expect("digest");
        assert!(!authorization.contains("qop="));
        assert!(!authorization.contains("nc="));
        assert!(!authorization.contains("cnonce="));
        assert!(authorization.contains(r#"response=""#));
    }

    #[test]
    fn digest_rejects_auth_int_and_unknown_algorithm() {
        let auth_int = r#"Digest realm="r", nonce="n", qop="auth-int""#;
        assert!(digest_authorization_with(
            auth_int, "GET", "/", b"", "u", "p", "c", "00000001"
        )
        .is_err());

        let unknown = r#"Digest realm="r", nonce="n", qop="auth", algorithm=SHA-1"#;
        assert!(digest_authorization_with(
            unknown, "GET", "/", b"", "u", "p", "c", "00000001"
        )
        .is_err());
    }

    #[test]
    fn digest_supports_sha256_and_sha512_256() {
        for algorithm in ["SHA-256", "SHA-512-256", "sha-256"] {
            let challenge = format!(
                r#"Digest realm="r", nonce="n", qop="auth", algorithm={algorithm}"#
            );
            let authorization =
                digest_authorization_with(&challenge, "GET", "/", b"", "u", "p", "c", "00000001")
                    .expect("digest");
            assert!(authorization.contains("response=\""));
        }
    }

    #[test]
    fn aws_sigv4_matches_reference_vector() {
        // IAM ListUsers example, adjusted for the x-amz-content-sha256 header this
        // implementation always signs. Expected values were computed independently.
        let mut headers = vec![(
            "Content-Type".to_string(),
            "application/x-www-form-urlencoded".to_string(),
        )];

        aws_sigv4_at(
            &mut headers,
            "GET",
            "https://iam.amazonaws.com/?Action=ListUsers&Version=2010-05-08",
            b"",
            AwsCredentials {
                access_key: "AKIDEXAMPLE",
                secret_key: "wJalrXUtnFEMI/K7MDENG+bPxRfiCYEXAMPLEKEY",
                session_token: "",
                region: "us-east-1",
                service: "iam",
            },
            "20150830T123600Z",
        )
        .expect("sigv4");

        let authorization = headers
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("authorization"))
            .map(|(_, value)| value.as_str())
            .expect("authorization header");

        assert_eq!(
            authorization,
            "AWS4-HMAC-SHA256 Credential=AKIDEXAMPLE/20150830/us-east-1/iam/aws4_request, \
             SignedHeaders=content-type;host;x-amz-content-sha256;x-amz-date, \
             Signature=2c139acfb42052a0bafbbeb21e82b656a581b0b9493e157d733ca8db7f45c4b3"
        );

        let header = |name: &str| {
            headers
                .iter()
                .find(|(key, _)| key.eq_ignore_ascii_case(name))
                .map(|(_, value)| value.as_str())
        };
        assert_eq!(header("Host"), Some("iam.amazonaws.com"));
        assert_eq!(header("X-Amz-Date"), Some("20150830T123600Z"));
        assert_eq!(
            header("X-Amz-Content-Sha256"),
            Some("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855")
        );
    }

    #[test]
    fn aws_sigv4_infers_s3_service_and_adds_session_token() {
        let mut headers = Vec::new();
        aws_sigv4_at(
            &mut headers,
            "PUT",
            "https://bucket.s3.us-east-1.amazonaws.com/key",
            b"hello",
            AwsCredentials {
                access_key: "AK",
                secret_key: "SK",
                session_token: "tok",
                region: "us-east-1",
                service: "",
            },
            "20260101T000000Z",
        )
        .expect("sigv4");

        let authorization = headers
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("authorization"))
            .map(|(_, value)| value.as_str())
            .expect("authorization");
        assert!(authorization.contains("/us-east-1/s3/aws4_request"));
        assert!(authorization.contains("x-amz-security-token"));
        assert!(headers
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("x-amz-security-token")));
    }

    #[test]
    fn aws_sigv4_requires_region_and_service() {
        let mut headers = Vec::new();
        assert!(aws_sigv4_at(
            &mut headers,
            "GET",
            "https://example.com/",
            b"",
            AwsCredentials {
                access_key: "AK",
                secret_key: "SK",
                session_token: "",
                region: "",
                service: "iam",
            },
            "20260101T000000Z",
        )
        .is_err());

        assert!(aws_sigv4_at(
            &mut headers,
            "GET",
            "https://example.com/",
            b"",
            AwsCredentials {
                access_key: "AK",
                secret_key: "SK",
                session_token: "",
                region: "us-east-1",
                service: "",
            },
            "20260101T000000Z",
        )
        .is_err());
    }

    #[test]
    fn aws_uri_and_date_helpers() {
        assert_eq!(aws_uri_encode("/a b/c", true), "/a%20b/c");
        assert_eq!(aws_uri_encode("a+b=c", false), "a%2Bb%3Dc");
        assert_eq!(amz_date_from_ms(0), "19700101T000000Z");
    }

    #[test]
    fn pkce_verifier_and_challenge() {
        let verifier = pkce_verifier();
        assert_eq!(verifier.len(), 64);
        assert!(verifier.chars().all(|character| character.is_ascii_hexdigit()));

        // RFC 7636 Appendix B vector.
        assert_eq!(
            pkce_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
        assert_eq!(pkce_challenge("abc"), pkce_challenge("abc"));
    }

    #[test]
    fn authorization_url_appends_to_existing_query() {
        let url = authorization_url(
            "https://auth.example.com/authorize?prompt=login",
            "client id",
            "https://app.example.com/cb",
            "read write",
            "state-1",
            Some("challenge"),
        )
        .expect("url");
        assert!(url.starts_with("https://auth.example.com/authorize?prompt=login&"));
        assert!(url.contains("response_type=code"));
        assert!(url.contains("client_id=client+id"));
        assert!(url.contains("scope=read+write"));
        assert!(url.contains("state=state-1"));
        assert!(url.contains("code_challenge=challenge"));
        assert!(url.contains("code_challenge_method=S256"));
    }

    #[test]
    fn fetch_token_client_credentials() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let address = listener.local_addr().expect("addr");

        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .expect("timeout");

            let mut request = Vec::new();
            let mut chunk = [0u8; 1024];
            loop {
                let read = stream.read(&mut chunk).expect("read");
                if read == 0 {
                    break;
                }
                request.extend_from_slice(&chunk[..read]);
                if let Some(position) = request
                    .windows(4)
                    .position(|window| window == b"\r\n\r\n")
                {
                    let head = String::from_utf8_lossy(&request[..position]).to_string();
                    let content_length = head
                        .lines()
                        .find_map(|line| {
                            line.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .map(|value| value.trim().parse::<usize>().unwrap_or(0))
                        })
                        .unwrap_or(0);
                    if request.len() >= position + 4 + content_length {
                        break;
                    }
                }
            }

            let body = concat!(
                r#"{"access_token":"token-abc","token_type":"Bearer","#,
                r#""expires_in":3600,"refresh_token":"refresh-xyz","scope":"read"}"#
            );
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            stream.write_all(response.as_bytes()).expect("write");
            stream.flush().expect("flush");
            String::from_utf8_lossy(&request).to_string()
        });

        let request = TokenRequest {
            token_url: format!("http://{address}/token"),
            grant: OAuth2Grant::ClientCredentials,
            client_id: "id".to_string(),
            client_secret: "secret".to_string(),
            client_auth: OAuth2ClientAuth::Header,
            ..TokenRequest::default()
        };

        let response = fetch_token(&request, Duration::from_secs(5)).expect("token");
        assert_eq!(response.access_token, "token-abc");
        assert_eq!(response.token_type, "Bearer");
        assert_eq!(response.refresh_token.as_deref(), Some("refresh-xyz"));
        assert_eq!(response.expires_in, Some(3600));
        assert_eq!(response.scope.as_deref(), Some("read"));
        assert_eq!(response.raw["access_token"], "token-abc");

        let raw_request = server.join().expect("server thread");
        assert!(raw_request.contains("grant_type=client_credentials"));
        let authorization = raw_request
            .lines()
            .find(|line| line.to_ascii_lowercase().starts_with("authorization:"))
            .and_then(|line| line.split_once(": ").map(|(_, value)| value.trim()))
            .expect("Authorization header");
        assert_eq!(authorization, "Basic aWQ6c2VjcmV0");
    }

    #[test]
    fn fetch_token_reports_error_status_and_body() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let address = listener.local_addr().expect("addr");

        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            let mut chunk = [0u8; 1024];
            let _ = stream.read(&mut chunk);
            let body = r#"{"error":"invalid_client"}"#;
            let response = format!(
                "HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(response.as_bytes());
        });

        let request = TokenRequest {
            token_url: format!("http://{address}/token"),
            grant: OAuth2Grant::ClientCredentials,
            client_id: "id".to_string(),
            client_secret: "secret".to_string(),
            client_auth: OAuth2ClientAuth::Body,
            ..TokenRequest::default()
        };

        let error = fetch_token(&request, Duration::from_secs(5)).expect_err("should fail");
        server.join().expect("server thread");
        assert!(error.contains("401"), "error: {error}");
        assert!(error.contains("invalid_client"), "error: {error}");
    }
}
