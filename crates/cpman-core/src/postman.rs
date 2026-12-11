//! Postman Collection v2.1 and environment import/export.

use serde_json::{Map, Value, json};

use crate::model::{
    ApiKeyLocation, Auth, Body, BodyKind, Collection, Environment, Folder, Item, KeyValue, Request,
    ValueKind,
};

pub const SCHEMA_V21: &str = "https://schema.getpostman.com/json/collection/v2.1.0/collection.json";

#[derive(Debug, thiserror::Error)]
pub enum PostmanError {
    #[error("invalid JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("the document is not a Postman collection or environment")]
    Unrecognized,
}

pub struct Imported {
    pub collections: Vec<Collection>,
    pub environments: Vec<Environment>,
}

/// Reads a Postman collection or environment export.
pub fn import(text: &str, name_override: Option<&str>) -> Result<Imported, PostmanError> {
    let value: Value = serde_json::from_str(text)?;
    if value.get("values").is_some() && value.get("item").is_none() {
        let mut environment = environment_from(&value);
        if let Some(name) = name_override {
            environment.name = name.to_string();
        }
        return Ok(Imported {
            collections: Vec::new(),
            environments: vec![environment],
        });
    }
    if value.get("item").is_none() && value.get("info").is_none() {
        return Err(PostmanError::Unrecognized);
    }
    // A full Postman data export wraps collections in an array.
    if let Some(items) = value.as_array() {
        let mut collections = Vec::new();
        let mut environments = Vec::new();
        for entry in items {
            if entry.get("values").is_some() {
                environments.push(environment_from(entry));
            } else if entry.get("item").is_some() {
                collections.push(collection_from(entry));
            }
        }
        if name_override.is_some() && collections.len() == 1 {
            collections[0].name = name_override.unwrap().to_string();
        }
        return Ok(Imported {
            collections,
            environments,
        });
    }
    let mut collection = collection_from(&value);
    if let Some(name) = name_override {
        collection.name = name.to_string();
    }
    Ok(Imported {
        collections: vec![collection],
        environments: Vec::new(),
    })
}

fn collection_from(value: &Value) -> Collection {
    let info = value.get("info").cloned().unwrap_or(Value::Null);
    let name = string_field(&info, "name").unwrap_or_else(|| "Imported Collection".into());
    let mut collection = Collection::new(name);
    collection.description = description(&info);
    collection.auth = value.get("auth").map(auth_from).unwrap_or_default();
    collection.variables = variables_from(value.get("variable"));
    if let Some(items) = value.get("item").and_then(Value::as_array) {
        for item in items {
            if let Some(item) = item_from(item) {
                collection.items.push(item);
            }
        }
    }
    collection
}

fn item_from(value: &Value) -> Option<Item> {
    if let Some(children) = value.get("item").and_then(Value::as_array) {
        let mut folder = Folder::new(string_field(value, "name").unwrap_or_else(|| "Folder".into()));
        folder.description = description(value);
        folder.auth = value.get("auth").map(auth_from).unwrap_or_default();
        for child in children {
            if let Some(child) = item_from(child) {
                folder.items.push(child);
            }
        }
        return Some(Item::Folder(folder));
    }
    let request = value.get("request")?;
    Some(Item::Request(request_from(value, request)))
}

fn request_from(item: &Value, value: &Value) -> Request {
    let mut request = Request::default();
    request.name = string_field(item, "name").unwrap_or_else(|| "Imported Request".into());
    request.description = description(item);
    if let Some(method) = string_field(value, "method") {
        request.method = method.to_ascii_uppercase();
    }
    let (url, params) = url_from(value.get("url"));
    request.url = url;
    request.params = params;
    if let Some(headers) = value.get("header").and_then(Value::as_array) {
        for header in headers {
            let key = string_field(header, "key").unwrap_or_default();
            let val = string_field(header, "value").unwrap_or_default();
            if key.is_empty() && val.is_empty() {
                continue;
            }
            let mut entry = KeyValue::new(key, val);
            entry.enabled = !header.get("disabled").and_then(Value::as_bool).unwrap_or(false);
            request.headers.push(entry);
        }
    }
    request.body = body_from(value.get("body"));
    request.auth = value.get("auth").map(auth_from).unwrap_or_default();
    request
}

fn url_from(value: Option<&Value>) -> (String, Vec<KeyValue>) {
    let Some(value) = value else {
        return (String::new(), Vec::new());
    };
    if let Some(text) = value.as_str() {
        return split_query(text);
    }
    let raw = value
        .get("raw")
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| {
            let host = value
                .get("host")
                .map(join_host)
                .unwrap_or_default();
            let path = value
                .get("path")
                .and_then(Value::as_array)
                .map(|segments| {
                    segments
                        .iter()
                        .filter_map(|segment| segment.as_str())
                        .collect::<Vec<_>>()
                        .join("/")
                })
                .unwrap_or_default();
            let protocol = value
                .get("protocol")
                .and_then(Value::as_str)
                .unwrap_or("http");
            if path.is_empty() {
                format!("{protocol}://{host}")
            } else {
                format!("{protocol}://{host}/{path}")
            }
        });
    let (base, mut params) = split_query(&raw);
    if let Some(query) = value.get("query").and_then(Value::as_array) {
        params.clear();
        for entry in query {
            let mut param = KeyValue::new(
                string_field(entry, "key").unwrap_or_default(),
                string_field(entry, "value").unwrap_or_default(),
            );
            param.enabled = !entry.get("disabled").and_then(Value::as_bool).unwrap_or(false);
            params.push(param);
        }
    }
    (base, params)
}

fn join_host(value: &Value) -> String {
    match value {
        Value::Array(parts) => parts
            .iter()
            .filter_map(|part| part.as_str())
            .collect::<Vec<_>>()
            .join("."),
        Value::String(host) => host.clone(),
        _ => String::new(),
    }
}

/// Splits `https://host/path?a=1&b=2` without requiring a parseable URL.
fn split_query(text: &str) -> (String, Vec<KeyValue>) {
    let Some((base, query)) = text.split_once('?') else {
        return (text.to_string(), Vec::new());
    };
    let params = url::form_urlencoded::parse(query.as_bytes())
        .map(|(key, value)| KeyValue::new(key.into_owned(), value.into_owned()))
        .collect();
    (base.to_string(), params)
}

pub fn body_from(value: Option<&Value>) -> Body {
    let Some(value) = value else {
        return Body::default();
    };
    let mode = value.get("mode").and_then(Value::as_str).unwrap_or("none");
    let mut body = Body::default();
    match mode {
        "raw" => {
            let language = value
                .pointer("/options/raw/language")
                .and_then(Value::as_str)
                .unwrap_or("");
            body.kind = match language {
                "json" => BodyKind::Json,
                "xml" => BodyKind::Xml,
                _ => BodyKind::Text,
            };
            body.text = value.get("raw").and_then(Value::as_str).unwrap_or("").to_string();
            if body.kind == BodyKind::Text
                && let Ok(parsed) = serde_json::from_str::<Value>(&body.text)
                && (parsed.is_object() || parsed.is_array())
            {
                body.kind = BodyKind::Json;
            }
        }
        "urlencoded" => {
            body.kind = BodyKind::Form;
            body.form = form_from(value.get("urlencoded"), false);
        }
        "formdata" => {
            body.kind = BodyKind::Multipart;
            body.form = form_from(value.get("formdata"), true);
        }
        "file" => {
            body.kind = BodyKind::Binary;
            body.file_path = value
                .pointer("/file/src")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
        }
        "graphql" => {
            body.kind = BodyKind::Graphql;
            let graphql = value.get("graphql");
            body.graphql_query = graphql
                .and_then(|graphql| graphql.get("query"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            body.graphql_variables = match graphql.and_then(|graphql| graphql.get("variables")) {
                Some(Value::String(text)) => text.clone(),
                Some(other) if !other.is_null() => other.to_string(),
                _ => String::new(),
            };
        }
        _ => {}
    }
    body
}

fn form_from(value: Option<&Value>, multipart: bool) -> Vec<KeyValue> {
    let Some(entries) = value.and_then(Value::as_array) else {
        return Vec::new();
    };
    entries
        .iter()
        .filter_map(|entry| {
            let key = string_field(entry, "key").unwrap_or_default();
            let kind = if multipart && entry.get("type").and_then(Value::as_str) == Some("file") {
                ValueKind::File
            } else {
                ValueKind::Text
            };
            let raw_value = if kind == ValueKind::File {
                match entry.get("src") {
                    Some(Value::Array(paths)) => paths
                        .first()
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    Some(Value::String(path)) => path.clone(),
                    _ => String::new(),
                }
            } else {
                string_field(entry, "value").unwrap_or_default()
            };
            if key.is_empty() && raw_value.is_empty() {
                return None;
            }
            let mut field = KeyValue::new(key, raw_value);
            field.kind = kind;
            field.enabled = !entry.get("disabled").and_then(Value::as_bool).unwrap_or(false);
            Some(field)
        })
        .collect()
}

pub fn auth_from(value: &Value) -> Auth {
    match value.get("type").and_then(Value::as_str).unwrap_or("noauth") {
        "basic" => Auth::Basic {
            username: auth_param(value, "basic", "username"),
            password: auth_param(value, "basic", "password"),
        },
        "bearer" => Auth::Bearer {
            token: auth_param(value, "bearer", "token"),
        },
        "apikey" => {
            let location = auth_param(value, "apikey", "in");
            Auth::Apikey {
                key: auth_param(value, "apikey", "key"),
                value: auth_param(value, "apikey", "value"),
                location: if location.eq_ignore_ascii_case("query") {
                    ApiKeyLocation::Query
                } else {
                    ApiKeyLocation::Header
                },
            }
        }
        "oauth2" => {
            let grant = auth_param(value, "oauth2", "grant_type");
            Auth::Oauth2 {
                grant_type: match grant.as_str() {
                    "client_credentials" => crate::model::OAuth2Grant::ClientCredentials,
                    "password" => crate::model::OAuth2Grant::Password,
                    "refresh_token" => crate::model::OAuth2Grant::RefreshToken,
                    _ => crate::model::OAuth2Grant::AuthorizationCode,
                },
                auth_url: auth_param(value, "oauth2", "authUrl"),
                token_url: auth_param(value, "oauth2", "accessTokenUrl"),
                client_id: auth_param(value, "oauth2", "clientId"),
                client_secret: auth_param(value, "oauth2", "clientSecret"),
                scope: auth_param(value, "oauth2", "scope"),
                redirect_uri: auth_param(value, "oauth2", "redirect_uri"),
                client_auth: crate::model::OAuth2ClientAuth::Header,
                username: String::new(),
                password: String::new(),
                access_token: auth_param(value, "oauth2", "accessToken"),
                refresh_token: auth_param(value, "oauth2", "refreshToken"),
                expires_at_ms: 0,
                add_token_to_header: true,
            }
        }
        "digest" => Auth::Digest {
            username: auth_param(value, "digest", "username"),
            password: auth_param(value, "digest", "password"),
        },
        "inherit" => Auth::Inherit,
        _ => Auth::None,
    }
}

fn auth_param(value: &Value, kind: &str, name: &str) -> String {
    value
        .get(kind)
        .and_then(Value::as_array)
        .and_then(|entries| {
            entries.iter().find_map(|entry| {
                (entry.get("key").and_then(Value::as_str) == Some(name))
                    .then(|| string_field(entry, "value").unwrap_or_default())
            })
        })
        .unwrap_or_default()
}

fn variables_from(value: Option<&Value>) -> Vec<KeyValue> {
    let Some(entries) = value.and_then(Value::as_array) else {
        return Vec::new();
    };
    entries
        .iter()
        .filter_map(|entry| {
            let key = string_field(entry, "key")?;
            let mut variable = KeyValue::new(key, string_field(entry, "value").unwrap_or_default());
            variable.enabled = !entry.get("disabled").and_then(Value::as_bool).unwrap_or(false);
            variable.secret = entry.get("type").and_then(Value::as_str) == Some("secret");
            Some(variable)
        })
        .collect()
}

fn environment_from(value: &Value) -> Environment {
    let mut environment =
        Environment::new(string_field(value, "name").unwrap_or_else(|| "Imported Environment".into()));
    environment.variables = variables_from(value.get("values"));
    environment
}

fn description(value: &Value) -> String {
    match value.get("description") {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Object(map)) => map
            .get("content")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        _ => String::new(),
    }
}

fn string_field(value: &Value, name: &str) -> Option<String> {
    value.get(name)?.as_str().map(str::to_string)
}

pub fn export_collection(collection: &Collection) -> Value {
    let mut info = Map::new();
    info.insert("_postman_id".into(), json!(collection.id));
    info.insert("name".into(), json!(collection.name));
    info.insert("schema".into(), json!(SCHEMA_V21));
    if !collection.description.is_empty() {
        info.insert("description".into(), json!(collection.description));
    }
    let mut root = Map::new();
    root.insert("info".into(), Value::Object(info));
    root.insert(
        "item".into(),
        Value::Array(collection.items.iter().map(item_to).collect()),
    );
    if !collection.variables.is_empty() {
        root.insert("variable".into(), variables_to(&collection.variables));
    }
    if !matches!(collection.auth, Auth::None | Auth::Inherit) {
        root.insert("auth".into(), auth_to(&collection.auth));
    }
    Value::Object(root)
}

fn item_to(item: &Item) -> Value {
    match item {
        Item::Folder(folder) => {
            let mut object = Map::new();
            object.insert("name".into(), json!(folder.name));
            if !folder.description.is_empty() {
                object.insert("description".into(), json!(folder.description));
            }
            object.insert(
                "item".into(),
                Value::Array(folder.items.iter().map(item_to).collect()),
            );
            if !matches!(folder.auth, Auth::None | Auth::Inherit) {
                object.insert("auth".into(), auth_to(&folder.auth));
            }
            Value::Object(object)
        }
        Item::Request(request) => {
            let mut object = Map::new();
            object.insert("name".into(), json!(request.name));
            if !request.description.is_empty() {
                object.insert("description".into(), json!(request.description));
            }
            object.insert("request".into(), request_to(request));
            object.insert("response".into(), Value::Array(Vec::new()));
            Value::Object(object)
        }
    }
}

fn request_to(request: &Request) -> Value {
    let mut object = Map::new();
    object.insert("method".into(), json!(request.method));
    object.insert("header".into(), headers_to(&request.headers));
    object.insert("url".into(), url_to(request));
    if request.body.kind != BodyKind::None {
        object.insert("body".into(), body_to(&request.body));
    }
    match &request.auth {
        Auth::None => {}
        auth => {
            object.insert("auth".into(), auth_to(auth));
        }
    }
    Value::Object(object)
}

fn url_to(request: &Request) -> Value {
    let mut raw = request.url.clone();
    if !request.params.is_empty() {
        let encoded = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(
                request
                    .params
                    .iter()
                    .filter(|param| param.enabled)
                    .map(|param| (param.key.as_str(), param.value.as_str())),
            )
            .finish();
        if !encoded.is_empty() {
            raw.push('?');
            raw.push_str(&encoded);
        }
    }
    json!({
        "raw": raw,
        "query": request.params.iter().map(|param| json!({
            "key": param.key,
            "value": param.value,
            "disabled": !param.enabled
        })).collect::<Vec<_>>()
    })
}

fn headers_to(headers: &[KeyValue]) -> Value {
    Value::Array(
        headers
            .iter()
            .map(|header| {
                json!({
                    "key": header.key,
                    "value": header.value,
                    "disabled": !header.enabled
                })
            })
            .collect(),
    )
}

fn body_to(body: &Body) -> Value {
    match body.kind {
        BodyKind::Json => json!({
            "mode": "raw",
            "raw": body.text,
            "options": { "raw": { "language": "json" } }
        }),
        BodyKind::Xml => json!({
            "mode": "raw",
            "raw": body.text,
            "options": { "raw": { "language": "xml" } }
        }),
        BodyKind::Text => json!({
            "mode": "raw",
            "raw": body.text,
            "options": { "raw": { "language": "text" } }
        }),
        BodyKind::Form => json!({
            "mode": "urlencoded",
            "urlencoded": body.form.iter().map(|field| json!({
                "key": field.key,
                "value": field.value,
                "disabled": !field.enabled,
                "type": "text"
            })).collect::<Vec<_>>()
        }),
        BodyKind::Multipart => json!({
            "mode": "formdata",
            "formdata": body.form.iter().map(|field| match field.kind {
                ValueKind::File => json!({
                    "key": field.key,
                    "type": "file",
                    "src": field.value,
                    "disabled": !field.enabled
                }),
                ValueKind::Text => json!({
                    "key": field.key,
                    "value": field.value,
                    "type": "text",
                    "disabled": !field.enabled
                }),
            }).collect::<Vec<_>>()
        }),
        BodyKind::Binary => json!({
            "mode": "file",
            "file": { "src": body.file_path }
        }),
        BodyKind::Graphql => json!({
            "mode": "graphql",
            "graphql": {
                "query": body.graphql_query,
                "variables": body.graphql_variables
            }
        }),
        BodyKind::None => Value::Null,
    }
}

fn auth_to(auth: &Auth) -> Value {
    match auth {
        Auth::None => json!({ "type": "noauth" }),
        Auth::Inherit => json!({ "type": "inherit" }),
        Auth::Basic { username, password } => json!({
            "type": "basic",
            "basic": [
                { "key": "username", "value": username, "type": "string" },
                { "key": "password", "value": password, "type": "string" }
            ]
        }),
        Auth::Bearer { token } => json!({
            "type": "bearer",
            "bearer": [{ "key": "token", "value": token, "type": "string" }]
        }),
        Auth::Apikey {
            key,
            value,
            location,
        } => json!({
            "type": "apikey",
            "apikey": [
                { "key": "key", "value": key, "type": "string" },
                { "key": "value", "value": value, "type": "string" },
                {
                    "key": "in",
                    "value": match location {
                        ApiKeyLocation::Header => "header",
                        ApiKeyLocation::Query => "query",
                    },
                    "type": "string"
                }
            ]
        }),
        Auth::Oauth2 {
            grant_type,
            auth_url,
            token_url,
            client_id,
            client_secret,
            scope,
            redirect_uri,
            access_token,
            refresh_token,
            ..
        } => json!({
            "type": "oauth2",
            "oauth2": [
                { "key": "grant_type", "value": grant_type.value(), "type": "string" },
                { "key": "authUrl", "value": auth_url, "type": "string" },
                { "key": "accessTokenUrl", "value": token_url, "type": "string" },
                { "key": "clientId", "value": client_id, "type": "string" },
                { "key": "clientSecret", "value": client_secret, "type": "string" },
                { "key": "scope", "value": scope, "type": "string" },
                { "key": "redirect_uri", "value": redirect_uri, "type": "string" },
                { "key": "accessToken", "value": access_token, "type": "string" },
                { "key": "refreshToken", "value": refresh_token, "type": "string" }
            ]
        }),
        Auth::Digest { username, password } => json!({
            "type": "digest",
            "digest": [
                { "key": "username", "value": username, "type": "string" },
                { "key": "password", "value": password, "type": "string" }
            ]
        }),
        // Postman has no native JWT-signing or SigV4 auth; the bearer header is generated at
        // send time, so there is nothing portable to export.
        Auth::Jwt { .. } | Auth::Awssigv4 { .. } => json!({ "type": "noauth" }),
    }
}

fn variables_to(variables: &[KeyValue]) -> Value {
    Value::Array(
        variables
            .iter()
            .map(|variable| {
                json!({
                    "key": variable.key,
                    "value": variable.value,
                    "disabled": !variable.enabled,
                    "type": if variable.secret { "secret" } else { "default" }
                })
            })
            .collect(),
    )
}

pub fn export_environment(environment: &Environment) -> Value {
    json!({
        "name": environment.name,
        "_postman_variable_scope": "environment",
        "values": environment.variables.iter().map(|variable| json!({
            "key": variable.key,
            "value": variable.value,
            "enabled": variable.enabled,
            "type": if variable.secret { "secret" } else { "default" }
        })).collect::<Vec<_>>()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{
      "info": {
        "name": "Demo API",
        "description": "A demo",
        "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json"
      },
      "auth": { "type": "bearer", "bearer": [{ "key": "token", "value": "{{token}}" }] },
      "variable": [{ "key": "baseUrl", "value": "https://api.example.test" }],
      "item": [
        {
          "name": "Users",
          "item": [
            {
              "name": "Create user",
              "request": {
                "method": "POST",
                "header": [
                  { "key": "Accept", "value": "application/json" },
                  { "key": "X-Skip", "value": "1", "disabled": true }
                ],
                "url": {
                  "raw": "{{baseUrl}}/users?notify=true",
                  "query": [{ "key": "notify", "value": "true" }]
                },
                "body": {
                  "mode": "raw",
                  "raw": "{\"name\":\"Ada\"}",
                  "options": { "raw": { "language": "json" } }
                }
              }
            }
          ]
        }
      ]
    }"#;

    #[test]
    fn imports_folders_auth_and_bodies() {
        let imported = import(SAMPLE, None).unwrap();
        assert_eq!(imported.collections.len(), 1);
        let collection = &imported.collections[0];
        assert_eq!(collection.name, "Demo API");
        assert_eq!(collection.variables[0].key, "baseUrl");
        assert!(matches!(collection.auth, Auth::Bearer { .. }));
        let Item::Folder(folder) = &collection.items[0] else {
            panic!("expected folder");
        };
        assert_eq!(folder.name, "Users");
        let Item::Request(request) = &folder.items[0] else {
            panic!("expected request");
        };
        assert_eq!(request.method, "POST");
        assert_eq!(request.url, "{{baseUrl}}/users");
        assert_eq!(request.params[0].key, "notify");
        assert_eq!(request.body.kind, BodyKind::Json);
        assert_eq!(request.headers.len(), 2);
        assert!(!request.headers[1].enabled);
    }

    #[test]
    fn exports_and_reimports() {
        let imported = import(SAMPLE, None).unwrap();
        let exported = export_collection(&imported.collections[0]);
        let text = serde_json::to_string(&exported).unwrap();
        let again = import(&text, None).unwrap();
        let collection = &again.collections[0];
        assert_eq!(collection.name, "Demo API");
        let Item::Folder(folder) = &collection.items[0] else {
            panic!("expected folder");
        };
        let Item::Request(request) = &folder.items[0] else {
            panic!("expected request");
        };
        assert_eq!(request.method, "POST");
        assert_eq!(request.params[0].value, "true");
        assert_eq!(request.body.text, "{\"name\":\"Ada\"}");
    }

    #[test]
    fn imports_environments() {
        let text = r#"{
          "name": "Staging",
          "values": [
            { "key": "baseUrl", "value": "https://staging.example.test", "enabled": true },
            { "key": "token", "value": "s3cret", "enabled": true, "type": "secret" }
          ]
        }"#;
        let imported = import(text, None).unwrap();
        assert_eq!(imported.environments.len(), 1);
        assert_eq!(imported.environments[0].name, "Staging");
        assert!(imported.environments[0].variables[1].secret);
    }
}
