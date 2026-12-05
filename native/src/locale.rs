use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
#[repr(u8)]
pub enum Language {
    #[default]
    System,
    English,
    SimplifiedChinese,
    TraditionalChinese,
}

const ENGLISH: &str = include_str!("../assets/locale/en.json");
const TRADITIONAL: &str = include_str!("../assets/locale/zh-Hant.json");
static LANGUAGE: AtomicU8 = AtomicU8::new(Language::System as u8);

impl Language {
    fn for_locale(tag: &str) -> Self {
        let tag = tag.to_ascii_lowercase();
        let mut parts = tag.split(['-', '_', '.', '@']);
        if parts.next() != Some("zh") {
            return Self::English;
        }
        let subtags: Vec<_> = parts.collect();
        if !subtags.contains(&"hans")
            && subtags
                .iter()
                .any(|part| matches!(*part, "hant" | "tw" | "hk" | "mo"))
        {
            Self::TraditionalChinese
        } else {
            Self::SimplifiedChinese
        }
    }

    pub fn activate(self) {
        LANGUAGE.store(self as u8, Ordering::Relaxed);
    }

    pub fn active() -> Self {
        static SYSTEM: OnceLock<Language> = OnceLock::new();
        match LANGUAGE.load(Ordering::Relaxed) {
            1 => Self::English,
            2 => Self::SimplifiedChinese,
            3 => Self::TraditionalChinese,
            _ => *SYSTEM.get_or_init(|| {
                sys_locale::get_locale()
                    .as_deref()
                    .map_or(Self::English, Self::for_locale)
            }),
        }
    }
}

pub fn tr(source: &str) -> &str {
    type Catalog = HashMap<String, String>;
    static EN: OnceLock<Catalog> = OnceLock::new();
    static HANT: OnceLock<Catalog> = OnceLock::new();
    let catalog = match Language::active() {
        Language::English => EN.get_or_init(|| serde_json::from_str(ENGLISH).unwrap()),
        Language::TraditionalChinese => {
            HANT.get_or_init(|| serde_json::from_str(TRADITIONAL).unwrap())
        }
        _ => return source,
    };
    catalog.get(source).map_or(source, String::as_str)
}

// Both forms are compile-time format strings, so Rust checks their arguments
// and the caller's document names and error messages are never translated.
macro_rules! localized {
    ($zh:literal, $en:literal, $hant:literal $(, $value:expr)* $(,)?) => {{
        match $crate::locale::Language::active() {
            $crate::locale::Language::English => format!($en $(, $value)*),
            $crate::locale::Language::TraditionalChinese => format!($hant $(, $value)*),
            _ => format!($zh $(, $value)*),
        }
    }};
}
pub(crate) use localized;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_system_language_without_using_the_country_alone() {
        assert_eq!(Language::for_locale("en-US"), Language::English);
        assert_eq!(
            Language::for_locale("zh_CN.UTF-8"),
            Language::SimplifiedChinese
        );
        assert_eq!(
            Language::for_locale("zh-Hant"),
            Language::TraditionalChinese
        );
        assert_eq!(
            Language::for_locale("zh-Hans-HK"),
            Language::SimplifiedChinese
        );
        assert_eq!(Language::for_locale("zh-TW"), Language::TraditionalChinese);
    }

    #[test]
    fn both_catalogs_cover_the_same_interface_labels() {
        let english: HashMap<String, String> = serde_json::from_str(ENGLISH).unwrap();
        let traditional: HashMap<String, String> = serde_json::from_str(TRADITIONAL).unwrap();
        assert!(english.keys().all(|key| traditional.contains_key(key)));
        assert_eq!(english.get("设置").map(String::as_str), Some("Settings"));
    }
}
