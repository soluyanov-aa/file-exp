use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::LazyLock;

// The native controls and WebView use the same embedded translations.
pub static MESSAGES: LazyLock<Value> = LazyLock::new(|| {
    json!({
        "ru": serde_json::from_str::<Value>(include_str!("../ui/locales/ru.json")).unwrap(),
        "en": serde_json::from_str::<Value>(include_str!("../ui/locales/en.json")).unwrap(),
        "zh-CN": serde_json::from_str::<Value>(include_str!("../ui/locales/zh-CN.json")).unwrap(),
    })
});

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Language {
    #[serde(rename = "en")]
    English,
    #[serde(rename = "zh-CN")]
    Chinese,
    #[default]
    #[serde(rename = "ru", other)]
    Russian,
}

impl Language {
    pub fn code(self) -> &'static str {
        match self {
            Self::Russian => "ru",
            Self::English => "en",
            Self::Chinese => "zh-CN",
        }
    }

    pub fn text(self, key: &str) -> &'static str {
        MESSAGES[self.code()][key]
            .as_str()
            .expect("Missing translation")
    }
}
