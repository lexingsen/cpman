//! The desktop window: a Postman-like layout built with CPUI's immediate-mode widgets.
//!
//! The window edits the same [`Store`] the CLI and MCP server use. It reloads the workspace when
//! another process writes it, which is how an agent's change shows up without a restart.

mod dialogs;
mod i18n;
mod request;
mod response;
mod sidebar;
mod tools;
mod widgets;

use i18n::{pick, t, Lang};

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};
use cpman_core::curl;
use cpman_core::http::{PreparedRequest, ResponseData};
use cpman_core::model::{
    Appearance, Auth, Collection, Folder, HistoryEntry, Item, OAuth2Grant, Request, Workspace,
};
use cpman_core::prepare;
use cpman_core::store::{Store, history_entry};
use cpman_core::tests::TestReport;
use cpman_core::time::now_ms;
use cpman_core::variables::Resolver;

use self::tools::{CodegenDialog, OAuth2Dialog, RunnerDialog, WsPanel};
use cpui::{
    Appearance as UiAppearance, App, Color, IconName, Key, Options, Response, Shortcut, Style,
    Theme, ToastPosition, Tone, Ui,
};

use self::sidebar::Sidebar;

/// A tab's inner request editor page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RequestTab {
    Params,
    Headers,
    Body,
    Auth,
    Tests,
    Details,
}

/// A tab's response page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ResponseTab {
    Body,
    Headers,
    Tests,
    Curl,
}

pub(super) struct ResponseView {
    pub data: ResponseData,
    pub body_raw: String,
    pub body_pretty: String,
    pub curl: String,
    pub unresolved: Vec<String>,
    pub environment: Option<String>,
    pub tests: TestReport,
}

impl ResponseView {
    fn new(sent: SentData) -> Self {
        let body_raw = sent.response.display(false);
        let body_pretty = sent
            .response
            .pretty_json()
            .unwrap_or_else(|| body_raw.clone());
        Self {
            data: sent.response,
            body_raw,
            body_pretty,
            curl: curl::to_curl(&sent.prepared),
            unresolved: sent.unresolved,
            environment: sent.environment,
            tests: sent.tests,
        }
    }

    fn from_history(entry: &HistoryEntry, workspace: &Workspace) -> Self {
        let body_text = entry
            .response
            .body_text
            .clone()
            .unwrap_or_else(|| format!("<{} binary bytes>", entry.response.size));
        let data = ResponseData {
            status: entry.response.status,
            reason: entry.response.reason.clone(),
            http_version: "HTTP/1.1".to_string(),
            headers: entry.response.headers.clone(),
            body: body_text.clone().into_bytes(),
            content_type: entry.response.content_type.clone(),
            elapsed_ms: entry.response.elapsed_ms,
            size: entry.response.size,
            final_url: entry.response.final_url.clone(),
            received_at_ms: entry.response.received_at_ms,
            set_cookies: Vec::new(),
        };
        let prepared = prepare::prepare(workspace, &entry.request, None, None);
        Self {
            body_pretty: data.pretty_json().unwrap_or_else(|| body_text.clone()),
            body_raw: body_text,
            curl: curl::to_curl(&prepared.request),
            unresolved: Vec::new(),
            environment: None,
            tests: TestReport::default(),
            data,
        }
    }
}

pub(super) struct SentData {
    pub response: ResponseData,
    pub prepared: PreparedRequest,
    pub unresolved: Vec<String>,
    pub environment: Option<String>,
    pub tests: TestReport,
}

/// A finished OAuth 2.0 token exchange, delivered to the tab's editor.
pub(super) struct OAuth2Result {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_at_ms: u64,
}

pub(super) struct Tab {
    pub key: String,
    pub request: Request,
    pub saved: Option<Request>,
    pub origin: Option<(String, Option<String>)>,
    pub history_id: Option<String>,
    pub response: Option<ResponseView>,
    pub error: Option<String>,
    pub pending: Option<Receiver<std::result::Result<SentData, String>>>,
    pub started: Option<Instant>,
    pub sub: RequestTab,
    pub resp_tab: ResponseTab,
    pub pretty: bool,
    /// A token exchange running in the background for this editor.
    pub oauth2: Option<Receiver<std::result::Result<OAuth2Result, String>>>,
}

impl Tab {
    fn request(key: String, request: Request, saved: Option<Request>, origin: Option<(String, Option<String>)>) -> Self {
        Self {
            key,
            request,
            saved,
            origin,
            history_id: None,
            response: None,
            error: None,
            pending: None,
            started: None,
            sub: RequestTab::Params,
            resp_tab: ResponseTab::Body,
            pretty: true,
            oauth2: None,
        }
    }

    fn history(entry: &HistoryEntry, workspace: &Workspace) -> Self {
        let mut tab = Self::request(
            format!("history:{}", entry.id),
            entry.request.clone(),
            Some(entry.request.clone()),
            None,
        );
        tab.history_id = Some(entry.id.clone());
        tab.response = Some(ResponseView::from_history(entry, workspace));
        tab
    }

    fn dirty(&self) -> bool {
        self.history_id.is_none() && self.saved.as_ref() != Some(&self.request)
    }

    fn title(&self, lang: Lang) -> String {
        if self.history_id.is_some() {
            let url = self
                .response
                .as_ref()
                .map(|view| view.data.final_url.clone())
                .unwrap_or_else(|| self.request.url.clone());
            let tail = url.rsplit('/').find(|part| !part.is_empty()).unwrap_or(&url);
            return format!("{} {}", self.request.method, tail);
        }
        let name = if self.request.name.trim().is_empty() {
            t(lang, "Untitled Request", "未命名请求")
        } else {
            &self.request.name
        };
        if self.dirty() {
            format!("{name} •")
        } else {
            name.to_string()
        }
    }

    fn sending(&self) -> bool {
        self.pending.is_some()
    }
}

pub(super) enum Action {
    OpenRequest(String),
    OpenHistory(String),
    NewRequest,
    NewFolder,
    NewCollection,
    Send(String),
    Save(String),
    CloseTab(String),
    DeleteSelected,
    DuplicateSelected,
    RenameSelected,
    Import,
    OpenSettings,
    OpenEnvironments,
    OpenAbout,
    OpenAiHelp,
    OpenRunner,
    OpenCodegen(String),
    OpenCookies,
    OpenWebSocket,
    OAuth2Fetch(String),
    OAuth2Authorize(String),
    ImportOpenApi,
    ExportSelected,
    Copy(String, String),
    SetEnvironment(Option<String>),
    FormatJson(String),
    ToggleTheme,
    Quit,
    Reload,
    Select(String),
    ClearHistory,
}

pub(super) struct NameDialog {
    pub kind: NameKind,
    pub value: String,
    pub target: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum NameKind {
    Collection,
    Folder,
    Rename,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ItemKind {
    Collection,
    Folder,
    Request,
    Environment,
}

pub(super) struct DeleteTarget {
    pub id: String,
    pub name: String,
    pub kind: ItemKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum ImportMode {
    #[default]
    Postman,
    Curl,
    OpenApi,
}

pub(super) struct ImportDialog {
    pub mode: ImportMode,
    pub text: String,
}

pub(super) struct ExportDialog {
    pub json: String,
    pub path: String,
}

#[derive(Default)]
pub(super) struct Dialogs {
    pub name: Option<NameDialog>,
    pub delete: Option<DeleteTarget>,
    pub import: Option<ImportDialog>,
    pub export: Option<ExportDialog>,
    pub runner: Option<RunnerDialog>,
    pub codegen: Option<CodegenDialog>,
    pub oauth2: Option<OAuth2Dialog>,
    pub cookies_open: bool,
    pub ws_open: bool,
    pub settings_open: bool,
    pub environments_open: bool,
    pub about_open: bool,
    pub ai_help_open: bool,
    pub env_tab: Option<String>,
}

pub(super) struct State {
    pub tabs: Vec<Tab>,
    pub active: Option<String>,
    pub sidebar: Sidebar,
    pub dialogs: Dialogs,
    pub ws: WsPanel,
    pub notes: Vec<(String, Tone)>,
    pub sidebar_w: f32,
    pub response_h: f32,
    pub synced_at: Option<Instant>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            tabs: Vec::new(),
            active: None,
            sidebar: Sidebar::default(),
            dialogs: Dialogs::default(),
            ws: WsPanel::default(),
            notes: Vec::new(),
            sidebar_w: 268.0,
            response_h: 330.0,
            synced_at: None,
        }
    }
}

pub struct Gui {
    store: Store,
    state: State,
    waker: Option<cpui::Waker>,
    last_check: Instant,
    initialised: bool,
}

impl Gui {
    fn new(store: Store) -> Self {
        Self {
            store,
            state: State::default(),
            waker: None,
            last_check: Instant::now(),
            initialised: false,
        }
    }

    fn lang(&self) -> Lang {
        Lang::current(self.store.workspace.settings.language)
    }

    fn poll(&mut self, ui: &mut Ui<'_>) {
        let lang = self.lang();
        self.waker = Some(ui.waker());
        if self.last_check.elapsed() >= Duration::from_millis(900) {
            self.last_check = Instant::now();
            if self.store.reload_if_changed().unwrap_or(false) {
                self.state.synced_at = Some(Instant::now());
            }
            let _ = self.store.reload_history_if_changed();
        }
        let mut pending = false;
        for tab in &mut self.state.tabs {
            let Some(receiver) = &tab.pending else {
                continue;
            };
            match receiver.try_recv() {
                Ok(Ok(sent)) => {
                    tab.response = Some(ResponseView::new(sent));
                    tab.error = None;
                    tab.pending = None;
                    tab.started = None;
                    tab.resp_tab = ResponseTab::Body;
                }
                Ok(Err(error)) => {
                    tab.error = Some(error);
                    tab.pending = None;
                    tab.started = None;
                }
                Err(TryRecvError::Empty) => pending = true,
                Err(TryRecvError::Disconnected) => {
                    tab.error = Some(t(lang, "the request thread ended unexpectedly", "请求线程意外结束").into());
                    tab.pending = None;
                    tab.started = None;
                }
            }
        }

        // OAuth 2.0 token exchanges started from the request editor.
        let mut token_notes = Vec::new();
        for tab in &mut self.state.tabs {
            let Some(receiver) = &tab.oauth2 else {
                continue;
            };
            match receiver.try_recv() {
                Ok(Ok(result)) => {
                    if let Auth::Oauth2 {
                        access_token,
                        refresh_token,
                        expires_at_ms,
                        ..
                    } = &mut tab.request.auth
                    {
                        *access_token = result.access_token;
                        if let Some(refresh) = result.refresh_token {
                            *refresh_token = refresh;
                        }
                        *expires_at_ms = result.expires_at_ms;
                    }
                    tab.oauth2 = None;
                    token_notes.push((t(lang, "OAuth 2.0 access token received", "已收到 OAuth 2.0 访问令牌").to_string(), Tone::Success));
                }
                Ok(Err(error)) => {
                    tab.oauth2 = None;
                    token_notes.push((format!("OAuth 2.0: {error}"), Tone::Danger));
                }
                Err(TryRecvError::Empty) => pending = true,
                Err(TryRecvError::Disconnected) => {
                    tab.oauth2 = None;
                    token_notes.push((t(lang, "The token thread ended unexpectedly", "令牌线程意外结束").to_string(), Tone::Danger));
                }
            }
        }
        for note in token_notes {
            self.state.notes.push(note);
        }

        // A collection run started from the runner sheet.
        if let Some(dialog) = &mut self.state.dialogs.runner
            && let Some(receiver) = &dialog.pending
        {
            match receiver.try_recv() {
                Ok(Ok(report)) => {
                    dialog.report = Some(report);
                    dialog.error = None;
                    dialog.pending = None;
                }
                Ok(Err(error)) => {
                    dialog.error = Some(error);
                    dialog.pending = None;
                }
                Err(TryRecvError::Empty) => pending = true,
                Err(TryRecvError::Disconnected) => {
                    dialog.error = Some(t(lang, "the run ended unexpectedly", "运行意外结束").into());
                    dialog.pending = None;
                }
            }
        }

        // A token exchange started from the OAuth 2.0 dialog.
        if let Some(dialog) = &mut self.state.dialogs.oauth2
            && let Some(receiver) = &dialog.pending
        {
            match receiver.try_recv() {
                Ok(Ok(token)) => {
                    dialog.pending = None;
                    dialog.error = None;
                    if let Some(tab) = self.state.tabs.iter_mut().find(|tab| tab.key == dialog.key)
                        && let Auth::Oauth2 {
                            access_token,
                            refresh_token,
                            expires_at_ms,
                            ..
                        } = &mut tab.request.auth
                    {
                        *access_token = token.access_token;
                        if let Some(refresh) = token.refresh_token {
                            *refresh_token = refresh;
                        }
                        *expires_at_ms = token.expires_at_ms;
                    }
                    dialog.code.clear();
                    self.state.notes.push((t(lang, "OAuth 2.0 access token received", "已收到 OAuth 2.0 访问令牌").to_string(), Tone::Success));
                }
                Ok(Err(error)) => {
                    dialog.pending = None;
                    dialog.error = Some(error);
                }
                Err(TryRecvError::Empty) => pending = true,
                Err(TryRecvError::Disconnected) => {
                    dialog.pending = None;
                    dialog.error = Some(t(lang, "the token thread ended unexpectedly", "令牌线程意外结束").into());
                }
            }
        }

        // WebSocket log lines produced by the connection thread.
        let mut events = Vec::new();
        if let Some(receiver) = &self.state.ws.incoming {
            while let Ok(event) = receiver.try_recv() {
                events.push(event);
            }
        }
        for event in events {
            use tools::WsEvent;
            match event {
                WsEvent::Opened => {
                    self.state.ws.status = "connected".to_string();
                    self.state.ws.connected = true;
                    self.state.ws.log.push(t(lang, "-- connected --", "-- 已连接 --").to_string());
                }
                WsEvent::Message(message) => {
                    let line = match message.text {
                        Some(text) => format!("← {text}"),
                        None => format!("← <{} bytes>", message.bytes),
                    };
                    self.state.ws.log.push(line);
                }
                WsEvent::Sent(text) => {
                    self.state.ws.log.push(format!("→ {text}"));
                }
                WsEvent::Error(error) => {
                    self.state.ws.status = format!("closed: {error}");
                    self.state.ws.log.push(format!("-- {error} --"));
                }
                WsEvent::Closed => {
                    self.state.ws.status = "closed".to_string();
                    self.state.ws.connected = false;
                    self.state.ws.log.push(t(lang, "-- closed --", "-- 已关闭 --").to_string());
                }
            }
            if self.state.ws.log.len() > 500 {
                let drop = self.state.ws.log.len() - 500;
                self.state.ws.log.drain(0..drop);
            }
        }

        ui.request_repaint_after(if pending {
            Duration::from_millis(80)
        } else {
            Duration::from_secs(1)
        });
        if let Some(active) = self.state.active.clone()
            && !self.state.tabs.iter().any(|tab| tab.key == active)
        {
            self.state.active = self.state.tabs.first().map(|tab| tab.key.clone());
        }
        if self.state.active.is_none() && !self.state.tabs.is_empty() {
            self.state.active = Some(self.state.tabs[0].key.clone());
        }
    }

    fn render(&mut self, ui: &mut Ui<'_>) -> Vec<Action> {
        let mut actions = Vec::new();
        let appearance = self.store.workspace.settings.appearance;
        ui.set_appearance(match appearance {
            Appearance::System => UiAppearance::System,
            Appearance::Light => UiAppearance::Light,
            Appearance::Dark => UiAppearance::Dark,
        });
        ui.set_toast_position(ToastPosition::BottomRight);

        let theme = ui.theme();
        let lang = Lang::current(self.store.workspace.settings.language);
        ui.set_title(t(lang, "CPMan — API Client", "CPMan — API 客户端"));
        let State {
            tabs,
            active,
            sidebar,
            dialogs: _,
            ws: _,
            notes: _,
            sidebar_w,
            response_h,
            synced_at: _,
        } = &mut self.state;

        ui.container(Style::column().w_fill().h_fill().bg(theme.background))
        .children(|ui| {
            top_bar(ui, &theme, &self.store.workspace, &mut actions, lang);
            let mut width = *sidebar_w;
            ui.resizable(&mut width)
                .min(200.0)
                .max(440.0)
                .first(|ui| {
                    ui.container(
                        Style::column()
                            .w_fill()
                            .h_fill()
                            .bg(theme.background)
                            .border(1, theme.border),
                    )
                    .children(|ui| sidebar::render(ui, &self.store, sidebar, &mut actions, lang));
                })
                .second(|ui| {
                    ui.column().w_fill().h_fill().children(|ui| {
                        tab_bar(ui, &theme, tabs, active, &mut actions, lang);
                        let Some(key) = active.clone() else {
                            empty_main(ui, &theme, &mut actions, lang);
                            return;
                        };
                        let Some(index) = tabs.iter().position(|tab| tab.key == key) else {
                            empty_main(ui, &theme, &mut actions, lang);
                            return;
                        };
                        let mut tab = tabs.remove(index);
                        ui.column().w_fill().h_fill().children(|ui| {
                            let mut height = *response_h;
                            ui.resizable(&mut height)
                                .vertical()
                                .size_second()
                                .min(140.0)
                                .min_rest(200.0)
                                .first(|ui| request::render(ui, &mut tab, &self.store.workspace, &mut actions, lang))
                                .second(|ui| response::render(ui, &theme, &mut tab, &mut actions, lang));
                            *response_h = height;
                        });
                        tabs.insert(index, tab);
                    });
                });
            *sidebar_w = width;

            status_bar(ui, &theme, &self.store, &mut actions, lang);
        });

        // Dialogs are drawn last, over everything.
        dialogs::render(ui, self, &mut actions, lang);
        actions
    }

    fn apply(&mut self, actions: Vec<Action>, ui: &mut Ui<'_>) {
        let lang = self.lang();
        for action in actions {
            match action {
                Action::OpenRequest(id) => self.open_request(&id),
                Action::OpenHistory(id) => self.open_history(&id),
                Action::NewRequest => self.new_request(ui),
                Action::NewFolder => self.name_dialog(NameKind::Folder, "", None),
                Action::NewCollection => self.name_dialog(NameKind::Collection, "", None),
                Action::Send(key) => self.send_tab(&key),
                Action::Save(key) => {
                    if let Err(error) = self.save_tab(&key) {
                        self.note(pick(lang, format!("Could not save: {error}"), format!("无法保存：{error}")), Tone::Danger);
                    }
                }
                Action::CloseTab(key) => self.close_tab(&key),
                Action::DeleteSelected => self.delete_selected(),
                Action::DuplicateSelected => self.duplicate_selected(),
                Action::RenameSelected => self.rename_selected(),
                Action::Import => {
                    self.state.dialogs.import = Some(ImportDialog {
                        mode: ImportMode::default(),
                        text: String::new(),
                    });
                }
                Action::OpenSettings => self.state.dialogs.settings_open = true,
                Action::OpenEnvironments => {
                    self.state.dialogs.environments_open = true;
                    if self.state.dialogs.env_tab.is_none() {
                        self.state.dialogs.env_tab = self
                            .store
                            .workspace
                            .environments
                            .first()
                            .map(|environment| environment.id.clone());
                    }
                }
                Action::OpenAbout => self.state.dialogs.about_open = true,
                Action::OpenAiHelp => self.state.dialogs.ai_help_open = true,
                Action::ImportOpenApi => {
                    self.state.dialogs.import = Some(ImportDialog {
                        mode: ImportMode::OpenApi,
                        text: String::new(),
                    });
                }
                Action::OpenRunner => {
                    self.state.dialogs.runner = Some(RunnerDialog::new(&self.store.workspace));
                }
                Action::OpenCodegen(key) => self.open_codegen(&key),
                Action::OpenCookies => self.state.dialogs.cookies_open = true,
                Action::OpenWebSocket => self.state.dialogs.ws_open = true,
                Action::OAuth2Fetch(key) => self.oauth2_fetch(&key),
                Action::OAuth2Authorize(key) => self.oauth2_authorize(&key),
                Action::ExportSelected => self.export_selected(),
                Action::Copy(text, what) => {
                    ui.copy_text(&text);
                    self.note(pick(lang, format!("{what} copied"), format!("{what}已复制")), Tone::Success);
                }
                Action::SetEnvironment(id) => {
                    self.store.workspace.active_environment = id;
                    if let Err(error) = self.store.save_workspace() {
                        self.note(format!("{error}"), Tone::Danger);
                    }
                }
                Action::FormatJson(key) => self.format_json(&key),
                Action::ToggleTheme => {
                    let next = match self.store.workspace.settings.appearance {
                        Appearance::Light => Appearance::Dark,
                        _ => Appearance::Light,
                    };
                    self.store.workspace.settings.appearance = next;
                    let _ = self.store.save_workspace();
                }
                Action::Quit => ui.quit(),
                Action::Reload => match self.store.reload_if_changed() {
                    Ok(changed) => {
                        self.state.synced_at = Some(Instant::now());
                        if changed {
                            self.note(t(lang, "Reloaded the workspace", "工作区已重新加载").to_string(), Tone::Neutral);
                        }
                    }
                    Err(error) => self.note(format!("{error}"), Tone::Danger),
                },
                Action::Select(id) => self.state.sidebar.selected = Some(id),
                Action::ClearHistory => match self.store.clear_history() {
                    Ok(()) => self.note(t(lang, "History cleared", "历史已清空"), Tone::Success),
                    Err(error) => self.note(format!("{error}"), Tone::Danger),
                },
            }
        }
    }

    fn note(&mut self, text: impl Into<String>, tone: Tone) {
        self.state.notes.push((text.into(), tone));
    }

    fn open_request(&mut self, id: &str) {
        let lang = self.lang();
        if self.state.tabs.iter().any(|tab| tab.key == id) {
            self.state.active = Some(id.to_string());
            return;
        }
        let Some((collection, request, location)) = self.store.workspace.find_request(id) else {
            self.note(t(lang, "That request no longer exists", "该请求已不存在"), Tone::Warning);
            return;
        };
        let origin = Some((collection.id.clone(), location.folder_ids.last().cloned()));
        let tab = Tab::request(id.to_string(), request.clone(), Some(request.clone()), origin);
        self.state.active = Some(id.to_string());
        self.state.tabs.push(tab);
    }

    fn open_history(&mut self, id: &str) {
        let lang = self.lang();
        let key = format!("history:{id}");
        if self.state.tabs.iter().any(|tab| tab.key == key) {
            self.state.active = Some(key);
            return;
        }
        let Some(entry) = self.store.history.iter().find(|entry| entry.id == id) else {
            self.note(t(lang, "That history entry is gone", "该历史记录已不存在"), Tone::Warning);
            return;
        };
        let tab = Tab::history(entry, &self.store.workspace);
        self.state.active = Some(key);
        self.state.tabs.push(tab);
    }

    fn new_request(&mut self, _ui: &mut Ui<'_>) {
        let lang = self.lang();
        let target = target_for_request(&self.store.workspace, self.state.sidebar.selected.as_deref());
        let Some((collection_id, folder_id)) = target else {
            self.note(t(lang, "Create a collection first", "请先创建集合"), Tone::Warning);
            return;
        };
        let mut request = Request::default();
        request.name = t(lang, "Untitled Request", "未命名请求").into();
        request.url = "https://".into();
        let tab = Tab::request(
            request.id.clone(),
            request,
            None,
            Some((collection_id, folder_id)),
        );
        self.state.active = Some(tab.key.clone());
        self.state.tabs.push(tab);
    }

    fn close_tab(&mut self, key: &str) {
        if let Some(index) = self.state.tabs.iter().position(|tab| tab.key == key) {
            self.state.tabs.remove(index);
            if self.state.active.as_deref() == Some(key) {
                self.state.active = self
                    .state
                    .tabs
                    .get(index.saturating_sub(1))
                    .or_else(|| self.state.tabs.first())
                    .map(|tab| tab.key.clone());
            }
        }
    }

    fn save_tab(&mut self, key: &str) -> Result<()> {
        let lang = self.lang();
        let (request, origin, is_history) = {
            let tab = self
                .state
                .tabs
                .iter()
                .find(|tab| tab.key == key)
                .ok_or_else(|| anyhow!("no such tab"))?;
            (tab.request.clone(), tab.origin.clone(), tab.history_id.is_some())
        };
        if is_history {
            return Ok(());
        }
        let _ = self.store.reload_if_changed();
        if self.store.workspace.request(&request.id).is_some() {
            if let Some(stored) = self.store.workspace.request_mut(&request.id) {
                *stored = request.clone();
            }
        } else {
            let (collection_id, folder_id) = origin
                .or_else(|| target_for_request(&self.store.workspace, self.state.sidebar.selected.as_deref()))
                .ok_or_else(|| anyhow!("no collection to save into"))?;
            if !self
                .store
                .workspace
                .insert_request(&collection_id, folder_id.as_deref(), request.clone())
            {
                return Err(anyhow!("the destination folder no longer exists"));
            }
        }
        self.store.save_workspace()?;
        if let Some(tab) = self.state.tabs.iter_mut().find(|tab| tab.key == key) {
            tab.saved = Some(request);
            tab.origin = self.store.workspace.request_location(&tab.request.id).map(|location| {
                (
                    location.collection_id.clone(),
                    location.folder_ids.last().cloned(),
                )
            });
        }
        self.note(t(lang, "Saved", "已保存"), Tone::Success);
        Ok(())
    }

    fn send_tab(&mut self, key: &str) {
        let lang = self.lang();
        let workspace = self.store.workspace.clone();
        let home = self.store.home.clone();
        let waker = self.waker.clone();
        let Some(tab) = self.state.tabs.iter_mut().find(|tab| tab.key == key) else {
            return;
        };
        if tab.pending.is_some() {
            return;
        }
        if tab.request.url.trim().is_empty() {
            tab.error = Some(t(lang, "The request has no URL", "请求没有 URL").into());
            return;
        }
        let request = tab.request.clone();
        let collection = tab
            .origin
            .as_ref()
            .and_then(|(collection_id, _)| workspace.collection(collection_id).cloned());
        let environment = workspace.active_environment().cloned();
        let (sender, receiver) = std::sync::mpsc::channel();
        tab.pending = Some(receiver);
        tab.error = None;
        tab.started = Some(Instant::now());
        std::thread::spawn(move || {
            let result = (|| -> Result<SentData, String> {
                let prepared =
                    prepare::prepare(&workspace, &request, environment.as_ref(), collection.as_ref());
                let mut store = Store::open(Some(home)).ok();
                let response = match store.as_mut() {
                    Some(store) => {
                        cpman_core::http::send_with_jar(&prepared.request, Some(&mut store.cookies))
                    }
                    None => cpman_core::http::send(&prepared.request),
                }
                .map_err(|error| format!("{error}"))?;
                let tests = cpman_core::tests::evaluate(&request.tests, &response);
                if let Some(store) = store.as_mut() {
                    let _ = store.save_cookies();
                    let _ = store.reload_history();
                    let entry = history_entry(&request, &response.final_url, &response, now_ms());
                    store.record_history(entry);
                }
                Ok(SentData {
                    unresolved: prepared.unresolved.clone(),
                    prepared: prepared.request,
                    response,
                    environment: environment.map(|environment| environment.name),
                    tests,
                })
            })();
            let _ = sender.send(result);
            if let Some(waker) = waker {
                waker.wake();
            }
        });
    }

    fn format_json(&mut self, key: &str) {
        let lang = self.lang();
        let Some(tab) = self.state.tabs.iter_mut().find(|tab| tab.key == key) else {
            return;
        };
        let text = tab.request.body.text.trim();
        if text.is_empty() {
            self.note(t(lang, "The body is empty", "正文为空"), Tone::Warning);
            return;
        }
        match serde_json::from_str::<serde_json::Value>(text) {
            Ok(value) => {
                tab.request.body.text = serde_json::to_string_pretty(&value).unwrap_or_default();
                self.note(t(lang, "Formatted JSON", "JSON 已格式化"), Tone::Success);
            }
            Err(error) => self.note(pick(lang, format!("Invalid JSON: {error}"), format!("JSON 无效：{error}")), Tone::Danger),
        }
    }

    fn name_dialog(&mut self, kind: NameKind, value: &str, target: Option<String>) {
        self.state.dialogs.name = Some(NameDialog {
            kind,
            value: value.to_string(),
            target,
        });
    }

    fn rename_selected(&mut self) {
        let Some(id) = self.state.sidebar.selected.clone() else {
            return;
        };
        let name = if let Some((_, request, _)) = self.store.workspace.find_request(&id) {
            request.name.clone()
        } else if let Some(collection) = self.store.workspace.collection(&id) {
            collection.name.clone()
        } else if let Some((collection_id, _)) = self.store.workspace.folder_parent(&id) {
            find_folder_name(&self.store.workspace, &collection_id, &id).unwrap_or_default()
        } else {
            return;
        };
        self.name_dialog(NameKind::Rename, &name, Some(id));
    }

    fn delete_selected(&mut self) {
        let Some(id) = self.state.sidebar.selected.clone() else {
            return;
        };
        let (name, kind) = if let Some(collection) = self.store.workspace.collection(&id) {
            (collection.name.clone(), ItemKind::Collection)
        } else if let Some((_, request, _)) = self.store.workspace.find_request(&id) {
            (request.name.clone(), ItemKind::Request)
        } else if let Some((collection_id, _)) = self.store.workspace.folder_parent(&id) {
            (
                find_folder_name(&self.store.workspace, &collection_id, &id).unwrap_or_default(),
                ItemKind::Folder,
            )
        } else {
            return;
        };
        self.state.dialogs.delete = Some(DeleteTarget { id, name, kind });
    }

    fn duplicate_selected(&mut self) {
        let lang = self.lang();
        let Some(id) = self.state.sidebar.selected.clone() else {
            return;
        };
        let Some((collection, request, location)) = self.store.workspace.find_request(&id) else {
            self.note(t(lang, "Only requests can be duplicated", "只能复制请求"), Tone::Warning);
            return;
        };
        let mut copy = request.clone();
        copy.id = cpman_core::model::new_id();
        copy.name = pick(lang, format!("{} copy", request.name), format!("{} 副本", request.name));
        let folder_id = location.folder_ids.last().cloned();
        let collection_id = collection.id.clone();
        if self
            .store
            .workspace
            .insert_request(&collection_id, folder_id.as_deref(), copy.clone())
        {
            let _ = self.store.save_workspace();
            self.state.sidebar.selected = Some(copy.id.clone());
            self.open_request(&copy.id);
            self.note(t(lang, "Duplicated", "已复制"), Tone::Success);
        }
    }

    fn export_selected(&mut self) {
        let lang = self.lang();
        let Some(id) = self.state.sidebar.selected.clone() else {
            self.note(t(lang, "Select a collection first", "请先选择集合"), Tone::Warning);
            return;
        };
        let workspace = &self.store.workspace;
        let collection = if let Some(collection) = workspace.collection(&id) {
            Some(collection.clone())
        } else if let Some((collection, _, _)) = workspace.find_request(&id) {
            Some(collection.clone())
        } else if let Some((collection_id, _)) = workspace.folder_parent(&id) {
            workspace.collection(&collection_id).cloned()
        } else {
            None
        };
        let Some(collection) = collection else {
            self.note(t(lang, "Select a collection to export", "请选择要导出的集合"), Tone::Warning);
            return;
        };
        let json = serde_json::to_string_pretty(&cpman_core::postman::export_collection(&collection))
            .unwrap_or_default();
        self.state.dialogs.export = Some(ExportDialog {
            json,
            path: format!(
                "{}.postman.json",
                sanitize(&collection.name)
            ),
        });
    }

    fn confirm_name(&mut self) {
        let lang = self.lang();
        let Some(dialog) = self.state.dialogs.name.take() else {
            return;
        };
        let name = dialog.value.trim().to_string();
        if name.is_empty() {
            self.note(t(lang, "A name is required", "需要填写名称"), Tone::Warning);
            return;
        }
        match dialog.kind {
            NameKind::Collection => {
                let collection = Collection::new(name);
                let id = collection.id.clone();
                self.store.workspace.collections.push(collection);
                self.state.sidebar.selected = Some(id);
                self.note(t(lang, "Collection created", "集合已创建"), Tone::Success);
            }
            NameKind::Folder => {
                let target = folder_target(
                    &self.store.workspace,
                    self.state.sidebar.selected.as_deref(),
                );
                let Some((collection_id, parent)) = target else {
                    self.note(t(lang, "Create a collection first", "请先创建集合"), Tone::Warning);
                    return;
                };
                let folder = Folder::new(name);
                if !self
                    .store
                    .workspace
                    .insert_folder(&collection_id, parent.as_deref(), folder)
                {
                    self.note(t(lang, "The parent folder no longer exists", "上级文件夹已不存在"), Tone::Danger);
                    return;
                }
                if let Some(parent) = parent {
                    self.state.sidebar.expanded.insert(parent);
                } else {
                    self.state.sidebar.expanded.insert(collection_id);
                }
                self.note(t(lang, "Folder created", "文件夹已创建"), Tone::Success);
            }
            NameKind::Rename => {
                let Some(id) = dialog.target else {
                    return;
                };
                let renamed = rename_item(&mut self.store.workspace, &id, &name);
                if !renamed {
                    self.note(t(lang, "That item no longer exists", "该项目已不存在"), Tone::Warning);
                    return;
                }
                if let Some(tab) = self
                    .state
                    .tabs
                    .iter_mut()
                    .find(|tab| tab.key == id && tab.history_id.is_none())
                {
                    tab.request.name = name;
                    tab.saved = Some(tab.request.clone());
                }
                self.note(t(lang, "Renamed", "已重命名"), Tone::Success);
            }
        }
        if let Err(error) = self.store.save_workspace() {
            self.note(format!("{error}"), Tone::Danger);
        }
    }

    fn confirm_delete(&mut self) {
        let lang = self.lang();
        let Some(target) = self.state.dialogs.delete.take() else {
            return;
        };
        match target.kind {
            ItemKind::Collection => {
                self.store
                    .workspace
                    .collections
                    .retain(|collection| collection.id != target.id);
            }
            ItemKind::Environment => {
                self.store
                    .workspace
                    .environments
                    .retain(|environment| environment.id != target.id);
                if self.store.workspace.active_environment.as_deref() == Some(target.id.as_str()) {
                    self.store.workspace.active_environment = None;
                }
                if self.state.dialogs.env_tab.as_deref() == Some(target.id.as_str()) {
                    self.state.dialogs.env_tab = self
                        .store
                        .workspace
                        .environments
                        .first()
                        .map(|environment| environment.id.clone());
                }
            }
            ItemKind::Folder | ItemKind::Request => {
                self.store.workspace.remove_item(&target.id);
            }
        }
        if self.state.sidebar.selected.as_deref() == Some(target.id.as_str()) {
            self.state.sidebar.selected = None;
        }
        // Open tabs whose stored request disappeared with the item.
        let workspace = &self.store.workspace;
        self.state
            .tabs
            .retain(|tab| tab.history_id.is_some() || workspace.request(&tab.request.id).is_some());
        if let Err(error) = self.store.save_workspace() {
            self.note(format!("{error}"), Tone::Danger);
        } else {
            self.note(pick(lang, format!("Deleted “{}”", target.name), format!("已删除“{}”", target.name)), Tone::Success);
        }
    }

    fn import_postman(&mut self, text: &str) -> Result<String> {
        let lang = self.lang();
        let imported = cpman_core::postman::import(text, None)
            .map_err(|error| anyhow!("{error}"))?;
        if imported.collections.is_empty() && imported.environments.is_empty() {
            return Err(anyhow!(t(
                lang,
                "no Postman collection or environment was found in that JSON",
                "在那个 JSON 中找不到 Postman 集合或环境"
            )));
        }
        let mut collections = 0;
        let mut requests = 0;
        let mut first_id = None;
        for collection in imported.collections {
            requests += collection_count(&collection);
            first_id.get_or_insert_with(|| collection.id.clone());
            self.store.workspace.collections.push(collection);
            collections += 1;
        }
        let mut environments = 0;
        for environment in imported.environments {
            self.store.workspace.environments.push(environment);
            environments += 1;
        }
        self.store.save_workspace()?;
        if let Some(id) = first_id {
            self.state.sidebar.selected = Some(id);
        }
        Ok(pick(
            lang,
            format!("Imported {collections} collection(s) with {requests} request(s), {environments} environment(s)"),
            format!("已导入 {collections} 个集合、{requests} 个请求、{environments} 个环境"),
        ))
    }

    fn import_curl(&mut self, text: &str) -> Result<String> {
        let lang = self.lang();
        let mut request = curl::parse(text).map_err(|error| anyhow!("{error}"))?;
        let target = target_for_request(
            &self.store.workspace,
            self.state.sidebar.selected.as_deref(),
        )
        .ok_or_else(|| anyhow!(t(lang, "create a collection first", "请先创建集合")))?;
        if request.name.trim().is_empty() {
            request.name = t(lang, "Imported request", "导入的请求").to_string();
        }
        let id = request.id.clone();
        if !self
            .store
            .workspace
            .insert_request(&target.0, target.1.as_deref(), request)
        {
            return Err(anyhow!(t(lang, "the destination folder no longer exists", "目标文件夹已不存在")));
        }
        self.store.save_workspace()?;
        self.open_request(&id);
        Ok(t(lang, "Imported the cURL command as a request", "已将 cURL 命令导入为请求").to_string())
    }

    fn import_openapi(&mut self, text: &str) -> Result<String> {
        let lang = self.lang();
        let imported = cpman_core::openapi::import(text, None).map_err(|error| anyhow!("{error}"))?;
        let requests = collection_count(&imported.collection);
        let warnings = imported.warnings.len();
        let id = imported.collection.id.clone();
        let name = imported.collection.name.clone();
        self.store.workspace.collections.push(imported.collection);
        self.store.save_workspace()?;
        self.state.sidebar.selected = Some(id.clone());
        self.state.sidebar.expanded.insert(id);
        let suffix = if warnings > 0 {
            pick(
                lang,
                format!(" with {warnings} warning(s)"),
                format!("，{warnings} 条警告"),
            )
        } else {
            String::new()
        };
        Ok(pick(
            lang,
            format!("Imported “{name}” · {requests} request(s){suffix}"),
            format!("已导入“{name}” · {requests} 个请求{suffix}"),
        ))
    }

    fn open_codegen(&mut self, key: &str) {
        let Some(tab) = self.state.tabs.iter().find(|tab| tab.key == key) else {
            return;
        };
        let collection = tab
            .origin
            .as_ref()
            .and_then(|(collection_id, _)| self.store.workspace.collection(collection_id));
        let prepared = prepare::prepare(
            &self.store.workspace,
            &tab.request,
            self.store.workspace.active_environment(),
            collection,
        );
        let request_name = tab.request.name.clone();
        self.state.dialogs.codegen = Some(CodegenDialog::new(prepared.request, request_name));
    }

    /// The tab's OAuth 2.0 auth with its variables resolved against the active environment,
    /// collection and globals.
    fn resolved_oauth2(&self, key: &str) -> Result<Auth, String> {
        let lang = self.lang();
        let tab = self
            .state
            .tabs
            .iter()
            .find(|tab| tab.key == key)
            .ok_or_else(|| t(lang, "that request is no longer open", "该请求已不再打开").to_string())?;
        if !matches!(tab.request.auth, Auth::Oauth2 { .. }) {
            return Err(t(lang, "the request does not use OAuth 2.0 auth", "该请求未使用 OAuth 2.0 认证").to_string());
        }
        let collection_variables = tab
            .origin
            .as_ref()
            .and_then(|(collection_id, _)| self.store.workspace.collection(collection_id))
            .map(|collection| collection.variables.clone());
        let environment_variables = self
            .store
            .workspace
            .active_environment()
            .map(|environment| environment.variables.clone());
        let resolver = Resolver::new(
            environment_variables.as_deref(),
            collection_variables.as_deref(),
            &self.store.workspace.globals,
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
        } = &tab.request.auth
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

    fn oauth2_fetch(&mut self, key: &str) {
        let lang = self.lang();
        let resolved = match self.resolved_oauth2(key) {
            Ok(auth) => auth,
            Err(error) => {
                self.note(error, Tone::Danger);
                return;
            }
        };
        let Auth::Oauth2 {
            grant_type,
            token_url,
            client_id,
            client_secret,
            scope,
            redirect_uri,
            client_auth,
            username,
            password,
            refresh_token,
            ..
        } = resolved
        else {
            return;
        };
        if matches!(grant_type, OAuth2Grant::AuthorizationCode) {
            self.note(
                t(
                    lang,
                    "Use “Authorize in browser” for the authorization-code grant",
                    "授权码模式请使用“在浏览器中授权”",
                ),
                Tone::Warning,
            );
            return;
        }
        let request = cpman_core::auth_extra::TokenRequest {
            token_url,
            grant: grant_type,
            client_id,
            client_secret,
            client_auth,
            scope,
            username,
            password,
            refresh_token,
            redirect_uri,
            ..Default::default()
        };
        let (sender, receiver) = std::sync::mpsc::channel();
        let waker = self.waker.clone();
        std::thread::spawn(move || {
            let result = cpman_core::auth_extra::fetch_token(&request, Duration::from_secs(30))
                .map(|token| {
                    let expires_at_ms = token.expires_at_ms();
                    OAuth2Result {
                        access_token: token.access_token,
                        refresh_token: token.refresh_token,
                        expires_at_ms,
                    }
                })
                .map_err(|error| error.to_string());
            let _ = sender.send(result);
            if let Some(waker) = waker {
                waker.wake();
            }
        });
        if let Some(tab) = self.state.tabs.iter_mut().find(|tab| tab.key == key) {
            tab.oauth2 = Some(receiver);
        }
        self.note(t(lang, "Requesting an OAuth 2.0 token…", "正在请求 OAuth 2.0 令牌…"), Tone::Neutral);
    }

    fn oauth2_authorize(&mut self, key: &str) {
        let lang = self.lang();
        let resolved = match self.resolved_oauth2(key) {
            Ok(auth) => auth,
            Err(error) => {
                self.note(error, Tone::Danger);
                return;
            }
        };
        let Auth::Oauth2 {
            auth_url,
            client_id,
            redirect_uri,
            scope,
            ..
        } = resolved
        else {
            return;
        };
        if auth_url.trim().is_empty() {
            self.note(t(lang, "The OAuth 2.0 auth has no authorization URL", "OAuth 2.0 认证缺少授权 URL"), Tone::Warning);
            return;
        }
        let verifier = cpman_core::auth_extra::pkce_verifier();
        let challenge = cpman_core::auth_extra::pkce_challenge(&verifier);
        let state = verifier[..16].to_string();
        let url = match cpman_core::auth_extra::authorization_url(
            &auth_url,
            &client_id,
            &redirect_uri,
            &scope,
            &state,
            Some(&challenge),
        ) {
            Ok(url) => url,
            Err(error) => {
                self.note(format!("OAuth 2.0: {error}"), Tone::Danger);
                return;
            }
        };
        if let Err(error) = cpman_core::auth_extra::open_browser(&url) {
            self.note(
                pick(
                    lang,
                    format!("Could not open the browser ({error}); copy the URL from the dialog"),
                    format!("无法打开浏览器（{error}）；请从对话框复制 URL"),
                ),
                Tone::Warning,
            );
        }
        self.state.dialogs.oauth2 = Some(OAuth2Dialog {
            key: key.to_string(),
            url,
            code: String::new(),
            verifier,
            error: None,
            pending: None,
        });
    }

    fn oauth2_exchange(&mut self, key: &str, code: &str, verifier: &str) {
        let resolved = match self.resolved_oauth2(key) {
            Ok(auth) => auth,
            Err(error) => {
                if let Some(dialog) = &mut self.state.dialogs.oauth2 {
                    dialog.error = Some(error);
                }
                return;
            }
        };
        let Auth::Oauth2 {
            token_url,
            client_id,
            client_secret,
            redirect_uri,
            client_auth,
            ..
        } = resolved
        else {
            return;
        };
        let request = cpman_core::auth_extra::TokenRequest {
            token_url,
            grant: OAuth2Grant::AuthorizationCode,
            client_id,
            client_secret,
            client_auth,
            code: code.to_string(),
            redirect_uri,
            code_verifier: verifier.to_string(),
            ..Default::default()
        };
        let (sender, receiver) = std::sync::mpsc::channel();
        let waker = self.waker.clone();
        std::thread::spawn(move || {
            let result = cpman_core::auth_extra::fetch_token(&request, Duration::from_secs(30))
                .map(|token| {
                    let expires_at_ms = token.expires_at_ms();
                    OAuth2Result {
                        access_token: token.access_token,
                        refresh_token: token.refresh_token,
                        expires_at_ms,
                    }
                })
                .map_err(|error| error.to_string());
            let _ = sender.send(result);
            if let Some(waker) = waker {
                waker.wake();
            }
        });
        if let Some(dialog) = &mut self.state.dialogs.oauth2 {
            dialog.pending = Some(receiver);
            dialog.error = None;
        } else if let Some(tab) = self.state.tabs.iter_mut().find(|tab| tab.key == key) {
            tab.oauth2 = Some(receiver);
        }
    }
}

fn folder_target(workspace: &Workspace, selected: Option<&str>) -> Option<(String, Option<String>)> {
    match selected_target(workspace, selected) {
        Some(Target::Collection(id)) => Some((id, None)),
        Some(Target::Folder { id, collection_id }) => Some((collection_id, Some(id))),
        Some(Target::Request { collection_id, folder_id }) => Some((collection_id, folder_id)),
        None => workspace
            .collections
            .first()
            .map(|collection| (collection.id.clone(), None)),
    }
}

fn rename_item(workspace: &mut Workspace, id: &str, name: &str) -> bool {
    if let Some(collection) = workspace
        .collections
        .iter_mut()
        .find(|collection| collection.id == id)
    {
        collection.name = name.to_string();
        return true;
    }
    if let Some(request) = workspace.request_mut(id) {
        request.name = name.to_string();
        return true;
    }
    fn walk(items: &mut [Item], id: &str, name: &str) -> bool {
        for item in items {
            if let Item::Folder(folder) = item {
                if folder.id == id {
                    folder.name = name.to_string();
                    return true;
                }
                if walk(&mut folder.items, id, name) {
                    return true;
                }
            }
        }
        false
    }
    for collection in &mut workspace.collections {
        if walk(&mut collection.items, id, name) {
            return true;
        }
    }
    false
}

fn collection_count(collection: &Collection) -> usize {
    fn walk(items: &[Item]) -> usize {
        items
            .iter()
            .map(|item| match item {
                Item::Request(_) => 1,
                Item::Folder(folder) => walk(&folder.items),
            })
            .sum()
    }
    walk(&collection.items)
}

impl App for Gui {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.poll(ui);
        if !self.initialised {
            self.initialised = true;
            for collection in &self.store.workspace.collections {
                self.state.sidebar.expanded.insert(collection.id.clone());
            }
            if let Some(id) = self
                .store
                .workspace
                .all_requests()
                .first()
                .map(|flat| flat.request.id.clone())
            {
                self.state.sidebar.selected = Some(id.clone());
                self.open_request(&id);
            }
        }
        let actions = self.render(ui);
        // Shortcuts, after the interface so a focused input does not lose the key first.
        let mut extra = Vec::new();
        if !any_dialog_open(&self.state.dialogs) {
            if ui.shortcut_pressed(Shortcut::command(Key::Enter))
                && let Some(active) = self.state.active.clone()
            {
                extra.push(Action::Send(active));
            }
            if ui.shortcut_pressed(Shortcut::command('s'))
                && let Some(active) = self.state.active.clone()
            {
                extra.push(Action::Save(active));
            }
            if ui.shortcut_pressed(Shortcut::command('n')) {
                extra.push(Action::NewRequest);
            }
            if ui.shortcut_pressed(Shortcut::command(',')) {
                extra.push(Action::OpenSettings);
            }
        }
        self.apply(actions, ui);
        self.apply(extra, ui);

        for (text, tone) in std::mem::take(&mut self.state.notes) {
            ui.toast(text).tone(tone);
        }
    }
}

fn any_dialog_open(dialogs: &Dialogs) -> bool {
    dialogs.name.is_some()
        || dialogs.delete.is_some()
        || dialogs.import.is_some()
        || dialogs.export.is_some()
        || dialogs.runner.is_some()
        || dialogs.codegen.is_some()
        || dialogs.oauth2.is_some()
        || dialogs.cookies_open
        || dialogs.ws_open
        || dialogs.settings_open
        || dialogs.environments_open
        || dialogs.about_open
        || dialogs.ai_help_open
}

fn top_bar(
    ui: &mut Ui<'_>,
    theme: &Theme,
    workspace: &Workspace,
    actions: &mut Vec<Action>,
    lang: Lang,
) {
    ui.container(
        Style::row()
            .w_fill()
            .h(52.0)
            .px(14.0)
            .gap(8.0)
            .items_center()
            .bg(theme.surface)
            .border(1, theme.border),
    )
    .children(|ui| {
        ui.row().gap(6).items_center().children(|ui| {
            ui.icon(IconName::Zap).size(18).text_color(theme.accent);
            ui.text("CPMan").font_semibold().text_size(15);
            ui.text(format_args!("v{}", cpman_core::VERSION))
                .text_sm()
                .text_color(theme.muted_foreground);
        });
        ui.separator();
        let file = ui.button(t(lang, "File", "文件")).ghost().small().response();
        ui.dropdown_menu(&file).children(|ui| {
            if ui
                .menu_item(t(lang, "New Request", "新建请求"))
                .shortcut(Shortcut::command('n'))
                .clicked()
            {
                actions.push(Action::NewRequest);
            }
            if ui.menu_item(t(lang, "New Collection", "新建集合")).clicked() {
                actions.push(Action::NewCollection);
            }
            ui.menu_separator();
            if ui.menu_item(t(lang, "Import…", "导入…")).clicked() {
                actions.push(Action::Import);
            }
            if ui.menu_item(t(lang, "Import OpenAPI…", "导入 OpenAPI…")).clicked() {
                actions.push(Action::ImportOpenApi);
            }
            if ui.menu_item(t(lang, "Run Collection…", "运行集合…")).icon(IconName::Play).clicked() {
                actions.push(Action::OpenRunner);
            }
            if ui.menu_item(t(lang, "Export Collection…", "导出集合…")).clicked() {
                actions.push(Action::ExportSelected);
            }
            ui.menu_separator();
            if ui
                .menu_item(t(lang, "Settings…", "设置…"))
                .shortcut(Shortcut::command(','))
                .clicked()
            {
                actions.push(Action::OpenSettings);
            }
            if ui.menu_item(t(lang, "Quit", "退出")).clicked() {
                actions.push(Action::Quit);
            }
        });
        let view = ui.button(t(lang, "View", "视图")).ghost().small().response();
        ui.dropdown_menu(&view).children(|ui| {
            if ui.menu_item(t(lang, "Toggle Theme", "切换主题")).clicked() {
                actions.push(Action::ToggleTheme);
            }
            if ui.menu_item(t(lang, "Environments…", "环境…")).clicked() {
                actions.push(Action::OpenEnvironments);
            }
            if ui.menu_item(t(lang, "Reload Workspace", "重新加载工作区")).clicked() {
                actions.push(Action::Reload);
            }
            ui.menu_separator();
            if ui.menu_item(t(lang, "Cookies…", "Cookie…")).icon(IconName::Shield).clicked() {
                actions.push(Action::OpenCookies);
            }
            if ui.menu_item(t(lang, "WebSocket…", "WebSocket…")).icon(IconName::Zap).clicked() {
                actions.push(Action::OpenWebSocket);
            }
        });
        let help = ui.button(t(lang, "Help", "帮助")).ghost().small().response();
        ui.dropdown_menu(&help).children(|ui| {
            if ui
                .menu_item(t(lang, "AI Integration…", "AI 集成…"))
                .icon(IconName::Terminal)
                .clicked()
            {
                actions.push(Action::OpenAiHelp);
            }
            if ui.menu_item(t(lang, "About CPMan", "关于 CPMan")).clicked() {
                actions.push(Action::OpenAbout);
            }
        });

        ui.spacer();

        let runner = ui
            .button(t(lang, "Runner", "运行器"))
            .ghost()
            .small()
            .icon(IconName::Play)
            .icon_only()
            .tooltip(t(lang, "Run a collection and evaluate its tests", "运行集合并执行测试"))
            .response();
        if runner.clicked() {
            actions.push(Action::OpenRunner);
        }
        let ws = ui
            .button(t(lang, "WebSocket", "WebSocket"))
            .ghost()
            .small()
            .icon(IconName::Zap)
            .icon_only()
            .tooltip(t(lang, "WebSocket console", "WebSocket 控制台"))
            .response();
        if ws.clicked() {
            actions.push(Action::OpenWebSocket);
        }
        let cookies = ui
            .button(t(lang, "Cookies", "Cookie"))
            .ghost()
            .small()
            .icon(IconName::Shield)
            .icon_only()
            .tooltip(t(lang, "Cookie jar", "Cookie 管理"))
            .response();
        if cookies.clicked() {
            actions.push(Action::OpenCookies);
        }
        let ai = ui
            .button("AI")
            .ghost()
            .small()
            .icon(IconName::Terminal)
            .tooltip(t(
                lang,
                "AI integration: MCP and skill setup for Claude Code, Codex and other agents",
                "AI 集成：Claude Code、Codex 等代理的 MCP 与 Skill 配置",
            ))
            .response();
        if ai.clicked() {
            actions.push(Action::OpenAiHelp);
        }

        let mut selected = workspace
            .active_environment
            .clone()
            .filter(|id| workspace.environment(id).is_some())
            .unwrap_or_default();
        let mut options = vec![(String::new(), t(lang, "No environment", "无环境").to_string())];
        options.extend(
            workspace
                .environments
                .iter()
                .map(|environment| (environment.id.clone(), environment.name.clone())),
        );
        ui.text(t(lang, "Env", "环境")).text_sm().text_color(theme.muted_foreground);
        if ui
            .select(&mut selected, &options)
            .w(190.0)
            .tooltip(t(lang, "Active environment", "当前环境"))
            .changed()
        {
            actions.push(Action::SetEnvironment(
                (!selected.is_empty()).then_some(selected),
            ));
        }
        let environments = ui
            .button(t(lang, "Environments", "环境"))
            .ghost()
            .small()
            .icon(IconName::Globe)
            .tooltip(t(lang, "Edit environments", "编辑环境"))
            .response();
        if environments.clicked() {
            actions.push(Action::OpenEnvironments);
        }
        let settings = ui
            .button(t(lang, "Settings", "设置"))
            .ghost()
            .small()
            .icon(IconName::Settings)
            .icon_only()
            .tooltip(t(lang, "Settings (Ctrl+,)", "设置 (Ctrl+,)"))
            .response();
        if settings.clicked() {
            actions.push(Action::OpenSettings);
        }
        let (icon, tip) = match workspace.settings.appearance {
            Appearance::Dark => (IconName::Sun, t(lang, "Switch to light", "切换到浅色")),
            _ => (IconName::Moon, t(lang, "Switch to dark", "切换到深色")),
        };
        let theme_button = ui
            .button(t(lang, "Theme", "主题"))
            .ghost()
            .small()
            .icon(icon)
            .icon_only()
            .tooltip(tip)
            .response();
        if theme_button.clicked() {
            actions.push(Action::ToggleTheme);
        }
    });
}

fn tab_bar(
    ui: &mut Ui<'_>,
    theme: &Theme,
    tabs: &mut Vec<Tab>,
    active: &mut Option<String>,
    actions: &mut Vec<Action>,
    lang: Lang,
) {
    ui.container(
        Style::row()
            .w_fill()
            .h(42.0)
            .px(8.0)
            .gap(6.0)
            .items_center()
            .bg(theme.surface)
            .border(1, theme.border),
    )
    .children(|ui| {
        if tabs.is_empty() {
            ui.text(t(lang, "No open requests", "没有打开的请求")).text_sm().muted();
        } else {
            let values: Vec<(String, String)> = tabs
                .iter()
                .map(|tab| (tab.key.clone(), tab.title(lang)))
                .collect();
            let mut selected = active.clone().unwrap_or_default();
            let mut closed: Option<String> = None;
            let response = ui
                .tabs(&mut selected, &values)
                .closable(&mut closed)
                .response();
            if selected != active.clone().unwrap_or_default() {
                *active = Some(selected.clone());
            }
            if let Some(key) = closed {
                actions.push(Action::CloseTab(key));
            }
            ui.tooltip(&response, t(lang, "Open requests", "打开的请求"));
        }
        if ui
            .button(t(lang, "New", "新建"))
            .ghost()
            .small()
            .icon(IconName::Plus)
            .icon_only()
            .tooltip(t(lang, "New request (Ctrl+N)", "新建请求 (Ctrl+N)"))
            .clicked()
        {
            actions.push(Action::NewRequest);
        }
    });
}

fn empty_main(ui: &mut Ui<'_>, theme: &Theme, actions: &mut Vec<Action>, lang: Lang) {
    ui.column()
        .w_fill()
        .h_fill()
        .items_center()
        .justify_center()
        .gap(12.0)
        .children(|ui| {
            ui.icon(IconName::Send).size(40).text_color(theme.muted_foreground);
            ui.text(t(lang, "Ready to send something", "准备发送请求")).font_semibold().text_size(18);
            ui.text(t(
                lang,
                "Open a saved request, or start a new one.",
                "打开已保存的请求，或新建一个。",
            ))
            .muted()
            .text_sm();
            ui.row().gap(8.0).children(|ui| {
                if ui
                    .button(t(lang, "New Request", "新建请求"))
                    .primary()
                    .icon(IconName::Plus)
                    .clicked()
                {
                    actions.push(Action::NewRequest);
                }
                if ui.button(t(lang, "Import…", "导入…")).icon(IconName::Upload).clicked() {
                    actions.push(Action::Import);
                }
            });
        });
}

fn status_bar(
    ui: &mut Ui<'_>,
    theme: &Theme,
    store: &Store,
    actions: &mut Vec<Action>,
    lang: Lang,
) {
    ui.container(
        Style::row()
            .w_fill()
            .h(28.0)
            .px(12.0)
            .gap(10.0)
            .items_center()
            .bg(theme.surface)
            .border(1, theme.border),
    )
    .children(|ui| {
        ui.icon(IconName::Terminal).size(12).text_color(theme.muted_foreground);
        let synced = store.home.join("workspace.json");
        ui.text(format_args!("{}", synced.display()))
            .text_sm()
            .muted()
            .truncate();
        ui.spacer();
        ui.text(pick(
            lang,
            format!(
                "{} requests · {} environments · {} history entries",
                store.workspace.all_requests().len(),
                store.workspace.environments.len(),
                store.history.len()
            ),
            format!(
                "{} 个请求 · {} 个环境 · {} 条历史",
                store.workspace.all_requests().len(),
                store.workspace.environments.len(),
                store.history.len()
            ),
        ))
        .text_sm()
        .muted();
        ui.text(t(lang, "Ctrl+Enter Send · Ctrl+S Save", "Ctrl+Enter 发送 · Ctrl+S 保存"))
            .text_sm()
            .muted();
        if ui
            .button(t(lang, "Reload", "重新加载"))
            .ghost()
            .small()
            .icon(IconName::Refresh)
            .icon_only()
            .tooltip(t(lang, "Reload from disk", "从磁盘重新加载"))
            .clicked()
        {
            actions.push(Action::Reload);
        }
    });
}

// ----- helpers shared with the panes -----------------------------------

pub(super) fn method_color(theme: &Theme, method: &str) -> Color {
    match method.to_ascii_uppercase().as_str() {
        "GET" => theme.success,
        "POST" => theme.accent,
        "PUT" | "PATCH" => theme.warning,
        "DELETE" => theme.danger,
        _ => theme.muted_foreground,
    }
}

pub(super) fn method_label(ui: &mut Ui<'_>, method: &str, width: f32) -> Response {
    let theme = ui.theme();
    ui.text(method.to_ascii_uppercase())
        .font_semibold()
        .text_sm()
        .text_color(method_color(&theme, method))
        .w(width)
        .response()
}

pub(super) fn status_tone(status: u16) -> Tone {
    match status / 100 {
        2 => Tone::Success,
        3 => Tone::Warning,
        4 | 5 => Tone::Danger,
        _ => Tone::Neutral,
    }
}

pub(super) fn selected_target(workspace: &Workspace, selected: Option<&str>) -> Option<Target> {
    let selected = selected?;
    if let Some(collection) = workspace.collection(selected) {
        return Some(Target::Collection(collection.id.clone()));
    }
    if let Some((_, _, location)) = workspace.find_request(selected) {
        return Some(Target::Request {
            collection_id: location.collection_id.clone(),
            folder_id: location.folder_ids.last().cloned(),
        });
    }
    if let Some((collection_id, _)) = workspace.folder_parent(selected) {
        return Some(Target::Folder {
            id: selected.to_string(),
            collection_id,
        });
    }
    None
}

pub(super) enum Target {
    Collection(String),
    Folder { id: String, collection_id: String },
    Request { collection_id: String, folder_id: Option<String> },
}

fn target_for_request(workspace: &Workspace, selected: Option<&str>) -> Option<(String, Option<String>)> {
    match selected_target(workspace, selected) {
        Some(Target::Collection(id)) => Some((id, None)),
        Some(Target::Folder { id, collection_id }) => Some((collection_id, Some(id))),
        Some(Target::Request { collection_id, folder_id }) => Some((collection_id, folder_id)),
        None => workspace
            .collections
            .first()
            .map(|collection| (collection.id.clone(), None)),
    }
}

fn find_folder_name(workspace: &Workspace, collection_id: &str, folder_id: &str) -> Option<String> {
    fn walk(items: &[Item], id: &str) -> Option<String> {
        for item in items {
            if let Item::Folder(folder) = item {
                if folder.id == id {
                    return Some(folder.name.clone());
                }
                if let Some(found) = walk(&folder.items, id) {
                    return Some(found);
                }
            }
        }
        None
    }
    walk(&workspace.collection(collection_id)?.items, folder_id)
}

fn sanitize(name: &str) -> String {
    name.chars()
        .map(|ch| if ch.is_alphanumeric() || ch == '-' || ch == '_' { ch } else { '_' })
        .collect()
}

pub fn run(home: Option<PathBuf>) -> Result<()> {
    let store = Store::open(home.clone()).map_err(|error| anyhow!("{error}"))?;
    let icon = cpui::Bitmap::from_png(include_bytes!(
        "../../../../assets/icons/png/cpman-256.png"
    ))
    .expect("bundled window icon is a valid PNG");
    let options = Options::new("CPMan — API Client")
        .size(1280.0, 820.0)
        .min_size(960.0, 620.0)
        .icon(icon)
        .app_id("cpman")
        .centered();
    cpui::run(options, Gui::new(store)).map_err(|error| anyhow!("{error}"))
}
