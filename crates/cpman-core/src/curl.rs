//! cURL import and export.

use crate::http::{Payload, PreparedRequest};
use crate::model::{Auth, BodyKind, KeyValue, Request, ValueKind};

#[derive(Debug, thiserror::Error)]
pub enum CurlError {
    #[error("the command is empty")]
    Empty,
    #[error("the command has an unterminated quote")]
    UnterminatedQuote,
    #[error("the command does not start with curl")]
    NotCurl,
}

/// Parses a cURL command line into a request.
pub fn parse(command: &str) -> Result<Request, CurlError> {
    let tokens = tokenize(command)?;
    if tokens.is_empty() {
        return Err(CurlError::Empty);
    }
    let program = tokens[0]
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(&tokens[0])
        .to_ascii_lowercase();
    if program != "curl" && program != "curl.exe" {
        return Err(CurlError::NotCurl);
    }
    let start = 1;

    let mut request = Request::default();
    request.name = "Imported Request".to_string();
    let mut method: Option<String> = None;
    let mut url: Option<String> = None;
    let mut data: Vec<String> = Vec::new();
    let mut form: Vec<KeyValue> = Vec::new();
    let mut basic: Option<String> = None;
    let mut cookies: Option<String> = None;
    let mut head = false;
    let mut get = false;

    let mut index = start;
    while index < tokens.len() {
        let token = &tokens[index];
        let take_value = |index: &mut usize, tokens: &[String]| -> Option<String> {
            *index += 1;
            tokens.get(*index).cloned()
        };

        match token.as_str() {
            "-X" | "--request" => {
                if let Some(value) = take_value(&mut index, &tokens) {
                    method = Some(value.to_ascii_uppercase());
                }
            }
            "-H" | "--header" => {
                if let Some(value) = take_value(&mut index, &tokens)
                    && let Some((key, val)) = split_header(&value)
                {
                    request.headers.push(KeyValue::new(key, val));
                }
            }
            "-d" | "--data" | "--data-raw" | "--data-ascii" | "--data-binary"
            | "--data-urlencode" => {
                if let Some(value) = take_value(&mut index, &tokens) {
                    data.push(value);
                }
            }
            "-F" | "--form" => {
                if let Some(value) = take_value(&mut index, &tokens) {
                    if let Some((key, val)) = value.split_once('=') {
                        let mut field = KeyValue::new(key, val.trim_start_matches('@').trim_start_matches('<'));
                        if val.starts_with('@') || val.starts_with('<') {
                            field.kind = ValueKind::File;
                        }
                        form.push(field);
                    }
                }
            }
            "-u" | "--user" => {
                if let Some(value) = take_value(&mut index, &tokens) {
                    basic = Some(value);
                }
            }
            "-b" | "--cookie" => {
                if let Some(value) = take_value(&mut index, &tokens) {
                    cookies = Some(value);
                }
            }
            "-A" | "--user-agent" => {
                if let Some(value) = take_value(&mut index, &tokens) {
                    request.headers.push(KeyValue::new("User-Agent", value));
                }
            }
            "-e" | "--referer" => {
                if let Some(value) = take_value(&mut index, &tokens) {
                    request.headers.push(KeyValue::new("Referer", value));
                }
            }
            "--url" => {
                if let Some(value) = take_value(&mut index, &tokens) {
                    url = Some(value);
                }
            }
            "-I" | "--head" => head = true,
            "-G" | "--get" => get = true,
            "-k" | "--insecure" | "-L" | "--location" | "--no-location" => {}
            "-o" | "--output" | "--max-time" | "--connect-timeout" | "--retry" => {
                let _ = take_value(&mut index, &tokens);
            }
            "--compressed" | "-s" | "--silent" | "-S" | "--show-error" | "-v" | "--verbose"
            | "-#" | "--progress-bar" | "-f" | "--fail" | "-i" | "--include" => {}
            other if !other.starts_with('-') => {
                if url.is_none() {
                    url = Some(other.to_string());
                }
            }
            _ => {}
        }
        index += 1;
    }

    request.url = url.unwrap_or_default();
    let body_text = data.join("&");

    if head {
        request.method = "HEAD".into();
    } else if let Some(method) = method {
        request.method = method;
    } else if !form.is_empty() || !body_text.is_empty() {
        request.method = "POST".into();
    } else {
        request.method = "GET".into();
    }

    if get {
        request.method = "GET".into();
        if !body_text.is_empty() {
            // Move the data into the query string.
            for (key, value) in url::form_urlencoded::parse(body_text.as_bytes()) {
                request.params.push(KeyValue::new(key.into_owned(), value.into_owned()));
            }
        }
    } else if !form.is_empty() {
        request.body.kind = BodyKind::Multipart;
        request.body.form = form;
    } else if !body_text.is_empty() {
        let looks_json = {
            let trimmed = body_text.trim_start();
            (trimmed.starts_with('{') || trimmed.starts_with('['))
                && serde_json::from_str::<serde_json::Value>(&body_text).is_ok()
        };
        request.body.kind = if looks_json { BodyKind::Json } else { BodyKind::Text };
        request.body.text = body_text;
        if looks_json && !request.headers.iter().any(|h| h.key.eq_ignore_ascii_case("content-type")) {
            request
                .headers
                .push(KeyValue::new("Content-Type", "application/json"));
        }
    }

    if let Some(user) = basic {
        let (username, password) = user.split_once(':').unwrap_or((user.as_str(), ""));
        request.auth = Auth::Basic {
            username: username.to_string(),
            password: password.to_string(),
        };
        request
            .headers
            .retain(|header| !header.key.eq_ignore_ascii_case("authorization"));
    }
    if let Some(cookies) = cookies {
        request.headers.push(KeyValue::new("Cookie", cookies));
    }

    if let Some(path) = request.url.split('?').next() {
        let name = path
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .filter(|segment| !segment.is_empty())
            .unwrap_or("Request");
        request.name = format!("{name}");
    }
    request.absorb_query();
    Ok(request)
}

fn split_header(value: &str) -> Option<(String, String)> {
    let (key, val) = value.split_once(':')?;
    Some((key.trim().to_string(), val.trim().to_string()))
}

/// Splits a shell-ish command line the way cURL's arguments usually appear.
pub fn tokenize(input: &str) -> Result<Vec<String>, CurlError> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut has_token = false;
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\'' => {
                has_token = true;
                loop {
                    match chars.next() {
                        Some('\'') => break,
                        Some(ch) => current.push(ch),
                        None => return Err(CurlError::UnterminatedQuote),
                    }
                }
            }
            '"' => {
                has_token = true;
                loop {
                    match chars.next() {
                        Some('"') => break,
                        Some('\\') => {
                            if let Some(escaped) = chars.next() {
                                current.push(match escaped {
                                    'n' => '\n',
                                    't' => '\t',
                                    'r' => '\r',
                                    other => other,
                                });
                            }
                        }
                        Some(ch) => current.push(ch),
                        None => return Err(CurlError::UnterminatedQuote),
                    }
                }
            }
            '\\' => {
                match chars.next() {
                    // A backslash before a newline continues the command.
                    Some('\r') => {
                        if chars.peek() == Some(&'\n') {
                            chars.next();
                        }
                    }
                    Some('\n') => {}
                    Some(escaped) => {
                        has_token = true;
                        current.push(escaped);
                    }
                    None => {}
                }
            }
            ch if ch.is_whitespace() => {
                if has_token {
                    tokens.push(std::mem::take(&mut current));
                    has_token = false;
                }
            }
            ch => {
                has_token = true;
                current.push(ch);
            }
        }
    }
    if has_token {
        tokens.push(current);
    }
    Ok(tokens)
}

/// Renders the prepared request as a copy-pasteable cURL command.
pub fn to_curl(request: &PreparedRequest) -> String {
    let mut parts = vec!["curl".to_string()];
    if request.method != "GET" {
        parts.push("-X".into());
        parts.push(quote(&request.method));
    }
    parts.push(quote(&request.url));
    for (key, value) in &request.headers {
        parts.push("-H".into());
        parts.push(quote(&format!("{key}: {value}")));
    }
    match &request.payload {
        Payload::None => {}
        Payload::Raw { bytes, .. } => {
            parts.push("--data-raw".into());
            parts.push(quote(&String::from_utf8_lossy(bytes)));
        }
        Payload::FormUrlEncoded(pairs) => {
            parts.push("--data-urlencode".into());
            parts.push(quote(&url::form_urlencoded::Serializer::new(String::new())
                .extend_pairs(pairs)
                .finish()));
        }
        Payload::Multipart(fields) => {
            for field in fields {
                let value = match (&field.value, &field.file) {
                    (_, Some(path)) => format!("{}@{}", field.name, path.display()),
                    (Some(value), None) => format!("{}={}", field.name, value),
                    (None, None) => continue,
                };
                parts.push("-F".into());
                parts.push(quote(&value));
            }
        }
        Payload::File { path, .. } => {
            parts.push("--data-binary".into());
            parts.push(quote(&format!("@{}", path.display())));
        }
    }
    if !request.follow_redirects {
        parts.push("--no-location".into());
    }
    if !request.verify_tls {
        parts.push("--insecure".into());
    }
    if request.timeout.as_secs() != 30 {
        parts.push("--max-time".into());
        parts.push(request.timeout.as_secs().to_string());
    }
    parts.join(" ")
}

fn quote(value: &str) -> String {
    if value.is_empty() {
        return "''".to_string();
    }
    if value
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "._-/:?&=%@+,[]~".contains(c))
    {
        return value.to_string();
    }
    format!("'{}'", value.replace('\'', "'\\''"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::PreparedRequest;
    use std::time::Duration;

    #[test]
    fn parses_a_typical_command() {
        let command = r#"curl -X POST 'https://api.example.test/users?page=2' \
            -H 'Content-Type: application/json' \
            -H "Authorization: Bearer abc" \
            -d '{"name":"Ada","admin":true}'"#;
        let request = parse(command).unwrap();
        assert_eq!(request.method, "POST");
        assert_eq!(request.url, "https://api.example.test/users");
        assert_eq!(request.params.len(), 1);
        assert_eq!(request.params[0].key, "page");
        assert_eq!(request.body.kind, BodyKind::Json);
        assert_eq!(request.body.text, "{\"name\":\"Ada\",\"admin\":true}");
        assert!(
            request
                .headers
                .iter()
                .any(|h| h.key == "Authorization" && h.value == "Bearer abc")
        );
    }

    #[test]
    fn parses_user_and_forms() {
        let request = parse("curl -u user:pass -F name=Ada -F avatar=@/tmp/a.png https://x.test").unwrap();
        assert!(matches!(request.auth, Auth::Basic { .. }));
        assert_eq!(request.body.kind, BodyKind::Multipart);
        assert_eq!(request.body.form[1].kind, ValueKind::File);
        assert_eq!(request.method, "POST");
    }

    #[test]
    fn round_trips_through_curl() {
        let prepared = PreparedRequest {
            method: "PUT".into(),
            url: "https://api.example.test/items?id=7".into(),
            headers: vec![
                ("Content-Type".into(), "application/json".into()),
                ("X-Note".into(), "it's fine".into()),
            ],
            payload: Payload::Raw {
                bytes: br#"{"a":1}"#.to_vec(),
                content_type: None,
            },
            timeout: Duration::from_secs(30),
            follow_redirects: true,
            verify_tls: true,
            auth: crate::http::PreparedAuth::None,
            proxy_url: None,
            proxy_no_proxy: None,
            client_cert: None,
            client_cert_key: None,
            ca_cert: None,
        };
        let command = to_curl(&prepared);
        let parsed = parse(&command).unwrap();
        assert_eq!(parsed.method, "PUT");
        assert_eq!(parsed.url, "https://api.example.test/items");
        assert_eq!(parsed.params[0].value, "7");
        assert_eq!(parsed.body.text, "{\"a\":1}");
        assert!(
            parsed
                .headers
                .iter()
                .any(|h| h.key == "X-Note" && h.value == "it's fine")
        );
    }

    #[test]
    fn tokenizes_quotes_and_escapes() {
        let tokens = tokenize(r#"curl "a b" 'c d' e\ f "x\"y""#).unwrap();
        assert_eq!(tokens, vec!["curl", "a b", "c d", "e f", "x\"y"]);
    }
}
