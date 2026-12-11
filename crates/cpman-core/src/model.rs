//! The workspace document: collections, requests, environments and settings.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub fn new_id() -> String {
    Uuid::new_v4().to_string()
}

/// A key/value pair used for params, headers and variables.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct KeyValue {
    #[serde(default = "new_id")]
    pub id: String,
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub value: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Masked in the interface and omitted from exports unless asked for.
    #[serde(default)]
    pub secret: bool,
    #[serde(default)]
    pub kind: ValueKind,
}

fn yes() -> bool {
    true
}

impl Default for KeyValue {
    fn default() -> Self {
        Self {
            id: new_id(),
            key: String::new(),
            value: String::new(),
            enabled: true,
            secret: false,
            kind: ValueKind::Text,
        }
    }
}

impl KeyValue {
    pub fn new(key: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            id: new_id(),
            key: key.into(),
            value: value.into(),
            enabled: true,
            secret: false,
            kind: ValueKind::Text,
        }
    }

    pub fn disabled(key: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            enabled: false,
            ..Self::new(key, value)
        }
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ValueKind {
    #[default]
    Text,
    File,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum BodyKind {
    #[default]
    None,
    Json,
    Text,
    Xml,
    Form,
    Multipart,
    Binary,
    Graphql,
}

impl BodyKind {
    pub fn label(self) -> &'static str {
        match self {
            BodyKind::None => "None",
            BodyKind::Json => "JSON",
            BodyKind::Text => "Text",
            BodyKind::Xml => "XML",
            BodyKind::Form => "Form URL Encoded",
            BodyKind::Multipart => "Form Data",
            BodyKind::Binary => "Binary",
            BodyKind::Graphql => "GraphQL",
        }
    }

    pub fn content_type(self) -> Option<&'static str> {
        match self {
            BodyKind::None => None,
            BodyKind::Json => Some("application/json"),
            BodyKind::Text => Some("text/plain; charset=utf-8"),
            BodyKind::Xml => Some("application/xml"),
            BodyKind::Form => Some("application/x-www-form-urlencoded"),
            BodyKind::Binary => Some("application/octet-stream"),
            BodyKind::Graphql => Some("application/json"),
            BodyKind::Multipart => None,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Body {
    #[serde(default)]
    pub kind: BodyKind,
    /// Raw text for JSON, text and XML bodies.
    #[serde(default)]
    pub text: String,
    /// Fields for form-urlencoded and multipart bodies.
    #[serde(default)]
    pub form: Vec<KeyValue>,
    /// File for binary bodies.
    #[serde(default)]
    pub file_path: String,
    /// GraphQL query document, sent as `{"query": ...}`.
    #[serde(default)]
    pub graphql_query: String,
    /// GraphQL variables object, sent alongside the query.
    #[serde(default)]
    pub graphql_variables: String,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ApiKeyLocation {
    #[default]
    Header,
    Query,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum OAuth2Grant {
    #[default]
    AuthorizationCode,
    ClientCredentials,
    Password,
    RefreshToken,
}

impl OAuth2Grant {
    pub fn label(self) -> &'static str {
        match self {
            OAuth2Grant::AuthorizationCode => "Authorization Code",
            OAuth2Grant::ClientCredentials => "Client Credentials",
            OAuth2Grant::Password => "Password",
            OAuth2Grant::RefreshToken => "Refresh Token",
        }
    }

    pub fn value(self) -> &'static str {
        match self {
            OAuth2Grant::AuthorizationCode => "authorization_code",
            OAuth2Grant::ClientCredentials => "client_credentials",
            OAuth2Grant::Password => "password",
            OAuth2Grant::RefreshToken => "refresh_token",
        }
    }
}

/// Where OAuth 2 client credentials are presented at the token endpoint.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum OAuth2ClientAuth {
    #[default]
    Header,
    Body,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum JwtAlgorithm {
    #[default]
    Hs256,
    Hs384,
    Hs512,
}

impl JwtAlgorithm {
    pub fn label(self) -> &'static str {
        match self {
            JwtAlgorithm::Hs256 => "HS256",
            JwtAlgorithm::Hs384 => "HS384",
            JwtAlgorithm::Hs512 => "HS512",
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Auth {
    #[default]
    None,
    Inherit,
    Basic {
        #[serde(default)]
        username: String,
        #[serde(default)]
        password: String,
    },
    Bearer {
        #[serde(default)]
        token: String,
    },
    Apikey {
        #[serde(default)]
        key: String,
        #[serde(default)]
        value: String,
        #[serde(default)]
        location: ApiKeyLocation,
    },
    Oauth2 {
        #[serde(default)]
        grant_type: OAuth2Grant,
        #[serde(default)]
        auth_url: String,
        #[serde(default)]
        token_url: String,
        #[serde(default)]
        client_id: String,
        #[serde(default)]
        client_secret: String,
        #[serde(default)]
        scope: String,
        #[serde(default)]
        redirect_uri: String,
        #[serde(default)]
        client_auth: OAuth2ClientAuth,
        #[serde(default)]
        username: String,
        #[serde(default)]
        password: String,
        #[serde(default)]
        access_token: String,
        #[serde(default)]
        refresh_token: String,
        /// Unix milliseconds at which the access token stops being valid; 0 means unknown.
        #[serde(default)]
        expires_at_ms: u64,
        #[serde(default = "yes")]
        add_token_to_header: bool,
    },
    Digest {
        #[serde(default)]
        username: String,
        #[serde(default)]
        password: String,
    },
    Jwt {
        #[serde(default)]
        algorithm: JwtAlgorithm,
        #[serde(default)]
        secret: String,
        /// JSON object with the claims to sign. Variables are resolved first.
        #[serde(default)]
        payload: String,
        #[serde(default = "default_auth_prefix")]
        prefix: String,
    },
    Awssigv4 {
        #[serde(default)]
        access_key: String,
        #[serde(default)]
        secret_key: String,
        #[serde(default)]
        session_token: String,
        #[serde(default = "default_aws_region")]
        region: String,
        #[serde(default)]
        service: String,
    },
}

fn default_auth_prefix() -> String {
    "Bearer".to_string()
}

fn default_aws_region() -> String {
    "us-east-1".to_string()
}

impl Auth {
    pub fn label(&self) -> &'static str {
        match self {
            Auth::None => "No Auth",
            Auth::Inherit => "Inherit from parent",
            Auth::Basic { .. } => "Basic Auth",
            Auth::Bearer { .. } => "Bearer Token",
            Auth::Apikey { .. } => "API Key",
            Auth::Oauth2 { .. } => "OAuth 2.0",
            Auth::Digest { .. } => "Digest Auth",
            Auth::Jwt { .. } => "JWT Bearer",
            Auth::Awssigv4 { .. } => "AWS Signature v4",
        }
    }

    pub fn is_inherit(&self) -> bool {
        matches!(self, Auth::Inherit)
    }
}

pub const METHODS: &[&str] = &[
    "GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS", "TRACE",
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Request {
    #[serde(default = "new_id")]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default = "default_method")]
    pub method: String,
    #[serde(default)]
    pub url: String,
    /// Query parameters, sent in this order. The URL is the address without its query.
    #[serde(default)]
    pub params: Vec<KeyValue>,
    #[serde(default)]
    pub headers: Vec<KeyValue>,
    #[serde(default)]
    pub body: Body,
    #[serde(default)]
    pub auth: Auth,
    #[serde(default)]
    pub description: String,
    /// Assertions evaluated against the response after sending, one per line.
    #[serde(default)]
    pub tests: String,
}

fn default_method() -> String {
    "GET".to_string()
}

impl Default for Request {
    fn default() -> Self {
        Self {
            id: new_id(),
            name: "Untitled Request".to_string(),
            method: "GET".to_string(),
            url: String::new(),
            params: Vec::new(),
            headers: Vec::new(),
            body: Body::default(),
            auth: Auth::None,
            description: String::new(),
            tests: String::new(),
        }
    }
}

impl Request {
    pub fn new(name: impl Into<String>, method: impl Into<String>, url: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            method: method.into(),
            url: url.into(),
            ..Self::default()
        }
    }

    /// Splits a URL's query into params, keeping the rest as the address.
    ///
    /// Works without a parseable URL too, so `{{baseUrl}}/items?page=2` splits.
    pub fn absorb_query(&mut self) {
        let Some((base, rest)) = self.url.trim().split_once('?') else {
            return;
        };
        let query = rest.split('#').next().unwrap_or(rest);
        let pairs: Vec<(String, String)> = url::form_urlencoded::parse(query.as_bytes())
            .map(|(key, value)| (key.into_owned(), value.into_owned()))
            .collect();
        if pairs.is_empty() {
            return;
        }
        self.url = base.to_string();
        for (key, value) in pairs {
            self.params.push(KeyValue::new(key, value));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absorb_query_splits_even_with_variables() {
        let mut request = Request::new("Test", "GET", "{{baseUrl}}/items?page=2&q=a%20b");
        request.absorb_query();
        assert_eq!(request.url, "{{baseUrl}}/items");
        assert_eq!(request.params.len(), 2);
        assert_eq!(request.params[0].key, "page");
        assert_eq!(request.params[1].value, "a b");
    }

    #[test]
    fn finds_requests_inside_folders() {
        let mut workspace = Workspace::default();
        let mut folder = Folder::new("Nested");
        let request = Request::new("Deep", "GET", "https://example.test");
        let id = request.id.clone();
        folder.items.push(Item::Request(request));
        workspace.collections[0].items.push(Item::Folder(folder));
        let (collection, found, location) = workspace.find_request(&id).unwrap();
        assert_eq!(collection.name, "My Collection");
        assert_eq!(found.name, "Deep");
        assert_eq!(location.folder_names, vec!["Nested"]);
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Item {
    Folder(Folder),
    Request(Request),
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Folder {
    #[serde(default = "new_id")]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub auth: Auth,
    #[serde(default)]
    pub items: Vec<Item>,
}

impl Folder {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            id: new_id(),
            name: name.into(),
            description: String::new(),
            auth: Auth::None,
            items: Vec::new(),
        }
    }
}

impl Item {
    pub fn id(&self) -> &str {
        match self {
            Item::Folder(folder) => &folder.id,
            Item::Request(request) => &request.id,
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Item::Folder(folder) => &folder.name,
            Item::Request(request) => &request.name,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Collection {
    #[serde(default = "new_id")]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub auth: Auth,
    #[serde(default)]
    pub variables: Vec<KeyValue>,
    #[serde(default)]
    pub items: Vec<Item>,
}

impl Collection {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            id: new_id(),
            name: name.into(),
            description: String::new(),
            auth: Auth::None,
            variables: Vec::new(),
            items: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Environment {
    #[serde(default = "new_id")]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub variables: Vec<KeyValue>,
}

impl Environment {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            id: new_id(),
            name: name.into(),
            variables: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

/// Interface language for the desktop window.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    /// Follow the operating system UI language.
    #[default]
    System,
    English,
    Chinese,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Settings {
    #[serde(default)]
    pub appearance: Appearance,
    #[serde(default)]
    pub language: Language,
    #[serde(default = "default_timeout")]
    pub timeout_secs: u64,
    #[serde(default = "yes")]
    pub follow_redirects: bool,
    #[serde(default)]
    pub verify_tls: bool,
    /// Proxy URL, e.g. `http://127.0.0.1:8080`.
    #[serde(default)]
    pub proxy_url: String,
    /// Comma-separated hosts that bypass the proxy.
    #[serde(default)]
    pub proxy_no_proxy: String,
    /// Send and store cookies between requests.
    #[serde(default = "yes")]
    pub accept_cookies: bool,
    /// PEM client certificate and its key, for mutual TLS.
    #[serde(default)]
    pub client_cert_path: String,
    #[serde(default)]
    pub client_key_path: String,
    /// Extra PEM roots to trust.
    #[serde(default)]
    pub ca_cert_path: String,
}

fn default_timeout() -> u64 {
    30
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            appearance: Appearance::System,
            language: Language::System,
            timeout_secs: 30,
            follow_redirects: true,
            verify_tls: true,
            proxy_url: String::new(),
            proxy_no_proxy: String::new(),
            accept_cookies: true,
            client_cert_path: String::new(),
            client_key_path: String::new(),
            ca_cert_path: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Workspace {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub collections: Vec<Collection>,
    #[serde(default)]
    pub environments: Vec<Environment>,
    #[serde(default)]
    pub active_environment: Option<String>,
    #[serde(default)]
    pub globals: Vec<KeyValue>,
    #[serde(default)]
    pub settings: Settings,
}

fn default_version() -> u32 {
    1
}

impl Default for Workspace {
    fn default() -> Self {
        let mut environment = Environment::new("Local");
        environment
            .variables
            .push(KeyValue::new("baseUrl", "http://localhost:3000"));
        let mut collection = Collection::new("My Collection");
        let mut hello = Request::new("Hello CPMan", "GET", "https://httpbin.org/get");
        hello.headers.push(KeyValue::new("Accept", "application/json"));
        collection.items.push(Item::Request(hello));
        Self {
            version: 1,
            collections: vec![collection],
            environments: vec![environment],
            active_environment: None,
            globals: Vec::new(),
            settings: Settings::default(),
        }
    }
}

/// Where a request lives inside the workspace.
#[derive(Debug, Clone)]
pub struct RequestLocation {
    pub collection_id: String,
    /// Folder ids from the collection root down to the request's parent.
    pub folder_ids: Vec<String>,
    pub folder_names: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ResponseSummary {
    pub status: u16,
    pub reason: String,
    pub headers: Vec<(String, String)>,
    pub content_type: Option<String>,
    /// Textual bodies are kept up to a limit; binary ones are not.
    pub body_text: Option<String>,
    pub size: u64,
    pub elapsed_ms: u64,
    pub received_at_ms: u64,
    pub final_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct HistoryEntry {
    pub id: String,
    pub at_ms: u64,
    pub method: String,
    pub url: String,
    pub request_name: String,
    pub status: u16,
    pub elapsed_ms: u64,
    pub size: u64,
    /// The request as it was sent, without secrets stripped, for replaying.
    pub request: Request,
    pub response: ResponseSummary,
}

impl Workspace {
    pub fn collection(&self, id: &str) -> Option<&Collection> {
        self.collections.iter().find(|c| c.id == id)
    }

    pub fn collection_mut(&mut self, id: &str) -> Option<&mut Collection> {
        self.collections.iter_mut().find(|c| c.id == id)
    }

    pub fn environment(&self, id: &str) -> Option<&Environment> {
        self.environments.iter().find(|e| e.id == id)
    }

    pub fn active_environment(&self) -> Option<&Environment> {
        let id = self.active_environment.as_deref()?;
        self.environment(id)
    }

    pub fn active_environment_named(&self, name: &str) -> Option<&Environment> {
        self.environments.iter().find(|e| e.name == name)
    }

    /// Finds a request and the folders containing it.
    pub fn find_request(&self, request_id: &str) -> Option<(&Collection, &Request, RequestLocation)> {
        for collection in &self.collections {
            let mut folder_ids = Vec::new();
            let mut folder_names = Vec::new();
            if let Some(request) = search_request(&collection.items, request_id, &mut folder_ids, &mut folder_names) {
                let location = RequestLocation {
                    collection_id: collection.id.clone(),
                    folder_ids,
                    folder_names,
                };
                return Some((collection, request, location));
            }
        }
        None
    }

    pub fn request(&self, request_id: &str) -> Option<&Request> {
        self.find_request(request_id).map(|(_, request, _)| request)
    }

    pub fn request_mut(&mut self, request_id: &str) -> Option<&mut Request> {
        for collection in &mut self.collections {
            if let Some(request) = search_request_mut(&mut collection.items, request_id) {
                return Some(request);
            }
        }
        None
    }

    pub fn request_location(&self, request_id: &str) -> Option<RequestLocation> {
        self.find_request(request_id).map(|(_, _, location)| location)
    }

    /// The auths inherited by a request, nearest first: folder chain, then collection.
    pub fn inherited_auths(&self, request_id: &str) -> Vec<Auth> {
        let Some((collection, _, location)) = self.find_request(request_id) else {
            return Vec::new();
        };
        let mut auths = Vec::new();
        let mut folder_items: Option<&Vec<Item>> = None;
        for folder_id in location.folder_ids.iter().rev() {
            let items = folder_items.unwrap_or(&collection.items);
            if let Some(Item::Folder(folder)) = items.iter().find(|item| item.id() == folder_id) {
                auths.push(folder.auth.clone());
                folder_items = Some(&folder.items);
            }
        }
        auths.push(collection.auth.clone());
        auths
    }

    pub fn collection_variables(&self, request_id: &str) -> Vec<KeyValue> {
        self.find_request(request_id)
            .map(|(collection, _, _)| collection.variables.clone())
            .unwrap_or_default()
    }

    /// The collection a folder is in, and its parent folder when it is nested.
    pub fn folder_parent(&self, folder_id: &str) -> Option<(String, Option<String>)> {
        for collection in &self.collections {
            if let Some(parent) = folder_parent_in(&collection.items, folder_id, None) {
                return Some((collection.id.clone(), parent));
            }
        }
        None
    }

    /// Removes an item, returning it.
    pub fn remove_item(&mut self, item_id: &str) -> Option<Item> {
        for collection in &mut self.collections {
            if let Some(item) = remove_from(&mut collection.items, item_id) {
                return Some(item);
            }
        }
        None
    }

    pub fn insert_request(&mut self, collection_id: &str, folder_id: Option<&str>, request: Request) -> bool {
        let Some(collection) = self.collection_mut(collection_id) else {
            return false;
        };
        match folder_id {
            None => {
                collection.items.push(Item::Request(request));
                true
            }
            Some(folder_id) => match find_folder_mut(&mut collection.items, folder_id) {
                Some(folder) => {
                    folder.items.push(Item::Request(request));
                    true
                }
                None => false,
            },
        }
    }

    pub fn insert_folder(&mut self, collection_id: &str, folder_id: Option<&str>, folder: Folder) -> bool {
        let Some(collection) = self.collection_mut(collection_id) else {
            return false;
        };
        match folder_id {
            None => {
                collection.items.push(Item::Folder(folder));
                true
            }
            Some(folder_id) => match find_folder_mut(&mut collection.items, folder_id) {
                Some(parent) => {
                    parent.items.push(Item::Folder(folder));
                    true
                }
                None => false,
            },
        }
    }

    /// A flattened list of requests with their labels, for search and tools.
    pub fn all_requests(&self) -> Vec<FlatRequest> {
        let mut out = Vec::new();
        for collection in &self.collections {
            collect_requests(&collection.items, &collection.name, &mut Vec::new(), &mut out, collection);
        }
        out
    }
}

#[derive(Debug, Clone)]
pub struct FlatRequest {
    pub collection_id: String,
    pub collection_name: String,
    pub folder_path: Vec<String>,
    pub request: Request,
}

impl FlatRequest {
    pub fn path(&self) -> String {
        let mut path = self.collection_name.clone();
        for folder in &self.folder_path {
            path.push_str(" / ");
            path.push_str(folder);
        }
        path.push_str(" / ");
        path.push_str(&self.request.name);
        path
    }
}

fn collect_requests(
    items: &[Item],
    collection_name: &str,
    folders: &mut Vec<String>,
    out: &mut Vec<FlatRequest>,
    collection: &Collection,
) {
    for item in items {
        match item {
            Item::Folder(folder) => {
                folders.push(folder.name.clone());
                collect_requests(&folder.items, collection_name, folders, out, collection);
                folders.pop();
            }
            Item::Request(request) => out.push(FlatRequest {
                collection_id: collection.id.clone(),
                collection_name: collection_name.to_string(),
                folder_path: folders.clone(),
                request: request.clone(),
            }),
        }
    }
}

fn search_request<'a>(
    items: &'a [Item],
    request_id: &str,
    folder_ids: &mut Vec<String>,
    folder_names: &mut Vec<String>,
) -> Option<&'a Request> {
    for item in items {
        match item {
            Item::Folder(folder) => {
                folder_ids.push(folder.id.clone());
                folder_names.push(folder.name.clone());
                if let Some(request) = search_request(&folder.items, request_id, folder_ids, folder_names) {
                    return Some(request);
                }
                folder_ids.pop();
                folder_names.pop();
            }
            Item::Request(request) if request.id == request_id => return Some(request),
            Item::Request(_) => {}
        }
    }
    None
}

fn search_request_mut<'a>(items: &'a mut [Item], request_id: &str) -> Option<&'a mut Request> {
    for item in items {
        match item {
            Item::Folder(folder) => {
                if let Some(request) = search_request_mut(&mut folder.items, request_id) {
                    return Some(request);
                }
            }
            Item::Request(request) if request.id == request_id => return Some(request),
            Item::Request(_) => {}
        }
    }
    None
}

fn folder_parent_in(
    items: &[Item],
    folder_id: &str,
    parent: Option<&str>,
) -> Option<Option<String>> {
    for item in items {
        if let Item::Folder(folder) = item {
            if folder.id == folder_id {
                return Some(parent.map(str::to_string));
            }
            if let Some(found) = folder_parent_in(&folder.items, folder_id, Some(&folder.id)) {
                return Some(found);
            }
        }
    }
    None
}

fn find_folder_mut<'a>(items: &'a mut [Item], folder_id: &str) -> Option<&'a mut Folder> {
    for item in items {
        if let Item::Folder(folder) = item {
            if folder.id == folder_id {
                return Some(folder);
            }
            if let Some(found) = find_folder_mut(&mut folder.items, folder_id) {
                return Some(found);
            }
        }
    }
    None
}

fn remove_from(items: &mut Vec<Item>, item_id: &str) -> Option<Item> {
    if let Some(index) = items.iter().position(|item| item.id() == item_id) {
        return Some(items.remove(index));
    }
    for item in items {
        if let Item::Folder(folder) = item {
            if let Some(found) = remove_from(&mut folder.items, item_id) {
                return Some(found);
            }
        }
    }
    None
}

/// The method shown in a coloured chip.
pub fn method_color_class(method: &str) -> u8 {
    match method.to_ascii_uppercase().as_str() {
        "GET" => 0,
        "POST" => 1,
        "PUT" => 2,
        "PATCH" => 3,
        "DELETE" => 4,
        _ => 5,
    }
}
