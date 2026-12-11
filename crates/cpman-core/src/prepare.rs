//! Turns a stored request plus its environment into a concrete HTTP request.

use base64::Engine;
use url::Url;

use crate::http::{MultipartField, Payload, PreparedAuth, PreparedRequest};
use crate::model::{ApiKeyLocation, Auth, BodyKind, Collection, Environment, KeyValue, Request, Workspace};
use crate::variables::{Resolver, effective_auth};

#[derive(Debug, Clone)]
pub struct Prepared {
    pub request: PreparedRequest,
    pub unresolved: Vec<String>,
    /// Non-fatal problems found while resolving, e.g. a JWT payload that will not sign.
    pub notes: Vec<String>,
}

/// Prepares `request` using the environment and collection variables that apply to it.
///
/// `collection` overrides the collection used for variables and inherited auth, for requests
/// that are not stored yet (as sent from the CLI).
pub fn prepare(
    workspace: &Workspace,
    request: &Request,
    environment: Option<&Environment>,
    collection: Option<&Collection>,
) -> Prepared {
    let stored = workspace.find_request(&request.id);
    let collection = collection.or_else(|| stored.as_ref().map(|(collection, _, _)| *collection));
    let inherited = if stored.is_some() {
        workspace.inherited_auths(&request.id)
    } else {
        collection
            .map(|collection| vec![collection.auth.clone()])
            .unwrap_or_default()
    };
    let environment = environment
        .or_else(|| workspace.active_environment())
        .map(|environment| environment.variables.as_slice());
    let collection_variables = collection.map(|c| c.variables.as_slice());
    let resolver = Resolver::new(environment, collection_variables, &workspace.globals);

    let mut unresolved = Vec::new();
    let resolve = |input: &str, unresolved: &mut Vec<String>| -> String {
        let resolved = resolver.resolve(input);
        for name in resolved.unresolved {
            if !unresolved.contains(&name) {
                unresolved.push(name);
            }
        }
        resolved.text
    };

    let base_url = resolve(&request.url, &mut unresolved);
    let mut url = normalize_url(&base_url);

    // Query parameters replace the URL's own query when there are any enabled ones.
    let has_params = request.params.iter().any(|param| param.enabled);
    if let Ok(mut parsed) = Url::parse(&url) {
        if has_params {
            let pairs: Vec<(String, String)> = request
                .params
                .iter()
                .filter(|param| param.enabled)
                .map(|param| {
                    (
                        resolve(&param.key, &mut unresolved),
                        resolve(&param.value, &mut unresolved),
                    )
                })
                .collect();
            parsed.set_query(None);
            {
                let mut query = parsed.query_pairs_mut();
                for (key, value) in &pairs {
                    query.append_pair(key, value);
                }
            }
            url = parsed.to_string();
        }
    }

    let mut headers: Vec<(String, String)> = request
        .headers
        .iter()
        .filter(|header| header.enabled)
        .map(|header| {
            (
                resolve(&header.key, &mut unresolved),
                resolve(&header.value, &mut unresolved),
            )
        })
        .collect();

    let auth = effective_auth(&request.auth, &inherited);
    let mut extra_query: Vec<(String, String)> = Vec::new();
    let mut notes: Vec<String> = Vec::new();
    let mut prepared_auth = PreparedAuth::None;
    match auth {
        Auth::Basic { username, password } => {
            if !has_header(&headers, "authorization") {
                let username = resolve(&username, &mut unresolved);
                let password = resolve(&password, &mut unresolved);
                let token = base64::engine::general_purpose::STANDARD
                    .encode(format!("{username}:{password}"));
                headers.push(("Authorization".into(), format!("Basic {token}")));
            }
        }
        Auth::Bearer { token } => {
            if !has_header(&headers, "authorization") {
                let token = resolve(&token, &mut unresolved);
                headers.push(("Authorization".into(), format!("Bearer {token}")));
            }
        }
        Auth::Apikey {
            key,
            value,
            location,
        } => {
            let key = resolve(&key, &mut unresolved);
            let value = resolve(&value, &mut unresolved);
            match location {
                ApiKeyLocation::Header => {
                    if !has_header(&headers, &key) {
                        headers.push((key, value));
                    }
                }
                ApiKeyLocation::Query => extra_query.push((key, value)),
            }
        }
        Auth::Oauth2 {
            access_token,
            add_token_to_header,
            ..
        } => {
            let token = resolve(&access_token, &mut unresolved);
            if !token.trim().is_empty() {
                if add_token_to_header {
                    if !has_header(&headers, "authorization") {
                        headers.push(("Authorization".into(), format!("Bearer {token}")));
                    }
                } else {
                    extra_query.push(("access_token".into(), token));
                }
            } else {
                notes.push("OAuth 2.0 has no access token yet; use Get token first.".into());
            }
        }
        Auth::Digest { username, password } => {
            prepared_auth = PreparedAuth::Digest {
                username: resolve(&username, &mut unresolved),
                password: resolve(&password, &mut unresolved),
            };
        }
        Auth::Jwt {
            algorithm,
            secret,
            payload,
            prefix,
        } => {
            let secret = resolve(&secret, &mut unresolved);
            let payload = {
                let resolved = resolve(&payload, &mut unresolved);
                if resolved.trim().is_empty() {
                    "{}".to_string()
                } else {
                    resolved
                }
            };
            match crate::auth_extra::jwt_authorization(algorithm, &secret, &payload) {
                Ok(token) => {
                    let prefix = resolve(&prefix, &mut unresolved);
                    let value = if prefix.trim().is_empty() {
                        token
                    } else {
                        format!("{} {token}", prefix.trim())
                    };
                    if !has_header(&headers, "authorization") {
                        headers.push(("Authorization".into(), value));
                    }
                }
                Err(error) => notes.push(format!("JWT: {error}")),
            }
        }
        Auth::Awssigv4 {
            access_key,
            secret_key,
            session_token,
            region,
            service,
        } => {
            prepared_auth = PreparedAuth::Aws {
                access_key: resolve(&access_key, &mut unresolved),
                secret_key: resolve(&secret_key, &mut unresolved),
                session_token: resolve(&session_token, &mut unresolved),
                region: resolve(&region, &mut unresolved),
                service: resolve(&service, &mut unresolved),
            };
        }
        Auth::None | Auth::Inherit => {}
    }

    if !extra_query.is_empty()
        && let Ok(mut parsed) = Url::parse(&url)
    {
        {
            let mut query = parsed.query_pairs_mut();
            for (key, value) in &extra_query {
                query.append_pair(key, value);
            }
        }
        url = parsed.to_string();
    }

    let payload = build_payload(
        request,
        &resolver,
        &mut unresolved,
        &mut headers,
    );

    // Requests with variables left over are still sent, with the placeholders intact, so the
    // response usually shows what is wrong; the caller decides whether to warn.

    let settings = &workspace.settings;
    Prepared {
        request: PreparedRequest {
            method: request.method.clone(),
            url,
            headers,
            payload,
            timeout: std::time::Duration::from_secs(settings.timeout_secs.max(1)),
            follow_redirects: settings.follow_redirects,
            verify_tls: settings.verify_tls,
            auth: prepared_auth,
            proxy_url: (!settings.proxy_url.trim().is_empty()).then(|| settings.proxy_url.clone()),
            proxy_no_proxy: (!settings.proxy_no_proxy.trim().is_empty())
                .then(|| settings.proxy_no_proxy.clone()),
            client_cert: (!settings.client_cert_path.trim().is_empty())
                .then(|| std::path::PathBuf::from(settings.client_cert_path.trim())),
            client_cert_key: (!settings.client_key_path.trim().is_empty())
                .then(|| std::path::PathBuf::from(settings.client_key_path.trim())),
            ca_cert: (!settings.ca_cert_path.trim().is_empty())
                .then(|| std::path::PathBuf::from(settings.ca_cert_path.trim())),
        },
        unresolved,
        notes,
    }
}

fn build_payload(
    request: &Request,
    resolver: &Resolver,
    unresolved: &mut Vec<String>,
    headers: &mut Vec<(String, String)>,
) -> Payload {
    let mut resolve = |input: &str| -> String {
        let resolved = resolver.resolve(input);
        for name in resolved.unresolved {
            if !unresolved.contains(&name) {
                unresolved.push(name);
            }
        }
        resolved.text
    };

    let payload = match request.body.kind {
        BodyKind::None => Payload::None,
        BodyKind::Json | BodyKind::Text | BodyKind::Xml => {
            let text = resolve(&request.body.text);
            if text.is_empty() {
                Payload::None
            } else {
                set_default_content_type(headers, request.body.kind.content_type());
                Payload::Raw {
                    bytes: text.into_bytes(),
                    content_type: None,
                }
            }
        }
        BodyKind::Form => {
            let pairs: Vec<(String, String)> = request
                .body
                .form
                .iter()
                .filter(|field| field.enabled && !field.key.is_empty())
                .map(|field| (resolve(&field.key), resolve(&field.value)))
                .collect();
            if pairs.is_empty() {
                Payload::None
            } else {
                set_default_content_type(headers, Some("application/x-www-form-urlencoded"));
                Payload::FormUrlEncoded(pairs)
            }
        }
        BodyKind::Multipart => {
            let fields: Vec<MultipartField> = request
                .body
                .form
                .iter()
                .filter(|field| field.enabled && !field.key.is_empty())
                .map(|field| MultipartField {
                    name: resolve(&field.key),
                    value: Some(resolve(&field.value)),
                    file: match field.kind {
                        crate::model::ValueKind::File => {
                            let path = resolve(&field.value);
                            (!path.trim().is_empty()).then(|| std::path::PathBuf::from(path))
                        }
                        crate::model::ValueKind::Text => None,
                    },
                    content_type: None,
                })
                .collect();
            if fields.is_empty() {
                Payload::None
            } else {
                Payload::Multipart(fields)
            }
        }
        BodyKind::Graphql => {
            let query = resolve(&request.body.graphql_query);
            if query.trim().is_empty() {
                Payload::None
            } else {
                let variables_text = resolve(&request.body.graphql_variables);
                let variables: serde_json::Value = if variables_text.trim().is_empty() {
                    serde_json::json!({})
                } else {
                    serde_json::from_str(&variables_text)
                        .unwrap_or_else(|_| serde_json::json!({}))
                };
                let body = serde_json::json!({ "query": query, "variables": variables });
                set_default_content_type(headers, Some(request.body.kind.content_type().unwrap_or("application/json")));
                Payload::Raw {
                    bytes: body.to_string().into_bytes(),
                    content_type: None,
                }
            }
        }
        BodyKind::Binary => {
            let path = resolve(&request.body.file_path);
            if path.trim().is_empty() {
                Payload::None
            } else {
                set_default_content_type(headers, Some("application/octet-stream"));
                Payload::File {
                    path: std::path::PathBuf::from(path),
                    content_type: None,
                }
            }
        }
    };
    payload
}

fn set_default_content_type(headers: &mut Vec<(String, String)>, content_type: Option<&str>) {
    if let Some(content_type) = content_type
        && !has_header(headers, "content-type")
    {
        headers.push(("Content-Type".into(), content_type.to_string()));
    }
}

fn has_header(headers: &[(String, String)], name: &str) -> bool {
    headers
        .iter()
        .any(|(key, _)| key.eq_ignore_ascii_case(name))
}

fn normalize_url(input: &str) -> String {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if trimmed.contains("://") {
        return trimmed.to_string();
    }
    if trimmed.starts_with("localhost")
        || trimmed.starts_with("127.")
        || trimmed.starts_with('[')
        || trimmed.chars().next().is_some_and(|c| c.is_ascii_digit())
    {
        return format!("http://{trimmed}");
    }
    format!("https://{trimmed}")
}

/// A short preview of the concrete URL, used by the interface and by tools.
pub fn preview_url(workspace: &Workspace, request: &Request, environment: Option<&Environment>) -> String {
    prepare(workspace, request, environment, None).request.url
}

pub fn enabled_values(values: &[KeyValue]) -> impl Iterator<Item = (&str, &str)> {
    values
        .iter()
        .filter(|value| value.enabled)
        .map(|value| (value.key.as_str(), value.value.as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Body, Request, Workspace};

    #[test]
    fn substitutes_variables_and_params() {
        let mut workspace = Workspace::default();
        let mut environment = Environment::new("Test");
        environment
            .variables
            .push(KeyValue::new("base", "https://api.example.test"));
        environment.variables.push(KeyValue::new("token", "abc"));
        workspace.environments.push(environment);
        workspace.active_environment = Some(workspace.environments.last().unwrap().id.clone());

        let mut request = Request::new("Test", "GET", "{{base}}/users");
        request.params.push(KeyValue::new("q", "{{token}}"));
        request.params.push(KeyValue::disabled("skip", "1"));
        request
            .headers
            .push(KeyValue::new("X-Token", "{{token}}"));

        let prepared = prepare(&workspace, &request, None, None);
        assert_eq!(
            prepared.request.url,
            "https://api.example.test/users?q=abc"
        );
        assert!(
            prepared
                .request
                .headers
                .iter()
                .any(|(key, value)| key == "X-Token" && value == "abc")
        );
        assert!(prepared.unresolved.is_empty());
    }

    #[test]
    fn adds_bearer_auth_and_json_content_type() {
        let workspace = Workspace::default();
        let mut request = Request::new("Test", "POST", "https://api.example.test/items");
        request.auth = Auth::Bearer {
            token: "secret".into(),
        };
        request.body = Body {
            kind: BodyKind::Json,
            text: "{\"name\":\"x\"}".into(),
            ..Body::default()
        };
        let prepared = prepare(&workspace, &request, None, None);
        assert!(prepared.request.headers.iter().any(|(key, value)| {
            key.eq_ignore_ascii_case("authorization") && value == "Bearer secret"
        }));
        assert!(prepared.request.headers.iter().any(|(key, value)| {
            key.eq_ignore_ascii_case("content-type") && value == "application/json"
        }));
        assert!(matches!(prepared.request.payload, Payload::Raw { .. }));
    }

    #[test]
    fn bare_hosts_get_a_scheme() {
        assert_eq!(normalize_url("example.com/a"), "https://example.com/a");
        assert_eq!(normalize_url("localhost:8080"), "http://localhost:8080");
        assert_eq!(normalize_url("127.0.0.1:9/x"), "http://127.0.0.1:9/x");
    }
}
