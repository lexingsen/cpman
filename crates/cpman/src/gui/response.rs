//! The response pane: status, timing, and the body, headers and cURL tabs.

use cpman_core::http::human_size;
use cpui::{IconName, Style, TableColumn, Theme, Ui};

use super::i18n::{pick, t, Lang};
use super::widgets;
use super::{Action, ResponseTab, Tab, method_label, status_tone};

pub(super) fn render(
    ui: &mut Ui<'_>,
    theme: &Theme,
    tab: &mut Tab,
    actions: &mut Vec<Action>,
    lang: Lang,
) {
    ui.container(
        Style::column()
            .w_fill()
            .h_fill()
            .bg(theme.background)
            .border(1, theme.border),
    )
    .children(|ui| {
        if tab.sending() {
            sending(ui, theme, tab, lang);
            return;
        }
        if let Some(error) = &tab.error {
            ui.container(Style::column().w_fill().p(14.0).gap(8.0)).children(|ui| {
                ui.alert(error.clone())
                    .danger()
                    .title(t(lang, "The request did not complete", "请求未完成"));
                widgets::hint(
                    ui,
                    t(
                        lang,
                        "Check the URL, the network, and the timeout in Settings.",
                        "请检查 URL、网络以及设置中的超时。",
                    ),
                );
            });
            return;
        }
        let Tab {
            response,
            resp_tab,
            pretty,
            ..
        } = tab;
        let Some(view) = response.as_mut() else {
            ui.empty(t(lang, "No response yet", "还没有响应"))
                .icon(IconName::Send)
                .description(t(
                    lang,
                    "Press Send, or Ctrl+Enter, to make the request.",
                    "点击发送，或按 Ctrl+Enter，发起请求。",
                ));
            return;
        };
        let data = &view.data;
        ui.container(
            Style::row()
                .w_fill()
                .px(10.0)
                .py(6.0)
                .gap(8.0)
                .items_center()
                .bg(theme.surface)
                .border(1, theme.border),
        )
        .children(|ui| {
            ui.badge(format!("{} {}", data.status, data.reason))
                .tone(status_tone(data.status));
            ui.text(format!("{} ms", data.elapsed_ms))
                .text_sm()
                .muted();
            ui.text(human_size(data.size)).text_sm().muted();
            if let Some(content_type) = &data.content_type {
                let short = content_type.split(';').next().unwrap_or(content_type);
                ui.text(short.to_string()).text_sm().muted().truncate();
            }
            if let Some(environment) = &view.environment {
                ui.badge(pick(
                    lang,
                    format!("env · {environment}"),
                    format!("环境 · {environment}"),
                ))
                .tone(cpui::Tone::Accent);
            }
            ui.spacer();
            ui.checkbox(pretty, t(lang, "Pretty", "美化"))
                .disabled(!data.is_json())
                .tooltip(if data.is_json() {
                    t(lang, "Reformat the JSON body", "重新格式化 JSON 正文")
                } else {
                    t(lang, "The body is not JSON", "正文不是 JSON")
                });
            if ui
                .button(t(lang, "Copy body", "复制正文"))
                .ghost()
                .small()
                .icon(IconName::Copy)
                .tooltip(t(lang, "Copy the response body", "复制响应正文"))
                .clicked()
            {
                let text = if *pretty {
                    view.body_pretty.clone()
                } else {
                    view.body_raw.clone()
                };
                actions.push(Action::Copy(
                    text,
                    pick(lang, "Response body".to_string(), "响应正文".to_string()),
                ));
            }
        });
        if !view.unresolved.is_empty() {
            ui.container(Style::column().w_fill().px(10.0).py(4.0)).children(|ui| {
                widgets::hint(
                    ui,
                    pick(
                        lang,
                        format!(
                            "Sent with unresolved variables: {}",
                            view.unresolved.join(", ")
                        ),
                        format!(
                            "发送时存在未解析的变量：{}",
                            view.unresolved.join(", ")
                        ),
                    ),
                );
            });
        }
        ui.row().w_fill().px(10.0).pt(6.0).children(|ui| {
            let body_label = match data.content_type.as_deref() {
                Some(content_type) if content_type.contains("json") => {
                    t(lang, "Body · JSON", "正文 · JSON").to_string()
                }
                _ => t(lang, "Body", "正文").to_string(),
            };
            let tests_label = if view.tests.is_empty() {
                t(lang, "Tests", "测试").to_string()
            } else {
                pick(
                    lang,
                    format!(
                        "Tests · {}/{}",
                        view.tests.passed(),
                        view.tests.results.len()
                    ),
                    format!(
                        "测试 · {}/{}",
                        view.tests.passed(),
                        view.tests.results.len()
                    ),
                )
            };
            let pages = [
                (ResponseTab::Body, body_label),
                (
                    ResponseTab::Headers,
                    t(lang, "Headers", "响应头").to_string(),
                ),
                (ResponseTab::Tests, tests_label),
                (ResponseTab::Curl, "cURL".to_string()),
            ];
            ui.tabs(resp_tab, &pages).line();
        });
        match resp_tab {
            ResponseTab::Body => {
                let text = if *pretty {
                    view.body_pretty.as_str()
                } else {
                    view.body_raw.as_str()
                };
                if text.is_empty() {
                    ui.container(Style::column().w_fill().p(14.0)).children(|ui| {
                        widgets::hint(ui, t(lang, "The response body is empty.", "响应正文为空。"));
                    });
                } else {
                    ui.scroll()
                        .style(Style::column().w_fill().h_fill().p(12.0))
                        .children(|ui| {
                            ui.text(text)
                                .mono()
                                .selectable()
                                .w_fill();
                        });
                }
            }
            ResponseTab::Headers => {
                let headers = &data.headers;
                let columns = [
                    TableColumn::new(t(lang, "Name", "名称")).w(240.0),
                    TableColumn::new(t(lang, "Value", "值")).w_fill(),
                ];
                ui.table(&columns, headers.len())
                    .h_fill()
                    .row_height(26.0)
                    .show(|row, index| {
                        if let Some((name, value)) = headers.get(index) {
                            row.text(name);
                            row.text(value);
                        }
                    });
            }
            ResponseTab::Tests => {
                let report = &view.tests;
                if report.results.is_empty() && report.captured.is_empty() {
                    ui.empty(t(lang, "No tests ran", "没有运行测试"))
                        .icon(IconName::Check)
                        .description(t(
                            lang,
                            "Add assertions to the request's Tests tab, then send again.",
                            "在请求的测试标签页添加断言，然后重新发送。",
                        ));
                    return;
                }
                ui.container(
                    Style::row()
                        .w_fill()
                        .px(10.0)
                        .py(6.0)
                        .gap(8.0)
                        .items_center()
                        .bg(theme.surface)
                        .border(1, theme.border),
                )
                .children(|ui| {
                    if report.failed() == 0 {
                        ui.badge(pick(
                            lang,
                            format!("{} passed", report.passed()),
                            format!("{} 通过", report.passed()),
                        ))
                        .success();
                    } else {
                        ui.badge(pick(
                            lang,
                            format!("{} failed", report.failed()),
                            format!("{} 失败", report.failed()),
                        ))
                        .danger();
                        ui.text(pick(
                            lang,
                            format!("{} passed", report.passed()),
                            format!("{} 通过", report.passed()),
                        ))
                        .text_sm()
                        .muted();
                    }
                    ui.spacer();
                    ui.text(pick(
                        lang,
                        format!("{} assertion(s)", report.results.len()),
                        format!("{} 条断言", report.results.len()),
                    ))
                    .text_sm()
                    .muted();
                });
                ui.scroll()
                    .style(Style::column().w_fill().h_fill().p(12.0).gap(6.0))
                    .children(|ui| {
                        for result in &report.results {
                            ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                                let color = if result.passed {
                                    theme.success
                                } else {
                                    theme.danger
                                };
                                ui.icon(if result.passed {
                                    IconName::Check
                                } else {
                                    IconName::Error
                                })
                                .size(13.0)
                                .text_color(color);
                                ui.text(&result.name).text_sm().font_semibold().w_fill();
                                if let Some(error) = &result.error {
                                    ui.text(error).text_sm().text_color(color);
                                }
                            });
                        }
                        if !report.captured.is_empty() {
                            ui.separator();
                            ui.text(t(lang, "Captured values", "捕获的值"))
                                .font_semibold();
                            for (name, value) in &report.captured {
                                ui.text(format!("{name} = {value}")).mono().text_sm();
                            }
                        }
                    });
            }
            ResponseTab::Curl => {
                ui.container(Style::row().w_fill().px(10.0).py(6.0)).children(|ui| {
                    ui.text(t(
                        lang,
                        "The prepared request, ready for a shell.",
                        "准备好的请求，可直接在 shell 中执行。",
                    ))
                    .text_sm()
                    .muted();
                    ui.spacer();
                    if ui
                        .button(t(lang, "Copy cURL", "复制 cURL"))
                        .ghost()
                        .small()
                        .icon(IconName::Copy)
                        .clicked()
                    {
                        actions.push(Action::Copy(
                            view.curl.clone(),
                            pick(lang, "cURL command".to_string(), "cURL 命令".to_string()),
                        ));
                    }
                });
                ui.scroll()
                    .style(Style::column().w_fill().h_fill().p(12.0))
                    .children(|ui| {
                        ui.text(&view.curl).mono().selectable().w_fill();
                    });
            }
        }
    });
}

fn sending(ui: &mut Ui<'_>, theme: &Theme, tab: &mut Tab, lang: Lang) {
    ui.column()
        .w_fill()
        .h_fill()
        .items_center()
        .justify_center()
        .gap(10.0)
        .children(|ui| {
            ui.spinner()
                .size(26.0)
                .tooltip(t(lang, "Waiting for the response", "正在等待响应"));
            ui.text(t(lang, "Waiting for the response…", "正在等待响应…"))
                .font_semibold();
            let elapsed = tab
                .started
                .map(|started| started.elapsed().as_millis())
                .unwrap_or(0);
            ui.text(format!("{elapsed} ms"))
                .text_sm()
                .text_color(theme.muted_foreground);
            if ui.button(t(lang, "Cancel", "取消")).ghost().small().clicked() {
                tab.pending = None;
                tab.started = None;
            }
            method_label(ui, &tab.request.method, 44.0);
        });
}
