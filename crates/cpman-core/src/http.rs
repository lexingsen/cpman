//! The HTTP engine: a prepared request goes out, a fully captured response comes back.

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use reqwest::header::{HeaderMap, HeaderName, HeaderValue};

/// How much of a textual body is kept for display and history.
pub const BODY_LIMIT: usize = 8 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub enum Payload {
    None,
    Raw {
        bytes: Vec<u8>,
        content_type: Option<String>,
    },
    FormUrlEncoded(Vec<(String, String)>),
    Multipart(Vec<MultipartField>),
    File {
        path: PathBuf,
        content_type: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct MultipartField {
    pub name: String,
    pub value: Option<String>,
    pub file: Option<PathBuf>,
    pub content_type: Option<String>,
}

/// Auth that has to be applied while sending, because it signs the concrete request.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum PreparedAuth {
    #[default]
    None,
    Digest {
        username: String,
        password: String,
    },
    Aws {
        access_key: String,
        secret_key: String,
        session_token: String,
        region: String,
        service: String,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct PreparedRequest {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub payload: Payload,
    pub timeout: Duration,
    pub follow_redirects: bool,
    pub verify_tls: bool,
    pub auth: PreparedAuth,
    pub proxy_url: Option<String>,
    pub proxy_no_proxy: Option<String>,
    pub client_cert: Option<PathBuf>,
    pub client_cert_key: Option<PathBuf>,
    pub ca_cert: Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub struct ResponseData {
    pub status: u16,
    pub reason: String,
    pub http_version: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub content_type: Option<String>,
    pub elapsed_ms: u64,
    pub size: u64,
    pub final_url: String,
    pub received_at_ms: u64,
    /// Raw `Set-Cookie` header values, for the cookie jar.
    pub set_cookies: Vec<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum SendError {
    #[error("invalid HTTP method `{0}`")]
    Method(String),
    #[error("invalid URL `{0}`")]
    Url(String),
    #[error("invalid header `{name}: {value}`")]
    Header { name: String, value: String },
    #[error("cannot read `{path}`: {source}")]
    File {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("{0}")]
    Request(String),
}

impl ResponseData {
    /// Whether the body looks like text; binary bodies have no `text`.
    pub fn text(&self) -> Option<String> {
        if self.body.is_empty() {
            return Some(String::new());
        }
        let content_type = self.content_type.as_deref().unwrap_or("").to_ascii_lowercase();
        let textual = content_type.contains("json")
            || content_type.contains("text/")
            || content_type.contains("xml")
            || content_type.contains("javascript")
            || content_type.contains("graphql")
            || content_type.contains("x-www-form-urlencoded")
            || content_type.contains("yaml");
        let valid = std::str::from_utf8(&self.body).is_ok()
            && !self.body.iter().take(4096).any(|&byte| byte == 0);
        if textual || valid {
            Some(String::from_utf8_lossy(&self.body).into_owned())
        } else {
            None
        }
    }

    pub fn is_json(&self) -> bool {
        self.content_type
            .as_deref()
            .map(|value| value.to_ascii_lowercase().contains("json"))
            .unwrap_or(false)
            || self
                .text()
                .map(|text| {
                    let trimmed = text.trim_start();
                    trimmed.starts_with('{') || trimmed.starts_with('[')
                })
                .unwrap_or(false)
                && serde_json::from_str::<serde_json::Value>(self.text().as_deref().unwrap_or(""))
                    .is_ok()
    }

    /// Pretty-printed JSON, or `None` when the body is not valid JSON.
    pub fn pretty_json(&self) -> Option<String> {
        let text = self.text()?;
        let value: serde_json::Value = serde_json::from_str(&text).ok()?;
        serde_json::to_string_pretty(&value).ok()
    }

    /// The body as shown in the response view.
    pub fn display(&self, pretty: bool) -> String {
        if let Some(text) = self.text() {
            if pretty && let Some(pretty) = self.pretty_json() {
                return pretty;
            }
            return text;
        }
        hex_preview(&self.body, 16 * 1024)
    }

    pub fn status_text(&self) -> String {
        if self.reason.is_empty() {
            self.status.to_string()
        } else {
            format!("{} {}", self.status, self.reason)
        }
    }

    pub fn status_class(&self) -> u8 {
        match self.status / 100 {
            2 => 0,
            3 => 1,
            4 => 2,
            _ => 3,
        }
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

pub fn hex_preview(bytes: &[u8], limit: usize) -> String {
    let shown = bytes.len().min(limit);
    let mut out = String::with_capacity(shown * 4);
    for chunk in bytes[..shown].chunks(16) {
        for byte in chunk {
            out.push_str(&format!("{byte:02x} "));
        }
        out.push('\n');
    }
    if bytes.len() > shown {
        out.push_str(&format!(
            "\n… {} more bytes ({})",
            bytes.len() - shown,
            human_size(bytes.len() as u64)
        ));
    }
    out
}

pub fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

pub fn send(request: &PreparedRequest) -> Result<ResponseData, SendError> {
    send_with_jar(request, None)
}

/// Sends a request, attaching cookies from `jar` and storing the response's `Set-Cookie` values.
pub fn send_with_jar(
    request: &PreparedRequest,
    jar: Option<&mut crate::cookies::CookieJar>,
) -> Result<ResponseData, SendError> {
    let method = reqwest::Method::from_bytes(request.method.trim().to_ascii_uppercase().as_bytes())
        .map_err(|_| SendError::Method(request.method.clone()))?;
    let method_text = method.as_str().to_string();

    let url = reqwest::Url::parse(&request.url).map_err(|_| SendError::Url(request.url.clone()))?;

    let mut header_pairs = request.headers.clone();
    if let Some(jar) = jar.as_deref()
        && !has_header(&header_pairs, "cookie")
        && let Some(cookie) = jar.header_for(&request.url)
    {
        header_pairs.push(("Cookie".into(), cookie));
    }

    let body_bytes = payload_bytes(&request.payload)?;
    if let PreparedAuth::Aws {
        access_key,
        secret_key,
        session_token,
        region,
        service,
    } = &request.auth
    {
        crate::auth_extra::aws_sigv4(
            &mut header_pairs,
            &method_text,
            &request.url,
            &body_bytes,
            crate::auth_extra::AwsCredentials {
                access_key,
                secret_key,
                session_token,
                region,
                service,
            },
        )
        .map_err(SendError::Request)?;
    }

    let client = build_client(request)?;
    let started = Instant::now();
    let response = execute(&client, &method, url.clone(), &header_pairs, &request.payload)?;

    // Digest auth needs the challenge from the first response.
    let response = if response.status().as_u16() == 401
        && let PreparedAuth::Digest { username, password } = &request.auth
        && let Some(challenge) = response
            .headers()
            .get(reqwest::header::WWW_AUTHENTICATE)
            .and_then(|value| value.to_str().ok())
            .filter(|value| value.trim_start().starts_with("Digest"))
    {
        let uri = digest_uri(&url);
        let authorization = crate::auth_extra::digest_authorization(
            challenge,
            &method_text,
            &uri,
            &body_bytes,
            username,
            password,
        )
        .map_err(SendError::Request)?;
        let mut retry_headers = header_pairs.clone();
        retry_headers.push(("Authorization".into(), authorization));
        execute(&client, &method, url.clone(), &retry_headers, &request.payload)?
    } else {
        response
    };

    let elapsed_ms = started.elapsed().as_millis() as u64;
    let set_cookies: Vec<String> = response
        .headers()
        .get_all(reqwest::header::SET_COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok().map(str::to_string))
        .collect();
    let status = response.status();
    let reason = status.canonical_reason().unwrap_or("").to_string();
    let http_version = format!("{:?}", response.version());
    let final_url = response.url().to_string();
    let headers: Vec<(String, String)> = response
        .headers()
        .iter()
        .map(|(name, value)| {
            (
                name.as_str().to_string(),
                String::from_utf8_lossy(value.as_bytes()).into_owned(),
            )
        })
        .collect();
    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .map(|value| String::from_utf8_lossy(value.as_bytes()).into_owned());
    let body = response
        .bytes()
        .map_err(|error| SendError::Request(describe_error(&error)))?
        .to_vec();

    let data = ResponseData {
        status: status.as_u16(),
        reason,
        http_version,
        headers,
        size: body.len() as u64,
        body,
        content_type,
        elapsed_ms,
        final_url,
        received_at_ms: crate::time::now_ms(),
        set_cookies,
    };

    if let Some(jar) = jar {
        jar.store_from_response(&data.final_url, &data.set_cookies);
    }
    Ok(data)
}

fn build_client(request: &PreparedRequest) -> Result<reqwest::blocking::Client, SendError> {
    let redirect = if request.follow_redirects {
        reqwest::redirect::Policy::limited(10)
    } else {
        reqwest::redirect::Policy::none()
    };
    let mut builder = reqwest::blocking::Client::builder()
        .timeout(request.timeout)
        .connect_timeout(Duration::from_secs(15))
        .danger_accept_invalid_certs(!request.verify_tls)
        .redirect(redirect);

    if let Some(proxy) = request.proxy_url.as_deref().filter(|value| !value.trim().is_empty()) {
        let mut proxy = reqwest::Proxy::all(proxy)
            .map_err(|error| SendError::Request(format!("invalid proxy: {error}")))?;
        if let Some(no_proxy) = request
            .proxy_no_proxy
            .as_deref()
            .and_then(reqwest::NoProxy::from_string)
        {
            proxy = proxy.no_proxy(Some(no_proxy));
        }
        builder = builder.proxy(proxy);
    }

    if let Some(cert_path) = request.client_cert.as_ref() {
        let cert = fs::read(cert_path).map_err(|source| SendError::File {
            path: cert_path.clone(),
            source,
        })?;
        let key = match request.client_cert_key.as_ref() {
            Some(key_path) => fs::read(key_path).map_err(|source| SendError::File {
                path: key_path.clone(),
                source,
            })?,
            None => {
                return Err(SendError::Request(
                    "a client certificate needs both a certificate and a key".into(),
                ));
            }
        };
        let mut pem = cert;
        pem.push(b'\n');
        pem.extend_from_slice(&key);
        let identity = reqwest::Identity::from_pem(&pem)
            .map_err(|error| SendError::Request(format!("invalid client certificate: {error}")))?;
        builder = builder.identity(identity);
    }

    if let Some(ca_path) = request.ca_cert.as_ref() {
        let ca = fs::read(ca_path).map_err(|source| SendError::File {
            path: ca_path.clone(),
            source,
        })?;
        let certificates = reqwest::Certificate::from_pem_bundle(&ca)
            .map_err(|error| SendError::Request(format!("invalid CA certificate: {error}")))?;
        for certificate in certificates {
            builder = builder.add_root_certificate(certificate);
        }
    }

    builder
        .build()
        .map_err(|error| SendError::Request(error.to_string()))
}

fn execute(
    client: &reqwest::blocking::Client,
    method: &reqwest::Method,
    url: reqwest::Url,
    pairs: &[(String, String)],
    payload: &Payload,
) -> Result<reqwest::blocking::Response, SendError> {
    let mut headers = HeaderMap::new();
    for (name, value) in pairs {
        let name = HeaderName::from_bytes(name.as_bytes()).map_err(|_| SendError::Header {
            name: name.clone(),
            value: value.clone(),
        })?;
        let value = HeaderValue::from_str(value).map_err(|_| SendError::Header {
            name: name.as_str().to_string(),
            value: value.clone(),
        })?;
        headers.append(name, value);
    }
    if !headers.contains_key(reqwest::header::USER_AGENT) {
        headers.insert(
            reqwest::header::USER_AGENT,
            HeaderValue::from_static(concat!("cpman/", env!("CARGO_PKG_VERSION"))),
        );
    }

    let mut builder = client.request(method.clone(), url).headers(headers);

    builder = match payload {
        Payload::None => builder,
        Payload::Raw {
            bytes,
            content_type,
        } => {
            if let Some(content_type) = content_type {
                builder = builder.header(reqwest::header::CONTENT_TYPE, content_type);
            }
            builder.body(bytes.clone())
        }
        Payload::FormUrlEncoded(pairs) => {
            builder.header(
                reqwest::header::CONTENT_TYPE,
                "application/x-www-form-urlencoded",
            )
            .body(encode_form(pairs))
        }
        Payload::Multipart(fields) => {
            let mut form = reqwest::blocking::multipart::Form::new();
            for field in fields {
                if let Some(path) = &field.file {
                    let bytes = fs::read(path).map_err(|source| SendError::File {
                        path: path.clone(),
                        source,
                    })?;
                    let mut part = reqwest::blocking::multipart::Part::bytes(bytes);
                    if let Some(name) = path.file_name() {
                        part = part.file_name(name.to_string_lossy().into_owned());
                    }
                    if let Some(content_type) = &field.content_type {
                        part = part
                            .mime_str(content_type)
                            .map_err(|error| SendError::Request(error.to_string()))?;
                    }
                    form = form.part(field.name.clone(), part);
                } else {
                    form = form.text(field.name.clone(), field.value.clone().unwrap_or_default());
                }
            }
            builder.multipart(form)
        }
        Payload::File { path, content_type } => {
            let bytes = fs::read(path).map_err(|source| SendError::File {
                path: path.clone(),
                source,
            })?;
            if let Some(content_type) = content_type {
                builder = builder.header(reqwest::header::CONTENT_TYPE, content_type);
            }
            builder.body(bytes)
        }
    };

    builder
        .send()
        .map_err(|error| SendError::Request(describe_error(&error)))
}

/// The request-target used by Digest auth: path plus query.
fn digest_uri(url: &reqwest::Url) -> String {
    match url.query() {
        Some(query) => format!("{}?{}", url.path(), query),
        None => url.path().to_string(),
    }
}

fn payload_bytes(payload: &Payload) -> Result<Vec<u8>, SendError> {
    match payload {
        Payload::None => Ok(Vec::new()),
        Payload::Raw { bytes, .. } => Ok(bytes.clone()),
        Payload::FormUrlEncoded(pairs) => Ok(encode_form(pairs).into_bytes()),
        Payload::File { path, .. } => fs::read(path).map_err(|source| SendError::File {
            path: path.clone(),
            source,
        }),
        // The multipart boundary is chosen by reqwest, so it cannot be signed here.
        Payload::Multipart(_) => Ok(Vec::new()),
    }
}

fn has_header(headers: &[(String, String)], name: &str) -> bool {
    headers
        .iter()
        .any(|(key, _)| key.eq_ignore_ascii_case(name))
}

fn encode_form(pairs: &[(String, String)]) -> String {
    use percent_encoding::{AsciiSet, CONTROLS, utf8_percent_encode};
    const FORM: &AsciiSet = &CONTROLS
        .add(b' ')
        .add(b'"')
        .add(b'#')
        .add(b'&')
        .add(b'+')
        .add(b'/')
        .add(b':')
        .add(b';')
        .add(b'<')
        .add(b'=')
        .add(b'>')
        .add(b'?')
        .add(b'@')
        .add(b'[')
        .add(b'\\')
        .add(b']')
        .add(b'^')
        .add(b'`')
        .add(b'{')
        .add(b'|')
        .add(b'}');
    let mut out = String::new();
    for (index, (key, value)) in pairs.iter().enumerate() {
        if index > 0 {
            out.push('&');
        }
        out.push_str(&utf8_percent_encode(key, FORM).to_string());
        out.push('=');
        out.push_str(&utf8_percent_encode(value, FORM).to_string());
    }
    out
}

fn describe_error(error: &reqwest::Error) -> String {
    let mut message = error.to_string();
    let mut source = std::error::Error::source(error);
    while let Some(cause) = source {
        let text = cause.to_string();
        if !message.contains(&text) {
            message.push_str(": ");
            message.push_str(&text);
        }
        source = cause.source();
    }
    message
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;

    fn serve_once(response: &'static str) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buffer = [0u8; 8192];
                let _ = stream.read(&mut buffer);
                let _ = stream.write_all(response.as_bytes());
            }
        });
        format!("http://{address}/hello?x=1")
    }

    #[test]
    fn sends_and_captures_a_response() {
        let response = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 12\r\nConnection: close\r\n\r\n{\"ok\":true}\n";
        let url = serve_once(response);
        let prepared = PreparedRequest {
            method: "GET".into(),
            url,
            headers: vec![("X-Test".into(), "1".into())],
            payload: Payload::None,
            timeout: Duration::from_secs(5),
            follow_redirects: true,
            verify_tls: true,
            auth: PreparedAuth::None,
            proxy_url: None,
            proxy_no_proxy: None,
            client_cert: None,
            client_cert_key: None,
            ca_cert: None,
        };
        let data = send(&prepared).unwrap();
        assert_eq!(data.status, 200);
        assert_eq!(data.reason, "OK");
        assert_eq!(data.text().as_deref(), Some("{\"ok\":true}\n"));
        assert_eq!(data.pretty_json().as_deref(), Some("{\n  \"ok\": true\n}"));
    }

    #[test]
    fn reports_connection_errors() {
        let prepared = PreparedRequest {
            method: "GET".into(),
            url: "http://127.0.0.1:9/nothing".into(),
            headers: Vec::new(),
            payload: Payload::None,
            timeout: Duration::from_millis(300),
            follow_redirects: false,
            verify_tls: true,
            auth: PreparedAuth::None,
            proxy_url: None,
            proxy_no_proxy: None,
            client_cert: None,
            client_cert_key: None,
            ca_cert: None,
        };
        assert!(send(&prepared).is_err());
    }
}
