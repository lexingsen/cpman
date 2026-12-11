//! The extra tool sheets: collection runner, code generator, cookie jar, OAuth 2.0 and
//! WebSocket console.

use std::sync::mpsc::{Receiver, Sender};
use std::time::Duration;

use cpman_core::http::PreparedRequest;
use cpman_core::model::{KeyValue, Workspace};
use cpman_core::ws::{WsConnection, WsError, WsMessage};
use cpui::{IconName, Style, Tone, Ui};
use serde_json::Value;

use super::i18n::{pick, t, Lang};
use super::widgets::{self, KvOptions};
use super::{Action, Gui};

const RUNNER: &str = "cpman-runner";
const CODEGEN: &str = "cpman-codegen";
const COOKIES: &str = "cpman-cookies";
const OAUTH2: &str = "cpman-oauth2";
const WS: &str = "cpman-ws";

/// A marker sent through the WebSocket outgoing channel to stop the reader thread.
const WS_CLOSE: &str = "\u{0}cpman-close";

pub(super) fn render(ui: &mut Ui<'_>, gui: &mut Gui, actions: &mut Vec<Action>, lang: Lang) {
    runner_dialog(ui, gui, lang);
    codegen_dialog(ui, gui, actions, lang);
    cookies_dialog(ui, gui, lang);
    oauth2_dialog(ui, gui, actions, lang);
    ws_sheet(ui, gui, lang);
}

// ---------------------------------------------------------------------------
// Collection runner
// ---------------------------------------------------------------------------

pub(crate) struct RunnerDialog {
    pub collection: String,
    pub folder: String,
    pub environment: String,
    pub iterations: u64,
    pub delay_ms: u64,
    pub data: String,
    pub report: Option<Value>,
    pub error: Option<String>,
    pub pending: Option<Receiver<Result<Value, String>>>,
}

impl RunnerDialog {
    pub(super) fn new(workspace: &Workspace) -> Self {
        Self {
            collection: workspace
                .collections
                .first()
                .map(|collection| collection.id.clone())
                .unwrap_or_default(),
            folder: String::new(),
            environment: workspace.active_environment.clone().unwrap_or_default(),
            iterations: 0,
            delay_ms: 0,
            data: String::new(),
            report: None,
            error: None,
            pending: None,
        }
    }
}

fn runner_dialog(ui: &mut Ui<'_>, gui: &mut Gui, lang: Lang) {
    if gui.state.dialogs.runner.is_none() {
        return;
    }
    if !ui.is_dialog_open(RUNNER) {
        ui.open_dialog(RUNNER);
    }
    if ui.dialog_dismissed(RUNNER) {
        gui.state.dialogs.runner = None;
        return;
    }

    let collections: Vec<(String, String)> = gui
        .store
        .workspace
        .collections
        .iter()
        .map(|collection| (collection.id.clone(), collection.name.clone()))
        .collect();
    let mut environments = vec![(
        String::new(),
        t(lang, "Active environment", "活动环境").to_string(),
    )];
    environments.extend(
        gui.store
            .workspace
            .environments
            .iter()
            .map(|environment| (environment.id.clone(), environment.name.clone())),
    );

    let mut start = false;
    let mut close = false;
    {
        let Some(dialog) = gui.state.dialogs.runner.as_mut() else {
            return;
        };
        let running = dialog.pending.is_some();
        ui.dialog(RUNNER)
            .title(t(lang, "Collection runner", "集合运行器"))
            .children(|ui| {
                widgets::hint(
                    ui,
                    t(
                        lang,
                        "Requests run in tree order. Each request's Tests script runs after its response; `set` captures feed later requests.",
                        "请求按树顺序执行。每个请求的 Tests 脚本在其响应后运行；`set` 捕获的值会供后续请求使用。",
                    ),
                );
                if collections.is_empty() {
                    ui.text(t(lang, "Create a collection first.", "请先创建一个集合。"))
                        .text_sm()
                        .muted();
                } else {
                    ui.text(t(lang, "Collection", "集合")).text_sm().muted();
                    ui.select(&mut dialog.collection, &collections).w_fill();
                }
                ui.row().w_fill().gap(8.0).children(|ui| {
                    ui.column().w(220.0).gap(4.0).children(|ui| {
                        ui.text(t(lang, "Folder id (optional)", "文件夹 id（可选）"))
                            .text_sm()
                            .muted();
                        ui.text_input(&mut dialog.folder)
                            .w_fill()
                            .placeholder(t(lang, "whole collection", "整个集合"));
                    });
                    ui.column().w_fill().gap(4.0).children(|ui| {
                        ui.text(t(lang, "Environment", "环境")).text_sm().muted();
                        ui.select(&mut dialog.environment, &environments).w_fill();
                    });
                });
                ui.row().w_fill().gap(8.0).children(|ui| {
                    ui.column().w(150.0).gap(4.0).children(|ui| {
                        ui.text(t(lang, "Iterations", "迭代次数")).text_sm().muted();
                        ui.number_input(&mut dialog.iterations, 0..=1000).w_fill();
                    });
                    ui.column().w(150.0).gap(4.0).children(|ui| {
                        ui.text(t(lang, "Delay (ms)", "延迟（毫秒）"))
                            .text_sm()
                            .muted();
                        ui.number_input(&mut dialog.delay_ms, 0..=60_000).w_fill();
                    });
                    ui.column().w_fill().gap(4.0).children(|ui| {
                        ui.text(t(
                            lang,
                            "0 iterations = one, or one per data row",
                            "0 次迭代 = 执行一次，或每行数据执行一次",
                        ))
                        .text_sm()
                        .muted();
                    });
                });
                ui.text(t(
                    lang,
                    "Data (JSON array of objects, or CSV with a header row)",
                    "数据（由对象组成的 JSON 数组，或带表头行的 CSV）",
                ))
                .text_sm()
                .muted();
                ui.textarea(&mut dialog.data)
                    .multiline(5)
                    .mono()
                    .w_fill()
                    .placeholder(
                        "[{\"user\": \"ada\"}, {\"user\": \"grace\"}]  or  user,role\nada,admin",
                    );

                if let Some(error) = &dialog.error {
                    widgets::note_strip(
                        ui,
                        pick(
                            lang,
                            format!("Run failed: {error}"),
                            format!("运行失败：{error}"),
                        ),
                        Tone::Danger,
                    );
                }
                if let Some(report) = &dialog.report {
                    ui.separator();
                    ui.text(pick(
                        lang,
                        format!(
                            "{} iterations · {} requests · {} passed · {} failed · {} errored",
                            report["iterations"],
                            report["requests"],
                            report["passed"],
                            report["failed"],
                            report["errored"]
                        ),
                        format!(
                            "{} 次迭代 · {} 个请求 · {} 通过 · {} 失败 · {} 出错",
                            report["iterations"],
                            report["requests"],
                            report["passed"],
                            report["failed"],
                            report["errored"]
                        ),
                    ))
                    .font_semibold();
                    let danger = ui.theme().danger;
                    ui.scroll()
                        .style(Style::column().w_fill().h(220.0).gap(2.0))
                        .children(|ui| {
                            for run in report["runs"].as_array().cloned().unwrap_or_default() {
                                let status = run["status"]
                                    .as_u64()
                                    .map(|status| status.to_string())
                                    .unwrap_or_else(|| "ERR".to_string());
                                let failed = run["tests"]["failed"].as_u64().unwrap_or(0);
                                let marker = if run["error"].is_string() {
                                    "!"
                                } else if failed > 0 {
                                    "✗"
                                } else {
                                    "✓"
                                };
                                ui.text(format!(
                                    "{marker} {:<6} {:>4}  {:>6} ms  {}",
                                    run["method"].as_str().unwrap_or(""),
                                    status,
                                    run["elapsed_ms"],
                                    run["path"].as_str().unwrap_or("")
                                ))
                                .text_sm()
                                .font_semibold();
                                if let Some(error) = run["error"].as_str() {
                                    ui.text(format!("    {error}"))
                                        .text_sm()
                                        .text_color(danger);
                                }
                                for test in run["tests"]["results"]
                                    .as_array()
                                    .cloned()
                                    .unwrap_or_default()
                                {
                                    if !test["passed"].as_bool().unwrap_or(false) {
                                        ui.text(format!(
                                            "    ✗ {} {}",
                                            test["name"].as_str().unwrap_or(""),
                                            test["error"].as_str().unwrap_or("")
                                        ))
                                        .text_sm()
                                        .text_color(danger);
                                    }
                                }
                            }
                        });
                    if let Some(captured) = report["captured"].as_object()
                        && !captured.is_empty()
                    {
                        for (key, value) in captured {
                            ui.text(format!("set {key} = {}", value.as_str().unwrap_or("")))
                                .text_sm()
                                .muted();
                        }
                    }
                }

                ui.row()
                    .w_fill()
                    .justify_end()
                    .gap(8.0)
                    .items_center()
                    .children(|ui| {
                        if ui.button(t(lang, "Close", "关闭")).clicked() {
                            close = true;
                        }
                        if ui
                            .button(t(lang, "Run", "运行"))
                            .primary()
                            .icon(IconName::Play)
                            .loading(running)
                            .disabled(running || dialog.collection.is_empty())
                            .clicked()
                        {
                            start = true;
                        }
                    });
            });
    }

    if close {
        ui.close_dialog(RUNNER);
        gui.state.dialogs.runner = None;
        return;
    }
    if start {
        let home = gui.store.home.clone();
        let waker = gui.waker.clone();
        let Some(dialog) = gui.state.dialogs.runner.as_mut() else {
            return;
        };
        let collection = dialog.collection.clone();
        let folder = dialog.folder.trim().to_string();
        let environment = dialog.environment.trim().to_string();
        let iterations = dialog.iterations.min(1000) as u32;
        let delay = dialog.delay_ms;
        let data = dialog.data.clone();
        let (sender, receiver) = std::sync::mpsc::channel();
        dialog.pending = Some(receiver);
        dialog.error = None;
        dialog.report = None;
        std::thread::spawn(move || {
            let api = crate::api::Api::new(Some(home));
            let result = api
                .run_collection(
                    &collection,
                    (!folder.is_empty()).then_some(folder.as_str()),
                    (!environment.is_empty()).then_some(environment.as_str()),
                    iterations,
                    delay,
                    (!data.trim().is_empty()).then_some(data.as_str()),
                    true,
                )
                .map_err(|error| format!("{error:#}"));
            let _ = sender.send(result);
            if let Some(waker) = waker {
                waker.wake();
            }
        });
    }
}

// ---------------------------------------------------------------------------
// Code generator
// ---------------------------------------------------------------------------

pub(crate) struct CodegenDialog {
    pub request_name: String,
    pub language: String,
    pub prepared: PreparedRequest,
    pub code: String,
}

impl CodegenDialog {
    pub(super) fn new(prepared: PreparedRequest, request_name: String) -> Self {
        let language = "curl".to_string();
        let code = cpman_core::codegen::snippet(&prepared, &language).unwrap_or_default();
        Self {
            request_name,
            language,
            prepared,
            code,
        }
    }
}

fn codegen_dialog(ui: &mut Ui<'_>, gui: &mut Gui, actions: &mut Vec<Action>, lang: Lang) {
    if gui.state.dialogs.codegen.is_none() {
        return;
    }
    if !ui.is_dialog_open(CODEGEN) {
        ui.open_dialog(CODEGEN);
    }
    if ui.dialog_dismissed(CODEGEN) {
        gui.state.dialogs.codegen = None;
        return;
    }
    let mut close = false;
    let mut copy = false;
    {
        let Some(dialog) = gui.state.dialogs.codegen.as_mut() else {
            return;
        };
        let languages: Vec<(String, String)> = cpman_core::codegen::LANGUAGES
            .iter()
            .map(|(language, label)| (language.to_string(), label.to_string()))
            .collect();
        ui.dialog(CODEGEN)
            .title(if dialog.request_name.trim().is_empty() {
                t(lang, "Generate code", "生成代码").to_string()
            } else {
                pick(
                    lang,
                    format!("Generate code · {}", dialog.request_name),
                    format!("生成代码 · {}", dialog.request_name),
                )
            })
            .children(|ui| {
                ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                    if ui
                        .select(&mut dialog.language, &languages)
                        .w(240.0)
                        .changed()
                    {
                        dialog.code =
                            cpman_core::codegen::snippet(&dialog.prepared, &dialog.language)
                                .unwrap_or_default();
                    }
                    ui.spacer();
                    widgets::hint(
                        ui,
                        t(
                            lang,
                            "The URL and headers are already resolved; secrets are included.",
                            "URL 和请求头均已解析完成；其中包含密钥。",
                        ),
                    );
                });
                let mut code = dialog.code.clone();
                ui.textarea(&mut code)
                    .read_only()
                    .multiline(18)
                    .mono()
                    .w_fill();
                ui.row().w_fill().justify_end().gap(8.0).children(|ui| {
                    if ui.button(t(lang, "Close", "关闭")).clicked() {
                        close = true;
                    }
                    if ui
                        .button(t(lang, "Copy code", "复制代码"))
                        .primary()
                        .icon(IconName::Copy)
                        .clicked()
                    {
                        copy = true;
                    }
                });
            });
    }
    if copy {
        if let Some(dialog) = &gui.state.dialogs.codegen {
            actions.push(Action::Copy(
                dialog.code.clone(),
                t(lang, "Generated code", "生成的代码").to_string(),
            ));
        }
    }
    if close {
        ui.close_dialog(CODEGEN);
        gui.state.dialogs.codegen = None;
    }
}

// ---------------------------------------------------------------------------
// Cookie jar
// ---------------------------------------------------------------------------

fn cookies_dialog(ui: &mut Ui<'_>, gui: &mut Gui, lang: Lang) {
    if !gui.state.dialogs.cookies_open {
        return;
    }
    if !ui.is_dialog_open(COOKIES) {
        ui.open_dialog(COOKIES);
    }
    if ui.dialog_dismissed(COOKIES) {
        gui.state.dialogs.cookies_open = false;
        return;
    }
    let mut close = false;
    let mut clear = false;
    let mut delete: Option<(String, String)> = None;
    let theme = ui.theme();
    ui.dialog(COOKIES)
        .title(t(lang, "Cookie jar", "Cookie 罐"))
        .children(|ui| {
            let count = gui.store.cookies.len();
            if count == 0 {
                widgets::hint(
                    ui,
                    t(
                        lang,
                        "Cookies arrive with Set-Cookie responses and are sent back to matching URLs.",
                        "Cookie 随 Set-Cookie 响应到达，并会回传给匹配的 URL。",
                    ),
                );
            }
            ui.row().w_fill().items_center().gap(8.0).children(|ui| {
                ui.text(pick(
                    lang,
                    format!("{count} cookies"),
                    format!("{count} 个 Cookie"),
                ))
                .text_sm()
                .muted();
                ui.spacer();
                if ui
                    .button(t(lang, "Clear all", "全部清除"))
                    .ghost()
                    .small()
                    .icon(IconName::Trash)
                    .disabled(count == 0)
                    .clicked()
                {
                    clear = true;
                }
            });
            ui.scroll()
                .style(Style::column().w_fill().h(300.0).gap(2.0))
                .children(|ui| {
                    for cookie in &gui.store.cookies.cookies {
                        ui.row()
                            .w_fill()
                            .items_center()
                            .gap(8.0)
                            .px(6.0)
                            .py(4.0)
                            .rounded(theme.radius_sm)
                            .children(|ui| {
                                ui.text(format!(
                                    "{} {}{}",
                                    cookie.effective_domain(),
                                    cookie.path,
                                    if cookie.secure {
                                        pick(lang, " · secure", " · 安全")
                                    } else {
                                        ""
                                    }
                                ))
                                .text_sm()
                                .muted()
                                .w(240.0)
                                .truncate();
                                ui.text(format!("{}={}", cookie.name, cookie.value))
                                    .text_sm()
                                    .w_fill()
                                    .truncate();
                                if ui
                                    .button(t(lang, "Delete", "删除"))
                                    .ghost()
                                    .small()
                                    .icon(IconName::Close)
                                    .icon_only()
                                    .tooltip(t(lang, "Delete this cookie", "删除此 Cookie"))
                                    .clicked()
                                {
                                    delete = Some((
                                        cookie.name.clone(),
                                        cookie.effective_domain().to_string(),
                                    ));
                                }
                            });
                    }
                });
            ui.row().w_fill().justify_end().children(|ui| {
                if ui.button(t(lang, "Done", "完成")).primary().clicked() {
                    close = true;
                }
            });
        });
    if clear {
        gui.store.cookies.clear();
        let _ = gui.store.save_cookies();
    }
    if let Some((name, domain)) = delete {
        gui.store.cookies.remove(&name, Some(&domain));
        let _ = gui.store.save_cookies();
    }
    if close {
        ui.close_dialog(COOKIES);
        gui.state.dialogs.cookies_open = false;
    }
}

// ---------------------------------------------------------------------------
// OAuth 2.0 authorization-code dialog
// ---------------------------------------------------------------------------

pub(crate) struct OAuth2Dialog {
    pub key: String,
    pub url: String,
    pub code: String,
    pub verifier: String,
    pub error: Option<String>,
    pub pending: Option<Receiver<Result<super::OAuth2Result, String>>>,
}

fn oauth2_dialog(ui: &mut Ui<'_>, gui: &mut Gui, actions: &mut Vec<Action>, lang: Lang) {
    if gui.state.dialogs.oauth2.is_none() {
        return;
    }
    if !ui.is_dialog_open(OAUTH2) {
        ui.open_dialog(OAUTH2);
    }
    if ui.dialog_dismissed(OAUTH2) {
        gui.state.dialogs.oauth2 = None;
        return;
    }
    let mut close = false;
    let mut copy = false;
    let mut open = false;
    let mut exchange: Option<(String, String, String)> = None;
    {
        let Some(dialog) = gui.state.dialogs.oauth2.as_mut() else {
            return;
        };
        let pending = dialog.pending.is_some();
        let code = dialog.code.clone();
        let verifier = dialog.verifier.clone();
        ui.dialog(OAUTH2)
            .title(t(
                lang,
                "OAuth 2.0 · authorization code",
                "OAuth 2.0 · 授权码",
            ))
            .children(|ui| {
                widgets::hint(
                    ui,
                    t(
                        lang,
                        "Open the URL, sign in, then paste the `code` query parameter from the redirect here.",
                        "打开该 URL 并登录，然后将重定向地址中的 `code` 查询参数粘贴到这里。",
                    ),
                );
                ui.text(t(lang, "Authorization URL", "授权 URL"))
                    .text_sm()
                    .muted();
                let mut url = dialog.url.clone();
                ui.text_input(&mut url).read_only().mono().w_fill();
                ui.row().w_fill().gap(8.0).children(|ui| {
                    if ui
                        .button(t(lang, "Copy URL", "复制 URL"))
                        .icon(IconName::Copy)
                        .clicked()
                    {
                        copy = true;
                    }
                    if ui
                        .button(t(lang, "Open browser", "打开浏览器"))
                        .icon(IconName::Globe)
                        .clicked()
                    {
                        open = true;
                    }
                });
                ui.text(t(lang, "Code", "授权码")).text_sm().muted();
                ui.text_input(&mut dialog.code)
                    .w_fill()
                    .placeholder(t(lang, "the code from the redirect", "重定向返回的授权码"));
                ui.text(t(lang, "PKCE verifier", "PKCE 验证器"))
                    .text_sm()
                    .muted();
                let mut verifier_text = verifier.clone();
                ui.text_input(&mut verifier_text).read_only().mono().w_fill();
                if let Some(error) = &dialog.error {
                    widgets::note_strip(ui, error.clone(), Tone::Danger);
                }
                ui.row().w_fill().justify_end().gap(8.0).children(|ui| {
                    if ui.button(t(lang, "Close", "关闭")).clicked() {
                        close = true;
                    }
                    if ui
                        .button(t(lang, "Exchange code", "兑换授权码"))
                        .primary()
                        .loading(pending)
                        .disabled(pending || code.trim().is_empty())
                        .clicked()
                    {
                        exchange = Some((dialog.key.clone(), code.trim().to_string(), verifier));
                    }
                });
            });
    }
    if copy {
        if let Some(dialog) = &gui.state.dialogs.oauth2 {
            actions.push(Action::Copy(
                dialog.url.clone(),
                t(lang, "Authorization URL", "授权 URL").to_string(),
            ));
        }
    }
    if open {
        if let Some(dialog) = &gui.state.dialogs.oauth2
            && let Err(error) = cpman_core::auth_extra::open_browser(&dialog.url)
        {
            gui.note(
                pick(
                    lang,
                    format!("Could not open the browser: {error}"),
                    format!("无法打开浏览器：{error}"),
                ),
                Tone::Warning,
            );
        }
    }
    if let Some((key, code, verifier)) = exchange {
        gui.oauth2_exchange(&key, &code, &verifier);
    }
    if close {
        ui.close_dialog(OAUTH2);
        gui.state.dialogs.oauth2 = None;
    }
}

// ---------------------------------------------------------------------------
// WebSocket console
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub(crate) enum WsEvent {
    Opened,
    Message(WsMessage),
    Sent(String),
    Error(String),
    Closed,
}

pub(crate) struct WsPanel {
    pub url: String,
    pub headers: Vec<KeyValue>,
    pub message: String,
    pub log: Vec<String>,
    pub status: String,
    pub connected: bool,
    pub outgoing: Option<Sender<String>>,
    pub incoming: Option<Receiver<WsEvent>>,
}

impl Default for WsPanel {
    fn default() -> Self {
        Self {
            url: "ws://127.0.0.1:8080/ws".to_string(),
            headers: Vec::new(),
            message: String::new(),
            log: Vec::new(),
            status: "disconnected".to_string(),
            connected: false,
            outgoing: None,
            incoming: None,
        }
    }
}

fn ws_sheet(ui: &mut Ui<'_>, gui: &mut Gui, lang: Lang) {
    if !gui.state.dialogs.ws_open {
        return;
    }
    if !ui.is_dialog_open(WS) {
        ui.open_dialog(WS);
    }
    if ui.dialog_dismissed(WS) {
        gui.state.dialogs.ws_open = false;
        return;
    }
    let mut close = false;
    let mut connect = false;
    let mut disconnect = false;
    let mut send = false;
    let mut clear = false;
    {
        let panel = &mut gui.state.ws;
        let sheet_w = widgets::sheet_width(ui);
        ui.sheet(WS)
            .size(sheet_w)
            .children(|ui| {
                if widgets::sheet_header(
                    ui,
                    lang,
                    t(lang, "WebSocket", "WebSocket"),
                    t(
                        lang,
                        "Send text frames and watch the replies. wss:// uses the system roots.",
                        "发送文本帧并查看回复。wss:// 使用系统根证书。",
                    ),
                ) {
                    close = true;
                }
                ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                    ui.text_input(&mut panel.url)
                        .mono()
                        .w_fill()
                        .placeholder("wss://echo.websocket.events");
                    if panel.connected {
                        if ui
                            .button(t(lang, "Disconnect", "断开连接"))
                            .ghost()
                            .icon(IconName::Close)
                            .clicked()
                        {
                            disconnect = true;
                        }
                    } else if ui
                        .button(t(lang, "Connect", "连接"))
                        .primary()
                        .icon(IconName::Zap)
                        .clicked()
                    {
                        connect = true;
                    }
                });
                ui.text(pick(
                    lang,
                    format!("Status: {}", panel.status),
                    format!("状态：{}", ws_status_zh(&panel.status)),
                ))
                .text_sm()
                .muted();
                ui.text(t(lang, "Handshake headers", "握手请求头"))
                    .text_sm()
                    .muted();
                widgets::kv_editor(ui, &mut panel.headers, KvOptions::default(), lang);
                ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                    ui.text_input(&mut panel.message)
                        .mono()
                        .w_fill()
                        .placeholder(t(lang, "message to send", "要发送的消息"));
                    if ui
                        .button(t(lang, "Send", "发送"))
                        .primary()
                        .icon(IconName::Send)
                        .disabled(!panel.connected)
                        .clicked()
                    {
                        send = true;
                    }
                });
                ui.row().w_fill().items_center().gap(8.0).children(|ui| {
                    ui.text(t(lang, "Frames", "帧")).text_sm().muted();
                    ui.spacer();
                    if ui
                        .button(t(lang, "Clear log", "清空日志"))
                        .ghost()
                        .small()
                        .clicked()
                    {
                        clear = true;
                    }
                });
                let mut log_text = panel.log.join("\n");
                ui.textarea(&mut log_text)
                    .read_only()
                    .multiline(12)
                    .mono()
                    .w_fill();
                ui.row().w_fill().justify_end().children(|ui| {
                    if ui.button(t(lang, "Close", "关闭")).primary().clicked() {
                        close = true;
                    }
                });
            });
    }

    if clear {
        gui.state.ws.log.clear();
    }
    if disconnect {
        if let Some(sender) = gui.state.ws.outgoing.take() {
            let _ = sender.send(WS_CLOSE.to_string());
        }
        gui.state.ws.connected = false;
        gui.state.ws.status = "disconnecting…".to_string();
    }
    if connect {
        connect_ws(gui);
    }
    if send {
        let text = gui.state.ws.message.clone();
        if !text.is_empty()
            && let Some(sender) = &gui.state.ws.outgoing
        {
            let _ = sender.send(text);
            gui.state.ws.message.clear();
        }
    }
    if close {
        ui.close_dialog(WS);
        gui.state.dialogs.ws_open = false;
    }
}

/// Translate a stored WebSocket status for display, leaving the state untouched.
fn ws_status_zh(status: &str) -> String {
    if let Some(reason) = status.strip_prefix("closed: ") {
        format!("已关闭：{reason}")
    } else {
        match status {
            "disconnected" => "未连接".to_string(),
            "connected" => "已连接".to_string(),
            "connecting…" => "连接中…".to_string(),
            "disconnecting…" => "断开中…".to_string(),
            "closed" => "已关闭".to_string(),
            "enter a URL first" => "请先输入 URL".to_string(),
            other => other.to_string(),
        }
    }
}

fn connect_ws(gui: &mut Gui) {
    if let Some(sender) = gui.state.ws.outgoing.take() {
        let _ = sender.send(WS_CLOSE.to_string());
    }
    let url = gui.state.ws.url.trim().to_string();
    if url.is_empty() {
        gui.state.ws.status = "enter a URL first".to_string();
        return;
    }
    let headers: Vec<(String, String)> = gui
        .state
        .ws
        .headers
        .iter()
        .filter(|header| header.enabled && !header.key.trim().is_empty())
        .map(|header| (header.key.clone(), header.value.clone()))
        .collect();
    let (out_tx, out_rx) = std::sync::mpsc::channel::<String>();
    let (in_tx, in_rx) = std::sync::mpsc::channel::<WsEvent>();
    let waker = gui.waker.clone();
    std::thread::spawn(move || {
        let wake = || {
            if let Some(waker) = &waker {
                waker.wake();
            }
        };
        match WsConnection::connect(&url, &headers, Duration::from_secs(10)) {
            Ok(mut connection) => {
                let _ = in_tx.send(WsEvent::Opened);
                wake();
                loop {
                    let mut stop = false;
                    while let Ok(text) = out_rx.try_recv() {
                        if text == WS_CLOSE {
                            stop = true;
                            break;
                        }
                        match connection.send_text(&text) {
                            Ok(()) => {
                                let _ = in_tx.send(WsEvent::Sent(text));
                                wake();
                            }
                            Err(error) => {
                                let _ = in_tx.send(WsEvent::Error(error.to_string()));
                                stop = true;
                                break;
                            }
                        }
                    }
                    if stop {
                        break;
                    }
                    match connection.read(Duration::from_millis(150)) {
                        Ok(message) => {
                            let _ = in_tx.send(WsEvent::Message(message));
                            wake();
                        }
                        Err(WsError::Timeout) => {}
                        Err(WsError::Closed) => break,
                        Err(error) => {
                            let _ = in_tx.send(WsEvent::Error(error.to_string()));
                            break;
                        }
                    }
                }
                connection.close();
                let _ = in_tx.send(WsEvent::Closed);
                wake();
            }
            Err(error) => {
                let _ = in_tx.send(WsEvent::Error(error.to_string()));
                let _ = in_tx.send(WsEvent::Closed);
                wake();
            }
        }
    });
    gui.state.ws.outgoing = Some(out_tx);
    gui.state.ws.incoming = Some(in_rx);
    gui.state.ws.status = "connecting…".to_string();
    gui.state.ws.connected = false;
}
