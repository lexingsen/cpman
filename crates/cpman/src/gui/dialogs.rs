//! Dialogs and sheets: naming, deleting, importing, exporting, settings and environments.

use std::path::Path;

use cpman_core::model::{Appearance, Environment, Language};
use cpui::{IconName, Scrollbar, Style, Tone, Ui};

use super::i18n::{pick, t, Lang};
use super::widgets::{self, KvOptions};
use super::{Action, DeleteTarget, Gui, ImportMode, ItemKind, NameKind, tools};

const NAME: &str = "cpman-name";
const DELETE: &str = "cpman-delete";
const IMPORT: &str = "cpman-import";
const EXPORT: &str = "cpman-export";
const SETTINGS: &str = "cpman-settings";
const ENVIRONMENTS: &str = "cpman-environments";
const ABOUT: &str = "cpman-about";
const AI_HELP: &str = "cpman-ai";

pub(super) fn render(ui: &mut Ui<'_>, gui: &mut Gui, actions: &mut Vec<Action>, lang: Lang) {
    name_dialog(ui, gui, lang);
    import_dialog(ui, gui, lang);
    export_dialog(ui, gui, actions, lang);
    settings_sheet(ui, gui, lang);
    environments_sheet(ui, gui, lang);
    ai_help_sheet(ui, gui, actions, lang);
    about_dialog(ui, gui, lang);
    delete_dialog(ui, gui, lang);
    tools::render(ui, gui, actions, lang);
}

fn name_dialog(ui: &mut Ui<'_>, gui: &mut Gui, lang: Lang) {
    if gui.state.dialogs.name.is_none() {
        return;
    }
    if !ui.is_dialog_open(NAME) {
        ui.open_dialog(NAME);
    }
    if ui.dialog_dismissed(NAME) {
        gui.state.dialogs.name = None;
        return;
    }
    let Some(dialog) = gui.state.dialogs.name.as_ref() else {
        return;
    };
    let (title, confirm, hint) = match dialog.kind {
        NameKind::Collection => (
            t(lang, "New collection", "新建集合"),
            t(lang, "Create collection", "创建集合"),
            t(
                lang,
                "Collections hold folders and requests.",
                "集合用于存放文件夹和请求。",
            ),
        ),
        NameKind::Folder => (
            t(lang, "New folder", "新建文件夹"),
            t(lang, "Create folder", "创建文件夹"),
            t(
                lang,
                "Folders group requests and can nest inside each other.",
                "文件夹用于归组请求，且可以相互嵌套。",
            ),
        ),
        NameKind::Rename => (
            t(lang, "Rename", "重命名"),
            t(lang, "Rename", "重命名"),
            t(lang, "Pick a new name.", "输入一个新名称。"),
        ),
    };
    let mut confirmed = false;
    let mut cancelled = false;
    {
        let dialog = gui.state.dialogs.name.as_mut().expect("checked above");
        ui.dialog(NAME).title(title).children(|ui| {
            ui.text(hint).text_sm().muted();
            let input = ui
                .text_input(&mut dialog.value)
                .placeholder(t(lang, "Name", "名称"))
                .autofocus()
                .w_fill();
            if input.submitted() {
                confirmed = true;
            }
            ui.row().w_fill().justify_end().gap(8.0).children(|ui| {
                if ui.button(t(lang, "Cancel", "取消")).clicked() {
                    cancelled = true;
                }
                if ui
                    .button(confirm)
                    .primary()
                    .disabled(dialog.value.trim().is_empty())
                    .clicked()
                {
                    confirmed = true;
                }
            });
        });
    }
    if confirmed {
        ui.close_dialog(NAME);
        gui.confirm_name();
    } else if cancelled {
        ui.close_dialog(NAME);
        gui.state.dialogs.name = None;
    }
}

fn delete_dialog(ui: &mut Ui<'_>, gui: &mut Gui, lang: Lang) {
    if gui.state.dialogs.delete.is_none() {
        return;
    }
    if !ui.is_dialog_open(DELETE) {
        ui.open_dialog(DELETE);
    }
    if ui.dialog_dismissed(DELETE) {
        gui.state.dialogs.delete = None;
        return;
    }
    let Some(target) = gui.state.dialogs.delete.as_ref() else {
        return;
    };
    let (title, description) = match target.kind {
        ItemKind::Collection => (
            pick(
                lang,
                format!("Delete “{}”?", target.name),
                format!("删除“{}”？", target.name),
            ),
            pick(
                lang,
                "Every folder and request inside it goes too. This cannot be undone."
                    .to_string(),
                "其中的所有文件夹和请求也会一并删除。此操作无法撤销。".to_string(),
            ),
        ),
        ItemKind::Folder => (
            pick(
                lang,
                format!("Delete “{}”?", target.name),
                format!("删除“{}”？", target.name),
            ),
            pick(
                lang,
                "Every request inside the folder goes too. This cannot be undone.".to_string(),
                "文件夹内的所有请求也会一并删除。此操作无法撤销。".to_string(),
            ),
        ),
        ItemKind::Request => (
            pick(
                lang,
                format!("Delete “{}”?", target.name),
                format!("删除“{}”？", target.name),
            ),
            pick(
                lang,
                "The request is removed from its collection. This cannot be undone.".to_string(),
                "该请求将从所属集合中移除。此操作无法撤销。".to_string(),
            ),
        ),
        ItemKind::Environment => (
            pick(
                lang,
                format!("Delete “{}”?", target.name),
                format!("删除“{}”？", target.name),
            ),
            pick(
                lang,
                "Its variables stop resolving. This cannot be undone.".to_string(),
                "其中的变量将不再解析。此操作无法撤销。".to_string(),
            ),
        ),
    };
    let confirmed = ui
        .alert_dialog(DELETE, title)
        .description(description)
        .confirm(t(lang, "Delete", "删除"))
        .danger()
        .confirmed();
    if confirmed {
        ui.close_dialog(DELETE);
        gui.confirm_delete();
    }
}

fn import_dialog(ui: &mut Ui<'_>, gui: &mut Gui, lang: Lang) {
    if gui.state.dialogs.import.is_none() {
        return;
    }
    if !ui.is_dialog_open(IMPORT) {
        ui.open_dialog(IMPORT);
    }
    if ui.dialog_dismissed(IMPORT) {
        gui.state.dialogs.import = None;
        return;
    }
    let mut confirmed = false;
    let mut cancelled = false;
    let (mode, text) = {
        let dialog = gui
            .state
            .dialogs
            .import
            .as_mut()
            .expect("checked above");
        let modes = [
            (ImportMode::Postman, "Postman"),
            (ImportMode::Curl, "cURL"),
            (ImportMode::OpenApi, "OpenAPI"),
        ];
        ui.dialog(IMPORT)
            .title(t(lang, "Import", "导入"))
            .children(|ui| {
                ui.tabs(&mut dialog.mode, &modes).line();
                ui.text(match dialog.mode {
                    ImportMode::Postman => t(
                        lang,
                        "Paste a Postman Collection or Environment v2.1 export (JSON).",
                        "粘贴 Postman 集合或环境 v2.1 导出内容（JSON）。",
                    ),
                    ImportMode::Curl => t(
                        lang,
                        "Paste a cURL command. It becomes a request in the selected collection.",
                        "粘贴 cURL 命令，它将成为所选集合中的一个请求。",
                    ),
                    ImportMode::OpenApi => t(
                        lang,
                        "Paste an OpenAPI 3.x or Swagger 2.0 document as JSON or YAML. Each tag becomes a folder.",
                        "粘贴 JSON 或 YAML 格式的 OpenAPI 3.x 或 Swagger 2.0 文档。每个标签会变成一个文件夹。",
                    ),
                })
                .text_sm()
                .muted();
                ui.textarea(&mut dialog.text)
                    .multiline(12)
                    .mono()
                    .w_fill()
                    .placeholder(match dialog.mode {
                        ImportMode::Postman => {
                            "{\n  \"info\": { \"name\": \"My Collection\", \"schema\": \"…v2.1.0\" },\n  \"item\": []\n}"
                        }
                        ImportMode::Curl => {
                            "curl -X POST https://api.example.com/items -H 'Content-Type: application/json' -d '{\"name\":\"one\"}'"
                        }
                        ImportMode::OpenApi => {
                            "openapi: 3.0.0\ninfo:\n  title: Example\npaths:\n  /items:\n    get:\n      summary: List items"
                        }
                    });
                ui.row().w_fill().justify_end().gap(8.0).children(|ui| {
                    if ui.button(t(lang, "Cancel", "取消")).clicked() {
                        cancelled = true;
                    }
                    if ui
                        .button(t(lang, "Import", "导入"))
                        .primary()
                        .disabled(dialog.text.trim().is_empty())
                        .clicked()
                    {
                        confirmed = true;
                    }
                });
            });
        (dialog.mode, dialog.text.clone())
    };
    if cancelled {
        ui.close_dialog(IMPORT);
        gui.state.dialogs.import = None;
    } else if confirmed {
        let result = match mode {
            ImportMode::Curl => gui.import_curl(&text),
            ImportMode::OpenApi => gui.import_openapi(&text),
            ImportMode::Postman => gui.import_postman(&text),
        };
        match result {
            Ok(summary) => {
                ui.close_dialog(IMPORT);
                gui.state.dialogs.import = None;
                gui.note(summary, Tone::Success);
            }
            Err(error) => gui.note(
                pick(
                    lang,
                    format!("Import failed: {error}"),
                    format!("导入失败：{error}"),
                ),
                Tone::Danger,
            ),
        }
    }
}

fn export_dialog(ui: &mut Ui<'_>, gui: &mut Gui, actions: &mut Vec<Action>, lang: Lang) {
    if gui.state.dialogs.export.is_none() {
        return;
    }
    if !ui.is_dialog_open(EXPORT) {
        ui.open_dialog(EXPORT);
    }
    if ui.dialog_dismissed(EXPORT) {
        gui.state.dialogs.export = None;
        return;
    }
    let mut cancelled = false;
    let mut save = false;
    let mut copy = false;
    {
        let dialog = gui
            .state
            .dialogs
            .export
            .as_mut()
            .expect("checked above");
        ui.dialog(EXPORT)
            .title(t(lang, "Export collection", "导出集合"))
            .children(|ui| {
                ui.text(t(
                    lang,
                    "Postman Collection v2.1 JSON. Save it to a file or copy it.",
                    "Postman 集合 v2.1 JSON。可以保存到文件或直接复制。",
                ))
                .text_sm()
                .muted();
                ui.text(t(lang, "File name", "文件名")).text_sm().muted();
                ui.text_input(&mut dialog.path)
                    .w_fill()
                    .mono()
                    .placeholder("collection.postman.json");
                widgets::hint(
                    ui,
                    pick(
                        lang,
                        format!(
                            "Relative names are written under {}",
                            gui.store.home.display()
                        ),
                        format!("相对路径的文件将写入 {} 下", gui.store.home.display()),
                    ),
                );
                let mut json = dialog.json.clone();
                ui.text_input(&mut json)
                    .read_only()
                    .multiline(12)
                    .mono()
                    .w_fill();
                ui.row().w_fill().justify_end().gap(8.0).children(|ui| {
                    if ui.button(t(lang, "Cancel", "取消")).clicked() {
                        cancelled = true;
                    }
                    if ui.button(t(lang, "Copy JSON", "复制 JSON")).clicked() {
                        copy = true;
                    }
                    if ui
                        .button(t(lang, "Save file", "保存文件"))
                        .primary()
                        .icon(IconName::Download)
                        .disabled(dialog.path.trim().is_empty())
                        .clicked()
                    {
                        save = true;
                    }
                });
            });
    }
    if copy {
        if let Some(dialog) = &gui.state.dialogs.export {
            actions.push(Action::Copy(
                dialog.json.clone(),
                t(lang, "Collection JSON", "集合 JSON").to_string(),
            ));
        }
    } else if cancelled {
        ui.close_dialog(EXPORT);
        gui.state.dialogs.export = None;
    } else if save {
        let Some(dialog) = gui.state.dialogs.export.as_ref() else {
            return;
        };
        let raw = dialog.path.trim();
        let path = if Path::new(raw).is_absolute() {
            std::path::PathBuf::from(raw)
        } else {
            gui.store.home.join(raw)
        };
        match std::fs::write(&path, &dialog.json) {
            Ok(()) => {
                let path = path.clone();
                ui.close_dialog(EXPORT);
                gui.state.dialogs.export = None;
                gui.note(
                    pick(
                        lang,
                        format!("Wrote {}", path.display()),
                        format!("已写入 {}", path.display()),
                    ),
                    Tone::Success,
                );
            }
            Err(error) => gui.note(
                pick(
                    lang,
                    format!("Could not write the file: {error}"),
                    format!("无法写入文件：{error}"),
                ),
                Tone::Danger,
            ),
        }
    }
}

fn settings_sheet(ui: &mut Ui<'_>, gui: &mut Gui, lang: Lang) {
    if !gui.state.dialogs.settings_open {
        return;
    }
    if !ui.is_dialog_open(SETTINGS) {
        ui.open_dialog(SETTINGS);
    }
    if ui.dialog_dismissed(SETTINGS) {
        gui.state.dialogs.settings_open = false;
        return;
    }
    let mut changed = false;
    let mut close = false;
    let home = gui.store.home.clone();
    {
        let settings = &mut gui.store.workspace.settings;
        let sheet_w = widgets::sheet_width(ui);
        ui.sheet(SETTINGS)
            .size(sheet_w)
            .children(|ui| {
                if widgets::sheet_header(
                    ui,
                    lang,
                    t(lang, "Settings", "设置"),
                    t(
                        lang,
                        "Stored in workspace.json next to your collections.",
                        "保存在与集合相同的 workspace.json 中。",
                    ),
                ) {
                    close = true;
                }
                let (_, window_height) = ui.window_size();
                ui.scroll()
                    .style(
                        Style::column()
                            .w_fill()
                            .mr(-12.0)
                            .h((window_height - 170.0).max(240.0))
                            .gap(10.0),
                    )
                    .scrollbar(Scrollbar::Auto)
                    .scrollbar_gutter()
                    .children(|ui| {
                ui.text(t(lang, "Appearance", "外观")).font_semibold();
                        ui.text(t(lang, "Interface language", "界面语言"))
                            .text_sm()
                            .muted();
                        let languages = [
                            (
                                Language::System,
                                t(lang, "Follow the system", "跟随系统"),
                            ),
                            (Language::English, "English"),
                            (Language::Chinese, "简体中文"),
                        ];
                        if ui
                            .select(&mut settings.language, &languages)
                            .w_fill()
                            .changed()
                        {
                            changed = true;
                        }
                        let appearances = [
                            (
                                Appearance::System,
                                t(lang, "Follow the system", "跟随系统"),
                            ),
                            (Appearance::Light, t(lang, "Light", "浅色")),
                            (Appearance::Dark, t(lang, "Dark", "深色")),
                        ];
                        if ui
                            .select(&mut settings.appearance, &appearances)
                            .w_fill()
                            .changed()
                        {
                            changed = true;
                        }
                        ui.separator();
                        ui.text(t(lang, "Sending", "发送")).font_semibold();
                        ui.text(t(lang, "Timeout in seconds", "超时时间（秒）"))
                            .text_sm()
                            .muted();
                        if ui
                            .number_input(&mut settings.timeout_secs, 1..=600)
                            .w(140.0)
                            .changed()
                        {
                            changed = true;
                        }
                        if ui
                            .checkbox(
                                &mut settings.follow_redirects,
                                t(lang, "Follow redirects", "跟随重定向"),
                            )
                            .changed()
                        {
                            changed = true;
                        }
                        if ui
                            .checkbox(
                                &mut settings.verify_tls,
                                t(lang, "Verify TLS certificates", "校验 TLS 证书"),
                            )
                            .changed()
                        {
                            changed = true;
                        }
                        ui.separator();
                        ui.text(t(lang, "Network", "网络")).font_semibold();
                        ui.text(t(lang, "Proxy URL", "代理 URL")).text_sm().muted();
                        if ui
                            .text_input(&mut settings.proxy_url)
                            .w_fill()
                            .mono()
                            .placeholder("http://127.0.0.1:8080")
                            .changed()
                        {
                            changed = true;
                        }
                        ui.text(t(
                            lang,
                            "Hosts that bypass the proxy",
                            "不经过代理的主机",
                        ))
                        .text_sm()
                        .muted();
                        if ui
                            .text_input(&mut settings.proxy_no_proxy)
                            .w_fill()
                            .mono()
                            .placeholder("localhost, 127.0.0.1, .internal")
                            .changed()
                        {
                            changed = true;
                        }
                        if ui
                            .checkbox(
                                &mut settings.accept_cookies,
                                t(lang, "Keep cookies between requests", "在请求之间保留 Cookie"),
                            )
                            .changed()
                        {
                            changed = true;
                        }
                        ui.text(t(
                            lang,
                            "Client certificate and key (PEM, for mutual TLS)",
                            "客户端证书与私钥（PEM，用于双向 TLS）",
                        ))
                        .text_sm()
                        .muted();
                        if ui
                            .text_input(&mut settings.client_cert_path)
                            .w_fill()
                            .mono()
                            .placeholder(r"C:\path\to\client.pem")
                            .changed()
                        {
                            changed = true;
                        }
                        if ui
                            .text_input(&mut settings.client_key_path)
                            .w_fill()
                            .mono()
                            .placeholder(r"C:\path\to\client.key")
                            .changed()
                        {
                            changed = true;
                        }
                        ui.text(t(lang, "Extra CA roots (PEM bundle)", "额外 CA 根证书（PEM 包）"))
                            .text_sm()
                            .muted();
                        if ui
                            .text_input(&mut settings.ca_cert_path)
                            .w_fill()
                            .mono()
                            .placeholder(r"C:\path\to\ca.pem")
                            .changed()
                        {
                            changed = true;
                        }
                        widgets::hint(
                            ui,
                            t(
                                lang,
                                "The CLI and MCP server read the same proxy and certificate settings.",
                                "CLI 与 MCP 服务器使用相同的代理和证书设置。",
                            ),
                        );
                        ui.separator();
                        ui.text(t(lang, "Data", "数据")).font_semibold();
                        widgets::hint(
                            ui,
                            t(
                                lang,
                                "The CLI, the MCP server and this window share these files.",
                                "CLI、MCP 服务器和这个窗口共享这些文件。",
                            ),
                        );
                        ui.container(
                            Style::row()
                                .w_fill()
                                .px(10.0)
                                .py(6.0)
                                .bg(ui.theme().muted)
                                .rounded(ui.theme().radius),
                        )
                        .children(|ui| {
                            ui.text(home.display().to_string())
                                .mono()
                                .text_sm()
                                .selectable()
                                .w_fill();
                        });
                    });
                ui.row().w_fill().justify_end().gap(8.0).children(|ui| {
                    if ui
                        .button(t(lang, "Done", "完成"))
                        .primary()
                        .clicked()
                    {
                        close = true;
                    }
                });
            });
    }
    if changed && let Err(error) = gui.store.save_workspace() {
        gui.note(format!("{error}"), Tone::Danger);
    }
    if close {
        ui.close_dialog(SETTINGS);
        gui.state.dialogs.settings_open = false;
    }
}

fn environments_sheet(ui: &mut Ui<'_>, gui: &mut Gui, lang: Lang) {
    if !gui.state.dialogs.environments_open {
        return;
    }
    if !ui.is_dialog_open(ENVIRONMENTS) {
        ui.open_dialog(ENVIRONMENTS);
    }
    if ui.dialog_dismissed(ENVIRONMENTS) {
        gui.state.dialogs.environments_open = false;
        return;
    }
    let mut changed = false;
    let mut close = false;
    let mut create = false;
    let mut delete = false;
    let mut selected = gui.state.dialogs.env_tab.clone();
    {
        let environments = &mut gui.store.workspace.environments;
        let options: Vec<(Option<String>, String)> = environments
            .iter()
            .map(|environment| (Some(environment.id.clone()), environment.name.clone()))
            .collect();
        let sheet_w = widgets::sheet_width(ui);
        ui.sheet(ENVIRONMENTS)
            .size(sheet_w)
            .children(|ui| {
                if widgets::sheet_header(
                    ui,
                    lang,
                    t(lang, "Environments", "环境"),
                    t(
                        lang,
                        "Variables here override collection variables of the same name.",
                        "此处的变量会覆盖同名的集合变量。",
                    ),
                ) {
                    close = true;
                }
                ui.row().w_fill().gap(6.0).items_center().children(|ui| {
                    if environments.is_empty() {
                        ui.text(t(lang, "No environments yet.", "还没有环境。"))
                            .text_sm()
                            .muted()
                            .w_fill();
                    } else if ui.select(&mut selected, &options).w_fill().changed() {
                        changed = true;
                    }
                    if ui
                        .button(t(lang, "New", "新建"))
                        .ghost()
                        .small()
                        .icon(IconName::Plus)
                        .tooltip(t(lang, "New environment", "新建环境"))
                        .clicked()
                    {
                        create = true;
                    }
                    if ui
                        .button(t(lang, "Delete", "删除"))
                        .ghost()
                        .small()
                        .icon(IconName::Trash)
                        .icon_only()
                        .disabled(selected.is_none())
                        .tooltip(t(lang, "Delete this environment", "删除此环境"))
                        .clicked()
                    {
                        delete = true;
                    }
                });
                if let Some(environment) = environments
                    .iter_mut()
                    .find(|environment| Some(&environment.id) == selected.as_ref())
                {
                    ui.text(t(lang, "Name", "名称")).text_sm().muted();
                    if ui.text_input(&mut environment.name).w_fill().changed() {
                        changed = true;
                    }
                    ui.text(t(lang, "Variables", "变量")).text_sm().muted();
                    if widgets::kv_editor(
                        ui,
                        &mut environment.variables,
                        KvOptions {
                            multipart: false,
                            secret: true,
                        },
                        lang,
                    ) {
                        changed = true;
                    }
                    widgets::hint(
                        ui,
                        t(
                            lang,
                            "Secret values stay masked here and are left out of exports unless asked for.",
                            "密钥值在此处保持隐藏，除非明确要求，否则不会包含在导出中。",
                        ),
                    );
                    if ui
                        .button(t(lang, "Activate for this window", "在此窗口中启用"))
                        .ghost()
                        .small()
                        .icon(IconName::Check)
                        .disabled(
                            gui.store.workspace.active_environment.as_deref()
                                == Some(environment.id.as_str()),
                        )
                        .clicked()
                    {
                        let id = environment.id.clone();
                        gui.store.workspace.active_environment = Some(id);
                        changed = true;
                    }
                }
                ui.spacer();
                ui.row().w_fill().justify_end().gap(8.0).children(|ui| {
                    if ui.button(t(lang, "Done", "完成")).primary().clicked() {
                        close = true;
                    }
                });
            });
        if create {
            let environment = Environment::new(t(lang, "New environment", "新环境"));
            selected = Some(environment.id.clone());
            environments.push(environment);
            changed = true;
        }
        if delete && let Some(id) = selected.clone() {
            let name = environments
                .iter()
                .find(|environment| environment.id == id)
                .map(|environment| environment.name.clone())
                .unwrap_or_else(|| t(lang, "environment", "环境").to_string());
            gui.state.dialogs.delete = Some(DeleteTarget {
                id,
                name,
                kind: ItemKind::Environment,
            });
            selected = None;
        }
    }
    gui.state.dialogs.env_tab = selected;
    if changed {
        if let Err(error) = gui.store.save_workspace() {
            gui.note(format!("{error}"), Tone::Danger);
        }
    }
    if close {
        ui.close_dialog(ENVIRONMENTS);
        gui.state.dialogs.environments_open = false;
    }
}

fn snippet(
    ui: &mut Ui<'_>,
    actions: &mut Vec<Action>,
    lang: Lang,
    code: &str,
    lines: u32,
    what: (&'static str, &'static str),
) {
    let mut text = code.to_string();
    if lines <= 1 {
        ui.text_input(&mut text).read_only().mono().w_fill();
    } else {
        ui.textarea(&mut text)
            .read_only()
            .multiline(lines)
            .mono()
            .w_fill();
    }
    ui.row().w_fill().justify_end().children(|ui| {
        if ui
            .button(t(lang, "Copy", "复制"))
            .small()
            .icon(IconName::Copy)
            .clicked()
        {
            actions.push(Action::Copy(
                code.to_string(),
                t(lang, what.0, what.1).to_string(),
            ));
        }
    });
}

fn ai_help_sheet(ui: &mut Ui<'_>, gui: &mut Gui, actions: &mut Vec<Action>, lang: Lang) {
    if !gui.state.dialogs.ai_help_open {
        return;
    }
    if !ui.is_dialog_open(AI_HELP) {
        ui.open_dialog(AI_HELP);
    }
    if ui.dialog_dismissed(AI_HELP) {
        gui.state.dialogs.ai_help_open = false;
        return;
    }

    let home = gui.store.home.clone();
    let home_text = home.display().to_string();
    let claude = format!("claude mcp add cpman -- cpman mcp --home \"{home_text}\"");
    let codex = format!(
        "[mcp_servers.cpman]\ncommand = \"cpman\"\nargs = [\"mcp\", \"--home\", \"{}\"]",
        home_text.replace('\\', "\\\\").replace('"', "\\\"")
    );
    let json = serde_json::to_string_pretty(&serde_json::json!({
        "mcpServers": {
            "cpman": {
                "command": "cpman",
                "args": ["mcp", "--home", home_text],
            }
        }
    }))
    .unwrap_or_default();

    let mut close = false;
    let sheet_w = widgets::sheet_width(ui);
    ui.sheet(AI_HELP)
        .size(sheet_w)
        .children(|ui| {
            if widgets::sheet_header(
                ui,
                lang,
                t(lang, "AI integration", "AI 集成"),
                t(
                    lang,
                    "Point Claude Code, Codex and other agents at this workspace through MCP.",
                    "通过 MCP 让 Claude Code、Codex 等 AI 代理直接使用这个工作区。",
                ),
            ) {
                close = true;
            }
            let (_, window_height) = ui.window_size();
            ui.scroll()
                .style(
                    Style::column()
                        .w_fill()
                        .mr(-12.0)
                        .h((window_height - 170.0).max(240.0))
                        .gap(10.0),
                )
                .scrollbar(Scrollbar::Auto)
                .scrollbar_gutter()
                .children(|ui| {
                    ui.text(t(lang, "How it works", "工作方式")).font_semibold();
                    ui.text(t(
                        lang,
                        "The desktop window, the `cpman` CLI and the `cpman mcp` server share one workspace: workspace.json, history.json and cookies.json. A request saved by an agent appears here; an environment activated here applies to the agent's next call.",
                        "桌面窗口、`cpman` CLI 和 `cpman mcp` 服务器共享同一个工作区：workspace.json、history.json 和 cookies.json。代理保存的请求会立即出现在窗口中，窗口中激活的环境也会作用于代理的下一次调用。",
                    ))
                    .text_sm()
                    .muted();
                    widgets::hint(
                        ui,
                        t(
                            lang,
                            "The commands below include --home so the agent opens this exact data directory.",
                            "下面的命令都带上了 --home，确保代理打开的就是当前数据目录。",
                        ),
                    );

                    ui.separator();
                    ui.text(t(lang, "1 · MCP server", "1 · MCP 服务器")).font_semibold();
                    ui.text(t(
                        lang,
                        "`cpman mcp` speaks JSON-RPC 2.0 over stdio and exposes 41 tools: collections, requests, sending, environments, history, import/export, collection runner, OAuth 2.0, cookies, WebSocket and settings.",
                        "`cpman mcp` 通过 stdio 提供 JSON-RPC 2.0，共 41 个工具：集合、请求、发送、环境、历史、导入导出、集合运行器、OAuth 2.0、Cookie、WebSocket 和设置。",
                    ))
                    .text_sm()
                    .muted();
                    snippet(ui, actions, lang, "cpman mcp", 1, ("MCP command", "MCP 命令"));

                    ui.separator();
                    ui.text(t(lang, "2 · Claude Code", "2 · Claude Code")).font_semibold();
                    ui.text(t(lang, "Register the server:", "注册 MCP 服务器："))
                        .text_sm()
                        .muted();
                    snippet(
                        ui,
                        actions,
                        lang,
                        &claude,
                        1,
                        ("Claude Code command", "Claude Code 命令"),
                    );
                    ui.text(t(
                        lang,
                        "Install the bundled skill so Claude knows when to reach for CPMan:",
                        "安装内置 Skill，让 Claude 知道何时调用 CPMan：",
                    ))
                    .text_sm()
                    .muted();
                    snippet(
                        ui,
                        actions,
                        lang,
                        "cpman skill install",
                        1,
                        ("skill command", "Skill 命令"),
                    );
                    ui.text(t(
                        lang,
                        "`cpman skill print` shows the skill; `cpman skill path` prints where it installs.",
                        "`cpman skill print` 查看 Skill 内容；`cpman skill path` 显示安装位置。",
                    ))
                    .text_sm()
                    .muted();

                    ui.separator();
                    ui.text(t(lang, "3 · OpenAI Codex CLI", "3 · OpenAI Codex CLI"))
                        .font_semibold();
                    ui.text(t(
                        lang,
                        "Add this to ~/.codex/config.toml. If `cpman` is not on PATH, use the full path to cpman.exe as command.",
                        "在 ~/.codex/config.toml 中加入以下内容。如果 `cpman` 不在 PATH 中，请把 command 改成 cpman.exe 的完整路径。",
                    ))
                    .text_sm()
                    .muted();
                    snippet(ui, actions, lang, &codex, 4, ("Codex config", "Codex 配置"));

                    ui.separator();
                    ui.text(t(lang, "4 · Other MCP clients", "4 · 其他 MCP 客户端"))
                        .font_semibold();
                    ui.text(t(
                        lang,
                        "Claude Desktop, Cursor, Windsurf and similar clients use the same JSON shape:",
                        "Claude Desktop、Cursor、Windsurf 等客户端使用相同的 JSON 配置：",
                    ))
                    .text_sm()
                    .muted();
                    snippet(
                        ui,
                        actions,
                        lang,
                        &json,
                        json.lines().count().max(4) as u32,
                        ("MCP config", "MCP 配置"),
                    );

                    ui.separator();
                    ui.text(t(lang, "What agents can do", "代理能做什么")).font_semibold();
                    for line in [
                        t(
                            lang,
                            "· Browse and edit collections, folders and requests; send them and read responses.",
                            "· 浏览、编辑集合、文件夹和请求；发送请求并读取响应。",
                        ),
                        t(
                            lang,
                            "· Manage environments and variables, history, cookies and workspace settings.",
                            "· 管理环境与变量、历史、Cookie 和工作区设置。",
                        ),
                        t(
                            lang,
                            "· Run collection tests, generate client code, import Postman/OpenAPI/cURL, fetch OAuth 2.0 tokens and send WebSocket frames.",
                            "· 运行集合测试、生成客户端代码、导入 Postman/OpenAPI/cURL、获取 OAuth 2.0 token、发送 WebSocket 帧。",
                        ),
                    ] {
                        ui.text(line).text_sm();
                    }
                    widgets::hint(
                        ui,
                        t(
                            lang,
                            "Agents can read variables marked secret through get_environment. Use a separate --home directory for experiments, and review generated code or cURL before sharing it.",
                            "代理可以通过 get_environment 读取标记为 secret 的变量。做实验时请用独立的 --home 目录；分享生成的代码或 cURL 前请先检查是否包含密钥。",
                        ),
                    );
                    ui.text(t(lang, "Data directory", "数据目录"))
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
                        ui.text(home_text.clone())
                            .mono()
                            .text_sm()
                            .selectable()
                            .w_fill();
                    });
                });
            ui.row().w_fill().justify_end().gap(8.0).children(|ui| {
                if ui.button(t(lang, "Done", "完成")).primary().clicked() {
                    close = true;
                }
            });
        });
    if close {
        ui.close_dialog(AI_HELP);
        gui.state.dialogs.ai_help_open = false;
    }
}

fn about_dialog(ui: &mut Ui<'_>, gui: &mut Gui, lang: Lang) {
    if !gui.state.dialogs.about_open {
        return;
    }
    if !ui.is_dialog_open(ABOUT) {
        ui.open_dialog(ABOUT);
    }
    if ui.dialog_dismissed(ABOUT) {
        gui.state.dialogs.about_open = false;
        return;
    }
    let mut close = false;
    ui.dialog(ABOUT)
        .title(t(lang, "About CPMan", "关于 CPMan"))
        .children(|ui| {
            ui.row().gap(8.0).items_center().children(|ui| {
                let accent = ui.theme().accent;
                ui.icon(IconName::Zap).size(22.0).text_color(accent);
                ui.text(format!("CPMan {}", cpman_core::VERSION))
                    .font_semibold()
                    .text_size(16.0);
            });
            ui.text(t(
                lang,
                "A small API client built with Rust and CPUI.",
                "一个用 Rust 和 CPUI 构建的小型 API 客户端。",
            ))
            .muted();
            ui.text(t(
                lang,
                "The same workspace is open to three surfaces:",
                "同一个工作区可通过三种方式访问：",
            ))
            .text_sm()
            .muted();
            for line in [
                t(
                    lang,
                    "· This window, for editing and exploring.",
                    "· 这个窗口，用于编辑和浏览。",
                ),
                t(
                    lang,
                    "· `cpman` on the command line, for scripts and quick calls.",
                    "· 命令行中的 `cpman`，用于脚本和快速调用。",
                ),
                t(
                    lang,
                    "· `cpman mcp`, an MCP server whose tools an AI agent can call.",
                    "· `cpman mcp`，一个可供 AI 代理调用其工具的 MCP 服务器。",
                ),
            ] {
                ui.text(line).text_sm();
            }
            widgets::hint(
                ui,
                t(
                    lang,
                    "Open Help → AI Integration for MCP and skill setup. The README has every command.",
                    "在「帮助 → AI 集成」中查看 MCP 与 Skill 配置。README 中列出了所有命令。",
                ),
            );
            ui.row().w_fill().justify_end().children(|ui| {
                if ui.button(t(lang, "Close", "关闭")).primary().clicked() {
                    close = true;
                }
            });
        });
    if close {
        ui.close_dialog(ABOUT);
        gui.state.dialogs.about_open = false;
    }
}
