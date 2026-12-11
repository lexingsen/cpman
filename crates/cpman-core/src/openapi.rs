//! OpenAPI 3.x / Swagger 2.0 import.
//!
//! Turns a specification (YAML or JSON) into a collection: one folder per tag, one request per
//! operation, a `baseUrl` collection variable from `servers`/`host`, parameters (path, query,
//! header) and an example JSON body generated from the request schema.

use std::collections::HashMap;

use serde_json::{Map, Value, json};

use crate::model::{
    ApiKeyLocation, Auth, Body, BodyKind, Collection, Folder, Item, KeyValue, OAuth2ClientAuth,
    OAuth2Grant, Request, ValueKind,
};

#[derive(Debug)]
pub struct Imported {
    pub collection: Collection,
    pub warnings: Vec<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum OpenApiError {
    #[error("the document is not valid YAML or JSON: {0}")]
    Parse(String),
    #[error("unsupported document: {0}")]
    Unsupported(String),
    #[error("the document does not define any operations")]
    Empty,
}

/// Imports a document. `name_override` replaces the info title.
pub fn import(text: &str, name_override: Option<&str>) -> Result<Imported, OpenApiError> {
    let doc = parse_document(text)?;
    if !doc.is_object() {
        return Err(OpenApiError::Parse(
            "the document is not a JSON or YAML object".to_string(),
        ));
    }
    // An empty document (or one without paths) is Empty before we complain about its version.
    if !has_operations(&doc) {
        return Err(OpenApiError::Empty);
    }
    let version = detect_version(&doc)
        .ok_or_else(|| OpenApiError::Unsupported(version_label(&doc)))?;
    let mut warnings = Vec::new();
    let collection = build(&doc, version, name_override, &mut warnings);
    Ok(Imported {
        collection,
        warnings,
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SpecVersion {
    Swagger2,
    OpenApi3,
}

const HTTP_METHODS: &[&str] = &["get", "put", "post", "delete", "options", "head", "patch", "trace"];

fn parse_document(text: &str) -> Result<Value, OpenApiError> {
    match serde_json::from_str::<Value>(text) {
        Ok(value) => Ok(value),
        Err(json_error) => match serde_yaml::from_str::<Value>(text) {
            Ok(value) => Ok(value),
            Err(yaml_error) => Err(OpenApiError::Parse(format!(
                "invalid JSON ({json_error}) and invalid YAML ({yaml_error})"
            ))),
        },
    }
}

fn detect_version(doc: &Value) -> Option<SpecVersion> {
    if doc.get("swagger").and_then(Value::as_str) == Some("2.0") {
        return Some(SpecVersion::Swagger2);
    }
    if doc
        .get("openapi")
        .and_then(Value::as_str)
        .is_some_and(|version| version.starts_with("3."))
    {
        return Some(SpecVersion::OpenApi3);
    }
    None
}

fn version_label(doc: &Value) -> String {
    if let Some(swagger) = doc.get("swagger").and_then(Value::as_str) {
        return format!("Swagger {swagger}");
    }
    if let Some(openapi) = doc.get("openapi").and_then(Value::as_str) {
        return format!("OpenAPI {openapi}");
    }
    "no swagger/openapi version field".to_string()
}

fn has_operations(doc: &Value) -> bool {
    let Some(paths) = doc.get("paths").and_then(Value::as_object) else {
        return false;
    };
    paths.values().any(|raw| {
        let item = path_item(doc, raw);
        item.as_object().is_some_and(|object| {
            HTTP_METHODS
                .iter()
                .any(|method| object.get(*method).is_some_and(Value::is_object))
        })
    })
}

/// Follows a path-item `$ref` when there is one.
fn path_item<'a>(doc: &'a Value, item: &'a Value) -> &'a Value {
    if let Some(reference) = item.get("$ref").and_then(Value::as_str) {
        if let Some(target) = resolve_ref(doc, reference) {
            return target;
        }
    }
    item
}

fn build(
    doc: &Value,
    version: SpecVersion,
    name_override: Option<&str>,
    warnings: &mut Vec<String>,
) -> Collection {
    let info = doc.get("info");
    let name = name_override
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_string)
        .or_else(|| {
            info.and_then(|info| info.get("title"))
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .unwrap_or_else(|| "Imported API".to_string());

    let mut collection = Collection::new(name);
    collection.description = info.map(description).unwrap_or_default();

    let base_url = match version {
        SpecVersion::OpenApi3 => servers_url(doc),
        SpecVersion::Swagger2 => swagger_base_url(doc),
    };
    if !base_url.is_empty() {
        collection.variables.push(KeyValue::new("baseUrl", &base_url));
    }

    collection.auth = auth_from_global_security(doc, version, warnings);
    let inherit = !matches!(&collection.auth, Auth::None);

    let tag_descriptions = tag_descriptions(doc);
    let mut folders: HashMap<String, usize> = HashMap::new();

    let Some(paths) = doc.get("paths").and_then(Value::as_object) else {
        return collection;
    };

    for (path, raw_item) in paths {
        let item = path_item(doc, raw_item);
        let Some(item_object) = item.as_object() else {
            warnings.push(format!("skipping non-object path item for '{path}'"));
            continue;
        };
        for method in HTTP_METHODS {
            let Some(raw_operation) = item_object.get(*method) else {
                continue;
            };
            if !raw_operation.is_object() {
                continue;
            }
            let mut request = operation_request(
                doc,
                version,
                path,
                method,
                item_object,
                raw_operation,
                &base_url,
                &mut collection,
                warnings,
            );
            if inherit {
                request.auth = Auth::Inherit;
            }

            let tag = raw_operation
                .get("tags")
                .and_then(Value::as_array)
                .and_then(|tags| tags.first())
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|tag| !tag.is_empty());

            if let Some(tag) = tag {
                let index = match folders.get(tag) {
                    Some(index) => *index,
                    None => {
                        let mut folder = Folder::new(tag);
                        folder.description =
                            tag_descriptions.get(tag).cloned().unwrap_or_default();
                        if inherit {
                            folder.auth = Auth::Inherit;
                        }
                        collection.items.push(Item::Folder(folder));
                        let index = collection.items.len() - 1;
                        folders.insert(tag.to_string(), index);
                        index
                    }
                };
                if let Item::Folder(folder) = &mut collection.items[index] {
                    folder.items.push(Item::Request(request));
                }
            } else {
                collection.items.push(Item::Request(request));
            }
        }
    }

    collection
}

fn operation_request(
    doc: &Value,
    version: SpecVersion,
    path: &str,
    method: &str,
    path_item: &Map<String, Value>,
    operation: &Value,
    base_url: &str,
    collection: &mut Collection,
    warnings: &mut Vec<String>,
) -> Request {
    let method_upper = method.to_ascii_uppercase();
    let mut request = Request::new(operation_name(operation, &method_upper, path), &method_upper, "");

    let converted_path = convert_path_params(path);
    request.url = if base_url.is_empty() {
        converted_path.clone()
    } else {
        format!("{{{{baseUrl}}}}{converted_path}")
    };

    let parameters = merged_parameters(doc, path_item, operation, warnings);
    apply_parameters(&parameters, doc, &converted_path, &mut request, collection, warnings);

    request.body = match version {
        SpecVersion::OpenApi3 => request_body_3(doc, operation, warnings),
        SpecVersion::Swagger2 => request_body_2(doc, operation, &parameters, warnings),
    };

    request.description = operation_description(doc, operation, &method_upper, path);
    request
}

fn operation_name(operation: &Value, method_upper: &str, path: &str) -> String {
    operation
        .get("summary")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|summary| !summary.is_empty())
        .or_else(|| {
            operation
                .get("operationId")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|id| !id.is_empty())
        })
        .map(str::to_string)
        .unwrap_or_else(|| format!("{method_upper} {path}"))
}

/// Rewrites `{name}` placeholders to `{{name}}`, leaving an existing `{{...}}` alone.
fn convert_path_params(path: &str) -> String {
    let mut out = String::with_capacity(path.len() + 4);
    let mut rest = path;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        if rest[open..].starts_with("{{") {
            out.push_str("{{");
            rest = &rest[open + 2..];
            continue;
        }
        let after = &rest[open + 1..];
        match after.find('}') {
            Some(close) => {
                let name = &after[..close];
                if name.is_empty() || name.contains('{') {
                    out.push('{');
                    rest = after;
                } else {
                    out.push_str("{{");
                    out.push_str(name);
                    out.push_str("}}");
                    rest = &after[close + 1..];
                }
            }
            None => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

fn placeholder_names(path: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut rest = path;
    while let Some(open) = rest.find("{{") {
        let after = &rest[open + 2..];
        let Some(close) = after.find("}}") else {
            break;
        };
        let name = &after[..close];
        if !name.is_empty() {
            names.push(name.to_string());
        }
        rest = &after[close + 2..];
    }
    names
}

fn merged_parameters(
    doc: &Value,
    path_item: &Map<String, Value>,
    operation: &Value,
    warnings: &mut Vec<String>,
) -> Vec<Value> {
    let mut merged: Vec<Value> = Vec::new();
    for source in [path_item.get("parameters"), operation.get("parameters")] {
        let Some(items) = source.and_then(Value::as_array) else {
            continue;
        };
        for raw in items {
            let Some(resolved) = deref_owned(doc, raw, warnings) else {
                continue;
            };
            if !resolved.is_object() {
                continue;
            }
            match parameter_key(&resolved) {
                Some(key) => match merged.iter().position(|param| parameter_key(param) == Some(key.clone())) {
                    Some(index) => merged[index] = resolved,
                    None => merged.push(resolved),
                },
                None => merged.push(resolved),
            }
        }
    }
    merged
}

fn parameter_key(parameter: &Value) -> Option<(String, String)> {
    let name = parameter.get("name")?.as_str()?;
    let location = parameter.get("in")?.as_str()?;
    Some((name.to_string(), location.to_string()))
}

fn apply_parameters(
    parameters: &[Value],
    doc: &Value,
    converted_path: &str,
    request: &mut Request,
    collection: &mut Collection,
    warnings: &mut Vec<String>,
) {
    for parameter in parameters {
        let Some(name) = parameter.get("name").and_then(Value::as_str) else {
            continue;
        };
        if name.is_empty() {
            continue;
        }
        let location = parameter.get("in").and_then(Value::as_str).unwrap_or("");
        let example = example_for_parameter(parameter, doc, warnings);
        match location {
            "query" => request.params.push(KeyValue::new(name, example)),
            "header" => request.headers.push(KeyValue::new(name, example)),
            "path" => ensure_variable(collection, name, &example),
            "cookie" => warnings.push(format!("skipping cookie parameter '{name}'")),
            // Body and formData parameters are turned into the request body.
            "body" | "formData" => {}
            other => warnings.push(format!(
                "skipping parameter '{name}' with unsupported location '{other}'"
            )),
        }
    }
    for name in placeholder_names(converted_path) {
        ensure_variable(collection, &name, "");
    }
}

fn ensure_variable(collection: &mut Collection, name: &str, value: &str) {
    if collection.variables.iter().any(|variable| variable.key == name) {
        return;
    }
    collection.variables.push(KeyValue::new(name, value));
}

fn operation_description(doc: &Value, operation: &Value, method_upper: &str, path: &str) -> String {
    let mut parts = Vec::new();
    let text = description(operation);
    if !text.trim().is_empty() {
        parts.push(text.trim().to_string());
    }
    parts.push(format!("{method_upper} {path}"));
    let security = security_names(doc, operation);
    parts.push(format!(
        "Security: {}",
        if security.is_empty() {
            "none".to_string()
        } else {
            security.join(", ")
        }
    ));
    parts.join("\n\n")
}

fn security_names(doc: &Value, operation: &Value) -> Vec<String> {
    let security = operation
        .get("security")
        .or_else(|| doc.get("security"))
        .and_then(Value::as_array);
    let mut names: Vec<String> = Vec::new();
    if let Some(requirements) = security {
        for requirement in requirements {
            if let Some(map) = requirement.as_object() {
                for name in map.keys() {
                    if !names.contains(name) {
                        names.push(name.clone());
                    }
                }
            }
        }
    }
    names
}

fn request_body_3(doc: &Value, operation: &Value, warnings: &mut Vec<String>) -> Body {
    let Some(raw) = operation.get("requestBody") else {
        return Body::default();
    };
    let Some(request_body) = deref_owned(doc, raw, warnings) else {
        return Body::default();
    };
    let Some(content) = request_body.get("content").and_then(Value::as_object) else {
        return Body::default();
    };
    if content.is_empty() {
        return Body::default();
    }

    if let Some(media) = media_type(content, "application/json") {
        let schema = media.get("schema").unwrap_or(&Value::Null);
        let example = example_from_schema(schema, doc, 0, warnings);
        return Body {
            kind: BodyKind::Json,
            text: serde_json::to_string_pretty(&example).unwrap_or_default(),
            ..Body::default()
        };
    }
    if let Some(media) = media_type(content, "application/x-www-form-urlencoded") {
        let schema = media.get("schema").unwrap_or(&Value::Null);
        return Body {
            kind: BodyKind::Form,
            form: form_fields_from_schema(schema, doc, warnings),
            ..Body::default()
        };
    }
    if let Some(media) = media_type(content, "multipart/form-data") {
        let schema = media.get("schema").unwrap_or(&Value::Null);
        return Body {
            kind: BodyKind::Multipart,
            form: form_fields_from_schema(schema, doc, warnings),
            ..Body::default()
        };
    }

    warnings.push(format!(
        "unsupported request body content type(s): {}",
        content.keys().cloned().collect::<Vec<_>>().join(", ")
    ));
    Body::default()
}

fn media_type<'a>(content: &'a Map<String, Value>, wanted: &str) -> Option<&'a Value> {
    content
        .iter()
        .find(|(key, _)| key.as_str() == wanted)
        .or_else(|| {
            content.iter().find(|(key, _)| {
                key.split(';').next().map(str::trim) == Some(wanted)
            })
        })
        .map(|(_, value)| value)
}

fn form_fields_from_schema(schema: &Value, doc: &Value, warnings: &mut Vec<String>) -> Vec<KeyValue> {
    let Some(schema) = deref_owned(doc, schema, warnings) else {
        return Vec::new();
    };
    let Some(properties) = schema.get("properties").and_then(Value::as_object) else {
        return Vec::new();
    };
    properties
        .iter()
        .map(|(name, property)| {
            let value = example_from_schema(property, doc, 0, warnings);
            let mut field = KeyValue::new(name.clone(), value_to_string(&value));
            field.kind = ValueKind::Text;
            field
        })
        .collect()
}

fn request_body_2(
    doc: &Value,
    operation: &Value,
    parameters: &[Value],
    warnings: &mut Vec<String>,
) -> Body {
    let mut body = Body::default();

    if let Some(body_parameter) = parameters
        .iter()
        .find(|parameter| parameter.get("in").and_then(Value::as_str) == Some("body"))
    {
        let schema = body_parameter.get("schema").cloned().unwrap_or(Value::Null);
        let example = example_from_schema(&schema, doc, 0, warnings);
        body.kind = BodyKind::Json;
        body.text = serde_json::to_string_pretty(&example).unwrap_or_default();
    }

    let form_parameters: Vec<&Value> = parameters
        .iter()
        .filter(|parameter| parameter.get("in").and_then(Value::as_str) == Some("formData"))
        .collect();
    if !form_parameters.is_empty() {
        body.kind = if consumes_multipart(doc, operation) {
            BodyKind::Multipart
        } else {
            BodyKind::Form
        };
        body.text.clear();
        body.form = form_parameters
            .iter()
            .map(|parameter| {
                let name = parameter
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let value = example_for_parameter(parameter, doc, warnings);
                let mut field = KeyValue::new(name, value);
                field.kind = ValueKind::Text;
                field
            })
            .collect();
    }

    body
}

fn consumes_multipart(doc: &Value, operation: &Value) -> bool {
    let list = operation
        .get("consumes")
        .and_then(Value::as_array)
        .or_else(|| doc.get("consumes").and_then(Value::as_array));
    list.is_some_and(|items| {
        items
            .iter()
            .any(|item| item.as_str().is_some_and(|text| text.trim().starts_with("multipart/")))
    })
}

fn servers_url(doc: &Value) -> String {
    doc.get("servers")
        .and_then(Value::as_array)
        .and_then(|servers| servers.first())
        .and_then(|server| server.get("url"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string()
}

fn swagger_base_url(doc: &Value) -> String {
    let scheme = doc
        .get("schemes")
        .and_then(Value::as_array)
        .and_then(|schemes| schemes.first())
        .and_then(Value::as_str)
        .unwrap_or("https");
    let host = doc.get("host").and_then(Value::as_str).unwrap_or("");
    let base_path = doc.get("basePath").and_then(Value::as_str).unwrap_or("");
    if host.is_empty() {
        return String::new();
    }
    format!("{scheme}://{host}{base_path}")
}

fn example_for_parameter(
    parameter: &Value,
    doc: &Value,
    warnings: &mut Vec<String>,
) -> String {
    if let Some(example) = parameter.get("example") {
        return value_to_string(example);
    }
    if let Some(default) = parameter.get("default") {
        return value_to_string(default);
    }
    if let Some(schema) = parameter.get("schema") {
        let example = example_from_schema(schema, doc, 0, warnings);
        return value_to_string(&example);
    }
    // Swagger 2.0 puts type/format/enum directly on the parameter.
    value_to_string(&example_from_schema(parameter, doc, 0, warnings))
}

fn example_from_schema(
    schema: &Value,
    doc: &Value,
    depth: usize,
    warnings: &mut Vec<String>,
) -> Value {
    if depth > 16 {
        return Value::Null;
    }
    if let Some(example) = schema.get("example") {
        return example.clone();
    }
    if let Some(examples) = schema.get("examples") {
        if let Some(first) = examples.as_array().and_then(|items| items.first()) {
            return first.clone();
        }
        if let Some(first) = examples.as_object().and_then(|map| map.values().next()) {
            return first.get("value").cloned().unwrap_or_else(|| first.clone());
        }
    }
    if let Some(default) = schema.get("default") {
        return default.clone();
    }
    if let Some(first) = schema
        .get("enum")
        .and_then(Value::as_array)
        .and_then(|values| values.first())
    {
        return first.clone();
    }
    if let Some(reference) = schema.get("$ref").and_then(Value::as_str) {
        return match resolve_ref(doc, reference) {
            Some(target) => example_from_schema(target, doc, depth + 1, warnings),
            None => {
                warnings.push(format!("could not resolve $ref '{reference}'"));
                Value::Null
            }
        };
    }

    let kind = schema
        .get("type")
        .and_then(Value::as_str)
        .or_else(|| schema.get("properties").is_some().then_some("object"))
        .unwrap_or("");
    match kind {
        "object" => {
            if depth >= 4 {
                return json!({});
            }
            let mut object = Map::new();
            if let Some(properties) = schema.get("properties").and_then(Value::as_object) {
                for (name, property) in properties {
                    object.insert(
                        name.clone(),
                        example_from_schema(property, doc, depth + 1, warnings),
                    );
                }
            } else if schema
                .get("additionalProperties")
                .is_some_and(|value| value.as_bool() != Some(false))
            {
                return json!({});
            }
            Value::Object(object)
        }
        "array" => {
            let item = schema
                .get("items")
                .map(|items| example_from_schema(items, doc, depth + 1, warnings))
                .unwrap_or(Value::Null);
            json!([item])
        }
        "string" => {
            let format = schema.get("format").and_then(Value::as_str).unwrap_or("");
            json!(match format {
                "date-time" => "2024-01-01T00:00:00Z",
                "date" => "2024-01-01",
                "uuid" => "3fa85f64-5717-4562-b3fc-2c963f66afa6",
                "email" => "user@example.com",
                "binary" => "<binary>",
                _ => "string",
            })
        }
        "integer" | "number" => json!(0),
        "boolean" => json!(false),
        "null" => Value::Null,
        _ => Value::Null,
    }
}

fn value_to_string(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        Value::Bool(flag) => flag.to_string(),
        Value::Number(number) => number.to_string(),
        other => other.to_string(),
    }
}

/// Resolves an internal `#/...` reference.
fn resolve_ref<'a>(doc: &'a Value, reference: &str) -> Option<&'a Value> {
    let pointer = reference.strip_prefix('#')?;
    if !pointer.starts_with('/') {
        return None;
    }
    doc.pointer(pointer)
}

/// Resolves a node and any `$ref` chain to an owned value, warning on failure.
fn deref_owned(doc: &Value, node: &Value, warnings: &mut Vec<String>) -> Option<Value> {
    let mut current = node;
    for _ in 0..32 {
        let Some(reference) = current.get("$ref").and_then(Value::as_str) else {
            return Some(current.clone());
        };
        match resolve_ref(doc, reference) {
            Some(target) => current = target,
            None => {
                warnings.push(format!("could not resolve $ref '{reference}'"));
                return None;
            }
        }
    }
    warnings.push("stopped resolving a $ref chain that is too deep or cyclic".to_string());
    None
}

fn auth_from_global_security(
    doc: &Value,
    version: SpecVersion,
    warnings: &mut Vec<String>,
) -> Auth {
    let Some(security) = doc.get("security").and_then(Value::as_array) else {
        return Auth::None;
    };
    let Some(requirement) = security.first().and_then(Value::as_object) else {
        return Auth::None;
    };
    let Some((scheme_name, _)) = requirement.iter().next() else {
        return Auth::None;
    };

    let schemes = match version {
        SpecVersion::OpenApi3 => doc.pointer("/components/securitySchemes"),
        SpecVersion::Swagger2 => doc.get("securityDefinitions"),
    };
    let Some(raw) = schemes
        .and_then(Value::as_object)
        .and_then(|schemes| schemes.get(scheme_name))
    else {
        warnings.push(format!("security scheme '{scheme_name}' is not defined"));
        return Auth::None;
    };
    let Some(definition) = deref_owned(doc, raw, warnings) else {
        return Auth::None;
    };
    scheme_to_auth(&definition, scheme_name, warnings)
}

fn scheme_to_auth(definition: &Value, scheme_name: &str, warnings: &mut Vec<String>) -> Auth {
    let kind = definition.get("type").and_then(Value::as_str).unwrap_or("");
    match kind {
        "http" => {
            let scheme = definition
                .get("scheme")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_ascii_lowercase();
            match scheme.as_str() {
                "basic" => Auth::Basic {
                    username: String::new(),
                    password: String::new(),
                },
                "bearer" => Auth::Bearer {
                    token: "{{token}}".to_string(),
                },
                other => {
                    warnings.push(format!(
                        "unsupported http security scheme '{scheme_name}' ({other})"
                    ));
                    Auth::None
                }
            }
        }
        // Swagger 2.0 spells HTTP basic auth as `type: basic`.
        "basic" => Auth::Basic {
            username: String::new(),
            password: String::new(),
        },
        "apiKey" => {
            let key = definition
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("X-API-Key")
                .to_string();
            let location = match definition.get("in").and_then(Value::as_str) {
                Some("query") => ApiKeyLocation::Query,
                _ => ApiKeyLocation::Header,
            };
            Auth::Apikey {
                key,
                value: "{{key}}".to_string(),
                location,
            }
        }
        "oauth2" => Auth::Oauth2 {
            grant_type: OAuth2Grant::AuthorizationCode,
            auth_url: String::new(),
            token_url: oauth2_token_url(definition),
            client_id: String::new(),
            client_secret: String::new(),
            scope: oauth2_scope(definition),
            redirect_uri: String::new(),
            client_auth: OAuth2ClientAuth::Header,
            username: String::new(),
            password: String::new(),
            access_token: String::new(),
            refresh_token: String::new(),
            expires_at_ms: 0,
            add_token_to_header: true,
        },
        other => {
            warnings.push(format!(
                "unsupported security scheme '{scheme_name}' (type '{other}')"
            ));
            Auth::None
        }
    }
}

fn oauth2_token_url(definition: &Value) -> String {
    if let Some(url) = definition.get("tokenUrl").and_then(Value::as_str) {
        return url.to_string();
    }
    if let Some(flows) = definition.get("flows").and_then(Value::as_object) {
        for flow in flows.values() {
            if let Some(url) = flow.get("tokenUrl").and_then(Value::as_str) {
                return url.to_string();
            }
        }
    }
    String::new()
}

fn oauth2_scope(definition: &Value) -> String {
    if let Some(name) = definition
        .get("scopes")
        .and_then(Value::as_object)
        .and_then(|scopes| scopes.keys().next())
    {
        return name.clone();
    }
    if let Some(flows) = definition.get("flows").and_then(Value::as_object) {
        for flow in flows.values() {
            if let Some(name) = flow
                .get("scopes")
                .and_then(Value::as_object)
                .and_then(|scopes| scopes.keys().next())
            {
                return name.clone();
            }
        }
    }
    String::new()
}

fn tag_descriptions(doc: &Value) -> HashMap<String, String> {
    let mut descriptions = HashMap::new();
    if let Some(tags) = doc.get("tags").and_then(Value::as_array) {
        for tag in tags {
            if let Some(name) = tag.get("name").and_then(Value::as_str) {
                descriptions.insert(name.to_string(), description(tag));
            }
        }
    }
    descriptions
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

#[cfg(test)]
mod tests {
    use super::*;

    const OPENAPI_3: &str = r##"{
      "openapi": "3.0.3",
      "info": { "title": "Pet API", "description": "Pets everywhere" },
      "servers": [{ "url": "https://api.example.com/v1" }],
      "tags": [
        { "name": "pets", "description": "Pet operations" },
        { "name": "store", "description": "Store operations" }
      ],
      "paths": {
        "/pets/{petId}": {
          "get": {
            "tags": ["pets"],
            "summary": "Get a pet",
            "operationId": "getPet",
            "description": "Fetch one pet.",
            "parameters": [
              {
                "name": "petId",
                "in": "path",
                "required": true,
                "schema": { "type": "string", "example": "abc" }
              },
              {
                "name": "verbose",
                "in": "query",
                "schema": { "type": "boolean", "example": true }
              },
              {
                "name": "X-Trace",
                "in": "header",
                "schema": { "type": "string", "example": "trace-1" }
              }
            ],
            "responses": { "200": { "description": "ok" } }
          }
        },
        "/pets": {
          "post": {
            "tags": ["pets"],
            "summary": "Create pet",
            "requestBody": {
              "content": {
                "application/json": {
                  "schema": { "$ref": "#/components/schemas/NewPet" }
                }
              }
            },
            "responses": { "201": { "description": "created" } }
          }
        },
        "/store/orders": {
          "get": {
            "tags": ["store"],
            "operationId": "listOrders",
            "responses": { "200": { "description": "ok" } }
          }
        }
      },
      "components": {
        "schemas": {
          "NewPet": {
            "type": "object",
            "properties": {
              "name": { "type": "string", "example": "Rex" },
              "age": { "type": "integer" }
            }
          }
        },
        "securitySchemes": {
          "bearerAuth": { "type": "http", "scheme": "bearer" }
        }
      },
      "security": [{ "bearerAuth": [] }]
    }"##;

    const SWAGGER_2: &str = r#"
swagger: "2.0"
info:
  title: Legacy API
  description: The old API
host: legacy.example.com
basePath: /api
schemes: [http]
consumes:
  - application/json
paths:
  /things:
    post:
      tags: [things]
      summary: Create thing
      parameters:
        - name: body
          in: body
          schema:
            type: object
            properties:
              name:
                type: string
                example: Widget
      responses:
        "200":
          description: ok
    put:
      tags: [things]
      summary: Update thing
      parameters:
        - name: note
          in: formData
          type: string
          example: hello
      responses:
        "200":
          description: ok
  /other:
    post:
      summary: Upload
      consumes: [multipart/form-data]
      parameters:
        - name: file
          in: formData
          type: string
      responses:
        "200":
          description: ok
securityDefinitions:
  basicAuth:
    type: basic
security:
  - basicAuth: []
"#;

    fn folders(collection: &Collection) -> Vec<&Folder> {
        collection
            .items
            .iter()
            .filter_map(|item| match item {
                Item::Folder(folder) => Some(folder),
                Item::Request(_) => None,
            })
            .collect()
    }

    fn folder<'a>(collection: &'a Collection, name: &str) -> &'a Folder {
        folders(collection)
            .into_iter()
            .find(|folder| folder.name == name)
            .unwrap_or_else(|| panic!("missing folder '{name}'"))
    }

    fn requests(items: &[Item]) -> Vec<&Request> {
        let mut out = Vec::new();
        for item in items {
            match item {
                Item::Request(request) => out.push(request),
                Item::Folder(folder) => out.extend(requests(&folder.items)),
            }
        }
        out
    }

    #[test]
    fn imports_openapi_3() {
        let imported = import(OPENAPI_3, None).unwrap();
        let collection = &imported.collection;
        assert_eq!(collection.name, "Pet API");
        assert_eq!(collection.description, "Pets everywhere");

        let base_url = collection
            .variables
            .iter()
            .find(|variable| variable.key == "baseUrl")
            .expect("baseUrl variable");
        assert_eq!(base_url.value, "https://api.example.com/v1");

        assert_eq!(folders(collection).len(), 2);
        assert_eq!(folder(collection, "pets").description, "Pet operations");
        assert_eq!(folder(collection, "store").description, "Store operations");
        assert_eq!(requests(&collection.items).len(), 3);

        let pet_requests = requests(&folder(collection, "pets").items);
        let get = pet_requests
            .iter()
            .find(|request| request.name == "Get a pet")
            .expect("get pet request");
        assert_eq!(get.method, "GET");
        assert_eq!(get.url, "{{baseUrl}}/pets/{{petId}}");
        assert!(get.description.contains("GET /pets/{petId}"));
        assert!(get.description.contains("bearerAuth"));
        assert!(
            get.params
                .iter()
                .any(|param| param.key == "verbose" && param.value == "true")
        );
        assert!(
            get.headers
                .iter()
                .any(|header| header.key == "X-Trace" && header.value == "trace-1")
        );
        let pet_id = collection
            .variables
            .iter()
            .find(|variable| variable.key == "petId")
            .expect("petId variable");
        assert_eq!(pet_id.value, "abc");

        let create = pet_requests
            .iter()
            .find(|request| request.name == "Create pet")
            .expect("create pet request");
        assert_eq!(create.method, "POST");
        assert_eq!(create.body.kind, BodyKind::Json);
        assert!(create.body.text.contains("\"name\""));
        assert!(create.body.text.contains("Rex"));
        let body: Value = serde_json::from_str(&create.body.text).unwrap();
        assert_eq!(body["name"], "Rex");
        assert_eq!(body["age"], 0);

        assert!(matches!(
            collection.auth,
            Auth::Bearer { ref token } if token == "{{token}}"
        ));
        assert!(imported.warnings.is_empty());
    }

    #[test]
    fn imports_swagger_2() {
        let imported = import(SWAGGER_2, None).unwrap();
        let collection = &imported.collection;
        assert_eq!(collection.name, "Legacy API");
        assert_eq!(collection.description, "The old API");

        let base_url = collection
            .variables
            .iter()
            .find(|variable| variable.key == "baseUrl")
            .expect("baseUrl variable");
        assert_eq!(base_url.value, "http://legacy.example.com/api");

        assert_eq!(folders(collection).len(), 1);
        let things = folder(collection, "things");
        assert_eq!(requests(&things.items).len(), 2);

        let create = requests(&things.items)
            .into_iter()
            .find(|request| request.name == "Create thing")
            .expect("create request");
        assert_eq!(create.url, "{{baseUrl}}/things");
        assert_eq!(create.body.kind, BodyKind::Json);
        assert!(create.body.text.contains("Widget"));

        let update = requests(&things.items)
            .into_iter()
            .find(|request| request.name == "Update thing")
            .expect("update request");
        assert_eq!(update.body.kind, BodyKind::Form);
        assert_eq!(update.body.form.len(), 1);
        assert_eq!(update.body.form[0].key, "note");
        assert_eq!(update.body.form[0].value, "hello");

        // Untagged operations live at the collection root.
        let root = requests(&collection.items)
            .into_iter()
            .find(|request| request.name == "Upload")
            .expect("upload request");
        assert_eq!(root.url, "{{baseUrl}}/other");
        assert_eq!(root.body.kind, BodyKind::Multipart);
        assert_eq!(root.body.form[0].key, "file");
        assert_eq!(root.body.form[0].value, "string");

        assert!(matches!(collection.auth, Auth::Basic { .. }));
    }

    #[test]
    fn invalid_text_is_a_parse_error() {
        let error = import("{\n  \"a\": [1, 2\n", None).unwrap_err();
        assert!(matches!(error, OpenApiError::Parse(_)));
    }

    #[test]
    fn empty_object_is_empty() {
        let error = import("{}", None).unwrap_err();
        assert!(matches!(error, OpenApiError::Empty));
    }

    #[test]
    fn other_versions_are_unsupported() {
        let doc = r#"{"openapi":"2.0","paths":{"/x":{"get":{"responses":{}}}}}"#;
        let error = import(doc, None).unwrap_err();
        assert!(matches!(error, OpenApiError::Unsupported(_)));
    }
}
