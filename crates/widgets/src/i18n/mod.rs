//! Interface language: English, Simplified Chinese, or following the system language.
//!
//! Views keep their English source strings and pass them through [`t`]; when Chinese is
//! active and the string is in the dictionaries below, its Chinese translation is returned.
//! State is a plain atomic so views can read it without holding `App` or an entity borrow.

use std::sync::atomic::{AtomicU8, Ordering};

use serde::{Deserialize, Serialize};

mod zh_chat;
mod zh_settings;
mod zh_window;
mod zh_misc;

const ENGLISH: u8 = 0;
const CHINESE: u8 = 1;

static CURRENT: AtomicU8 = AtomicU8::new(ENGLISH);

/// The interface language chosen in Settings → General.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UiLanguage {
    /// Follow the operating system's display language.
    #[default]
    System,
    English,
    /// Simplified Chinese (简体中文).
    Chinese,
}

impl UiLanguage {
    pub const ALL: [Self; 3] = [Self::System, Self::English, Self::Chinese];

    /// The value saved in `settings.json` and used as the dropdown value.
    pub fn id(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::English => "english",
            Self::Chinese => "chinese",
        }
    }

    /// The dropdown label (native names stay readable in every language).
    pub fn label(self) -> &'static str {
        match self {
            Self::System => "Follow system / 跟随系统",
            Self::English => "English",
            Self::Chinese => "简体中文",
        }
    }

    pub fn resolves_to_chinese(self) -> bool {
        match self {
            Self::English => false,
            Self::Chinese => true,
            Self::System => system_is_chinese(),
        }
    }
}

fn system_is_chinese() -> bool {
    sys_locale::get_locale().is_some_and(|locale| locale.to_ascii_lowercase().starts_with("zh"))
}

/// Sets the active interface language. Call at startup and when the setting changes.
pub fn apply(language: UiLanguage) {
    CURRENT.store(
        if language.resolves_to_chinese() {
            CHINESE
        } else {
            ENGLISH
        },
        Ordering::Relaxed,
    );
}

pub fn is_chinese() -> bool {
    CURRENT.load(Ordering::Relaxed) == CHINESE
}

/// Translates a UI string when Simplified Chinese is active; falls back to `text`.
pub fn t(text: &str) -> String {
    if !is_chinese() {
        return text.to_owned();
    }
    lookup(text).unwrap_or(text).to_owned()
}

/// Translates a template with `{}` placeholders and substitutes `args` in order.
pub fn tf(template: &str, args: &[&str]) -> String {
    let mut out = t(template);
    for arg in args {
        out = out.replacen("{}", arg, 1);
    }
    out
}

fn lookup(text: &str) -> Option<&'static str> {
    lookup_core(text)
        .or_else(|| zh_settings::lookup(text))
        .or_else(|| zh_window::lookup(text))
        .or_else(|| zh_chat::lookup(text))
        .or_else(|| zh_misc::lookup(text))
}

fn lookup_core(text: &str) -> Option<&'static str> {
    Some(match text {
        "Settings" => "设置",
        "Settings…" => "设置…",
        "Language" => "语言",
        "Interface language. Follow system uses the operating system's display language." => {
            "界面语言。“跟随系统”使用操作系统的显示语言。"
        }
        "Check for Updates…" => "检查更新…",
        "Services" => "服务",
        "Hide Pistachio" => "隐藏 Pistachio",
        "Hide Others" => "隐藏其他",
        "Show All" => "全部显示",
        "Quit Pistachio" => "退出 Pistachio",
        "File" => "文件",
        "New Chat / Session" => "新聊天 / 会话",
        "New Side Chat" => "新建侧边聊天",
        "Close Window" => "关闭窗口",
        "Edit" => "编辑",
        "Undo" => "撤销",
        "Redo" => "重做",
        "Cut" => "剪切",
        "Copy" => "复制",
        "Paste" => "粘贴",
        "Select All" => "全选",
        "Find in Chat" => "在聊天中查找",
        "View" => "视图",
        "Chat" => "聊天",
        "Code" => "代码",
        "Projects" => "项目",
        "Toggle Sidebar" => "切换侧边栏",
        "Toggle Side Panel" => "切换侧面板",
        "Changes" => "更改",
        "Files" => "文件",
        "Terminal" => "终端",
        "Window" => "窗口",
        "Minimize" => "最小化",
        "Zoom" => "缩放",
        "Focus Message Box" => "聚焦输入框",
        "Help" => "帮助",
        "Show Log File" => "显示日志文件",
        "Back" => "返回",
        "Cancel" => "取消",
        "Save" => "保存",
        "Close" => "关闭",
        "OK" => "确定",
        "Delete" => "删除",
        "Search" => "搜索",
        "Send" => "发送",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    static TEST_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn chinese_lookup_falls_back_to_source() {
        let _guard = TEST_LOCK.lock().unwrap();
        apply(UiLanguage::Chinese);
        assert!(is_chinese());
        let translated = t("Settings");
        assert!(!translated.is_empty());
        assert_eq!(t("___definitely_missing_key___"), "___definitely_missing_key___");
        apply(UiLanguage::English);
        assert!(!is_chinese());
        assert_eq!(t("Settings"), "Settings");
        apply(UiLanguage::English);
    }

    #[test]
    fn tf_replaces_placeholders_in_order() {
        let _guard = TEST_LOCK.lock().unwrap();
        apply(UiLanguage::English);
        assert_eq!(tf("Delete {}?", &["pi.rs"]), "Delete pi.rs?");
    }

    #[test]
    fn serde_ids_round_trip() {
        for lang in UiLanguage::ALL {
            let text = serde_json::to_string(&lang).unwrap();
            assert_eq!(serde_json::from_str::<UiLanguage>(&text).unwrap(), lang);
        }
        assert_eq!(
            serde_json::from_str::<UiLanguage>("\"chinese\"").unwrap(),
            UiLanguage::Chinese
        );
    }
}
