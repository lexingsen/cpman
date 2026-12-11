//! A Model Context Protocol server over stdio.
//!
//! The tools mirror the CLI, so an agent can read and change the same workspace the window
//! shows. Every call reloads the store from disk, which is what makes live edits safe.

use std::io::{BufRead, BufReader, Write};

use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};

use crate::api::{
    Api, NewRequest, RequestPatch, SendRequest, parse_auth, parse_body, parse_kv, sent_value,
};

pub fn serve(api: Api) -> Result<()> {
    let stdin = std::io::stdin();
    let mut reader = BufReader::new(stdin.lock());
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    eprintln!("cpman mcp: serving over stdio (workspace: {})", api.info()?.get("workspace").and_then(Value::as_str).unwrap_or("?"));
    loop {
        let Some(payload) = read_message(&mut reader)? else {
            break;
        };
        let payload = payload.trim_start_matches('\u{feff}').trim();
        if payload.is_empty() {
            continue;
        }
        let message: Value = match serde_json::from_str(payload) {
            Ok(message) => message,
            Err(error) => {
                write_message(
                    &mut out,
                    &json!({
                        "jsonrpc": "2.0",
                        "id": Value::Null,
                        "error": { "code": -32700, "message": format!("parse error: {error}") }
                    }),
                )?;
                continue;
            }
        };
        let id = message.get("id").cloned();
        let method = message.get("method").and_then(Value::as_str).unwrap_or("");
        if id.is_none() {
            // A notification: initialized, cancelled, or progress. Nothing to answer.
            continue;
        }
        let params = message.get("params").cloned().unwrap_or(Value::Null);
        let response = match method {
            "initialize" => Ok(json!({
                "protocolVersion": params
                    .get("protocolVersion")
                    .and_then(Value::as_str)
                    .unwrap_or("2025-06-18"),
                "capabilities": {
                    "tools": { "listChanged": false },
                    "resources": { "subscribe": false, "listChanged": false }
                },
                "serverInfo": { "name": "cpman", "version": cpman_core::VERSION },
                "instructions": INSTRUCTIONS,
            })),
            "ping" | "logging/setLevel" => Ok(json!({})),
            "tools/list" => Ok(json!({ "tools": tools() })),
            "tools/call" => call_tool(&api, &params),
            "resources/list" => Ok(json!({ "resources": resources() })),
            "resources/read" => read_resource(&api, &params),
            "prompts/list" => Ok(json!({ "prompts": [] })),
            "completion/complete" => Ok(json!({ "completion": { "values": [] } })),
            other => Err(JsonRpcError::method_not_found(other)),
        };
        let envelope = match response {
            Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
            Err(error) => json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": error.code, "message": error.message }
            }),
        };
        write_message(&mut out, &envelope)?;
    }
    Ok(())
}

const INSTRUCTIONS: &str = "\
CPMan is a Postman-like API client. Its workspace (collections, requests, environments, history) \
is shared with the desktop window, so changes made here appear there as soon as it refreshes.

Typical flow:
1. `list_collections` to find a collection id, or `create_collection`.
2. `create_request` with collection_id, name, method and url to save a request.
3. `send_request` with the request id (or ad-hoc method/url) to execute it.
4. Use `list_environments` + `activate_environment`, or pass `environment` to `send_request`,
   to resolve {{variables}}.
5. `import_postman` accepts a Postman v2.1 collection or environment JSON; `curl_parse`
   turns a cURL command into a request you can pass to `create_request`.

Secrets: environment variables marked secret are returned only by `get_environment`; avoid
echoing them unless needed.";

#[derive(Debug)]
struct JsonRpcError {
    code: i64,
    message: String,
}

impl JsonRpcError {
    fn method_not_found(method: &str) -> Self {
        Self {
            code: -32601,
            message: format!("method not found: {method}"),
        }
    }

    fn invalid_params(message: impl Into<String>) -> Self {
        Self {
            code: -32602,
            message: message.into(),
        }
    }

    fn internal(message: impl Into<String>) -> Self {
        Self {
            code: -32603,
            message: message.into(),
        }
    }
}

impl From<anyhow::Error> for JsonRpcError {
    fn from(error: anyhow::Error) -> Self {
        Self::internal(format!("{error:#}"))
    }
}

fn call_tool(api: &Api, params: &Value) -> std::result::Result<Value, JsonRpcError> {
    let name = params
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| JsonRpcError::invalid_params("missing tool name"))?;
    let args = params.get("arguments").cloned().unwrap_or(json!({}));
    match run_tool(api, name, &args) {
        Ok(value) => {
            let text = match name {
                "send_request" => send_text(&value),
                _ => serde_json::to_string_pretty(&value).unwrap_or_default(),
            };
            Ok(json!({
                "content": [{ "type": "text", "text": text }],
                "structuredContent": value,
                "isError": false
            }))
        }
        Err(error) => Ok(json!({
            "content": [{ "type": "text", "text": format!("error: {error:#}") }],
            "isError": true
        })),
    }
}

fn send_text(value: &Value) -> String {
    let response = &value["response"];
    let mut text = format!(
        "{} {} · {} ms · {}\n",
        response["http_version"].as_str().unwrap_or("HTTP"),
        response["status"],
        response["elapsed_ms"],
        cpman_core::http::human_size(response["size"].as_u64().unwrap_or(0))
    );
    if let Some(final_url) = response["final_url"].as_str() {
        text.push_str(&format!("{final_url}\n"));
    }
    if response["body_truncated"].as_bool().unwrap_or(false) {
        text.push_str("(body truncated)\n");
    }
    text.push('\n');
    text.push_str(response["body"].as_str().unwrap_or(""));
    text
}

fn run_tool(api: &Api, name: &str, args: &Value) -> Result<Value> {
    let api = api.clone();
    match name {
        "get_workspace_info" => api.info(),
        "list_collections" => api.list_collections(),
        "get_collection" => api.get_collection(require_str(args, "collection")?),
        "create_collection" => api.create_collection(
            require_str(args, "name")?,
            args.get("description").and_then(Value::as_str),
        ),
        "update_collection" => {
            let collection = require_str(args, "collection")?;
            let mut patch = serde_json::Map::new();
            for key in ["name", "description", "auth", "variables"] {
                if let Some(value) = args.get(key) {
                    patch.insert(key.to_string(), value.clone());
                }
            }
            api.update_collection(collection, &Value::Object(patch))
        }
        "delete_collection" => api.delete_collection(require_str(args, "collection")?),
        "create_folder" => api.create_folder(
            require_str(args, "collection")?,
            args.get("folder_id").and_then(Value::as_str),
            require_str(args, "name")?,
        ),
        "list_requests" => api.list_requests(args.get("collection").and_then(Value::as_str)),
        "get_request" => api.get_request(require_str(args, "request")?),
        "create_request" => api.create_request(NewRequest {
            collection: args
                .get("collection")
                .and_then(Value::as_str)
                .map(str::to_string),
            folder_id: args
                .get("folder_id")
                .and_then(Value::as_str)
                .map(str::to_string),
            name: None,
            method: Some(
                args.get("method")
                    .and_then(Value::as_str)
                    .unwrap_or("GET")
                    .to_string(),
            ),
            url: Some(require_str(args, "url")?.to_string()),
            headers: parse_kv(args.get("headers"))?,
            params: parse_kv(args.get("params"))?,
            body: parse_body(args.get("body"))?,
            auth: parse_auth(args.get("auth"))?,
            description: args
                .get("description")
                .and_then(Value::as_str)
                .map(str::to_string),
        }
        .with_name(args.get("name").and_then(Value::as_str))),
        "update_request" => api.update_request(
            require_str(args, "request")?,
            RequestPatch {
                name: args.get("name").and_then(Value::as_str).map(str::to_string),
                method: args
                    .get("method")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                url: args.get("url").and_then(Value::as_str).map(str::to_string),
                headers: parse_kv(args.get("headers"))?,
                params: parse_kv(args.get("params"))?,
                body: parse_body(args.get("body"))?,
                auth: parse_auth(args.get("auth"))?,
                description: args
                    .get("description")
                    .and_then(Value::as_str)
                    .map(str::to_string),
            },
        ),
        "delete_request" => api.delete_request(require_str(args, "request")?),
        "duplicate_request" => api.duplicate_request(require_str(args, "request")?),
        "send_request" => {
            let sent = api.send(SendRequest {
                request_id: args
                    .get("request")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                method: args
                    .get("method")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                url: args.get("url").and_then(Value::as_str).map(str::to_string),
                name: args.get("name").and_then(Value::as_str).map(str::to_string),
                headers: parse_kv(args.get("headers"))?,
                params: parse_kv(args.get("params"))?,
                body: parse_body(args.get("body"))?,
                auth: parse_auth(args.get("auth"))?,
                description: None,
                environment: args
                    .get("environment")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                collection: args
                    .get("collection")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                timeout: args.get("timeout").and_then(Value::as_u64),
                record: args.get("record").and_then(Value::as_bool).unwrap_or(true),
            })?;
            Ok(sent_value(&sent, 200_000))
        }
        "list_environments" => api.list_environments(),
        "get_environment" => api.get_environment(require_str(args, "environment")?),
        "create_environment" => {
            let variables = parse_kv(args.get("variables"))?.unwrap_or_default();
            api.create_environment(require_str(args, "name")?, variables)
        }
        "delete_environment" => api.delete_environment(require_str(args, "environment")?),
        "set_environment_variable" => api.set_variable(
            require_str(args, "environment")?,
            require_str(args, "key")?,
            require_str(args, "value")?,
            args.get("secret").and_then(Value::as_bool).unwrap_or(false),
        ),
        "delete_environment_variable" => api.delete_variable(
            require_str(args, "environment")?,
            require_str(args, "key")?,
        ),
        "activate_environment" => api.activate_environment(
            args.get("environment")
                .and_then(Value::as_str)
                .filter(|spec| !spec.eq_ignore_ascii_case("none")),
        ),
        "list_history" => {
            let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(20) as usize;
            api.history(limit)
        }
        "get_history_entry" => api.history_entry(require_str(args, "entry")?),
        "clear_history" => api.clear_history(),
        "import_postman" => {
            let text = if let Some(text) = args.get("text").and_then(Value::as_str) {
                text.to_string()
            } else if let Some(file) = args.get("file").and_then(Value::as_str) {
                return api.import_file(file, args.get("name").and_then(Value::as_str));
            } else {
                bail!("import_postman needs `text` or `file`");
            };
            api.import_text(&text, args.get("name").and_then(Value::as_str))
        }
        "export_collection" => api.export_collection(require_str(args, "collection")?),
        "export_environment" => api.export_environment(require_str(args, "environment")?),
        "curl_parse" => api.curl_parse(require_str(args, "command")?),
        "request_to_curl" => Ok(json!({
            "curl": api.curl_for_request(require_str(args, "request")?)?
        })),
        "import_openapi" => {
            let text = if let Some(text) = args.get("text").and_then(Value::as_str) {
                text.to_string()
            } else if let Some(file) = args.get("file").and_then(Value::as_str) {
                std::fs::read_to_string(file)
                    .map_err(|error| anyhow!("cannot read `{file}`: {error}"))?
            } else {
                bail!("import_openapi needs `text` or `file`");
            };
            api.import_openapi(&text, args.get("name").and_then(Value::as_str))
        }
        "run_collection" => api.run_collection(
            require_str(args, "collection")?,
            args.get("folder_id").and_then(Value::as_str),
            args.get("environment").and_then(Value::as_str),
            args.get("iterations").and_then(Value::as_u64).unwrap_or(0) as u32,
            args.get("delay_ms").and_then(Value::as_u64).unwrap_or(0),
            args.get("data").and_then(Value::as_str),
            args.get("record").and_then(Value::as_bool).unwrap_or(true),
        ),
        "generate_code" => {
            let request = require_str(args, "request")?;
            match args.get("language").and_then(Value::as_str) {
                Some(language) => Ok(json!({
                    "language": language,
                    "code": api.code(request, language)?,
                })),
                None => api.code_snippets(request),
            }
        }
        "list_cookies" => api.list_cookies(),
        "delete_cookie" => api.delete_cookie(
            require_str(args, "name")?,
            args.get("domain").and_then(Value::as_str),
        ),
        "clear_cookies" => api.clear_cookies(),
        "oauth2_token" => api.oauth2_token(
            require_str(args, "request")?,
            args.get("environment").and_then(Value::as_str),
        ),
        "oauth2_authorize_url" => api.oauth2_authorize_url(
            require_str(args, "request")?,
            args.get("environment").and_then(Value::as_str),
        ),
        "oauth2_exchange" => api.oauth2_exchange(
            require_str(args, "request")?,
            args.get("environment").and_then(Value::as_str),
            require_str(args, "code")?,
            args.get("verifier").and_then(Value::as_str),
        ),
        "websocket_send" => api.websocket_send(
            require_str(args, "url")?,
            parse_kv(args.get("headers"))?.unwrap_or_default(),
            args.get("message").and_then(Value::as_str).unwrap_or(""),
            args.get("timeout_secs").and_then(Value::as_u64).unwrap_or(10),
        ),
        "get_settings" => api.settings(),
        "update_settings" => api.update_settings(args),
        other => Err(anyhow!("unknown tool `{other}`")),
    }
}

trait WithName {
    fn with_name(self, name: Option<&str>) -> Self;
}

impl WithName for NewRequest {
    fn with_name(mut self, name: Option<&str>) -> Self {
        self.name = name.map(str::to_string);
        self
    }
}

fn require_str<'a>(args: &'a Value, name: &str) -> Result<&'a str> {
    args.get(name)
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("missing `{name}`"))
}

fn tools() -> Vec<Value> {
    vec![
        tool(
            "get_workspace_info",
            "Show the CPMan version, data directory, collection/request counts and active environment.",
            json!({ "type": "object", "properties": {} }),
        ),
        tool(
            "list_collections",
            "List collections with ids, names, request counts and variables.",
            json!({ "type": "object", "properties": {} }),
        ),
        tool(
            "get_collection",
            "Return a collection as JSON, including its folder tree, variables, auth and a flat request list.",
            json!({
                "type": "object",
                "properties": { "collection": { "type": "string", "description": "Collection id or name" } },
                "required": ["collection"]
            }),
        ),
        tool(
            "create_collection",
            "Create a collection. Returns its id.",
            json!({
                "type": "object",
                "properties": {
                    "name": { "type": "string" },
                    "description": { "type": "string" }
                },
                "required": ["name"]
            }),
        ),
        tool(
            "update_collection",
            "Rename or update a collection's description, auth or variables.",
            json!({
                "type": "object",
                "properties": {
                    "collection": { "type": "string" },
                    "name": { "type": "string" },
                    "description": { "type": "string" },
                    "auth": { "type": "object" },
                    "variables": { "type": "array", "items": { "type": "object" } }
                },
                "required": ["collection"]
            }),
        ),
        tool(
            "delete_collection",
            "Delete a collection and everything inside it.",
            json!({
                "type": "object",
                "properties": { "collection": { "type": "string" } },
                "required": ["collection"]
            }),
        ),
        tool(
            "create_folder",
            "Create a folder inside a collection, optionally inside another folder.",
            json!({
                "type": "object",
                "properties": {
                    "collection": { "type": "string" },
                    "folder_id": { "type": "string" },
                    "name": { "type": "string" }
                },
                "required": ["collection", "name"]
            }),
        ),
        tool(
            "list_requests",
            "List saved requests with ids, methods, URLs and their path in the collection tree.",
            json!({
                "type": "object",
                "properties": { "collection": { "type": "string" } }
            }),
        ),
        tool(
            "get_request",
            "Return one saved request as JSON.",
            json!({
                "type": "object",
                "properties": { "request": { "type": "string", "description": "Request id" } },
                "required": ["request"]
            }),
        ),
        tool(
            "create_request",
            "Create and save a request. Headers and params accept an object, [\"Name: value\"], or [{key,value,enabled}].",
            json!({
                "type": "object",
                "properties": {
                    "collection": { "type": "string", "description": "Collection id or name; defaults to the first" },
                    "folder_id": { "type": "string" },
                    "name": { "type": "string" },
                    "method": { "type": "string", "default": "GET" },
                    "url": { "type": "string" },
                    "headers": {},
                    "params": {},
                    "body": { "type": ["object", "string"], "description": "{kind: none|json|text|xml|form|multipart|binary, text, form, file_path} or a raw string" },
                    "auth": { "type": "object", "description": "{type: none|inherit|basic|bearer|apikey, ...}" },
                    "description": { "type": "string" }
                },
                "required": ["url"]
            }),
        ),
        tool(
            "update_request",
            "Update fields of a saved request; omitted fields stay as they are.",
            json!({
                "type": "object",
                "properties": {
                    "request": { "type": "string" },
                    "name": { "type": "string" },
                    "method": { "type": "string" },
                    "url": { "type": "string" },
                    "headers": {},
                    "params": {},
                    "body": {},
                    "auth": { "type": "object" },
                    "description": { "type": "string" }
                },
                "required": ["request"]
            }),
        ),
        tool(
            "delete_request",
            "Delete a saved request.",
            json!({
                "type": "object",
                "properties": { "request": { "type": "string" } },
                "required": ["request"]
            }),
        ),
        tool(
            "duplicate_request",
            "Duplicate a saved request next to the original.",
            json!({
                "type": "object",
                "properties": { "request": { "type": "string" } },
                "required": ["request"]
            }),
        ),
        tool(
            "send_request",
            "Send a saved request by id, or an ad-hoc request with method/url. Returns status, headers and body.",
            json!({
                "type": "object",
                "properties": {
                    "request": { "type": "string", "description": "Saved request id; omit for an ad-hoc request" },
                    "method": { "type": "string" },
                    "url": { "type": "string" },
                    "headers": {},
                    "params": {},
                    "body": {},
                    "auth": { "type": "object" },
                    "environment": { "type": "string", "description": "Environment id or name" },
                    "collection": { "type": "string", "description": "Collection whose variables/auth apply" },
                    "timeout": { "type": "integer", "description": "Timeout in seconds for this call" },
                    "record": { "type": "boolean", "default": true, "description": "Add to history" }
                }
            }),
        ),
        tool(
            "list_environments",
            "List environments and which one is active.",
            json!({ "type": "object", "properties": {} }),
        ),
        tool(
            "get_environment",
            "Return an environment's variables.",
            json!({
                "type": "object",
                "properties": { "environment": { "type": "string" } },
                "required": ["environment"]
            }),
        ),
        tool(
            "create_environment",
            "Create an environment with optional variables.",
            json!({
                "type": "object",
                "properties": {
                    "name": { "type": "string" },
                    "variables": { "type": ["object", "array"] }
                },
                "required": ["name"]
            }),
        ),
        tool(
            "delete_environment",
            "Delete an environment.",
            json!({
                "type": "object",
                "properties": { "environment": { "type": "string" } },
                "required": ["environment"]
            }),
        ),
        tool(
            "set_environment_variable",
            "Set or add one variable in an environment.",
            json!({
                "type": "object",
                "properties": {
                    "environment": { "type": "string" },
                    "key": { "type": "string" },
                    "value": { "type": "string" },
                    "secret": { "type": "boolean" }
                },
                "required": ["environment", "key", "value"]
            }),
        ),
        tool(
            "delete_environment_variable",
            "Remove one variable from an environment.",
            json!({
                "type": "object",
                "properties": {
                    "environment": { "type": "string" },
                    "key": { "type": "string" }
                },
                "required": ["environment", "key"]
            }),
        ),
        tool(
            "activate_environment",
            "Make an environment active for subsequent sends, or pass none to clear it.",
            json!({
                "type": "object",
                "properties": { "environment": { "type": "string" } }
            }),
        ),
        tool(
            "list_history",
            "List recent exchanges, newest first.",
            json!({
                "type": "object",
                "properties": { "limit": { "type": "integer", "default": 20 } }
            }),
        ),
        tool(
            "get_history_entry",
            "Return one history entry, including the request and the captured response.",
            json!({
                "type": "object",
                "properties": { "entry": { "type": "string" } },
                "required": ["entry"]
            }),
        ),
        tool(
            "clear_history",
            "Delete all history entries.",
            json!({ "type": "object", "properties": {} }),
        ),
        tool(
            "import_postman",
            "Import a Postman v2.1 collection or environment from `text` or a `file` path.",
            json!({
                "type": "object",
                "properties": {
                    "text": { "type": "string" },
                    "file": { "type": "string" },
                    "name": { "type": "string", "description": "Rename the imported collection" }
                }
            }),
        ),
        tool(
            "export_collection",
            "Export a collection in Postman v2.1 format.",
            json!({
                "type": "object",
                "properties": { "collection": { "type": "string" } },
                "required": ["collection"]
            }),
        ),
        tool(
            "export_environment",
            "Export an environment in Postman format.",
            json!({
                "type": "object",
                "properties": { "environment": { "type": "string" } },
                "required": ["environment"]
            }),
        ),
        tool(
            "curl_parse",
            "Parse a cURL command into a request object (not saved).",
            json!({
                "type": "object",
                "properties": { "command": { "type": "string" } },
                "required": ["command"]
            }),
        ),
        tool(
            "request_to_curl",
            "Render a saved request as a cURL command.",
            json!({
                "type": "object",
                "properties": { "request": { "type": "string" } },
                "required": ["request"]
            }),
        ),
        tool(
            "get_settings",
            "Return timeout, redirect, TLS, appearance and language settings.",
            json!({ "type": "object", "properties": {} }),
        ),
        tool(
            "update_settings",
            "Update settings: appearance (system|light|dark), language (system|english|chinese), timeout_secs, follow_redirects, verify_tls, proxy_url, proxy_no_proxy, accept_cookies, client_cert_path, client_key_path, ca_cert_path.",
            json!({
                "type": "object",
                "properties": {
                    "appearance": { "type": "string", "enum": ["system", "light", "dark"] },
                    "language": { "type": "string", "enum": ["system", "english", "chinese"] },
                    "timeout_secs": { "type": "integer" },
                    "follow_redirects": { "type": "boolean" },
                    "verify_tls": { "type": "boolean" },
                    "proxy_url": { "type": "string" },
                    "proxy_no_proxy": { "type": "string" },
                    "accept_cookies": { "type": "boolean" },
                    "client_cert_path": { "type": "string" },
                    "client_key_path": { "type": "string" },
                    "ca_cert_path": { "type": "string" }
                }
            }),
        ),
        tool(
            "import_openapi",
            "Import an OpenAPI 3.x or Swagger 2.0 document (YAML or JSON) from `text` or a `file`, creating folders, requests, parameters, example bodies and auth.",
            json!({
                "type": "object",
                "properties": {
                    "text": { "type": "string" },
                    "file": { "type": "string" },
                    "name": { "type": "string", "description": "Rename the imported collection" }
                }
            }),
        ),
        tool(
            "run_collection",
            "Run every request in a collection (or one folder), evaluate each request's `tests` assertions, carry `set` captures forward, and return per-request results. `data` is inline JSON (array of objects) or CSV with a header row.",
            json!({
                "type": "object",
                "properties": {
                    "collection": { "type": "string" },
                    "folder_id": { "type": "string" },
                    "environment": { "type": "string" },
                    "iterations": { "type": "integer", "description": "0 means one, or one per data row" },
                    "delay_ms": { "type": "integer" },
                    "data": { "type": "string", "description": "Inline JSON array or CSV" },
                    "record": { "type": "boolean", "description": "Record history (default true)" }
                },
                "required": ["collection"]
            }),
        ),
        tool(
            "generate_code",
            "Generate client code for a saved request: curl, python, javascript, node, go, java, csharp, php, ruby, rust. Omit `language` to get every snippet.",
            json!({
                "type": "object",
                "properties": {
                    "request": { "type": "string" },
                    "language": {
                        "type": "string",
                        "enum": ["curl", "python", "javascript", "node", "go", "java", "csharp", "php", "ruby", "rust"]
                    }
                },
                "required": ["request"]
            }),
        ),
        tool(
            "list_cookies",
            "List cookies stored in the shared jar.",
            json!({ "type": "object", "properties": {} }),
        ),
        tool(
            "delete_cookie",
            "Delete stored cookies by name, optionally restricted to a domain.",
            json!({
                "type": "object",
                "properties": {
                    "name": { "type": "string" },
                    "domain": { "type": "string" }
                },
                "required": ["name"]
            }),
        ),
        tool(
            "clear_cookies",
            "Delete every stored cookie.",
            json!({ "type": "object", "properties": {} }),
        ),
        tool(
            "oauth2_token",
            "Fetch and store an OAuth 2.0 token using the request's client-credentials, password or refresh-token grant.",
            json!({
                "type": "object",
                "properties": {
                    "request": { "type": "string" },
                    "environment": { "type": "string" }
                },
                "required": ["request"]
            }),
        ),
        tool(
            "oauth2_authorize_url",
            "Build the authorization URL (with PKCE) for an OAuth 2.0 authorization-code request.",
            json!({
                "type": "object",
                "properties": {
                    "request": { "type": "string" },
                    "environment": { "type": "string" }
                },
                "required": ["request"]
            }),
        ),
        tool(
            "oauth2_exchange",
            "Exchange an OAuth 2.0 authorization code for a token and store it on the request.",
            json!({
                "type": "object",
                "properties": {
                    "request": { "type": "string" },
                    "code": { "type": "string" },
                    "verifier": { "type": "string", "description": "PKCE verifier from oauth2_authorize_url" },
                    "environment": { "type": "string" }
                },
                "required": ["request", "code"]
            }),
        ),
        tool(
            "websocket_send",
            "Open a WebSocket, send one text message, collect replies for `timeout_secs`, then close.",
            json!({
                "type": "object",
                "properties": {
                    "url": { "type": "string", "description": "ws:// or wss:// URL" },
                    "headers": { "type": "array", "items": { "type": "string" } },
                    "message": { "type": "string" },
                    "timeout_secs": { "type": "integer" }
                },
                "required": ["url"]
            }),
        ),
    ]
}

fn tool(name: &str, description: &str, input_schema: Value) -> Value {
    json!({ "name": name, "description": description, "inputSchema": input_schema })
}

fn resources() -> Vec<Value> {
    vec![
        json!({
            "uri": "cpman://workspace",
            "name": "Workspace summary",
            "description": "Collections, counts and the active environment",
            "mimeType": "application/json"
        }),
        json!({
            "uri": "cpman://environments",
            "name": "Environments",
            "description": "Environment names and variable counts",
            "mimeType": "application/json"
        }),
        json!({
            "uri": "cpman://history",
            "name": "Recent history",
            "description": "The 20 most recent exchanges",
            "mimeType": "application/json"
        }),
    ]
}

fn read_resource(api: &Api, params: &Value) -> std::result::Result<Value, JsonRpcError> {
    let uri = params
        .get("uri")
        .and_then(Value::as_str)
        .ok_or_else(|| JsonRpcError::invalid_params("missing uri"))?;
    let value = match uri {
        "cpman://workspace" => {
            let info = api.info().map_err(JsonRpcError::from)?;
            let collections = api.list_collections().map_err(JsonRpcError::from)?;
            json!({ "info": info, "collections": collections["collections"] })
        }
        "cpman://environments" => api.list_environments().map_err(JsonRpcError::from)?,
        "cpman://history" => api.history(20).map_err(JsonRpcError::from)?,
        other => {
            return Err(JsonRpcError::invalid_params(format!(
                "unknown resource `{other}`"
            )));
        }
    };
    let text = serde_json::to_string_pretty(&value).unwrap_or_default();
    Ok(json!({
        "contents": [{ "uri": uri, "mimeType": "application/json", "text": text }]
    }))
}

/// Reads one message: newline-delimited JSON, or LSP-style `Content-Length` framing.
fn read_message(reader: &mut impl BufRead) -> Result<Option<String>> {
    loop {
        let mut line = Vec::new();
        let read = reader.read_until(b'\n', &mut line)?;
        if read == 0 {
            return Ok(None);
        }
        let line = String::from_utf8_lossy(&line).into_owned();
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed
            .get(..15)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("content-length:"))
        {
            let length: usize = trimmed[15..]
                .trim()
                .parse()
                .context("invalid Content-Length")?;
            // Consume the rest of the headers.
            loop {
                let mut header = String::new();
                if reader.read_line(&mut header)? == 0 {
                    return Ok(None);
                }
                if header.trim().is_empty() {
                    break;
                }
            }
            let mut body = vec![0u8; length];
            reader.read_exact(&mut body)?;
            return Ok(Some(
                String::from_utf8_lossy(&body)
                    .trim_start_matches('\u{feff}')
                    .to_string(),
            ));
        }
        return Ok(Some(
            line.trim_start_matches('\u{feff}').trim().to_string(),
        ));
    }
}

fn write_message(out: &mut impl Write, message: &Value) -> Result<()> {
    serde_json::to_writer(&mut *out, message)?;
    out.write_all(b"\n")?;
    out.flush()?;
    Ok(())
}
