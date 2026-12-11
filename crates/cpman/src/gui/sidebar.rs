//! The left pane: the collection tree and the request history.

use std::collections::BTreeSet;

use cpman_core::model::{HistoryEntry, Item, Workspace};
use cpman_core::store::Store;
use cpman_core::time::{ago, now_ms};
use cpui::{IconName, Style, TreeUi, Ui};

use super::i18n::{pick, t, Lang};
use super::{Action, method_label, status_tone};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum SidePane {
    #[default]
    Collections,
    History,
}

pub(crate) struct Sidebar {
    pub selected: Option<String>,
    pub expanded: BTreeSet<String>,
    pub query: String,
    pub pane: SidePane,
}

impl Default for Sidebar {
    fn default() -> Self {
        Self {
            selected: None,
            expanded: BTreeSet::new(),
            query: String::new(),
            pane: SidePane::Collections,
        }
    }
}

pub(super) fn render(
    ui: &mut Ui<'_>,
    store: &Store,
    sidebar: &mut Sidebar,
    actions: &mut Vec<Action>,
    lang: Lang,
) {
    let theme = ui.theme();
    let workspace = &store.workspace;
    ui.column()
        .w_fill()
        .h_fill()
        .gap(8.0)
        .p(10.0)
        .children(|ui| {
            ui.tabs(
                &mut sidebar.pane,
                &[
                    (SidePane::Collections, t(lang, "Collections", "集合")),
                    (SidePane::History, t(lang, "History", "历史")),
                ],
            );
            ui.row()
                .w_fill()
                .h(34.0)
                .px(8.0)
                .gap(6.0)
                .items_center()
                .bg(theme.muted)
                .rounded(theme.radius)
                .children(|ui| {
                    ui.icon(IconName::Search)
                        .size(14.0)
                        .text_color(theme.muted_foreground);
                    ui.text_input(&mut sidebar.query)
                        .placeholder(match sidebar.pane {
                            SidePane::Collections => t(lang, "Search requests", "搜索请求"),
                            SidePane::History => t(lang, "Search history", "搜索历史"),
                        })
                        .small()
                        .unframed()
                        .w_fill();
                    if !sidebar.query.is_empty()
                        && ui
                            .button(t(lang, "Clear", "清除"))
                            .ghost()
                            .small()
                            .icon(IconName::Close)
                            .icon_only()
                            .tooltip(t(lang, "Clear the search", "清除搜索"))
                            .clicked()
                    {
                        sidebar.query.clear();
                    }
                });
            match sidebar.pane {
                SidePane::Collections => collections(ui, workspace, sidebar, actions, lang),
                SidePane::History => history(ui, store, sidebar, actions, lang),
            }
        });
}

fn collections(
    ui: &mut Ui<'_>,
    workspace: &Workspace,
    sidebar: &mut Sidebar,
    actions: &mut Vec<Action>,
    lang: Lang,
) {
    ui.row().w_fill().gap(6.0).items_center().children(|ui| {
        if ui
            .button(t(lang, "New request", "新建请求"))
            .primary()
            .small()
            .icon(IconName::Plus)
            .w_fill()
            .tooltip(t(lang, "New request (Ctrl+N)", "新建请求 (Ctrl+N)"))
            .clicked()
        {
            actions.push(Action::NewRequest);
        }
        if ui
            .button(t(lang, "New folder", "新建文件夹"))
            .ghost()
            .small()
            .icon(IconName::FolderPlus)
            .icon_only()
            .tooltip(t(lang, "New folder", "新建文件夹"))
            .clicked()
        {
            actions.push(Action::NewFolder);
        }
        if ui
            .button(t(lang, "New collection", "新建集合"))
            .ghost()
            .small()
            .icon(IconName::Folders)
            .icon_only()
            .tooltip(t(lang, "New collection", "新建集合"))
            .clicked()
        {
            actions.push(Action::NewCollection);
        }
        if ui
            .button(t(lang, "Import", "导入"))
            .ghost()
            .small()
            .icon(IconName::Upload)
            .icon_only()
            .tooltip(t(lang, "Import Postman or cURL", "导入 Postman 或 cURL"))
            .clicked()
        {
            actions.push(Action::Import);
        }
    });
    if sidebar.selected.is_some() {
        ui.row().w_fill().gap(4.0).items_center().children(|ui| {
            if ui
                .button(t(lang, "Rename", "重命名"))
                .ghost()
                .small()
                .icon(IconName::Edit)
                .icon_only()
                .tooltip(t(lang, "Rename (F2)", "重命名 (F2)"))
                .clicked()
            {
                actions.push(Action::RenameSelected);
            }
            if ui
                .button(t(lang, "Duplicate", "复制"))
                .ghost()
                .small()
                .icon(IconName::Copy)
                .icon_only()
                .tooltip(t(lang, "Duplicate the request", "复制该请求"))
                .clicked()
            {
                actions.push(Action::DuplicateSelected);
            }
            if ui
                .button(t(lang, "Export", "导出"))
                .ghost()
                .small()
                .icon(IconName::Download)
                .icon_only()
                .tooltip(t(lang, "Export the containing collection", "导出所在集合"))
                .clicked()
            {
                actions.push(Action::ExportSelected);
            }
            ui.spacer();
            if ui
                .button(t(lang, "Delete", "删除"))
                .ghost()
                .small()
                .icon(IconName::Trash)
                .icon_only()
                .tooltip(t(lang, "Delete", "删除"))
                .clicked()
            {
                actions.push(Action::DeleteSelected);
            }
        });
    }

    let query = sidebar.query.trim().to_ascii_lowercase();
    if !query.is_empty() {
        let matches: Vec<_> = workspace
            .all_requests()
            .into_iter()
            .filter(|flat| {
                flat.request.name.to_ascii_lowercase().contains(&query)
                    || flat.request.url.to_ascii_lowercase().contains(&query)
                    || flat.request.method.to_ascii_lowercase().contains(&query)
            })
            .collect();
        ui.scroll()
            .style(Style::column().w_fill().h_fill().gap(2.0))
            .children(|ui| {
                if matches.is_empty() {
                    ui.text(t(lang, "No matching requests.", "没有匹配的请求。"))
                        .text_sm()
                        .muted();
                }
                for flat in matches {
                    let label = flat.request.name.clone();
                    let sub = format!("{} · {}", flat.request.method, flat.request.url);
                    let response = result_row(ui, &label, &sub);
                    if response.clicked() {
                        sidebar.selected = Some(flat.request.id.clone());
                        actions.push(Action::OpenRequest(flat.request.id.clone()));
                    }
                }
            });
        return;
    }

    if workspace.collections.is_empty() {
        ui.empty(t(lang, "No collections", "没有集合"))
            .icon(IconName::Folders)
            .description(t(
                lang,
                "Collections group related requests.",
                "集合用于归类相关请求。",
            ))
            .children(|ui| {
                if ui
                    .button(t(lang, "New collection", "新建集合"))
                    .primary()
                    .clicked()
                {
                    actions.push(Action::NewCollection);
                }
            });
        return;
    }

    ui.scroll()
        .style(Style::column().w_fill().h_fill())
        .children(|ui| {
            let Sidebar {
                selected, expanded, ..
            } = sidebar;
            ui.tree(selected)
                .expanded(expanded)
                .children(|tree| declare_items(tree, &workspace.collections, actions, lang));
        });
}

fn declare_items(
    tree: &mut TreeUi<'_, '_, String>,
    collections: &[cpman_core::model::Collection],
    actions: &mut Vec<Action>,
    lang: Lang,
) {
    for collection in collections {
        let response = tree
            .item(collection.id.clone(), collection.name.clone())
            .icon(IconName::Folders)
            .default_open(true)
            .children(|tree| {
                for item in &collection.items {
                    declare_item(tree, item, actions, lang);
                }
            });
        tree.ui().context_menu(&response).children(|ui| {
            if ui.menu_item(t(lang, "New request", "新建请求")).clicked() {
                actions.push(Action::Select(collection.id.clone()));
                actions.push(Action::NewRequest);
            }
            if ui.menu_item(t(lang, "New folder", "新建文件夹")).clicked() {
                actions.push(Action::Select(collection.id.clone()));
                actions.push(Action::NewFolder);
            }
            ui.menu_separator();
            if ui
                .menu_item(t(lang, "Export collection…", "导出集合…"))
                .clicked()
            {
                actions.push(Action::Select(collection.id.clone()));
                actions.push(Action::ExportSelected);
            }
            if ui.menu_item(t(lang, "Rename…", "重命名…")).clicked() {
                actions.push(Action::Select(collection.id.clone()));
                actions.push(Action::RenameSelected);
            }
            if ui
                .menu_item(t(lang, "Delete", "删除"))
                .danger()
                .clicked()
            {
                actions.push(Action::Select(collection.id.clone()));
                actions.push(Action::DeleteSelected);
            }
        });
    }
}

fn declare_item(
    tree: &mut TreeUi<'_, '_, String>,
    item: &Item,
    actions: &mut Vec<Action>,
    lang: Lang,
) {
    match item {
        Item::Folder(folder) => {
            let response = tree
                .item(folder.id.clone(), folder.name.clone())
                .icon(IconName::Folder)
                .children(|tree| {
                    for child in &folder.items {
                        declare_item(tree, child, actions, lang);
                    }
                });
            tree.ui().context_menu(&response).children(|ui| {
                if ui.menu_item(t(lang, "New request", "新建请求")).clicked() {
                    actions.push(Action::Select(folder.id.clone()));
                    actions.push(Action::NewRequest);
                }
                if ui.menu_item(t(lang, "New folder", "新建文件夹")).clicked() {
                    actions.push(Action::Select(folder.id.clone()));
                    actions.push(Action::NewFolder);
                }
                ui.menu_separator();
                if ui.menu_item(t(lang, "Rename…", "重命名…")).clicked() {
                    actions.push(Action::Select(folder.id.clone()));
                    actions.push(Action::RenameSelected);
                }
                if ui
                    .menu_item(t(lang, "Delete", "删除"))
                    .danger()
                    .clicked()
                {
                    actions.push(Action::Select(folder.id.clone()));
                    actions.push(Action::DeleteSelected);
                }
            });
        }
        Item::Request(request) => {
            let label = format!("{:<6} {}", request.method.to_ascii_uppercase(), request.name);
            let response = tree
                .item(request.id.clone(), label)
                .icon(IconName::FileCode)
                .show();
            if response.clicked() || response.submitted() {
                actions.push(Action::OpenRequest(request.id.clone()));
            }
            tree.ui().context_menu(&response).children(|ui| {
                if ui.menu_item(t(lang, "Open", "打开")).clicked() {
                    actions.push(Action::OpenRequest(request.id.clone()));
                }
                if ui.menu_item(t(lang, "Duplicate", "复制")).clicked() {
                    actions.push(Action::Select(request.id.clone()));
                    actions.push(Action::DuplicateSelected);
                }
                if ui.menu_item(t(lang, "Rename…", "重命名…")).clicked() {
                    actions.push(Action::Select(request.id.clone()));
                    actions.push(Action::RenameSelected);
                }
                ui.menu_separator();
                if ui
                    .menu_item(t(lang, "Delete", "删除"))
                    .danger()
                    .clicked()
                {
                    actions.push(Action::Select(request.id.clone()));
                    actions.push(Action::DeleteSelected);
                }
            });
        }
    }
}

fn history(
    ui: &mut Ui<'_>,
    store: &Store,
    sidebar: &Sidebar,
    actions: &mut Vec<Action>,
    lang: Lang,
) {
    let query = sidebar.query.trim().to_ascii_lowercase();
    let entries: Vec<&HistoryEntry> = store
        .history
        .iter()
        .filter(|entry| {
            query.is_empty()
                || entry.url.to_ascii_lowercase().contains(&query)
                || entry.request_name.to_ascii_lowercase().contains(&query)
                || entry.method.to_ascii_lowercase().contains(&query)
        })
        .collect();
    ui.row().w_fill().items_center().gap(6.0).children(|ui| {
        ui.text(pick(
            lang,
            format!("{} exchanges", entries.len()),
            format!("{} 条记录", entries.len()),
        ))
        .text_sm()
        .muted();
        ui.spacer();
        if !store.history.is_empty()
            && ui
                .button(t(lang, "Clear", "清除"))
                .ghost()
                .small()
                .icon(IconName::Trash)
                .tooltip(t(lang, "Clear the history", "清除历史记录"))
                .clicked()
        {
            actions.push(Action::ClearHistory);
        }
    });
    ui.scroll()
        .style(Style::column().w_fill().h_fill().gap(2.0))
        .children(|ui| {
            if entries.is_empty() {
                ui.empty(t(lang, "No requests sent yet", "还没有发送过请求"))
                    .icon(IconName::History)
                    .description(t(
                        lang,
                        "Every request you send is listed here.",
                        "你发送的每个请求都会列在这里。",
                    ));
                return;
            }
            for entry in entries {
                let theme = ui.theme();
                let (_, response) = ui
                    .container(
                        Style::column()
                            .w_fill()
                            .px(8.0)
                            .py(6.0)
                            .gap(3.0)
                            .rounded(theme.radius_sm),
                    )
                    .hover(|style| style.bg(theme.muted))
                    .children_with_response(|ui| {
                        ui.row().w_fill().items_center().gap(6.0).children(|ui| {
                            method_label(ui, &entry.method, 44.0);
                            ui.text(entry.request_name.clone())
                                .text_sm()
                                .w_fill()
                                .truncate();
                            ui.badge(entry.status.to_string())
                                .tone(status_tone(entry.status));
                        });
                        ui.text(entry.url.clone())
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .truncate();
                        ui.row().w_fill().gap(8.0).children(|ui| {
                            ui.text(ago_text(entry.at_ms, lang)).text_sm().muted();
                            ui.text(format!("{} ms", entry.elapsed_ms))
                                .text_sm()
                                .muted();
                            ui.text(cpman_core::http::human_size(entry.size))
                                .text_sm()
                                .muted();
                        });
                    });
                if response.clicked() {
                    actions.push(Action::OpenHistory(entry.id.clone()));
                }
            }
        });
}

/// A short relative age, in English via `ago` and Chinese via local rules.
fn ago_text(ms: u64, lang: Lang) -> String {
    if !lang.is_zh() {
        return ago(ms);
    }
    let delta = now_ms().saturating_sub(ms) / 1000;
    match delta {
        0..=5 => "刚刚".to_string(),
        6..=59 => format!("{delta} 秒前"),
        60..=3599 => format!("{} 分钟前", delta / 60),
        3600..=86_399 => format!("{} 小时前", delta / 3600),
        _ => format!("{} 天前", delta / 86_400),
    }
}

fn result_row<'u, 'a>(ui: &'u mut Ui<'a>, title: &str, subtitle: &str) -> cpui::Response {
    let theme = ui.theme();
    let (_, response) = ui
        .container(
            Style::column()
                .w_fill()
                .px(8.0)
                .py(6.0)
                .gap(2.0)
                .rounded(theme.radius_sm),
        )
        .hover(|style| style.bg(theme.muted))
        .children_with_response(|ui| {
            ui.text(title).text_sm().w_fill().truncate();
            ui.text(subtitle)
                .text_sm()
                .text_color(theme.muted_foreground)
                .truncate();
        });
    response
}
