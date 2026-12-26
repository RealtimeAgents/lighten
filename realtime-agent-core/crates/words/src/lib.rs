//! What the app says to its user, in the user's language.
//!
//! The words are data: `locales/en.json`, `locales/zh-Hans.json`, one file a language, in the form the
//! pages have theirs in (i18next's, `realtime-agent-ui/src/locales`). A text is known by its section
//! and its name there, `ask.click`, and holds the values that are put in by their names. One that reads
//! otherwise for one thing than for several has a text for each of the language's plural forms, whose
//! names, as CLDR has them, end the text's own; the value `count` chooses:
//!
//! ```json
//! {
//!   "ask": {"click": "Click the {{control}} \"{{name}}\" in {{app}}?"},
//!   "time": {"seconds_one": "{{count}} second", "seconds_other": "{{count}} seconds"}
//! }
//! ```
//!
//! Where a system has other words than the Mac, the files have a text of its own beside the Mac's,
//! `return_unagreed_windows` beside `return_unagreed`, as the pages' files do: [`on`] says which one is that
//! system's.
//!
//! `locales/notes.json` says of some of them where they stand, for whoever translates.
//!
//! What goes to the user often goes to others too: the session's records, a program that follows the
//! task, a model. They get English, whatever the user reads. So a text is not made in a language but
//! as [`Wording`]: its English words, and by what key and values the same is said in another language.

mod written;

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::ops::Deref;
use std::sync::{LazyLock, RwLock};

use fixed_decimal::Decimal;
use icu_locale::{Locale, LocaleExpander, subtags};
use icu_pattern::MultiNamedPlaceholderPattern;
use icu_plurals::{PluralCategory, PluralRules};
use schemars::{JsonSchema, Schema, SchemaGenerator};
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

pub const ENGLISH: &str = "en";

static FILES: &[(&str, &str)] = &include!(concat!(env!("OUT_DIR"), "/locales.rs"));

static LANGUAGES: LazyLock<BTreeMap<&str, Language>> = LazyLock::new(|| {
    let files = FILES.iter();
    files
        .map(|(tag, file)| (*tag, Language::read(tag, file)))
        .collect()
});

struct Language {
    locale: Locale,
    texts: HashMap<String, Pattern>,
}

type Pattern = Box<MultiNamedPlaceholderPattern>;

impl Language {
    /// The files are the app's own: one that does not read is seen by its first test.
    fn read(tag: &str, file: &str) -> Self {
        let locale: Locale = tag.parse().expect("a file is named after its language");
        let sections: BTreeMap<String, BTreeMap<String, String>> =
            serde_json::from_str(file).unwrap_or_else(|error| panic!("{tag}: {error}"));
        let texts = sections.into_iter().flat_map(|(section, texts)| {
            texts.into_iter().map(move |(name, text)| {
                // Two braces here are one there.
                let one = text.replace("{{", "{").replace("}}", "}");
                let pattern = MultiNamedPlaceholderPattern::try_from_str(&one, Default::default());
                let pattern = pattern.unwrap_or_else(|error| panic!("{tag}: {text}: {error}"));
                (format!("{section}.{name}"), pattern)
            })
        });
        let texts = texts.collect();
        Self { locale, texts }
    }

    fn text(&self, key: &str, count: Option<&Wording>) -> Option<&Pattern> {
        let count = count.and_then(|count| count.parse::<Decimal>().ok());
        let form = count.map(|count| self.form(&count));
        let of = |form: &str| self.texts.get(&format!("{key}_{form}"));
        form.and_then(of)
            .or_else(|| self.texts.get(key))
            .or_else(|| of("other"))
    }

    /// The name of the plural form that goes with `count` in this language.
    fn form(&self, count: &Decimal) -> &'static str {
        let rules = PluralRules::try_new_cardinal((&self.locale).into());
        match rules.expect("the data is built in").category_for(count) {
            PluralCategory::Zero => "zero",
            PluralCategory::One => "one",
            PluralCategory::Two => "two",
            PluralCategory::Few => "few",
            PluralCategory::Many => "many",
            PluralCategory::Other => "other",
        }
    }
}

/// The language and the script it is written in: `zh-CN` and `zh-Hans-SG` are both Chinese in simplified characters, `zh-TW` is not.
fn written(locale: &Locale) -> (subtags::Language, Option<subtags::Script>) {
    let mut whole = locale.id.clone();
    LocaleExpander::new_extended().maximize(&mut whole);
    (whole.language, whole.script)
}

fn known(tag: &str) -> Option<&'static str> {
    let is = written(&tag.parse().ok()?);
    let mut languages = LANGUAGES.iter();
    languages
        .find(|(_, language)| written(&language.locale) == is)
        .map(|(tag, _)| *tag)
}

/// The languages there are words for, by the names of their files.
pub fn languages() -> impl Iterator<Item = &'static str> {
    LANGUAGES.keys().copied()
}

/// The language the user is spoken to in: the one of the `setting`, else the first of the system's
/// `preferred` ones there are words for, else English. Each is a tag as systems write them, `zh-CN`
/// or `zh-Hans-CN`.
pub fn choose(setting: Option<&str>, preferred: &[String]) -> &'static str {
    let mut wanted = setting
        .into_iter()
        .chain(preferred.iter().map(String::as_str));
    wanted.find_map(known).unwrap_or(ENGLISH)
}

/// The key of what is said for `key` on `system`, by its name in [`std::env::consts::OS`]: that of its
/// own text where the files have one, `<key>_windows`, else `key`.
pub fn on(system: &str, key: &str) -> String {
    let own = format!("{key}_{system}");
    match LANGUAGES[ENGLISH].text(&own, None) {
        Some(_) => own,
        None => key.into(),
    }
}

static SPOKEN: RwLock<&str> = RwLock::new(ENGLISH);

/// The language this process speaks to its user in: English until a shell says otherwise, so a
/// command line tool that says nothing keeps to it.
pub fn language() -> &'static str {
    *SPOKEN.read().expect("no holder panics")
}

/// From now on the user is spoken to in `language`, one of [`languages`].
pub fn speak(language: &'static str) {
    *SPOKEN.write().expect("no holder panics") = language;
}

/// Words for the user. For everybody else they are their English text, and that is what they are
/// compared by, written as and read as a `str`; [`Wording::shown`] is what the user reads.
///
/// What was not made from a key, such as a model's words or a file's name, is the same in every
/// language, unless whoever wrote it says it in several: `{"en": "Coach", "zh-Hans": "教练"}`.
#[derive(Clone, Default)]
pub struct Wording {
    english: String,
    of: Option<Box<Of>>,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Of {
    key: String,
    #[serde(default)]
    values: BTreeMap<String, Wording>,
    /// Its own text by language, in the place of the files'.
    #[serde(skip)]
    each: BTreeMap<String, String>,
}

/// The words called `key`, with these values put in: `say!("live.needs_key", model = name)`.
#[macro_export]
macro_rules! say {
    ($key:expr $(, $name:ident = $value:expr)* $(,)?) => {
        $crate::Wording::new($key, [$((stringify!($name), ::std::convert::Into::<$crate::Wording>::into($value))),*])
    };
}

/// For a field that only the user reads: their words, in their language.
pub fn shown<S: Serializer>(words: &Wording, to: S) -> Result<S::Ok, S::Error> {
    to.serialize_str(&words.shown())
}

impl Wording {
    pub fn new<'a>(key: &str, values: impl IntoIterator<Item = (&'a str, Wording)>) -> Self {
        let values = values.into_iter().map(|(name, value)| (name.into(), value));
        Self::of(Of {
            key: key.into(),
            values: values.collect(),
            each: BTreeMap::new(),
        })
    }

    /// The same in several languages, each under its tag.
    pub fn each(texts: BTreeMap<String, String>) -> Self {
        Self::of(Of {
            key: String::new(),
            values: BTreeMap::new(),
            each: texts,
        })
    }

    /// As a file has it: the text, or those of several languages.
    pub fn written(&self) -> serde_json::Value {
        match &self.of {
            Some(of) if !of.each.is_empty() => serde_json::json!(of.each),
            _ => self.english.clone().into(),
        }
    }

    fn of(of: Of) -> Self {
        Self {
            english: of.in_language(ENGLISH),
            of: Some(Box::new(of)),
        }
    }

    pub fn as_str(&self) -> &str {
        &self.english
    }

    pub fn in_language(&self, language: &str) -> String {
        match &self.of {
            Some(of) if language != ENGLISH => of.in_language(language),
            _ => self.english.clone(),
        }
    }

    /// As the user reads it.
    pub fn shown(&self) -> String {
        self.in_language(language())
    }

    /// By what key and values it is said, in the form a shell says one by ([`Wording`]'s own reading);
    /// a text that has none, as itself.
    pub fn by_key(&self) -> serde_json::Value {
        match &self.of {
            None => self.english.clone().into(),
            Some(of) => {
                let values = of.values.iter();
                let values = values.map(|(name, value)| (name.clone(), value.by_key()));
                let values: serde_json::Map<_, _> = values.collect();
                serde_json::json!({"key": of.key, "values": values})
            }
        }
    }

    /// This and then `next`, each a sentence of its own.
    pub fn then(self, next: impl Into<Wording>) -> Self {
        say!("text.then", first = self, next = next)
    }

    /// The same with `change` done to every text put into it.
    pub fn map(&self, change: &dyn Fn(&str) -> String) -> Self {
        match &self.of {
            None => change(&self.english).into(),
            Some(of) => {
                let values = of.values.iter();
                Self::of(Of {
                    key: of.key.clone(),
                    values: values
                        .map(|(name, value)| (name.clone(), value.map(change)))
                        .collect(),
                    each: (of.each.iter())
                        .map(|(tag, text)| (tag.clone(), change(text)))
                        .collect(),
                })
            }
        }
    }
}

impl Of {
    /// A language whose file has no such words says them in English, and a key that no file has
    /// stands for itself.
    fn in_language(&self, language: &str) -> String {
        let own = |tag: &str| {
            let mut each = self.each.iter();
            each.find(|(of, _)| known(of) == Some(tag))
        };
        if let Some((_, text)) = own(language)
            .or_else(|| own(ENGLISH))
            .or_else(|| self.each.iter().next())
        {
            return text.clone();
        }
        let count = self.values.get("count");
        let text = |tag: &str| LANGUAGES.get(tag)?.text(&self.key, count);
        let Some(text) = text(language).or_else(|| text(ENGLISH)) else {
            return self.key.clone();
        };
        let values: BTreeMap<&str, String> = (self.values.iter())
            .map(|(name, value)| (name.as_str(), value.in_language(language)))
            .collect();
        match text.try_interpolate_to_string(&values) {
            Ok(text) => text,
            // What is not given stands there by its name.
            Err((_, text)) => text,
        }
    }
}

impl Deref for Wording {
    type Target = str;

    fn deref(&self) -> &str {
        &self.english
    }
}

impl AsRef<str> for Wording {
    fn as_ref(&self) -> &str {
        &self.english
    }
}

impl fmt::Display for Wording {
    fn fmt(&self, to: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.english.fmt(to)
    }
}

impl fmt::Debug for Wording {
    fn fmt(&self, to: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.english, to)
    }
}

impl PartialEq for Wording {
    fn eq(&self, other: &Self) -> bool {
        self.english == other.english
    }
}

impl Eq for Wording {}

impl PartialEq<str> for Wording {
    fn eq(&self, other: &str) -> bool {
        self.english == other
    }
}

impl PartialEq<&str> for Wording {
    fn eq(&self, other: &&str) -> bool {
        self.english == *other
    }
}

impl PartialEq<String> for Wording {
    fn eq(&self, other: &String) -> bool {
        self.english == *other
    }
}

impl From<String> for Wording {
    fn from(english: String) -> Self {
        Self { english, of: None }
    }
}

impl From<&str> for Wording {
    fn from(text: &str) -> Self {
        text.to_string().into()
    }
}

impl From<&String> for Wording {
    fn from(text: &String) -> Self {
        text.clone().into()
    }
}

impl From<&Wording> for Wording {
    fn from(wording: &Wording) -> Self {
        wording.clone()
    }
}

macro_rules! numbers {
    ($($number:ty),*) => {$(
        impl From<$number> for Wording {
            fn from(number: $number) -> Self {
                number.to_string().into()
            }
        }
    )*};
}
numbers!(u32, u64, usize);

impl From<Wording> for String {
    fn from(wording: Wording) -> Self {
        wording.english
    }
}

impl Serialize for Wording {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        to.serialize_str(&self.english)
    }
}

/// A text, a number, or what a shell of another language says by key: `{"key": "ask.click",
/// "values": {"name": "Send"}}`. An object without a key has the text in several languages.
impl<'de> Deserialize<'de> for Wording {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        match serde_json::Value::deserialize(from)? {
            serde_json::Value::String(text) => Ok(text.into()),
            serde_json::Value::Number(number) => Ok(number.to_string().into()),
            serde_json::Value::Object(each) if !each.is_empty() && !each.contains_key("key") => {
                serde_json::from_value(each.into())
                    .map(Self::each)
                    .map_err(D::Error::custom)
            }
            made @ serde_json::Value::Object(_) => Of::deserialize(made)
                .map(Self::of)
                .map_err(D::Error::custom),
            other => Err(D::Error::custom(format!("{other} are no words"))),
        }
    }
}

/// As messages have it: a text, or by key. The other forms it is read from are for files.
impl JsonSchema for Wording {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "Wording".into()
    }

    fn json_schema(generator: &mut SchemaGenerator) -> Schema {
        schemars::json_schema!({
            "description": "Words for the user: a text, or the key of one of the library's with what is put into it.",
            "anyOf": [
                {"type": "string"},
                {
                    "type": "object",
                    "properties": {
                        "key": {"type": "string"},
                        "values": {
                            "type": "object",
                            "additionalProperties": generator.subschema_for::<Self>()
                        }
                    },
                    "required": ["key"],
                    "additionalProperties": false
                }
            ]
        })
    }
}
