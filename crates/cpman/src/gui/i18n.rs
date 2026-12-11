//! Interface translations for the desktop window.
//!
//! The GUI is immediate-mode, so every label is rendered each frame. Call sites
//! pass English and Simplified Chinese text side by side and `Lang` selects the
//! one to show. Keeping both strings at the call site makes missing translations
//! obvious during review and avoids a separate key catalogue drifting from the
//! UI.

use cpman_core::model::Language;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Lang {
    En,
    Zh,
}

impl Lang {
    /// Resolve the configured language, following the OS UI locale when asked.
    pub(super) fn current(language: Language) -> Self {
        match language {
            Language::English => Lang::En,
            Language::Chinese => Lang::Zh,
            Language::System => {
                let locale = sys_locale::get_locale().unwrap_or_default();
                if locale.to_ascii_lowercase().starts_with("zh") {
                    Lang::Zh
                } else {
                    Lang::En
                }
            }
        }
    }

    pub(super) fn is_zh(self) -> bool {
        self == Lang::Zh
    }
}

/// Pick a static translation.
pub(super) fn t(lang: Lang, en: &'static str, zh: &'static str) -> &'static str {
    match lang {
        Lang::En => en,
        Lang::Zh => zh,
    }
}

/// Pick between two already-built values, used for formatted strings.
pub(super) fn pick<T>(lang: Lang, en: T, zh: T) -> T {
    match lang {
        Lang::En => en,
        Lang::Zh => zh,
    }
}
