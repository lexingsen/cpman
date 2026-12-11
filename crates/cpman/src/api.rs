//! The operations shared by the CLI, the MCP server and the interface's tooling.
//!
//! Every call opens the store afresh, so a GUI running beside an AI agent never sees stale data.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use cpman_core::curl;
use cpman_core::http::{self, ResponseData};
use cpman_core::model::{
    ApiKeyLocation, Appearance, Auth, Body, BodyKind, Collection, Environment, Folder, Item,
    JwtAlgorithm, KeyValue, Language, OAuth2ClientAuth, OAuth2Grant, Request, ValueKind, Workspace,
};
use cpman_core::prepare::{self, Prepared};
use cpman_core::runner::{self, RunOptions};
use cpman_core::store::{Store, history_entry};
use cpman_core::time::{ago, iso8601, now_ms};
use cpman_core::variables::Resolver;
use serde_json::{Map, Value, json};

#[derive(Clone, Default)]
pub struct Api {
    pub home: Option<PathBuf>,
}

#[derive(Default)]
pub struct SendRequest {
    pub request_id: Option<String>,
    pub method: Option<String>,
    pub url: Option<String>,
    pub name: Option<String>,
    pub headers: Option<Vec<KeyValue>>,
    pub params: Option<Vec<KeyValue>>,
    pub body: Option<Body>,
    pub auth: Option<Auth>,
    pub description: Option<String>,
    /// Environment id or name.
    pub environment: Option<String>,
    /// Collection id or name, for ad-hoc requests.
    pub collection: Option<String>,
    /// Timeout override, in seconds, for this request only.
    pub timeout: Option<u64>,
    pub record: bool,
}

pub struct Sent {
    pub request: Request,
    pub prepared: Prepared,
    pub response: ResponseData,
    pub environment: Option<String>,
}

#[derive(Default)]
pub struct NewRequest {
    /// Collection id or name; the first collection is used when omitted.
    pub collection: Option<String>,
    pub folder_id: Option<String>,
    pub name: Option<String>,
    pub method: Option<String>,
    pub url: Option<String>,
    pub headers: Option<Vec<KeyValue>>,
    pub params: Option<Vec<KeyValue>>,
    pub body: Option<Body>,
    pub auth: Option<Auth>,
    pub description: Option<String>,
}

#[derive(Default)]
pub struct RequestPatch {
    pub name: Option<String>,
    pub method: Option<String>,
    pub url: Option<String>,
    pub headers: Option<Vec<KeyValue>>,
    pub params: Option<Vec<KeyValue>>,
    pub body: Option<Body>,
    pub auth: Option<Auth>,
    pub description: Option<String>,
}

impl Api {
    pub fn new(home: Option<PathBuf>) -> Self {
        Self { home }
    }

    pub fn store(&self) -> Result<Store> {
        Store::open(self.home.clone()).map_err(Into::into)
    }

    pub fn info(&self) -> Result<Value> {
        let store = self.store()?;
        let requests = store.workspace.all_requests().len();
        Ok(json!({
            "name": "cpman",
            "version": cpman_core::VERSION,
            "home": store.home.display().to_string(),
            "workspace": store.workspace_path().display().to_string(),
            "collections": store.workspace.collections.len(),
            "requests": requests,
            "environments": store.workspace.environments.len(),
            "active_environment": store.workspace.active_environment().map(|e| e.name.clone()),
            "history": store.history.len(),
            "mcp": "cpman mcp",
        }))
    }

    // ----- collections -------------------------------------------------

    pub fn list_collections(&self) -> Result<Value> {
        let store = self.store()?;
        let collections: Vec<Value> = store
            .workspace
            .collections
            .iter()
            .map(|collection| {
                let (requests, folders) = count_items(&collection.items);
                json!({
                    "id": collection.id,
                    "name": collection.name,
                    "description": collection.description,
                    "requests": requests,
                    "folders": folders,
                    "variables": collection.variables.len(),
                })
            })
            .collect();
        Ok(json!({ "collections": collections }))
    }

    pub fn get_collection(&self, id_or_name: &str) -> Result<Value> {
        let store = self.store()?;
        let collection = find_collection(&store.workspace, id_or_name)
            .ok_or_else(|| anyhow!("no collection matches `{id_or_name}`"))?;
        let mut value = serde_json::to_value(collection)?;
        if let Some(object) = value.as_object_mut() {
            object.insert(
                "requests".into(),
                Value::Array(
                    flatten_tree(&collection.items)
                        .into_iter()
                        .map(|(path, request)| {
                            json!({
                                "id": request.id,
                                "name": request.name,
                                "method": request.method,
                                "url": request.url,
                                "path": path,
                            })
                        })
                        .collect(),
                ),
            );
        }
        Ok(value)
    }

    pub fn create_collection(&self, name: &str, description: Option<&str>) -> Result<Value> {
        let name = name.trim();
        if name.is_empty() {
            bail!("the collection needs a name");
        }
        let mut store = self.store()?;
        let mut collection = Collection::new(name);
        collection.description = description.unwrap_or("").to_string();
        store.workspace.collections.push(collection.clone());
        store.save_workspace()?;
        Ok(json!({ "id": collection.id, "name": collection.name }))
    }

    pub fn update_collection(&self, id_or_name: &str, patch: &Value) -> Result<Value> {
        let mut store = self.store()?;
        let index = store
            .workspace
            .collections
            .iter()
            .position(|collection| matches(&collection.id, &collection.name, id_or_name))
            .ok_or_else(|| anyhow!("no collection matches `{id_or_name}`"))?;
        {
            let collection = &mut store.workspace.collections[index];
            if let Some(name) = patch.get("name").and_then(Value::as_str) {
                collection.name = name.to_string();
            }
            if let Some(description) = patch.get("description").and_then(Value::as_str) {
                collection.description = description.to_string();
            }
            if patch.get("auth").is_some() {
                collection.auth = auth_value(&patch["auth"]);
            }
            if let Some(variables) = parse_kv(patch.get("variables"))? {
                collection.variables = variables;
            }
        }
        let collection = &store.workspace.collections[index];
        store.save_workspace()?;
        Ok(json!({ "id": collection.id, "name": collection.name }))
    }

    pub fn delete_collection(&self, id_or_name: &str) -> Result<Value> {
        let mut store = self.store()?;
        let Some(index) = store
            .workspace
            .collections
            .iter()
            .position(|collection| matches(&collection.id, &collection.name, id_or_name))
        else {
            bail!("no collection matches `{id_or_name}`");
        };
        let removed = store.workspace.collections.remove(index);
        store.save_workspace()?;
        Ok(json!({ "deleted": removed.name }))
    }

    pub fn create_folder(
        &self,
        collection: &str,
        parent_folder: Option<&str>,
        name: &str,
    ) -> Result<Value> {
        let mut store = self.store()?;
        let collection_id = find_collection(&store.workspace, collection)
            .ok_or_else(|| anyhow!("no collection matches `{collection}`"))?
            .id
            .clone();
        let folder = Folder::new(name.trim());
        if !store
            .workspace
            .insert_folder(&collection_id, parent_folder, folder.clone())
        {
            bail!("no folder matches `{}`", parent_folder.unwrap_or(""));
        }
        store.save_workspace()?;
        Ok(json!({ "id": folder.id, "name": folder.name }))
    }

    // ----- requests ----------------------------------------------------

    pub fn list_requests(&self, collection: Option<&str>) -> Result<Value> {
        let store = self.store()?;
        let requests: Vec<Value> = store
            .workspace
            .all_requests()
            .into_iter()
            .filter(|flat| {
                collection
                    .map(|spec| matches(&flat.collection_id, &flat.collection_name, spec))
                    .unwrap_or(true)
            })
            .map(|flat| {
                json!({
                    "id": flat.request.id,
                    "name": flat.request.name,
                    "method": flat.request.method,
                    "url": flat.request.url,
                    "collection_id": flat.collection_id,
                    "path": flat.path(),
                })
            })
            .collect();
        Ok(json!({ "requests": requests }))
    }

    pub fn get_request(&self, request_id: &str) -> Result<Value> {
        let store = self.store()?;
        let (collection, request, location) = store
            .workspace
            .find_request(request_id)
            .ok_or_else(|| anyhow!("no request matches `{request_id}`"))?;
        let mut value = serde_json::to_value(request)?;
        if let Some(object) = value.as_object_mut() {
            object.insert("collection_id".into(), json!(collection.id));
            object.insert("collection_name".into(), json!(collection.name));
            object.insert("folder_ids".into(), json!(location.folder_ids));
            object.insert("folder_path".into(), json!(location.folder_names));
            object.insert("path".into(), json!(request_path(collection, &location, request)));
        }
        Ok(value)
    }

    pub fn create_request(&self, new: NewRequest) -> Result<Value> {
        let mut store = self.store()?;
        let collection = match &new.collection {
            Some(spec) => find_collection(&store.workspace, spec)
                .ok_or_else(|| anyhow!("no collection matches `{spec}`")),
            None => store
                .workspace
                .collections
                .first()
                .ok_or_else(|| anyhow!("there are no collections yet")),
        }?;
        let collection_id = collection.id.clone();
        let mut request = Request::default();
        request.name = new.name.unwrap_or_else(|| "Untitled Request".into());
        request.method = new.method.unwrap_or_else(|| "GET".into()).to_ascii_uppercase();
        request.url = new.url.unwrap_or_default();
        request.params = new.params.unwrap_or_default();
        request.absorb_query();
        request.headers = new.headers.unwrap_or_default();
        request.body = new.body.unwrap_or_default();
        request.auth = new.auth.unwrap_or_default();
        request.description = new.description.unwrap_or_default();
        let folder_id = new.folder_id.clone();
        if !store
            .workspace
            .insert_request(&collection_id, folder_id.as_deref(), request.clone())
        {
            bail!("no folder matches `{}`", folder_id.unwrap_or_default());
        }
        store.save_workspace()?;
        self.get_request(&request.id)
    }

    pub fn update_request(&self, request_id: &str, patch: RequestPatch) -> Result<Value> {
        let mut store = self.store()?;
        let request = store
            .workspace
            .request_mut(request_id)
            .ok_or_else(|| anyhow!("no request matches `{request_id}`"))?;
        if let Some(name) = patch.name {
            request.name = name;
        }
        if let Some(method) = patch.method {
            request.method = method.to_ascii_uppercase();
        }
        if let Some(url) = patch.url {
            request.url = url;
            request.absorb_query();
        }
        if let Some(headers) = patch.headers {
            request.headers = headers;
        }
        if let Some(params) = patch.params {
            request.params = params;
        }
        if let Some(body) = patch.body {
            request.body = body;
        }
        if let Some(auth) = patch.auth {
            request.auth = auth;
        }
        if let Some(description) = patch.description {
            request.description = description;
        }
        store.save_workspace()?;
        self.get_request(request_id)
    }

    pub fn delete_request(&self, request_id: &str) -> Result<Value> {
        let mut store = self.store()?;
        let removed = store
            .workspace
            .remove_item(request_id)
            .ok_or_else(|| anyhow!("no request matches `{request_id}`"))?;
        store.save_workspace()?;
        Ok(json!({ "deleted": removed.name() }))
    }

    pub fn duplicate_request(&self, request_id: &str) -> Result<Value> {
        let mut store = self.store()?;
        let Some((_, original, location)) = store.workspace.find_request(request_id) else {
            bail!("no request matches `{request_id}`");
        };
        let mut copy = original.clone();
        copy.id = cpman_core::model::new_id();
        copy.name = format!("{} copy", original.name);
        let folder_id = location.folder_ids.last().cloned();
        if !store.workspace.insert_request(
            &location.collection_id,
            folder_id.as_deref(),
            copy.clone(),
        ) {
            bail!("cannot insert the copy");
        }
        store.save_workspace()?;
        self.get_request(&copy.id)
    }

    // ----- sending -----------------------------------------------------

    pub fn send(&self, options: SendRequest) -> Result<Sent> {
        let mut store = self.store()?;
        let mut request = match &options.request_id {
            Some(id) => store
                .workspace
                .request(id)
                .cloned()
                .ok_or_else(|| anyhow!("no request matches `{id}`"))?,
            None => Request::default(),
        };
        if let Some(name) = options.name {
            request.name = name;
        }
        if let Some(method) = options.method {
            request.method = method.to_ascii_uppercase();
        }
        if let Some(url) = options.url {
            request.url = url;
        }
        if let Some(headers) = options.headers {
            request.headers = headers;
        }
        if let Some(params) = options.params {
            request.params = params;
        }
        if let Some(body) = options.body {
            request.body = body;
        }
        if let Some(auth) = options.auth {
            request.auth = auth;
        }
        if let Some(description) = options.description {
            request.description = description;
        }
        if request.url.trim().is_empty() {
            bail!("the request has no URL");
        }
        if let Some(timeout) = options.timeout {
            store.workspace.settings.timeout_secs = timeout.clamp(1, 600);
        }

        let environment = match &options.environment {
            Some(spec) => Some(
                find_environment(&store.workspace, spec)
                    .ok_or_else(|| anyhow!("no environment matches `{spec}`"))?,
            ),
            None => store.workspace.active_environment(),
        };
        let collection = match &options.collection {
            Some(spec) => Some(
                find_collection(&store.workspace, spec)
                    .ok_or_else(|| anyhow!("no collection matches `{spec}`"))?,
            ),
            None => None,
        };
        let environment_name = environment.map(|environment| environment.name.clone());

        let prepared = prepare::prepare(&store.workspace, &request, environment, collection);
        let response = http::send_with_jar(&prepared.request, Some(&mut store.cookies))
            .map_err(|error| anyhow!("{error}"))?;
        let _ = store.save_cookies();

        if options.record {
            store.reload_history()?;
            let entry = history_entry(&request, &response.final_url, &response, now_ms());
            store.record_history(entry);
        }

        Ok(Sent {
            request,
            prepared,
            response,
            environment: environment_name,
        })
    }

    pub fn curl_for_request(&self, request_id: &str) -> Result<String> {
        let store = self.store()?;
        let request = store
            .workspace
            .request(request_id)
            .ok_or_else(|| anyhow!("no request matches `{request_id}`"))?;
        let prepared = prepare::prepare(&store.workspace, request, None, None);
        Ok(curl::to_curl(&prepared.request))
    }

    pub fn curl_parse(&self, command: &str) -> Result<Value> {
        let request = curl::parse(command).map_err(|error| anyhow!("{error}"))?;
        Ok(serde_json::to_value(&request)?)
    }

    // ----- environments ------------------------------------------------

    pub fn list_environments(&self) -> Result<Value> {
        let store = self.store()?;
        let active = store.workspace.active_environment.as_deref();
        let environments: Vec<Value> = store
            .workspace
            .environments
            .iter()
            .map(|environment| {
                json!({
                    "id": environment.id,
                    "name": environment.name,
                    "variables": environment.variables.len(),
                    "active": active == Some(environment.id.as_str()),
                })
            })
            .collect();
        Ok(json!({ "environments": environments }))
    }

    pub fn get_environment(&self, id_or_name: &str) -> Result<Value> {
        let store = self.store()?;
        let environment = find_environment(&store.workspace, id_or_name)
            .ok_or_else(|| anyhow!("no environment matches `{id_or_name}`"))?;
        Ok(serde_json::to_value(environment)?)
    }

    pub fn create_environment(&self, name: &str, variables: Vec<KeyValue>) -> Result<Value> {
        let name = name.trim();
        if name.is_empty() {
            bail!("the environment needs a name");
        }
        let mut store = self.store()?;
        if store
            .workspace
            .environments
            .iter()
            .any(|environment| environment.name.eq_ignore_ascii_case(name))
        {
            bail!("an environment named `{name}` already exists");
        }
        let mut environment = Environment::new(name);
        environment.variables = variables;
        store.workspace.environments.push(environment.clone());
        store.save_workspace()?;
        Ok(json!({ "id": environment.id, "name": environment.name }))
    }

    pub fn delete_environment(&self, id_or_name: &str) -> Result<Value> {
        let mut store = self.store()?;
        let Some(index) = store
            .workspace
            .environments
            .iter()
            .position(|environment| matches(&environment.id, &environment.name, id_or_name))
        else {
            bail!("no environment matches `{id_or_name}`");
        };
        let removed = store.workspace.environments.remove(index);
        if store.workspace.active_environment.as_deref() == Some(removed.id.as_str()) {
            store.workspace.active_environment = None;
        }
        store.save_workspace()?;
        Ok(json!({ "deleted": removed.name }))
    }

    pub fn set_variable(
        &self,
        spec: &str,
        key: &str,
        value: &str,
        secret: bool,
    ) -> Result<Value> {
        let mut store = self.store()?;
        let environment = store
            .workspace
            .environments
            .iter_mut()
            .find(|candidate| matches(&candidate.id, &candidate.name, spec));
        let Some(environment) = environment else {
            bail!("no environment matches `{spec}`");
        };
        if let Some(variable) = environment.variables.iter_mut().find(|v| v.key == key) {
            variable.value = value.to_string();
            variable.secret = secret;
            variable.enabled = true;
        } else {
            let mut variable = KeyValue::new(key, value);
            variable.secret = secret;
            environment.variables.push(variable);
        }
        let id = environment.id.clone();
        let name = environment.name.clone();
        store.save_workspace()?;
        Ok(json!({ "environment_id": id, "environment": name, "key": key }))
    }

    pub fn delete_variable(&self, environment: &str, key: &str) -> Result<Value> {
        let mut store = self.store()?;
        let Some(environment) = store
            .workspace
            .environments
            .iter_mut()
            .find(|candidate| matches(&candidate.id, &candidate.name, environment))
        else {
            bail!("no environment matches `{environment}`");
        };
        let before = environment.variables.len();
        environment.variables.retain(|variable| variable.key != key);
        if environment.variables.len() == before {
            bail!("the environment has no variable `{key}`");
        }
        store.save_workspace()?;
        Ok(json!({ "deleted": key }))
    }

    pub fn activate_environment(&self, id_or_name: Option<&str>) -> Result<Value> {
        let mut store = self.store()?;
        let name = match id_or_name {
            Some(spec) => {
                let environment = find_environment(&store.workspace, spec)
                    .ok_or_else(|| anyhow!("no environment matches `{spec}`"))?;
                let (id, name) = (environment.id.clone(), environment.name.clone());
                store.workspace.active_environment = Some(id);
                Some(name)
            }
            None => {
                store.workspace.active_environment = None;
                None
            }
        };
        store.save_workspace()?;
        Ok(json!({ "active_environment": name }))
    }

    // ----- history -----------------------------------------------------

    pub fn history(&self, limit: usize) -> Result<Value> {
        let store = self.store()?;
        let entries: Vec<Value> = store
            .history
            .iter()
            .take(limit)
            .map(|entry| {
                json!({
                    "id": entry.id,
                    "at": iso8601(entry.at_ms),
                    "ago": ago(entry.at_ms),
                    "method": entry.method,
                    "url": entry.url,
                    "name": entry.request_name,
                    "status": entry.status,
                    "elapsed_ms": entry.elapsed_ms,
                    "size": entry.size,
                })
            })
            .collect();
        Ok(json!({ "entries": entries }))
    }

    pub fn history_entry(&self, id: &str) -> Result<Value> {
        let store = self.store()?;
        let entry = store
            .history
            .iter()
            .find(|entry| entry.id == id)
            .ok_or_else(|| anyhow!("no history entry matches `{id}`"))?;
        Ok(serde_json::to_value(entry)?)
    }

    pub fn clear_history(&self) -> Result<Value> {
        let mut store = self.store()?;
        store.clear_history()?;
        Ok(json!({ "cleared": true }))
    }

    // ----- import and export -------------------------------------------

    pub fn import_text(&self, text: &str, name: Option<&str>) -> Result<Value> {
        let imported = cpman_core::postman::import(text, name)?;
        if imported.collections.is_empty() && imported.environments.is_empty() {
            bail!("the document contained no collections or environments");
        }
        let mut store = self.store()?;
        let mut collections = Vec::new();
        for collection in imported.collections {
            collections.push(json!({ "id": collection.id, "name": collection.name }));
            store.workspace.collections.push(collection);
        }
        let mut environments = Vec::new();
        for environment in imported.environments {
            environments.push(json!({ "id": environment.id, "name": environment.name }));
            store.workspace.environments.push(environment);
        }
        store.save_workspace()?;
        Ok(json!({ "collections": collections, "environments": environments }))
    }

    pub fn import_file(&self, path: &str, name: Option<&str>) -> Result<Value> {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("cannot read `{path}`"))?;
        self.import_text(&text, name)
    }

    pub fn export_collection(&self, id_or_name: &str) -> Result<Value> {
        let store = self.store()?;
        let collection = find_collection(&store.workspace, id_or_name)
            .ok_or_else(|| anyhow!("no collection matches `{id_or_name}`"))?;
        Ok(cpman_core::postman::export_collection(collection))
    }

    pub fn export_environment(&self, id_or_name: &str) -> Result<Value> {
        let store = self.store()?;
        let environment = find_environment(&store.workspace, id_or_name)
            .ok_or_else(|| anyhow!("no environment matches `{id_or_name}`"))?;
        Ok(cpman_core::postman::export_environment(environment))
    }

    pub fn settings(&self) -> Result<Value> {
        let store = self.store()?;
        Ok(serde_json::to_value(&store.workspace.settings)?)
    }

    pub fn update_settings(&self, patch: &Value) -> Result<Value> {
        let mut store = self.store()?;
        if let Some(appearance) = patch.get("appearance").and_then(Value::as_str) {
            store.workspace.settings.appearance = match appearance {
                "light" => Appearance::Light,
                "dark" => Appearance::Dark,
                _ => Appearance::System,
            };
        }
        if let Some(language) = patch.get("language").and_then(Value::as_str) {
            store.workspace.settings.language = match language {
                "english" | "en" => Language::English,
                "chinese" | "zh" => Language::Chinese,
                _ => Language::System,
            };
        }
        if let Some(timeout) = patch.get("timeout_secs").and_then(Value::as_u64) {
            store.workspace.settings.timeout_secs = timeout.clamp(1, 600);
        }
        if let Some(follow) = patch.get("follow_redirects").and_then(Value::as_bool) {
            store.workspace.settings.follow_redirects = follow;
        }
        if let Some(verify) = patch.get("verify_tls").and_then(Value::as_bool) {
            store.workspace.settings.verify_tls = verify;
        }
        if let Some(proxy) = patch.get("proxy_url").and_then(Value::as_str) {
            store.workspace.settings.proxy_url = proxy.to_string();
        }
        if let Some(no_proxy) = patch.get("proxy_no_proxy").and_then(Value::as_str) {
            store.workspace.settings.proxy_no_proxy = no_proxy.to_string();
        }
        if let Some(accept) = patch.get("accept_cookies").and_then(Value::as_bool) {
            store.workspace.settings.accept_cookies = accept;
        }
        if let Some(path) = patch.get("client_cert_path").and_then(Value::as_str) {
            store.workspace.settings.client_cert_path = path.to_string();
        }
        if let Some(path) = patch.get("client_key_path").and_then(Value::as_str) {
            store.workspace.settings.client_key_path = path.to_string();
        }
        if let Some(path) = patch.get("ca_cert_path").and_then(Value::as_str) {
            store.workspace.settings.ca_cert_path = path.to_string();
        }
        store.save_workspace()?;
        self.settings()
    }

    // ----- cookies -----------------------------------------------------

    pub fn list_cookies(&self) -> Result<Value> {
        let store = self.store()?;
        let now = now_ms();
        let cookies: Vec<Value> = store
            .cookies
            .cookies
            .iter()
            .map(|cookie| {
                json!({
                    "name": cookie.name,
                    "value": cookie.value,
                    "domain": cookie.effective_domain(),
                    "path": cookie.path,
                    "host_only": cookie.host_only,
                    "secure": cookie.secure,
                    "http_only": cookie.http_only,
                    "expires_at_ms": cookie.expires_at_ms,
                    "session": cookie.expires_at_ms.is_none(),
                    "expired": cookie.expires_at_ms.is_some_and(|expires| expires <= now),
                })
            })
            .collect();
        Ok(json!({ "cookies": cookies, "count": cookies.len() }))
    }

    pub fn delete_cookie(&self, name: &str, domain: Option<&str>) -> Result<Value> {
        let mut store = self.store()?;
        let removed = store.cookies.remove(name, domain);
        store.save_cookies()?;
        Ok(json!({ "removed": removed }))
    }

    pub fn clear_cookies(&self) -> Result<Value> {
        let mut store = self.store()?;
        let removed = store.cookies.len();
        store.cookies.clear();
        store.save_cookies()?;
        Ok(json!({ "removed": removed }))
    }

    // ----- collection runs ---------------------------------------------

    pub fn run_collection(
        &self,
        target: &str,
        folder: Option<&str>,
        environment: Option<&str>,
        iterations: u32,
        delay_ms: u64,
        data: Option<&str>,
        record: bool,
    ) -> Result<Value> {
        let mut store = self.store()?;
        let collection = find_collection(&store.workspace, target)
            .ok_or_else(|| anyhow!("no collection matches `{target}`"))?
            .clone();
        let collection = match folder {
            Some(folder_id) => narrow_to_folder(&collection, folder_id)
                .ok_or_else(|| anyhow!("no folder matches `{folder_id}`"))?,
            None => collection,
        };
        let rows = match data {
            Some(text) if !text.trim().is_empty() => parse_data(text)?,
            _ => Vec::new(),
        };
        let options = RunOptions {
            environment: environment.unwrap_or_default().to_string(),
            iterations,
            delay_ms,
            data: rows,
            record_history: record,
        };
        let report = runner::run(&mut store, &collection, &options)
            .map_err(|error| anyhow!("{error}"))?;

        let runs: Vec<Value> = report
            .runs
            .iter()
            .map(|run| {
                json!({
                    "request_id": run.request_id,
                    "name": run.name,
                    "path": run.path,
                    "method": run.method,
                    "url": run.url,
                    "status": run.status,
                    "elapsed_ms": run.elapsed_ms,
                    "error": run.error,
                    "tests": {
                        "passed": run.tests.passed(),
                        "failed": run.tests.failed(),
                        "results": run.tests.results.iter().map(|result| json!({
                            "name": result.name,
                            "passed": result.passed,
                            "error": result.error,
                        })).collect::<Vec<_>>(),
                    },
                })
            })
            .collect();

        Ok(json!({
            "collection": collection.name,
            "iterations": report.iterations,
            "requests": runs.len(),
            "passed": report.passed(),
            "failed": report.failed(),
            "errored": report.errored(),
            "captured": report.captured,
            "runs": runs,
        }))
    }

    // ----- code generation ---------------------------------------------

    pub fn code_snippets(&self, request_id: &str) -> Result<Value> {
        let store = self.store()?;
        let request = store
            .workspace
            .request(request_id)
            .ok_or_else(|| anyhow!("no request matches `{request_id}`"))?;
        let prepared = prepare::prepare(&store.workspace, request, None, None);
        let snippets: Vec<Value> = cpman_core::codegen::snippets(&prepared.request)
            .into_iter()
            .map(|snippet| {
                json!({
                    "language": snippet.language,
                    "label": snippet.label,
                    "code": snippet.code,
                })
            })
            .collect();
        Ok(json!({
            "request_id": request_id,
            "url": prepared.request.url,
            "snippets": snippets,
        }))
    }

    pub fn code(&self, request_id: &str, language: &str) -> Result<String> {
        let store = self.store()?;
        let request = store
            .workspace
            .request(request_id)
            .ok_or_else(|| anyhow!("no request matches `{request_id}`"))?;
        let prepared = prepare::prepare(&store.workspace, request, None, None);
        cpman_core::codegen::snippet(&prepared.request, language)
            .ok_or_else(|| anyhow!("unknown language `{language}`"))
    }

    // ----- OpenAPI -----------------------------------------------------

    pub fn import_openapi(&self, text: &str, name: Option<&str>) -> Result<Value> {
        let imported = cpman_core::openapi::import(text, name)
            .map_err(|error| anyhow!("{error}"))?;
        let mut store = self.store()?;
        let mut collection = imported.collection;
        let id = collection.id.clone();
        let requests = cpman_core::runner::requests_in(&collection, None).len();
        let existing = store
            .workspace
            .collections
            .iter()
            .map(|existing| existing.name.to_ascii_lowercase())
            .collect::<Vec<_>>();
        if existing.contains(&collection.name.to_ascii_lowercase()) {
            let base = collection.name.clone();
            let mut name = base.clone();
            let mut index = 2;
            while existing.contains(&name.to_ascii_lowercase()) {
                name = format!("{base} {index}");
                index += 1;
            }
            collection.name = name;
        }
        let collection_name = collection.name.clone();
        store.workspace.collections.push(collection);
        store.save_workspace()?;
        Ok(json!({
            "collection_id": id,
            "name": collection_name,
            "requests": requests,
            "warnings": imported.warnings,
        }))
    }

    // ----- OAuth 2.0 ---------------------------------------------------

    /// Fetches a token for the grants that need no browser (client credentials, password,
    /// refresh token) and stores it on the request.
    pub fn oauth2_token(&self, request_id: &str, environment: Option<&str>) -> Result<Value> {
        let mut store = self.store()?;
        let request = store
            .workspace
            .request(request_id)
            .cloned()
            .ok_or_else(|| anyhow!("no request matches `{request_id}`"))?;
        let auth = match &request.auth {
            Auth::Oauth2 { .. } => request.auth.clone(),
            _ => bail!("the request does not use OAuth 2.0 auth"),
        };
        let resolved = resolve_oauth2(&store, &auth, environment)?;
        let Auth::Oauth2 {
            grant_type,
            token_url,
            client_id,
            client_secret,
            scope,
            redirect_uri: _,
            client_auth,
            username,
            password,
            refresh_token,
            ..
        } = resolved
        else {
            unreachable!()
        };
        if matches!(grant_type, OAuth2Grant::AuthorizationCode) {
            bail!("authorization-code grants need `oauth2 exchange` with a code");
        }
        let token_request = cpman_core::auth_extra::TokenRequest {
            token_url,
            grant: grant_type,
            client_id,
            client_secret,
            client_auth,
            scope,
            username,
            password,
            refresh_token,
            ..Default::default()
        };
        let token = cpman_core::auth_extra::fetch_token(&token_request, Duration::from_secs(30))
            .map_err(|error| anyhow!("{error}"))?;
        self.store_oauth2_token(&mut store, request_id, &token)?;
        Ok(oauth2_value(&token))
    }

    /// The URL to open in a browser for an authorization-code grant.
    pub fn oauth2_authorize_url(
        &self,
        request_id: &str,
        environment: Option<&str>,
    ) -> Result<Value> {
        let store = self.store()?;
        let request = store
            .workspace
            .request(request_id)
            .ok_or_else(|| anyhow!("no request matches `{request_id}`"))?;
        let resolved = resolve_oauth2(&store, &request.auth, environment)?;
        let Auth::Oauth2 {
            auth_url,
            client_id,
            redirect_uri,
            scope,
            ..
        } = resolved
        else {
            bail!("the request does not use OAuth 2.0 auth");
        };
        if auth_url.trim().is_empty() {
            bail!("the OAuth 2.0 auth has no authorization URL");
        }
        let state = cpman_core::auth_extra::pkce_verifier()[..32].to_string();
        let verifier = cpman_core::auth_extra::pkce_verifier();
        let challenge = cpman_core::auth_extra::pkce_challenge(&verifier);
        let url = cpman_core::auth_extra::authorization_url(
            &auth_url,
            &client_id,
            &redirect_uri,
            &scope,
            &state,
            Some(&challenge),
        )
        .map_err(|error| anyhow!("{error}"))?;
        Ok(json!({ "url": url, "state": state, "verifier": verifier }))
    }

    /// Exchanges an authorization code (pasted from the redirect) for a token.
    pub fn oauth2_exchange(
        &self,
        request_id: &str,
        environment: Option<&str>,
        code: &str,
        verifier: Option<&str>,
    ) -> Result<Value> {
        let mut store = self.store()?;
        let request = store
            .workspace
            .request(request_id)
            .cloned()
            .ok_or_else(|| anyhow!("no request matches `{request_id}`"))?;
        let resolved = resolve_oauth2(&store, &request.auth, environment)?;
        let Auth::Oauth2 {
            token_url,
            client_id,
            client_secret,
            redirect_uri,
            client_auth,
            ..
        } = resolved
        else {
            bail!("the request does not use OAuth 2.0 auth");
        };
        if code.trim().is_empty() {
            bail!("the authorization code is empty");
        }
        let token_request = cpman_core::auth_extra::TokenRequest {
            token_url,
            grant: OAuth2Grant::AuthorizationCode,
            client_id,
            client_secret,
            client_auth,
            code: code.trim().to_string(),
            redirect_uri,
            code_verifier: verifier.unwrap_or_default().to_string(),
            ..Default::default()
        };
        let token = cpman_core::auth_extra::fetch_token(&token_request, Duration::from_secs(30))
            .map_err(|error| anyhow!("{error}"))?;
        self.store_oauth2_token(&mut store, request_id, &token)?;
        Ok(oauth2_value(&token))
    }

    fn store_oauth2_token(
        &self,
        store: &mut Store,
        request_id: &str,
        token: &cpman_core::auth_extra::TokenResponse,
    ) -> Result<()> {
        let request = store
            .workspace
            .request_mut(request_id)
            .ok_or_else(|| anyhow!("no request matches `{request_id}`"))?;
        if let Auth::Oauth2 {
            access_token,
            refresh_token,
            expires_at_ms,
            ..
        } = &mut request.auth
        {
            *access_token = token.access_token.clone();
            if let Some(refresh) = &token.refresh_token {
                *refresh_token = refresh.clone();
            }
            *expires_at_ms = token.expires_at_ms();
        }
        store.save_workspace()?;
        Ok(())
    }

    // ----- WebSocket ---------------------------------------------------

    pub fn websocket_send(
        &self,
        url: &str,
        headers: Vec<KeyValue>,
        message: &str,
        timeout_secs: u64,
    ) -> Result<Value> {
        let headers: Vec<(String, String)> = headers
            .into_iter()
            .filter(|header| header.enabled)
            .map(|header| (header.key, header.value))
            .collect();
        let messages = cpman_core::ws::one_shot(
            url,
            &headers,
            message,
            Duration::from_secs(timeout_secs.clamp(1, 600)),
        )
        .map_err(|error| anyhow!("{error}"))?;
        let messages: Vec<Value> = messages
            .iter()
            .map(|message| {
                json!({
                    "kind": format!("{:?}", message.kind).to_ascii_lowercase(),
                    "text": message.text,
                    "bytes": message.bytes,
                })
            })
            .collect();
        Ok(json!({ "url": url, "messages": messages, "count": messages.len() }))
    }
}

/// A copy of `collection` whose items are the contents of `folder_id`, so a run sees only that
/// folder while still resolving the collection's variables, auth and id.
fn narrow_to_folder(collection: &Collection, folder_id: &str) -> Option<Collection> {
    fn find<'a>(items: &'a [Item], id: &str) -> Option<&'a Folder> {
        for item in items {
            if let Item::Folder(folder) = item {
                if folder.id == id {
                    return Some(folder);
                }
                if let Some(found) = find(&folder.items, id) {
                    return Some(found);
                }
            }
        }
        None
    }
    let folder = find(&collection.items, folder_id)?;
    Some(Collection {
        id: collection.id.clone(),
        name: collection.name.clone(),
        description: collection.description.clone(),
        auth: collection.auth.clone(),
        variables: collection.variables.clone(),
        items: folder.items.clone(),
    })
}

fn oauth2_value(token: &cpman_core::auth_extra::TokenResponse) -> Value {
    json!({
        "access_token": token.access_token,
        "token_type": token.token_type,
        "refresh_token": token.refresh_token,
        "expires_in": token.expires_in,
        "expires_at_ms": token.expires_at_ms(),
        "scope": token.scope,
        "raw": token.raw,
    })
}

fn resolve_oauth2(
    store: &Store,
    auth: &Auth,
    environment: Option<&str>,
) -> Result<Auth> {
    let Auth::Oauth2 { .. } = auth else {
        bail!("the request does not use OAuth 2.0 auth");
    };
    let environment = match environment {
        Some(spec) => Some(
            find_environment(&store.workspace, spec)
                .ok_or_else(|| anyhow!("no environment matches `{spec}`"))?,
        ),
        None => store.workspace.active_environment(),
    };
    let collection_variables = store
        .workspace
        .collections
        .first()
        .map(|collection| collection.variables.clone());
    let resolver = Resolver::new(
        environment.map(|environment| environment.variables.as_slice()),
        collection_variables.as_deref(),
        &store.workspace.globals,
    );
    let resolve = |text: &str| resolver.resolve_str(text);
    let Auth::Oauth2 {
        grant_type,
        auth_url,
        token_url,
        client_id,
        client_secret,
        scope,
        redirect_uri,
        client_auth,
        username,
        password,
        access_token,
        refresh_token,
        expires_at_ms,
        add_token_to_header,
    } = auth
    else {
        unreachable!()
    };
    Ok(Auth::Oauth2 {
        grant_type: *grant_type,
        auth_url: resolve(auth_url),
        token_url: resolve(token_url),
        client_id: resolve(client_id),
        client_secret: resolve(client_secret),
        scope: resolve(scope),
        redirect_uri: resolve(redirect_uri),
        client_auth: *client_auth,
        username: resolve(username),
        password: resolve(password),
        access_token: resolve(access_token),
        refresh_token: resolve(refresh_token),
        expires_at_ms: *expires_at_ms,
        add_token_to_header: *add_token_to_header,
    })
}

/// Parses runner data: a JSON array of objects, or CSV with a header row.
pub fn parse_data(text: &str) -> Result<Vec<BTreeMap<String, String>>> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(Vec::new());
    }
    if text.starts_with('[') {
        let value: Value = serde_json::from_str(text).context("invalid JSON data (expected an array of objects)")?;
        let entries = value
            .as_array()
            .ok_or_else(|| anyhow!("the data must be a JSON array"))?;
        let mut rows = Vec::new();
        for entry in entries {
            let object = entry
                .as_object()
                .ok_or_else(|| anyhow!("every data row must be an object"))?;
            let mut row = BTreeMap::new();
            for (key, value) in object {
                let text = match value {
                    Value::String(text) => text.clone(),
                    other => other.to_string(),
                };
                row.insert(key.clone(), text);
            }
            rows.push(row);
        }
        return Ok(rows);
    }

    let mut records = parse_csv(text);
    if records.is_empty() {
        bail!("the data file is empty");
    }
    let header = records.remove(0);
    let mut rows = Vec::new();
    for record in records {
        let mut row = BTreeMap::new();
        for (index, key) in header.iter().enumerate() {
            row.insert(key.clone(), record.get(index).cloned().unwrap_or_default());
        }
        rows.push(row);
    }
    Ok(rows)
}

/// A small RFC 4180-ish CSV reader: quoted fields, doubled quotes and CRLF.
fn parse_csv(text: &str) -> Vec<Vec<String>> {
    let mut records = Vec::new();
    let mut record = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '"' if quoted => {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    quoted = false;
                }
            }
            '"' => quoted = true,
            ',' if !quoted => {
                record.push(std::mem::take(&mut field));
            }
            '\r' if !quoted => {}
            '\n' if !quoted => {
                record.push(std::mem::take(&mut field));
                if !(record.len() == 1 && record[0].is_empty()) {
                    records.push(std::mem::take(&mut record));
                } else {
                    record.clear();
                }
            }
            other => field.push(other),
        }
    }
    if !field.is_empty() || !record.is_empty() {
        record.push(field);
        records.push(record);
    }
    records
}

/// Convenience: parse the text blocks the CLI and MCP accept into the shared types.
pub fn parse_kv(value: Option<&Value>) -> Result<Option<Vec<KeyValue>>> {
    let Some(value) = value else {
        return Ok(None);
    };
    match value {
        Value::Null => Ok(None),
        Value::Object(map) => {
            let mut out = Vec::new();
            for (key, value) in map {
                let value = match value {
                    Value::String(text) => text.clone(),
                    other => other.to_string(),
                };
                out.push(KeyValue::new(key.clone(), value));
            }
            Ok(Some(out))
        }
        Value::Array(entries) => {
            let mut out = Vec::new();
            for entry in entries {
                match entry {
                    Value::String(text) => {
                        if let Some((key, value)) = text.split_once(':') {
                            out.push(KeyValue::new(key.trim(), value.trim()));
                        } else if let Some((key, value)) = text.split_once('=') {
                            out.push(KeyValue::new(key.trim(), value.trim()));
                        }
                    }
                    Value::Object(map) => {
                        let key = map.get("key").and_then(Value::as_str).unwrap_or("").to_string();
                        let value = map
                            .get("value")
                            .map(|value| match value {
                                Value::String(text) => text.clone(),
                                other => other.to_string(),
                            })
                            .unwrap_or_default();
                        let mut entry = KeyValue::new(key, value);
                        entry.enabled = match map.get("enabled").and_then(Value::as_bool) {
                            Some(enabled) => enabled,
                            None => !map
                                .get("disabled")
                                .and_then(Value::as_bool)
                                .unwrap_or(false),
                        };
                        entry.secret = map.get("secret").and_then(Value::as_bool).unwrap_or(false);
                        if map.get("type").and_then(Value::as_str) == Some("file") {
                            entry.kind = ValueKind::File;
                        }
                        if let Some(id) = map.get("id").and_then(Value::as_str) {
                            entry.id = id.to_string();
                        }
                        out.push(entry);
                    }
                    _ => {}
                }
            }
            Ok(Some(out))
        }
        other => bail!("expected a list of key/value pairs, got {other}"),
    }
}

pub fn parse_body(value: Option<&Value>) -> Result<Option<Body>> {
    let Some(value) = value else {
        return Ok(None);
    };
    if value.is_null() {
        return Ok(Some(Body::default()));
    }
    if value.get("kind").is_some() {
        let mut body: Body = serde_json::from_value(value.clone())
            .context("invalid body (expected {kind, text, form, file_path})")?;
        if body.form.is_empty()
            && let Some(form) = parse_kv(value.get("form"))?
        {
            body.form = form;
        }
        return Ok(Some(body));
    }
    if let Some(text) = value.as_str() {
        let kind = if serde_json::from_str::<Value>(text)
            .map(|value| value.is_object() || value.is_array())
            .unwrap_or(false)
        {
            BodyKind::Json
        } else {
            BodyKind::Text
        };
        return Ok(Some(Body {
            kind,
            text: text.to_string(),
            ..Body::default()
        }));
    }
    Ok(Some(cpman_core::postman::body_from(Some(value))))
}

pub fn parse_auth(value: Option<&Value>) -> Result<Option<Auth>> {
    let Some(value) = value else {
        return Ok(None);
    };
    if value.is_null() {
        return Ok(Some(Auth::None));
    }
    let kind = value.get("type").and_then(Value::as_str).unwrap_or("none");
    let object = value.as_object();
    let field = |name: &str| -> Option<String> {
        object
            .and_then(|map| map.get(name))
            .and_then(Value::as_str)
            .map(str::to_string)
    };
    let auth = match kind.to_ascii_lowercase().as_str() {
        "none" | "noauth" => Auth::None,
        "inherit" => Auth::Inherit,
        "basic" => Auth::Basic {
            username: field("username")
                .or_else(|| postman_field(value, "basic", "username"))
                .unwrap_or_default(),
            password: field("password")
                .or_else(|| postman_field(value, "basic", "password"))
                .unwrap_or_default(),
        },
        "bearer" | "bearer_token" => Auth::Bearer {
            token: field("token")
                .or_else(|| postman_field(value, "bearer", "token"))
                .unwrap_or_default(),
        },
        "apikey" | "api_key" => {
            let location = field("in")
                .or_else(|| field("location"))
                .or_else(|| postman_field(value, "apikey", "in"))
                .unwrap_or_else(|| "header".into());
            Auth::Apikey {
                key: field("key")
                    .or_else(|| postman_field(value, "apikey", "key"))
                    .unwrap_or_default(),
                value: field("value")
                    .or_else(|| postman_field(value, "apikey", "value"))
                    .unwrap_or_default(),
                location: if location.eq_ignore_ascii_case("query") {
                    ApiKeyLocation::Query
                } else {
                    ApiKeyLocation::Header
                },
            }
        }
        "oauth2" | "oauth_2" | "oauth2.0" => {
            let grant = field("grant_type")
                .or_else(|| field("grantType"))
                .or_else(|| postman_field(value, "oauth2", "grant_type"))
                .unwrap_or_else(|| "authorization_code".into());
            let client_auth = field("client_auth")
                .or_else(|| field("clientAuth"))
                .unwrap_or_else(|| "header".into());
            Auth::Oauth2 {
                grant_type: match grant.as_str() {
                    "client_credentials" => OAuth2Grant::ClientCredentials,
                    "password" => OAuth2Grant::Password,
                    "refresh_token" => OAuth2Grant::RefreshToken,
                    _ => OAuth2Grant::AuthorizationCode,
                },
                auth_url: field("auth_url")
                    .or_else(|| field("authUrl"))
                    .or_else(|| postman_field(value, "oauth2", "authUrl"))
                    .unwrap_or_default(),
                token_url: field("token_url")
                    .or_else(|| field("tokenUrl"))
                    .or_else(|| field("accessTokenUrl"))
                    .or_else(|| postman_field(value, "oauth2", "accessTokenUrl"))
                    .unwrap_or_default(),
                client_id: field("client_id")
                    .or_else(|| field("clientId"))
                    .or_else(|| postman_field(value, "oauth2", "clientId"))
                    .unwrap_or_default(),
                client_secret: field("client_secret")
                    .or_else(|| field("clientSecret"))
                    .or_else(|| postman_field(value, "oauth2", "clientSecret"))
                    .unwrap_or_default(),
                scope: field("scope")
                    .or_else(|| postman_field(value, "oauth2", "scope"))
                    .unwrap_or_default(),
                redirect_uri: field("redirect_uri")
                    .or_else(|| field("redirectUri"))
                    .or_else(|| postman_field(value, "oauth2", "redirect_uri"))
                    .unwrap_or_default(),
                client_auth: if client_auth.eq_ignore_ascii_case("body") {
                    OAuth2ClientAuth::Body
                } else {
                    OAuth2ClientAuth::Header
                },
                username: field("username").unwrap_or_default(),
                password: field("password").unwrap_or_default(),
                access_token: field("access_token")
                    .or_else(|| field("accessToken"))
                    .or_else(|| postman_field(value, "oauth2", "accessToken"))
                    .unwrap_or_default(),
                refresh_token: field("refresh_token")
                    .or_else(|| field("refreshToken"))
                    .or_else(|| postman_field(value, "oauth2", "refreshToken"))
                    .unwrap_or_default(),
                expires_at_ms: value
                    .get("expires_at_ms")
                    .or_else(|| value.get("expiresAt"))
                    .and_then(Value::as_u64)
                    .unwrap_or(0),
                add_token_to_header: value
                    .get("add_token_to_header")
                    .and_then(Value::as_bool)
                    .unwrap_or(true),
            }
        }
        "digest" => Auth::Digest {
            username: field("username")
                .or_else(|| postman_field(value, "digest", "username"))
                .unwrap_or_default(),
            password: field("password")
                .or_else(|| postman_field(value, "digest", "password"))
                .unwrap_or_default(),
        },
        "jwt" | "jwtbearer" | "jwt_bearer" => {
            let algorithm = field("algorithm").unwrap_or_else(|| "HS256".into());
            Auth::Jwt {
                algorithm: match algorithm.to_ascii_uppercase().as_str() {
                    "HS384" => JwtAlgorithm::Hs384,
                    "HS512" => JwtAlgorithm::Hs512,
                    _ => JwtAlgorithm::Hs256,
                },
                secret: field("secret").unwrap_or_default(),
                payload: field("payload").unwrap_or_default(),
                prefix: field("prefix").unwrap_or_else(|| "Bearer".into()),
            }
        }
        "awssigv4" | "aws" | "aws_sigv4" | "awsv4" => Auth::Awssigv4 {
            access_key: field("access_key")
                .or_else(|| field("accessKey"))
                .unwrap_or_default(),
            secret_key: field("secret_key")
                .or_else(|| field("secretKey"))
                .unwrap_or_default(),
            session_token: field("session_token")
                .or_else(|| field("sessionToken"))
                .unwrap_or_default(),
            region: field("region").unwrap_or_else(|| "us-east-1".into()),
            service: field("service").unwrap_or_default(),
        },
        other => bail!("unknown auth type `{other}`"),
    };
    Ok(Some(auth))
}

fn postman_field(value: &Value, kind: &str, name: &str) -> Option<String> {
    value
        .get(kind)
        .and_then(Value::as_array)
        .and_then(|entries| {
            entries.iter().find_map(|entry| {
                (entry.get("key").and_then(Value::as_str) == Some(name))
                    .then(|| entry.get("value").and_then(Value::as_str).unwrap_or("").to_string())
            })
        })
}

pub fn auth_value(value: &Value) -> Auth {
    parse_auth(Some(value)).ok().flatten().unwrap_or_default()
}

/// The JSON sent to MCP clients and printed with `--json`.
pub fn sent_value(sent: &Sent, body_limit: usize) -> Value {
    let response = &sent.response;
    let (body, truncated, binary) = match response.text() {
        Some(text) => {
            if text.len() > body_limit {
                let mut cut = body_limit;
                while cut > 0 && !text.is_char_boundary(cut) {
                    cut -= 1;
                }
                (text[..cut].to_string(), true, false)
            } else {
                (text, false, false)
            }
        }
        None => (
            http::hex_preview(&response.body, 4096),
            response.body.len() > 4096,
            true,
        ),
    };
    let mut headers = Map::new();
    for (key, value) in &response.headers {
        let entry = headers
            .entry(key.clone())
            .or_insert_with(|| Value::String(String::new()));
        if let Some(existing) = entry.as_str() {
            if existing.is_empty() {
                *entry = Value::String(value.clone());
            } else {
                *entry = Value::String(format!("{existing}, {value}"));
            }
        }
    }
    json!({
        "request": {
            "id": sent.request.id,
            "name": sent.request.name,
            "method": sent.request.method,
            "url": sent.prepared.request.url,
            "unresolved_variables": sent.prepared.unresolved,
        },
        "environment": sent.environment,
        "response": {
            "status": response.status,
            "reason": response.reason,
            "http_version": response.http_version,
            "headers": headers,
            "content_type": response.content_type,
            "body": body,
            "body_truncated": truncated,
            "body_is_binary": binary,
            "size": response.size,
            "elapsed_ms": response.elapsed_ms,
            "final_url": response.final_url,
            "received_at": iso8601(response.received_at_ms),
        }
    })
}

#[allow(dead_code)]
pub fn request_value(
    workspace: &Workspace,
    request: &Request,
) -> Value {
    let mut value = serde_json::to_value(request).unwrap_or(Value::Null);
    if let Some((collection, _, location)) = workspace.find_request(&request.id)
        && let Some(object) = value.as_object_mut()
    {
        object.insert("collection_id".into(), json!(collection.id));
        object.insert("collection_name".into(), json!(collection.name));
        object.insert(
            "path".into(),
            json!(request_path(collection, &location, request)),
        );
    }
    value
}

fn request_path(
    collection: &Collection,
    location: &cpman_core::model::RequestLocation,
    request: &Request,
) -> String {
    let mut path = collection.name.clone();
    for folder in &location.folder_names {
        path.push_str(" / ");
        path.push_str(folder);
    }
    path.push_str(" / ");
    path.push_str(&request.name);
    path
}

fn count_items(items: &[Item]) -> (usize, usize) {
    let mut requests = 0;
    let mut folders = 0;
    for item in items {
        match item {
            Item::Folder(folder) => {
                folders += 1;
                let (inner_requests, inner_folders) = count_items(&folder.items);
                requests += inner_requests;
                folders += inner_folders;
            }
            Item::Request(_) => requests += 1,
        }
    }
    (requests, folders)
}

fn flatten_tree(items: &[Item]) -> Vec<(String, Request)> {
    let mut out = Vec::new();
    fn walk(items: &[Item], prefix: &mut Vec<String>, out: &mut Vec<(String, Request)>) {
        for item in items {
            match item {
                Item::Folder(folder) => {
                    prefix.push(folder.name.clone());
                    walk(&folder.items, prefix, out);
                    prefix.pop();
                }
                Item::Request(request) => {
                    let mut path = prefix.join(" / ");
                    if !path.is_empty() {
                        path.push_str(" / ");
                    }
                    path.push_str(&request.name);
                    out.push((path, request.clone()));
                }
            }
        }
    }
    walk(items, &mut Vec::new(), &mut out);
    out
}

fn find_collection<'a>(workspace: &'a Workspace, spec: &str) -> Option<&'a Collection> {
    workspace
        .collections
        .iter()
        .find(|collection| matches(&collection.id, &collection.name, spec))
}

fn find_environment<'a>(workspace: &'a Workspace, spec: &str) -> Option<&'a Environment> {
    workspace
        .environments
        .iter()
        .find(|environment| matches(&environment.id, &environment.name, spec))
}

fn matches(id: &str, name: &str, spec: &str) -> bool {
    id == spec || name.eq_ignore_ascii_case(spec)
}
