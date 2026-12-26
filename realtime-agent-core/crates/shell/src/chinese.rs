//! Chinese in the characters the user reads. A speech model writes simplified ones or traditional ones
//! from one sentence to the next. The Mac's `ChineseScript.swift`.

use std::sync::LazyLock;

use ferrous_opencc::OpenCC;
use ferrous_opencc::config::BuiltinConfig;
use ra_speech::{is_traditional, language_identity};

/// Which characters Chinese is written in for this user.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Script {
    Simplified,
    Traditional,
}

fn converter(config: BuiltinConfig) -> OpenCC {
    OpenCC::from_config(config).expect("its tables are part of the program")
}

static TO_SIMPLIFIED: LazyLock<OpenCC> = LazyLock::new(|| converter(BuiltinConfig::T2s));
/// As they are written in Taiwan: 裡 and not 裏.
static TO_TRADITIONAL: LazyLock<OpenCC> = LazyLock::new(|| converter(BuiltinConfig::S2tw));

impl Script {
    /// `told` is the language the user set (`voice.language`), `spoken` those they speak: the first
    /// that is Chinese says it, `zh-Hant` for traditional characters.
    pub fn of(told: Option<&str>, spoken: &[String]) -> Self {
        let mut all = told.into_iter().chain(spoken.iter().map(String::as_str));
        match all.find(|one| language_identity(one) == "zh") {
            Some(chinese) if is_traditional(chinese) => Self::Traditional,
            _ => Self::Simplified,
        }
    }

    /// `text` in these characters where it is Chinese by `language`, which is the one the model heard;
    /// anything else, Japanese above all, stays as it is.
    pub fn write(self, text: &str, language: Option<&str>) -> String {
        if language.is_none_or(|language| language_identity(language) != "zh") {
            return text.into();
        }
        let simplified = TO_SIMPLIFIED.convert(text);
        match self {
            Self::Simplified => simplified,
            // In traditional ones already: a second time would make 后 of an empress 後.
            Self::Traditional if simplified != text => text.into(),
            Self::Traditional => TO_TRADITIONAL.convert(text),
        }
    }
}
