//! Small building blocks shared by the panes: the key/value editor, hints and section labels.

use cpman_core::model::{KeyValue, ValueKind};
use cpui::{IconName, Style, Tone, Ui};

use super::i18n::{pick, t, Lang};

/// Options for [`kv_editor`].
#[derive(Clone, Copy, Default)]
pub(super) struct KvOptions {
    /// Lets each row hold a file path instead of text, as multipart bodies do.
    pub multipart: bool,
    /// Masks values marked secret behind a password field.
    pub secret: bool,
}

/// A top-right close affordance. Returns whether it was clicked.
pub(super) fn close_button(ui: &mut Ui<'_>, lang: Lang) -> bool {
    ui.button(t(lang, "Close", "关闭"))
        .ghost()
        .small()
        .icon(IconName::Close)
        .icon_only()
        .tooltip(t(lang, "Close", "关闭"))
        .clicked()
}

/// A sheet title row with the close button at its right, then the description.
/// Returns whether the close button was clicked.
pub(super) fn sheet_header(
    ui: &mut Ui<'_>,
    lang: Lang,
    title: impl std::fmt::Display,
    description: impl std::fmt::Display,
) -> bool {
    let mut close = false;
    ui.row().w_fill().gap(8.0).items_center().children(|ui| {
        ui.text(title).font_semibold().text_size(16.0);
        ui.spacer();
        if close_button(ui, lang) {
            close = true;
        }
    });
    ui.text(description).muted();
    close
}

/// A comfortable width for a side sheet: wide enough for forms and code, narrow enough to
/// keep part of the window visible.
pub(super) fn sheet_width(ui: &Ui<'_>) -> f32 {
    let (width, _) = ui.window_size();
    (width * 0.5).clamp(480.0, 720.0)
}

/// An editable list of key/value rows. Returns whether rows were added or removed.
pub(super) fn kv_editor(
    ui: &mut Ui<'_>,
    rows: &mut Vec<KeyValue>,
    options: KvOptions,
    lang: Lang,
) -> bool {
    let theme = ui.theme();
    let mut changed = false;
    if rows.is_empty() {
        empty_hint(
            ui,
            if options.multipart {
                t(lang, "No form fields yet.", "还没有表单字段。")
            } else {
                t(lang, "No entries yet.", "还没有条目。")
            },
        );
    }
    let mut remove: Option<usize> = None;
    for (index, row) in rows.iter_mut().enumerate() {
        ui.key((&row.id, index), |ui| {
            ui.row().w_fill().items_center().gap(6.0).children(|ui| {
                if options.multipart {
                    let file = row.kind == ValueKind::File;
                    let label = if file {
                        t(lang, "File", "文件")
                    } else {
                        t(lang, "Text", "文本")
                    };
                    let tip = if file {
                        t(
                            lang,
                            "This field sends a file; click for text",
                            "此字段发送文件；点击切换为文本",
                        )
                    } else {
                        t(
                            lang,
                            "This field sends text; click for a file",
                            "此字段发送文本；点击切换为文件",
                        )
                    };
                    if ui
                        .button(label)
                        .ghost()
                        .small()
                        .tooltip(tip)
                        .clicked()
                    {
                        row.kind = if file { ValueKind::Text } else { ValueKind::File };
                    }
                }
                let enabled_tip = if row.enabled {
                    t(lang, "Included in the request", "包含在请求中")
                } else {
                    t(lang, "Skipped", "已跳过")
                };
                ui.checkbox(&mut row.enabled, "").tooltip(enabled_tip);
                let key_tip = if options.multipart && row.kind == ValueKind::File {
                    t(lang, "Field name", "字段名")
                } else {
                    t(
                        lang,
                        "The key; use {{variable}} to substitute",
                        "键；使用 {{variable}} 进行替换",
                    )
                };
                ui.text_input(&mut row.key)
                    .placeholder(t(lang, "Key", "键"))
                    .small()
                    .w(150.0)
                    .tooltip(key_tip);
                if options.secret && row.secret {
                    ui.text_input(&mut row.value)
                        .placeholder(t(lang, "Value", "值"))
                        .small()
                        .password()
                        .revealable()
                        .w_fill()
                        .tooltip(t(
                            lang,
                            "The value; use {{variable}} to substitute",
                            "值；使用 {{variable}} 进行替换",
                        ));
                } else {
                    ui.text_input(&mut row.value)
                        .placeholder(t(lang, "Value", "值"))
                        .small()
                        .w_fill()
                        .tooltip(t(
                            lang,
                            "The value; use {{variable}} to substitute",
                            "值；使用 {{variable}} 进行替换",
                        ));
                }
                if options.secret {
                    let icon = if row.secret { IconName::EyeOff } else { IconName::Eye };
                    let tip = if row.secret {
                        t(lang, "Shown masked", "已隐藏显示")
                    } else {
                        t(lang, "Keep this value masked", "保持此值隐藏")
                    };
                    if ui
                        .button(t(lang, "Secret", "密钥"))
                        .ghost()
                        .small()
                        .icon(icon)
                        .icon_only()
                        .tooltip(tip)
                        .clicked()
                    {
                        row.secret = !row.secret;
                    }
                }
                if ui
                    .button(t(lang, "Remove", "移除"))
                    .ghost()
                    .small()
                    .icon(IconName::Trash)
                    .icon_only()
                    .tooltip(t(lang, "Remove this entry", "移除该条目"))
                    .clicked()
                {
                    remove = Some(index);
                }
            });
        });
    }
    if let Some(index) = remove {
        rows.remove(index);
        changed = true;
    }
    ui.row().gap(8.0).items_center().children(|ui| {
        if ui
            .button(t(lang, "Add", "添加"))
            .ghost()
            .small()
            .icon(IconName::Plus)
            .tooltip(t(lang, "Add an entry", "添加一个条目"))
            .clicked()
        {
            rows.push(KeyValue::default());
            changed = true;
        }
        let enabled = rows.iter().filter(|row| row.enabled).count();
        if !rows.is_empty() {
            ui.text(pick(
                lang,
                format!("{enabled} of {} enabled", rows.len()),
                format!("已启用 {enabled} / {}", rows.len()),
            ))
            .text_sm()
            .text_color(theme.muted_foreground);
        }
    });
    changed
}

/// Quiet explanatory text.
pub(super) fn hint(ui: &mut Ui<'_>, text: impl std::fmt::Display) {
    let color = ui.theme().muted_foreground;
    ui.text(text).text_sm().text_color(color);
}

fn empty_hint(ui: &mut Ui<'_>, text: impl std::fmt::Display) {
    let theme = ui.theme();
    let color = theme.muted_foreground;
    ui.container(
        Style::row()
            .w_fill()
            .p(10.0)
            .bg(theme.muted)
            .rounded(theme.radius),
    )
    .children(|ui| {
        ui.text(text).text_sm().text_color(color);
    });
}

/// A subtle tinted strip showing the resolved URL or another computed value.
pub(super) fn note_strip(ui: &mut Ui<'_>, text: impl std::fmt::Display, tone: Tone) {
    let theme = ui.theme();
    let color = match tone {
        Tone::Success => theme.success,
        Tone::Warning => theme.warning,
        Tone::Danger => theme.danger,
        Tone::Accent => theme.accent,
        Tone::Neutral => theme.muted_foreground,
    };
    ui.container(
        Style::row()
            .w_fill()
            .px(10.0)
            .py(6.0)
            .gap(8.0)
            .items_center()
            .bg(color.alpha(0.1))
            .rounded(theme.radius),
    )
    .children(|ui| {
        ui.icon(match tone {
            Tone::Success => IconName::Check,
            Tone::Warning => IconName::Warning,
            Tone::Danger => IconName::Error,
            _ => IconName::Info,
        })
        .size(13.0)
        .text_color(color);
        ui.text(text)
            .text_sm()
            .text_color(color)
            .w_fill();
    });
}
