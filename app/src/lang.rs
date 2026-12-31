//! Texts in all languages. One file in `lang` serves the window, the tray, the
//! dialogs and the errors.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use serde::Serialize;

use crate::system;

type TextMap = BTreeMap<String, String>;

struct Entry {
    /// As in BCP 47; the window passes it on to the browser engine.
    code: &'static str,
    /// In the language itself.
    name: &'static str,
    json: &'static str,
    texts: OnceLock<TextMap>,
}

macro_rules! languages {
    ($($code:literal $name:literal,)*) => {
        [$(Entry {
            code: $code,
            name: $name,
            json: include_str!(concat!("../lang/", $code, ".json")),
            texts: OnceLock::new(),
        },)*]
    };
}

/// In the order of the list in the settings.
static LANGUAGES: [Entry; 11] = languages! {
    "en" "English",
    "ru" "Русский",
    "de" "Deutsch",
    "es" "Español",
    "fr" "Français",
    "pl" "Polski",
    "pt-BR" "Português (Brasil)",
    "tr" "Türkçe",
    "zh-CN" "简体中文",
    "ja" "日本語",
    "ko" "한국어",
};

#[derive(Clone, Copy)]
pub struct Language(&'static Entry);

impl PartialEq for Language {
    fn eq(&self, other: &Self) -> bool {
        self.code() == other.code()
    }
}

/// What the window needs to show its texts.
#[derive(Serialize)]
pub struct Texts {
    language: &'static str,
    /// The language of Windows, or English if there is no translation.
    system: &'static str,
    /// Codes and names of all languages.
    languages: Vec<(&'static str, &'static str)>,
    texts: &'static TextMap,
}

impl Language {
    /// The choice of the user. Without one, or if this version does not know
    /// it, the language of Windows.
    pub fn new(choice: Option<&str>) -> Self {
        choice
            .and_then(Self::from_code)
            .unwrap_or_else(Self::system)
    }

    pub fn from_code(code: &str) -> Option<Self> {
        LANGUAGES
            .iter()
            .find(|entry| entry.code == code)
            .map(Language)
    }

    pub fn system() -> Self {
        static SYSTEM: OnceLock<Language> = OnceLock::new();
        *SYSTEM.get_or_init(|| Self::closest(&system::language().unwrap_or_default()))
    }

    /// Goes by the language alone: Portuguese of Portugal gets the Brazilian
    /// one. Everything unknown is English.
    fn closest(locale: &str) -> Self {
        let main = |code: &str| {
            let end = code.find(['-', '_', '.']).unwrap_or(code.len());
            code[..end].to_ascii_lowercase()
        };
        let entry = LANGUAGES
            .iter()
            .find(|entry| main(entry.code) == main(locale));
        Self(entry.unwrap_or(&LANGUAGES[0]))
    }

    pub fn code(self) -> &'static str {
        self.0.code
    }

    fn texts(self) -> &'static TextMap {
        self.0
            .texts
            .get_or_init(|| serde_json::from_str(self.0.json).expect("checked by a test"))
    }

    /// A text without anything to fill in.
    pub fn text(self, key: &str) -> &'static str {
        self.texts().get(key).expect("checked by a test")
    }

    /// Puts a value in place of `{name}`.
    pub fn fill(self, key: &str, name: &str, value: impl ToString) -> String {
        self.text(key)
            .replace(&format!("{{{name}}}"), &value.to_string())
    }

    pub fn for_window(self) -> Texts {
        Texts {
            language: self.code(),
            system: Self::system().code(),
            languages: LANGUAGES
                .iter()
                .map(|entry| (entry.code, entry.name))
                .collect(),
            texts: self.texts(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    /// Everything that asks for texts.
    const SOURCES: [&str; 12] = [
        include_str!("../ui/js/dom.js"),
        include_str!("../ui/js/labels.js"),
        include_str!("../ui/js/main.js"),
        include_str!("../ui/js/pad.js"),
        include_str!("../ui/js/screens.js"),
        include_str!("commands.rs"),
        include_str!("main.rs"),
        include_str!("store.rs"),
        include_str!("tray.rs"),
        include_str!("updates.rs"),
        include_str!("switcher.rs"),
        include_str!("engine.rs"),
    ];

    fn all() -> impl Iterator<Item = Language> {
        LANGUAGES.iter().map(Language)
    }

    /// Names in braces.
    fn gaps(text: &str) -> BTreeSet<&str> {
        text.split('{')
            .skip(1)
            .map(|rest| rest.split_once('}').expect("a closed brace").0)
            .collect()
    }

    #[test]
    fn every_language_has_the_same_texts() {
        let english = LANGUAGES[0].code;
        let expected = Language::from_code(english).unwrap().texts();
        for language in all() {
            let (code, texts) = (language.code(), language.texts());
            let missing: Vec<_> = expected
                .keys()
                .filter(|key| !texts.contains_key(*key))
                .collect();
            let extra: Vec<_> = texts
                .keys()
                .filter(|key| !expected.contains_key(*key))
                .collect();
            assert!(missing.is_empty(), "{code} lacks {missing:?}");
            assert!(extra.is_empty(), "{code} has unknown {extra:?}");
            for (key, text) in texts {
                assert!(!text.trim().is_empty(), "{code}: {key} is empty");
                assert_eq!(gaps(text), gaps(&expected[key]), "{code}: {key}");
            }
        }
    }

    /// Keys are strings like "tab.layout" or templates like `tab.${key}`.
    #[test]
    fn texts_and_code_agree() {
        let keys = Language::from_code("en").unwrap().texts();
        for key in keys.keys() {
            let used = SOURCES.iter().any(|source| {
                source.contains(&format!("\"{key}\""))
                    || key
                        .match_indices('.')
                        .any(|(dot, _)| source.contains(&format!("`{}${{", &key[..=dot])))
            });
            assert!(used, "nothing uses {key}");
        }
        for source in SOURCES {
            for call in ["t(\"", ".text(\"", ".fill(\""] {
                for (at, _) in source.match_indices(call) {
                    // Not the end of another name, as in `select("`.
                    if source[..at].ends_with(|c: char| c.is_alphanumeric()) && call == "t(\"" {
                        continue;
                    }
                    let key = source[at + call.len()..].split('"').next().unwrap();
                    assert!(keys.contains_key(key), "no text for {key}");
                }
            }
        }
    }

    #[test]
    fn the_language_of_windows_is_recognised() {
        for (locale, code) in [
            ("ru-RU", "ru"),
            ("pt-PT", "pt-BR"),
            ("zh-Hans-CN", "zh-CN"),
            ("de_AT.UTF-8", "de"),
            ("sv-SE", "en"),
            ("C", "en"),
            ("", "en"),
        ] {
            assert_eq!(Language::closest(locale).code(), code, "{locale}");
        }
    }

    #[test]
    fn an_unknown_choice_follows_windows() {
        assert!(Language::new(Some("tlh")) == Language::system());
        assert_eq!(Language::new(Some("ja")).code(), "ja");
    }
}
