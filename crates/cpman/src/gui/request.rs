//! The request editor: method and URL, then Params, Headers, Body, Auth and Details.

use cpman_core::model::{
    ApiKeyLocation, Auth, BodyKind, JwtAlgorithm, METHODS, OAuth2ClientAuth, OAuth2Grant, Workspace,
};
use cpman_core::prepare;
use cpui::{IconName, Style, Ui};

use super::i18n::{pick, t, Lang};
use super::widgets::{self, KvOptions};
use super::{Action, RequestTab, Tab};

pub(super) fn render(
    ui: &mut Ui<'_>,
    tab: &mut Tab,
    workspace: &Workspace,
    actions: &mut Vec<Action>,
    lang: Lang,
) {
    let key = tab.key.clone();
    let theme = ui.theme();
    let is_history = tab.history_id.is_some();
    let dirty = tab.dirty();
    let sending = tab.sending();

    ui.column()
        .w_fill()
        .h_fill()
        .children(|ui| {
            // Name and URL bar.
            ui.container(
                Style::column()
                    .w_fill()
                    .px(12.0)
                    .py(9.0)
                    .gap(7.0)
                    .bg(theme.surface)
                    .border(1, theme.border),
            )
            .children(|ui| {
                ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                    let mut method = tab.request.method.clone();
                    let options: Vec<(String, String)> = METHODS
                        .iter()
                        .map(|method| (method.to_string(), method.to_string()))
                        .collect();
                    if ui
                        .select(&mut method, &options)
                        .w(104.0)
                        .tooltip(t(lang, "HTTP method", "HTTP 方法"))
                        .changed()
                    {
                        tab.request.method = method;
                    }
                    let url = ui
                        .text_input(&mut tab.request.url)
                        .placeholder("https://api.example.com/users")
                        .mono()
                        .w_fill();
                    if url.submitted() {
                        actions.push(Action::Send(key.clone()));
                    }
                    let save = ui
                        .button(t(lang, "Save", "保存"))
                        .ghost()
                        .icon(IconName::Save)
                        .icon_only()
                        .disabled(!dirty || is_history)
                        .tooltip(if dirty {
                            t(lang, "Save this request (Ctrl+S)", "保存此请求 (Ctrl+S)")
                        } else {
                            t(lang, "No unsaved changes", "没有未保存的更改")
                        });
                    if save.clicked() {
                        actions.push(Action::Save(key.clone()));
                    }
                    let code = ui
                        .button(t(lang, "Code", "代码"))
                        .ghost()
                        .icon(IconName::Code)
                        .icon_only()
                        .disabled(is_history)
                        .tooltip(t(lang, "Generate code for this request", "为此请求生成代码"))
                        .response();
                    if code.clicked() {
                        actions.push(Action::OpenCodegen(key.clone()));
                    }
                    let send = ui
                        .button(t(lang, "Send", "发送"))
                        .primary()
                        .icon(IconName::Send)
                        .loading(sending)
                        .tooltip(t(lang, "Send (Ctrl+Enter)", "发送 (Ctrl+Enter)"));
                    if send.clicked() && !sending {
                        actions.push(Action::Send(key.clone()));
                    }
                });
                ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                    if is_history {
                        ui.icon(IconName::History)
                            .size(12.0)
                            .text_color(theme.muted_foreground);
                        ui.text(t(
                            lang,
                            "From history — Send repeats it, Save is off.",
                            "来自历史记录 — 发送会重复此请求，保存已禁用。",
                        ))
                        .text_sm()
                        .muted();
                    } else {
                        ui.text_input(&mut tab.request.name)
                            .placeholder(t(lang, "Request name", "请求名称"))
                            .small()
                            .unframed()
                            .w(260.0)
                            .tooltip(t(
                                lang,
                                "Shown in the collection tree and tabs",
                                "显示在集合树和标签页中",
                            ));
                        if dirty {
                            ui.badge(t(lang, "Unsaved", "未保存")).warning();
                        }
                        ui.spacer();
                        if let Some((collection_id, _)) = &tab.origin
                            && let Some(collection) = workspace.collection(collection_id)
                        {
                            ui.text(pick(
                                lang,
                                format!("in {}", collection.name),
                                format!("位于 {}", collection.name),
                            ))
                            .text_sm()
                            .muted()
                            .truncate();
                        }
                    }
                });
            });

            // Request pages.
            ui.container(Style::row().w_fill().px(12.0).pt(6.0)).children(|ui| {
                let params = tab.request.params.iter().filter(|row| row.enabled).count();
                let headers = tab.request.headers.iter().filter(|row| row.enabled).count();
                let body = match tab.request.body.kind {
                    BodyKind::None => t(lang, "Body", "正文").to_string(),
                    kind => format!(
                        "{} · {}",
                        t(lang, "Body", "正文"),
                        body_kind_label(lang, kind)
                    ),
                };
                let pages = [
                    (
                        RequestTab::Params,
                        pick(lang, format!("Params {params}"), format!("参数 {params}")),
                    ),
                    (
                        RequestTab::Headers,
                        pick(
                            lang,
                            format!("Headers {headers}"),
                            format!("请求头 {headers}"),
                        ),
                    ),
                    (RequestTab::Body, body),
                    (
                        RequestTab::Auth,
                        format!(
                            "{} · {}",
                            t(lang, "Auth", "认证"),
                            auth_short(lang, &tab.request.auth)
                        ),
                    ),
                    (RequestTab::Tests, t(lang, "Tests", "测试").to_string()),
                    (RequestTab::Details, t(lang, "Details", "详情").to_string()),
                ];
                ui.tabs(&mut tab.sub, &pages).line();
            });

            match tab.sub {
                RequestTab::Params => params_page(ui, tab, workspace, actions, lang),
                RequestTab::Headers => headers_page(ui, tab, lang),
                RequestTab::Body => body_page(ui, tab, &key, actions, lang),
                RequestTab::Auth => auth_page(ui, tab, &key, actions, lang),
                RequestTab::Tests => tests_page(ui, tab, lang),
                RequestTab::Details => details_page(ui, tab, lang),
            }
        });
}

fn params_page(
    ui: &mut Ui<'_>,
    tab: &mut Tab,
    workspace: &Workspace,
    _actions: &mut Vec<Action>,
    lang: Lang,
) {
    scroll_page(ui, |ui| {
        widgets::hint(
            ui,
            t(
                lang,
                "Query parameters are appended to the URL in this order. Disable a row to skip it.",
                "查询参数会按此顺序追加到 URL。禁用某一行可跳过它。",
            ),
        );
        widgets::kv_editor(ui, &mut tab.request.params, KvOptions::default(), lang);

        let collection = tab
            .origin
            .as_ref()
            .and_then(|(collection_id, _)| workspace.collection(collection_id));
        let prepared = prepare::prepare(
            workspace,
            &tab.request,
            workspace.active_environment(),
            collection,
        );
        if prepared.request.url.is_empty() {
            return;
        }
        if prepared.unresolved.is_empty() {
            widgets::note_strip(
                ui,
                pick(
                    lang,
                    format!("Resolved URL · {}", prepared.request.url),
                    format!("已解析 URL · {}", prepared.request.url),
                ),
                cpui::Tone::Success,
            );
        } else {
            widgets::note_strip(
                ui,
                pick(
                    lang,
                    format!(
                        "Unresolved variables: {}. Define them in the environment or collection.",
                        prepared.unresolved.join(", ")
                    ),
                    format!(
                        "未解析的变量：{}。请在环境或集合中定义。",
                        prepared.unresolved.join(", ")
                    ),
                ),
                cpui::Tone::Warning,
            );
        }
    });
}

fn headers_page(ui: &mut Ui<'_>, tab: &mut Tab, lang: Lang) {
    scroll_page(ui, |ui| {
        widgets::hint(
            ui,
            t(
                lang,
                "Headers are sent as written. A Content-Type set by the body is used unless you add one here.",
                "请求头会按原样发送。除非在此添加，否则将使用正文设置的 Content-Type。",
            ),
        );
        widgets::kv_editor(ui, &mut tab.request.headers, KvOptions::default(), lang);
    });
}

fn body_page(ui: &mut Ui<'_>, tab: &mut Tab, key: &str, actions: &mut Vec<Action>, lang: Lang) {
    scroll_page(ui, |ui| {
        let kinds = [
            (BodyKind::None, body_kind_label(lang, BodyKind::None)),
            (BodyKind::Json, body_kind_label(lang, BodyKind::Json)),
            (BodyKind::Text, body_kind_label(lang, BodyKind::Text)),
            (BodyKind::Xml, body_kind_label(lang, BodyKind::Xml)),
            (BodyKind::Graphql, body_kind_label(lang, BodyKind::Graphql)),
            (BodyKind::Form, body_kind_label(lang, BodyKind::Form)),
            (BodyKind::Multipart, body_kind_label(lang, BodyKind::Multipart)),
            (BodyKind::Binary, body_kind_label(lang, BodyKind::Binary)),
        ];
        ui.tabs(&mut tab.request.body.kind, &kinds).line();
        match tab.request.body.kind {
            BodyKind::None => {
                widgets::hint(
                    ui,
                    t(lang, "This request has no body.", "此请求没有正文。"),
                );
            }
            BodyKind::Json | BodyKind::Text | BodyKind::Xml => {
                ui.row().gap(8.0).items_center().children(|ui| {
                    if tab.request.body.kind == BodyKind::Json
                        && ui
                            .button(t(lang, "Format JSON", "格式化 JSON"))
                            .ghost()
                            .small()
                            .icon(IconName::Braces)
                            .clicked()
                    {
                        actions.push(Action::FormatJson(key.to_string()));
                    }
                    if let Some(content_type) = tab.request.body.kind.content_type() {
                        widgets::hint(ui, format!("Content-Type: {content_type}"));
                    }
                });
                ui.text_input(&mut tab.request.body.text)
                    .multiline(16)
                    .mono()
                    .w_fill()
                    .placeholder(match tab.request.body.kind {
                        BodyKind::Json => "{\n  \"key\": \"value\"\n}",
                        BodyKind::Xml => "<note>\n  <body>Hello</body>\n</note>",
                        _ => t(lang, "The request body", "请求正文"),
                    });
            }
            BodyKind::Graphql => {
                widgets::hint(
                    ui,
                    t(
                        lang,
                        "Sent as application/json with the query and variables in one object.",
                        "以 application/json 发送，查询和变量合并为一个对象。",
                    ),
                );
                ui.text(t(lang, "Query", "查询")).text_sm().muted();
                ui.text_input(&mut tab.request.body.graphql_query)
                    .multiline(12)
                    .mono()
                    .w_fill()
                    .placeholder("query Users($limit: Int) {\n  users(limit: $limit) { id name }\n}");
                ui.text(t(lang, "Variables (JSON)", "变量 (JSON)"))
                    .text_sm()
                    .muted();
                ui.text_input(&mut tab.request.body.graphql_variables)
                    .multiline(5)
                    .mono()
                    .w_fill()
                    .placeholder("{\n  \"limit\": 10\n}");
            }
            BodyKind::Form => {
                widgets::hint(
                    ui,
                    t(
                        lang,
                        "Fields are URL encoded as application/x-www-form-urlencoded.",
                        "字段会以 application/x-www-form-urlencoded 进行 URL 编码。",
                    ),
                );
                widgets::kv_editor(ui, &mut tab.request.body.form, KvOptions::default(), lang);
            }
            BodyKind::Multipart => {
                widgets::hint(
                    ui,
                    t(
                        lang,
                        "Each row is a form field; switch a row to File to send a path from disk.",
                        "每一行都是一个表单字段；将某行切换为“文件”即可从磁盘发送路径。",
                    ),
                );
                widgets::kv_editor(
                    ui,
                    &mut tab.request.body.form,
                    KvOptions {
                        multipart: true,
                        secret: false,
                    },
                    lang,
                );
            }
            BodyKind::Binary => {
                widgets::hint(
                    ui,
                    t(
                        lang,
                        "The contents of this file are sent as the body.",
                        "此文件的内容将作为正文发送。",
                    ),
                );
                ui.text_input(&mut tab.request.body.file_path)
                    .placeholder(r"C:\path\to\payload.bin")
                    .mono()
                    .w_fill();
            }
        }
    });
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AuthKind {
    None,
    Inherit,
    Basic,
    Bearer,
    Apikey,
    Oauth2,
    Digest,
    Jwt,
    Aws,
}

fn body_kind_label(lang: Lang, kind: BodyKind) -> &'static str {
    match kind {
        BodyKind::None => t(lang, "None", "无"),
        BodyKind::Json => "JSON",
        BodyKind::Text => t(lang, "Text", "文本"),
        BodyKind::Xml => "XML",
        BodyKind::Graphql => "GraphQL",
        BodyKind::Form => t(lang, "Form URL Encoded", "表单 URL 编码"),
        BodyKind::Multipart => t(lang, "Form Data", "表单数据"),
        BodyKind::Binary => t(lang, "Binary", "二进制"),
    }
}

fn auth_short(lang: Lang, auth: &Auth) -> &'static str {
    match auth {
        Auth::None => t(lang, "None", "无"),
        Auth::Inherit => t(lang, "Inherit", "继承"),
        Auth::Basic { .. } => "Basic",
        Auth::Bearer { .. } => "Bearer",
        Auth::Apikey { .. } => "API Key",
        Auth::Oauth2 { .. } => "OAuth 2.0",
        Auth::Digest { .. } => "Digest",
        Auth::Jwt { .. } => "JWT",
        Auth::Awssigv4 { .. } => "AWS SigV4",
    }
}

fn auth_page(ui: &mut Ui<'_>, tab: &mut Tab, key: &str, actions: &mut Vec<Action>, lang: Lang) {
    scroll_page(ui, |ui| {
        widgets::hint(
            ui,
            t(
                lang,
                "Authorization is applied when the request is sent. Inherit uses the folder or collection.",
                "发送请求时会应用认证。继承会使用文件夹或集合的认证。",
            ),
        );
        let mut kind = match tab.request.auth {
            Auth::None => AuthKind::None,
            Auth::Inherit => AuthKind::Inherit,
            Auth::Basic { .. } => AuthKind::Basic,
            Auth::Bearer { .. } => AuthKind::Bearer,
            Auth::Apikey { .. } => AuthKind::Apikey,
            Auth::Oauth2 { .. } => AuthKind::Oauth2,
            Auth::Digest { .. } => AuthKind::Digest,
            Auth::Jwt { .. } => AuthKind::Jwt,
            Auth::Awssigv4 { .. } => AuthKind::Aws,
        };
        let options = [
            (AuthKind::None, t(lang, "No Auth", "无认证")),
            (AuthKind::Inherit, t(lang, "Inherit from parent", "继承自父级")),
            (AuthKind::Basic, t(lang, "Basic Auth", "Basic 认证")),
            (AuthKind::Bearer, t(lang, "Bearer Token", "Bearer 令牌")),
            (AuthKind::Apikey, t(lang, "API Key", "API Key")),
            (AuthKind::Oauth2, "OAuth 2.0"),
            (AuthKind::Digest, t(lang, "Digest Auth", "Digest 认证")),
            (AuthKind::Jwt, t(lang, "JWT Bearer", "JWT Bearer")),
            (AuthKind::Aws, t(lang, "AWS Signature v4", "AWS Signature v4")),
        ];
        if ui
            .select(&mut kind, &options)
            .w(230.0)
            .tooltip(t(lang, "Authorization type", "认证类型"))
            .changed()
        {
            tab.request.auth = match kind {
                AuthKind::None => Auth::None,
                AuthKind::Inherit => Auth::Inherit,
                AuthKind::Basic => Auth::Basic {
                    username: String::new(),
                    password: String::new(),
                },
                AuthKind::Bearer => Auth::Bearer {
                    token: String::new(),
                },
                AuthKind::Apikey => Auth::Apikey {
                    key: "X-API-Key".to_string(),
                    value: String::new(),
                    location: ApiKeyLocation::Header,
                },
                AuthKind::Oauth2 => Auth::Oauth2 {
                    grant_type: OAuth2Grant::AuthorizationCode,
                    auth_url: String::new(),
                    token_url: String::new(),
                    client_id: String::new(),
                    client_secret: String::new(),
                    scope: String::new(),
                    redirect_uri: "http://localhost:8080/callback".to_string(),
                    client_auth: OAuth2ClientAuth::Header,
                    username: String::new(),
                    password: String::new(),
                    access_token: String::new(),
                    refresh_token: String::new(),
                    expires_at_ms: 0,
                    add_token_to_header: true,
                },
                AuthKind::Digest => Auth::Digest {
                    username: String::new(),
                    password: String::new(),
                },
                AuthKind::Jwt => Auth::Jwt {
                    algorithm: JwtAlgorithm::Hs256,
                    secret: String::new(),
                    payload: "{}".to_string(),
                    prefix: "Bearer".to_string(),
                },
                AuthKind::Aws => Auth::Awssigv4 {
                    access_key: String::new(),
                    secret_key: String::new(),
                    session_token: String::new(),
                    region: "us-east-1".to_string(),
                    service: String::new(),
                },
            };
        }
        match &mut tab.request.auth {
            Auth::None => {
                widgets::hint(
                    ui,
                    t(
                        lang,
                        "No authorization header is added.",
                        "不会添加认证请求头。",
                    ),
                );
            }
            Auth::Inherit => {
                widgets::hint(
                    ui,
                    t(
                        lang,
                        "The nearest folder or collection auth applies. If there is none, no header is added.",
                        "将应用最近的文件夹或集合认证。若没有，则不添加请求头。",
                    ),
                );
            }
            Auth::Basic { username, password } => {
                ui.column().w_fill().gap(8.0).children(|ui| {
                    ui.text(t(lang, "Username", "用户名")).text_sm().muted();
                    ui.text_input(username)
                        .w_fill()
                        .placeholder(t(lang, "username", "用户名"));
                    ui.text(t(lang, "Password", "密码")).text_sm().muted();
                    ui.text_input(password)
                        .password()
                        .revealable()
                        .w_fill()
                        .placeholder(t(lang, "password", "密码"));
                });
            }
            Auth::Bearer { token } => {
                ui.column().w_fill().gap(8.0).children(|ui| {
                    ui.text(t(lang, "Token", "令牌")).text_sm().muted();
                    ui.text_input(token)
                        .password()
                        .revealable()
                        .w_fill()
                        .placeholder("eyJhbGciOi…");
                    widgets::hint(
                        ui,
                        t(
                            lang,
                            "Sent as: Authorization: Bearer <token>",
                            "发送形式：Authorization: Bearer <token>",
                        ),
                    );
                });
            }
            Auth::Apikey { key, value, location } => {
                ui.column().w_fill().gap(8.0).children(|ui| {
                    ui.text(t(lang, "Key", "键")).text_sm().muted();
                    ui.text_input(key).w_fill().placeholder("X-API-Key");
                    ui.text(t(lang, "Value", "值")).text_sm().muted();
                    ui.text_input(value)
                        .password()
                        .revealable()
                        .w_fill()
                        .placeholder(t(lang, "the key", "密钥值"));
                    ui.text(t(lang, "Add to", "添加到")).text_sm().muted();
                    let locations = [
                        (ApiKeyLocation::Header, t(lang, "Header", "请求头")),
                        (ApiKeyLocation::Query, t(lang, "Query parameter", "查询参数")),
                    ];
                    ui.select(location, &locations).w(190.0);
                });
            }
            Auth::Oauth2 {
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
            } => {
                ui.column().w_fill().gap(8.0).children(|ui| {
                    ui.text(t(lang, "Grant type", "授权类型")).text_sm().muted();
                    let grants = [
                        (
                            OAuth2Grant::AuthorizationCode,
                            t(lang, "Authorization Code", "授权码"),
                        ),
                        (
                            OAuth2Grant::ClientCredentials,
                            t(lang, "Client Credentials", "客户端凭证"),
                        ),
                        (OAuth2Grant::Password, t(lang, "Password", "密码")),
                        (OAuth2Grant::RefreshToken, t(lang, "Refresh Token", "刷新令牌")),
                    ];
                    ui.select(grant_type, &grants).w(240.0);
                    ui.text(t(lang, "Authorization URL", "授权 URL"))
                        .text_sm()
                        .muted();
                    ui.text_input(auth_url)
                        .mono()
                        .w_fill()
                        .placeholder("https://auth.example.com/authorize");
                    ui.text(t(lang, "Token URL", "令牌 URL"))
                        .text_sm()
                        .muted();
                    ui.text_input(token_url)
                        .mono()
                        .w_fill()
                        .placeholder("https://auth.example.com/token");
                    ui.text(t(lang, "Client ID", "客户端 ID"))
                        .text_sm()
                        .muted();
                    ui.text_input(client_id).w_fill().mono();
                    ui.text(t(lang, "Client secret", "客户端密钥"))
                        .text_sm()
                        .muted();
                    ui.text_input(client_secret)
                        .password()
                        .revealable()
                        .w_fill();
                    ui.text(t(lang, "Scope", "作用域")).text_sm().muted();
                    ui.text_input(scope)
                        .w_fill()
                        .mono()
                        .placeholder("read:user write:repo");
                    ui.text(t(lang, "Redirect URI", "重定向 URI"))
                        .text_sm()
                        .muted();
                    ui.text_input(redirect_uri)
                        .w_fill()
                        .mono()
                        .placeholder("http://localhost:8080/callback");
                    ui.text(t(
                        lang,
                        "Client credentials go in",
                        "客户端凭证放入位置",
                    ))
                    .text_sm()
                    .muted();
                    let clients = [
                        (
                            OAuth2ClientAuth::Header,
                            t(lang, "Basic auth header", "Basic 认证请求头"),
                        ),
                        (
                            OAuth2ClientAuth::Body,
                            t(lang, "The token request body", "令牌请求正文"),
                        ),
                    ];
                    ui.select(client_auth, &clients).w(220.0);
                    if matches!(grant_type, OAuth2Grant::Password) {
                        ui.text(t(lang, "Username", "用户名")).text_sm().muted();
                        ui.text_input(username).w_fill();
                        ui.text(t(lang, "Password", "密码")).text_sm().muted();
                        ui.text_input(password)
                            .password()
                            .revealable()
                            .w_fill();
                    }
                    if matches!(grant_type, OAuth2Grant::RefreshToken) {
                        ui.text(t(lang, "Refresh token", "刷新令牌"))
                            .text_sm()
                            .muted();
                        ui.text_input(refresh_token)
                            .password()
                            .revealable()
                            .w_fill();
                    }
                    ui.separator();
                    ui.text(t(lang, "Access token", "访问令牌"))
                        .text_sm()
                        .muted();
                    ui.text_input(access_token)
                        .password()
                        .revealable()
                        .w_fill()
                        .placeholder(t(lang, "fetched here, or paste one", "在此获取，或粘贴一个"));
                    ui.checkbox(
                        add_token_to_header,
                        t(
                            lang,
                            "Send as Authorization: Bearer",
                            "以 Authorization: Bearer 发送",
                        ),
                    );
                    if !*add_token_to_header {
                        widgets::hint(
                            ui,
                            t(
                                lang,
                                "The token is added as an access_token query parameter.",
                                "令牌会作为 access_token 查询参数添加。",
                            ),
                        );
                    }
                    let now = cpman_core::time::now_ms();
                    if *expires_at_ms == 0 {
                        widgets::hint(ui, t(lang, "No token fetched yet.", "尚未获取令牌。"));
                    } else if *expires_at_ms > now {
                        widgets::hint(
                            ui,
                            pick(
                                lang,
                                format!(
                                    "The token expires in about {} minute(s).",
                                    (*expires_at_ms - now) / 60_000
                                ),
                                format!(
                                    "令牌大约在 {} 分钟后过期。",
                                    (*expires_at_ms - now) / 60_000
                                ),
                            ),
                        );
                    } else {
                        widgets::note_strip(
                            ui,
                            t(
                                lang,
                                "The access token has expired; fetch a new one.",
                                "访问令牌已过期；请获取新的令牌。",
                            ),
                            cpui::Tone::Warning,
                        );
                    }
                    ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                        let busy = tab.oauth2.is_some();
                        if matches!(grant_type, OAuth2Grant::AuthorizationCode) {
                            if ui
                                .button(t(
                                    lang,
                                    "Authorize in browser",
                                    "在浏览器中授权",
                                ))
                                .primary()
                                .icon(IconName::Globe)
                                .loading(busy)
                                .disabled(busy)
                                .clicked()
                            {
                                actions.push(Action::OAuth2Authorize(key.to_string()));
                            }
                        } else if ui
                            .button(t(lang, "Fetch token", "获取令牌"))
                            .primary()
                            .icon(IconName::Key)
                            .loading(busy)
                            .disabled(busy)
                            .clicked()
                        {
                            actions.push(Action::OAuth2Fetch(key.to_string()));
                        }
                        widgets::hint(
                            ui,
                            t(
                                lang,
                                "Tokens resolve variables first and are saved with the request.",
                                "令牌会先解析变量，并随请求一起保存。",
                            ),
                        );
                    });
                });
            }
            Auth::Digest { username, password } => {
                ui.column().w_fill().gap(8.0).children(|ui| {
                    ui.text(t(lang, "Username", "用户名")).text_sm().muted();
                    ui.text_input(username).w_fill();
                    ui.text(t(lang, "Password", "密码")).text_sm().muted();
                    ui.text_input(password)
                        .password()
                        .revealable()
                        .w_fill();
                    widgets::hint(
                        ui,
                        t(
                            lang,
                            "The first request is sent unauthenticated to read the challenge; the retry carries the Digest header.",
                            "首次请求以未认证方式发送以读取质询；重试时会携带 Digest 请求头。",
                        ),
                    );
                });
            }
            Auth::Jwt {
                algorithm,
                secret,
                payload,
                prefix,
            } => {
                ui.column().w_fill().gap(8.0).children(|ui| {
                    ui.text(t(lang, "Algorithm", "算法")).text_sm().muted();
                    let algorithms = [
                        (JwtAlgorithm::Hs256, "HS256"),
                        (JwtAlgorithm::Hs384, "HS384"),
                        (JwtAlgorithm::Hs512, "HS512"),
                    ];
                    ui.select(algorithm, &algorithms).w(160.0);
                    ui.text(t(lang, "Secret", "密钥")).text_sm().muted();
                    ui.text_input(secret).password().revealable().w_fill();
                    ui.text(t(lang, "Claims (JSON object)", "声明 (JSON 对象)"))
                        .text_sm()
                        .muted();
                    ui.text_input(payload)
                        .multiline(6)
                        .mono()
                        .w_fill()
                        .placeholder("{\n  \"sub\": \"1234567890\"\n}");
                    ui.text(t(lang, "Header prefix", "请求头前缀"))
                        .text_sm()
                        .muted();
                    ui.text_input(prefix)
                        .w(180.0)
                        .placeholder("Bearer");
                    widgets::hint(
                        ui,
                        t(
                            lang,
                            "`iat` is added automatically when missing. The payload can use {{variables}}.",
                            "缺少 `iat` 时会自动添加。载荷中可以使用 {{variables}}。",
                        ),
                    );
                });
            }
            Auth::Awssigv4 {
                access_key,
                secret_key,
                session_token,
                region,
                service,
            } => {
                ui.column().w_fill().gap(8.0).children(|ui| {
                    ui.text(t(lang, "Access key", "访问密钥")).text_sm().muted();
                    ui.text_input(access_key).w_fill().mono();
                    ui.text(t(lang, "Secret key", "秘密密钥")).text_sm().muted();
                    ui.text_input(secret_key)
                        .password()
                        .revealable()
                        .w_fill();
                    ui.text(t(lang, "Session token (optional)", "会话令牌 (可选)"))
                        .text_sm()
                        .muted();
                    ui.text_input(session_token)
                        .password()
                        .revealable()
                        .w_fill();
                    ui.text(t(lang, "Region", "区域")).text_sm().muted();
                    ui.text_input(region)
                        .w(200.0)
                        .mono()
                        .placeholder("us-east-1");
                    ui.text(t(lang, "Service", "服务")).text_sm().muted();
                    ui.text_input(service)
                        .w(200.0)
                        .mono()
                        .placeholder("execute-api");
                    widgets::hint(
                        ui,
                        t(
                            lang,
                            "Signature V4 is computed at send time. Leave the service empty to infer S3 from the host.",
                            "Signature V4 在发送时计算。将服务留空以便从主机推断 S3。",
                        ),
                    );
                });
            }
        }
    });
}

fn tests_page(ui: &mut Ui<'_>, tab: &mut Tab, lang: Lang) {
    scroll_page(ui, |ui| {
        widgets::hint(
            ui,
            t(
                lang,
                "Assertions run after the response arrives and appear in the response's Tests tab.",
                "断言会在响应到达后运行，并显示在响应的“测试”标签页中。",
            ),
        );
        ui.text(t(lang, "Script", "脚本")).text_sm().muted();
        ui.text_input(&mut tab.request.tests)
            .multiline(14)
            .mono()
            .w_fill()
            .placeholder(
                "[status ok] status == 200\n[fast] responseTime < 5000\n[has users] json $.data.users exists\nset token = json $.token\n[content type] header \"Content-Type\" contains \"json\"",
            );
        ui.separator();
        ui.text(t(lang, "Assertion syntax", "断言语法"))
            .font_semibold();
        for line in [
            t(
                lang,
                "[name] condition — a test line; # starts a comment.",
                "[name] 条件 — 一条测试；# 开始注释。",
            ),
            t(
                lang,
                "readers: status, body, header \"Name\", json $.path.to.value",
                "读取源：status、body、header \"Name\"、json $.path.to.value",
            ),
            t(
                lang,
                "operators: == != < <= > >= contains startswith endswith exists missing",
                "操作符：== != < <= > >= contains startswith endswith exists missing",
            ),
            t(
                lang,
                "join conditions with && / and, || / or, and parentheses.",
                "用 && / and、|| / or 和括号组合条件。",
            ),
            t(
                lang,
                "set NAME = reader — capture a value for later requests and iterations.",
                "set NAME = 读取源 — 为后续请求和迭代捕获一个值。",
            ),
        ] {
            ui.text(line).text_sm().muted();
        }
    });
}

fn details_page(ui: &mut Ui<'_>, tab: &mut Tab, lang: Lang) {
    scroll_page(ui, |ui| {
        ui.column().w_fill().gap(6.0).children(|ui| {
            ui.text(t(lang, "Description", "描述")).text_sm().muted();
            ui.text_input(&mut tab.request.description)
                .multiline(5)
                .w_fill()
                .placeholder(t(
                    lang,
                    "What this request does, and anything worth knowing.",
                    "说明此请求的作用以及其他值得注意的信息。",
                ));
        });
        ui.column().w_fill().gap(6.0).children(|ui| {
            ui.text(t(lang, "Request ID", "请求 ID"))
                .text_sm()
                .muted();
            ui.container(
                Style::row()
                    .w_fill()
                    .px(10.0)
                    .py(6.0)
                    .bg(ui.theme().muted)
                    .rounded(ui.theme().radius),
            )
            .children(|ui| {
                ui.text(&tab.request.id).mono().text_sm().selectable();
            });
        });
        widgets::hint(
            ui,
            t(
                lang,
                "The name, method, body and auth are saved with the request. Variables resolve from the active environment, then the collection.",
                "名称、方法、正文和认证会随请求一起保存。变量会先从活动环境解析，然后从集合解析。",
            ),
        );
    });
}

fn scroll_page(ui: &mut Ui<'_>, f: impl FnOnce(&mut Ui<'_>)) {
    ui.scroll()
        .style(
            Style::column()
                .w_fill()
                .h_fill()
                .p(14.0)
                .gap(10.0),
        )
        .children(f);
}
